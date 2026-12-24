//! jeshot: ekran görüntüsü aracı. Kullanım ve tasarım: docs/jeshot.md

mod clip;
mod hypr;
mod image;
mod json;
mod overlay;
mod png;
mod save;
mod wl;

use image::{Image, Rect, to_physical};
use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;
use wl::Wl;

const HELP: &str = "\
Kullanım:
  jeshot [screen [EKRAN]]   odaktaki ya da adı verilen ekran
  jeshot region             ekranı dondurur: sürükleyince bölge, tıklayınca pencere;
                            Esc ya da sağ tık vazgeçer (çıkış kodu 1)
  jeshot window             etkin pencere

Seçenekler:
  -o, --dir DİZİN     kayıt dizini (yoksa açılır)
      --no-save       dosyaya yazma, yalnızca panoya kopyala
      --no-copy       panoya kopyalama
      --no-notify     bildirim gösterme
      --stdout        PNG'yi standart çıktıya yaz; dosya, pano ve bildirim yok
      --delay SANİYE  çekmeden önce bekle
  -h, --help          bu metin
  -V, --version       sürüm

Kayıt dizini: -o, $JESHOT_DIR, $HYPRSHOT_DIR, $XDG_PICTURES_DIR, ~/Pictures";

#[derive(Debug, PartialEq)]
enum Mode {
    Screen(Option<String>),
    Region,
    Window,
}

#[derive(Debug, PartialEq)]
struct Opts {
    mode: Mode,
    dir: Option<OsString>,
    save: bool,
    copy: bool,
    notify: bool,
    stdout: bool,
    delay: Duration,
}

#[derive(Debug, PartialEq)]
enum Cli {
    Run(Opts),
    Print(&'static str),
}

fn parse(args: Vec<OsString>) -> Result<Cli, String> {
    let mut o =
        Opts { mode: Mode::Screen(None), dir: None, save: true, copy: true, notify: true, stdout: false, delay: Duration::ZERO };
    let mut words = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let text = a.to_string_lossy().into_owned();
        // `--ad=değer`; dizin UTF-8 olmayabileceğinden o yalnızca ayrı yazılınca aynen korunur.
        let (name, inline) = match text.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n, Some(OsString::from(v))),
            _ => (text.as_str(), None),
        };
        let has_value = inline.is_some();
        let mut value = || inline.clone().or_else(|| it.next()).ok_or(format!("{name} değer bekler"));
        match name {
            "-o" | "--dir" => o.dir = Some(value()?).filter(|d| !d.is_empty()),
            "--delay" => {
                let v = value()?;
                let secs = v.to_str().and_then(|s| s.parse().ok()).filter(|s| (0.0..=3600.0).contains(s));
                o.delay = Duration::from_secs_f64(secs.ok_or("--delay 0 ile 3600 arasında saniye bekler")?);
            }
            _ if has_value => return Err(format!("anlaşılmadı: {text}")),
            "--no-save" => o.save = false,
            "--no-copy" => o.copy = false,
            "--no-notify" => o.notify = false,
            "--stdout" => o.stdout = true,
            "-h" | "--help" => return Ok(Cli::Print(HELP)),
            "-V" | "--version" => return Ok(Cli::Print(concat!("jeshot ", env!("CARGO_PKG_VERSION")))),
            _ if name.starts_with('-') => return Err(format!("bilinmeyen seçenek: {name}")),
            _ => words.push(text),
        }
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    o.mode = match words[..] {
        [] | ["screen"] => Mode::Screen(None),
        ["screen", name] => Mode::Screen(Some(name.into())),
        ["region"] => Mode::Region,
        ["window"] => Mode::Window,
        _ => return Err(format!("anlaşılmadı: {} (yardım: jeshot --help)", words.join(" "))),
    };
    if o.stdout {
        (o.save, o.copy, o.notify) = (false, false, false);
    } else if !o.save && !o.copy {
        return Err("--no-save ile --no-copy birlikte verilirse yapılacak iş kalmaz".into());
    }
    Ok(Cli::Run(o))
}

/// Açık bir bölge seçimi varken başka görüntü alınmaz: kaplama görüntüye girerdi.
/// Kilit, dönen dosya kapanınca kalkar.
fn lock(exclusive: bool) -> Result<Option<File>, String> {
    let display = std::env::var_os("WAYLAND_DISPLAY").unwrap_or_default();
    let name = Path::new(&display).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default());
    // Kilit yalnızca bir önlemdir; dosya açılamıyorsa görüntü yine alınır.
    let Ok(f) = File::options().create(true).append(true).open(dir.join(format!("jeshot-{name}.lock"))) else {
        return Ok(None);
    };
    match if exclusive { f.try_lock() } else { f.try_lock_shared() } {
        Err(TryLockError::WouldBlock) => Err("başka bir jeshot seçimi açık".into()),
        _ => Ok(Some(f)),
    }
}

/// Pencerenin, `mon` ekranının görüntüsündeki yeri. Tam yeri bilinmiyorsa mantıksal yerinden hesaplanır; kesirli
/// ölçekte bir piksel şaşabilir.
fn window_rect(w: &hypr::Window, mon: &hypr::Monitor, img: &Image) -> Option<Rect> {
    if let Some(p) = w.pixels {
        return Some(p.intersect(&img.bounds())).filter(|r| !r.is_empty());
    }
    let w = w.rect;
    let local = Rect::new(w.x.saturating_sub(mon.x), w.y.saturating_sub(mon.y), w.w, w.h);
    Some(to_physical(local, mon.scale, img.bounds())).filter(|r| !r.is_empty())
}

fn output_named(wl: &Wl, name: &str) -> Result<usize, String> {
    wl.outputs.iter().position(|o| o.name == name).ok_or_else(|| {
        let all: Vec<&str> = wl.outputs.iter().map(|o| o.name.as_str()).collect();
        format!("'{name}' adlı ekran yok; olanlar: {}", all.join(", "))
    })
}

fn capture_one(wl: &mut Wl, i: usize) -> Result<Image, String> {
    wl.capture(&[i])?.pop().ok_or_else(|| "görüntü alınamadı".into())
}

/// Görüntü ve içinden alınacak bölge; `None` = kullanıcı vazgeçti.
fn take(mode: &Mode) -> Result<Option<(Image, Rect)>, String> {
    let _lock = lock(*mode == Mode::Region)?;
    let mut wl = Wl::open()?;
    wl.load_outputs()?;
    match mode {
        Mode::Screen(name) => {
            let i = match name {
                Some(n) => output_named(&wl, n)?,
                None if wl.outputs.len() == 1 => 0,
                None => {
                    let mons = hypr::monitors().map_err(|e| format!("odaktaki ekran bulunamadı: {e}"))?;
                    let m = mons.iter().find(|m| m.focused).ok_or("odakta ekran yok")?;
                    output_named(&wl, &m.name)?
                }
            };
            let img = capture_one(&mut wl, i)?;
            let r = img.bounds();
            Ok(Some((img, r)))
        }
        Mode::Window => {
            let (mons, w) = (hypr::monitors()?, hypr::active_window()?);
            let m = mons.iter().find(|m| m.id == w.monitor).ok_or("etkin pencerenin ekranı bulunamadı")?;
            let i = output_named(&wl, &m.name)?;
            let img = capture_one(&mut wl, i)?;
            let r = window_rect(&w, m, &img).ok_or("etkin pencere ekranda görünmüyor")?;
            Ok(Some((img, r)))
        }
        Mode::Region => {
            let all: Vec<usize> = (0..wl.outputs.len()).collect();
            let mut images = wl.capture(&all)?;
            // IPC yoksa da bölge sürüklenebilir; yalnızca tıklama iş görmez.
            let (mons, wins) = hypr::monitors().and_then(|m| hypr::windows(&m).map(|w| (m, w))).unwrap_or_else(|e| {
                warn(&format!("pencereler bilinmiyor, yalnızca sürükleyerek seçilebilir: {e}"));
                Default::default()
            });
            let names: Vec<String> = wl.outputs.iter().map(|o| o.name.clone()).collect();
            let pick = |i: usize, at: (f64, f64)| {
                let m = mons.iter().find(|m| m.name == names[i])?;
                let w = hypr::window_at(&wins, m.id, m.x as f64 + at.0, m.y as f64 + at.1)?;
                window_rect(&w, m, &images[i])
            };
            let chosen = overlay::select(&mut wl, &images, pick)?;
            Ok(chosen.map(|(i, r)| (images.swap_remove(i), r)))
        }
    }
}

/// Bildirimi beklemeden gösterir; `notify-send` yoksa ya da başarısızsa görüntü yine alınmıştır.
fn notify(path: Option<&Path>) {
    let mut c = Command::new("notify-send");
    c.args(["-a", "jeshot"]);
    match path {
        Some(p) => c.arg("-i").arg(p).args(["--", "Ekran görüntüsü alındı"]).arg(save::escape(p)),
        None => c.args(["--", "Ekran görüntüsü panoya kopyalandı"]),
    };
    let _ = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0).spawn();
}

/// `false`: kullanıcı vazgeçti.
fn run(o: &Opts) -> Result<bool, String> {
    // Dizin sorunu, kullanıcı bölge seçtikten sonra değil önce söylensin.
    let dir = if o.save { Some(save::directory(o.dir.as_deref(), |k| std::env::var_os(k))?) } else { None };
    std::thread::sleep(o.delay);
    let Some((img, r)) = take(&o.mode)? else { return Ok(false) };
    let png = png::encode(&img, r).ok_or("görüntü PNG'ye çevrilemedi")?;
    if o.stdout {
        let mut out = std::io::stdout();
        out.write_all(&png).and_then(|_| out.flush()).map_err(|e| format!("standart çıktı: {e}"))?;
        return Ok(true);
    }
    // Biri başarısız olsa da öteki denenir: görüntü bir daha alınamayabilir.
    let saved = dir.map(|d| save::save(&d, &png)).transpose();
    let copied = if o.copy { clip::copy(&png) } else { Ok(()) };
    if let Ok(Some(p)) = &saved {
        let _ = writeln!(std::io::stdout(), "{}", p.display());
    }
    if o.notify && (matches!(saved, Ok(Some(_))) || (o.copy && copied.is_ok())) {
        notify(saved.as_ref().ok().and_then(|p| p.as_deref()));
    }
    match (saved, copied) {
        (Ok(_), Ok(())) => Ok(true),
        (Err(e), Ok(())) if o.copy => Err(format!("kaydedilemedi, yalnızca panoda: {e}")),
        (Err(e), Ok(())) => Err(format!("kaydedilemedi: {e}")),
        (Ok(_), Err(e)) => Err(format!("panoya kopyalanamadı: {e}")),
        (Err(a), Err(b)) => Err(format!("kaydedilemedi: {a}; panoya kopyalanamadı: {b}")),
    }
}

/// `eprintln!` stderr kapalıyken panikler.
fn warn(m: &str) {
    let _ = writeln!(std::io::stderr(), "jeshot: {m}");
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let r = if args.first().is_some_and(|a| a == clip::COMMAND) {
        clip::serve().map(|_| true)
    } else {
        parse(args).and_then(|c| match c {
            Cli::Run(o) => run(&o),
            Cli::Print(t) => {
                let _ = writeln!(std::io::stdout(), "{t}");
                Ok(true)
            }
        })
    };
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            warn(&e);
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Opts, String> {
        match parse(s.split(' ').filter(|a| !a.is_empty()).map(OsString::from).collect())? {
            Cli::Run(o) => Ok(o),
            Cli::Print(t) => Err(t.into()),
        }
    }

    #[test]
    fn commands_and_options() {
        assert_eq!(p("").unwrap().mode, Mode::Screen(None));
        assert_eq!(p("screen DP-1").unwrap().mode, Mode::Screen(Some("DP-1".into())));
        let o = p("--delay 1.5 region -o /x --no-copy").unwrap();
        assert_eq!((o.mode, o.dir, o.copy, o.save), (Mode::Region, Some("/x".into()), false, true));
        assert_eq!(o.delay, Duration::from_millis(1500));
        assert_eq!(p("window --dir=/a=b").unwrap().dir, Some("/a=b".into()));
        let o = p("--stdout").unwrap();
        assert!(!o.save && !o.copy && !o.notify);
        assert!(p("--version").unwrap_err().starts_with("jeshot "));
        for bad in ["foo", "region x", "screen a b", "--foo", "-o", "--delay -1", "--delay nan", "--delay x", "--no-save --no-copy", "--no-save=1"] {
            assert!(p(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn windows_are_clipped_to_their_output() {
        let img = Image::new(150, 90, vec![0; 150 * 90 * 4]);
        let mon = hypr::Monitor { x: 1000, scale: 1.5, ..Default::default() };
        let at = |rect, pixels| window_rect(&hypr::Window { monitor: 0, rect, pixels }, &mon, &img);
        assert_eq!(at(Rect::new(1010, 10, 20, 20), None), Some(Rect::new(15, 15, 30, 30)));
        assert_eq!(at(Rect::new(990, -10, 1000, 1000), None), Some(img.bounds()));
        assert_eq!(at(Rect::new(0, 0, 1000, 60), None), None);
        // Bildirilen tam yer önceliklidir ve o da kırpılır.
        assert_eq!(at(Rect::new(1010, 10, 20, 20), Some(Rect::new(16, -5, 29, 31))), Some(Rect::new(16, 0, 29, 26)));
        assert_eq!(at(Rect::new(1010, 10, 20, 20), Some(Rect::new(-9, 0, 9, 9))), None);
    }
}

//! Ayarlar: config.toml, hyprpaper.conf (salt okunur) ve son seçimi tutan durum dosyası.

use jw_config::Color;
use jw_config::toml::{Item, Table, Value, parse};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    Fill,
    Tile,
}

impl Fit {
    pub fn parse(s: &str) -> Option<Fit> {
        Some(match s {
            "cover" => Fit::Cover,
            "contain" => Fit::Contain,
            "fill" | "stretch" | "fit" => Fit::Fill,
            "tile" => Fit::Tile,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Fit::Cover => "cover",
            Fit::Contain => "contain",
            Fit::Fill => "fill",
            Fit::Tile => "tile",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// `*`: adı ayrıca geçmeyen her ekran.
    pub output: String,
    pub path: PathBuf,
    pub fit: Fit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Conf {
    pub pause_on_battery: bool,
    pub max_fps: u32,
    /// `None`: kendiliğinden, `Some(false)`: yalnızca CPU.
    pub gpu: Option<bool>,
    pub hwdec: String,
    pub background: u32,
    /// `hyprctl hyprpaper` ve `pgrep -x hyprpaper` çalışsın.
    pub compat: bool,
    pub entries: Vec<Entry>,
}

impl Default for Conf {
    fn default() -> Conf {
        Conf { pause_on_battery: true, max_fps: 0, gpu: None, hwdec: "vaapi".into(), background: 0xff00_0000, compat: true, entries: vec![] }
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").unwrap_or_default().into()
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(fallback))
}

pub fn config_home() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}
pub fn config_path() -> PathBuf {
    config_home().join("jelpaper/config.toml")
}
pub fn hyprpaper_path() -> PathBuf {
    config_home().join("hypr/hyprpaper.conf")
}
pub fn state_path() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("jelpaper/son.toml")
}

pub fn expand(p: &str) -> PathBuf {
    match p.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => home().join(rest.trim_start_matches('/')),
        _ => p.into(),
    }
}

/// Hatalı değerler uyarı verir ve varsayılanda kalır; yalnızca sözdizimi hatası `Err`'dir.
pub fn parse_toml(text: &str) -> Result<(Conf, Vec<String>), String> {
    let doc = parse(text).map_err(|e| format!("satır {}: {}", e.line, e.msg))?;
    let (mut c, mut w) = (Conf::default(), Vec::new());
    for (k, item) in &doc.entries {
        let ok = match (k.as_str(), &item.value) {
            ("pause_on_battery", Value::Bool(b)) => {
                c.pause_on_battery = *b;
                true
            }
            ("hyprpaper_compat", Value::Bool(b)) => {
                c.compat = *b;
                true
            }
            ("max_fps", Value::Int(n @ 0..=1000)) => {
                c.max_fps = *n as u32;
                true
            }
            ("renderer", Value::Str(s)) => match s.as_str() {
                "auto" => true,
                "gpu" | "cpu" => {
                    c.gpu = Some(s == "gpu");
                    true
                }
                _ => false,
            },
            ("hwdec", Value::Str(s)) => {
                c.hwdec = s.clone();
                true
            }
            ("background", Value::Str(s)) => Color::parse(s).map(|v| c.background = v.argb()).is_some(),
            ("wallpaper", Value::Array(list)) => {
                for i in list {
                    match &i.value {
                        Value::Table(t) => entry(t, i.line, &mut c.entries, &mut w),
                        _ => w.push(format!("satır {}: [[wallpaper]] tablosu beklenir", i.line)),
                    }
                }
                true
            }
            _ => false,
        };
        if !ok {
            w.push(format!("satır {}: '{k}' bilinmiyor ya da değeri geçersiz", item.line));
        }
    }
    Ok((c, w))
}

fn entry(t: &Table, line: u32, out: &mut Vec<Entry>, w: &mut Vec<String>) {
    let mut e = Entry { output: "*".into(), path: PathBuf::new(), fit: Fit::Cover };
    for (k, Item { value, line }) in &t.entries {
        match (k.as_str(), value) {
            ("output", Value::Str(s)) => e.output = if s.is_empty() { "*".into() } else { s.clone() },
            ("path", Value::Str(s)) => e.path = expand(s),
            ("fit", Value::Str(s)) if Fit::parse(s).is_some() => e.fit = Fit::parse(s).unwrap_or_default(),
            _ => w.push(format!("satır {line}: '{k}' bilinmiyor ya da değeri geçersiz")),
        }
    }
    if e.path.is_absolute() {
        put(out, e);
    } else {
        w.push(format!("satır {line}: wallpaper için mutlak bir path gerekir"));
    }
}

/// Aynı ekranın eski kaydının yerine geçer; `*` hepsini siler.
pub fn put(list: &mut Vec<Entry>, e: Entry) {
    if e.output == "*" {
        list.clear();
    } else {
        list.retain(|x| x.output != e.output);
    }
    list.push(e);
}

pub fn lookup<'a>(list: &'a [Entry], output: &str) -> Option<&'a Entry> {
    list.iter().find(|e| e.output == output).or_else(|| list.iter().find(|e| e.output == "*"))
}

/// hyprpaper.conf: `wallpaper { monitor, path, fit_mode }` blokları ve eski `wallpaper = MON,YOL` biçimi.
pub fn parse_hyprpaper(text: &str) -> Vec<Entry> {
    let mut named: Vec<Entry> = Vec::new();
    let mut any: Vec<Entry> = Vec::new();
    let mut block: Option<Entry> = None;
    let mut push = |e: Entry| {
        if !e.path.is_absolute() {
            return;
        }
        let list = if e.output == "*" { &mut any } else { &mut named };
        list.retain(|x| x.output != e.output);
        list.push(e);
    };
    let output = |s: &str| if s.is_empty() { "*".to_string() } else { s.to_string() };
    for line in text.lines() {
        // `##` gerçek bir # karakteridir.
        let line = line.replace("##", "\u{1}");
        let line = line.split('#').next().unwrap_or("").replace('\u{1}', "#");
        let line = line.trim();
        if line.starts_with("wallpaper") && line.ends_with('{') {
            block = Some(Entry { output: "*".into(), path: PathBuf::new(), fit: Fit::Cover });
        } else if line == "}" {
            if let Some(e) = block.take() {
                push(e);
            }
        } else if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim(), v.trim());
            match (&mut block, k) {
                (Some(e), "monitor") => e.output = output(v),
                (Some(e), "path") => e.path = expand(v),
                (Some(e), "fit_mode") => e.fit = Fit::parse(v).unwrap_or_default(),
                (None, "wallpaper") => {
                    if let Some((mon, path)) = v.split_once(',') {
                        let (fit, path) = match path.trim().split_once(':') {
                            Some((f, p)) if Fit::parse(f).is_some() => (Fit::parse(f).unwrap_or_default(), p),
                            _ => (Fit::Cover, path.trim()),
                        };
                        push(Entry { output: output(mon.trim()), path: expand(path), fit });
                    }
                }
                _ => {}
            }
        }
    }
    named.append(&mut any);
    named
}

fn quote(s: &str) -> String {
    let mut q = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => q.extend(['\\', c]),
            c if c.is_control() => q.push_str(&format!("\\u{:04X}", c as u32)),
            c => q.push(c),
        }
    }
    q.push('"');
    q
}

pub fn save_state(entries: &[Entry]) -> std::io::Result<()> {
    let path = state_path();
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut s = String::from("# jelpaper'ın son seçimi; elle düzenlemeyin (config.toml daha yeniyse o geçerlidir)\n");
    for e in entries {
        let Some(p) = e.path.to_str() else { continue };
        s += &format!("\n[[wallpaper]]\noutput = {}\npath = {}\nfit = \"{}\"\n", quote(&e.output), quote(p), e.fit.name());
    }
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(s.as_bytes())?;
    // Veri diske inmeden ad değişirse elektrik kesintisi boş ya da yarım dosya bırakabilir.
    f.sync_all()?;
    std::fs::rename(tmp, path)
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// config.toml'u okur. Dosya yoksa varsayılan, bozuksa `Err`.
pub fn load() -> Result<Conf, String> {
    let path = config_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Conf::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let (c, warnings) = parse_toml(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    for w in warnings {
        eprintln!("jelpaper: {}: {w}", path.display());
    }
    Ok(c)
}

pub fn load_hyprpaper() -> Vec<Entry> {
    std::fs::read_to_string(hyprpaper_path()).map(|t| parse_hyprpaper(&t)).unwrap_or_default()
}

/// Açılıştaki duvar kağıdı: config.toml, son seçim ve hyprpaper.conf içinden en son değişmiş olanı.
pub fn initial(conf: &Conf) -> Vec<Entry> {
    let state = std::fs::read_to_string(state_path()).ok().and_then(|t| parse_toml(&t).ok()).map(|c| c.0.entries);
    let mut all = [
        (mtime(&hyprpaper_path()), load_hyprpaper()),
        (mtime(&state_path()), state.unwrap_or_default()),
        (mtime(&config_path()), conf.entries.clone()),
    ];
    all.sort_by_key(|x| x.0);
    all.into_iter().rev().map(|x| x.1).find(|e| !e.is_empty()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_parses_cleanly() {
        let (c, w) = parse_toml(include_str!("../config.example.toml")).unwrap();
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c.entries.len(), 1);
        assert_eq!(Conf { entries: vec![], ..c }, Conf::default());
    }

    #[test]
    fn bad_values_warn() {
        let (c, w) = parse_toml("max_fps = -3\nrenderer = \"x\"\nfoo = 1\n[[wallpaper]]\npath = \"a.png\"\n").unwrap();
        assert_eq!(w.len(), 4);
        assert_eq!(c, Conf::default());
        assert!(parse_toml("a = ").is_err());
    }

    #[test]
    fn user_hyprpaper_conf() {
        let t = "wallpaper {\n    monitor = eDP-2\n    path = /home/x/a b##1.png\n    fit_mode = contain\n}\n\nipc = on       # açıklama\nsplash = false\nwallpaper = , ~/z.jpg\n";
        let e = parse_hyprpaper(t);
        assert_eq!(e[0], Entry { output: "eDP-2".into(), path: "/home/x/a b#1.png".into(), fit: Fit::Contain });
        assert_eq!(e[1].output, "*");
        assert_eq!(lookup(&e, "HDMI").unwrap().path, home().join("z.jpg"));
        assert!(parse_hyprpaper("wallpaper {\n path = \n}\n}\n=\nwallpaper = x").is_empty());
    }

    #[test]
    fn put_replaces() {
        let e = |o: &str, p: &str| Entry { output: o.into(), path: p.into(), fit: Fit::Cover };
        let mut l = vec![e("*", "/a")];
        put(&mut l, e("A", "/b"));
        put(&mut l, e("A", "/c"));
        assert_eq!(l, [e("*", "/a"), e("A", "/c")]);
        put(&mut l, e("*", "/d"));
        assert_eq!(l, [e("*", "/d")]);
    }

    #[test]
    fn quoting_round_trips() {
        let s = "a\"b\\c\nd ğ";
        let doc = parse(&format!("k = {}", quote(s))).unwrap();
        assert_eq!(doc.get("k").unwrap().value, Value::Str(s.into()));
    }
}

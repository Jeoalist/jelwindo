//! Komut satırı ve açılış.

use jelwindo::log::{self, Level};
use jelwindo::state::{input_config, preferred_modes};
use jelwindo::{Options, RendererPref, Server, error, info, warn};
use jw_config::Config;
use jw_sys::{SignalFd, signal};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

const HELP: &str = "jelwindo: Wayland döşeme compositor'ı

Kullanım: jelwindo [seçenekler]

  --backend auto|drm|nested|headless   auto: WAYLAND_DISPLAY varsa pencere içinde, yoksa ekranda
  --size GxY                           nested/headless boyutu (varsayılan 1280x800); headless'ta her yinelemesi bir ekran
  --config YOL                         ayar dosyası
  --renderer auto|gpu|cpu
  --exit-after SANİYE                  süre dolunca kendiliğinden kapan
  --no-startup                         [startup] komutlarını çalıştırma
  --test-ipc                           IPC'den girdi enjekte etmeye izin ver
  --check-config                       ayarı denetle ve çık
  --log error|warn|info|debug
  --version, --help";

#[derive(Default)]
struct Cli {
    backend: String,
    sizes: Vec<(i32, i32)>,
    config: Option<PathBuf>,
    renderer: Option<RendererPref>,
    exit_after: Option<Duration>,
    no_startup: bool,
    test_ipc: bool,
    check: bool,
    level: Option<Level>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Cli>, String> {
    let mut c = Cli { backend: "auto".into(), ..Cli::default() };
    while let Some(a) = args.next() {
        let (name, inline) = match a.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n.to_string(), Some(v.to_string())),
            _ => (a, None),
        };
        let mut val = || inline.clone().or_else(|| args.next()).ok_or(format!("{name} bir değer ister"));
        match name.as_str() {
            "--backend" => {
                c.backend = val()?;
                if !["auto", "drm", "nested", "headless"].contains(&c.backend.as_str()) {
                    return Err(format!("bilinmeyen arka uç: {}", c.backend));
                }
            }
            "--size" => {
                let v = val()?;
                let p = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                let ok = p.filter(|(w, h)| (64..=16384).contains(w) && (64..=16384).contains(h));
                c.sizes.push(ok.ok_or(format!("geçersiz boyut: {v}"))?);
            }
            "--config" => c.config = Some(val()?.into()),
            "--renderer" => {
                c.renderer = Some(match val()?.as_str() {
                    "auto" => RendererPref::Auto,
                    "gpu" => RendererPref::Gpu,
                    "cpu" => RendererPref::Cpu,
                    v => return Err(format!("bilinmeyen çizici: {v}")),
                })
            }
            "--exit-after" => {
                let v = val()?;
                let s: f64 = v.parse().ok().filter(|s| (0.0..=1e6).contains(s)).ok_or(format!("geçersiz süre: {v}"))?;
                c.exit_after = Some(Duration::from_secs_f64(s));
            }
            "--log" => {
                let v = val()?;
                c.level = Some(Level::parse(&v).ok_or(format!("bilinmeyen günlük düzeyi: {v}"))?);
            }
            "--no-startup" => c.no_startup = true,
            "--test-ipc" => c.test_ipc = true,
            "--check-config" => c.check = true,
            "--version" | "-V" => {
                println!("jelwindo {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(None);
            }
            _ => return Err(format!("bilinmeyen seçenek: {name} (--help)")),
        }
    }
    Ok(Some(c))
}

fn check(path: &std::path::Path) -> ExitCode {
    match Config::load(path) {
        Ok((_, w)) => {
            w.iter().for_each(|w| println!("{}: {w}", path.display()));
            println!("{}: {}", path.display(), if w.is_empty() { "geçerli" } else { "uyarılarla geçerli" });
            if w.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) }
        }
        Err(e) => {
            println!("{}: {e}", path.display());
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let cli = match parse(std::env::args().skip(1)) {
        Ok(Some(c)) => c,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("jelwindo: {e}");
            return ExitCode::from(2);
        }
    };
    let path = cli.config.clone().unwrap_or_else(Config::default_path);
    if cli.check {
        return check(&path);
    }
    log::init(cli.level.unwrap_or(Level::Info), Some(&log::default_path()));
    std::panic::set_hook(Box::new(|p| {
        let trace = std::backtrace::Backtrace::force_capture();
        error!("PANİK: {p}\n{trace}");
    }));
    info!("jelwindo {} başlıyor (pid {})", env!("CARGO_PKG_VERSION"), std::process::id());
    // Panikte de yığın çözülür: arka uç düşerken konsolu ve logind denetimini geri verir.
    match std::panic::catch_unwind(|| run(cli, path)) {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e)) => {
            error!("{e}");
            ExitCode::FAILURE
        }
        Err(_) => ExitCode::from(101),
    }
}

/// `auto`, bir Wayland oturumunun içindeyken asla ekrana (DRM) el uzatmaz.
fn backend_kind(arg: &str, nested: bool) -> &str {
    match arg {
        "auto" if nested => "nested",
        "auto" => "drm",
        k => k,
    }
}

fn run(cli: Cli, path: PathBuf) -> Result<(), String> {
    // Sinyaller, sürücü kitaplıkları iş parçacığı açmadan önce bloklanmalı.
    let signals = SignalFd::new(&[signal::SIGINT, signal::SIGTERM, signal::SIGHUP]).map_err(|e| format!("signalfd: {e}"))?;
    if let Err(e) = jw_sys::raise_nofile_limit() {
        warn!("açık dosya sınırı yükseltilemedi: {e}");
    }
    let (cfg, errors) = match Config::load_or_create(&path) {
        Ok((c, w)) => (c, w.iter().map(|w| w.to_string()).collect()),
        Err(e) => {
            // Bozuk ayarla oturumsuz kalmaktansa yerleşik ayarla aç.
            error!("ayar okunamadı, yerleşik ayar kullanılıyor: {e}");
            (Config::builtin(), vec![e.to_string()])
        }
    };
    errors.iter().for_each(|w: &String| warn!("ayar: {w}"));

    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute());
    let runtime_dir = runtime_dir.ok_or("XDG_RUNTIME_DIR tanımlı değil")?;
    let nested = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        || std::env::var_os("WAYLAND_SOCKET").is_some_and(|v| !v.is_empty());
    let kind = backend_kind(&cli.backend, nested);
    info!("arka uç: {kind}, ayar: {}", path.display());
    let mut sizes = cli.sizes;
    if sizes.is_empty() {
        sizes.push((1280, 800));
    }
    let (w, h) = sizes[0];
    let (backend, name) = match kind {
        "drm" => (jw_backend::open_drm(&input_config(&cfg), &preferred_modes(&cfg)), "drm"),
        "nested" => (jw_backend::open_nested(w, h), "wayland"),
        _ => (jw_backend::open_headless(&sizes), "headless"),
    };
    let backend = backend.map_err(|e| format!("arka uç açılamadı ({kind}): {e}"))?;
    let opts = Options {
        config: path,
        runtime_dir,
        renderer: cli.renderer.unwrap_or(RendererPref::Auto),
        test_ipc: cli.test_ipc,
        backend_name: name,
        startup: !cli.no_startup,
        exit_after: cli.exit_after,
    };
    let mut s = Server::new(opts, cfg, errors, backend, Some(signals)).map_err(|e| format!("sunucu açılamadı: {e}"))?;
    s.run().map_err(|e| format!("olay döngüsü: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Option<Cli>, String> {
        parse(s.split_whitespace().map(String::from))
    }

    #[test]
    fn command_line() {
        let c = p("--backend headless --size=800x600 --exit-after 1.5 --renderer cpu --test-ipc").unwrap().unwrap();
        assert_eq!((c.backend.as_str(), &c.sizes[..], c.test_ipc), ("headless", &[(800, 600)][..], true));
        assert_eq!((c.exit_after, c.renderer), (Some(Duration::from_millis(1500)), Some(RendererPref::Cpu)));
        for bad in ["--size 0x5", "--backend x11", "--exit-after -1", "--exit-after nan", "--config", "--foo", "foo"] {
            assert!(p(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn auto_never_picks_drm_inside_a_session() {
        assert_eq!(backend_kind("auto", true), "nested");
        assert_eq!(backend_kind("auto", false), "drm");
        assert_eq!(backend_kind("headless", true), "headless");
    }
}

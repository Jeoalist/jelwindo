//! Günlük: stderr ve `$XDG_STATE_HOME/jelwindo/jelwindo.log`. TTY'de ekran kararsa bile neden dosyada kalır.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

impl Level {
    pub fn parse(s: &str) -> Option<Level> {
        Some(match s {
            "error" => Level::Error,
            "warn" => Level::Warn,
            "info" => Level::Info,
            "debug" | "trace" => Level::Debug,
            _ => return None,
        })
    }
}

static LEVEL: AtomicU8 = AtomicU8::new(Level::Warn as u8);
static SINK: Mutex<Option<(File, u64)>> = Mutex::new(None);
/// Dosya bu boyu aşınca yazım durur: hatalı bir istemci diski dolduramasın.
const MAX_FILE: u64 = 32 << 20;

/// `$XDG_STATE_HOME/jelwindo/jelwindo.log`, yoksa `~/.local/state/...`.
pub fn default_path() -> PathBuf {
    let base = match std::env::var_os("XDG_STATE_HOME").map(PathBuf::from) {
        Some(p) if p.is_absolute() => p,
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state"),
    };
    base.join("jelwindo/jelwindo.log")
}

/// Eski dosyayı bir kez `.old` yapar ve yenisini açar.
pub fn init(level: Level, file: Option<&Path>) {
    LEVEL.store(level as u8, Relaxed);
    let Some(path) = file else { return };
    let open = || -> std::io::Result<File> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        if path.exists() {
            std::fs::rename(path, path.with_extension("log.old"))?;
        }
        File::create(path)
    };
    match open() {
        Ok(f) => *SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some((f, 0)),
        Err(e) => write(Level::Warn, format_args!("günlük dosyası açılamadı ({}): {e}", path.display())),
    }
}

pub fn enabled(l: Level) -> bool {
    l as u8 <= LEVEL.load(Relaxed)
}

pub fn write(l: Level, args: std::fmt::Arguments) {
    if !enabled(l) {
        return;
    }
    let t = jw_sys::now_ns() / 1_000_000;
    let tag = ["HATA", "UYARI", "bilgi", "ayrıntı"][l as usize];
    let line = format!("[{}.{:03}] {tag}: {args}\n", t / 1000, t % 1000);
    // eprintln! stderr kapalıyken panikler.
    let _ = std::io::stderr().write_all(line.as_bytes());
    if let Some((f, n)) = SINK.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
        && *n < MAX_FILE
    {
        *n += line.len() as u64;
        let _ = f.write_all(line.as_bytes());
    }
}

#[macro_export]
macro_rules! error { ($($a:tt)*) => { $crate::log::write($crate::log::Level::Error, format_args!($($a)*)) } }
#[macro_export]
macro_rules! warn { ($($a:tt)*) => { $crate::log::write($crate::log::Level::Warn, format_args!($($a)*)) } }
#[macro_export]
macro_rules! info { ($($a:tt)*) => { $crate::log::write($crate::log::Level::Info, format_args!($($a)*)) } }
#[macro_export]
macro_rules! debug { ($($a:tt)*) => { $crate::log::write($crate::log::Level::Debug, format_args!($($a)*)) } }

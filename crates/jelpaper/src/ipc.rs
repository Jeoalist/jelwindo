//! Denetim soketi. İstek: NUL ile ayrılmış alanlar, sonra yazma ucu kapanır. Yanıt: `+` ya da `-` ve metin.

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const MAX_REQUEST: usize = 64 * 1024;

fn runtime() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default().into()
}

pub fn path() -> io::Result<PathBuf> {
    let display = crate::wl::display_path()?;
    let name = display.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok(runtime().join(format!("jelpaper-{name}.sock")))
}

/// Hyprland'in (ya da jelwindo'nun) örnek dizinindeki hyprpaper soketi.
pub fn hyprpaper_path() -> Option<PathBuf> {
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|s| !s.is_empty())?;
    let dir = runtime().join("hypr").join(sig);
    dir.is_dir().then(|| dir.join(".hyprpaper.sock"))
}

/// `Ok(None)`: soketi dinleyen canlı bir süreç var.
pub fn listen(path: &Path) -> io::Result<Option<UnixListener>> {
    if UnixStream::connect(path).is_ok() {
        return Ok(None);
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let l = UnixListener::bind(path)?;
    l.set_nonblocking(true)?;
    Ok(Some(l))
}

/// CLI ucu. `Err`: daemon'a ulaşılamadı.
pub fn request(fields: &[String]) -> io::Result<Result<String, String>> {
    let mut s = UnixStream::connect(path()?)?;
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    s.write_all(fields.join("\0").as_bytes())?;
    s.shutdown(std::net::Shutdown::Write)?;
    let mut r = String::new();
    s.read_to_string(&mut r)?;
    Ok(match r.strip_prefix('+') {
        Some(t) => Ok(t.into()),
        None => Err(r.strip_prefix('-').unwrap_or("daemon yanıt vermeden kapandı").into()),
    })
}

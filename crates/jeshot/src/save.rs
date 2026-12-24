//! Kayıt yeri ve dosya adı.

use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Baştaki `~` ev dizini olur: ayar dosyasından gelen değerleri kabuk açmamış olabilir.
fn expand(p: &OsStr, home: Option<&OsStr>) -> PathBuf {
    match (p.as_bytes(), home) {
        (b"~", Some(h)) => h.into(),
        ([b'~', b'/', rest @ ..], Some(h)) => Path::new(h).join(OsStr::from_bytes(rest)),
        _ => p.into(),
    }
}

/// `-o`, `$JESHOT_DIR`, `$HYPRSHOT_DIR`, `$XDG_PICTURES_DIR`, `~/Pictures`; boş değişken yok sayılır.
pub fn directory(arg: Option<&OsStr>, env: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, String> {
    let env = |k: &str| env(k).filter(|v| !v.is_empty());
    let home = env("HOME");
    let found = arg
        .map(OsString::from)
        .or_else(|| ["JESHOT_DIR", "HYPRSHOT_DIR", "XDG_PICTURES_DIR"].into_iter().find_map(env));
    match (found, &home) {
        (Some(d), _) => Ok(expand(&d, home.as_deref())),
        (None, Some(h)) => Ok(Path::new(h).join("Pictures")),
        (None, None) => Err("kayıt dizini bilinmiyor: HOME tanımlı değil, -o DİZİN verin".into()),
    }
}

/// `n`: aynı adda dosya varsa 2, 3... eki.
fn file_name(t: [i32; 6], n: u32) -> String {
    let [y, mo, d, h, mi, s] = t;
    let suffix = if n > 1 { format!("-{n}") } else { String::new() };
    format!("{y:04}-{mo:02}-{d:02}-{h:02}{mi:02}{s:02}_jeshot{suffix}.png")
}

/// Dizini gerekirse açar ve yazar; var olan dosyaya dokunmaz. Mutlak yolu döner.
pub fn save(dir: &Path, png: &[u8]) -> Result<PathBuf, String> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let t = jw_sys::local_time(now).map_err(|e| format!("yerel saat: {e}"))?;
    save_at(dir, png, t)
}

fn save_at(dir: &Path, png: &[u8], t: [i32; 6]) -> Result<PathBuf, String> {
    let e = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let dir = std::path::absolute(dir).map_err(|x| e(dir, x))?;
    std::fs::create_dir_all(&dir).map_err(|x| e(&dir, x))?;
    for n in 1..10_000 {
        let path = dir.join(file_name(t, n));
        let mut f = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => f,
            Err(x) if x.kind() == ErrorKind::AlreadyExists => continue,
            Err(x) => return Err(e(&path, x)),
        };
        return match f.write_all(png) {
            Ok(()) => Ok(path),
            Err(x) => {
                // Disk doldu: yarım dosya bırakma.
                let _ = std::fs::remove_file(&path);
                Err(e(&path, x))
            }
        };
    }
    Err(format!("{}: boş dosya adı bulunamadı", dir.display()))
}

/// Bildirim gövdesi işaretleme (Pango) olarak okunur.
pub fn escape(p: &Path) -> OsString {
    let mut out = Vec::new();
    for b in p.as_os_str().as_bytes() {
        match b {
            b'&' => out.extend(b"&amp;"),
            b'<' => out.extend(b"&lt;"),
            b'>' => out.extend(b"&gt;"),
            b => out.push(*b),
        }
    }
    OsString::from_vec(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_order() {
        let all = [("JESHOT_DIR", "/j"), ("HYPRSHOT_DIR", "~/ekranresmikayıtları"), ("XDG_PICTURES_DIR", "/x"), ("HOME", "/home/u")];
        let dir = |arg: Option<&str>, from: usize| {
            let env = |k: &str| all[from..].iter().find(|e| e.0 == k).map(|e| e.1.into());
            directory(arg.map(OsStr::new), env).map(|p| p.to_str().unwrap().to_string())
        };
        assert_eq!(dir(Some("~/a b"), 0).unwrap(), "/home/u/a b");
        assert_eq!(dir(None, 0).unwrap(), "/j");
        assert_eq!(dir(None, 1).unwrap(), "/home/u/ekranresmikayıtları");
        assert_eq!(dir(None, 2).unwrap(), "/x");
        assert_eq!(dir(None, 3).unwrap(), "/home/u/Pictures");
        assert!(dir(None, 4).is_err());
        // Boş değişken tanımsız sayılır; "~ad" başka kullanıcıdır, açılmaz.
        let env = |k: &str| Some(if k == "HOME" { "/h".into() } else { OsString::new() });
        assert_eq!(directory(None, env).unwrap(), Path::new("/h/Pictures"));
        assert_eq!(expand(OsStr::new("~ad/x"), Some(OsStr::new("/h"))), Path::new("~ad/x"));
        assert_eq!(expand(OsStr::new("~"), Some(OsStr::new("/h"))), Path::new("/h"));
    }

    #[test]
    fn names_never_collide() {
        let t = [2026, 3, 7, 9, 5, 1];
        assert_eq!(file_name(t, 1), "2026-03-07-090501_jeshot.png");
        let root = std::env::temp_dir().join(format!("jeshot-save-{}", std::process::id()));
        let dir = root.join("yok/derin dizin");
        let paths: Vec<_> = (0..3u8).map(|i| save_at(&dir, &[i], t).unwrap()).collect();
        assert!(paths[1].ends_with("2026-03-07-090501_jeshot-2.png") && paths[2].ends_with("2026-03-07-090501_jeshot-3.png"));
        for (i, p) in paths.iter().enumerate() {
            assert_eq!(std::fs::read(p).unwrap(), [i as u8]);
        }
        // Dizin yerinde dosya varsa açık hata.
        assert!(save_at(&paths[0], &[], t).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn markup_is_escaped() {
        assert_eq!(escape(Path::new("/a&b/<c>")), "/a&amp;b/&lt;c&gt;");
    }
}

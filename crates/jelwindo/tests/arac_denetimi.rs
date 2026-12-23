//! Test araçlarının kendi denetimi: istemci, bizim sunucudan bağımsız bir compositor'da (weston, headless) denenir.
//! weston kurulu değilse atlanır.

mod common;
use common::{Client, J};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Kill(Child, std::path::PathBuf);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

#[test]
fn client_maps_window_and_popup_on_weston() {
    let dir = std::env::temp_dir().join(format!("jww{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let r = Command::new("weston")
        .args(["--backend=headless", "--no-config", "--socket=wayland-t", "--idle-time=0"])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &dir)
        .env("XDG_RUNTIME_DIR", &dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(child) = r else {
        eprintln!("weston yok, atlandı");
        return;
    };
    let _k = Kill(child, dir.clone());
    let end = Instant::now() + Duration::from_secs(10);
    let sock = loop {
        if let Ok(s) = UnixStream::connect(dir.join("wayland-t")) {
            break s;
        }
        assert!(Instant::now() < end, "weston açılmadı");
        std::thread::sleep(Duration::from_millis(20));
    };
    let c = Client::new(sock);
    let wait = |what: &str, f: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(5);
        while !f() {
            c.pump();
            if let Some(e) = c.last(1, "error", |e| format!("{:?}", e.args)) {
                panic!("{what}: protokol hatası {e}");
            }
            assert!(!c.is_closed() && Instant::now() < end, "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let cb = c.sync();
    wait("sync", &|| c.has(cb, "done"));
    let w = c.toplevel("deneme", 0xff0000);
    wait("pencere", &|| c.drawn(w).is_some());
    let p = c.popup(w, (10, 10, 50, 20), (120, 80), 0, None, 0xffffff);
    wait("popup", &|| c.drawn(p) == Some((120, 80)));
    assert_eq!(c.last(c.role(p), "configure", |e| (e.i(0), e.i(1))), Some((10, 30)));
    let cb = c.sync();
    wait("son sync", &|| c.has(cb, "done"));
}

#[test]
fn json_reader() {
    let j = J::parse(r#" {"a": [1, -2.5, "x\"\u0131"], "b": {"c": true, "d": null}} "#).unwrap();
    assert_eq!(j.get("a").at(1), J::Num(-2.5));
    assert_eq!(j.get("a").at(2).str(), "x\"ı");
    assert!(j.get("b").get("c").truthy() && !j.get("b").get("d").truthy());
    assert!(J::parse("[1,]").is_none() && J::parse("{\"a\":1").is_none() && J::parse("[] x").is_none());
}

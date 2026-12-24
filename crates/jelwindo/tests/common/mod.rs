//! Ortak test araçları: sunucu başlatıcı (`Srv`), küçük Wayland istemcisi (`Client`), JSON okuyucu.
#![allow(dead_code)]

pub mod client;
pub mod json;

pub use client::Client;
pub use json::J;

use std::cell::RefCell;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

pub const W: i32 = 1200;
pub const H: i32 = 800;
pub const GAP_OUT: i32 = 10;
pub const GAP_IN: i32 = 5;
pub const BORDER: i32 = 2;
/// Tek pencerenin kenarlık içi başlangıcı.
pub const EDGE: i32 = GAP_OUT + BORDER;

pub const ACTIVE: u32 = 0x00ff00;
pub const INACTIVE: u32 = 0x0000ff;
pub const BACKGROUND: u32 = 0x101820;

pub mod key {
    pub const ESC: u32 = 1;
    pub const K1: u32 = 2;
    pub const K2: u32 = 3;
    pub const BACKSPACE: u32 = 14;
    pub const Q: u32 = 16;
    pub const A: u32 = 30;
    pub const B: u32 = 48;
    pub const CTRL: u32 = 29;
    pub const SHIFT: u32 = 42;
    pub const ALT: u32 = 56;
    pub const SUPER: u32 = 125;
}

/// Testlerin ayarı. `general` ve `tail` ile değiştirilir; `@DIR@` geçici dizindir.
pub fn config(general: &str, tail: &str) -> String {
    let general = if general.is_empty() {
        format!("gaps_in = {GAP_IN}\ngaps_out = {GAP_OUT}\nborder_size = {BORDER}\nfocus_follows_mouse = true")
    } else {
        general.to_string()
    };
    // X11 istenmeyen testte ekran numarası, kilit ve soket ayrılmasın.
    let x11 = if tail.contains("[xwayland]") { "" } else { "[xwayland]\nenabled = false" };
    format!(
        r##"[general]
{general}
background = "#101820"
[colors]
active_border = "#00ff00"
inactive_border = "#0000ff"
[[output]]
name = "*"
scale = 1.0
{x11}
[startup]
commands = []
[[bind]]
key = "SUPER+Q"
action = "exec"
arg = "echo calisti >> @DIR@/isaret"
[[bind]]
key = "SUPER+1"
action = "workspace"
arg = "1"
[[bind]]
key = "SUPER+2"
action = "workspace"
arg = "2"
[[bind]]
key = "SUPER+SHIFT+2"
action = "movetoworkspace"
arg = "2"
{tail}
"##
    )
}

pub struct Srv {
    child: RefCell<Child>,
    pub dir: PathBuf,
    ipc: PathBuf,
    pub display: PathBuf,
    clients: RefCell<Vec<Client>>,
}

/// Sunucu ikilisi. Başka crate'in testleri (jeshot) `Srv`'den önce kendisi atar; cargo yolu yalnızca burada verir.
pub static SERVER_BIN: OnceLock<PathBuf> = OnceLock::new();
static SEQ: AtomicU32 = AtomicU32::new(0);

impl Srv {
    pub fn start() -> Srv {
        Srv::with(&config("", ""), &[])
    }

    /// Sunucuyu özel dizinlerle, temiz ortamda ve headless başlatır.
    pub fn with(cfg: &str, extra: &[&str]) -> Srv {
        Srv::with_env(cfg, extra, &[])
    }

    pub fn with_env(cfg: &str, extra: &[&str], env: &[(&str, &str)]) -> Srv {
        let dir = std::env::temp_dir().join(format!("jwt{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
        for d in ["run", "config/jelwindo", "state", "cache", "home"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        fs::set_permissions(dir.join("run"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(dir.join("config/jelwindo/config.toml"), cfg.replace("@DIR@", dir.to_str().unwrap())).unwrap();
        let log = fs::File::create(dir.join("log")).unwrap();
        let bin = SERVER_BIN.get_or_init(|| match option_env!("CARGO_BIN_EXE_jelwindo") {
            Some(p) => p.into(),
            None => panic!("SERVER_BIN atanmadı"),
        });
        let child = Command::new(bin)
            .args(["--backend", "headless", "--test-ipc"])
            // `--size` yinelenince her biri ayrı ekrandır; kendi boyutunu veren testte varsayılan eklenmez.
            .args(if extra.contains(&"--size") { vec![] } else { vec!["--size".into(), format!("{W}x{H}")] })
            .args(["--renderer", &std::env::var("JW_TEST_RENDERER").unwrap_or_else(|_| "cpu".into())])
            .arg("--config")
            .arg(dir.join("config/jelwindo/config.toml"))
            .args(extra)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", dir.join("home"))
            .env("XDG_RUNTIME_DIR", dir.join("run"))
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_STATE_HOME", dir.join("state"))
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env("JW_X11_LOCK_DIR", &dir)
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .expect("jelwindo başlatılamadı");
        // Önce Srv kurulur: aşağıdaki bir panik de süreci öldürür ve günlüğü basar.
        let mut s = Srv {
            child: RefCell::new(child),
            dir,
            ipc: PathBuf::new(),
            display: PathBuf::new(),
            clients: RefCell::new(Vec::new()),
        };
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let wl = find(&s.dir.join("run"), |n| n.starts_with("wayland-") && !n.ends_with(".lock"));
            let hy = find(&s.dir.join("run/hypr"), |_| true).map(|d| d.join(".socket.sock"));
            if let (Some(wl), Some(hy)) = (wl, hy) {
                if hy.exists() {
                    (s.display, s.ipc) = (wl, hy);
                    return s;
                }
            }
            if let Some(st) = s.child.borrow_mut().try_wait().unwrap() {
                panic!("sunucu açılışta çıktı: {st}");
            }
            assert!(Instant::now() < end, "sunucu soketleri açılmadı");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn log(&self) -> String {
        fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }

    pub fn write_config(&self, text: &str) {
        let p = self.dir.join("config/jelwindo/config.toml");
        fs::write(p, text.replace("@DIR@", self.dir.to_str().unwrap())).unwrap();
    }

    /// Kısayolun `isaret` dosyasına kaç kez yazdığı.
    pub fn marks(&self) -> usize {
        fs::read_to_string(self.dir.join("isaret")).map_or(0, |s| s.lines().count())
    }

    pub fn connect_raw(&self) -> UnixStream {
        UnixStream::connect(&self.display).expect("Wayland soketine bağlanılamadı")
    }

    /// Bağlanır, global listesini alır. İstemci `wait` sırasında kendiliğinden işlenir.
    pub fn client(&self) -> Client {
        let c = Client::new(self.connect_raw());
        self.clients.borrow_mut().push(c.clone());
        self.sync(&c);
        // Sessizce CPU'ya düşen sunucuyla GPU denenmiş sayılmaz.
        if std::env::var("JW_TEST_RENDERER").is_ok_and(|r| r == "gpu") {
            assert!(self.log().contains("çizim: GPU"), "GPU ile çizilmiyor");
        }
        c
    }

    /// Bağlantıyı kapatır (istemcinin ölümü).
    pub fn kill_client(&self, c: Client) {
        self.clients.borrow_mut().retain(|x| !x.same(&c));
        c.close();
    }

    pub fn pump(&self) {
        for c in self.clients.borrow().iter() {
            c.pump();
        }
    }

    /// Koşul sağlanana kadar tüm istemcileri işler; 5 sn sonra test düşer.
    #[track_caller]
    pub fn wait(&self, what: &str, mut cond: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            self.pump();
            if cond() {
                return;
            }
            self.assert_alive();
            assert!(Instant::now() < end, "zaman aşımı: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// "Olmamalı" denetimleri için: istemcileri işleyerek bekler.
    pub fn idle(&self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.pump();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[track_caller]
    pub fn sync(&self, c: &Client) {
        let cb = c.sync();
        self.wait("wl_display.sync", || c.has(cb, "done"));
    }

    pub fn try_ipc(&self, req: &str) -> std::io::Result<String> {
        let mut s = UnixStream::connect(&self.ipc)?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        s.write_all(req.as_bytes())?;
        let mut out = Vec::new();
        s.read_to_end(&mut out)?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    #[track_caller]
    pub fn ipc(&self, req: &str) -> String {
        self.try_ipc(req).unwrap_or_else(|e| panic!("IPC '{req}': {e}"))
    }

    #[track_caller]
    pub fn ok(&self, req: &str) {
        let r = self.ipc(req);
        assert_eq!(r.trim(), "ok", "IPC '{req}'");
    }

    #[track_caller]
    pub fn json(&self, req: &str) -> J {
        let t = self.ipc(&format!("j/{req}"));
        J::parse(&t).unwrap_or_else(|| panic!("'{req}' geçersiz JSON döndü: {t}"))
    }

    #[track_caller]
    pub fn key(&self, code: u32, down: bool) {
        self.ok(&format!("test key {code} {}", down as u8));
    }
    /// Sırayla basar, ters sırayla bırakır.
    #[track_caller]
    pub fn chord(&self, codes: &[u32]) {
        codes.iter().for_each(|c| self.key(*c, true));
        codes.iter().rev().for_each(|c| self.key(*c, false));
    }
    #[track_caller]
    pub fn point(&self, x: i32, y: i32) {
        self.ok(&format!("test motionabs {x} {y}"));
    }
    #[track_caller]
    pub fn click(&self) {
        self.ok("test button 272 1");
        self.ok("test button 272 0");
    }

    /// Pencerenin (x, y, w, h) içeriği; kenarlık hariç.
    #[track_caller]
    pub fn rect(&self, class: &str) -> Option<(i32, i32, i32, i32)> {
        let c = self.info(class)?;
        let (a, s) = (c.get("at"), c.get("size"));
        Some((a.at(0).int(), a.at(1).int(), s.at(0).int(), s.at(1).int()))
    }
    #[track_caller]
    pub fn info(&self, class: &str) -> Option<J> {
        self.json("clients").arr().iter().find(|c| c.get("class").str() == class).cloned()
    }
    #[track_caller]
    pub fn active(&self) -> String {
        self.json("activewindow").get("class").str().to_string()
    }

    /// Pencere açar ve son boyutunda çizilmesini bekler.
    #[track_caller]
    pub fn window(&self, c: &Client, app: &str, color: u32) -> u32 {
        let w = c.toplevel(app, color);
        self.wait(&format!("'{app}' eşlensin"), || self.settled(c, w, app));
        w
    }
    /// Sunucunun bildirdiği boyut ile istemcinin çizdiği boyut aynı mı?
    #[track_caller]
    pub fn settled(&self, c: &Client, surf: u32, app: &str) -> bool {
        self.rect(app).is_some_and(|r| Some((r.2, r.3)) == c.drawn(surf))
    }

    /// Ekranın görüntüsü; sunucu yakalamayı reddederse None.
    #[track_caller]
    pub fn capture(&self) -> Option<Shot> {
        let c = Client::new(self.connect_raw());
        self.clients.borrow_mut().push(c.clone());
        self.sync(&c);
        let f = c.capture_output();
        self.wait("screencopy tampon bilgisi", || c.has(f, "buffer") || c.has(f, "failed"));
        if c.has(f, "buffer") {
            c.copy_frame(f);
            self.wait("screencopy karesi", || c.has(f, "ready") || c.has(f, "failed"));
        }
        let s = c.shot(f);
        self.kill_client(c);
        s
    }
    #[track_caller]
    pub fn pixel(&self, x: i32, y: i32) -> u32 {
        self.capture().expect("ekran yakalama reddedildi").at(x, y)
    }
    /// Piksel beklenen renge ulaşana kadar bekler (kare çizimi gecikebilir).
    #[track_caller]
    pub fn wait_pixel(&self, x: i32, y: i32, rgb: u32, what: &str) {
        let mut last = 0;
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            last = self.pixel(x, y);
            if last == rgb {
                return;
            }
            self.idle(10);
        }
        panic!("{what}: ({x},{y}) pikseli {last:06x}, beklenen {rgb:06x}");
    }

    #[track_caller]
    pub fn assert_alive(&self) {
        if let Some(st) = self.child.borrow_mut().try_wait().unwrap() {
            panic!("sunucu öldü: {st}");
        }
    }
    /// SIGTERM: düzgün kapanış.
    pub fn pid(&self) -> u32 {
        self.child.borrow().id()
    }
    pub fn terminate(&self) {
        kill("-TERM", self.child.borrow().id() as i64);
    }
    pub fn wait_exit(&self, max: Duration) -> Option<ExitStatus> {
        let end = Instant::now() + max;
        while Instant::now() < end {
            if let Some(s) = self.child.borrow_mut().try_wait().unwrap() {
                return Some(s);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// Yeni ve düzgün bir istemci pencere açıp kapatabiliyor mu?
    #[track_caller]
    pub fn assert_healthy(&self) {
        self.assert_alive();
        let c = self.client();
        let w = self.window(&c, "saglik", 0x123456);
        c.destroy_toplevel(w);
        self.wait("sağlık penceresi kapansın", || self.rect("saglik").is_none());
        self.kill_client(c);
    }
}

impl Drop for Srv {
    fn drop(&mut self) {
        // Yalnızca kendi başlattığımız süreç.
        let mut c = self.child.borrow_mut();
        let _ = c.kill();
        let _ = c.wait();
        if std::thread::panicking() {
            let l = self.log();
            let from = l.lines().count().saturating_sub(40);
            eprintln!("--- sunucu günlüğünün sonu ---");
            l.lines().skip(from).for_each(|x| eprintln!("{x}"));
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub struct Shot {
    pub w: i32,
    pub h: i32,
    pub stride: usize,
    pub data: Vec<u8>,
}
impl Shot {
    /// 0xRRGGBB
    pub fn at(&self, x: i32, y: i32) -> u32 {
        let i = y as usize * self.stride + x as usize * 4;
        self.data[i] as u32 | (self.data[i + 1] as u32) << 8 | (self.data[i + 2] as u32) << 16
    }
    pub fn contains(&self, rgb: u32) -> bool {
        (0..self.h).any(|y| (0..self.w).any(|x| self.at(x, y) == rgb))
    }
}

pub fn kill(sig: &str, pid: i64) {
    assert!(pid > 1 && Command::new("kill").args([sig, &pid.to_string()]).status().unwrap().success());
}

fn find(dir: &Path, ok: impl Fn(&str) -> bool) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().find(|e| ok(&e.file_name().to_string_lossy())).map(|e| e.path())
}

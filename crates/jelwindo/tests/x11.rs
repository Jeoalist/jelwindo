//! X11 programları: gerçek `xwayland-satellite` ve Xwayland, küçük bir X11 istemcisiyle.
//!
//! Yalnızca `scripts/test-env.sh` içinde çalışır (orada /tmp/.X11-unix özeldir). Program yoksa "ATLANDI" yazıp geçer;
//! başka bir ikili `JW_TEST_SATELLITE` ile verilir.

mod common;
use common::*;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn skip(why: &str) {
    // Makrolar geçen testte yutulur; doğrudan yazılan görünür.
    let _ = writeln!(std::io::stderr(), "ATLANDI: X11 testleri ({why})");
}
fn in_path(name: &str) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|d| d.join(name).is_file())
}
fn ready() -> bool {
    if std::env::var_os("JW_TEST_ENV").is_none() {
        skip("scripts/test-env.sh dışında");
    } else if !in_path("Xwayland") {
        skip("Xwayland yok");
    } else {
        return true;
    }
    false
}
/// Gerçek satellite'in yolu.
fn satellite() -> Option<String> {
    if !ready() {
        return None;
    }
    let p = std::env::var("JW_TEST_SATELLITE").unwrap_or_else(|_| "xwayland-satellite".into());
    if if p.contains('/') { PathBuf::from(&p).is_file() } else { in_path(&p) } {
        return Some(p);
    }
    skip("xwayland-satellite yok; yolu JW_TEST_SATELLITE ile verilebilir");
    None
}
fn cfg(path: &str, tail: &str) -> String {
    config("", &format!("[xwayland]\npath = \"{path}\"\n{tail}"))
}

/// Dosya soketi ve kilit.
fn files(s: &Srv) -> Option<(u32, PathBuf, PathBuf)> {
    let sig = fs::read_dir(s.dir.join("run/hypr")).ok()?.flatten().next()?.path();
    let n: u32 = fs::read_to_string(sig.join("x11-display")).ok()?.trim().strip_prefix(':')?.parse().ok()?;
    Some((n, format!("/tmp/.X11-unix/X{n}").into(), s.dir.join(format!(".X{n}-lock"))))
}

/// X11 iletişim kuralının testlere yeten kadarı (küçük uçlu).
struct X {
    s: UnixStream,
    base: u32,
    next: u32,
    root: u32,
    visual: u32,
}
impl X {
    fn open(path: &PathBuf) -> std::io::Result<X> {
        let mut s = UnixStream::connect(path)?;
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        s.write_all(&[b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0])?;
        let mut h = [0; 8];
        s.read_exact(&mut h)?;
        assert_eq!(h[0], 1, "X sunucusu bağlantıyı reddetti");
        let mut b = vec![0; u16::from_le_bytes([h[6], h[7]]) as usize * 4];
        s.read_exact(&mut b)?;
        let u32_at = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let screen = 32 + (u16::from_le_bytes([b[16], b[17]]) as usize).next_multiple_of(4) + b[21] as usize * 8;
        Ok(X { base: u32_at(4), next: 0, root: u32_at(screen), visual: u32_at(screen + 32), s })
    }
    fn req(&mut self, op: u8, data: u8, body: &[u8]) {
        let len = (4 + body.len().next_multiple_of(4)) as u16 / 4;
        let mut m = vec![op, data];
        m.extend(len.to_le_bytes());
        m.extend(body);
        m.resize(len as usize * 4, 0);
        self.s.write_all(&m).unwrap();
    }
    /// Tek renk, tuş ve düğme dinleyen pencere.
    fn window(&mut self, class: &str, rgb: u32, over: bool, r: (i16, i16, u16, u16)) -> u32 {
        self.next += 1;
        let id = self.base + self.next;
        let mut b = [id, self.root].map(u32::to_le_bytes).concat();
        b.extend([r.0 as u16, r.1 as u16, r.2, r.3, 0, 1].iter().flat_map(|v| v.to_le_bytes()));
        // Arka plan, override-redirect, olay maskesi (KeyPress | ButtonPress).
        b.extend([self.visual, 0x2 | 0x200 | 0x800, rgb, over as u32, 0x1 | 0x4].iter().flat_map(|v| v.to_le_bytes()));
        self.req(1, 0, &b);
        // WM_CLASS (67), STRING (31)
        let v = format!("{class}\0{class}\0");
        let mut b = [id, 67, 31, 8, v.len() as u32].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        b.extend(v.as_bytes());
        self.req(18, 0, &b);
        self.req(8, 0, &id.to_le_bytes());
        id
    }
    /// Beklenen olay gelene kadar okur; olayın `detail` baytı.
    fn event(&mut self, code: u8) -> u8 {
        loop {
            let mut e = [0; 32];
            self.s.read_exact(&mut e).unwrap_or_else(|x| panic!("X11 olayı {code} gelmedi: {x}"));
            assert_ne!(e[0], 0, "X11 hatası: {e:?}");
            if e[0] & 0x7f == code {
                return e[1];
            }
        }
    }
}

#[test]
fn windows_keys_popups_and_cleanup() {
    let Some(sat) = satellite() else { return };
    let rule = "[[rule]]\napp_id = \"^steam_app_1$\"\nfullscreen = true\n";
    let s = Srv::with(&cfg(&sat, rule), &[]);
    let (n, sock, lock) = files(&s).expect("DISPLAY ayrılmadı");
    assert!(sock.exists() && lock.exists());
    s.ok("dispatch exec echo $DISPLAY > @D@".replace("@D@", s.dir.join("d").to_str().unwrap()).as_str());
    s.wait("DISPLAY çocukta", || fs::read_to_string(s.dir.join("d")).is_ok_and(|d| d == format!(":{n}\n")));
    s.idle(100);
    assert!(!s.log().contains("satellite başladı"), "X11 istemcisi yokken başladı");

    let mut x = X::open(&sock).unwrap();
    x.window("eski", 0xc04080, false, (0, 0, 300, 200));
    s.wait("X11 penceresi", || s.rect("eski") == Some((EDGE, EDGE, W - 2 * EDGE, H - 2 * EDGE)));
    s.wait_pixel(600, 400, 0xc04080, "X11 penceresi karoyu doldurur");
    assert!(s.info("eski").unwrap().get("xwayland").truthy());
    s.point(300, 300);
    s.wait("odak", || s.active() == "eski");
    s.click();
    assert_eq!(x.event(4), 1);
    s.key(key::A, true);
    s.key(key::A, false);
    assert_eq!(x.event(2), key::A as u8 + 8);

    // Menü: pencere yöneticisinden geçmez, istediği yerde ve üstte açılır; listede görünmez. X11 penceresi kendini
    // (0, 0)'da bilir, menü onun içine göre yerleşir.
    x.window("menu", 0x20c0f0, true, (400, 300, 200, 100));
    s.wait_pixel(500, 350, 0x20c0f0, "menü");
    assert!(s.info("menu").is_none());
    let around = [EDGE + 399, EDGE + 400, EDGE + 599, EDGE + 600].map(|x| s.pixel(x, 350));
    assert_eq!(around, [0xc04080, 0x20c0f0, 0x20c0f0, 0xc04080]);

    let mut g = X::open(&sock).unwrap();
    g.window("steam_app_1", 0x406080, false, (0, 0, 640, 480));
    s.wait("kural X11 sınıfıyla eşleşir", || s.rect("steam_app_1") == Some((0, 0, W, H)));
    s.wait_pixel(2, 2, 0x406080, "tam ekran");
    s.assert_healthy();

    s.terminate();
    assert!(s.wait_exit(Duration::from_secs(5)).expect("kapanmadı").success());
    assert!(!sock.exists() && !lock.exists(), "kilit ya da soket kaldı");
}

#[test]
fn restarts_after_crash_and_numbers_do_not_clash() {
    let Some(sat) = satellite() else { return };
    let (a, b) = (Srv::with(&cfg(&sat, ""), &[]), Srv::with(&cfg(&sat, ""), &[]));
    let (fa, fb) = (files(&a).unwrap(), files(&b).unwrap());
    assert_ne!(fa.0, fb.0);
    let mut x = X::open(&fa.1).unwrap();
    x.window("bir", 0x111111, false, (0, 0, 100, 100));
    a.wait("pencere", || a.info("bir").is_some());
    kill("-KILL", a.info("bir").unwrap().get("pid").int() as i64);
    a.wait("pencere gider", || a.info("bir").is_none());
    a.assert_healthy();
    let mut x = X::open(&fa.1).unwrap();
    x.window("iki", 0x222222, false, (0, 0, 100, 100));
    a.wait("yeni pencere", || a.info("iki").is_some());
    assert_eq!(a.log().matches("satellite başladı").count(), 2);
}

/// Açılır açılmaz çöken satellite: istemci asılı kalmaz, aralar uzar, sunucu sürer. Devredilen fd'ler de burada görülür.
#[test]
fn crash_loop_backs_off() {
    if !ready() {
        return;
    }
    let p = std::env::temp_dir().join(format!("jw-sahte-{}", std::process::id()));
    fs::write(&p, "#!/bin/sh\n[ \"$2\" = --test-listenfd-support ] && exit 0\ncd \"$XDG_RUNTIME_DIR/..\"\necho \"$DISPLAY|$*\" >>arg\nfor f in /proc/$$/fd/*; do readlink $f; done | grep -c socket: >>fd\nexit 1\n").unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    let s = Srv::with(&cfg(p.to_str().unwrap(), ""), &[]);
    let (n, sock, _) = files(&s).unwrap();
    let (t, mut tries) = (Instant::now(), 0);
    while t.elapsed() < Duration::from_millis(2500) {
        assert!(X::open(&sock).is_err());
        tries += 1;
    }
    let args = fs::read_to_string(s.dir.join("arg")).unwrap();
    let starts = args.lines().count();
    assert!((2..=3).contains(&starts) && tries >= starts, "{starts} başlatma, {tries} deneme");
    let first = args.lines().next().unwrap();
    assert!(first.starts_with(&format!("|:{n} -listenfd ")) && first.matches("-listenfd").count() == 2, "{first}");
    assert!(fs::read_to_string(s.dir.join("fd")).unwrap().lines().all(|l| l == "2"), "satellite'e yabancı soket geçti");
    s.assert_healthy();
    fs::remove_file(p).unwrap();
}

#[test]
fn missing_program_leaves_display_unset() {
    let s = Srv::with_env(&cfg("/yok/xwayland-satellite", ""), &[], &[("DISPLAY", ":99")]);
    assert!(files(&s).is_none());
    assert_eq!(s.log().matches("X11 programları çalışmayacak").count(), 1);
    s.ok(&format!("dispatch exec echo [$DISPLAY] > {}", s.dir.join("d").display()));
    s.wait("üst oturumun DISPLAY'i sızmaz", || fs::read_to_string(s.dir.join("d")).is_ok_and(|d| d == "[]\n"));
}

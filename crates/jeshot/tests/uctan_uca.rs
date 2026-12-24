//! Uçtan uca testler: headless jelwindo'da gerçek `jeshot`; karşılaştırma `grim`, PIL ve `wl-paste` ile.
//! `scripts/test-env.sh -- cargo test -p jeshot` ile çalıştırılır.

#[path = "../../jelwindo/tests/common/mod.rs"]
mod common;
use common::*;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Once;

const JESHOT: &str = env!("CARGO_BIN_EXE_jeshot");
const LEFT: u32 = 272;
const RIGHT: u32 = 273;

struct Pic {
    w: i32,
    h: i32,
    rgb: Vec<u8>,
}
impl Pic {
    fn crop(&self, x: i32, y: i32, w: i32, h: i32) -> Pic {
        let row = |r: i32| ((r * self.w + x) * 3) as usize;
        let rgb = (y..y + h).flat_map(|r| self.rgb[row(r)..row(r) + w as usize * 3].iter().copied()).collect();
        Pic { w, h, rgb }
    }
    fn at(&self, x: i32, y: i32) -> u32 {
        let i = ((y * self.w + x) * 3) as usize;
        (self.rgb[i] as u32) << 16 | (self.rgb[i + 1] as u32) << 8 | self.rgb[i + 2] as u32
    }
}
#[track_caller]
fn same(a: &Pic, b: &Pic) {
    assert_eq!((a.w, a.h), (b.w, b.h));
    assert!(a.rgb == b.rgb, "pikseller farklı");
}
/// `P6 en boy 255 veri`
fn ppm(d: &[u8]) -> Pic {
    let mut p = d.splitn(4, |b| b.is_ascii_whitespace());
    assert_eq!(p.next(), Some(&b"P6"[..]));
    let mut n = || std::str::from_utf8(p.next().unwrap()).unwrap().parse().unwrap();
    let (w, h) = (n(), n());
    Pic { w, h, rgb: d[d.len() - (w * h * 3) as usize..].to_vec() }
}
/// PNG'yi bizim kodumuzdan bağımsız bir çözücüyle açar.
fn decode(p: &Path) -> Pic {
    let code = "import sys\nfrom PIL import Image\ni=Image.open(sys.argv[1])\ni.save(sys.stdout.buffer,'PPM')";
    let o = Command::new("python3").args(["-I", "-c", code]).arg(p).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    ppm(&o.stdout)
}

struct Env {
    s: Srv,
    vars: Vec<(&'static str, String)>,
}

fn env(scale: &str, tail: &str) -> Env {
    env_with(&config("", tail).replace("scale = 1.0", &format!("scale = {scale}")), &["--size", "1920x1200"])
}
fn env_with(cfg: &str, sizes: &[&str]) -> Env {
    // cargo, başka crate'in ikilisini vermez: $JW_TEST_SERVER yoksa aynı dizine derlenir.
    static BUILD: Once = Once::new();
    BUILD.call_once(|| {
        if let Some(p) = std::env::var_os("JW_TEST_SERVER") {
            return SERVER_BIN.set(p.into()).unwrap();
        }
        let mut c = Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()));
        c.args(["build", "--offline", "-q", "-p", "jelwindo"]).current_dir(env!("CARGO_MANIFEST_DIR"));
        if !cfg!(debug_assertions) {
            c.arg("--release");
        }
        assert!(c.status().unwrap().success(), "jelwindo derlenemedi");
        SERVER_BIN.set(Path::new(JESHOT).with_file_name("jelwindo")).unwrap();
    });
    let s = Srv::with(cfg, sizes);
    let name = |dir: &str, ok: &dyn Fn(&str) -> bool| {
        let mut l = fs::read_dir(s.dir.join(dir)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap());
        l.find(|n| ok(n)).unwrap()
    };
    // Bildirimi yakalayan sahte notify-send.
    let bin = s.dir.join("bin");
    fs::create_dir(&bin).unwrap();
    let fake = bin.join("notify-send");
    fs::write(&fake, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > {0}/n && mv {0}/n {0}/bildirim\n", s.dir.display())).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let d = |p: &str| s.dir.join(p).to_str().unwrap().to_string();
    let vars = vec![
        ("PATH", format!("{}:{}", d("bin"), std::env::var("PATH").unwrap())),
        ("HOME", d("home")),
        ("XDG_RUNTIME_DIR", d("run")),
        ("WAYLAND_DISPLAY", name("run", &|n| n.starts_with("wayland-") && !n.ends_with(".lock"))),
        ("HYPRLAND_INSTANCE_SIGNATURE", name("run/hypr", &|_| true)),
        ("HYPRSHOT_DIR", "~/ekran görüntüleri".into()),
    ];
    Env { s, vars }
}

struct Done {
    code: i32,
    out: PathBuf,
    err: String,
}

impl Env {
    fn cmd(&self, prog: &str, args: &[&str]) -> Command {
        let mut c = Command::new(prog);
        c.args(args).env_clear().envs(self.vars.iter().map(|(k, v)| (k, v))).stdin(Stdio::null());
        c
    }
    fn spawn(&self, args: &[&str]) -> Child {
        self.start(self.cmd(JESHOT, args))
    }
    fn start(&self, mut c: Command) -> Child {
        let f = |n: &str| fs::File::create(self.s.dir.join(n)).unwrap();
        c.stdout(f("out")).stderr(f("err")).spawn().unwrap()
    }
    #[track_caller]
    fn finish(&self, mut c: Child) -> Done {
        let mut code = None;
        self.s.wait("jeshot bitsin", || {
            code = c.try_wait().unwrap();
            code.is_some()
        });
        let err = fs::read_to_string(self.s.dir.join("err")).unwrap();
        assert!(!err.contains("panicked"), "{err}");
        Done { code: code.unwrap().code().unwrap(), out: self.s.dir.join("out"), err }
    }
    #[track_caller]
    fn run(&self, args: &[&str]) -> Done {
        self.finish(self.spawn(args))
    }
    /// Başarılı çalıştırma; yazdığı dosya.
    #[track_caller]
    fn shot(&self, args: &[&str]) -> PathBuf {
        let d = self.run(args);
        self.saved(d)
    }
    #[track_caller]
    fn saved(&self, d: Done) -> PathBuf {
        assert_eq!((d.code, d.err.as_str()), (0, ""));
        fs::read_to_string(d.out).unwrap().trim_end().into()
    }
    fn files(&self) -> Vec<PathBuf> {
        let l = fs::read_dir(self.s.dir.join("home/ekran görüntüleri"));
        l.map(|l| l.map(|e| e.unwrap().path()).collect()).unwrap_or_default()
    }
    fn grim(&self) -> Pic {
        let o = self.cmd("grim", &["-t", "ppm", "-"]).output().unwrap();
        assert!(o.status.success());
        ppm(&o.stdout)
    }
    fn overlay(&self) -> bool {
        self.s.ipc("layers").contains("namespace: jeshot")
    }
    /// Bölge seçimini başlatır; kaplama ekrana gelince döner.
    fn region(&self, args: &[&str]) -> Child {
        let c = self.spawn(&[&["region"], args].concat());
        self.s.wait("kaplama açılsın", || self.overlay());
        c
    }
    fn button(&self, b: u32, down: bool) {
        self.s.ok(&format!("test button {b} {}", down as u8));
    }
    fn drag(&self, from: (i32, i32), to: (i32, i32)) {
        self.s.point(from.0, from.1);
        self.button(LEFT, true);
        self.s.point((from.0 + to.0) / 2, (from.1 + to.1) / 2);
        self.s.point(to.0, to.1);
    }
    /// Bu oturumun pano süreçleri.
    fn holders(&self) -> Vec<u32> {
        let run = self.s.dir.join("run");
        let ours = |p: &Path| {
            let read = |f: &str| fs::read(p.join(f)).unwrap_or_default();
            let has = |d: Vec<u8>, w: &str| d.windows(w.len()).any(|x| x == w.as_bytes());
            has(read("cmdline"), "__pano") && has(read("environ"), run.to_str().unwrap())
        };
        let all = fs::read_dir("/proc").unwrap().flatten().map(|e| e.path());
        all.filter(|p| ours(p)).filter_map(|p| p.file_name()?.to_str()?.parse().ok()).collect()
    }
    fn paste(&self) -> Vec<u8> {
        self.cmd("wl-paste", &["-n", "-t", "image/png"]).output().unwrap().stdout
    }
    /// İki döşeli pencere, birinin üstünde yüzen bir tane.
    fn scene(&self) -> Client {
        let c = self.s.client();
        let a = self.s.window(&c, "sol", 0xc04020);
        let b = self.s.window(&c, "sag", 0x2060c0);
        self.s.wait("yerleşim", || self.s.settled(&c, a, "sol") && self.s.settled(&c, b, "sag"));
        let f = self.s.window(&c, "ust", 0x30a050);
        self.s.ok("dispatch togglefloating class:ust");
        self.s.ok("dispatch resizewindowpixel exact 401 303,class:ust");
        self.s.ok("dispatch movewindowpixel exact 333 211,class:ust");
        self.s.wait("yüzen", || {
            // Konum kesirli ölçekte tam piksele yuvarlanır.
            self.s.rect("ust").is_some_and(|r| (r.0 - 333).abs() < 2 && (r.2, r.3) == (401, 303)) && self.s.settled(&c, f, "ust")
                && self.s.settled(&c, a, "sol") && self.s.settled(&c, b, "sag")
        });
        c
    }
}

/// Pencerenin bildirilen fiziksel yeri; doğruluğunu `window_edges_are_exact` piksellerden denetler.
fn physical(e: &Env, app: &str) -> (i32, i32, i32, i32) {
    let p = e.s.info(app).unwrap().get("pixelRect");
    (p.at(0).int(), p.at(1).int(), p.at(2).int(), p.at(3).int())
}

#[test]
fn screen_is_identical_to_grim() {
    for scale in ["1.0", "1.25", "1.5"] {
        let e = env(scale, "");
        let _c = e.scene();
        let want = e.grim();
        assert_eq!((want.w, want.h), (1920, 1200));
        let name = e.s.json("monitors").at(0).get("name").str().to_string();
        same(&decode(&e.shot(&["--no-copy"])), &want);
        same(&decode(&e.shot(&["screen", &name, "--no-copy"])), &want);
        // İmleç görüntüde yok.
        e.s.point(500, 500);
        same(&decode(&e.shot(&["--no-copy"])), &want);
        assert_eq!(e.files().len(), 3);
    }
}

#[test]
fn active_window() {
    for scale in [1.0, 1.25, 1.5] {
        let e = env(&format!("{scale:?}"), "");
        let _c = e.scene();
        e.s.ok("dispatch focuswindow class:ust");
        let got = decode(&e.shot(&["window", "--no-copy"]));
        let r = physical(&e, "ust");
        same(&got, &e.grim().crop(r.0, r.1, r.2, r.3));
        assert_eq!(got.at(got.w / 2, got.h / 2), 0x30a050);
        // Ekrandan taşan pencere kırpılır.
        e.s.ok("dispatch movewindowpixel exact -100 211,class:ust");
        e.s.wait("taşma", || e.s.rect("ust").is_some_and(|r| r.0 < 0));
        let r = physical(&e, "ust");
        same(&decode(&e.shot(&["window", "--no-copy"])), &e.grim().crop(0, r.1, r.0 + r.2, r.3));
    }
    let e = env("1.0", "");
    let d = e.run(&["window"]);
    assert_eq!(d.code, 2);
    assert!(d.err.contains("etkin pencere yok"), "{}", d.err);
}

#[test]
fn region_by_dragging() {
    for scale in [1.0, 1.25, 1.5] {
        let e = env(&format!("{scale:?}"), "");
        let c = e.scene();
        let clean = e.grim();
        let px = |v: i32| (v as f64 * scale).floor() as i32;
        let child = e.region(&["--no-copy"]);
        // Dondurulmuş: sonradan değişen pencere görüntüye girmez.
        let late = e.s.window(&c, "gec", 0xffffff);
        e.drag((700, 480), (301, 203));
        let (x, y, w, h) = (px(301), px(203), px(700) - px(301) + 1, px(480) - px(203) + 1);
        // Seçim aydınlık, dışı yarı parlaklıkta.
        e.s.wait_pixel(x + 2, y + 2, clean.at(x + 2, y + 2), "seçim aydınlık");
        let out = clean.at(5, 5) >> 1 & 0x7f7f7f;
        e.s.wait_pixel(5, 5, out, "dışı karanlık");
        e.button(LEFT, false);
        let got = decode(&e.saved(e.finish(child)));
        same(&got, &clean.crop(x, y, w, h));
        assert!(!e.overlay());
        c.destroy_toplevel(late);

        // Ekranın dışına sürükleme kenarda biter; köşeden köşeye tam ekran.
        e.s.wait("eski yerleşim", || e.s.rect("gec").is_none());
        let child = e.region(&["--no-copy"]);
        e.drag((0, 0), (300, 300));
        e.s.ok("test motion 5000 5000");
        e.button(LEFT, false);
        let got = decode(&e.saved(e.finish(child)));
        assert_eq!((got.w, got.h), (1920, 1200));
    }
}

#[test]
fn region_click_takes_the_window_under_the_pointer() {
    let e = env("1.5", "");
    let _c = e.scene();
    let clean = e.grim();
    let want = |app: &str| {
        let r = physical(&e, app);
        clean.crop(r.0, r.1, r.2, r.3)
    };
    // Yüzen, altındaki döşeliden önce gelir.
    let child = e.region(&["--no-copy"]);
    e.s.point(400, 300);
    e.s.click();
    same(&decode(&e.saved(e.finish(child))), &want("ust"));
    // Küçük oynama tıklama sayılır.
    let r = e.s.rect("sag").unwrap();
    let child = e.region(&["--no-copy"]);
    e.s.point(r.0 + r.2 - 30, r.1 + 30);
    e.button(LEFT, true);
    e.s.point(r.0 + r.2 - 28, r.1 + 31);
    e.button(LEFT, false);
    same(&decode(&e.saved(e.finish(child))), &want("sag"));
    // Boşluğa tıklama seçimi kapatmaz.
    let child = e.region(&[]);
    e.s.point(3, 3);
    e.s.click();
    e.s.idle(150);
    assert!(e.overlay());
    e.s.chord(&[key::ESC]);
    assert_eq!(e.finish(child).code, 1);
}

/// Kesirli ölçekte de yalnızca pencerenin pikselleri, hepsi: içinde başka renk, bir piksel dışında kendi rengi yoktur.
#[test]
fn window_edges_are_exact() {
    for scale in ["1.25", "1.5"] {
        let e = env(scale, "");
        let _c = e.scene();
        for (app, color, at) in [("sol", 0xc04020, None), ("sag", 0x2060c0, None), ("ust", 0x30a050, Some((334, 213))), ("ust", 0x30a050, Some((335, 214)))] {
            if let Some((x, y)) = at {
                e.s.ok(&format!("dispatch movewindowpixel exact {x} {y},class:{app}"));
            } else {
                e.s.ok("dispatch movewindowpixel exact 5000 5000,class:ust");
            }
            e.s.ok(&format!("dispatch focuswindow class:{app}"));
            let p = physical(&e, app);
            let got = decode(&e.shot(&["window", "--no-copy"]));
            assert_eq!((got.w, got.h), (p.2, p.3), "{app} {scale}");
            assert!((0..got.h).all(|y| (0..got.w).all(|x| got.at(x, y) == color)), "{app} {scale}: yabancı piksel");
            let all = e.grim();
            let (cx, cy) = (p.0 + p.2 / 2, p.1 + p.3 / 2);
            for (x, y) in [(p.0 - 1, cy), (p.0 + p.2, cy), (cx, p.1 - 1), (cx, p.1 + p.3)] {
                assert_ne!(all.at(x, y), color, "{app} {scale}: {x},{y} dışarıda kaldı");
            }
        }
    }
}

/// Odak fareyle, öne getirmeden değişebilir: seçilen, en son odaklanan değil gerçekten üstte görünen penceredir.
#[test]
fn region_click_takes_the_topmost_of_overlapping_windows() {
    let e = env("1.0", "");
    let c = e.scene();
    let g = e.s.window(&c, "alt", 0xa0a020);
    e.s.ok("dispatch togglefloating class:alt");
    e.s.ok("dispatch resizewindowpixel exact 400 300,class:alt");
    e.s.ok("dispatch movewindowpixel exact 600 400,class:alt");
    e.s.ok("dispatch focuswindow class:ust");
    e.s.wait("yüzen", || e.s.rect("alt").is_some_and(|r| r.2 == 400) && e.s.settled(&c, g, "alt"));
    e.s.point(650, 450);
    e.s.point(900, 650);
    e.s.wait("odak", || e.s.active() == "alt");
    assert_eq!(e.grim().at(650, 450), 0x30a050, "üstteki hâlâ 'ust' olmalı");
    let child = e.region(&["--no-copy"]);
    e.s.point(650, 450);
    e.s.click();
    let got = decode(&e.saved(e.finish(child)));
    assert_eq!((got.w, got.h, got.at(5, 5)), (401, 303, 0x30a050));
}

/// Farklı ölçekli iki ekran. `--size`'ı yineleyemeyen eski sunucuda atlanır.
#[test]
fn two_outputs() {
    let one = |name: &str, scale: f64| format!("[[output]]\nname = \"{name}\"\nscale = {scale:?}\n");
    let cfg = config("", "").replace(&one("*", 1.0), &(one("HEADLESS-2", 1.0) + &one("*", 1.5)));
    let e = env_with(&cfg, &["--size", "1920x1200", "--size", "1000x700"]);
    let mons = e.s.json("monitors");
    if mons.arr().len() < 2 {
        eprintln!("atlandı: sunucu tek ekran açtı");
        return;
    }
    let field = |i: usize, k: &str| mons.at(i).get(k);
    let (ox, oy) = (field(1, "x").int(), field(1, "y").int());
    let names = [0, 1].map(|i| field(i, "name").str().to_string());
    let grim = |i: usize| {
        let o = e.cmd("grim", &["-o", &names[i], "-t", "ppm", "-"]).output().unwrap();
        ppm(&o.stdout)
    };
    // İkinci ekranda yüzen bir pencere.
    e.s.point(ox + 500, oy + 300);
    let c = e.s.client();
    let w = e.s.window(&c, "iki", 0x30a050);
    e.s.ok("dispatch togglefloating class:iki");
    e.s.ok("dispatch resizewindowpixel exact 400 300,class:iki");
    e.s.wait("yüzen", || e.s.rect("iki").is_some_and(|r| (r.2, r.3) == (400, 300)) && e.s.settled(&c, w, "iki"));
    let (a, b) = (grim(0), grim(1));
    assert_eq!((a.w, a.h, b.w, b.h), (1920, 1200, 1000, 700));

    // Odaktaki ve adı verilen ekran.
    same(&decode(&e.shot(&["--no-copy"])), &b);
    same(&decode(&e.shot(&["screen", &names[0], "--no-copy"])), &a);
    let r = e.s.rect("iki").unwrap();
    let win = b.crop(r.0 - ox, r.1 - oy, r.2, r.3);
    assert_eq!(win.at(0, 0), 0x30a050);
    same(&decode(&e.shot(&["window", "--no-copy"])), &win);

    // Kaplama iki ekranda da açılır; tıklama ve sürükleme imlecin ekranına göredir.
    let child = e.region(&["--no-copy"]);
    e.s.wait("iki kaplama", || e.s.ipc("layers").matches("namespace: jeshot").count() == 2);
    e.s.point(r.0 + 50, r.1 + 50);
    e.s.click();
    same(&decode(&e.saved(e.finish(child))), &win);
    // Öteki ekrana taşan sürükleme, başladığı ekranın kenarında biter.
    let child = e.region(&["--no-copy"]);
    e.drag((ox + 200, oy + 100), (ox + 20, oy + 250));
    e.s.ok("test motion -300 0");
    e.button(LEFT, false);
    same(&decode(&e.saved(e.finish(child))), &b.crop(0, 100, 201, 151));
    // Birinci ekran, 1.5 ölçek.
    let child = e.region(&["--no-copy"]);
    e.drag((100, 100), (300, 200));
    e.button(LEFT, false);
    same(&decode(&e.saved(e.finish(child))), &a.crop(150, 150, 301, 151));
}

#[test]
fn cancelling_leaves_nothing() {
    let e = env("1.0", "[input]\nkb_layout = \"ru\"");
    let _c = e.scene();
    for how in 0..3 {
        let child = e.region(&[]);
        match how {
            0 => e.s.chord(&[key::ESC]),
            1 => {
                e.s.point(100, 100);
                e.button(RIGHT, true);
                e.button(RIGHT, false);
            }
            // Sürüklerken Esc.
            _ => {
                e.drag((100, 100), (400, 400));
                e.s.chord(&[key::ESC]);
            }
        }
        let d = e.finish(child);
        assert_eq!((d.code, d.err.as_str()), (1, ""));
        e.s.wait("kaplama kalksın", || !e.overlay());
        if how == 2 {
            e.button(LEFT, false);
        }
    }
    e.s.idle(100);
    assert!(e.files().is_empty() && e.holders().is_empty() && !e.s.dir.join("bildirim").exists());
    e.s.assert_healthy();
}

#[test]
fn clipboard_outlives_the_command() {
    let e = env("1.5", "");
    let _c = e.scene();
    let file = e.shot(&[]);
    let png = fs::read(&file).unwrap();
    assert!(e.paste() == png);
    assert!(e.paste() == png, "ikinci yapıştırma da çalışmalı");
    let pid = *e.holders().first().expect("pano süreci yaşamalı");
    // Kendi oturumunun lideri; uçbirimi ve komuttan devraldığı bir çıktısı yok.
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let f: Vec<&str> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
    assert_eq!((f[3], f[4]), (pid.to_string().as_str(), "0"), "oturum ve uçbirim");
    for fd in ["1", "2"] {
        let to = fs::read_link(format!("/proc/{pid}/fd/{fd}")).unwrap();
        assert!(!to.starts_with(&e.s.dir), "devralınmış çıktı: {to:?}");
    }
    // Yeni görüntü eskisinin yerini alır.
    e.shot(&["--no-save"]);
    e.s.wait("tek pano süreci", || e.holders().len() == 1 && e.holders()[0] != pid);
    assert!(e.paste() == png);
    // Başka program kopyalayınca süreç biter.
    assert!(e.cmd("wl-copy", &["merhaba"]).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().success());
    e.s.wait("pano süreci bitsin", || e.holders().is_empty());
    let o = e.cmd("wl-paste", &["-n"]).output().unwrap();
    assert_eq!(o.stdout, b"merhaba");
}

#[test]
fn saving_and_notifying() {
    let e = env("1.0", "");
    let _c = e.scene();
    // Olmayan dizin açılır; aynı saniyedeki çekimler birbirini ezmez.
    let dir = e.s.dir.join("yeni/alt dizin");
    let paths: Vec<_> = (0..4).map(|_| e.shot(&["-o", dir.to_str().unwrap(), "--no-copy"])).collect();
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 4);
    assert!(paths.iter().any(|p| p.to_str().unwrap().ends_with("_jeshot-2.png")), "{paths:?}");
    let note = e.s.dir.join("bildirim");
    let icon = |p: &Path| format!("-i\n{0}\n--\nEkran görüntüsü alındı\n{0}\n", p.display());
    e.s.wait("bildirim", || fs::read_to_string(&note).is_ok_and(|n| n.ends_with(&icon(&paths[3]))));

    // --no-notify, sonra --no-save.
    e.s.idle(100);
    fs::remove_file(&note).unwrap();
    e.shot(&["--no-notify"]);
    e.s.idle(150);
    assert!(!note.exists());
    let before = e.files().len();
    assert_eq!(e.shot(&["--no-save"]), Path::new(""));
    e.s.wait("bildirim", || note.exists());
    assert_eq!(e.files().len(), before);

    // notify-send başarısız ya da yok.
    fs::write(e.s.dir.join("bin/notify-send"), "#!/bin/sh\nexit 1\n").unwrap();
    e.shot(&["--no-copy"]);
    let mut c = e.cmd(JESHOT, &["--no-copy"]);
    c.env("PATH", "/yok");
    e.saved(e.finish(e.start(c)));
}

#[test]
fn stdout_carries_only_the_png() {
    let e = env("1.0", "");
    let _c = e.scene();
    let d = e.run(&["--stdout", "--delay", "0.3"]);
    assert_eq!((d.code, d.err.as_str()), (0, ""));
    same(&decode(&d.out), &e.grim());
    e.s.idle(100);
    assert!(e.files().is_empty() && e.holders().is_empty() && !e.s.dir.join("bildirim").exists());
}

#[test]
fn errors_are_reported() {
    let e = env("1.0", "");
    let _c = e.scene();
    let fail = |args: &[&str], what: &str| {
        let d = e.run(args);
        assert_eq!(d.code, 2, "{args:?}");
        assert!(d.err.starts_with("jeshot: ") && d.err.contains(what), "{args:?}: {}", d.err);
    };
    fail(&["screen", "YOK-1"], "'YOK-1' adlı ekran yok");
    fail(&["--foo"], "bilinmeyen seçenek");
    // Kaydedilemese de panoya gider.
    fail(&["-o", "/proc/yok"], "yalnızca panoda");
    assert_eq!(e.paste()[1..4], *b"PNG");

    // Seçim açıkken başka görüntü alınmaz: kaplama içine girerdi.
    let mut child = e.cmd(JESHOT, &["region"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    e.s.wait("kaplama", || e.overlay());
    fail(&[], "seçimi açık");
    fail(&["region"], "seçimi açık");
    e.s.chord(&[key::ESC]);
    e.s.wait("çıkış", || child.try_wait().unwrap().is_some());
    e.shot(&["--no-copy"]);

    let mut c = e.cmd(JESHOT, &[]);
    c.env_remove("WAYLAND_DISPLAY");
    let d = e.finish(e.start(c));
    assert_eq!(d.code, 2);
    assert!(d.err.contains("WAYLAND_DISPLAY"));
    // IPC olmadan da tek ekran çekilir.
    let mut c = e.cmd(JESHOT, &["--no-copy"]);
    c.env_remove("HYPRLAND_INSTANCE_SIGNATURE");
    e.saved(e.finish(e.start(c)));
    // Kapalı çıktı paniklemez.
    let sh = format!("{JESHOT} --no-copy >&- 2>&-");
    assert!(e.cmd("sh", &["-c", &sh]).status().unwrap().success());
    std::io::stdout().flush().unwrap();
}

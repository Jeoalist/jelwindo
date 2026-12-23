//! Olay döngüsü: ekranlar, çözücüler ve isteklerin buluştuğu yer.
//!
//! Her ekran bir `Key` (dosya + sığdırma) ister. Onu üreten `Source` ilk karesini verene dek eski görüntü kalır.
//! Resmin çözücüsü kare ekrana konunca kapanır; video çözücüsünü aynı dosyayı isteyen ekranlar paylaşır.

use crate::conf::{self, Conf, Entry, Fit};
use crate::mpv::{Api, Ev, Options, Player};
use crate::wl::{Msg, Surface, Wl};
use crate::{hyprwire as hw, ipc, still};
use jw_gpu::{Gpu, Target};
use jw_render::Rect;
use jw_sys::{Epoll, Inotify, Mmap, SignalFd, Timer, now_ns, signal};
use jw_wire::{Arg, proto as p};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MS: u64 = 1_000_000;
/// Bu süre kare geri çağrısı gelmezse duvar kağıdı görünmüyor demektir.
const HIDDEN_NS: u64 = 300 * MS;
/// İlk karesi bu sürede gelmeyen dosya bozuk sayılır.
const LOAD_NS: u64 = 10_000 * MS;
const BATTERY_NS: u64 = 10_000 * MS;
const MAX_BUFFERS: usize = 4;
const MAX_CLIENTS: usize = 64;

const T_WL: u64 = 0;
const T_MPV: u64 = 1;
const T_TIMER: u64 = 2;
const T_SIGNAL: u64 = 3;
const T_INOTIFY: u64 = 4;
const T_OWN: u64 = 5;
const T_HYPR: u64 = 6;
const T_CLIENT: u64 = 16;

/// Uyandırma borusunu boşaltır; yalnızca okunabilirken çağrılır.
pub fn drain(fd: RawFd) {
    use std::os::fd::FromRawFd;
    let mut f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    let _ = f.read(&mut [0; 4096]);
}

/// Ekranda olması istenen şey. Dosya değişirse `stamp`, çizimi etkileyen ayar değişirse `revision` farklıdır.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    path: PathBuf,
    fit: Fit,
    stamp: (i64, i64, u64, u64),
    revision: u32,
}

enum Store {
    Gpu(Target),
    Shm(Mmap, usize),
}

struct Buf {
    id: u32,
    w: i32,
    h: i32,
    busy: bool,
    store: Store,
}

struct Out {
    global: u32,
    output: u32,
    name: String,
    mode: (i32, i32),
    int_scale: i32,
    scale120: u32,
    s: Surface,
    /// Yüzeyin mantıksal boyutu; configure gelene dek sıfır.
    logical: (i32, i32),
    bufs: Vec<Buf>,
    front: u32,
    callback: u32,
    callback_at: u64,
    want: Option<Key>,
    shown: Option<Key>,
    shown_size: (i32, i32),
    /// Oynayan video.
    source: u64,
    /// İlk karesi beklenen.
    next: u64,
    /// `source`'un ekrandaki karesi.
    seq: u64,
    failed: Option<(Key, String)>,
}

impl Out {
    /// Tamponun fiziksel boyutu.
    fn size(&self) -> (i32, i32) {
        let (w, h) = self.logical;
        let exact = |v: i32| ((v as i64 * self.scale120 as i64 + 60) / 120).clamp(1, 16384) as i32;
        let (w, h) = if self.s.fractional != 0 { (exact(w), exact(h)) } else { (w * self.int_scale, h * self.int_scale) };
        // Mantıksal boyut yuvarlanmış olabilir; ekranın kendi boyutu bir iki piksel yanındaysa o doğrudur.
        let near = |a: (i32, i32)| (a.0 - w).abs() <= 2 && (a.1 - h).abs() <= 2;
        let (mw, mh) = self.mode;
        [(mw, mh), (mh, mw)].into_iter().find(|m| self.s.viewport != 0 && near(*m)).unwrap_or((w, h))
    }

    fn ready(&self) -> bool {
        self.logical.0 > 0
    }

    fn visible(&self, now: u64) -> bool {
        self.callback == 0 || now < self.callback_at + HIDDEN_NS
    }

    fn drop_bufs(&mut self, wl: &mut Wl, doomed: impl Fn(&Buf) -> bool) {
        self.bufs.retain(|b| {
            let go = doomed(b);
            if go {
                wl.destroy_buffer(b.id);
            }
            !go
        });
    }
}

struct Source {
    id: u64,
    key: Key,
    player: Player,
    gl: bool,
    started: u64,
    loaded: bool,
    image: bool,
    /// Çizilmemiş yeni kare var.
    pending: bool,
    /// Kaç kare tüketildi; 0 = henüz görüntü yok.
    seq: u64,
    drawn_at: u64,
    paused: bool,
}

enum Peer {
    Own { sock: UnixStream, buf: Vec<u8> },
    Hypr { sock: UnixStream, c: hw::Client, closing: bool },
}

/// Sonucu beklenen istek.
struct Waiter {
    client: u64,
    /// hyprwire nesnesi; kendi soketimizde 0.
    obj: u32,
    outputs: Vec<u32>,
    key: Key,
    entry: Entry,
}

struct App {
    wl: Wl,
    ep: Epoll,
    timer: Timer,
    armed: u64,
    wake: (OwnedFd, OwnedFd),
    api: &'static Api,
    gpu: Option<Gpu>,
    formats: Vec<(u32, Vec<u64>)>,
    conf: Conf,
    hyprpaper: Vec<Entry>,
    entries: Vec<Entry>,
    revision: u32,
    outs: Vec<Out>,
    sources: Vec<Source>,
    last_id: u64,
    peers: HashMap<u64, Peer>,
    waiters: Vec<Waiter>,
    paused: bool,
    battery: bool,
    battery_at: u64,
    stop: bool,
}

fn wait_fence(fence: &OwnedFd) {
    let mut evs = Vec::new();
    if let Ok(ep) = Epoll::new()
        && ep.add(fence.as_raw_fd(), 0, true, false).is_ok()
    {
        let _ = ep.wait(&mut evs, 200);
    }
}

fn on_battery() -> bool {
    battery_in(Path::new("/sys/class/power_supply"))
}

fn battery_in(dir: &Path) -> bool {
    let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default().trim().to_string();
    let Ok(dir) = std::fs::read_dir(dir) else { return false };
    let mut battery = false;
    for d in dir.flatten().map(|d| d.path()) {
        if read(d.join("type")) == "Battery" {
            // Fare, kulaklık gibi aygıtların pilleri "Device" kapsamındadır.
            battery |= read(d.join("scope")) != "Device" && read(d.join("status")) == "Discharging";
        } else if read(d.join("online")) == "1" {
            return false;
        }
    }
    battery
}

/// libglvnd her EGL sürücüsünü sırayla yükler; NVIDIA'nınki kullanılmasa da harici kartı açar.
/// Compositor başka bir karttaysa yalnızca Mesa yüklensin.
fn prefer_mesa(node: &Path) {
    const VAR: &str = "__EGL_VENDOR_LIBRARY_FILENAMES";
    const MESA: &str = "/usr/share/glvnd/egl_vendor.d/50_mesa.json";
    let driver = Path::new("/sys/class/drm").join(node.file_name().unwrap_or_default()).join("device/driver");
    let nvidia = std::fs::read_link(driver).map_or(true, |d| d.ends_with("nvidia"));
    if !nvidia && std::env::var_os(VAR).is_none() && Path::new(MESA).exists() {
        // İlk çağrıda (mpv ve sürücü yüklenmeden) süreç tek iş parçacıklıdır; sonrakiler var_os'ta durur.
        unsafe { std::env::set_var(VAR, MESA) };
    }
}

fn open_gpu(wl: &Wl, conf: &Conf) -> Option<(Gpu, Vec<(u32, Vec<u64>)>)> {
    if conf.gpu == Some(false) {
        return None;
    }
    let Some((node, formats)) = wl.gpu_info() else {
        if conf.gpu == Some(true) {
            eprintln!("jelpaper: compositor GPU tamponu kabul etmiyor; CPU ile çiziliyor");
        }
        return None;
    };
    prefer_mesa(&node);
    match Gpu::open(None, Some(&node)) {
        Ok(g) => Some((g, formats)),
        Err(e) => {
            eprintln!("jelpaper: GPU açılamadı, CPU ile çiziliyor: {e}");
            None
        }
    }
}

pub fn run() -> Result<(), String> {
    let e = |what: &'static str| move |e: io::Error| format!("{what}: {e}");
    // mpv ve sürücü iş parçacıklarından önce: maske onlara miras kalır.
    let sig = SignalFd::new(&[signal::SIGINT, signal::SIGTERM, signal::SIGHUP]).map_err(e("signalfd"))?;
    let conf = conf::load()?;
    let api: &'static Api = Box::leak(Box::new(Api::load()?));
    let own_path = ipc::path().map_err(e("soket"))?;
    // Aynı anda başlayan iki kopyadan yalnızca biri soketi kurar.
    let lock = std::fs::File::create(own_path.with_extension("lock")).map_err(e("kilit dosyası"))?;
    if lock.try_lock().is_err() {
        return Err("bu oturumda zaten çalışıyor".into());
    }
    let own = ipc::listen(&own_path).map_err(e("soket"))?.ok_or("bu oturumda zaten çalışıyor")?;
    let wl = Wl::open().map_err(e("Wayland"))?;

    let mut hypr = None;
    if conf.compat {
        if let Some(path) = ipc::hyprpaper_path() {
            match ipc::listen(&path) {
                Ok(Some(l)) => hypr = Some((path, l)),
                Ok(None) => eprintln!("jelpaper: hyprpaper zaten çalışıyor; hyprctl uyumluluğu kapalı"),
                Err(e) => eprintln!("jelpaper: {}: {e}", path.display()),
            }
        }
        // `pgrep -x hyprpaper` ile denetleyen betikler ikinci bir sunucu başlatmasın.
        if hypr.is_some() {
            let _ = std::fs::write("/proc/self/comm", "hyprpaper");
        }
    }

    let (gpu, formats) = open_gpu(&wl, &conf).map_or((None, vec![]), |(g, f)| (Some(g), f));
    let wake = jw_sys::pipe().map_err(e("boru"))?;
    for fd in [&wake.0, &wake.1] {
        jw_sys::set_nonblocking(fd.as_raw_fd()).map_err(e("boru"))?;
    }
    let mut inotify = Inotify::new().map_err(e("inotify"))?;
    watch(&mut inotify);
    let ep = Epoll::new().map_err(e("epoll"))?;
    let timer = Timer::new().map_err(e("timerfd"))?;
    for (fd, t) in [
        (wl.fd(), T_WL),
        (wake.0.as_raw_fd(), T_MPV),
        (timer.as_raw_fd(), T_TIMER),
        (sig.as_raw_fd(), T_SIGNAL),
        (inotify.as_raw_fd(), T_INOTIFY),
        (own.as_raw_fd(), T_OWN),
    ] {
        ep.add(fd, t, true, false).map_err(e("epoll"))?;
    }
    if let Some((_, l)) = &hypr {
        ep.add(l.as_raw_fd(), T_HYPR, true, false).map_err(e("epoll"))?;
    }

    let entries = conf::initial(&conf);
    if entries.is_empty() {
        eprintln!("jelpaper: ayarlı duvar kağıdı yok; 'jelpaper set YOL' ile seçin");
    }
    let mut app = App {
        wl,
        ep,
        timer,
        armed: u64::MAX,
        wake,
        api,
        gpu,
        formats,
        hyprpaper: conf::load_hyprpaper(),
        conf,
        entries,
        revision: 0,
        outs: vec![],
        sources: vec![],
        last_id: T_CLIENT,
        peers: HashMap::new(),
        waiters: vec![],
        paused: false,
        battery: on_battery(),
        battery_at: now_ns(),
        stop: false,
    };
    let r = app.main_loop(&sig, &mut inotify, &own, hypr.as_ref().map(|h| &h.1));
    app.shutdown();
    let _ = std::fs::remove_file(&own_path);
    if let Some((path, _)) = hypr {
        let _ = std::fs::remove_file(path);
    }
    r.map_err(|e| format!("Wayland: {e}"))
}

/// Dizinler sonradan oluşabilir; yeniden çağrılması zararsızdır.
fn watch(i: &mut Inotify) {
    for d in [Some(conf::config_home().as_path()), conf::config_path().parent(), conf::hyprpaper_path().parent()] {
        let _ = d.map(|d| i.watch_dir(d));
    }
}

impl App {
    fn main_loop(
        &mut self,
        sig: &SignalFd,
        inotify: &mut Inotify,
        own: &UnixListener,
        hypr: Option<&UnixListener>,
    ) -> io::Result<()> {
        let mut evs = Vec::new();
        let mut msgs = Vec::new();
        // Kurulumda okunmuş mesajlar için ilk turda beklenmez.
        let mut wl_ready = true;
        loop {
            if wl_ready {
                let open = self.wl.pump(&mut msgs)?;
                for m in msgs.drain(..) {
                    self.wayland(m);
                }
                if !open {
                    eprintln!("jelpaper: compositor kapandı");
                    return Ok(());
                }
            }
            self.mpv_events();
            self.sync();
            self.render();
            self.pace();
            self.settle();
            if self.stop {
                return Ok(());
            }
            let done = self.wl.flush()?;
            self.ep.modify(self.wl.fd(), T_WL, true, !done)?;
            self.arm()?;

            self.ep.wait(&mut evs, -1)?;
            wl_ready = false;
            for ev in &evs {
                match ev.token {
                    T_WL => wl_ready = true,
                    T_MPV => drain(self.wake.0.as_raw_fd()),
                    T_TIMER => {
                        self.timer.ack();
                        self.armed = u64::MAX;
                    }
                    T_SIGNAL => {
                        while let Some(s) = sig.read() {
                            if s == signal::SIGHUP { self.reload() } else { self.stop = true }
                        }
                    }
                    T_INOTIFY => {
                        let names = inotify.read_names();
                        if names.iter().any(|n| matches!(n.as_str(), "" | "jelpaper" | "hypr" | "config.toml" | "hyprpaper.conf")) {
                            watch(inotify);
                            self.reload();
                        }
                    }
                    T_OWN => self.accept(own, false),
                    T_HYPR => {
                        if let Some(l) = hypr {
                            self.accept(l, true);
                        }
                    }
                    t => self.peer_event(t, ev.readable || ev.hangup),
                }
            }
        }
    }

    fn shutdown(&mut self) {
        for s in self.sources.drain(..) {
            s.player.close(self.gpu.as_mut());
        }
        for mut o in std::mem::take(&mut self.outs) {
            o.drop_bufs(&mut self.wl, |_| true);
            self.wl.destroy_surface(o.s);
        }
        let _ = self.wl.flush();
    }

    // ---- Wayland ----

    fn wayland(&mut self, mut m: Msg) {
        let a = &mut m.args;
        match (m.iface, m.op) {
            ("wl_registry", p::wl_registry::ev::GLOBAL) => {
                let (global, version) = (a.uint(), a.uint());
                let output = self.wl.bind_output(global, version);
                self.outs.push(Out {
                    global,
                    output,
                    name: String::new(),
                    mode: (0, 0),
                    int_scale: 1,
                    scale120: 120,
                    s: Surface::default(),
                    logical: (0, 0),
                    bufs: vec![],
                    front: 0,
                    callback: 0,
                    callback_at: 0,
                    want: None,
                    shown: None,
                    shown_size: (0, 0),
                    source: 0,
                    next: 0,
                    seq: 0,
                    failed: None,
                });
                if version < 2 {
                    // `done` olayı yok.
                    self.output_done(output);
                }
            }
            ("wl_registry", p::wl_registry::ev::GLOBAL_REMOVE) => {
                let global = a.uint();
                if let Some(i) = self.outs.iter().position(|o| o.global == global) {
                    let mut o = self.outs.remove(i);
                    o.drop_bufs(&mut self.wl, |_| true);
                    self.wl.destroy_surface(o.s);
                    self.wl.req(o.output, p::wl_output::req::RELEASE, &[]);
                    self.announce(&o.name, false);
                }
            }
            ("wl_output", op) => {
                use p::wl_output::ev;
                if op == ev::DONE {
                    return self.output_done(m.id);
                }
                let Some(o) = self.outs.iter_mut().find(|o| o.output == m.id) else { return };
                match op {
                    ev::MODE if a.uint() & p::wl_output::mode::CURRENT != 0 => o.mode = (a.int(), a.int()),
                    ev::SCALE => o.int_scale = a.int().clamp(1, 16),
                    ev::NAME => o.name = a.str(),
                    _ => {}
                }
            }
            ("zwlr_layer_surface_v1", op) => {
                use p::zwlr_layer_surface_v1::{ev, req};
                let Some(o) = self.outs.iter_mut().find(|o| o.s.layer == m.id) else { return };
                if op == ev::CLOSED {
                    // Ekran kapandı ya da yeniden kuruldu; bir sonraki wl_output.done yüzeyi geri getirir.
                    o.drop_bufs(&mut self.wl, |_| true);
                    self.wl.destroy_surface(std::mem::take(&mut o.s));
                    (o.logical, o.front, o.callback, o.source, o.next) = ((0, 0), 0, 0, 0, 0);
                    o.shown = None;
                } else if op == ev::CONFIGURE {
                    let (serial, w, h) = (a.uint(), a.uint(), a.uint());
                    self.wl.req(m.id, req::ACK_CONFIGURE, &[Arg::Uint(serial)]);
                    let new = (w.min(16384) as i32, h.min(16384) as i32);
                    if new != o.logical && new.0 > 0 && new.1 > 0 {
                        o.logical = new;
                        self.wl.set_size(&o.s, new.0, new.1, o.int_scale);
                    }
                    if o.front != 0 && o.s.viewport != 0 {
                        // Yeni kare hazır olana dek eskisi yeni boyuta gerilir.
                        self.wl.commit(o.s.surface);
                    }
                }
            }
            ("wp_fractional_scale_v1", _) => {
                if let Some(o) = self.outs.iter_mut().find(|o| o.s.fractional == m.id) {
                    o.scale120 = a.uint().clamp(12, 120 * 16);
                }
            }
            ("wl_callback", _) => {
                if let Some(o) = self.outs.iter_mut().find(|o| o.callback == m.id) {
                    o.callback = 0;
                }
            }
            ("wl_buffer", _) => {
                for o in &mut self.outs {
                    if let Some(b) = o.bufs.iter_mut().find(|b| b.id == m.id) {
                        b.busy = false;
                        self.trim(self.outs_index(m.id));
                        return;
                    }
                }
            }
            _ => {}
        }
    }

    fn output_done(&mut self, id: u32) {
        let Some(o) = self.outs.iter_mut().find(|o| o.output == id) else { return };
        if o.s.surface != 0 {
            return;
        }
        if o.name.is_empty() {
            o.name = format!("output-{}", o.global);
        }
        o.s = self.wl.create_surface(o.output);
        let name = o.name.clone();
        o.want = conf::lookup(&self.entries, &name).map(|e| key(&e.path, e.fit, self.revision));
        self.announce(&name, true);
    }

    fn announce(&mut self, name: &str, added: bool) {
        for (t, peer) in &mut self.peers {
            if let Peer::Hypr { c, .. } = peer {
                c.monitor(None, name, added);
                let _ = self.ep.modify(peer.fd(), *t, true, true);
            }
        }
    }

    // ---- çözücüler ----

    fn mpv_events(&mut self) {
        let mut dead = Vec::new();
        for s in &mut self.sources {
            for ev in s.player.events() {
                match ev {
                    Ev::Loaded => {
                        s.loaded = true;
                        s.image = s.player.is_image();
                    }
                    Ev::Failed(e) => dead.push((s.id, e)),
                }
            }
            // Dosya bilgisi gelmeden kare alınmaz: resim mi video mu bilinmeli.
            if s.loaded && s.player.new_frame() {
                s.pending = true;
            }
            if s.seq == 0 && !s.pending && now_ns() > s.started + LOAD_NS {
                dead.push((s.id, "dosyadan görüntü alınamadı".into()));
            }
        }
        for (id, e) in dead {
            self.fail(id, &e);
        }
    }

    /// Kaynağı kapatır; onu bekleyen ekranlar eski görüntüde kalır.
    fn fail(&mut self, id: u64, why: &str) {
        let Some(i) = self.sources.iter().position(|s| s.id == id) else { return };
        let s = self.sources.remove(i);
        eprintln!("jelpaper: {}: {why}", s.key.path.display());
        for o in &mut self.outs {
            if o.next == id {
                o.next = 0;
                o.failed = Some((s.key.clone(), why.into()));
                o.want = o.shown.clone();
            }
            if o.source == id {
                o.source = 0;
            }
        }
        s.player.close(self.gpu.as_mut());
    }

    /// İstenen ile görünen farklıysa çözücü başlatır, kullanılmayanları kapatır.
    fn sync(&mut self) {
        for i in 0..self.outs.len() {
            let o = &self.outs[i];
            let Some(want) = o.want.clone().filter(|_| o.ready()) else { continue };
            let next = self.sources.iter().find(|s| s.id == o.next);
            if o.shown.as_ref() == Some(&want) && (o.source != 0 || o.shown_size == o.size()) {
                self.outs[i].next = 0;
                continue;
            }
            if next.is_some_and(|s| s.key == want) {
                continue;
            }
            let failed_same = o.failed.as_ref().is_some_and(|f| f.0 == want) && o.shown.as_ref() == Some(&want);
            if failed_same {
                // Boyut değişti ama dosya artık açılamıyor: eldeki kare gerilmiş olarak kalır.
                continue;
            }
            let id = match self.sources.iter().find(|s| s.key == want) {
                Some(s) => s.id,
                None => match self.start(want.clone()) {
                    Ok(id) => id,
                    Err(e) => {
                        eprintln!("jelpaper: {}: {e}", want.path.display());
                        let o = &mut self.outs[i];
                        o.want = o.shown.clone();
                        (o.failed, o.next) = (Some((want, e)), 0);
                        continue;
                    }
                },
            };
            self.outs[i].next = id;
        }
        let used = |id| self.outs.iter().any(|o| o.source == id || o.next == id);
        let (keep, drop): (Vec<_>, Vec<_>) = std::mem::take(&mut self.sources).into_iter().partition(|s| used(s.id));
        self.sources = keep;
        for s in drop {
            s.player.close(self.gpu.as_mut());
        }
    }

    fn start(&mut self, key: Key) -> Result<u64, String> {
        if !key.path.is_file() {
            return Err("dosya yok ya da okunamıyor".into());
        }
        let o = Options {
            fit: key.fit,
            background: self.conf.background,
            hwdec: &self.conf.hwdec,
            start: None,
            wake_fd: self.wake.1.as_raw_fd(),
        };
        // Döşeme mpv'de yok: kendi boyutunda belleğe çizilip kopyalanır.
        let gpu = self.gpu.as_mut().filter(|_| key.fit != Fit::Tile);
        let gl = gpu.is_some();
        let node = self.wl.gpu_info().filter(|_| gl).and_then(|(n, _)| {
            std::fs::OpenOptions::new().read(true).write(true).open(n).ok().map(OwnedFd::from)
        });
        let player = Player::open(self.api, &key.path, &o, gpu.map(|g| (g, node)))?;
        self.last_id += 1;
        self.sources.push(Source {
            id: self.last_id,
            key,
            player,
            gl,
            started: now_ns(),
            loaded: false,
            image: false,
            pending: false,
            seq: 0,
            drawn_at: 0,
            paused: false,
        });
        Ok(self.last_id)
    }

    // ---- çizim ----

    fn render(&mut self) {
        let mut failed = Vec::new();
        for s in &mut self.sources {
            let now = now_ns();
            if s.pending && s.seq > 0 && self.conf.max_fps > 0 {
                // Çeyrek kare pay: 60'ı 30'a bölerken sınırdaki kareler atlanmasın.
                let gap = 1_000_000_000 / self.conf.max_fps as u64;
                if now < s.drawn_at + gap - gap / 4 {
                    s.player.skip(self.gpu.as_mut().filter(|_| s.gl));
                    s.pending = false;
                }
            }
            for o in &mut self.outs {
                let first = o.next == s.id && (s.pending || s.seq > 0);
                let resized = o.source == s.id && s.seq > 0 && o.shown_size != o.size();
                let fresh = o.source == s.id && o.callback == 0 && (s.pending || o.seq != s.seq);
                if !o.ready() || !(first || resized || fresh) {
                    continue;
                }
                match draw(&mut self.wl, self.gpu.as_mut(), &self.formats, o, s, self.conf.background) {
                    Ok(false) => {} // boş tampon yok; bırakılınca yeniden denenir
                    Ok(true) => {
                        if s.pending {
                            s.pending = false;
                            s.seq += 1;
                            s.drawn_at = now;
                        }
                        o.seq = s.seq;
                        if first {
                            o.next = 0;
                            o.failed = None;
                            o.shown = Some(s.key.clone());
                            o.source = if s.image { 0 } else { s.id };
                        }
                    }
                    Err(e) => {
                        failed.push((s.id, e));
                        break;
                    }
                }
            }
        }
        if self.gpu.as_ref().is_some_and(|g| g.is_lost()) {
            eprintln!("jelpaper: GPU sıfırlandı, yeniden açılıyor");
            return self.reopen_gpu();
        }
        for (id, e) in failed {
            self.fail(id, &e);
        }
        for i in 0..self.outs.len() {
            self.trim(Some(i));
        }
    }

    fn outs_index(&self, buffer: u32) -> Option<usize> {
        self.outs.iter().position(|o| o.bufs.iter().any(|b| b.id == buffer))
    }

    /// Durağan görüntüde yalnızca ekrandaki tampon tutulur.
    fn trim(&mut self, i: Option<usize>) {
        let Some(o) = i.and_then(|i| self.outs.get_mut(i)) else { return };
        if o.source == 0 {
            let front = o.front;
            o.drop_bufs(&mut self.wl, |b| b.id != front && !b.busy);
        }
    }

    fn reopen_gpu(&mut self) {
        for s in self.sources.drain(..) {
            s.player.close(self.gpu.as_mut());
        }
        for o in &mut self.outs {
            // Ekrandaki tampon compositor'da yaşamayı sürdürür.
            o.drop_bufs(&mut self.wl, |b| matches!(b.store, Store::Gpu(_)));
            (o.source, o.next) = (0, 0);
            o.shown_size = (0, 0);
        }
        self.gpu = None;
        if let Some((g, f)) = open_gpu(&self.wl, &self.conf) {
            (self.gpu, self.formats) = (Some(g), f);
        }
    }

    // ---- hız ve zaman ----

    fn hold(&self) -> bool {
        self.paused || (self.battery && self.conf.pause_on_battery)
    }

    /// Görünmeyen, kullanıcının ya da pilin durdurduğu videoları duraklatır.
    fn pace(&mut self) {
        let now = now_ns();
        if self.sources.iter().any(|s| !s.image) && now >= self.battery_at + BATTERY_NS {
            self.battery = on_battery();
            self.battery_at = now;
        }
        let hold = self.hold();
        for s in self.sources.iter_mut().filter(|s| s.seq > 0 && !s.image) {
            let seen = self.outs.iter().any(|o| o.next == s.id || (o.source == s.id && o.visible(now)));
            if s.paused != (hold || !seen) {
                s.paused = !s.paused;
                s.player.set_pause(s.paused);
            }
        }
    }

    fn arm(&mut self) -> io::Result<()> {
        let mut at = u64::MAX;
        for s in &self.sources {
            if s.seq == 0 {
                at = at.min(s.started + LOAD_NS + MS);
            } else if !s.image {
                at = at.min(self.battery_at + BATTERY_NS);
                if !s.paused {
                    let shown = self.outs.iter().filter(|o| o.source == s.id && o.callback != 0);
                    at = shown.map(|o| o.callback_at + HIDDEN_NS + MS).fold(at, u64::min);
                }
            }
        }
        // Yalnızca öne alınır: her karede sistem çağrısı yapmamak için geç kalan çalış zararsızdır.
        if at < self.armed {
            self.armed = at;
            self.timer.set(Some(Duration::from_nanos(at.saturating_sub(now_ns()))))?;
        }
        Ok(())
    }

    // ---- ayar ----

    fn reload(&mut self) {
        let new = match conf::load() {
            Ok(c) => c,
            Err(e) => return eprintln!("jelpaper: {e}; eski ayar sürüyor"),
        };
        let hyprpaper = conf::load_hyprpaper();
        let old = std::mem::replace(&mut self.conf, new);
        let new = &self.conf;
        let entries = if new.entries != old.entries && !new.entries.is_empty() {
            Some(new.entries.clone())
        } else if new.entries.is_empty() && hyprpaper != self.hyprpaper && !hyprpaper.is_empty() {
            Some(hyprpaper.clone())
        } else {
            None
        };
        self.hyprpaper = hyprpaper;
        let regpu = new.gpu != old.gpu;
        if regpu || (&new.hwdec, new.background) != (&old.hwdec, old.background) {
            self.revision += 1;
        } else if entries.is_none() {
            return;
        }
        if regpu {
            self.reopen_gpu();
        }
        if let Some(e) = entries {
            self.entries = e;
        }
        for o in &mut self.outs {
            if let Some(e) = conf::lookup(&self.entries, &o.name) {
                o.want = Some(key(&e.path, e.fit, self.revision));
            }
        }
    }

    // ---- istekler ----

    fn accept(&mut self, l: &UnixListener, hypr: bool) {
        while let Ok((sock, _)) = l.accept() {
            if self.peers.len() >= MAX_CLIENTS || sock.set_nonblocking(true).is_err() {
                continue;
            }
            self.last_id += 1;
            if self.ep.add(sock.as_raw_fd(), self.last_id, true, false).is_err() {
                continue;
            }
            let peer = if hypr {
                Peer::Hypr { sock, c: hw::Client::default(), closing: false }
            } else {
                Peer::Own { sock, buf: vec![] }
            };
            self.peers.insert(self.last_id, peer);
        }
    }

    fn drop_peer(&mut self, t: u64) {
        if let Some(p) = self.peers.remove(&t) {
            let _ = self.ep.remove(p.fd());
        }
        // İstek yine de tamamlanır ve kaydedilir; yalnızca yanıt gidecek yer kalmaz.
    }

    fn peer_event(&mut self, t: u64, readable: bool) {
        let mut tmp = [0u8; 16384];
        loop {
            if !readable {
                break;
            }
            let Some(peer) = self.peers.get_mut(&t) else { return };
            let n = match peer.sock().read(&mut tmp) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return self.drop_peer(t),
            };
            match peer {
                Peer::Own { buf, .. } if n > 0 => {
                    buf.extend_from_slice(&tmp[..n]);
                    if buf.len() > ipc::MAX_REQUEST {
                        return self.drop_peer(t);
                    }
                }
                Peer::Own { buf, .. } => {
                    let text = String::from_utf8(std::mem::take(buf)).unwrap_or_default();
                    // Okuma ucu kapandı ve hep okunabilir kalır; yanıta dek dinlenmez.
                    let _ = self.ep.remove(peer.fd());
                    if let Some(r) = self.command(t, &text) {
                        self.reply(t, r);
                    }
                    return;
                }
                Peer::Hypr { .. } if n == 0 => return self.drop_peer(t),
                Peer::Hypr { c, closing, .. } => match c.feed(&tmp[..n]) {
                    Ok(reqs) => reqs.into_iter().for_each(|r| self.hypr_request(t, r)),
                    Err(_) => {
                        *closing = true;
                        break;
                    }
                },
            }
        }
        self.flush_hypr(t);
    }

    fn flush_hypr(&mut self, t: u64) {
        let Some(Peer::Hypr { sock, c, closing }) = self.peers.get_mut(&t) else { return };
        while !c.out.is_empty() {
            match sock.write(&c.out) {
                Ok(n) if n > 0 => drop(c.out.drain(..n)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                _ => return self.drop_peer(t),
            }
        }
        if *closing || c.out.len() > 1 << 20 {
            return self.drop_peer(t);
        }
        let _ = self.ep.modify(sock.as_raw_fd(), t, true, !c.out.is_empty());
    }

    fn reply(&mut self, t: u64, r: Result<String, String>) {
        if let Some(Peer::Own { mut sock, .. }) = self.peers.remove(&t) {
            let text = match r {
                Ok(s) => format!("+{s}"),
                Err(s) => format!("-{s}"),
            };
            // Yanıtlar soket tamponuna sığar; okumayan istemci döngüyü en çok bu kadar bekletebilir.
            let _ = sock.set_nonblocking(false);
            let _ = sock.set_write_timeout(Some(Duration::from_millis(200)));
            let _ = sock.write_all(text.as_bytes());
        }
    }

    /// `None`: yanıt sonra gelecek.
    fn command(&mut self, t: u64, text: &str) -> Option<Result<String, String>> {
        let f: Vec<&str> = text.split('\0').collect();
        Some(match f[..] {
            ["set", path, output, fit] => {
                let Some(fit) = Fit::parse(fit) else { return Some(Err("bilinmeyen sığdırma kipi".into())) };
                match self.set(t, 0, path, output, fit) {
                    Ok(()) => return None,
                    Err(e) => Err(e.1),
                }
            }
            ["pause"] | ["resume"] => {
                self.paused = f[0] == "pause";
                Ok(String::new())
            }
            ["stop"] => {
                self.stop = true;
                Ok(String::new())
            }
            ["current", output] => self
                .outs
                .iter()
                .filter(|o| output.is_empty() || o.name == output)
                .find_map(|o| o.shown.as_ref())
                .map(|k| k.path.to_string_lossy().into_owned())
                .ok_or_else(|| "duvar kağıdı yok".into()),
            ["status"] => Ok(self.status()),
            ["frame", out, output] => self.frame(Path::new(out), output).map(|_| String::new()),
            _ => Err("anlaşılmayan istek".into()),
        })
    }

    fn set(&mut self, client: u64, obj: u32, path: &str, output: &str, fit: Fit) -> Result<(), (u32, String)> {
        let output = if output.is_empty() { "*" } else { output };
        let path = PathBuf::from(path);
        if !path.is_absolute() || !path.is_file() {
            return Err((hw::ERR_PATH, format!("dosya yok: {}", path.display())));
        }
        let key = key(&path, fit, self.revision);
        let mut outputs = Vec::new();
        for o in self.outs.iter_mut().filter(|o| output == "*" || o.name == output) {
            o.want = Some(key.clone());
            o.failed = None;
            outputs.push(o.global);
        }
        if outputs.is_empty() && output != "*" {
            return Err((hw::ERR_MONITOR, format!("ekran yok: {output}")));
        }
        self.waiters.push(Waiter { client, obj, outputs, key, entry: Entry { output: output.into(), path, fit } });
        Ok(())
    }

    /// Sonuçlanan istekleri yanıtlar, başarılı olanı kalıcı kılar.
    fn settle(&mut self) {
        for w in std::mem::take(&mut self.waiters) {
            let outs = || self.outs.iter().filter(|o| w.outputs.contains(&o.global));
            let failure = outs().find_map(|o| o.failed.as_ref().filter(|f| f.0 == w.key).map(|f| f.1.clone()));
            let waiting = outs().any(|o| o.want.as_ref() == Some(&w.key) && o.shown.as_ref() != Some(&w.key));
            if failure.is_none() && waiting {
                self.waiters.push(w);
                continue;
            }
            if failure.is_none() {
                conf::put(&mut self.entries, w.entry);
                if let Err(e) = conf::save_state(&self.entries) {
                    eprintln!("jelpaper: seçim kaydedilemedi: {e}");
                }
            }
            if w.obj == 0 {
                self.reply(w.client, failure.map_or(Ok(String::new()), Err));
            } else if let Some(Peer::Hypr { c, .. }) = self.peers.get_mut(&w.client) {
                c.done(w.obj, if failure.is_some() { Err(hw::ERR_PATH) } else { Ok(()) });
                self.flush_hypr(w.client);
            }
        }
    }

    fn hypr_request(&mut self, t: u64, r: hw::Req) {
        let r = match r {
            hw::Req::Apply { obj, path, monitor, fit } => match self.set(t, obj, &path, &monitor, fit) {
                Ok(()) => return,
                Err(e) => Err((obj, e.0)),
            },
            r => Ok(r),
        };
        let Some(Peer::Hypr { c, .. }) = self.peers.get_mut(&t) else { return };
        match r {
            Err((obj, code)) => c.done(obj, Err(code)),
            Ok(hw::Req::Manager { obj }) => self.outs.iter().for_each(|o| c.monitor(Some(obj), &o.name, true)),
            Ok(hw::Req::Status { obj }) => {
                for o in &self.outs {
                    if let Some(k) = &o.shown {
                        c.active(obj, &o.name, &k.path.to_string_lossy());
                    }
                }
            }
            Ok(hw::Req::Roundtrip { seq }) => c.roundtrip_done(seq),
            Ok(hw::Req::Apply { .. }) => {}
        }
    }

    fn status(&self) -> String {
        let yes = |b| if b { "evet" } else { "hayır" };
        let gpu = self.gpu.as_ref().map_or("cpu".into(), |g| format!("gpu ({})", g.describe()));
        let mut s = format!("çizim: {gpu}\nduraklatıldı: {}\npilde: {}\n", yes(self.paused), yes(on_battery()));
        for o in &self.outs {
            let (w, h) = o.shown_size;
            s += &format!("{}: ", o.name);
            let Some(k) = &o.shown else {
                s += "boş\n";
                continue;
            };
            s += &format!("{} [{} {w}x{h}] ", k.path.display(), k.fit.name());
            s += &match self.sources.iter().find(|s| s.id == o.source) {
                None => "durağan".into(),
                Some(v) => {
                    let hwdec = v.player.property(c"hwdec-current").filter(|h| h != "no");
                    let state = if v.paused { "video, duruyor" } else { "video, oynuyor" };
                    format!("{state}, çözücü: {}, kare: {}", hwdec.as_deref().unwrap_or("işlemci"), v.seq)
                }
            };
            s.push('\n');
        }
        s
    }

    /// Ekrandaki kareyi yazar.
    fn frame(&mut self, out: &Path, output: &str) -> Result<(), String> {
        let o = self
            .outs
            .iter()
            .find(|o| if output.is_empty() { o.front != 0 } else { o.name == output })
            .ok_or("böyle bir ekran yok ya da duvar kağıdı boş")?;
        let b = o.bufs.iter().find(|b| b.id == o.front).ok_or("ekranda kare yok")?;
        let png = match (&b.store, self.gpu.as_mut()) {
            (Store::Shm(m, stride), _) => still::to_png(m.as_slice(), *stride, b.w, b.h),
            (Store::Gpu(t), Some(g)) => {
                let mut f = g.frame(t)?;
                let px = f.read_pixels(Rect::new(0, 0, b.w, b.h));
                f.finish()?;
                if px.is_empty() {
                    return Err("GPU'dan okunamadı".into());
                }
                still::to_png(&px, b.w as usize * 4, b.w, b.h)
            }
            _ => return Err("GPU kapalı".into()),
        };
        std::fs::write(out, png).map_err(|e| format!("{}: {e}", out.display()))
    }
}

impl Peer {
    fn sock(&mut self) -> &mut UnixStream {
        match self {
            Peer::Own { sock, .. } | Peer::Hypr { sock, .. } => sock,
        }
    }
    fn fd(&self) -> RawFd {
        match self {
            Peer::Own { sock, .. } | Peer::Hypr { sock, .. } => sock.as_raw_fd(),
        }
    }
}

fn key(path: &Path, fit: Fit, revision: u32) -> Key {
    let stamp = std::fs::metadata(path).map_or((0, 0, 0, 0), |m| (m.mtime(), m.mtime_nsec(), m.len(), m.ino()));
    Key { path: path.into(), fit, stamp, revision }
}

/// Kaynağın karesini ekrana koyar. `false`: boş tampon yok.
fn draw(
    wl: &mut Wl,
    gpu: Option<&mut Gpu>,
    formats: &[(u32, Vec<u64>)],
    o: &mut Out,
    s: &mut Source,
    background: u32,
) -> Result<bool, String> {
    let (w, h) = o.size();
    let mut gpu = gpu.filter(|_| s.gl);
    let fits = |b: &Buf| (b.w, b.h) == (w, h) && matches!(b.store, Store::Gpu(_)) == s.gl;
    let front = o.front;
    o.drop_bufs(wl, |b| !b.busy && b.id != front && !fits(b));
    // Ekrandakinin üstüne yazılmaz: `frame` onu okur, compositor da bırakmamış olabilir.
    let i = match o.bufs.iter().position(|b| !b.busy && b.id != front && fits(b)) {
        Some(i) => i,
        None if o.bufs.len() >= MAX_BUFFERS => return Ok(false),
        None => {
            let (id, store) = match &mut gpu {
                Some(g) => {
                    let t = g.create_target(w, h, formats)?;
                    (wl.dmabuf_buffer(t.dmabuf()).map_err(|e| e.to_string())?, Store::Gpu(t))
                }
                None => {
                    let stride = (w as usize * 4).next_multiple_of(64);
                    let (id, map) = wl.shm_buffer(w, h, stride).map_err(|e| e.to_string())?;
                    (id, Store::Shm(map, stride))
                }
            };
            o.bufs.push(Buf { id, w, h, busy: false, store });
            o.bufs.len() - 1
        }
    };
    let b = &mut o.bufs[i];
    match (&mut b.store, gpu) {
        (Store::Gpu(t), Some(g)) => {
            if let Some(f) = s.player.draw_gl(g, t)? {
                wait_fence(&f);
            }
        }
        (Store::Shm(map, stride), _) if s.key.fit == Fit::Tile => {
            let (iw, ih) = s.player.size().ok_or("görüntü boyutu bilinmiyor")?;
            let from = (iw as usize * 4).next_multiple_of(64);
            let mut px = vec![0u8; from * ih as usize];
            s.player.draw_sw(&mut px, from, iw, ih)?;
            tile(map.as_mut_slice(), *stride, (w, h), &px, from, (iw, ih));
        }
        (Store::Shm(map, stride), _) if s.key.fit == Fit::Contain => {
            // mpv'nin yazılım çizicisi kenarları hep siyah bırakır; onları burada boyarız.
            let (x, y, iw, ih) = contain((w, h), s.player.size().ok_or("görüntü boyutu bilinmiyor")?);
            let px = map.as_mut_slice();
            px.as_chunks_mut().0.fill(background.to_le_bytes());
            s.player.draw_sw(&mut px[y as usize * *stride + x as usize * 4..], *stride, iw, ih)?;
        }
        (Store::Shm(map, stride), _) => s.player.draw_sw(map.as_mut_slice(), *stride, w, h)?,
        _ => return Err("GPU kapalı".into()),
    }
    b.busy = true;
    let id = b.id;
    let cb = wl.present(o.s.surface, id, o.callback == 0);
    if cb != 0 {
        (o.callback, o.callback_at) = (cb, now_ns());
    }
    (o.front, o.shown_size) = (id, (w, h));
    Ok(true)
}

/// Ortalanmış, oranı korunmuş (x, y, w, h).
fn contain((w, h): (i32, i32), (iw, ih): (i32, i32)) -> (i32, i32, i32, i32) {
    let (w6, h6, iw6, ih6) = (w as i64, h as i64, iw as i64, ih as i64);
    let (nw, nh) = if iw6 * h6 > ih6 * w6 { (w, (ih6 * w6 / iw6) as i32) } else { ((iw6 * h6 / ih6) as i32, h) };
    let (nw, nh) = (nw.max(1), nh.max(1));
    ((w - nw) / 2, (h - nh) / 2, nw, nh)
}

/// Sol üstten başlayarak döşer.
fn tile(dst: &mut [u8], stride: usize, (w, h): (i32, i32), src: &[u8], from: usize, (iw, ih): (i32, i32)) {
    let (line, step) = (w as usize * 4, iw as usize * 4);
    for (y, row) in dst.chunks_mut(stride).take(h as usize).enumerate() {
        let s = &src[(y % ih as usize) * from..][..step];
        for d in row[..line].chunks_mut(step) {
            d.copy_from_slice(&s[..d.len()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_repeat() {
        let src: Vec<u8> = (0..6u8).flat_map(|i| [i; 4]).collect(); // 3x2
        let mut dst = vec![9u8; 32 * 3];
        tile(&mut dst, 32, (7, 3), &src, 12, (3, 2));
        let row = |y: usize| (0..8).map(|x| dst[y * 32 + x * 4]).collect::<Vec<_>>();
        assert_eq!(row(0), [0, 1, 2, 0, 1, 2, 0, 9]);
        assert_eq!(row(1), [3, 4, 5, 3, 4, 5, 3, 9]);
        assert_eq!(row(2), row(0));
    }

    #[test]
    fn contain_centers() {
        assert_eq!(contain((1920, 1200), (1000, 500)), (0, 120, 1920, 960));
        assert_eq!(contain((1920, 1200), (300, 600)), (660, 0, 600, 1200));
        assert_eq!(contain((10, 10), (16384, 1)), (0, 4, 10, 1));
    }

    #[test]
    fn battery_states() {
        let dir = std::env::temp_dir().join(format!("jelpaper-pil-{}", std::process::id()));
        let put = |dev: &str, file: &str, v: &str| {
            std::fs::create_dir_all(dir.join(dev)).unwrap();
            std::fs::write(dir.join(dev).join(file), format!("{v}\n")).unwrap();
        };
        assert!(!battery_in(&dir));
        put("mouse", "type", "Battery");
        put("mouse", "scope", "Device");
        put("mouse", "status", "Discharging");
        put("ADP0", "type", "Mains");
        put("ADP0", "online", "0");
        assert!(!battery_in(&dir));
        put("BAT0", "type", "Battery");
        put("BAT0", "status", "Discharging");
        assert!(battery_in(&dir));
        put("ADP0", "online", "1");
        assert!(!battery_in(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

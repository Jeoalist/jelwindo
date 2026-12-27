//! Sunucunun durumu, olay döngüsü, zamanlayıcılar ve "kirli" işlerin toplu yapılması.

pub use crate::buffer::Buffer;
pub use crate::client::{Args, Client, G, Global, Obj, Object};
pub use crate::compositor::{Role, Surface};
pub use crate::layer::LayerSurf;
pub use crate::lock::Lock;
pub use crate::output::Output;
pub use crate::wm::{Win, Workspace};
pub use crate::xdg::Popup;
pub use jw_render::{Rect, Region};

use crate::{debug, error, info, warn};
use jw_backend::{Backend, BackendEvent, InputConfig};
use jw_config::Config;
use jw_ipc::{Ipc, IpcEvent};
use jw_sys::{Epoll, Inotify, SignalFd, Timer, signal};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::time::Duration;

pub type Cid = u32;
pub type Sid = u32;
pub type Bid = u32;
/// Pencere kimliği; IPC adresi olarak da kullanılır.
pub type Wid = u64;

/// epoll belirteçleri: üst 32 bit tür, alt 32 bit kimlik.
pub mod tok {
    pub const CLIENT: u64 = 1 << 32;
    pub const BACKEND: u64 = 2 << 32;
    pub const LISTEN: u64 = 3 << 32;
    pub const TIMER: u64 = 4 << 32;
    pub const SIGNAL: u64 = 5 << 32;
    pub const INOTIFY: u64 = 6 << 32;
    pub const IPC: u64 = 7 << 32;
    pub const X11: u64 = 8 << 32;
    pub const SATELLITE: u64 = 9 << 32;
}

/// Zamanlayıcı türleri; hepsi tek timerfd'yi paylaşır.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tm {
    BindRepeat,
    Idle(u32),
    /// Döşeme değişiminde istemcileri bekleme süresi doldu.
    Hold(u32),
    /// Hasarsız commit'lerin kare geri çağrıları.
    Vblank(u32),
    /// `Presented` gelmedi.
    Watchdog(u32),
    Cursor,
    Listen,
    Exit,
    /// Çöken xwayland-satellite'ten sonra yeniden dinleme.
    X11,
    /// Kopan IPC/kilit gibi durumlarda bir kez daha dene.
    Ping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RendererPref {
    Auto,
    Gpu,
    Cpu,
}

pub struct Options {
    pub config: PathBuf,
    pub runtime_dir: PathBuf,
    pub renderer: RendererPref,
    pub test_ipc: bool,
    /// `drm`, `wayland`, `headless`
    pub backend_name: &'static str,
    pub startup: bool,
    pub exit_after: Option<Duration>,
}

pub struct Server {
    pub opts: Options,
    pub cfg: Config,
    pub cfg_errors: Vec<String>,
    pub backend: Box<dyn Backend>,
    pub ep: Epoll,
    timer: Timer,
    timers: Vec<(u64, Tm)>,
    timer_set: Option<u64>,
    signals: Option<SignalFd>,
    inotify: Option<Inotify>,
    pub listener: UnixListener,
    socket_name: String,
    /// Kilidi süreç boyunca tutar; başka compositor aynı adı alamaz.
    _socket_lock: File,

    pub globals: Vec<Global>,
    pub clients: BTreeMap<Cid, Client>,
    pub surfs: HashMap<Sid, Surface>,
    pub bufs: HashMap<Bid, Buffer>,
    pub wins: BTreeMap<Wid, Win>,
    pub popups: BTreeMap<u32, Popup>,
    pub layers: BTreeMap<u32, LayerSurf>,
    pub outs: Vec<Output>,
    pub wss: BTreeMap<i32, Workspace>,
    pub lock: Option<Lock>,

    pub r: crate::render::Renderer,
    pub copies: Vec<crate::screencopy::Copy>,

    // wm
    pub active: Option<Wid>,
    pub focused_out: u32,
    pub prev_ws: i32,
    pub focus_seq: u64,
    pub tokens: Vec<(String, bool)>,

    // koltuk
    pub kb: crate::seat::Kb,
    pub ptr: crate::seat::Ptr,
    pub kb_layer: Option<u32>,
    pub popup_grab: Vec<u32>,
    pub constraints: Vec<crate::seat::Constraint>,
    pub inhibitors: Vec<crate::seat::Inhibitor>,
    pub idle_inhibitors: Vec<(Cid, u32, Sid)>,
    /// Son bakışta görünen bir engel vardı.
    pub idle_held: bool,
    pub idle: Vec<crate::seat::IdleNotif>,
    pub last_activity: u64,
    pub data: crate::data::Data,

    pub x11: crate::xwayland::X11,
    pub ipc: Option<Ipc>,
    ipc_fds: Vec<(RawFd, bool)>,
    pub ipc_events: Vec<IpcEvent>,
    pub ipc_ws: HashSet<i32>,

    next_id: u32,
    pub serial: u32,
    pub running: bool,
    pub active_session: bool,
    pub dpms: bool,
    /// `hyprctl kill`: sonraki tıklama, altındaki pencerenin istemcisini koparır.
    pub kill_pick: bool,
    /// `Host::run` sırasında `ipc` dışarıdadır; çocuk ortamı imzayı buradan alır.
    ipc_signature: String,
    /// Toplu yapılacak işler (`settle`).
    pub dirty_layout: bool,
    pub dirty_focus: bool,
    pub dirty_pointer: bool,
}

pub fn input_config(c: &Config) -> InputConfig {
    InputConfig {
        sensitivity: c.input.sensitivity,
        natural_scroll: c.input.natural_scroll,
        tap: c.input.touchpad.tap,
        scroll_factor: c.input.touchpad.scroll_factor,
        touchpad_natural_scroll: c.input.touchpad.natural_scroll,
        disable_while_typing: c.input.touchpad.disable_while_typing,
    }
}

pub fn preferred_modes(c: &Config) -> Vec<(String, i32, i32, i32)> {
    c.outputs
        .iter()
        .filter_map(|o| match o.mode {
            jw_config::Mode::Preferred => None,
            jw_config::Mode::Fixed { w, h, refresh_mhz } => Some((o.name.clone(), w, h, refresh_mhz)),
        })
        .collect()
}

/// `wayland-N` soketini açar. Kilit dosyası libwayland ile aynı anlaşmayı izler, çalışan oturumun soketi ezilmez.
fn open_socket(dir: &std::path::Path) -> io::Result<(UnixListener, String, File)> {
    for n in 1..100 {
        let name = format!("wayland-{n}");
        let lock = File::options().create(true).truncate(false).write(true).open(dir.join(format!("{name}.lock")))?;
        if lock.try_lock().is_err() {
            continue;
        }
        let path = dir.join(&name);
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path)?;
        l.set_nonblocking(true)?;
        return Ok((l, name, lock));
    }
    Err(io::Error::other("boş wayland-N soketi yok"))
}

impl Server {
    pub fn new(
        opts: Options,
        cfg: Config,
        cfg_errors: Vec<String>,
        backend: Box<dyn Backend>,
        signals: Option<SignalFd>,
    ) -> io::Result<Server> {
        let ep = Epoll::new()?;
        let timer = Timer::new()?;
        let (listener, socket_name, lock_file) = open_socket(&opts.runtime_dir)?;
        ep.add(timer.as_raw_fd(), tok::TIMER, true, false)?;
        ep.add(listener.as_raw_fd(), tok::LISTEN, true, false)?;
        for fd in backend.fds() {
            ep.add(fd, tok::BACKEND, true, false)?;
        }
        if let Some(s) = &signals {
            ep.add(s.as_raw_fd(), tok::SIGNAL, true, false)?;
        }
        let mut inotify = Inotify::new().ok();
        if let (Some(i), Some(dir)) = (&mut inotify, opts.config.parent()) {
            match i.watch_dir(dir) {
                Ok(()) => ep.add(i.as_raw_fd(), tok::INOTIFY, true, false)?,
                Err(e) => warn!("ayar dizini izlenemiyor ({}): {e}", dir.display()),
            }
        }
        let x11 = crate::xwayland::X11::open(&cfg);
        for (n, fd) in x11.fds().into_iter().enumerate() {
            ep.add(fd, tok::X11 + n as u64, true, false)?;
        }
        let ipc = match Ipc::new(&opts.runtime_dir, &jw_ipc::make_signature()) {
            Ok(mut i) => {
                i.set_test_enabled(opts.test_ipc);
                if let Some(Err(e)) = x11.display().map(|d| i.set_x11_display(&d)) {
                    warn!("x11-display yazılamadı: {e}");
                }
                if let Err(e) = i.set_wayland_display(&socket_name) {
                    warn!("hyprland.lock yazılamadı: {e}");
                }
                Some(i)
            }
            Err(e) => {
                error!("IPC açılamadı: {e}");
                None
            }
        };
        let ipc_signature = ipc.as_ref().map(|i| i.signature().to_string()).unwrap_or_default();
        let kb = crate::seat::Kb::new(&cfg);
        let mut s = Server {
            cfg,
            cfg_errors,
            backend,
            ep,
            timer,
            timers: Vec::new(),
            timer_set: None,
            signals,
            inotify,
            listener,
            socket_name,
            _socket_lock: lock_file,
            globals: Vec::new(),
            clients: BTreeMap::new(),
            surfs: HashMap::new(),
            bufs: HashMap::new(),
            wins: BTreeMap::new(),
            popups: BTreeMap::new(),
            layers: BTreeMap::new(),
            outs: Vec::new(),
            wss: BTreeMap::new(),
            lock: None,
            r: crate::render::Renderer::default(),
            copies: Vec::new(),
            active: None,
            focused_out: 0,
            prev_ws: 1,
            focus_seq: 0,
            tokens: Vec::new(),
            kb,
            ptr: crate::seat::Ptr::default(),
            kb_layer: None,
            popup_grab: Vec::new(),
            constraints: Vec::new(),
            inhibitors: Vec::new(),
            idle_inhibitors: Vec::new(),
            idle_held: false,
            idle: Vec::new(),
            last_activity: jw_sys::now_ns(),
            data: crate::data::Data::default(),
            x11,
            ipc,
            ipc_fds: Vec::new(),
            ipc_events: Vec::new(),
            ipc_ws: HashSet::new(),
            next_id: 1,
            serial: 1,
            running: true,
            active_session: true,
            dpms: true,
            kill_pick: false,
            ipc_signature,
            dirty_layout: true,
            dirty_focus: true,
            dirty_pointer: true,
            opts,
        };
        let ic = input_config(&s.cfg);
        s.backend.set_input_config(&ic);
        s.init_renderer();
        s.init_globals();
        s.sync_outputs();
        s.center_pointer();
        s.log_binds();
        if let Some(d) = s.opts.exit_after {
            s.arm(Tm::Exit, d.as_millis() as u64);
        }
        info!("dinleniyor: WAYLAND_DISPLAY={}", s.socket_name);
        Ok(s)
    }

    pub fn socket_name(&self) -> &str {
        &self.socket_name
    }

    pub fn new_id(&mut self) -> u32 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }

    pub fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1).max(1);
        self.serial
    }

    // ---- zamanlayıcılar ----

    pub fn arm(&mut self, t: Tm, ms: u64) {
        self.disarm(t);
        self.timers.push((jw_sys::now_ns() + ms * 1_000_000, t));
    }

    pub fn arm_ns(&mut self, t: Tm, at: u64) {
        self.disarm(t);
        self.timers.push((at, t));
    }

    pub fn disarm(&mut self, t: Tm) {
        self.timers.retain(|(_, x)| *x != t);
    }

    pub fn armed(&self, t: Tm) -> bool {
        self.timers.iter().any(|(_, x)| *x == t)
    }

    fn update_timer(&mut self) {
        let next = self.timers.iter().map(|t| t.0).min();
        if next != self.timer_set {
            self.timer_set = next;
            let after = next.map(|n| Duration::from_nanos(n.saturating_sub(jw_sys::now_ns())));
            if let Err(e) = self.timer.set(after) {
                error!("zamanlayıcı kurulamadı: {e}");
            }
        }
    }

    fn fire_timers(&mut self) {
        self.timer.ack();
        self.timer_set = None;
        let now = jw_sys::now_ns();
        let (due, rest) = std::mem::take(&mut self.timers).into_iter().partition(|(t, _)| *t <= now);
        self.timers = rest;
        let due: Vec<(u64, Tm)> = due;
        for (_, t) in due {
            match t {
                Tm::BindRepeat => self.bind_repeat(),
                Tm::Idle(i) => self.idle_timer(i),
                Tm::Hold(o) => self.release_hold(o, "süre doldu"),
                Tm::Vblank(o) => self.fake_vblank(o),
                Tm::Watchdog(o) => self.present_watchdog(o),
                Tm::Cursor => self.cursor_tick(),
                Tm::Listen => {
                    if let Err(e) = self.ep.add(self.listener.as_raw_fd(), tok::LISTEN, true, false) {
                        error!("dinleme sürdürülemedi: {e}");
                    }
                }
                Tm::Exit => {
                    info!("--exit-after süresi doldu, çıkılıyor");
                    self.running = false;
                }
                Tm::X11 => self.x11_listen(),
                Tm::Ping => self.ping_timeout(),
            }
        }
    }

    // ---- döngü ----

    pub fn run(&mut self) -> io::Result<()> {
        if self.opts.startup {
            self.session_started();
        }
        let mut evs = Vec::new();
        self.settle();
        while self.running {
            self.ep.wait(&mut evs, -1)?;
            self.handle(&evs)?;
        }
        for o in &self.outs {
            info!("{}: {}", o.info.name, o.stats.total());
        }
        info!("kapanıyor");
        self.flush_clients();
        Ok(())
    }

    fn handle(&mut self, evs: &[jw_sys::Event]) -> io::Result<()> {
        for e in evs {
            let low = e.token as u32;
            match e.token & !0xffff_ffff {
                tok::CLIENT => {
                    if e.readable || e.hangup {
                        self.client_readable(low);
                    }
                }
                tok::BACKEND => self.backend_ready()?,
                tok::LISTEN => self.accept_clients(),
                tok::TIMER => self.fire_timers(),
                tok::SIGNAL => self.signal_ready(),
                tok::INOTIFY => {
                    let names = self.inotify.as_mut().map(|i| i.read_names()).unwrap_or_default();
                    let file = self.opts.config.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if names.iter().any(|n| n.is_empty() || *n == file) {
                        self.reload_config();
                    }
                }
                tok::IPC => self.ipc_ready(low as RawFd),
                tok::X11 => self.x11_connect(),
                tok::SATELLITE => self.x11_exited(),
                _ => {}
            }
        }
        self.settle();
        Ok(())
    }

    fn signal_ready(&mut self) {
        while let Some(s) = self.signals.as_ref().and_then(|s| s.read()) {
            match s {
                signal::SIGHUP => self.reload_config(),
                signal::SIGINT | signal::SIGTERM => {
                    info!("sinyal {s}, çıkılıyor");
                    self.running = false;
                }
                _ => {}
            }
        }
    }

    fn backend_ready(&mut self) -> io::Result<()> {
        let mut evs = Vec::new();
        self.backend.dispatch(&mut evs)?;
        for e in evs {
            match e {
                BackendEvent::Presented { output, time_ns, seq } => self.presented(output, time_ns, seq),
                BackendEvent::OutputsChanged => {
                    self.sync_outputs();
                    self.damage_all();
                }
                BackendEvent::SessionPaused => {
                    info!("oturum duraklatıldı (VT değişti)");
                    self.active_session = false;
                    self.forget_unlocked();
                    self.release_all_input();
                }
                BackendEvent::SessionResumed => {
                    info!("oturum sürüyor");
                    self.active_session = true;
                    self.damage_all();
                }
                BackendEvent::Lid { closed } => info!("kapak {}", if closed { "kapandı" } else { "açıldı" }),
                BackendEvent::Note(s) => info!("{s}"),
                BackendEvent::FdsChanged => {}
                BackendEvent::Quit => {
                    info!("arka uç kapandı");
                    self.running = false;
                }
                e => self.input_event(e),
            }
        }
        Ok(())
    }

    /// Bekleyen işleri sırayla yapar: düzen → odak → çizim → IPC → soketler. Olay işleyiciler yalnızca
    /// bayrak kaldırır; böylece bir döngüde gelen yüz istek tek yerleşim ve tek karede toplanır.
    pub fn settle(&mut self) {
        self.check_digits();
        self.announce_selections();
        for _ in 0..8 {
            if self.dirty_layout {
                self.dirty_layout = false;
                self.arrange();
                self.idle_changed();
                self.dirty_pointer = true;
            } else if self.dirty_focus {
                self.dirty_focus = false;
                self.update_kb_focus();
            } else if self.dirty_pointer {
                self.dirty_pointer = false;
                self.refresh_pointer();
            } else {
                break;
            }
        }
        self.render_dirty();
        self.run_copies();
        self.pump_ipc();
        if self.flush_clients() {
            // Kopanın penceresi, odağı ve panosu şimdi toplansın: sonraki olaya kadar ekranda kalırdı.
            return self.settle();
        }
        self.update_timer();
    }

    // ---- IPC ----

    fn ipc_ready(&mut self, fd: RawFd) {
        // Host olarak kendimizi veriyoruz; ödünç alma için IPC geçici olarak dışarı alınır.
        if let Some(mut i) = self.ipc.take() {
            i.dispatch(fd, self);
            self.ipc = Some(i);
        }
    }

    fn pump_ipc(&mut self) {
        self.workspace_events();
        let evs = std::mem::take(&mut self.ipc_events);
        let Some(i) = &mut self.ipc else { return };
        for e in &evs {
            i.emit(e);
        }
        let now = i.fds();
        if now == self.ipc_fds {
            return;
        }
        // Kapanan fd epoll'dan kendiliğinden düşer ve numarası yeniden kullanılmış olabilir.
        for (fd, w) in &now {
            let t = tok::IPC | *fd as u64;
            if self.ep.modify(*fd, t, true, *w).is_err()
                && let Err(e) = self.ep.add(*fd, t, true, *w)
            {
                warn!("IPC fd'si izlenemedi: {e}");
            }
        }
        self.ipc_fds = now;
    }

    // ---- ayar ----

    pub fn reload_config(&mut self) {
        let (cfg, warns) = match Config::load(&self.opts.config) {
            Ok(x) => x,
            Err(e) => {
                error!("ayar yenilenmedi, eskisi sürüyor: {e}");
                self.cfg_errors = vec![e.to_string()];
                return;
            }
        };
        self.cfg_errors = warns.iter().map(|w| w.to_string()).collect();
        for w in &warns {
            warn!("ayar: {w}");
        }
        let old = std::mem::replace(&mut self.cfg, cfg);
        if old == self.cfg {
            debug!("ayar değişmemiş");
            return;
        }
        info!("ayar yenilendi: {}", self.opts.config.display());
        let ic = input_config(&self.cfg);
        self.backend.set_input_config(&ic);
        self.keyboard_config_changed(&old);
        if old.cursor != self.cfg.cursor {
            self.r.themes.clear();
            self.ptr.image_dirty = true;
        }
        if old.outputs != self.cfg.outputs {
            let m = preferred_modes(&self.cfg);
            self.backend.set_preferred_modes(&m);
            self.sync_outputs();
        }
        if (old.general.layout, &old.scroll) != (self.cfg.general.layout, &self.cfg.scroll) {
            self.rebuild_layouts();
        }
        if old.xwayland.enabled != self.cfg.xwayland.enabled {
            info!("xwayland.enabled sonraki oturumda geçerli olur");
        }
        if old.binds != self.cfg.binds {
            self.log_binds();
        }
        self.reapply_rules_from(old.general.border_size);
        self.dirty_layout = true;
        self.schedule_all();
        self.ipc_events.push(IpcEvent::ConfigReloaded);
    }

    // ---- oturum ----

    /// Çocuk süreçlere verilen ortam. Arka uçtan bağımsız olarak yalnızca çocuklara gider.
    pub fn child_env(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = vec![
            ("WAYLAND_DISPLAY".into(), self.socket_name.clone()),
            ("XDG_CURRENT_DESKTOP".into(), "jelwindo".into()),
            ("XDG_SESSION_DESKTOP".into(), "jelwindo".into()),
            ("XDG_SESSION_TYPE".into(), "wayland".into()),
            ("XCURSOR_THEME".into(), self.cfg.cursor.theme.clone()),
            ("XCURSOR_SIZE".into(), self.cfg.cursor.size.to_string()),
        ];
        if !self.ipc_signature.is_empty() {
            v.push(("HYPRLAND_INSTANCE_SIGNATURE".into(), self.ipc_signature.clone()));
        }
        if let Some(d) = self.x11.display() {
            v.push(("DISPLAY".into(), d));
        }
        v.extend(self.cfg.env.iter().cloned());
        v
    }

    pub fn exec(&self, cmd: &str) -> Result<(), String> {
        info!("çalıştırılıyor: {cmd}");
        let env = self.child_env();
        // Kendi DISPLAY'imiz yoksa üst oturumunki sızmasın: program yanlış masaüstünde açılırdı.
        let ours = env.iter().any(|(k, _)| k == "DISPLAY");
        let cmd = if ours { cmd.to_string() } else { format!("unset DISPLAY; {cmd}") };
        jw_sys::spawn_shell(&cmd, &env).map_err(|e| {
            warn!("başlatılamadı: {e}");
            e.to_string()
        })
    }

    /// Bir kez, açılışta. Ayar yenilenince başlangıç komutları yeniden çalışmaz.
    fn session_started(&mut self) {
        // Yalnızca gerçek oturumda: iç içe/headless çalışırken canlı oturumun ortamını bozardı.
        // `jelwindo-session` ile açıldıysak aktarma ve temizlik onun işidir.
        if self.opts.backend_name == "drm" && std::env::var_os("JELWINDO_SESSION").is_none() {
            let _ = self.exec(&export_script(&self.env_names(), &self.export_marker()));
        }
        for c in self.cfg.startup.clone() {
            let _ = self.exec(&c);
        }
    }

    fn env_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.child_env().into_iter().map(|(k, _)| k).collect();
        // Adlar kabuğa gidiyor; ayardan gelen tuhaf ad komut olmasın.
        v.retain(|k| !k.starts_with(|c: char| c.is_ascii_digit()) && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
        v.retain(|k| !k.is_empty());
        v.sort();
        v.dedup();
        v
    }

    fn export_marker(&self) -> PathBuf {
        self.opts.runtime_dir.join("jelwindo-ortam")
    }
}

/// Ortamı systemd/D-Bus'a aktaran kabuk betiği. Başka bir grafik oturum açıksa (ör. öteki VT'de Hyprland)
/// dokunmaz: yönetici oturumlar arasında ortaktır, üstüne yazmak o oturumu bozardı.
fn export_script(names: &[String], marker: &std::path::Path) -> String {
    let (n, m) = (names.join(" "), marker.display());
    format!(
        "systemctl --user --quiet is-active graphical-session.target && exit 0; \
         systemctl --user show-environment | grep -qE '^(WAYLAND_DISPLAY|DISPLAY)=' && exit 0; \
         : > '{m}'; systemctl --user import-environment {n}; \
         if command -v dbus-update-activation-environment >/dev/null; then dbus-update-activation-environment {n}; fi"
    )
}

fn cleanup_script(names: &[String], marker: &std::path::Path) -> String {
    format!("rm -f '{}'; systemctl --user unset-environment {}", marker.display(), names.join(" "))
}

impl Drop for Server {
    fn drop(&mut self) {
        let m = self.export_marker();
        if self.opts.backend_name == "drm" && m.exists() {
            let _ = self.exec(&cleanup_script(&self.env_names(), &m));
        }
        let p = self.opts.runtime_dir.join(&self.socket_name);
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_file(p.with_extension("lock"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Sahte `systemctl` ile: `active` = başka oturum açık, `env` = yöneticinin ortamı.
    fn run(active: bool, env: &str) -> (String, bool) {
        let d = std::env::temp_dir().join(format!("jw-ortam-{}-{active}-{}", std::process::id(), env.len()));
        std::fs::create_dir_all(&d).unwrap();
        let body = format!(
            "#!/bin/sh\ncase \"$*\" in\n*is-active*) exit {};;\n*show-environment*) echo '{env}';;\n*) echo \"$*\" >> '{}/cikti';;\nesac\n",
            !active as i32,
            d.display()
        );
        for n in ["systemctl", "dbus-update-activation-environment"] {
            std::fs::write(d.join(n), &body).unwrap();
            std::fs::set_permissions(d.join(n), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let (names, m) = (["A".to_string(), "B".to_string()], d.join("im"));
        let sh = |s: String| {
            let path = format!("{}:/usr/bin:/bin", d.display());
            std::process::Command::new("sh").arg("-c").arg(s).env("PATH", path).status().unwrap();
        };
        sh(export_script(&names, &m));
        let marked = m.exists();
        if marked {
            sh(cleanup_script(&names, &m));
            assert!(!m.exists());
        }
        let out = std::fs::read_to_string(d.join("cikti")).unwrap_or_default();
        std::fs::remove_dir_all(&d).unwrap();
        (out, marked)
    }

    #[test]
    fn environment_export_spares_other_sessions() {
        assert_eq!(run(true, "X=1"), (String::new(), false), "grafik oturum etkin");
        assert_eq!(run(false, "WAYLAND_DISPLAY=wayland-1"), (String::new(), false), "başka oturumun ortamı var");
        let (out, marked) = run(false, "PATH=/bin");
        assert!(marked);
        assert_eq!(out, "--user import-environment A B\nA B\n--user unset-environment A B\n");
    }
}

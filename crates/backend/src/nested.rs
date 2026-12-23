//! İç içe arka uç: üst compositor'da bir pencere. CPU yolu wl_shm, GPU yolu zwp_linux_dmabuf_v1.

use crate::{
    Backend, BackendEvent, CursorImage, Dmabuf, Frame, InputConfig, OutputInfo, Rect, ScrollSource, err, shadow, wait_fence,
};
use jw_sys::{Epoll, Mmap, Timer};
use jw_wire::{Arg, Conn, Interface, fixed_to_f64, proto as p};
use std::collections::{HashMap, HashSet};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

const TIMEOUT_NS: u64 = 5_000_000_000;

struct ShmBuf {
    id: u32,
    map: Mmap,
    /// Üst compositor hâlâ okuyor olabilir.
    busy: bool,
    /// En son hangi karede çizildi (0 = hiç).
    drawn: u64,
}

struct FbBuf {
    w: i32,
    h: i32,
    busy: bool,
    doomed: bool,
}

/// Bir wl_pointer.frame içinde biriken kaydırma.
#[derive(Default)]
struct Axis {
    time: u32,
    any: bool,
    dx: f64,
    dy: f64,
    v120: (i32, i32),
    stop: bool,
    finger: bool,
}

#[derive(Default)]
struct Feedback {
    table: Vec<(u32, u64)>,
    main_device: Option<u64>,
    formats: Vec<(u32, u64)>,
    done: bool,
}

pub struct Nested {
    conn: Conn,
    ep: Epoll,
    timer: Timer,
    objects: HashMap<u32, &'static Interface>,
    next_id: u32,
    free_ids: Vec<u32>,
    globals: HashMap<String, (u32, u32)>,
    out: Vec<BackendEvent>,

    registry: u32,
    compositor: u32,
    shm: u32,
    surface: u32,
    xdg_surface: u32,
    toplevel: u32,
    seat: u32,
    seat_version: u32,
    pointer: u32,
    keyboard: u32,
    dmabuf: u32,

    info: [OutputInfo; 1],
    want_size: (i32, i32),
    configured: bool,
    closed: bool,
    synced: HashSet<u32>,

    bufs: Vec<ShmBuf>,
    begun: Option<usize>,
    fbs: HashMap<u32, FbBuf>,
    /// create_params sonucu: (params, Some(buffer) | Some(0) = başarısız)
    params: Option<(u32, Option<u32>)>,
    feedback: Feedback,
    render: Option<PathBuf>,
    frame_no: u64,
    current: u32,
    /// Kare geri çağrısı bekleniyor.
    callback: u32,
    /// Yerine yenisi gösterilen tampon; bırakılmadan Presented verilmez.
    retiring: u32,
    shown_at: Option<u64>,

    keys: HashSet<u32>,
    buttons: HashSet<u32>,
    axis: Axis,
}

type Args = std::vec::IntoIter<Arg>;

fn uint(a: &mut Args) -> u32 {
    match a.next() {
        Some(Arg::Uint(v) | Arg::Object(v) | Arg::NewId(v)) => v,
        _ => 0,
    }
}
fn int(a: &mut Args) -> i32 {
    match a.next() {
        Some(Arg::Int(v) | Arg::Fixed(v)) => v,
        _ => 0,
    }
}
fn array(a: &mut Args) -> Vec<u8> {
    match a.next() {
        Some(Arg::Array(v)) => v,
        _ => vec![],
    }
}

impl Nested {
    pub fn open(w: i32, h: i32) -> io::Result<Nested> {
        let name = std::env::var_os("WAYLAND_DISPLAY").ok_or_else(|| err("WAYLAND_DISPLAY tanımlı değil"))?;
        // Mutlak yol verilmişse join onu olduğu gibi kullanır.
        let path = Path::new(&std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default()).join(name);
        Nested::connect(UnixStream::connect(path)?, w, h)
    }

    pub fn connect(sock: UnixStream, w: i32, h: i32) -> io::Result<Nested> {
        let (w, h) = (w.clamp(1, 16384), h.clamp(1, 16384));
        let (conn, ep, timer) = (Conn::new(sock)?, Epoll::new()?, Timer::new()?);
        ep.add(conn.as_raw_fd(), 0, true, false)?;
        ep.add(timer.as_raw_fd(), 1, true, false)?;
        let info = OutputInfo {
            name: "WL-1".into(),
            make: "jelwindo".into(),
            model: "nested".into(),
            w,
            h,
            refresh_mhz: 60_000,
            modes: vec![(w, h, 60_000)],
            ..Default::default()
        };
        let mut n = Nested {
            conn,
            ep,
            timer,
            objects: HashMap::from([(1, &p::wl_display::INTERFACE)]),
            next_id: 2,
            free_ids: vec![],
            globals: HashMap::new(),
            out: vec![],
            registry: 0,
            compositor: 0,
            shm: 0,
            surface: 0,
            xdg_surface: 0,
            toplevel: 0,
            seat: 0,
            seat_version: 0,
            pointer: 0,
            keyboard: 0,
            dmabuf: 0,
            info: [info],
            want_size: (w, h),
            configured: false,
            closed: false,
            synced: HashSet::new(),
            bufs: vec![],
            begun: None,
            fbs: HashMap::new(),
            params: None,
            feedback: Feedback::default(),
            render: None,
            frame_no: 0,
            current: 0,
            callback: 0,
            retiring: 0,
            shown_at: None,
            keys: HashSet::new(),
            buttons: HashSet::new(),
            axis: Axis::default(),
        };
        n.setup()?;
        Ok(n)
    }

    // ---- tel ----

    fn new_id(&mut self, iface: &'static Interface) -> u32 {
        // Sunucular kimliklerin bitişik olmasını ister; önce delete_id ile dönenler kullanılır.
        let id = self.free_ids.pop().unwrap_or_else(|| {
            self.next_id += 1;
            self.next_id - 1
        });
        self.objects.insert(id, iface);
        id
    }

    fn req(&mut self, object: u32, opcode: u16, args: &[Arg]) {
        if let Some(i) = self.objects.get(&object) {
            self.conn.send_request(object, i, opcode, args);
        }
    }

    /// Global'e bağlan; yoksa 0. Yıkılan nesneler delete_id gelene dek tabloda kalır.
    fn bind(&mut self, iface: &'static Interface, max: u32) -> u32 {
        let Some(&(name, version)) = self.globals.get(iface.name) else { return 0 };
        let version = version.min(max).min(iface.version);
        let id = self.new_id(iface);
        let dynid = Arg::NewIdDyn { name: iface.name.into(), version, id };
        self.req(self.registry, p::wl_registry::req::BIND, &[Arg::Uint(name), dynid]);
        id
    }

    fn setup(&mut self) -> io::Result<()> {
        self.registry = self.new_id(&p::wl_registry::INTERFACE);
        self.req(1, p::wl_display::req::GET_REGISTRY, &[Arg::NewId(self.registry)]);
        self.roundtrip()?;
        self.compositor = self.bind(&p::wl_compositor::INTERFACE, 4);
        self.shm = self.bind(&p::wl_shm::INTERFACE, 1);
        let wm = self.bind(&p::xdg_wm_base::INTERFACE, 1);
        if self.compositor == 0 || self.shm == 0 || wm == 0 {
            return Err(err("üst compositor wl_compositor/wl_shm/xdg_wm_base sunmuyor"));
        }
        if self.globals["wl_compositor"].1 < 4 {
            return Err(err("üst compositor'ın wl_compositor sürümü çok eski"));
        }
        self.seat_version = self.globals.get("wl_seat").map_or(0, |g| g.1.min(8));
        self.seat = self.bind(&p::wl_seat::INTERFACE, 8);
        self.setup_dmabuf()?;

        self.surface = self.new_id(&p::wl_surface::INTERFACE);
        self.req(self.compositor, p::wl_compositor::req::CREATE_SURFACE, &[Arg::NewId(self.surface)]);
        self.xdg_surface = self.new_id(&p::xdg_surface::INTERFACE);
        self.req(wm, p::xdg_wm_base::req::GET_XDG_SURFACE, &[Arg::NewId(self.xdg_surface), Arg::Object(self.surface)]);
        self.toplevel = self.new_id(&p::xdg_toplevel::INTERFACE);
        self.req(self.xdg_surface, p::xdg_surface::req::GET_TOPLEVEL, &[Arg::NewId(self.toplevel)]);
        self.req(self.toplevel, p::xdg_toplevel::req::SET_TITLE, &[Arg::Str(Some("jelwindo".into()))]);
        self.req(self.toplevel, p::xdg_toplevel::req::SET_APP_ID, &[Arg::Str(Some("jelwindo".into()))]);
        let deco = self.bind(&p::zxdg_decoration_manager_v1::INTERFACE, 1);
        if deco != 0 {
            let d = self.new_id(&p::zxdg_toplevel_decoration_v1::INTERFACE);
            self.req(deco, p::zxdg_decoration_manager_v1::req::GET_TOPLEVEL_DECORATION, &[Arg::NewId(d), Arg::Object(self.toplevel)]);
            let mode = p::zxdg_toplevel_decoration_v1::mode::SERVER_SIDE;
            self.req(d, p::zxdg_toplevel_decoration_v1::req::SET_MODE, &[Arg::Uint(mode)]);
        }
        self.req(self.surface, p::wl_surface::req::COMMIT, &[]);
        self.wait_until("xdg_surface.configure", |n| n.configured)?;
        self.apply_size();
        self.out.retain(|e| *e != BackendEvent::OutputsChanged);
        Ok(())
    }

    fn setup_dmabuf(&mut self) -> io::Result<()> {
        let version = self.globals.get("zwp_linux_dmabuf_v1").map_or(0, |g| g.1);
        if version < 3 {
            return Ok(()); // modifier bilgisi yok: yalnızca CPU yolu
        }
        self.dmabuf = self.bind(&p::zwp_linux_dmabuf_v1::INTERFACE, 4);
        if version >= 4 {
            let f = self.new_id(&p::zwp_linux_dmabuf_feedback_v1::INTERFACE);
            self.req(self.dmabuf, p::zwp_linux_dmabuf_v1::req::GET_DEFAULT_FEEDBACK, &[Arg::NewId(f)]);
            self.wait_until("dmabuf feedback", |n| n.feedback.done)?;
            self.req(f, p::zwp_linux_dmabuf_feedback_v1::req::DESTROY, &[]);
        } else {
            self.roundtrip()?;
        }
        self.render = self.feedback.main_device.and_then(render_node_for);
        Ok(())
    }

    fn roundtrip(&mut self) -> io::Result<()> {
        let cb = self.new_id(&p::wl_callback::INTERFACE);
        self.req(1, p::wl_display::req::SYNC, &[Arg::NewId(cb)]);
        self.wait_until("wl_display.sync", |n| n.synced.contains(&cb))?;
        self.synced.remove(&cb);
        Ok(())
    }

    fn wait_until(&mut self, what: &str, done: impl Fn(&Nested) -> bool) -> io::Result<()> {
        let end = jw_sys::now_ns() + TIMEOUT_NS;
        let ep = Epoll::new()?;
        ep.add(self.conn.as_raw_fd(), 0, true, false)?;
        let mut evs = Vec::new();
        loop {
            self.pump()?;
            if done(self) {
                return Ok(());
            }
            if self.closed {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            let left = end.saturating_sub(jw_sys::now_ns()).div_ceil(1_000_000);
            if left == 0 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, format!("üst compositor yanıt vermedi: {what}")));
            }
            let flushed = self.conn.flush()?;
            ep.modify(self.conn.as_raw_fd(), 0, true, !flushed)?;
            ep.wait(&mut evs, left as i32)?;
        }
    }

    /// Soketteki tüm mesajları işle.
    fn pump(&mut self) -> io::Result<()> {
        if self.closed {
            return Ok(());
        }
        let open = self.conn.read()?;
        let wire = |e: jw_wire::WireError| err(format!("üst compositor bozuk veri gönderdi: {e}"));
        while let Some((id, op)) = self.conn.next_header().map_err(wire)? {
            let iface = *self.objects.get(&id).ok_or_else(|| err(format!("bilinmeyen nesne {id}")))?;
            let msg = iface.events.get(op as usize).ok_or_else(|| err(format!("{}: bilinmeyen olay {op}", iface.name)))?;
            let args = self.conn.take(msg).map_err(wire)?;
            self.handle(id, iface.name, op, args.into_iter())?;
        }
        if !open {
            self.closed = true;
            self.out.push(BackendEvent::Quit);
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        let done = self.conn.flush()?;
        self.ep.modify(self.conn.as_raw_fd(), 0, true, !done)
    }

    /// `dispatch` dışında üretilen olay varsa hemen uyandır.
    fn wake(&mut self) {
        if !self.out.is_empty() {
            let _ = self.timer.set(Some(Duration::ZERO));
        }
    }

    // ---- olaylar ----

    fn handle(&mut self, id: u32, iface: &str, op: u16, mut a: Args) -> io::Result<()> {
        match (iface, op) {
            ("wl_display", p::wl_display::ev::ERROR) => {
                let (obj, code) = (uint(&mut a), uint(&mut a));
                let msg = match a.next() {
                    Some(Arg::Str(Some(s))) => s,
                    _ => String::new(),
                };
                let name = self.objects.get(&obj).map_or("?", |i| i.name);
                return Err(err(format!("üst compositor protokol hatası: {name}@{obj} kod {code}: {msg}")));
            }
            ("wl_display", p::wl_display::ev::DELETE_ID) => {
                let id = uint(&mut a);
                if self.objects.remove(&id).is_some() && id < 0xff00_0000 {
                    self.free_ids.push(id);
                }
            }
            ("wl_registry", p::wl_registry::ev::GLOBAL) => {
                let name = uint(&mut a);
                if let Some(Arg::Str(Some(iface))) = a.next() {
                    let version = uint(&mut a);
                    self.globals.entry(iface).or_insert((name, version));
                }
            }
            ("wl_callback", _) => {
                if id == self.callback {
                    self.callback = 0;
                    self.shown_at = Some(jw_sys::now_ns());
                    self.check_presented();
                } else {
                    self.synced.insert(id);
                }
            }
            ("xdg_wm_base", p::xdg_wm_base::ev::PING) => {
                let serial = uint(&mut a);
                self.req(id, p::xdg_wm_base::req::PONG, &[Arg::Uint(serial)]);
            }
            ("xdg_toplevel", p::xdg_toplevel::ev::CONFIGURE) => {
                let (w, h) = (int(&mut a), int(&mut a));
                if w > 0 && h > 0 {
                    self.want_size = (w.min(16384), h.min(16384));
                }
            }
            ("xdg_toplevel", p::xdg_toplevel::ev::CLOSE) => self.out.push(BackendEvent::Quit),
            ("xdg_surface", p::xdg_surface::ev::CONFIGURE) => {
                let serial = uint(&mut a);
                self.req(id, p::xdg_surface::req::ACK_CONFIGURE, &[Arg::Uint(serial)]);
                self.configured = true;
                self.apply_size();
            }
            ("wl_buffer", _) => self.released(id),
            ("wl_seat", p::wl_seat::ev::CAPABILITIES) => {
                let caps = uint(&mut a);
                if caps & p::wl_seat::capability::POINTER != 0 && self.pointer == 0 {
                    self.pointer = self.new_id(&p::wl_pointer::INTERFACE);
                    self.req(id, p::wl_seat::req::GET_POINTER, &[Arg::NewId(self.pointer)]);
                }
                if caps & p::wl_seat::capability::KEYBOARD != 0 && self.keyboard == 0 {
                    self.keyboard = self.new_id(&p::wl_keyboard::INTERFACE);
                    self.req(id, p::wl_seat::req::GET_KEYBOARD, &[Arg::NewId(self.keyboard)]);
                }
            }
            ("wl_pointer", _) => self.pointer_event(id, op, a),
            ("wl_keyboard", _) => self.keyboard_event(op, a),
            ("zwp_linux_dmabuf_v1", p::zwp_linux_dmabuf_v1::ev::MODIFIER) => {
                let (f, hi, lo) = (uint(&mut a), uint(&mut a), uint(&mut a));
                self.feedback.formats.push((f, (hi as u64) << 32 | lo as u64));
            }
            ("zwp_linux_dmabuf_feedback_v1", _) => self.feedback_event(op, a)?,
            ("zwp_linux_buffer_params_v1", p::zwp_linux_buffer_params_v1::ev::CREATED) => {
                let buf = uint(&mut a);
                self.objects.insert(buf, &p::wl_buffer::INTERFACE);
                if let Some((_, r)) = self.params.as_mut().filter(|x| x.0 == id) {
                    *r = Some(buf);
                }
            }
            ("zwp_linux_buffer_params_v1", _) => {
                if let Some((_, r)) = self.params.as_mut().filter(|x| x.0 == id) {
                    *r = Some(0);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn feedback_event(&mut self, op: u16, mut a: Args) -> io::Result<()> {
        use p::zwp_linux_dmabuf_feedback_v1::ev;
        let f = &mut self.feedback;
        match op {
            ev::FORMAT_TABLE => {
                let Some(Arg::Fd(fd)) = a.next() else { return Ok(()) };
                let map = Mmap::map_ro(fd.as_raw_fd(), uint(&mut a) as usize, 0)?;
                // { u32 biçim, u32 dolgu, u64 modifier }
                let u = |b: &[u8]| u64::from_ne_bytes(b.try_into().unwrap());
                f.table = map.as_slice().chunks_exact(16).map(|e| (u(&e[..8]) as u32, u(&e[8..]))).collect();
            }
            ev::MAIN_DEVICE => f.main_device = array(&mut a).try_into().ok().map(u64::from_ne_bytes),
            ev::TRANCHE_FORMATS => {
                for i in array(&mut a).chunks_exact(2) {
                    let i = u16::from_ne_bytes([i[0], i[1]]) as usize;
                    f.formats.extend(f.table.get(i));
                }
            }
            ev::DONE => f.done = true,
            _ => {}
        }
        Ok(())
    }

    fn pointer_event(&mut self, id: u32, op: u16, mut a: Args) {
        use p::wl_pointer::{ev, req};
        let now = jw_sys::now_ms();
        match op {
            ev::ENTER => {
                let serial = uint(&mut a);
                uint(&mut a);
                // Üst compositor'ın imleci gizlenir; sunucu kendi imlecini çizer.
                self.req(id, req::SET_CURSOR, &[Arg::Uint(serial), Arg::Object(0), Arg::Int(0), Arg::Int(0)]);
                let (x, y) = (int(&mut a), int(&mut a));
                self.motion(now, x, y);
            }
            ev::LEAVE => {
                for code in std::mem::take(&mut self.buttons) {
                    self.out.push(BackendEvent::Button { time: now, code, pressed: false });
                }
            }
            ev::MOTION => {
                let (t, x, y) = (uint(&mut a), int(&mut a), int(&mut a));
                self.motion(t, x, y);
            }
            ev::BUTTON => {
                uint(&mut a);
                let (time, code, state) = (uint(&mut a), uint(&mut a), uint(&mut a));
                let pressed = state == p::wl_pointer::button_state::PRESSED;
                if if pressed { self.buttons.insert(code) } else { self.buttons.remove(&code) } {
                    self.out.push(BackendEvent::Button { time, code, pressed });
                }
            }
            ev::AXIS => {
                let (time, axis, v) = (uint(&mut a), uint(&mut a), fixed_to_f64(int(&mut a)));
                self.axis.time = time;
                self.axis.any = true;
                if axis == p::wl_pointer::axis::VERTICAL_SCROLL { self.axis.dy += v } else { self.axis.dx += v }
                if self.seat_version < 5 {
                    self.axis_done();
                }
            }
            ev::AXIS_SOURCE => {
                use p::wl_pointer::axis_source::{CONTINUOUS, FINGER};
                self.axis.finger = matches!(uint(&mut a), FINGER | CONTINUOUS);
            }
            ev::AXIS_STOP => {
                self.axis.time = uint(&mut a);
                self.axis.any = true;
                self.axis.stop = true;
            }
            ev::AXIS_DISCRETE | ev::AXIS_VALUE120 => {
                let (axis, v) = (uint(&mut a), int(&mut a));
                let v = if op == ev::AXIS_DISCRETE { v.saturating_mul(120) } else { v };
                if axis == p::wl_pointer::axis::VERTICAL_SCROLL { self.axis.v120.1 = v } else { self.axis.v120.0 = v }
            }
            ev::FRAME => self.axis_done(),
            _ => {}
        }
    }

    fn axis_done(&mut self) {
        let a = std::mem::take(&mut self.axis);
        if !a.any {
            return;
        }
        let source = if a.finger { ScrollSource::Finger } else { ScrollSource::Wheel };
        if a.dx != 0.0 || a.dy != 0.0 {
            self.out.push(BackendEvent::Scroll { time: a.time, source, dx: a.dx, dy: a.dy, v120: a.v120, stop: false });
        }
        // Tek eksen dursa bile diğeri sürebilir; yalnızca hareketsiz karedeki durma bitiştir.
        if a.stop && a.dx == 0.0 && a.dy == 0.0 {
            self.out.push(BackendEvent::Scroll { time: a.time, source, dx: 0.0, dy: 0.0, v120: (0, 0), stop: true });
        }
    }

    fn motion(&mut self, time: u32, x: i32, y: i32) {
        let i = &self.info[0];
        let (x, y) = ((fixed_to_f64(x) / i.w as f64).clamp(0.0, 1.0), (fixed_to_f64(y) / i.h as f64).clamp(0.0, 1.0));
        self.out.push(BackendEvent::MotionAbs { time, output: 0, x, y });
    }

    fn keyboard_event(&mut self, op: u16, mut a: Args) {
        use p::wl_keyboard::ev;
        match op {
            ev::LEAVE => {
                let time = jw_sys::now_ms();
                for code in std::mem::take(&mut self.keys) {
                    self.out.push(BackendEvent::Key { time, code, pressed: false });
                }
            }
            ev::KEY => {
                uint(&mut a);
                let (time, code, state) = (uint(&mut a), uint(&mut a), uint(&mut a));
                // Durum 2 (repeated) yok sayılır; tekrarı sunucu üretir.
                let changed = match state {
                    0 => self.keys.remove(&code),
                    1 => self.keys.insert(code),
                    _ => false,
                };
                if changed {
                    self.out.push(BackendEvent::Key { time, code, pressed: state == 1 });
                }
            }
            _ => {}
        }
    }

    // ---- tamponlar ----

    fn apply_size(&mut self) {
        let i = &mut self.info[0];
        if (i.w, i.h) == self.want_size {
            return;
        }
        (i.w, i.h) = self.want_size;
        i.modes = vec![(i.w, i.h, i.refresh_mhz)];
        self.begun = None;
        for b in std::mem::take(&mut self.bufs) {
            self.req(b.id, p::wl_buffer::req::DESTROY, &[]);
            if self.retiring == b.id {
                self.retiring = 0;
            }
        }
        self.check_presented();
        self.out.push(BackendEvent::OutputsChanged);
    }

    fn released(&mut self, id: u32) {
        if let Some(b) = self.bufs.iter_mut().find(|b| b.id == id) {
            b.busy = false;
        }
        if let Some(f) = self.fbs.get_mut(&id) {
            f.busy = false;
        }
        if self.retiring == id {
            self.retiring = 0;
            self.check_presented();
        }
        self.reap();
    }

    /// Yeni kare gösterildi VE eski tampon bırakıldıysa Presented: sözleşme, olaydan sonra bir
    /// önceki fb'nin serbest olduğunu söyler.
    fn check_presented(&mut self) {
        if self.callback == 0 && self.retiring == 0 {
            if let Some(time_ns) = self.shown_at.take() {
                self.out.push(BackendEvent::Presented { output: 0, time_ns, seq: self.frame_no as u32 });
                self.reap();
            }
        }
    }

    fn reap(&mut self) {
        let dead: Vec<u32> = self
            .fbs
            .iter()
            .filter(|(id, f)| f.doomed && !f.busy && **id != self.current && **id != self.retiring)
            .map(|(id, _)| *id)
            .collect();
        for id in dead {
            self.fbs.remove(&id);
            self.destroy_buffer(id);
        }
    }

    fn destroy_buffer(&mut self, id: u32) {
        self.req(id, p::wl_buffer::req::DESTROY, &[]);
        // Sunucunun ayırdığı kimlikler için delete_id gelmez. Yoldaki `release` yine de
        // çözülebilsin diye nesne tabloda bırakılır; sunucu kimliği yeniden kullanırsa üstüne yazılır.
    }

    fn ready(&self) -> bool {
        !self.closed && self.callback == 0 && self.shown_at.is_none()
    }

    fn add_shm_buffer(&mut self) -> io::Result<()> {
        let (w, h) = (self.info[0].w, self.info[0].h);
        let size = w as usize * 4 * h as usize;
        let fd = jw_sys::memfd("jelwindo-nested", &vec![0u8; size], false)?;
        let map = Mmap::map_rw(fd.as_raw_fd(), size, 0)?;
        let len = i32::try_from(size).map_err(|_| err("pencere çok büyük"))?;
        let pool = self.new_id(&p::wl_shm_pool::INTERFACE);
        self.req(self.shm, p::wl_shm::req::CREATE_POOL, &[Arg::NewId(pool), Arg::Fd(fd), Arg::Int(len)]);
        let id = self.new_id(&p::wl_buffer::INTERFACE);
        let xrgb = Arg::Uint(p::wl_shm::format::XRGB8888);
        let args = [Arg::NewId(id), Arg::Int(0), Arg::Int(w), Arg::Int(h), Arg::Int(w * 4), xrgb];
        self.req(pool, p::wl_shm_pool::req::CREATE_BUFFER, &args);
        self.req(pool, p::wl_shm_pool::req::DESTROY, &[]);
        self.bufs.push(ShmBuf { id, map, busy: false, drawn: 0 });
        Ok(())
    }

    fn commit(&mut self, buffer: u32, damage: &[Rect]) -> io::Result<()> {
        use p::wl_surface::req;
        let (w, h) = (self.info[0].w, self.info[0].h);
        let mut damage = shadow::clip(damage, w, h);
        if damage.is_empty() {
            // Hasarsız commit'te bazı compositor'lar kare geri çağrısını geciktirir.
            damage.push(Rect { x: 0, y: 0, w: 1, h: 1 });
        }
        self.req(self.surface, req::ATTACH, &[Arg::Object(buffer), Arg::Int(0), Arg::Int(0)]);
        for r in damage {
            self.req(self.surface, req::DAMAGE_BUFFER, &[Arg::Int(r.x), Arg::Int(r.y), Arg::Int(r.w), Arg::Int(r.h)]);
        }
        self.callback = self.new_id(&p::wl_callback::INTERFACE);
        self.req(self.surface, req::FRAME, &[Arg::NewId(self.callback)]);
        self.req(self.surface, req::COMMIT, &[]);
        let old = std::mem::replace(&mut self.current, buffer);
        let old_busy = self.bufs.iter().any(|b| b.id == old && b.busy) || self.fbs.get(&old).is_some_and(|f| f.busy);
        self.retiring = if old != buffer && old_busy { old } else { 0 };
        self.frame_no += 1;
        self.flush()
    }

    fn check_fb(&self, output: usize, fb: u32) -> io::Result<()> {
        let size = (self.info[0].w, self.info[0].h);
        match self.fbs.get(&fb) {
            Some(f) if output == 0 && !f.doomed && (f.w, f.h) == size => Ok(()),
            _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "fb yok ya da boyutu çıktıyla aynı değil")),
        }
    }
}

/// dev_t → render düğümü yolu. Üst compositor birincil düğümü bildirdiyse eşi olan render düğümü.
fn render_node_for(dev: u64) -> Option<PathBuf> {
    let node = std::fs::read_dir("/dev/dri").ok()?.flatten().map(|e| e.path()).find(|p| jw_sys::dev_id(p).ok() == Some(dev))?;
    if node.file_name()?.to_string_lossy().starts_with("renderD") {
        Some(node)
    } else {
        crate::drm::render_node_of(&node)
    }
}

impl Backend for Nested {
    fn fds(&self) -> Vec<RawFd> {
        vec![self.ep.as_raw_fd()]
    }

    fn dispatch(&mut self, out: &mut Vec<BackendEvent>) -> io::Result<()> {
        self.timer.ack();
        let r = self.pump().and_then(|_| if self.closed { Ok(()) } else { self.flush() });
        out.append(&mut self.out);
        if let Err(e) = r {
            eprintln!("jw-backend: {e}");
            self.closed = true;
            out.push(BackendEvent::Quit);
        }
        if self.closed {
            // Kapanmış soket sürekli okunabilir kalır; sunucu Quit'i işleyene dek döngüye girmesin.
            let _ = self.ep.remove(self.conn.as_raw_fd());
        }
        Ok(())
    }

    fn outputs(&self) -> &[OutputInfo] {
        &self.info
    }

    fn begin_frame(&mut self, output: usize) -> Option<Frame<'_>> {
        if output != 0 || !self.ready() {
            return None;
        }
        if !self.bufs.iter().any(|b| !b.busy) {
            if let Err(e) = self.add_shm_buffer() {
                eprintln!("jw-backend: pencere tamponu ayrılamadı: {e}");
                return None;
            }
        }
        // En son çizilen boş tampon: en az yeniden çizim.
        let i = (0..self.bufs.len()).filter(|&i| !self.bufs[i].busy).max_by_key(|&i| self.bufs[i].drawn)?;
        self.begun = Some(i);
        let (w, h) = (self.info[0].w, self.info[0].h);
        let b = &mut self.bufs[i];
        let age = if b.drawn == 0 { 0 } else { (self.frame_no - b.drawn + 1) as u32 };
        Some(Frame { pixels: b.map.as_mut_slice(), stride: w as usize * 4, w, h, age })
    }

    fn end_frame(&mut self, output: usize, damage: &[Rect]) -> io::Result<()> {
        let i = self.begun.take().filter(|_| output == 0).ok_or(io::ErrorKind::WouldBlock)?;
        let b = &mut self.bufs[i];
        b.busy = true;
        b.drawn = self.frame_no + 1;
        let id = b.id;
        self.commit(id, damage)
    }

    fn set_cursor(&mut self, _img: Option<CursorImage<'_>>) {}
    fn move_cursor(&mut self, _output: usize, _x: i32, _y: i32) {}
    fn has_hw_cursor(&self) -> bool {
        false
    }
    fn switch_vt(&mut self, _vt: u32) {}
    fn set_dpms(&mut self, _on: bool) {}
    fn render_node(&self) -> Option<PathBuf> {
        self.render.clone()
    }

    fn scanout_formats(&self, output: usize) -> Vec<(u32, Vec<u64>)> {
        let mut v: Vec<(u32, Vec<u64>)> = Vec::new();
        for &(f, m) in self.feedback.formats.iter().filter(|_| output == 0) {
            match v.iter_mut().find(|x| x.0 == f) {
                Some(x) if x.1.contains(&m) => {}
                Some(x) => x.1.push(m),
                None => v.push((f, vec![m])),
            }
        }
        v
    }

    fn import_fb(&mut self, b: &Dmabuf) -> io::Result<u32> {
        use p::zwp_linux_buffer_params_v1::req;
        if self.dmabuf == 0 || self.closed {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if b.w <= 0 || b.h <= 0 || b.planes.is_empty() || b.planes.len() > 4 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let params = self.new_id(&p::zwp_linux_buffer_params_v1::INTERFACE);
        self.req(self.dmabuf, p::zwp_linux_dmabuf_v1::req::CREATE_PARAMS, &[Arg::NewId(params)]);
        for (i, pl) in b.planes.iter().enumerate() {
            let (hi, lo) = ((b.modifier >> 32) as u32, b.modifier as u32);
            let fd = Arg::Fd(pl.fd.try_clone()?);
            let args = [fd, Arg::Uint(i as u32), Arg::Uint(pl.offset), Arg::Uint(pl.stride), Arg::Uint(hi), Arg::Uint(lo)];
            self.req(params, req::ADD, &args);
        }
        // create_immed başarısızlığı bağlantıyı öldürebilir; create nazikçe `failed` der.
        self.params = Some((params, None));
        self.req(params, req::CREATE, &[Arg::Int(b.w), Arg::Int(b.h), Arg::Uint(b.fourcc), Arg::Uint(0)]);
        let r = self.wait_until("dmabuf içe aktarma", |n| !matches!(n.params, Some((_, None))));
        let got = self.params.take().and_then(|x| x.1).unwrap_or(0);
        self.wake();
        r?;
        self.req(params, req::DESTROY, &[]);
        self.flush()?;
        if got == 0 {
            return Err(err(format!("üst compositor dmabuf'ı reddetti ({:#x}, modifier {:#x})", b.fourcc, b.modifier)));
        }
        self.fbs.insert(got, FbBuf { w: b.w, h: b.h, busy: false, doomed: false });
        Ok(got)
    }

    fn destroy_fb(&mut self, fb: u32) {
        if let Some(f) = self.fbs.get_mut(&fb) {
            f.doomed = true;
            self.reap();
            let _ = self.flush();
        }
    }

    fn present_fb(&mut self, output: usize, fb: u32, fence: Option<OwnedFd>, damage: &[Rect]) -> io::Result<()> {
        self.check_fb(output, fb)?;
        if !self.ready() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        if let Some(f) = fence {
            wait_fence(&f, 1000)?;
        }
        if let Some(f) = self.fbs.get_mut(&fb) {
            f.busy = true;
        }
        self.begun = None;
        self.commit(fb, damage)
    }

    fn test_fb(&mut self, output: usize, fb: u32) -> bool {
        self.check_fb(output, fb).is_ok()
    }

    fn set_input_config(&mut self, _cfg: &InputConfig) {}
    fn set_leds(&mut self, _caps: bool, _num: bool, _scroll: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use jw_wire::Message;

    /// Nested'in konuştuğu kadarını bilen sahte üst compositor.
    struct Host {
        conn: Conn,
        objects: HashMap<u32, &'static Interface>,
        surface: u32,
        toplevel: u32,
        xdg: u32,
        pointer: u32,
        keyboard: u32,
        attached: u32,
        callback: u32,
        log: Vec<(String, Vec<Arg>)>,
        next_server_id: u32,
        reject_dmabuf: bool,
        size: (i32, i32),
        configured: bool,
        high: u32,
    }

    const XR24: u32 = u32::from_le_bytes(*b"XR24");

    impl Host {
        fn new(sock: UnixStream) -> Host {
            Host {
                conn: Conn::new(sock).unwrap(),
                objects: HashMap::from([(1, &p::wl_display::INTERFACE)]),
                surface: 0,
                toplevel: 0,
                xdg: 0,
                pointer: 0,
                keyboard: 0,
                attached: 0,
                callback: 0,
                log: vec![],
                next_server_id: 0xff00_0000,
                reject_dmabuf: false,
                size: (0, 0),
                configured: false,
                high: 1,
            }
        }
        fn ev(&mut self, id: u32, op: u16, args: &[Arg]) {
            let i = self.objects[&id];
            self.conn.send_event(id, i, op, args);
        }
        fn done(&mut self, cb: u32) {
            self.ev(cb, 0, &[Arg::Uint(0)]);
            self.delete(cb);
        }
        fn delete(&mut self, id: u32) {
            self.ev(1, p::wl_display::ev::DELETE_ID, &[Arg::Uint(id)]);
            self.objects.remove(&id);
        }
        fn configure(&mut self, w: i32, h: i32) {
            self.ev(self.toplevel, 0, &[Arg::Int(w), Arg::Int(h), Arg::Array(vec![])]);
            self.ev(self.xdg, 0, &[Arg::Uint(9)]);
        }
        /// false = istemci kapattı.
        fn run(&mut self) -> bool {
            let open = self.conn.read().unwrap();
            while let Some((id, op)) = self.conn.next_header().unwrap() {
                let iface = *self.objects.get(&id).unwrap_or_else(|| panic!("bilinmeyen nesne {id}"));
                let msg: &Message = &iface.requests[op as usize];
                let args = self.conn.take(msg).unwrap();
                for (a, k) in args.iter().zip(msg.args) {
                    if let (Arg::NewId(n), jw_wire::ArgKind::NewId { iface: Some(i) }) = (a, k) {
                        // libwayland: kimlikler bitişik olmalı (tablo küçülmez).
                        assert!(*n <= self.high + 1);
                        self.high = self.high.max(*n);
                        assert!(self.objects.insert(*n, i).is_none(), "kimlik {n} kullanımda");
                    }
                }
                self.request(id, iface.name, msg, args);
                if msg.destructor {
                    if id < 0xff00_0000 { self.delete(id) } else { self.objects.remove(&id); }
                }
            }
            let _ = self.conn.flush();
            open
        }
        fn request(&mut self, id: u32, iface: &str, msg: &Message, args: Vec<Arg>) {
            let key = format!("{iface}.{}", msg.name);
            let n = |i: usize| match args[i] {
                Arg::NewId(v) | Arg::Object(v) | Arg::Uint(v) => v,
                Arg::Int(v) => v as u32,
                _ => panic!("{key}: {args:?}"),
            };
            match key.as_str() {
                "wl_display.get_registry" => {
                    for (i, (g, v)) in [("wl_compositor", 6u32), ("wl_shm", 1), ("xdg_wm_base", 5), ("wl_seat", 9), ("zwp_linux_dmabuf_v1", 4)].iter().enumerate() {
                        self.ev(n(0), 0, &[Arg::Uint(i as u32 + 1), Arg::Str(Some(g.to_string())), Arg::Uint(*v)]);
                    }
                }
                "wl_display.sync" => self.done(n(0)),
                "wl_registry.bind" => {
                    let Arg::NewIdDyn { name, version, id } = &args[1] else { panic!() };
                    let i = [&p::wl_compositor::INTERFACE, &p::wl_shm::INTERFACE, &p::xdg_wm_base::INTERFACE, &p::wl_seat::INTERFACE, &p::zwp_linux_dmabuf_v1::INTERFACE][n(0) as usize - 1];
                    assert_eq!(i.name, name);
                    assert!(*version >= 1);
                    assert!(*id <= self.high + 1);
                    self.high = self.high.max(*id);
                    self.objects.insert(*id, i);
                    if name == "wl_seat" {
                        self.ev(*id, 0, &[Arg::Uint(3)]);
                    }
                }
                "zwp_linux_dmabuf_v1.get_default_feedback" => {
                    let mut t = Vec::new();
                    for (f, m) in [(XR24, 0u64), (XR24, 5), (7, 1)] {
                        t.extend((f as u64).to_ne_bytes());
                        t.extend(m.to_ne_bytes());
                    }
                    let fd = jw_sys::memfd("t", &t, true).unwrap();
                    use p::zwp_linux_dmabuf_feedback_v1::ev;
                    self.ev(n(0), ev::FORMAT_TABLE, &[Arg::Fd(fd), Arg::Uint(t.len() as u32)]);
                    self.ev(n(0), ev::MAIN_DEVICE, &[Arg::Array(1u64.to_ne_bytes().to_vec())]);
                    let idx: Vec<u8> = [0u16, 1, 9].iter().flat_map(|i| i.to_ne_bytes()).collect();
                    self.ev(n(0), ev::TRANCHE_FORMATS, &[Arg::Array(idx)]);
                    self.ev(n(0), ev::DONE, &[]);
                }
                "zwp_linux_buffer_params_v1.create" => {
                    if self.reject_dmabuf {
                        self.ev(id, 1, &[]);
                    } else {
                        let b = self.next_server_id;
                        self.next_server_id += 1;
                        self.objects.insert(b, &p::wl_buffer::INTERFACE);
                        self.ev(id, 0, &[Arg::NewId(b)]);
                    }
                }
                "wl_compositor.create_surface" => self.surface = n(0),
                "xdg_wm_base.get_xdg_surface" => self.xdg = n(0),
                "xdg_surface.get_toplevel" => self.toplevel = n(0),
                "wl_seat.get_pointer" => self.pointer = n(0),
                "wl_seat.get_keyboard" => self.keyboard = n(0),
                "wl_surface.attach" => self.attached = n(0),
                "wl_surface.frame" => self.callback = n(0),
                "wl_surface.commit" if !self.configured => {
                    self.configured = true;
                    self.configure(self.size.0, self.size.1);
                }
                _ => {}
            }
            self.log.push((key, args));
        }
        fn count(&self, key: &str) -> usize {
            self.log.iter().filter(|l| l.0 == key).count()
        }
    }

    /// Kurulum engelleyicidir: sunucu bu sırada ayrı iş parçacığında döner, sonra geri alınır.
    fn with_host<T: Send>(h: &mut Host, f: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|s| {
            let t = s.spawn(f);
            while !t.is_finished() {
                h.run();
                std::thread::sleep(Duration::from_millis(1));
            }
            t.join().unwrap()
        })
    }

    fn open(size: (i32, i32)) -> (Nested, Host) {
        let (a, b) = UnixStream::pair().unwrap();
        let mut h = Host::new(b);
        h.size = size;
        let n = with_host(&mut h, || Nested::connect(a, 64, 32).unwrap());
        (n, h)
    }

    fn step(n: &mut Nested, h: &mut Host) -> Vec<BackendEvent> {
        let mut out = vec![];
        h.run();
        n.dispatch(&mut out).unwrap();
        h.run();
        n.dispatch(&mut out).unwrap();
        out
    }

    fn dmabuf(w: i32, h: i32) -> Dmabuf {
        let fd = jw_sys::memfd("d", &[0; 16], false).unwrap();
        Dmabuf { w, h, fourcc: XR24, modifier: 5, planes: vec![crate::DmabufPlane { fd, offset: 0, stride: w as u32 * 4 }] }
    }

    #[test]
    fn cpu_frames_ages_and_resize() {
        let (mut n, mut h) = open((0, 0));
        assert_eq!((n.outputs()[0].w, n.outputs()[0].h), (64, 32));
        step(&mut n, &mut h);
        let mut prev = 0;
        for i in 0..5u32 {
            let f = n.begin_frame(0).unwrap();
            // Üst compositor eski tamponu ancak yenisi gelince bırakır: iki tampon dönüşür.
            assert_eq!(f.age, if i < 2 { 0 } else { 2 }, "kare {i}");
            f.pixels.fill(i as u8);
            n.end_frame(0, &[Rect { x: 0, y: 0, w: 64, h: 32 }]).unwrap();
            assert!(n.begin_frame(0).is_none());
            h.run();
            assert_ne!(h.attached, prev);
            let cb = h.callback;
            h.done(cb);
            if prev != 0 {
                // Kare çizildi ama eski tampon hâlâ okunuyor: Presented beklemeli.
                assert!(step(&mut n, &mut h).is_empty());
                h.ev(prev, 0, &[]);
            }
            prev = h.attached;
            assert!(matches!(step(&mut n, &mut h)[..], [BackendEvent::Presented { output: 0, .. }]));
        }
        assert_eq!(h.count("wl_shm.create_pool"), 2);
        h.configure(100, 50);
        assert_eq!(step(&mut n, &mut h), [BackendEvent::OutputsChanged]);
        let f = n.begin_frame(0).unwrap();
        assert_eq!((f.w, f.h, f.age, f.pixels.len()), (100, 50, 0, 20000));
        assert_eq!(h.count("xdg_surface.ack_configure"), 2);
    }

    #[test]
    fn initial_configure_sets_size() {
        let (n, _h) = open((300, 200));
        assert_eq!((n.outputs()[0].w, n.outputs()[0].h), (300, 200));
    }

    #[test]
    fn gpu_path_import_present_destroy() {
        let (mut n, mut h) = open((0, 0));
        step(&mut n, &mut h);
        assert_eq!(n.scanout_formats(0), [(XR24, vec![0, 5])]);
        assert!(n.drm_fd().is_none());
        let (mut n, a, b, small) = with_host(&mut h, move || {
            let mut n = n;
            let a = n.import_fb(&dmabuf(64, 32)).unwrap();
            let b = n.import_fb(&dmabuf(64, 32)).unwrap();
            let s = n.import_fb(&dmabuf(10, 10)).unwrap();
            (n, a, b, s)
        });
        let add = h.log.iter().find(|l| l.0 == "zwp_linux_buffer_params_v1.add").unwrap();
        assert!(matches!(add.1[1..], [Arg::Uint(0), Arg::Uint(0), Arg::Uint(256), Arg::Uint(0), Arg::Uint(5)]));
        assert!(n.test_fb(0, a) && !n.test_fb(0, small) && !n.test_fb(1, a) && !n.test_fb(0, 12345));
        assert_eq!(n.present_fb(0, small, None, &[]).unwrap_err().kind(), io::ErrorKind::InvalidInput);

        // İşaretlenmiş çit: verisi olan boru ucu okunabilirdir.
        let (r, w) = jw_sys::pipe().unwrap();
        jw_sys::set_nonblocking(w.as_raw_fd()).unwrap();
        std::io::Write::write_all(&mut std::fs::File::from(w.try_clone().unwrap()), b"x").unwrap();
        n.present_fb(0, a, Some(r), &[]).unwrap();
        h.run();
        assert_eq!(h.attached, a);
        assert_eq!(n.present_fb(0, b, None, &[]).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        h.done(h.callback);
        assert!(matches!(step(&mut n, &mut h)[..], [BackendEvent::Presented { .. }]));

        // Ekrandaki fb'nin silinmesi, yerine yenisi gelip bırakılana dek ertelenir.
        n.destroy_fb(a);
        assert!(!n.test_fb(0, a));
        n.present_fb(0, b, None, &[]).unwrap();
        h.run();
        h.done(h.callback);
        step(&mut n, &mut h);
        assert_eq!(h.count("wl_buffer.destroy"), 0);
        h.ev(a, 0, &[]);
        assert!(matches!(step(&mut n, &mut h)[..], [BackendEvent::Presented { .. }]));
        h.run();
        assert_eq!(h.count("wl_buffer.destroy"), 1);

        // Aynı çıktıda CPU yoluna dönüş.
        assert_eq!(n.begin_frame(0).unwrap().age, 0);
        n.end_frame(0, &[]).unwrap();
        h.run();
        assert_ne!(h.attached, b);

        h.reject_dmabuf = true;
        let ok = with_host(&mut h, move || n.import_fb(&dmabuf(64, 32)).is_err());
        assert!(ok);
    }

    #[test]
    fn unsignaled_fence_times_out() {
        let (r, _w) = jw_sys::pipe().unwrap();
        assert_eq!(wait_fence(&r, 20).unwrap_err().kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn input_and_close() {
        use BackendEvent::*;
        let (mut n, mut h) = open((0, 0));
        step(&mut n, &mut h);
        let (ptr, kb, s) = (h.pointer, h.keyboard, h.surface);
        use p::{wl_keyboard::ev as k, wl_pointer::ev as m};
        h.ev(ptr, m::ENTER, &[Arg::Uint(1), Arg::Object(s), Arg::fixed(32.0), Arg::fixed(8.0)]);
        h.ev(ptr, m::BUTTON, &[Arg::Uint(2), Arg::Uint(50), Arg::Uint(0x110), Arg::Uint(1)]);
        h.ev(ptr, m::AXIS_SOURCE, &[Arg::Uint(0)]);
        h.ev(ptr, m::AXIS_VALUE120, &[Arg::Uint(0), Arg::Int(120)]);
        h.ev(ptr, m::AXIS, &[Arg::Uint(51), Arg::Uint(0), Arg::fixed(15.0)]);
        h.ev(ptr, m::FRAME, &[]);
        h.ev(ptr, m::AXIS_SOURCE, &[Arg::Uint(1)]);
        h.ev(ptr, m::AXIS_STOP, &[Arg::Uint(52), Arg::Uint(0)]);
        h.ev(ptr, m::FRAME, &[]);
        h.ev(ptr, m::LEAVE, &[Arg::Uint(3), Arg::Object(s)]);
        h.ev(kb, k::KEY, &[Arg::Uint(4), Arg::Uint(60), Arg::Uint(30), Arg::Uint(1)]);
        h.ev(kb, k::LEAVE, &[Arg::Uint(5), Arg::Object(s)]);
        let ev = step(&mut n, &mut h);
        assert!(
            matches!(
                ev[..],
                [
                    MotionAbs { output: 0, x: 0.5, y: 0.25, .. },
                    Button { time: 50, code: 0x110, pressed: true },
                    Scroll { source: ScrollSource::Wheel, dy: 15.0, v120: (0, 120), stop: false, .. },
                    Scroll { source: ScrollSource::Finger, stop: true, .. },
                    Button { code: 0x110, pressed: false, .. },
                    Key { time: 60, code: 30, pressed: true },
                    Key { code: 30, pressed: false, .. },
                ]
            ),
            "{ev:?}"
        );
        assert_eq!(h.count("wl_pointer.set_cursor"), 1);
        h.ev(h.toplevel, p::xdg_toplevel::ev::CLOSE, &[]);
        assert_eq!(step(&mut n, &mut h), [Quit]);
        drop(h);
        let mut out = vec![];
        n.dispatch(&mut out).unwrap();
        assert_eq!(out, [Quit]);
        assert!(n.begin_frame(0).is_none());
    }
}

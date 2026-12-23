//! jw-wire üstünde küçük Wayland istemcisi. Yapılandırma olaylarını kendisi onaylar, yüzeyleri düz renge boyar.
//! Gelen her olay kaydedilir; testler `has`/`events` ile sorgular.

use super::Shot;
use jw_wire::proto::*;
use jw_wire::{Arg, ArgKind, Conn, Interface};
use std::cell::RefCell;
use std::collections::HashMap;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::rc::Rc;

pub struct Ev {
    pub obj: u32,
    pub name: &'static str,
    pub args: Vec<Arg>,
}
impl Ev {
    pub fn u(&self, i: usize) -> u32 {
        match self.args[i] {
            Arg::Uint(v) | Arg::Object(v) | Arg::NewId(v) => v,
            Arg::Int(v) => v as u32,
            ref a => panic!("{}: {i}. değer sayı değil: {a:?}", self.name),
        }
    }
    pub fn i(&self, i: usize) -> i32 {
        self.u(i) as i32
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Toplevel,
    Popup,
    Layer,
    Lock,
}

struct Surf {
    kind: Kind,
    /// xdg_surface (varsa) ve rol nesnesi
    xdg: u32,
    role: u32,
    color: u32,
    /// configure 0x0 derse kullanılacak boyut
    want: (i32, i32),
    /// son configure'un boyutu
    conf: (i32, i32),
    drawn: Option<(i32, i32)>,
}

pub struct Inner {
    conn: Conn,
    next: u32,
    objs: HashMap<u32, &'static Interface>,
    globals: Vec<(u32, String, u32)>,
    bound: HashMap<&'static str, u32>,
    surfs: HashMap<u32, Surf>,
    pub events: Vec<Ev>,
    frames: HashMap<u32, (OwnedFd, i32, i32, i32)>,
    pub closed: bool,
    /// false: configure'lara yanıt verme (kötü istemci)
    pub auto: bool,
}

#[derive(Clone)]
pub struct Client(Rc<RefCell<Inner>>);

const REGISTRY: u32 = 2;

impl Client {
    pub fn new(sock: UnixStream) -> Client {
        let objs = HashMap::from([(1, &wl_display::INTERFACE), (REGISTRY, &wl_registry::INTERFACE)]);
        let mut i = Inner {
            conn: Conn::new(sock).unwrap(),
            next: 3,
            objs,
            globals: Vec::new(),
            bound: HashMap::new(),
            surfs: HashMap::new(),
            events: Vec::new(),
            frames: HashMap::new(),
            closed: false,
            auto: true,
        };
        i.req(1, &wl_display::INTERFACE, wl_display::req::GET_REGISTRY, &[Arg::NewId(REGISTRY)]);
        Client(Rc::new(RefCell::new(i)))
    }
    pub fn same(&self, o: &Client) -> bool {
        Rc::ptr_eq(&self.0, &o.0)
    }
    pub fn close(&self) {
        let mut i = self.0.borrow_mut();
        let _ = i.conn.flush();
        let _ = i.conn.socket().shutdown(std::net::Shutdown::Both);
        i.closed = true;
    }
    pub fn pump(&self) {
        self.0.borrow_mut().pump();
    }
    pub fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        f(&mut self.0.borrow_mut())
    }
    pub fn is_closed(&self) -> bool {
        self.with(|i| i.closed)
    }

    /// Ham istek; nesne kimliği denetlenmez.
    pub fn req(&self, obj: u32, iface: &'static Interface, op: u16, args: &[Arg]) {
        self.with(|i| i.req(obj, iface, op, args));
    }
    /// Yeni nesne ayırır.
    pub fn obj(&self, iface: &'static Interface) -> u32 {
        self.with(|i| i.obj(iface))
    }
    /// Globale bir kez bağlanır.
    #[track_caller]
    pub fn global(&self, iface: &'static Interface) -> u32 {
        self.with(|i| i.global(iface))
    }

    pub fn has(&self, obj: u32, name: &str) -> bool {
        self.count(obj, name) > 0
    }
    pub fn count(&self, obj: u32, name: &str) -> usize {
        self.with(|i| i.events.iter().filter(|e| e.obj == obj && e.name == name).count())
    }
    /// Son eşleşen olaydan değer çıkarır.
    pub fn last<T>(&self, obj: u32, name: &str, f: impl FnOnce(&Ev) -> T) -> Option<T> {
        self.with(|i| i.events.iter().rev().find(|e| e.obj == obj && e.name == name).map(f))
    }
    pub fn clear(&self) {
        self.with(|i| i.events.clear());
    }

    pub fn sync(&self) -> u32 {
        self.with(|i| {
            let cb = i.obj(&wl_callback::INTERFACE);
            i.req(1, &wl_display::INTERFACE, wl_display::req::SYNC, &[Arg::NewId(cb)]);
            cb
        })
    }

    pub fn surface(&self) -> u32 {
        let comp = self.global(&wl_compositor::INTERFACE);
        let s = self.obj(&wl_surface::INTERFACE);
        self.req(comp, &wl_compositor::INTERFACE, wl_compositor::req::CREATE_SURFACE, &[Arg::NewId(s)]);
        s
    }
    pub fn commit(&self, s: u32) {
        self.req(s, &wl_surface::INTERFACE, wl_surface::req::COMMIT, &[]);
    }
    fn xdg(&self, s: u32) -> u32 {
        let base = self.global(&xdg_wm_base::INTERFACE);
        let x = self.obj(&xdg_surface::INTERFACE);
        self.req(base, &xdg_wm_base::INTERFACE, xdg_wm_base::req::GET_XDG_SURFACE, &[Arg::NewId(x), Arg::Object(s)]);
        x
    }
    fn track(&self, s: u32, kind: Kind, xdg: u32, role: u32, color: u32, want: (i32, i32)) {
        self.with(|i| i.surfs.insert(s, Surf { kind, xdg, role, color, want, conf: (0, 0), drawn: None }));
    }

    /// Pencere; wl_surface kimliğini döndürür. Boyut gelince kendini boyar.
    pub fn toplevel(&self, app: &str, color: u32) -> u32 {
        let s = self.surface();
        let x = self.xdg(s);
        let t = self.obj(&xdg_toplevel::INTERFACE);
        self.req(x, &xdg_surface::INTERFACE, xdg_surface::req::GET_TOPLEVEL, &[Arg::NewId(t)]);
        let name = || [Arg::Str(Some(app.into()))];
        self.req(t, &xdg_toplevel::INTERFACE, xdg_toplevel::req::SET_APP_ID, &name());
        self.req(t, &xdg_toplevel::INTERFACE, xdg_toplevel::req::SET_TITLE, &name());
        self.track(s, Kind::Toplevel, x, t, color, (300, 200));
        self.commit(s);
        s
    }
    /// Rol nesnesi (xdg_toplevel, xdg_popup, layer_surface...).
    pub fn role(&self, s: u32) -> u32 {
        self.with(|i| i.surfs[&s].role)
    }
    pub fn xdg_surface(&self, s: u32) -> u32 {
        self.with(|i| i.surfs[&s].xdg)
    }
    pub fn drawn(&self, s: u32) -> Option<(i32, i32)> {
        self.with(|i| i.surfs.get(&s).and_then(|s| s.drawn))
    }
    pub fn destroy_toplevel(&self, s: u32) {
        let Some(f) = self.with(|i| i.surfs.remove(&s)) else { return };
        self.req(f.role, &xdg_toplevel::INTERFACE, xdg_toplevel::req::DESTROY, &[]);
        self.req(f.xdg, &xdg_surface::INTERFACE, xdg_surface::req::DESTROY, &[]);
        self.req(s, &wl_surface::INTERFACE, wl_surface::req::DESTROY, &[]);
    }

    /// `rect`'in sol altına, sağ aşağı doğru açılan popup. `grab`: tetikleyen olayın seri numarası.
    pub fn popup(&self, parent: u32, rect: (i32, i32, i32, i32), size: (i32, i32), adjust: u32, grab: Option<u32>, color: u32) -> u32 {
        use xdg_positioner::{anchor, gravity, req};
        let base = self.global(&xdg_wm_base::INTERFACE);
        let p = self.obj(&xdg_positioner::INTERFACE);
        let pos = &xdg_positioner::INTERFACE;
        self.req(base, &xdg_wm_base::INTERFACE, xdg_wm_base::req::CREATE_POSITIONER, &[Arg::NewId(p)]);
        self.req(p, pos, req::SET_SIZE, &[Arg::Int(size.0), Arg::Int(size.1)]);
        self.req(p, pos, req::SET_ANCHOR_RECT, &[Arg::Int(rect.0), Arg::Int(rect.1), Arg::Int(rect.2), Arg::Int(rect.3)]);
        self.req(p, pos, req::SET_ANCHOR, &[Arg::Uint(anchor::BOTTOM_LEFT)]);
        self.req(p, pos, req::SET_GRAVITY, &[Arg::Uint(gravity::BOTTOM_RIGHT)]);
        self.req(p, pos, req::SET_CONSTRAINT_ADJUSTMENT, &[Arg::Uint(adjust)]);
        let s = self.surface();
        let x = self.xdg(s);
        let o = self.obj(&xdg_popup::INTERFACE);
        let args = [Arg::NewId(o), Arg::Object(self.xdg_surface(parent)), Arg::Object(p)];
        self.req(x, &xdg_surface::INTERFACE, xdg_surface::req::GET_POPUP, &args);
        if let Some(serial) = grab {
            let seat = self.global(&wl_seat::INTERFACE);
            self.req(o, &xdg_popup::INTERFACE, xdg_popup::req::GRAB, &[Arg::Object(seat), Arg::Uint(serial)]);
        }
        self.track(s, Kind::Popup, x, o, color, size);
        self.commit(s);
        s
    }

    pub fn layer(&self, ns: &str, layer: u32, anchor: u32, size: (u32, u32), zone: i32, kb: u32, color: u32) -> u32 {
        use zwlr_layer_surface_v1::{INTERFACE as L, req};
        let shell = self.global(&zwlr_layer_shell_v1::INTERFACE);
        let s = self.surface();
        let l = self.obj(&L);
        let args = [Arg::NewId(l), Arg::Object(s), Arg::Object(0), Arg::Uint(layer), Arg::Str(Some(ns.into()))];
        self.req(shell, &zwlr_layer_shell_v1::INTERFACE, zwlr_layer_shell_v1::req::GET_LAYER_SURFACE, &args);
        self.req(l, &L, req::SET_SIZE, &[Arg::Uint(size.0), Arg::Uint(size.1)]);
        self.req(l, &L, req::SET_ANCHOR, &[Arg::Uint(anchor)]);
        self.req(l, &L, req::SET_EXCLUSIVE_ZONE, &[Arg::Int(zone)]);
        self.req(l, &L, req::SET_KEYBOARD_INTERACTIVITY, &[Arg::Uint(kb)]);
        self.track(s, Kind::Layer, 0, l, color, (size.0.max(1) as i32, size.1.max(1) as i32));
        self.commit(s);
        s
    }
    pub fn destroy_layer(&self, s: u32) {
        let Some(f) = self.with(|i| i.surfs.remove(&s)) else { return };
        self.req(f.role, &zwlr_layer_surface_v1::INTERFACE, zwlr_layer_surface_v1::req::DESTROY, &[]);
        self.req(s, &wl_surface::INTERFACE, wl_surface::req::DESTROY, &[]);
    }

    /// Oturumu kilitler; (kilit nesnesi, kilit yüzeyi).
    pub fn lock(&self, color: u32) -> (u32, u32) {
        use ext_session_lock_v1::{INTERFACE as L, req};
        let mgr = self.global(&ext_session_lock_manager_v1::INTERFACE);
        let out = self.global(&wl_output::INTERFACE);
        let l = self.obj(&L);
        self.req(mgr, &ext_session_lock_manager_v1::INTERFACE, ext_session_lock_manager_v1::req::LOCK, &[Arg::NewId(l)]);
        let s = self.surface();
        let ls = self.obj(&ext_session_lock_surface_v1::INTERFACE);
        self.req(l, &L, req::GET_LOCK_SURFACE, &[Arg::NewId(ls), Arg::Object(s), Arg::Object(out)]);
        self.track(s, Kind::Lock, 0, ls, color, (1, 1));
        (l, s)
    }
    pub fn unlock(&self, lock: u32) {
        self.req(lock, &ext_session_lock_v1::INTERFACE, ext_session_lock_v1::req::UNLOCK_AND_DESTROY, &[]);
    }

    pub fn keyboard(&self) -> u32 {
        let seat = self.global(&wl_seat::INTERFACE);
        let k = self.obj(&wl_keyboard::INTERFACE);
        self.req(seat, &wl_seat::INTERFACE, wl_seat::req::GET_KEYBOARD, &[Arg::NewId(k)]);
        k
    }
    pub fn pointer(&self) -> u32 {
        let seat = self.global(&wl_seat::INTERFACE);
        let p = self.obj(&wl_pointer::INTERFACE);
        self.req(seat, &wl_seat::INTERFACE, wl_seat::req::GET_POINTER, &[Arg::NewId(p)]);
        p
    }
    /// `kb`nin aldığı (kod, basılı) listesi.
    pub fn keys(&self, kb: u32) -> Vec<(u32, bool)> {
        self.with(|i| i.events.iter().filter(|e| e.obj == kb && e.name == "key").map(|e| (e.u(2), e.u(3) != 0)).collect())
    }
    /// Klavye odağındaki yüzey.
    pub fn kb_focus(&self, kb: u32) -> Option<u32> {
        self.with(|i| {
            let e = i.events.iter().rev().find(|e| e.obj == kb && matches!(e.name, "enter" | "leave"))?;
            (e.name == "enter").then(|| e.u(1))
        })
    }

    pub fn capture_output(&self) -> u32 {
        use zwlr_screencopy_manager_v1::{INTERFACE as M, req};
        let mgr = self.global(&M);
        let out = self.global(&wl_output::INTERFACE);
        let f = self.obj(&zwlr_screencopy_frame_v1::INTERFACE);
        self.req(mgr, &M, req::CAPTURE_OUTPUT, &[Arg::NewId(f), Arg::Int(0), Arg::Object(out)]);
        f
    }
    pub fn copy_frame(&self, f: u32) {
        let (fmt, w, h, stride) = self.last(f, "buffer", |e| (e.u(0), e.i(1), e.i(2), e.i(3))).unwrap();
        let fd = jw_sys::memfd("yakala", &vec![0; (stride * h) as usize], false).unwrap();
        let b = self.with(|i| i.buffer(&fd, stride * h, 0, w, h, stride, fmt));
        self.req(f, &zwlr_screencopy_frame_v1::INTERFACE, zwlr_screencopy_frame_v1::req::COPY, &[Arg::Object(b)]);
        self.with(|i| i.frames.insert(f, (fd, w, h, stride)));
    }
    pub fn shot(&self, f: u32) -> Option<Shot> {
        if !self.has(f, "ready") {
            return None;
        }
        let (fd, w, h, stride) = self.with(|i| i.frames.remove(&f))?;
        let m = jw_sys::Mmap::map_ro(fd.as_raw_fd(), (stride * h) as usize, 0).unwrap();
        Some(Shot { w, h, stride: stride as usize, data: m.as_slice().to_vec() })
    }

    /// Düz renkli tampon.
    pub fn solid(&self, w: i32, h: i32, color: u32) -> u32 {
        self.with(|i| i.solid(w, h, color))
    }
    pub fn buffer(&self, fd: &OwnedFd, pool: i32, off: i32, w: i32, h: i32, stride: i32) -> u32 {
        self.with(|i| i.buffer(fd, pool, off, w, h, stride, wl_shm::format::XRGB8888))
    }
    pub fn attach(&self, s: u32, b: u32, w: i32, h: i32) {
        self.with(|i| i.attach(s, b, w, h));
    }
}

impl Inner {
    pub fn req(&mut self, obj: u32, iface: &'static Interface, op: u16, args: &[Arg]) {
        self.conn.send_request(obj, iface, op, args);
    }
    fn obj(&mut self, iface: &'static Interface) -> u32 {
        let id = self.next;
        self.next += 1;
        self.objs.insert(id, iface);
        id
    }
    #[track_caller]
    fn global(&mut self, iface: &'static Interface) -> u32 {
        if let Some(b) = self.bound.get(iface.name) {
            return *b;
        }
        let g = self.globals.iter().find(|g| g.1 == iface.name);
        let (name, _, ver) = g.unwrap_or_else(|| panic!("{} duyurulmadı", iface.name)).clone();
        let id = self.obj(iface);
        let arg = Arg::NewIdDyn { name: iface.name.into(), version: ver.min(iface.version), id };
        self.req(REGISTRY, &wl_registry::INTERFACE, wl_registry::req::BIND, &[Arg::Uint(name), arg]);
        self.bound.insert(iface.name, id);
        id
    }
    #[allow(clippy::too_many_arguments)]
    fn buffer(&mut self, fd: &OwnedFd, pool: i32, off: i32, w: i32, h: i32, stride: i32, fmt: u32) -> u32 {
        let shm = self.global(&wl_shm::INTERFACE);
        let p = self.obj(&wl_shm_pool::INTERFACE);
        let fd = fd.try_clone().unwrap();
        self.req(shm, &wl_shm::INTERFACE, wl_shm::req::CREATE_POOL, &[Arg::NewId(p), Arg::Fd(fd), Arg::Int(pool)]);
        let b = self.obj(&wl_buffer::INTERFACE);
        let args = [Arg::NewId(b), Arg::Int(off), Arg::Int(w), Arg::Int(h), Arg::Int(stride), Arg::Uint(fmt)];
        self.req(p, &wl_shm_pool::INTERFACE, wl_shm_pool::req::CREATE_BUFFER, &args);
        self.req(p, &wl_shm_pool::INTERFACE, wl_shm_pool::req::DESTROY, &[]);
        b
    }
    fn solid(&mut self, w: i32, h: i32, color: u32) -> u32 {
        let px = (color | 0xff00_0000).to_le_bytes();
        let fd = jw_sys::memfd("test", &px.repeat((w * h) as usize), false).unwrap();
        self.buffer(&fd, w * h * 4, 0, w, h, w * 4, wl_shm::format::XRGB8888)
    }
    fn attach(&mut self, s: u32, b: u32, w: i32, h: i32) {
        let i = &wl_surface::INTERFACE;
        self.req(s, i, wl_surface::req::ATTACH, &[Arg::Object(b), Arg::Int(0), Arg::Int(0)]);
        self.req(s, i, wl_surface::req::DAMAGE, &[Arg::Int(0), Arg::Int(0), Arg::Int(w), Arg::Int(h)]);
        self.req(s, i, wl_surface::req::COMMIT, &[]);
    }

    fn pump(&mut self) {
        if self.closed {
            return;
        }
        let _ = self.conn.flush();
        match self.conn.read() {
            Ok(true) => {}
            _ => self.closed = true,
        }
        while let Ok(Some((obj, op))) = self.conn.next_header() {
            let Some(iface) = self.objs.get(&obj).copied() else {
                panic!("bilinmeyen nesneye olay: {obj} (opcode {op})");
            };
            let msg = iface.events.get(op as usize).unwrap_or_else(|| panic!("{}: olay {op} yok", iface.name));
            let args = self.conn.take(msg).unwrap_or_else(|e| panic!("{}.{}: {e:?}", iface.name, msg.name));
            for (k, a) in msg.args.iter().zip(&args) {
                if let (ArgKind::NewId { iface: Some(i) }, Arg::NewId(id)) = (k, a) {
                    self.objs.insert(*id, i);
                }
            }
            let e = Ev { obj, name: msg.name, args };
            self.handle(iface, &e);
            self.events.push(e);
        }
        let _ = self.conn.flush();
    }

    fn handle(&mut self, iface: &'static Interface, e: &Ev) {
        // Yok ettiğimiz yüzeyin yoldaki configure'u onaylanmaz: nesne sunucuda artık yok.
        if e.name == "configure" && !self.surfs.values().any(|s| s.xdg == e.obj || s.role == e.obj) {
            return;
        }
        match (iface.name, e.name) {
            ("wl_registry", "global") => {
                let Arg::Str(Some(n)) = &e.args[1] else { return };
                self.globals.push((e.u(0), n.clone(), e.u(2)));
            }
            ("wl_buffer", "release") => {
                self.req(e.obj, iface, wl_buffer::req::DESTROY, &[]);
            }
            ("xdg_wm_base", "ping") if self.auto => {
                self.req(e.obj, iface, xdg_wm_base::req::PONG, &[Arg::Uint(e.u(0))]);
            }
            ("xdg_toplevel", "configure") => self.set_conf(e.obj, (e.i(0), e.i(1))),
            ("xdg_popup", "configure") => self.set_conf(e.obj, (e.i(2), e.i(3))),
            ("xdg_surface", "configure") if self.auto => {
                self.req(e.obj, iface, xdg_surface::req::ACK_CONFIGURE, &[Arg::Uint(e.u(0))]);
                self.paint(|s| s.xdg == e.obj);
            }
            ("zwlr_layer_surface_v1", "configure") if self.auto => {
                self.set_conf(e.obj, (e.i(1), e.i(2)));
                self.req(e.obj, iface, zwlr_layer_surface_v1::req::ACK_CONFIGURE, &[Arg::Uint(e.u(0))]);
                self.paint(|s| s.role == e.obj);
            }
            ("ext_session_lock_surface_v1", "configure") if self.auto => {
                self.set_conf(e.obj, (e.i(1), e.i(2)));
                self.req(e.obj, iface, ext_session_lock_surface_v1::req::ACK_CONFIGURE, &[Arg::Uint(e.u(0))]);
                self.paint(|s| s.role == e.obj);
            }
            _ => {}
        }
    }
    fn set_conf(&mut self, role: u32, c: (i32, i32)) {
        if let Some(s) = self.surfs.values_mut().find(|s| s.role == role) {
            s.conf = c;
        }
    }
    /// Son configure boyutunda boyar; boyut aynıysa yalnızca onayı commit eder.
    fn paint(&mut self, pick: impl Fn(&Surf) -> bool) {
        let Some((&id, s)) = self.surfs.iter_mut().find(|(_, s)| pick(s)) else { return };
        let size = (if s.conf.0 > 0 { s.conf.0 } else { s.want.0 }, if s.conf.1 > 0 { s.conf.1 } else { s.want.1 });
        let (color, same) = (s.color, s.drawn == Some(size));
        s.drawn = Some(size);
        if same {
            self.req(id, &wl_surface::INTERFACE, wl_surface::req::COMMIT, &[]);
        } else {
            let b = self.solid(size.0, size.1, color);
            self.attach(id, b, size.0, size.1);
        }
    }
}

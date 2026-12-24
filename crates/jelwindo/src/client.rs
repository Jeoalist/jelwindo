//! İstemci bağlantıları, nesne tablosu, istek dağıtımı ve küresel nesneler (registry).

use crate::state::*;
use crate::{debug, info, warn};
use jw_render::Region;
use jw_sys::OwnedFd;
use jw_wire::{Arg, ArgKind, Conn, Interface, proto};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::os::fd::AsRawFd;
use std::rc::Rc;

/// Okumayan istemci bu kadar bayt biriktirince koparılır.
const MAX_PENDING_OUT: usize = 4 << 20;
const MAX_OBJECTS: usize = 1 << 17;
const SERVER_ID: u32 = 0xff00_0000;

#[derive(Default)]
pub struct ClientSeat {
    pub pointers: Vec<u32>,
    pub keyboards: Vec<u32>,
    /// (nesne, bağlı olduğu wl_pointer)
    pub relative: Vec<(u32, u32)>,
    pub swipe: Vec<u32>,
    pub pinch: Vec<u32>,
    pub hold: Vec<u32>,
    pub data: Vec<u32>,
    pub primary: Vec<u32>,
    /// Bu istemciye verilmiş son giriş seri numaraları (tuş/düğme/enter).
    pub serials: VecDeque<u32>,
    pub enter_serial: u32,
}

pub struct Client {
    pub conn: Conn,
    pub objs: HashMap<u32, Object>,
    free_ids: Vec<u32>,
    next_id: u32,
    pub pid: i32,
    pub dead: bool,
    pub want_write: bool,
    pub seat: ClientSeat,
    pub outputs: Vec<(u32, u32)>, // (wl_output nesnesi, çıktı kimliği)
    pub wm_base: Vec<u32>,
    pub ping: Option<u32>,
}

#[derive(Clone)]
pub struct Object {
    pub iface: &'static Interface,
    pub ver: u32,
    pub data: Obj,
}

/// Nesnenin sunucudaki karşılığı. Kimlikler hiç yeniden kullanılmaz: ölmüş hedef aramada bulunamaz.
#[derive(Clone)]
pub enum Obj {
    Display,
    Registry,
    /// Yalnızca olay taşıyan ya da işlevsiz (inert) nesne.
    Inert,
    Global(G),
    Surface(Sid),
    Region(Rc<RefCell<Region>>),
    Subsurface(Sid),
    Viewport(Sid),
    Fractional(Sid),
    Pool(crate::buffer::Pool),
    Buffer(Bid),
    DmaParams(Rc<RefCell<crate::buffer::Params>>),
    Seat,
    Pointer,
    Keyboard,
    CursorShape(u32),
    Relative,
    Gesture,
    Constraint(u32),
    Inhibitor(Sid),
    IdleInhibitor(Sid),
    IdleNotification(u32),
    Output(u32),
    XdgOutput(u32),
    Positioner(Rc<RefCell<crate::xdg::Positioner>>),
    XdgSurface(Sid),
    Toplevel(Wid),
    Popup(u32),
    Decoration(Wid),
    KdeDecoration,
    Layer(u32),
    Lock(u32),
    LockSurface(u32),
    Token(Rc<RefCell<crate::xdg::Token>>),
    ForeignManager,
    Foreign(Wid),
    Screencopy(u32),
    /// Pano kaynağı/aygıtı/teklifi; tür arayüzden anlaşılır.
    Source(u32),
    DataDevice,
    Offer(u32),
}

/// Küresel nesneler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum G {
    Compositor,
    Subcompositor,
    Shm,
    Seat,
    Output(u32),
    DataManager,
    PrimaryManager,
    ExtDataControl,
    WlrDataControl,
    WmBase,
    DecorationManager,
    KdeDecorationManager,
    XdgOutputManager,
    Viewporter,
    FractionalManager,
    SinglePixel,
    Dmabuf,
    Presentation,
    CursorShapeManager,
    LayerShell,
    ScreencopyManager,
    Activation,
    IdleInhibitManager,
    IdleNotifier,
    LockManager,
    Constraints,
    RelativeManager,
    Gestures,
    ForeignManager,
    ShortcutsInhibit,
    Fixes,
}

/// (küresel, arayüz, duyurulan sürüm). Yalnızca gerçekten uygulananlar.
fn globals_table() -> Vec<(G, &'static Interface, u32)> {
    use proto::*;
    vec![
        (G::Compositor, &wl_compositor::INTERFACE, 6),
        (G::Subcompositor, &wl_subcompositor::INTERFACE, 1),
        (G::Shm, &wl_shm::INTERFACE, 2),
        (G::Seat, &wl_seat::INTERFACE, 9),
        (G::DataManager, &wl_data_device_manager::INTERFACE, 3),
        (G::PrimaryManager, &zwp_primary_selection_device_manager_v1::INTERFACE, 1),
        (G::ExtDataControl, &ext_data_control_manager_v1::INTERFACE, 1),
        (G::WlrDataControl, &zwlr_data_control_manager_v1::INTERFACE, 2),
        (G::WmBase, &xdg_wm_base::INTERFACE, 6),
        (G::DecorationManager, &zxdg_decoration_manager_v1::INTERFACE, 1),
        (G::KdeDecorationManager, &org_kde_kwin_server_decoration_manager::INTERFACE, 1),
        (G::XdgOutputManager, &zxdg_output_manager_v1::INTERFACE, 3),
        (G::Viewporter, &wp_viewporter::INTERFACE, 1),
        (G::FractionalManager, &wp_fractional_scale_manager_v1::INTERFACE, 1),
        (G::SinglePixel, &wp_single_pixel_buffer_manager_v1::INTERFACE, 1),
        (G::Presentation, &wp_presentation::INTERFACE, 2),
        (G::CursorShapeManager, &wp_cursor_shape_manager_v1::INTERFACE, 2),
        (G::LayerShell, &zwlr_layer_shell_v1::INTERFACE, 5),
        (G::ScreencopyManager, &zwlr_screencopy_manager_v1::INTERFACE, 3),
        (G::Activation, &xdg_activation_v1::INTERFACE, 1),
        (G::IdleInhibitManager, &zwp_idle_inhibit_manager_v1::INTERFACE, 1),
        (G::IdleNotifier, &ext_idle_notifier_v1::INTERFACE, 2),
        (G::LockManager, &ext_session_lock_manager_v1::INTERFACE, 1),
        (G::Constraints, &zwp_pointer_constraints_v1::INTERFACE, 1),
        (G::RelativeManager, &zwp_relative_pointer_manager_v1::INTERFACE, 1),
        (G::Gestures, &zwp_pointer_gestures_v1::INTERFACE, 3),
        (G::ForeignManager, &zwlr_foreign_toplevel_manager_v1::INTERFACE, 3),
        (G::ShortcutsInhibit, &zwp_keyboard_shortcuts_inhibit_manager_v1::INTERFACE, 1),
        (G::Fixes, &wl_fixes::INTERFACE, 1),
    ]
}

pub struct Global {
    pub name: u32,
    pub g: G,
    pub iface: &'static Interface,
    pub ver: u32,
    /// Kaldırıldı ama geç kalan `bind` hata sayılmasın.
    pub gone: bool,
}

/// İmza `Conn::take`'te doğrulandığı için türler sırayla tutar; yine de tutmazsa zararsız değer döner.
pub struct Args(std::vec::IntoIter<Arg>);

impl Args {
    fn miss<T: Default>(&self) -> T {
        debug_assert!(false, "argüman sırası imzaya uymuyor");
        T::default()
    }
    pub fn int(&mut self) -> i32 {
        match self.0.next() {
            Some(Arg::Int(v)) => v,
            _ => self.miss(),
        }
    }
    /// uint, nesne ya da yeni kimlik.
    pub fn uint(&mut self) -> u32 {
        match self.0.next() {
            Some(Arg::Uint(v) | Arg::Object(v) | Arg::NewId(v)) => v,
            _ => self.miss(),
        }
    }
    pub fn fixed(&mut self) -> f64 {
        match self.0.next() {
            Some(Arg::Fixed(v)) => jw_wire_fixed(v),
            _ => self.miss(),
        }
    }
    pub fn str(&mut self) -> Option<String> {
        match self.0.next() {
            Some(Arg::Str(s)) => s,
            _ => self.miss(),
        }
    }
    pub fn fd(&mut self) -> Option<OwnedFd> {
        match self.0.next() {
            Some(Arg::Fd(f)) => Some(f),
            _ => None,
        }
    }
}

fn jw_wire_fixed(v: i32) -> f64 {
    jw_wire::fixed_to_f64(v)
}

impl Server {
    pub fn init_globals(&mut self) {
        for (g, iface, ver) in globals_table() {
            self.add_global(g, iface, ver);
        }
    }

    pub fn add_global(&mut self, g: G, iface: &'static Interface, ver: u32) {
        let name = self.new_id();
        self.globals.push(Global { name, g, iface, ver, gone: false });
        for (c, r) in self.registries() {
            self.ev(c, r, proto::wl_registry::ev::GLOBAL, &[Arg::Uint(name), Arg::Str(Some(iface.name.into())), Arg::Uint(ver)]);
        }
    }

    pub fn remove_global(&mut self, g: G) {
        let Some(gl) = self.globals.iter_mut().find(|x| x.g == g && !x.gone) else { return };
        gl.gone = true;
        let name = gl.name;
        for (c, r) in self.registries() {
            self.ev(c, r, proto::wl_registry::ev::GLOBAL_REMOVE, &[Arg::Uint(name)]);
        }
    }

    fn registries(&self) -> Vec<(Cid, u32)> {
        self.objects(|o| matches!(o, Obj::Registry))
    }

    /// Koşula uyan tüm nesneler. Seyrek işlerde kullanılır.
    pub fn objects(&self, f: impl Fn(&Obj) -> bool) -> Vec<(Cid, u32)> {
        let mut v: Vec<_> = self
            .clients
            .iter()
            .flat_map(|(c, cl)| cl.objs.iter().filter(|(_, o)| f(&o.data)).map(|(i, _)| (*c, *i)))
            .collect();
        v.sort_unstable();
        v
    }

    pub fn accept_clients(&mut self) {
        loop {
            match self.listener.accept() {
                Ok((sock, _)) => {
                    let pid = jw_sys::peer_cred(sock.as_raw_fd()).map_or(0, |c| c.0);
                    let conn = match Conn::new(sock) {
                        Ok(c) => c,
                        Err(e) => {
                            warn!("istemci soketi hazırlanamadı: {e}");
                            continue;
                        }
                    };
                    let id = self.new_id();
                    if let Err(e) = self.ep.add(conn.as_raw_fd(), tok::CLIENT | id as u64, true, false) {
                        warn!("istemci epoll'a eklenemedi: {e}");
                        continue;
                    }
                    debug!("istemci {id} bağlandı (pid {pid})");
                    let mut cl = Client {
                        conn,
                        objs: HashMap::new(),
                        free_ids: Vec::new(),
                        next_id: SERVER_ID,
                        pid,
                        dead: false,
                        want_write: false,
                        seat: ClientSeat::default(),
                        outputs: Vec::new(),
                        wm_base: Vec::new(),
                        ping: None,
                    };
                    cl.objs.insert(1, Object { iface: &proto::wl_display::INTERFACE, ver: 1, data: Obj::Display });
                    self.clients.insert(id, cl);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return,
                Err(e) => {
                    // EMFILE: seviye tetiklemeli epoll dönüp durur; dinlemeyi kısa süre bırak.
                    warn!("bağlantı kabul edilemedi: {e}");
                    let _ = self.ep.remove(self.listener.as_raw_fd());
                    self.arm(Tm::Listen, 1000);
                    return;
                }
            }
        }
    }

    pub fn client_readable(&mut self, c: Cid) {
        let Some(cl) = self.clients.get_mut(&c) else { return };
        match cl.conn.read() {
            Ok(true) => self.process(c),
            Ok(false) => cl.dead = true,
            Err(e) => {
                debug!("istemci {c} okunamadı: {e}");
                cl.dead = true;
            }
        }
    }

    fn process(&mut self, c: Cid) {
        loop {
            let Some(cl) = self.clients.get_mut(&c).filter(|x| !x.dead) else { return };
            let (id, op) = match cl.conn.next_header() {
                Ok(Some(h)) => h,
                Ok(None) => return,
                Err(e) => return self.wire_error(c, &e.to_string()),
            };
            let Some(o) = cl.objs.get(&id).cloned() else {
                return self.perr(c, 1, proto::wl_display::error::INVALID_OBJECT, &format!("geçersiz nesne {id}"));
            };
            let Some(msg) = o.iface.requests.get(op as usize).filter(|m| m.since <= o.ver) else {
                let m = format!("geçersiz istek {op}, {}@{id}", o.iface.name);
                return self.perr(c, id, proto::wl_display::error::INVALID_METHOD, &m);
            };
            let args = match cl.conn.take(msg) {
                Ok(a) => a,
                Err(e) => return self.wire_error(c, &format!("{}.{}: {e}", o.iface.name, msg.name)),
            };
            for (k, a) in msg.args.iter().zip(&args) {
                let ok = match (k, a) {
                    (ArgKind::Object { iface, .. }, Arg::Object(i)) if *i != 0 => {
                        cl.objs.get(i).is_some_and(|t| iface.is_none_or(|f| f == t.iface))
                    }
                    (_, Arg::NewId(i) | Arg::NewIdDyn { id: i, .. }) => {
                        *i != 0 && *i < SERVER_ID && !cl.objs.contains_key(i) && cl.objs.len() < MAX_OBJECTS
                    }
                    _ => true,
                };
                if !ok {
                    let m = format!("{}.{}: geçersiz nesne argümanı {a:?}", o.iface.name, msg.name);
                    return self.perr(c, 1, proto::wl_display::error::INVALID_OBJECT, &m);
                }
            }
            self.dispatch(c, id, op, &o, args);
            if msg.destructor {
                self.del_obj(c, id);
            }
        }
    }

    fn wire_error(&mut self, c: Cid, m: &str) {
        self.perr(c, 1, proto::wl_display::error::INVALID_METHOD, m);
    }

    fn dispatch(&mut self, c: Cid, id: u32, op: u16, o: &Object, args: Vec<Arg>) {
        if let (Obj::Registry, Some(Arg::Uint(_))) = (&o.data, args.first()) {
            return self.bind(c, id, args);
        }
        let mut a = Args(args.into_iter());
        let a = &mut a;
        match o.data.clone() {
            Obj::Display => self.display_req(c, op, a),
            Obj::Registry | Obj::Inert => {
                // İşlevsiz nesneden türetilen nesneler de işlevsizdir; kimlikleri yine de yer kaplar.
                let kinds = o.iface.requests[op as usize].args;
                for (k, v) in kinds.iter().zip(a.0.by_ref()) {
                    if let (ArgKind::NewId { iface: Some(i) }, Arg::NewId(n)) = (k, v) {
                        self.new_obj(c, n, i, o.ver.min(i.version), Obj::Inert);
                    }
                }
            }
            Obj::Global(g) => self.global_req(c, id, op, o, g, a),
            Obj::Surface(s) => self.surface_req(c, id, op, s, a),
            Obj::Region(r) => self.region_req(op, &r, a),
            Obj::Subsurface(s) => self.subsurface_req(c, id, op, s, a),
            Obj::Viewport(s) => self.viewport_req(c, id, op, s, a),
            Obj::Pool(p) => self.pool_req(c, id, op, &p, a),
            Obj::DmaParams(p) => self.params_req(c, id, op, &p, a),
            Obj::Seat => self.seat_req(c, op, o.ver, a),
            Obj::Pointer => self.pointer_req(c, op, a),
            Obj::CursorShape(p) => self.cursor_shape_req(c, id, op, p, a),
            Obj::Constraint(k) => self.constraint_req(c, op, k, o.iface, a),
            Obj::Positioner(p) => self.positioner_req(c, id, op, &p, a),
            Obj::XdgSurface(s) => self.xdg_surface_req(c, id, op, o.ver, s, a),
            Obj::Toplevel(w) => self.toplevel_req(c, id, op, w, a),
            Obj::Popup(p) => self.popup_req(c, id, op, p, a),
            Obj::Decoration(w) => self.decoration_req(c, id, op, w, a),
            Obj::KdeDecoration => self.kde_decoration_req(c, id, op),
            Obj::Layer(l) => self.layer_req(c, id, op, l, a),
            Obj::Lock(l) => self.lock_req(c, id, op, l, a),
            Obj::LockSurface(l) => self.lock_surface_req(c, id, op, l, a),
            Obj::Token(t) => self.token_req(c, id, op, &t, a),
            Obj::ForeignManager => self.foreign_manager_stop(c, id),
            Obj::Foreign(w) => self.foreign_req(c, op, w, a),
            Obj::Screencopy(f) => self.screencopy_frame_req(c, id, op, f, a),
            Obj::Source(s) => self.source_req(c, id, op, s, a),
            Obj::DataDevice => self.data_device_req(c, id, op, o.iface, a),
            Obj::Offer(f) => self.offer_req(c, id, op, f, a),
            // Tek istekleri yıkıcı olanlar: işi `destroyed` yapar.
            Obj::Fractional(_)
            | Obj::Buffer(_)
            | Obj::Keyboard
            | Obj::Relative
            | Obj::Gesture
            | Obj::Inhibitor(_)
            | Obj::IdleInhibitor(_)
            | Obj::IdleNotification(_)
            | Obj::Output(_)
            | Obj::XdgOutput(_) => {}
        }
    }

    fn display_req(&mut self, c: Cid, op: u16, a: &mut Args) {
        let id = a.uint();
        if op == proto::wl_display::req::SYNC {
            self.new_obj(c, id, &proto::wl_callback::INTERFACE, 1, Obj::Inert);
            let s = self.serial;
            self.ev(c, id, proto::wl_callback::ev::DONE, &[Arg::Uint(s)]);
            self.del_obj(c, id);
        } else {
            self.new_obj(c, id, &proto::wl_registry::INTERFACE, 1, Obj::Registry);
            let list: Vec<_> = self.globals.iter().filter(|g| !g.gone).map(|g| (g.name, g.iface.name, g.ver)).collect();
            for (name, iface, ver) in list {
                self.ev(c, id, proto::wl_registry::ev::GLOBAL, &[Arg::Uint(name), Arg::Str(Some(iface.into())), Arg::Uint(ver)]);
            }
        }
    }

    fn bind(&mut self, c: Cid, reg: u32, args: Vec<Arg>) {
        let mut it = args.into_iter();
        let (Some(Arg::Uint(name)), Some(Arg::NewIdDyn { name: iface, version, id })) = (it.next(), it.next()) else { return };
        let Some(g) = self.globals.iter().find(|g| g.name == name) else {
            return self.perr(c, reg, proto::wl_display::error::INVALID_OBJECT, &format!("bilinmeyen küresel {name}"));
        };
        if g.iface.name != iface || version == 0 || version > g.ver {
            let m = format!("geçersiz bind: {iface} v{version} ({} v{})", g.iface.name, g.ver);
            return self.perr(c, reg, proto::wl_display::error::INVALID_OBJECT, &m);
        }
        let (gi, i, gone) = (g.g, g.iface, g.gone);
        let data = match gi {
            _ if gone => Obj::Inert,
            G::Seat => Obj::Seat,
            G::Output(o) => Obj::Output(o),
            G::ForeignManager => Obj::ForeignManager,
            g => Obj::Global(g),
        };
        self.new_obj(c, id, i, version, data);
        if gone {
            return;
        }
        match gi {
            G::Shm => self.send_shm_formats(c, id),
            G::Seat => self.send_seat(c, id),
            G::Output(o) => {
                if let Some(cl) = self.clients.get_mut(&c) {
                    cl.outputs.push((id, o));
                }
                self.send_output(c, id, o);
                self.enter_bound_output(c, id, o);
            }
            G::WmBase => {
                if let Some(cl) = self.clients.get_mut(&c) {
                    cl.wm_base.push(id);
                }
            }
            G::KdeDecorationManager => {
                use proto::org_kde_kwin_server_decoration_manager::{ev, mode};
                self.ev(c, id, ev::DEFAULT_MODE, &[Arg::Uint(mode::SERVER)]);
            }
            G::Dmabuf => self.send_dmabuf_formats(c, id, version),
            G::Presentation => self.ev(c, id, proto::wp_presentation::ev::CLOCK_ID, &[Arg::Uint(1)]),
            G::ForeignManager => self.foreign_manager_bound(c, id),
            _ => {}
        }
    }

    fn global_req(&mut self, c: Cid, id: u32, op: u16, o: &Object, g: G, a: &mut Args) {
        match g {
            G::Compositor => self.compositor_req(c, op, o.ver, a),
            G::Subcompositor => self.subcompositor_req(c, id, op, a),
            G::Shm => self.shm_req(c, id, op, o.ver, a),
            G::DataManager | G::PrimaryManager | G::ExtDataControl | G::WlrDataControl => {
                self.data_manager_req(c, op, o, a)
            }
            G::WmBase => self.wm_base_req(c, id, op, o.ver, a),
            G::DecorationManager => self.decoration_manager_req(c, id, op, a),
            G::KdeDecorationManager => self.kde_decoration_manager_req(c, op, a),
            G::XdgOutputManager => self.xdg_output_req(c, op, o.ver, a),
            G::Viewporter => self.viewporter_req(c, id, op, a),
            G::FractionalManager => self.fractional_req(c, id, op, a),
            G::SinglePixel => self.single_pixel_req(c, op, a),
            G::Dmabuf => self.dmabuf_req(c, op, o.ver, a),
            G::Presentation => self.presentation_req(c, op, o.ver, a),
            G::CursorShapeManager => self.cursor_shape_manager_req(c, op, o.ver, a),
            G::LayerShell => self.layer_shell_req(c, id, op, o.ver, a),
            G::ScreencopyManager => self.screencopy_req(c, op, o.ver, a),
            G::Activation => self.activation_req(c, op, a),
            G::IdleInhibitManager => self.idle_inhibit_req(c, op, a),
            G::IdleNotifier => self.idle_notifier_req(c, op, o.ver, a),
            G::LockManager => self.lock_manager_req(c, op, a),
            G::Constraints => self.constraints_req(c, id, op, a),
            G::RelativeManager => self.relative_req(c, op, a),
            G::Gestures => self.gestures_req(c, op, o.ver, a),
            G::ShortcutsInhibit => self.shortcuts_inhibit_req(c, id, op, a),
            G::Fixes => {
                if op == proto::wl_fixes::req::DESTROY_REGISTRY {
                    let r = a.uint();
                    self.del_obj(c, r);
                }
            }
            G::Seat | G::Output(_) | G::ForeignManager => {}
        }
    }

    // ---- nesneler ----

    pub fn new_obj(&mut self, c: Cid, id: u32, iface: &'static Interface, ver: u32, data: Obj) {
        if let Some(cl) = self.clients.get_mut(&c) {
            cl.objs.insert(id, Object { iface, ver, data });
        }
    }

    /// Sunucunun açtığı nesne (teklif, pencere tutamacı). 0 = istemci yok.
    pub fn server_obj(&mut self, c: Cid, iface: &'static Interface, ver: u32, data: Obj) -> u32 {
        let Some(cl) = self.clients.get_mut(&c) else { return 0 };
        let id = cl.free_ids.pop().unwrap_or_else(|| {
            cl.next_id += 1;
            cl.next_id - 1
        });
        cl.objs.insert(id, Object { iface, ver, data });
        id
    }

    pub fn obj(&self, c: Cid, id: u32) -> Option<&Object> {
        self.clients.get(&c)?.objs.get(&id)
    }

    pub fn surf_arg(&self, c: Cid, id: u32) -> Option<Sid> {
        match self.obj(c, id)?.data {
            Obj::Surface(s) => Some(s),
            _ => None,
        }
    }

    pub fn region_arg(&self, c: Cid, id: u32) -> Option<Region> {
        match &self.obj(c, id)?.data {
            Obj::Region(r) => Some(r.borrow().clone()),
            _ => None,
        }
    }

    /// Nesneyi siler, bağlı işi bırakır ve kimliği istemciye geri verir.
    pub fn del_obj(&mut self, c: Cid, id: u32) {
        let Some(cl) = self.clients.get_mut(&c) else { return };
        let Some(o) = cl.objs.remove(&id) else { return };
        if id >= SERVER_ID {
            cl.free_ids.push(id);
        } else {
            let m = &proto::wl_display::INTERFACE.events[proto::wl_display::ev::DELETE_ID as usize];
            cl.conn.send(1, proto::wl_display::ev::DELETE_ID, m, &[Arg::Uint(id)]);
        }
        self.destroyed(c, id, o.data);
    }

    /// Nesnenin yok olmasının sonuçları. İstemci kopunca da aynı yol işler; yinelenmeye dayanıklıdır.
    fn destroyed(&mut self, c: Cid, id: u32, data: Obj) {
        match data {
            Obj::Surface(s) => self.surface_gone(s),
            Obj::Subsurface(s) => self.subsurface_gone(s),
            Obj::Viewport(s) => self.viewport_gone(s),
            Obj::Fractional(s) => {
                if let Some(s) = self.surfs.get_mut(&s) {
                    s.frac_obj = 0;
                }
            }
            Obj::Buffer(b) => self.buffer_gone(b),
            Obj::Pointer | Obj::Keyboard | Obj::Relative | Obj::Gesture | Obj::DataDevice => self.seat_obj_gone(c, id),
            Obj::Constraint(k) => self.constraint_gone(k),
            Obj::Inhibitor(s) => {
                self.inhibitors.retain(|i| i.surf != s);
            }
            Obj::IdleInhibitor(s) => {
                if let Some(i) = self.idle_inhibitors.iter().position(|x| *x == (c, id, s)) {
                    self.idle_inhibitors.remove(i);
                }
                self.idle_changed();
            }
            Obj::IdleNotification(n) => {
                self.idle.retain(|i| i.id != n);
                self.disarm(Tm::Idle(n));
            }
            Obj::Output(_) => {
                if let Some(cl) = self.clients.get_mut(&c) {
                    cl.outputs.retain(|(o, _)| *o != id);
                }
            }
            Obj::XdgSurface(s) => self.xdg_surface_gone(s),
            Obj::Toplevel(w) => self.toplevel_gone(w),
            Obj::Popup(p) => self.popup_gone(p),
            Obj::Decoration(w) => {
                if let Some(w) = self.wins.get_mut(&w) {
                    w.deco = 0;
                }
            }
            Obj::Layer(l) => self.layer_gone(l),
            Obj::Lock(l) => self.lock_gone(l),
            Obj::LockSurface(l) => self.lock_surface_gone(l),
            Obj::Foreign(w) => {
                if let Some(w) = self.wins.get_mut(&w) {
                    w.foreign.retain(|h| *h != (c, id));
                }
            }
            Obj::Screencopy(f) => self.copies.retain(|x| x.id != f),
            Obj::Source(s) => self.source_gone(s),
            Obj::Offer(o) => self.offer_gone(o),
            Obj::Global(G::WmBase) => {
                if let Some(cl) = self.clients.get_mut(&c) {
                    cl.wm_base.retain(|x| *x != id);
                }
            }
            _ => {}
        }
    }

    // ---- gönderme ----

    /// Olay gönderir. Nesne artık yoksa, istemcinin sürümü eskiyse ya da gösterilen bir nesne ölmüşse
    /// sessizce atlar: yaşam döngüsü yarışları istemciyi düşürmesin.
    pub fn ev(&mut self, c: Cid, id: u32, op: u16, args: &[Arg]) {
        let Some(cl) = self.clients.get_mut(&c) else { return };
        if cl.dead {
            return;
        }
        let Some(o) = cl.objs.get(&id) else { return };
        let m = &o.iface.events[op as usize];
        if m.since > o.ver || args.iter().any(|a| matches!(a, Arg::Object(i) if *i != 0 && !cl.objs.contains_key(i))) {
            return;
        }
        cl.conn.send(id, op, m, args);
    }

    /// Protokol hatası: yalnızca bu istemci kapanır.
    pub fn perr(&mut self, c: Cid, obj: u32, code: u32, msg: &str) {
        let Some(cl) = self.clients.get_mut(&c).filter(|x| !x.dead) else { return };
        let m = &proto::wl_display::INTERFACE.events[proto::wl_display::ev::ERROR as usize];
        cl.conn.send(1, proto::wl_display::ev::ERROR, m, &[Arg::Object(obj), Arg::Uint(code), Arg::Str(Some(msg.into()))]);
        let _ = cl.conn.flush();
        cl.dead = true;
        info!("istemci {c} (pid {}) protokol hatası: nesne {obj}, kod {code}: {msg}", cl.pid);
    }

    /// Tamponları boşaltır, ölüleri toplar; ölen olduysa `true`. Her döngü sonunda çağrılır.
    pub fn flush_clients(&mut self) -> bool {
        let (mut again, mut dropped) = (true, false);
        while again {
            again = false;
            let mut dead = Vec::new();
            for (id, cl) in &mut self.clients {
                if !cl.dead && cl.conn.pending_out() > 0 {
                    match cl.conn.flush() {
                        Ok(done) => {
                            if cl.conn.pending_out() > MAX_PENDING_OUT {
                                warn!("istemci {id} (pid {}) olayları okumuyor, koparılıyor", cl.pid);
                                cl.dead = true;
                            } else if cl.want_write == done {
                                cl.want_write = !done;
                                let _ = self.ep.modify(cl.conn.as_raw_fd(), tok::CLIENT | *id as u64, true, !done);
                            }
                        }
                        Err(_) => cl.dead = true,
                    }
                }
                if cl.dead {
                    dead.push(*id);
                }
            }
            for c in dead {
                self.drop_client(c);
                (again, dropped) = (true, true);
            }
        }
        dropped
    }

    pub fn drop_client(&mut self, c: Cid) {
        let Some(mut cl) = self.clients.remove(&c) else { return };
        debug!("istemci {c} ayrıldı (pid {})", cl.pid);
        let _ = self.ep.remove(cl.conn.as_raw_fd());
        // Roller yüzeylerden, yüzeyler tamponlardan önce gitsin.
        let rank = |o: &Obj| match o {
            Obj::Surface(_) => 2,
            Obj::Buffer(_) => 3,
            Obj::XdgSurface(_) => 1,
            _ => 0,
        };
        let mut objs: Vec<_> = cl.objs.drain().collect();
        objs.sort_by_key(|(i, o)| (rank(&o.data), std::cmp::Reverse(*i)));
        for (id, o) in objs {
            self.destroyed(c, id, o.data);
        }
        if self.ptr.focus.is_some_and(|(s, _)| !self.surfs.contains_key(&s)) {
            self.ptr.focus = None;
        }
    }
}

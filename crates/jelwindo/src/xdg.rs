//! xdg-shell (toplevel, popup, positioner), xdg-decoration ve xdg-activation.

use crate::state::*;
use crate::wm::Conf;
use crate::{debug, info};
use jw_ipc::IpcEvent;
use jw_wire::{Arg, proto};
use std::cell::RefCell;
use std::io::Read;
use std::rc::Rc;

/// Bir istemcinin pencere, popup, katman, boşta bildirimi ve boşta engeli sayılarının her biri için sınır.
const MAX_ROLES: usize = 1024;

/// wl_surface'e bağlı xdg_surface durumu.
#[derive(Default)]
pub struct XdgSurf {
    pub obj: u32,
    /// xdg_toplevel ya da xdg_popup nesnesi; 0 = rol yok.
    pub role_obj: u32,
    /// Gönderilmiş, henüz onaylanmamış seri numaraları.
    pub sent: Vec<u32>,
    pub acked: Option<u32>,
    pend_geo: Option<Rect>,
    pub geo: Option<Rect>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Positioner {
    pub size: (i32, i32),
    pub anchor_rect: Rect,
    has_anchor: bool,
    anchor: u32,
    gravity: u32,
    adjust: u32,
    offset: (i32, i32),
    pub reactive: bool,
}

pub struct Popup {
    pub client: Cid,
    pub obj: u32,
    pub surf: Sid,
    /// Katman popup'ında `get_popup` ile gelir.
    pub parent: Option<Sid>,
    pub pos: Positioner,
    /// Üst yüzeyin pencere geometrisine göre.
    pub rect: Rect,
    pub mapped: bool,
    pub grab: bool,
    initial: bool,
    dismissed: bool,
}

#[derive(Default)]
pub struct Token {
    serial: Option<u32>,
    surface: Option<Sid>,
    app_id: String,
    used: bool,
}

/// (yatay, düşey) yön: -1 sol/üst, 0 orta, 1 sağ/alt. anchor ve gravity aynı numaraları kullanır.
fn side(v: u32) -> (i32, i32) {
    use proto::xdg_positioner::anchor::*;
    match v {
        TOP => (0, -1),
        BOTTOM => (0, 1),
        LEFT => (-1, 0),
        RIGHT => (1, 0),
        TOP_LEFT => (-1, -1),
        BOTTOM_LEFT => (-1, 1),
        TOP_RIGHT => (1, -1),
        BOTTOM_RIGHT => (1, 1),
        _ => (0, 0),
    }
}

struct Adjust {
    slide: bool,
    flip: bool,
    resize: bool,
}

/// Tek eksende yerleştirme; dönen: (konum, boy).
fn place(rect: (i32, i32), anchor: i32, gravity: i32, off: i32, size: i32, area: (i32, i32), adj: Adjust) -> (i32, i32) {
    let at = |a: i32, g: i32, off: i32| {
        let p = rect.0 + rect.1 * (a + 1) / 2 + off;
        p - size * (1 - g) / 2
    };
    let (lo, hi) = (area.0, area.0 + area.1);
    let fits = |p: i32| p >= lo && p + size <= hi;
    let mut p = at(anchor, gravity, off);
    if fits(p) {
        return (p, size);
    }
    if adj.flip {
        let q = at(-anchor, -gravity, -off);
        if fits(q) {
            return (q, size);
        }
    }
    if adj.slide {
        p = p.min(hi - size).max(lo);
        if fits(p) {
            return (p, size);
        }
    }
    if adj.resize {
        let (a, b) = (p.max(lo), (p + size).min(hi));
        if b > a {
            return (a, b - a);
        }
    }
    (p, size)
}

impl Positioner {
    /// `area`: popup'ın içinde kalması istenen alan, üst yüzeyin geometrisine göre.
    pub fn solve(&self, area: Rect) -> Rect {
        use proto::xdg_positioner::constraint_adjustment::*;
        let (a, g, r) = (side(self.anchor), side(self.gravity), self.anchor_rect);
        let has = |b: u32| self.adjust & b != 0;
        let ax = Adjust { slide: has(SLIDE_X), flip: has(FLIP_X), resize: has(RESIZE_X) };
        let ay = Adjust { slide: has(SLIDE_Y), flip: has(FLIP_Y), resize: has(RESIZE_Y) };
        let (x, w) = place((r.x, r.w), a.0, g.0, self.offset.0, self.size.0, (area.x, area.w), ax);
        let (y, h) = place((r.y, r.h), a.1, g.1, self.offset.1, self.size.1, (area.y, area.h), ay);
        Rect::new(x, y, w, h)
    }
}

/// İstemci metinleri başkalarına aktarılır; aşırı uzun olanlar kesilir (karakter sınırında).
pub fn clip_text(s: String) -> String {
    const MAX: usize = 1024;
    if s.len() <= MAX {
        return s;
    }
    let mut n = MAX;
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    s[..n].to_string()
}

const SANE: std::ops::RangeInclusive<i32> = -(1 << 20)..=(1 << 20);

impl Server {
    pub fn wm_base_req(&mut self, c: Cid, id: u32, op: u16, ver: u32, a: &mut Args) {
        use proto::xdg_wm_base::{error, req};
        match op {
            req::CREATE_POSITIONER => {
                let p = Obj::Positioner(Rc::default());
                self.new_obj(c, a.uint(), &proto::xdg_positioner::INTERFACE, ver, p);
            }
            req::GET_XDG_SURFACE => {
                let (n, s) = (a.uint(), a.uint());
                let Some(sid) = self.surf_arg(c, s) else { return };
                let Some(s) = self.surfs.get_mut(&sid) else { return };
                if s.xdg.is_some() || !matches!(s.role, Role::None | Role::Toplevel(_) | Role::Popup(_)) {
                    return self.perr(c, id, error::ROLE, "yüzeyin zaten rolü var");
                }
                if s.buf.is_some() || s.pend.buffer.flatten().is_some() {
                    return self.perr(c, id, error::INVALID_SURFACE_STATE, "yüzeyde zaten tampon var");
                }
                s.xdg = Some(XdgSurf { obj: n, ..XdgSurf::default() });
                self.new_obj(c, n, &proto::xdg_surface::INTERFACE, ver, Obj::XdgSurface(sid));
            }
            req::PONG => {
                let s = a.uint();
                if let Some(cl) = self.clients.get_mut(&c)
                    && cl.ping == Some(s)
                {
                    cl.ping = None;
                }
            }
            _ => {}
        }
    }

    /// Pencere odaklanınca istemcinin yaşadığını yoklar; yanıt gelmezse yalnızca günlüğe yazılır.
    pub fn ping(&mut self, c: Cid) {
        let s = self.next_serial();
        let Some(cl) = self.clients.get_mut(&c).filter(|c| c.ping.is_none()) else { return };
        let Some(&b) = cl.wm_base.first() else { return };
        cl.ping = Some(s);
        self.ev(c, b, proto::xdg_wm_base::ev::PING, &[Arg::Uint(s)]);
        self.arm(Tm::Ping, 10_000);
    }

    pub fn ping_timeout(&mut self) {
        for (id, cl) in self.clients.iter_mut().filter(|(_, c)| c.ping.is_some()) {
            crate::warn!("istemci {id} (pid {}) 10 sn'dir yanıt vermiyor", cl.pid);
            cl.ping = None;
        }
    }

    pub fn positioner_req(&mut self, c: Cid, id: u32, op: u16, p: &Rc<RefCell<Positioner>>, a: &mut Args) {
        use proto::xdg_positioner::{error, req};
        let mut p = p.borrow_mut();
        let bad = match op {
            req::SET_SIZE => {
                p.size = (a.int(), a.int());
                p.size.0 <= 0 || p.size.1 <= 0 || !SANE.contains(&p.size.0) || !SANE.contains(&p.size.1)
            }
            req::SET_ANCHOR_RECT => {
                let r = Rect::new(a.int(), a.int(), a.int(), a.int());
                p.anchor_rect = r;
                p.has_anchor = true;
                [r.x, r.y, r.w, r.h].iter().any(|v| !SANE.contains(v)) || r.w < 0 || r.h < 0
            }
            req::SET_ANCHOR => {
                p.anchor = a.uint();
                p.anchor > 8
            }
            req::SET_GRAVITY => {
                p.gravity = a.uint();
                p.gravity > 8
            }
            req::SET_CONSTRAINT_ADJUSTMENT => {
                p.adjust = a.uint();
                false
            }
            req::SET_OFFSET => {
                p.offset = (a.int(), a.int());
                !SANE.contains(&p.offset.0) || !SANE.contains(&p.offset.1)
            }
            req::SET_REACTIVE => {
                p.reactive = true;
                false
            }
            // Üst yüzeyin gelecekteki boyutu: yerleşim o anki geometriyle yapıldığından kullanılmaz.
            _ => false,
        };
        if bad {
            *p = Positioner::default();
            drop(p);
            self.perr(c, id, error::INVALID_INPUT, "geçersiz positioner değeri");
        }
    }

    pub fn xdg_surface_req(&mut self, c: Cid, id: u32, op: u16, ver: u32, sid: Sid, a: &mut Args) {
        use proto::xdg_surface::{error, req};
        let has_role = self.surfs.get(&sid).and_then(|s| s.xdg.as_ref()).is_some_and(|x| x.role_obj != 0);
        match op {
            req::GET_TOPLEVEL => {
                let n = a.uint();
                if !self.role_room(c, self.wins.values().filter(|w| w.client == c).count()) {
                    return;
                }
                let wid = self.new_id() as Wid;
                if has_role || !self.set_role(sid, Role::Toplevel(wid)) {
                    return self.perr(c, id, error::ALREADY_CONSTRUCTED, "xdg_surface'in rolü var");
                }
                if let Some(x) = self.surfs.get_mut(&sid).and_then(|s| s.xdg.as_mut()) {
                    x.role_obj = n;
                }
                self.wins.insert(wid, Win::new(wid, c, sid, n, id));
                self.new_obj(c, n, &proto::xdg_toplevel::INTERFACE, ver, Obj::Toplevel(wid));
                use proto::xdg_toplevel::wm_capabilities::*;
                let caps = [MAXIMIZE, FULLSCREEN].iter().flat_map(|v| v.to_ne_bytes()).collect();
                self.ev(c, n, proto::xdg_toplevel::ev::WM_CAPABILITIES, &[Arg::Array(caps)]);
            }
            req::GET_POPUP => {
                let (n, parent, pos) = (a.uint(), a.uint(), a.uint());
                if !self.role_room(c, self.popups.values().filter(|p| p.client == c).count()) {
                    return;
                }
                let parent = match self.obj(c, parent).map(|o| &o.data) {
                    Some(Obj::XdgSurface(p)) => Some(*p),
                    _ => None,
                };
                let Some(Obj::Positioner(pos)) = self.obj(c, pos).map(|o| o.data.clone()) else { return };
                let pos = pos.borrow().clone();
                if pos.size.0 <= 0 || !pos.has_anchor {
                    let base = self.clients.get(&c).and_then(|c| c.wm_base.first().copied()).unwrap_or(1);
                    return self.perr(c, base, proto::xdg_wm_base::error::INVALID_POSITIONER, "eksik positioner");
                }
                let pid = self.new_id();
                if has_role || !self.set_role(sid, Role::Popup(pid)) {
                    return self.perr(c, id, error::ALREADY_CONSTRUCTED, "xdg_surface'in rolü var");
                }
                if let Some(x) = self.surfs.get_mut(&sid).and_then(|s| s.xdg.as_mut()) {
                    x.role_obj = n;
                }
                let p = Popup {
                    client: c,
                    obj: n,
                    surf: sid,
                    parent,
                    pos,
                    rect: Rect::default(),
                    mapped: false,
                    grab: false,
                    initial: false,
                    dismissed: false,
                };
                self.popups.insert(pid, p);
                self.new_obj(c, n, &proto::xdg_popup::INTERFACE, ver, Obj::Popup(pid));
            }
            req::SET_WINDOW_GEOMETRY => {
                let r = Rect::new(a.int(), a.int(), a.int(), a.int());
                if !has_role {
                    return self.perr(c, id, error::NOT_CONSTRUCTED, "xdg_surface'in rolü yok");
                }
                if r.w <= 0 || r.h <= 0 {
                    return self.perr(c, id, error::INVALID_SIZE, "geçersiz pencere geometrisi");
                }
                if [r.x, r.y, r.w, r.h].iter().all(|v| SANE.contains(v))
                    && let Some(x) = self.surfs.get_mut(&sid).and_then(|s| s.xdg.as_mut())
                {
                    x.pend_geo = Some(r);
                }
            }
            req::ACK_CONFIGURE => {
                let s = a.uint();
                if !has_role {
                    return self.perr(c, id, error::NOT_CONSTRUCTED, "xdg_surface'in rolü yok");
                }
                let Some(x) = self.surfs.get_mut(&sid).and_then(|s| s.xdg.as_mut()) else { return };
                match x.sent.iter().position(|v| *v == s) {
                    Some(i) => {
                        x.sent.drain(..=i);
                        x.acked = Some(s);
                    }
                    None => self.perr(c, id, error::INVALID_SERIAL, &format!("bilinmeyen configure {s}")),
                }
            }
            _ => {}
        }
    }

    /// Rol olayından sonra gelen `xdg_surface.configure`.
    pub fn send_xdg_configure(&mut self, sid: Sid) -> u32 {
        let serial = self.next_serial();
        let Some((c, x)) = self.surfs.get_mut(&sid).and_then(|s| Some((s.client, s.xdg.as_mut()?))) else { return serial };
        x.sent.push(serial);
        let obj = x.obj;
        self.ev(c, obj, proto::xdg_surface::ev::CONFIGURE, &[Arg::Uint(serial)]);
        serial
    }

    /// Commit uygulanmadan önce rol kuralları. `false` = istemci koparıldı.
    pub fn pre_commit(&mut self, c: Cid, sid: Sid, p: &crate::compositor::Pending) -> bool {
        let Some(s) = self.surfs.get(&sid) else { return false };
        let attaching = matches!(p.buffer, Some(Some(_)));
        match s.role {
            Role::Toplevel(_) | Role::Popup(_) if attaching => {
                if let Some(x) = &s.xdg
                    && x.acked.is_none()
                {
                    let o = x.obj;
                    self.perr(c, o, proto::xdg_surface::error::UNCONFIGURED_BUFFER, "configure onaylanmadan tampon verildi");
                    return false;
                }
                true
            }
            Role::Layer(l) if attaching => self.layer_pre_commit(c, l),
            Role::Lock(l) => self.lock_pre_commit(c, l, p.buffer.is_some() && !attaching, attaching),
            _ => true,
        }
    }

    pub fn role_commit(&mut self, c: Cid, sid: Sid) {
        let Some(s) = self.surfs.get_mut(&sid) else { return };
        if let Some(x) = &mut s.xdg
            && let Some(g) = x.pend_geo.take()
        {
            x.geo = Some(g);
        }
        let has_buf = s.buf.is_some();
        match s.role {
            Role::Toplevel(w) => self.toplevel_commit(w, has_buf),
            Role::Popup(p) => self.popup_commit(c, p, has_buf),
            Role::Layer(l) => self.layer_commit(c, l, has_buf),
            Role::Lock(l) => self.lock_commit(l, has_buf),
            _ => {}
        }
    }

    /// wl_surface yok ediliyor: rolü düşür.
    pub fn role_surface_gone(&mut self, sid: Sid) {
        match self.surfs.get(&sid).map(|s| s.role) {
            Some(Role::Toplevel(w)) => self.toplevel_gone(w),
            Some(Role::Popup(p)) => self.popup_gone(p),
            Some(Role::Layer(l)) => self.layer_gone(l),
            Some(Role::Lock(l)) => self.lock_surface_gone(l),
            _ => {}
        }
        self.seat_surface_gone(sid);
    }

    pub fn xdg_surface_gone(&mut self, sid: Sid) {
        match self.surfs.get(&sid).map(|s| s.role) {
            Some(Role::Toplevel(w)) => self.toplevel_gone(w),
            Some(Role::Popup(p)) => self.popup_gone(p),
            _ => {}
        }
        if let Some(s) = self.surfs.get_mut(&sid) {
            s.xdg = None;
        }
    }

    /// Pencere geometrisi: istemci vermediyse yüzeyin tamamı.
    pub fn geometry(&self, sid: Sid) -> Rect {
        let Some(s) = self.surfs.get(&sid) else { return Rect::default() };
        s.xdg.as_ref().and_then(|x| x.geo).unwrap_or(Rect::new(0, 0, s.size.0, s.size.1))
    }

    // ---- toplevel ----

    fn toplevel_commit(&mut self, wid: Wid, has_buf: bool) {
        let Some(w) = self.wins.get_mut(&wid) else { return };
        w.min = w.pend_min;
        w.max = w.pend_max;
        let sid = w.surf;
        match (w.mapped, has_buf) {
            (false, false) => {
                if !w.initial {
                    w.initial = true;
                    self.initial_configure(wid);
                }
            }
            (false, true) => self.map_window(wid),
            (true, false) => {
                self.unmap_window(wid);
                if let Some(w) = self.wins.get_mut(&wid) {
                    w.initial = false;
                    w.sent = None;
                }
                if let Some(x) = self.surfs.get_mut(&sid).and_then(|s| s.xdg.as_mut()) {
                    x.sent.clear();
                    x.acked = None;
                    x.geo = None;
                }
            }
            (true, true) => {
                w.committed = self.surfs.get(&sid).and_then(|s| s.xdg.as_ref()).and_then(|x| x.acked).unwrap_or(0);
                self.window_committed(wid);
            }
        }
    }

    /// Durum değiştiyse configure gönderir; dönen seri, istemcinin onaylaması beklenen numaradır.
    pub fn send_conf(&mut self, wid: Wid, conf: Conf, force: bool) -> Option<u32> {
        let w = self.wins.get_mut(&wid)?;
        if !w.initial || (w.sent.as_ref() == Some(&conf) && !force) {
            return None;
        }
        w.sent = Some(conf.clone());
        let (c, obj, sid, deco) = (w.client, w.obj, w.surf, w.deco);
        let ver = self.obj(c, obj).map_or(1, |o| o.ver);
        use proto::xdg_toplevel::{ev, state::*};
        let mut st = Vec::new();
        let mut add = |on: bool, s: u32, since: u32| {
            if on && ver >= since {
                st.extend_from_slice(&s.to_ne_bytes());
            }
        };
        add(conf.active, ACTIVATED, 1);
        add(conf.fullscreen, FULLSCREEN, 1);
        add(conf.maximized, MAXIMIZED, 1);
        add(conf.resizing, RESIZING, 1);
        for s in [TILED_LEFT, TILED_RIGHT, TILED_TOP, TILED_BOTTOM] {
            add(conf.tiled, s, 2);
        }
        add(conf.suspended, SUSPENDED, 6);
        self.ev(c, obj, ev::CONFIGURE_BOUNDS, &[Arg::Int(conf.bounds.0), Arg::Int(conf.bounds.1)]);
        if deco != 0 {
            let m = proto::zxdg_toplevel_decoration_v1::mode::SERVER_SIDE;
            self.ev(c, deco, proto::zxdg_toplevel_decoration_v1::ev::CONFIGURE, &[Arg::Uint(m)]);
        }
        self.ev(c, obj, ev::CONFIGURE, &[Arg::Int(conf.w), Arg::Int(conf.h), Arg::Array(st)]);
        Some(self.send_xdg_configure(sid))
    }

    pub fn toplevel_req(&mut self, c: Cid, id: u32, op: u16, wid: Wid, a: &mut Args) {
        use proto::xdg_toplevel::{error, req};
        let Some(w) = self.wins.get_mut(&wid) else { return };
        match op {
            req::SET_PARENT => {
                let p = a.uint();
                let p = match self.obj(c, p).map(|o| &o.data) {
                    Some(Obj::Toplevel(p)) => Some(*p),
                    _ => None,
                };
                // Döngü, üst zincirini yürüyen her yeri sonsuza sokardı.
                let mut cur = p;
                for _ in 0..64 {
                    if cur == Some(wid) {
                        return self.perr(c, id, error::INVALID_PARENT, "pencere kendi üstü olamaz");
                    }
                    cur = cur.and_then(|x| self.wins.get(&x)).and_then(|w| w.parent);
                }
                if let Some(w) = self.wins.get_mut(&wid) {
                    w.parent = p;
                }
            }
            req::SET_TITLE => {
                let t = clip_text(a.str().unwrap_or_default());
                if w.title != t {
                    w.title = t;
                    self.title_changed(wid);
                }
            }
            req::SET_APP_ID => {
                let t = clip_text(a.str().unwrap_or_default());
                if w.app_id != t {
                    w.app_id = t;
                    self.title_changed(wid);
                }
            }
            req::MOVE => {
                let (_, s) = (a.uint(), a.uint());
                if self.valid_grab(c, s) {
                    self.start_move(wid);
                }
            }
            req::RESIZE => {
                let (_, s, e) = (a.uint(), a.uint(), a.uint());
                if e > 10 || e == 3 || e == 7 {
                    return self.perr(c, id, error::INVALID_RESIZE_EDGE, "geçersiz kenar");
                }
                if self.valid_grab(c, s) && e != 0 {
                    // 1 üst, 2 alt, 4 sol, 8 sağ
                    let x = (e >> 3 & 1) as i32 - (e >> 2 & 1) as i32;
                    let y = (e >> 1 & 1) as i32 - (e & 1) as i32;
                    self.start_resize(wid, (x, y));
                }
            }
            req::SET_MAX_SIZE | req::SET_MIN_SIZE => {
                let v = (a.int(), a.int());
                if v.0 < 0 || v.1 < 0 {
                    return self.perr(c, id, error::INVALID_SIZE, "negatif boyut");
                }
                if op == req::SET_MAX_SIZE { w.pend_max = v } else { w.pend_min = v }
            }
            req::SET_MAXIMIZED | req::UNSET_MAXIMIZED => {
                // Döşemede büyütme anlamsız; istemci yanıt (configure) beklediğinden yine de gönderilir.
                self.reconfigure(wid);
            }
            req::SET_FULLSCREEN | req::UNSET_FULLSCREEN => {
                let on = op == req::SET_FULLSCREEN;
                if w.mapped {
                    self.set_fullscreen(wid, if on { 2 } else { 0 });
                    self.reconfigure(wid);
                } else {
                    w.want_fullscreen = on;
                    if w.initial {
                        self.initial_configure(wid);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn toplevel_gone(&mut self, wid: Wid) {
        if self.wins.get(&wid).is_some_and(|w| w.mapped) {
            self.unmap_window(wid);
        }
        let Some(w) = self.wins.remove(&wid) else { return };
        if let Some(x) = self.surfs.get_mut(&w.surf).and_then(|s| s.xdg.as_mut()) {
            x.role_obj = 0;
            x.acked = None;
            x.sent.clear();
        }
        // Çocuklar büyük üst pencereye bağlanır.
        for k in self.wins.values_mut().filter(|k| k.parent == Some(wid)) {
            k.parent = w.parent;
        }
    }

    /// Bunların listeleri baştan sona taranır; on binlercesi oturumu saniyelerce dondurur.
    pub fn role_room(&mut self, c: Cid, have: usize) -> bool {
        if have >= MAX_ROLES {
            self.perr(c, 1, proto::wl_display::error::NO_MEMORY, "çok fazla pencere, popup, katman, boşta bildirimi ya da engeli");
        }
        have < MAX_ROLES
    }

    // ---- popup ----

    /// Popup'ın kökü: pencere ya da katman yüzeyi.
    pub fn popup_root(&self, pid: u32) -> Option<Sid> {
        let mut s = self.popups.get(&pid)?.parent?;
        for _ in 0..64 {
            match self.surfs.get(&s)?.role {
                Role::Popup(p) => s = self.popups.get(&p)?.parent?,
                _ => return Some(s),
            }
        }
        None
    }

    /// Popup'ı yerleştirir ve configure gönderir.
    fn place_popup(&mut self, pid: u32, token: Option<u32>) {
        let Some(root) = self.popup_root(pid) else { return };
        let Some(p) = self.popups.get(&pid) else { return };
        let Some(parent) = p.parent else { return };
        // Alan, üst yüzeyin geometri köşesine göre mantıksal koordinata çevrilir.
        let out = self.surfs.get(&root).and_then(|s| s.out).unwrap_or(self.focused_out);
        let area = match (self.out(out), self.surface_origin(parent)) {
            (Some(o), Some((x, y))) => {
                let base = if matches!(self.surfs.get(&root).map(|s| s.role), Some(Role::Toplevel(_))) && !self.on_fullscreen(root) {
                    o.usable
                } else {
                    o.logical()
                };
                Rect::new(base.x - x, base.y - y, base.w, base.h)
            }
            _ => return,
        };
        let r = p.pos.solve(area);
        let (c, obj, sid) = (p.client, p.obj, p.surf);
        if let Some(p) = self.popups.get_mut(&pid) {
            p.rect = r;
        }
        use proto::xdg_popup::ev;
        if let Some(t) = token {
            self.ev(c, obj, ev::REPOSITIONED, &[Arg::Uint(t)]);
        }
        self.ev(c, obj, ev::CONFIGURE, &[Arg::Int(r.x), Arg::Int(r.y), Arg::Int(r.w), Arg::Int(r.h)]);
        self.send_xdg_configure(sid);
        self.set_tree_output(sid, Some(out));
        self.schedule_all();
    }

    fn popup_commit(&mut self, c: Cid, pid: u32, has_buf: bool) {
        let Some(p) = self.popups.get_mut(&pid) else { return };
        if p.dismissed {
            return;
        }
        if !p.initial {
            if p.parent.is_none() {
                let base = self.clients.get(&c).and_then(|c| c.wm_base.first().copied()).unwrap_or(1);
                return self.perr(c, base, proto::xdg_wm_base::error::INVALID_POPUP_PARENT, "popup'ın üst yüzeyi yok");
            }
            p.initial = true;
            return self.place_popup(pid, None);
        }
        if p.mapped != has_buf {
            p.mapped = has_buf;
            if !has_buf {
                p.initial = false;
            }
            debug!("popup {pid} {}", if has_buf { "açıldı" } else { "kapandı" });
            self.dirty_pointer = true;
            self.dirty_focus = true;
            self.schedule_all();
        }
    }

    pub fn popup_req(&mut self, c: Cid, id: u32, op: u16, pid: u32, a: &mut Args) {
        use proto::xdg_popup::{error, req};
        match op {
            req::DESTROY => {
                let sid = self.popups.get(&pid).map(|p| p.surf);
                if self.popups.values().any(|p| p.parent == sid && !p.dismissed && p.obj != 0) {
                    let base = self.clients.get(&c).and_then(|c| c.wm_base.first().copied()).unwrap_or(1);
                    self.perr(c, base, proto::xdg_wm_base::error::NOT_THE_TOPMOST_POPUP, "üstünde başka popup var");
                }
            }
            req::GRAB => {
                let (_, s) = (a.uint(), a.uint());
                if self.popups.get(&pid).is_some_and(|p| p.mapped) {
                    return self.perr(c, id, error::INVALID_GRAB, "açılmış popup sonradan tutamaz");
                }
                // Eski ya da başkasına ait seri: popup açılır açılmaz kapatılır.
                if !self.recent_serial(c, s) || self.lock.is_some() {
                    return self.dismiss_popup(pid);
                }
                if let Some(&top) = self.popup_grab.last()
                    && self.popups.get(&top).map(|p| p.client) != Some(c)
                {
                    self.dismiss_popups();
                }
                if let Some(p) = self.popups.get_mut(&pid) {
                    p.grab = true;
                    self.popup_grab.push(pid);
                    self.dirty_focus = true;
                }
            }
            req::REPOSITION => {
                let (pos, token) = (a.uint(), a.uint());
                let Some(Obj::Positioner(pos)) = self.obj(c, pos).map(|o| o.data.clone()) else { return };
                if let Some(p) = self.popups.get_mut(&pid) {
                    p.pos = pos.borrow().clone();
                    self.place_popup(pid, Some(token));
                }
            }
            _ => {}
        }
    }

    pub fn dismiss_popup(&mut self, pid: u32) {
        let Some(p) = self.popups.get_mut(&pid) else { return };
        if std::mem::replace(&mut p.dismissed, true) {
            return;
        }
        p.mapped = false;
        let (c, o, sid) = (p.client, p.obj, p.surf);
        // Önce üstündekiler.
        self.dismiss_children(sid);
        self.popup_grab.retain(|x| *x != pid);
        self.ev(c, o, proto::xdg_popup::ev::POPUP_DONE, &[]);
        self.dirty_focus = true;
        self.dirty_pointer = true;
        self.schedule_all();
    }

    pub fn dismiss_children(&mut self, sid: Sid) {
        let kids: Vec<u32> =
            self.popups.iter().filter(|(_, p)| p.parent == Some(sid) && !p.dismissed).map(|(i, _)| *i).collect();
        for k in kids.into_iter().rev() {
            self.dismiss_popup(k);
        }
    }

    /// Tutan popup'ların hepsini kapatır.
    pub fn dismiss_popups(&mut self) {
        while let Some(p) = self.popup_grab.pop() {
            self.dismiss_popup(p);
        }
    }

    pub fn popup_gone(&mut self, pid: u32) {
        let Some(p) = self.popups.remove(&pid) else { return };
        self.dismiss_children(p.surf);
        self.popup_grab.retain(|x| *x != pid);
        if let Some(x) = self.surfs.get_mut(&p.surf).and_then(|s| s.xdg.as_mut()) {
            x.role_obj = 0;
            x.acked = None;
            x.sent.clear();
        }
        self.dirty_focus = true;
        self.dirty_pointer = true;
        self.schedule_all();
    }

    // ---- süsleme: yalnızca kenarlık çizilir ----

    pub fn decoration_manager_req(&mut self, c: Cid, _id: u32, op: u16, a: &mut Args) {
        if op != proto::zxdg_decoration_manager_v1::req::GET_TOPLEVEL_DECORATION {
            return;
        }
        let (n, t) = (a.uint(), a.uint());
        let Some(Obj::Toplevel(wid)) = self.obj(c, t).map(|o| o.data.clone()) else { return };
        self.new_obj(c, n, &proto::zxdg_toplevel_decoration_v1::INTERFACE, 1, Obj::Decoration(wid));
        let Some(w) = self.wins.get_mut(&wid) else { return };
        if w.deco != 0 {
            let e = proto::zxdg_toplevel_decoration_v1::error::ALREADY_CONSTRUCTED;
            return self.perr(c, n, e, "pencerenin süsleme nesnesi var");
        }
        w.deco = n;
        self.reconfigure(wid);
    }

    pub fn decoration_req(&mut self, _c: Cid, _id: u32, op: u16, wid: Wid, _a: &mut Args) {
        // Kip isteği ne olursa olsun yanıt sunucu taraflıdır; başlık çubuğu çizilmez.
        if op != proto::zxdg_toplevel_decoration_v1::req::DESTROY {
            self.reconfigure(wid);
        }
    }

    /// KDE'nin eski protokolü: GTK (ghostty dahil) yalnızca bunu bilir. Yüzeyin rolü henüz olmayabilir;
    /// yanıt hep aynı olduğundan yüzeyle bağ tutulmaz.
    pub fn kde_decoration_manager_req(&mut self, c: Cid, op: u16, a: &mut Args) {
        if op == proto::org_kde_kwin_server_decoration_manager::req::CREATE {
            let n = a.uint();
            self.new_obj(c, n, &proto::org_kde_kwin_server_decoration::INTERFACE, 1, Obj::KdeDecoration);
            use proto::org_kde_kwin_server_decoration::{ev, mode};
            self.ev(c, n, ev::MODE, &[Arg::Uint(mode::SERVER)]);
        }
    }

    /// `request_mode` yanıtsız kalır: kip oluştururken bildirildi ve hiç değişmez. Firefox/zen her `mode` olayına yeni
    /// istekle karşılık verir; yanıtlamak iki tarafı da tam hızda dönen bir döngüye sokar.
    pub fn kde_decoration_req(&mut self, _c: Cid, _id: u32, _op: u16) {}

    // ---- xdg-activation ----

    pub fn activation_req(&mut self, c: Cid, op: u16, a: &mut Args) {
        use proto::xdg_activation_v1::req;
        match op {
            req::GET_ACTIVATION_TOKEN => {
                let t = Obj::Token(Rc::default());
                self.new_obj(c, a.uint(), &proto::xdg_activation_token_v1::INTERFACE, 1, t);
            }
            req::ACTIVATE => {
                let (t, s) = (a.str().unwrap_or_default(), a.uint());
                let ok = match self.tokens.iter().position(|x| x.0 == t) {
                    Some(i) => self.tokens.remove(i).1,
                    None => false,
                };
                let Some(Role::Toplevel(wid)) =
                    self.surf_arg(c, s).and_then(|s| self.surfs.get(&s)).map(|s| s.role)
                else {
                    return;
                };
                let Some(w) = self.wins.get_mut(&wid) else { return };
                if ok && w.mapped {
                    self.show_window(wid);
                } else if self.active != Some(wid) && w.mapped {
                    // Kullanıcı eylemine dayanmayan istek odak çalmaz, yalnızca bildirilir.
                    w.urgent = true;
                    self.ipc_events.push(IpcEvent::Urgent { addr: wid });
                }
            }
            _ => {}
        }
    }

    pub fn token_req(&mut self, c: Cid, id: u32, op: u16, t: &Rc<RefCell<Token>>, a: &mut Args) {
        use proto::xdg_activation_token_v1::{error, ev, req};
        if op == req::DESTROY {
            return;
        }
        if t.borrow().used {
            return self.perr(c, id, error::ALREADY_USED, "belirteç zaten istendi");
        }
        let mut t = t.borrow_mut();
        match op {
            req::SET_SERIAL => t.serial = Some(a.uint()),
            req::SET_APP_ID => t.app_id = a.str().unwrap_or_default(),
            req::SET_SURFACE => {
                let s = a.uint();
                t.surface = self.surf_arg(c, s);
            }
            _ => {
                t.used = true;
                let focused = self.kb.focus.is_some_and(|(_, k)| k == c);
                let ok = t.serial.is_some_and(|s| self.recent_serial(c, s)) || (focused && t.surface.is_some());
                let mut b = [0u8; 16];
                let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
                let name: String = b.iter().map(|b| format!("{b:02x}")).collect();
                info!("etkinleştirme belirteci: '{}' geçerli={ok}", t.app_id);
                self.tokens.push((name.clone(), ok));
                if self.tokens.len() > 64 {
                    self.tokens.remove(0);
                }
                self.ev(c, id, ev::DONE, &[Arg::Str(Some(name))]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::xdg_positioner::{anchor, constraint_adjustment as ca, gravity};

    fn menu(adjust: u32) -> Positioner {
        Positioner {
            size: (100, 200),
            anchor_rect: Rect::new(10, 10, 50, 20),
            has_anchor: true,
            anchor: anchor::BOTTOM_LEFT,
            gravity: gravity::BOTTOM_RIGHT,
            adjust,
            ..Positioner::default()
        }
    }

    #[test]
    fn positioner_places_flips_slides_resizes() {
        let big = Rect::new(0, 0, 1000, 1000);
        assert_eq!(menu(0).solve(big), Rect::new(10, 30, 100, 200));
        // Altta yer yok, üstte var: çevrilir.
        let low = Rect::new(-500, -500, 1000, 600);
        assert_eq!(menu(ca::FLIP_Y).solve(low), Rect::new(10, -190, 100, 200));
        // Hiçbir düzeltme istenmediyse taşar.
        assert_eq!(menu(0).solve(low), Rect::new(10, 30, 100, 200));
        assert_eq!(menu(ca::SLIDE_Y).solve(low), Rect::new(10, -100, 100, 200));
        let tight = Rect::new(0, 0, 60, 100);
        assert_eq!(menu(ca::RESIZE_X | ca::RESIZE_Y).solve(tight), Rect::new(10, 30, 50, 70));
        // Tümüyle dışarıda: küçültecek yer yok, istemci kaydırma da istemedi; istediği yerde kalır.
        let off = Rect::new(0, -500, 1000, 520);
        assert_eq!(menu(ca::RESIZE_Y).solve(off), Rect::new(10, 30, 100, 200));
        assert_eq!(menu(ca::SLIDE_Y | ca::RESIZE_Y).solve(off), Rect::new(10, -180, 100, 200));
        // Sığmayan kaydırma başa yaslanır, sonra küçültülür.
        assert_eq!(menu(ca::SLIDE_Y | ca::RESIZE_Y).solve(tight).h, 100);
        let c = Positioner { anchor: 0, gravity: 0, ..menu(0) };
        assert_eq!(c.solve(big), Rect::new(35 - 50, 20 - 100, 100, 200));
    }

    #[test]
    fn text_is_clipped_at_char_boundary() {
        assert_eq!(clip_text("ş".repeat(600)).len(), 1024);
        assert_eq!(clip_text("ab".into()), "ab");
        assert!(clip_text(format!("a{}", "ş".repeat(600))).len() == 1023);
    }
}

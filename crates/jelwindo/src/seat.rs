//! wl_seat: klavye/fare nesneleri, odak olayları, imleç isteği, işaretçi kısıtları, göreli hareket,
//! dokunmatik yüzey hareketleri, kısayol durdurma ve boşta kalma bildirimleri.

use crate::state::*;
use crate::{info, warn};
use jw_config::Config;
use jw_sys::OwnedFd;
use jw_wire::{Arg, Interface, proto};
use jw_xkb::{Keymap, State};

pub struct Kb {
    pub keymap: Keymap,
    pub state: State,
    fd: Option<OwnedFd>,
    fd_len: u32,
    /// Fiziksel olarak basılı tuşlar, basılma sırasıyla.
    pub pressed: Vec<u32>,
    /// Kısayolun yuttuğu tuşlar: bırakılmaları da istemciye gitmez.
    pub consumed: Vec<u32>,
    /// Odaktaki istemcinin basılı bildiği tuşlar.
    pub sent: Vec<u32>,
    pub focus: Option<(Sid, Cid)>,
    /// Yinelenen kısayol: tuş ve eylemleri.
    pub repeat: Option<(u32, Vec<jw_config::Action>)>,
    /// Klavye katmanı açılışta mı aldı (başlatıcı) yoksa tıklamayla mı (çubuk).
    pub layer_sticky: bool,
    /// Süren `SUPER+alan+pencere` dizisi: alan ve basılı kalması gereken değiştiriciler.
    pub digits: Option<(i32, u32)>,
}

impl Kb {
    pub fn new(cfg: &Config) -> Kb {
        let i = &cfg.input;
        let (keymap, err) = Keymap::from_names_or_embedded(&i.kb_layout, &i.kb_variant, &i.kb_options);
        if let Some(e) = err {
            warn!("klavye düzeni '{}' yüklenemedi, gömülü düzen kullanılıyor: {e}", i.kb_layout);
        }
        let mut text = keymap.text().as_bytes().to_vec();
        text.push(0);
        let fd = jw_sys::memfd("jelwindo-keymap", &text, true).map_err(|e| warn!("keymap dosyası: {e}")).ok();
        Kb {
            state: State::new(&keymap),
            keymap,
            fd,
            fd_len: text.len() as u32,
            pressed: Vec::new(),
            consumed: Vec::new(),
            sent: Vec::new(),
            focus: None,
            repeat: None,
            layer_sticky: false,
            digits: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CursorSrc {
    Shape(&'static str),
    Surface(Sid),
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Grab {
    #[default]
    None,
    /// `off`: işaretçinin pencere köşesine uzaklığı.
    Move { win: Wid, off: (f64, f64) },
    /// `edge`: tutulan kenarlar (-1 sol/üst, 1 sağ/alt, 0 yok).
    Resize { win: Wid, edge: (i32, i32), start: (f64, f64), rect: Rect },
}

pub struct Ptr {
    /// Küresel mantıksal konum.
    pub x: f64,
    pub y: f64,
    pub focus: Option<(Sid, Cid)>,
    /// Odaktaki yüzeye göre konum.
    pub sx: f64,
    pub sy: f64,
    /// İstemciye bildirilmiş basılı düğmeler; doluyken odak değişmez (örtük tutuş).
    pub buttons: Vec<u32>,
    pub consumed: Vec<u32>,
    pub grab: Grab,
    pub cursor: CursorSrc,
    pub shape_override: Option<&'static str>,
    pub hot: (i32, i32),
    pub image_dirty: bool,
    pub anim_start: u64,
    /// En son altında durulan pencere: odak ancak bu değişince fareyi izler.
    pub hover: Option<Wid>,
    /// Tıklanan pencere: düğmeler bırakılınca şerit onu bütünüyle gösterir. Basılıyken kaymak seçimi bozardı.
    pub clicked: Option<Wid>,
    pub hw: bool,
    pub axis_on: (bool, bool),
    /// v120'yi bilmeyen istemciler ve tekerlek kısayolları için biriken tık.
    pub acc: (i32, i32),
    pub bind_acc: i32,
    pub swipe: Option<Swipe>,
    pub pinching: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Swipe {
    /// Bizim çalışma alanı hareketimiz; değilse istemciye gider.
    pub ours: bool,
    pub dx: f64,
    pub done: bool,
}

impl Default for Ptr {
    fn default() -> Ptr {
        Ptr {
            x: 0.0,
            y: 0.0,
            focus: None,
            sx: 0.0,
            sy: 0.0,
            buttons: Vec::new(),
            consumed: Vec::new(),
            grab: Grab::None,
            cursor: CursorSrc::Shape("default"),
            shape_override: None,
            hot: (0, 0),
            image_dirty: true,
            anim_start: 0,
            hover: None,
            clicked: None,
            hw: false,
            axis_on: (false, false),
            acc: (0, 0),
            bind_acc: 0,
            swipe: None,
            pinching: false,
        }
    }
}

pub struct Constraint {
    pub id: u32,
    pub client: Cid,
    pub obj: u32,
    pub surf: Sid,
    pub locked: bool,
    pub region: Option<Region>,
    persistent: bool,
    pub active: bool,
    hint: Option<(f64, f64)>,
    /// Tek seferlik kısıt bitti.
    spent: bool,
}

pub struct Inhibitor {
    pub client: Cid,
    pub obj: u32,
    pub surf: Sid,
    pub active: bool,
    /// Kullanıcı kaçış kısayoluyla kapattı.
    pub off: bool,
}

pub struct IdleNotif {
    pub id: u32,
    client: Cid,
    obj: u32,
    ms: u64,
    idled: bool,
    ignore_inhibit: bool,
}

const SHAPES: [&str; 36] = [
    "default", "context-menu", "help", "pointer", "progress", "wait", "cell", "crosshair", "text", "vertical-text",
    "alias", "copy", "move", "no-drop", "not-allowed", "grab", "grabbing", "e-resize", "n-resize", "ne-resize",
    "nw-resize", "s-resize", "se-resize", "sw-resize", "w-resize", "ew-resize", "ns-resize", "nesw-resize",
    "nwse-resize", "col-resize", "row-resize", "all-scroll", "zoom-in", "zoom-out", "dnd-ask", "all-resize",
];

impl Server {
    // ---- nesneler ----

    pub fn send_seat(&mut self, c: Cid, id: u32) {
        use proto::wl_seat::{capability::*, ev};
        self.ev(c, id, ev::CAPABILITIES, &[Arg::Uint(POINTER | KEYBOARD)]);
        self.ev(c, id, ev::NAME, &[Arg::Str(Some("seat0".into()))]);
    }

    pub fn seat_req(&mut self, c: Cid, op: u16, ver: u32, a: &mut Args) {
        use proto::wl_seat::req;
        match op {
            req::GET_POINTER => {
                let n = a.uint();
                self.new_obj(c, n, &proto::wl_pointer::INTERFACE, ver, Obj::Pointer);
                if let Some(cl) = self.clients.get_mut(&c) {
                    cl.seat.pointers.push(n);
                }
                if let Some((s, k)) = self.ptr.focus
                    && k == c
                {
                    let (o, x, y) = (self.surf_obj(s), self.ptr.sx, self.ptr.sy);
                    let serial = self.clients.get(&c).map_or(0, |c| c.seat.enter_serial);
                    let args = [Arg::Uint(serial), Arg::Object(o), Arg::fixed(x), Arg::fixed(y)];
                    self.ev(c, n, proto::wl_pointer::ev::ENTER, &args);
                    self.ev(c, n, proto::wl_pointer::ev::FRAME, &[]);
                }
            }
            req::GET_KEYBOARD => {
                let n = a.uint();
                self.new_obj(c, n, &proto::wl_keyboard::INTERFACE, ver, Obj::Keyboard);
                if let Some(cl) = self.clients.get_mut(&c) {
                    cl.seat.keyboards.push(n);
                }
                self.send_keymap(c, n);
                if let Some((s, k)) = self.kb.focus
                    && k == c
                {
                    let serial = self.input_serial(c);
                    self.send_kb_enter(c, n, s, serial);
                }
            }
            req::GET_TOUCH => {
                // Dokunmatik ekran duyurulmaz; yine de isteyen istemci düşürülmez.
                self.new_obj(c, a.uint(), &proto::wl_touch::INTERFACE, ver, Obj::Inert);
            }
            _ => {}
        }
    }

    fn surf_obj(&self, s: Sid) -> u32 {
        self.surfs.get(&s).map_or(0, |s| s.obj)
    }

    fn send_keymap(&mut self, c: Cid, id: u32) {
        use proto::wl_keyboard::{ev, keymap_format::XKB_V1};
        if let Some(fd) = self.kb.fd.as_ref().and_then(|f| f.try_clone().ok()) {
            let len = self.kb.fd_len;
            self.ev(c, id, ev::KEYMAP, &[Arg::Uint(XKB_V1), Arg::Fd(fd), Arg::Uint(len)]);
        }
        let i = &self.cfg.input;
        let args = [Arg::Int(i.repeat_rate), Arg::Int(i.repeat_delay)];
        self.ev(c, id, ev::REPEAT_INFO, &args);
    }

    pub fn keyboard_config_changed(&mut self, old: &Config) {
        let (a, b) = (&old.input, &self.cfg.input);
        let map = (&a.kb_layout, &a.kb_variant, &a.kb_options) != (&b.kb_layout, &b.kb_variant, &b.kb_options);
        if !map && (a.repeat_rate, a.repeat_delay) == (b.repeat_rate, b.repeat_delay) {
            return;
        }
        if map {
            let mut k = Kb::new(&self.cfg);
            k.state.set_locked(self.kb.state.mods().locked);
            // Basılı değiştiriciler yeni düzende de basılı kalsın (ayarı kısayolla yenilemek gibi).
            for c in &self.kb.pressed {
                k.state.key(*c, true);
            }
            self.kb.keymap = k.keymap;
            self.kb.state = k.state;
            self.kb.fd = k.fd;
            self.kb.fd_len = k.fd_len;
        }
        for (c, id) in self.objects(|o| matches!(o, Obj::Keyboard)) {
            self.send_keymap(c, id);
        }
        self.send_modifiers();
    }

    pub fn seat_obj_gone(&mut self, c: Cid, id: u32) {
        let Some(s) = self.clients.get_mut(&c).map(|c| &mut c.seat) else { return };
        for v in [&mut s.pointers, &mut s.keyboards, &mut s.swipe, &mut s.pinch, &mut s.hold, &mut s.data, &mut s.primary] {
            v.retain(|x| *x != id);
        }
        s.relative.retain(|x| x.0 != id && x.1 != id);
    }

    /// Yüzey yok oldu: ona bağlı tüm koltuk durumu düşer.
    pub fn seat_surface_gone(&mut self, sid: Sid) {
        if self.ptr.focus.is_some_and(|f| f.0 == sid) {
            self.ptr.focus = None;
            // Basılı düğmenin bırakılması artık kimseye ait değil.
            let b = std::mem::take(&mut self.ptr.buttons);
            self.ptr.consumed.extend(b);
            self.dirty_pointer = true;
        }
        if self.kb.focus.is_some_and(|f| f.0 == sid) {
            self.kb.focus = None;
            self.kb.sent.clear();
            self.dirty_focus = true;
        }
        if self.ptr.cursor == CursorSrc::Surface(sid) {
            self.ptr.cursor = CursorSrc::Hidden;
            self.ptr.image_dirty = true;
        }
        self.constraints.retain(|c| c.surf != sid);
        self.inhibitors.retain(|i| i.surf != sid);
        if self.idle_inhibitors.iter().any(|i| i.2 == sid) {
            self.idle_inhibitors.retain(|i| i.2 != sid);
            self.idle_changed();
        }
        self.data_surface_gone(sid);
    }

    /// İstemciye gidecek yeni giriş serisi; popup/sürükleme isteklerinde geçerlilik için saklanır.
    pub fn input_serial(&mut self, c: Cid) -> u32 {
        let s = self.next_serial();
        if let Some(cl) = self.clients.get_mut(&c) {
            cl.seat.serials.push_back(s);
            if cl.seat.serials.len() > 32 {
                cl.seat.serials.pop_front();
            }
        }
        s
    }

    pub fn recent_serial(&self, c: Cid, s: u32) -> bool {
        self.clients.get(&c).is_some_and(|c| c.seat.serials.contains(&s))
    }

    /// Etkileşimli taşıma/boyutlandırma: istemcinin üstünde basılı düğme olmalı.
    pub fn valid_grab(&self, c: Cid, serial: u32) -> bool {
        !self.ptr.buttons.is_empty()
            && self.ptr.grab == Grab::None
            && self.ptr.focus.is_some_and(|f| f.1 == c)
            && self.recent_serial(c, serial)
    }

    // ---- klavye odağı ----

    /// Klavyenin kime ait olması gerektiği; öncelik: kilit > özel katman > popup > katman > pencere.
    fn wanted_kb(&self) -> Option<Sid> {
        if let Some(l) = &self.lock {
            let on = |o: u32| l.surfs.iter().find(|s| s.mapped && s.out == o).map(|s| s.surf);
            return on(self.focused_out).or_else(|| l.surfs.iter().find(|s| s.mapped).map(|s| s.surf));
        }
        let exclusive = self
            .layers
            .iter()
            .filter(|(_, l)| l.mapped && l.cur.kb == 1 && l.cur.layer >= 2)
            .max_by_key(|(i, l)| (l.cur.layer, **i))
            .map(|(_, l)| l.surf);
        if let Some(s) = exclusive {
            // Katmanın kendi popup'ı klavyeyi alabilir.
            return Some(self.grab_popup_of(s).unwrap_or(s));
        }
        if let Some(p) = self.popup_grab.last().and_then(|p| self.popups.get(p)).filter(|p| p.mapped) {
            return Some(p.surf);
        }
        if let Some(l) = self.kb_layer.and_then(|l| self.layers.get(&l)).filter(|l| l.mapped && l.cur.kb != 0) {
            return Some(l.surf);
        }
        self.active.and_then(|w| self.wins.get(&w)).filter(|w| w.mapped).map(|w| w.surf)
    }

    fn grab_popup_of(&self, root: Sid) -> Option<Sid> {
        let p = *self.popup_grab.last()?;
        (self.popup_root(p) == Some(root)).then(|| self.popups.get(&p)).flatten().filter(|p| p.mapped).map(|p| p.surf)
    }

    pub fn update_kb_focus(&mut self) {
        if self.kb_layer.is_some_and(|l| !self.layers.get(&l).is_some_and(|l| l.mapped && l.cur.kb != 0)) {
            self.kb_layer = None;
        }
        let want = self.wanted_kb().and_then(|s| Some((s, self.surfs.get(&s)?.client)));
        if want == self.kb.focus {
            return;
        }
        use proto::wl_keyboard::ev;
        let old = std::mem::replace(&mut self.kb.focus, want);
        if let Some((s, c)) = old {
            let (o, serial) = (self.surf_obj(s), self.next_serial());
            for k in self.keyboards(c) {
                self.ev(c, k, ev::LEAVE, &[Arg::Uint(serial), Arg::Object(o)]);
            }
        }
        self.kb.sent.clear();
        if let Some((s, c)) = want {
            self.kb.sent = self.kb.pressed.iter().copied().filter(|k| !self.kb.consumed.contains(k)).collect();
            self.data_focus(Some(c));
            let serial = self.input_serial(c);
            for k in self.keyboards(c) {
                self.send_kb_enter(c, k, s, serial);
            }
        }
        if want.is_none() {
            self.data_focus(None);
        }
        self.update_inhibitors();
        self.update_constraint();
    }

    fn send_kb_enter(&mut self, c: Cid, k: u32, s: Sid, serial: u32) {
        let keys: Vec<u8> = self.kb.sent.iter().flat_map(|k| k.to_ne_bytes()).collect();
        let o = self.surf_obj(s);
        if o == 0 {
            return;
        }
        self.ev(c, k, proto::wl_keyboard::ev::ENTER, &[Arg::Uint(serial), Arg::Object(o), Arg::Array(keys)]);
        self.modifiers_to(c, k);
    }

    pub fn keyboards(&self, c: Cid) -> Vec<u32> {
        self.clients.get(&c).map(|c| c.seat.keyboards.clone()).unwrap_or_default()
    }
    pub fn pointers(&self, c: Cid) -> Vec<u32> {
        self.clients.get(&c).map(|c| c.seat.pointers.clone()).unwrap_or_default()
    }

    fn modifiers_to(&mut self, c: Cid, k: u32) {
        let (m, serial) = (self.kb.state.mods(), self.next_serial());
        let args =
            [Arg::Uint(serial), Arg::Uint(m.depressed), Arg::Uint(m.latched), Arg::Uint(m.locked), Arg::Uint(m.group)];
        self.ev(c, k, proto::wl_keyboard::ev::MODIFIERS, &args);
    }

    pub fn send_modifiers(&mut self) {
        if let Some((_, c)) = self.kb.focus {
            for k in self.keyboards(c) {
                self.modifiers_to(c, k);
            }
        }
    }

    pub fn send_key(&mut self, time: u32, code: u32, pressed: bool) {
        let Some((_, c)) = self.kb.focus else { return };
        if pressed {
            self.kb.sent.push(code);
        } else {
            let n = self.kb.sent.len();
            self.kb.sent.retain(|k| *k != code);
            if self.kb.sent.len() == n {
                return; // istemci bu tuşu basılı bilmiyor
            }
        }
        let serial = self.input_serial(c);
        for k in self.keyboards(c) {
            let args = [Arg::Uint(serial), Arg::Uint(time), Arg::Uint(code), Arg::Uint(pressed as u32)];
            self.ev(c, k, proto::wl_keyboard::ev::KEY, &args);
        }
    }

    // ---- fare odağı ----

    /// Fare odağını değiştirir. Aynı yüzeyse yalnızca konumu günceller; `true` = konum değişti.
    pub fn set_ptr_focus(&mut self, to: Option<(Sid, f64, f64)>) -> bool {
        use proto::wl_pointer::ev;
        let old = self.ptr.focus;
        if old.map(|o| o.0) == to.map(|t| t.0) {
            let Some((_, x, y)) = to else { return false };
            let moved = (self.ptr.sx, self.ptr.sy) != (x, y);
            (self.ptr.sx, self.ptr.sy) = (x, y);
            return moved;
        }
        if let Some((s, c)) = old {
            let (o, serial) = (self.surf_obj(s), self.next_serial());
            for p in self.pointers(c) {
                self.ev(c, p, ev::LEAVE, &[Arg::Uint(serial), Arg::Object(o)]);
                self.ev(c, p, ev::FRAME, &[]);
            }
        }
        self.ptr.axis_on = (false, false);
        self.ptr.acc = (0, 0);
        self.ptr.focus = to.and_then(|(s, ..)| Some((s, self.surfs.get(&s)?.client)));
        if old.map(|o| o.1) != self.ptr.focus.map(|f| f.1) && self.ptr.cursor != CursorSrc::Shape("default") {
            // Yeni istemci kendi imlecini seçene dek ok.
            self.ptr.cursor = CursorSrc::Shape("default");
            self.ptr.image_dirty = true;
        }
        if let (Some((s, x, y)), Some((_, c))) = (to, self.ptr.focus) {
            (self.ptr.sx, self.ptr.sy) = (x, y);
            let serial = self.input_serial(c);
            if let Some(cl) = self.clients.get_mut(&c) {
                cl.seat.enter_serial = serial;
            }
            let o = self.surf_obj(s);
            for p in self.pointers(c) {
                self.ev(c, p, ev::ENTER, &[Arg::Uint(serial), Arg::Object(o), Arg::fixed(x), Arg::fixed(y)]);
                self.ev(c, p, ev::FRAME, &[]);
            }
        }
        self.update_constraint();
        false
    }

    pub fn pointer_req(&mut self, c: Cid, op: u16, a: &mut Args) {
        if op != proto::wl_pointer::req::SET_CURSOR {
            return;
        }
        let (serial, s, hx, hy) = (a.uint(), a.uint(), a.int(), a.int());
        let sid = self.surf_arg(c, s);
        let ptr = self.pointers(c).first().copied().unwrap_or(1);
        if let Some(sid) = sid
            && !self.set_role(sid, Role::Cursor)
        {
            return self.perr(c, ptr, proto::wl_pointer::error::ROLE, "yüzeyin başka rolü var");
        }
        if !self.may_set_cursor(c, serial) {
            return;
        }
        if let Some(s) = sid.and_then(|s| self.surfs.get_mut(&s)) {
            s.delta = (0, 0);
        }
        self.ptr.cursor = sid.map_or(CursorSrc::Hidden, CursorSrc::Surface);
        self.ptr.hot = (hx.clamp(-4096, 4096), hy.clamp(-4096, 4096));
        self.ptr.image_dirty = true;
    }

    fn may_set_cursor(&self, c: Cid, serial: u32) -> bool {
        self.ptr.focus.is_some_and(|f| f.1 == c)
            && self.clients.get(&c).is_some_and(|c| c.seat.enter_serial == serial)
    }

    pub fn cursor_shape_manager_req(&mut self, c: Cid, op: u16, ver: u32, a: &mut Args) {
        use proto::wp_cursor_shape_manager_v1::req;
        if op == req::DESTROY {
            return;
        }
        let (n, p) = (a.uint(), a.uint());
        self.new_obj(c, n, &proto::wp_cursor_shape_device_v1::INTERFACE, ver, Obj::CursorShape(p));
    }

    pub fn cursor_shape_req(&mut self, c: Cid, id: u32, op: u16, _p: u32, a: &mut Args) {
        use proto::wp_cursor_shape_device_v1::{error, req};
        if op != req::SET_SHAPE {
            return;
        }
        let (serial, shape) = (a.uint(), a.uint());
        let ver = self.obj(c, id).map_or(1, |o| o.ver);
        let Some(name) =
            (shape as usize).checked_sub(1).and_then(|i| SHAPES.get(i)).filter(|_| ver >= 2 || shape <= 34)
        else {
            return self.perr(c, id, error::INVALID_SHAPE, "bilinmeyen imleç şekli");
        };
        if self.may_set_cursor(c, serial) && self.ptr.cursor != CursorSrc::Shape(name) {
            self.ptr.cursor = CursorSrc::Shape(name);
            self.ptr.image_dirty = true;
        }
    }

    // ---- göreli hareket ve dokunmatik yüzey hareketleri ----

    pub fn relative_req(&mut self, c: Cid, op: u16, a: &mut Args) {
        if op != proto::zwp_relative_pointer_manager_v1::req::GET_RELATIVE_POINTER {
            return;
        }
        let (n, p) = (a.uint(), a.uint());
        self.new_obj(c, n, &proto::zwp_relative_pointer_v1::INTERFACE, 1, Obj::Relative);
        if let Some(cl) = self.clients.get_mut(&c) {
            cl.seat.relative.push((n, p));
        }
    }

    pub fn gestures_req(&mut self, c: Cid, op: u16, ver: u32, a: &mut Args) {
        use proto::zwp_pointer_gestures_v1::req;
        if op == req::RELEASE {
            return;
        }
        let n = a.uint();
        let i: &'static Interface = match op {
            req::GET_SWIPE_GESTURE => &proto::zwp_pointer_gesture_swipe_v1::INTERFACE,
            req::GET_PINCH_GESTURE => &proto::zwp_pointer_gesture_pinch_v1::INTERFACE,
            _ => &proto::zwp_pointer_gesture_hold_v1::INTERFACE,
        };
        self.new_obj(c, n, i, ver, Obj::Gesture);
        if let Some(cl) = self.clients.get_mut(&c) {
            match op {
                req::GET_SWIPE_GESTURE => cl.seat.swipe.push(n),
                req::GET_PINCH_GESTURE => cl.seat.pinch.push(n),
                _ => cl.seat.hold.push(n),
            }
        }
    }

    // ---- kısayol durdurma ----

    pub fn shortcuts_inhibit_req(&mut self, c: Cid, id: u32, op: u16, a: &mut Args) {
        use proto::zwp_keyboard_shortcuts_inhibit_manager_v1::{error, req};
        if op != req::INHIBIT_SHORTCUTS {
            return;
        }
        let (n, s) = (a.uint(), a.uint());
        let Some(sid) = self.surf_arg(c, s) else { return };
        if self.inhibitors.iter().any(|i| i.surf == sid) {
            return self.perr(c, id, error::ALREADY_INHIBITED, "yüzeyin durdurucusu var");
        }
        self.new_obj(c, n, &proto::zwp_keyboard_shortcuts_inhibitor_v1::INTERFACE, 1, Obj::Inhibitor(sid));
        self.inhibitors.push(Inhibitor { client: c, obj: n, surf: sid, active: false, off: false });
        self.update_inhibitors();
    }

    /// Durdurucu yalnızca yüzeyi klavye odağındayken etkindir.
    pub fn update_inhibitors(&mut self) {
        use proto::zwp_keyboard_shortcuts_inhibitor_v1::ev;
        let focus = self.kb.focus.map(|f| f.0);
        let mut evs = Vec::new();
        for i in &mut self.inhibitors {
            let on = focus == Some(i.surf) && !i.off;
            if on != i.active {
                i.active = on;
                evs.push((i.client, i.obj, if on { ev::ACTIVE } else { ev::INACTIVE }));
            }
        }
        for (c, o, e) in evs {
            self.ev(c, o, e, &[]);
        }
    }

    pub fn shortcuts_inhibited(&self) -> bool {
        self.lock.is_none() && self.inhibitors.iter().any(|i| i.active)
    }

    /// Kaçış kısayolu: odaktaki yüzeyin durdurucusunu kapatır.
    pub fn break_inhibitor(&mut self) {
        info!("kısayol durdurucu kullanıcı tarafından kapatıldı");
        for i in self.inhibitors.iter_mut().filter(|i| i.active) {
            i.off = true;
        }
        self.update_inhibitors();
    }

    // ---- işaretçi kısıtları ----

    pub fn constraints_req(&mut self, c: Cid, id: u32, op: u16, a: &mut Args) {
        use proto::zwp_pointer_constraints_v1::{error, lifetime, req};
        if op == req::DESTROY {
            return;
        }
        let (n, s, _p, r, life) = (a.uint(), a.uint(), a.uint(), a.uint(), a.uint());
        let Some(sid) = self.surf_arg(c, s) else { return };
        if self.constraints.iter().any(|k| k.surf == sid && !k.spent) {
            return self.perr(c, id, error::ALREADY_CONSTRAINED, "yüzeyin kısıtı var");
        }
        let locked = op == req::LOCK_POINTER;
        let kid = self.new_id();
        let iface: &'static Interface = if locked {
            &proto::zwp_locked_pointer_v1::INTERFACE
        } else {
            &proto::zwp_confined_pointer_v1::INTERFACE
        };
        self.new_obj(c, n, iface, 1, Obj::Constraint(kid));
        let region = self.region_arg(c, r);
        self.constraints.push(Constraint {
            id: kid,
            client: c,
            obj: n,
            surf: sid,
            locked,
            region,
            persistent: life == lifetime::PERSISTENT,
            active: false,
            hint: None,
            spent: false,
        });
        self.update_constraint();
    }

    pub fn constraint_req(&mut self, c: Cid, op: u16, k: u32, iface: &'static Interface, a: &mut Args) {
        use proto::zwp_locked_pointer_v1 as l;
        let is_lock = *iface == l::INTERFACE;
        let set_region = if is_lock { l::req::SET_REGION } else { proto::zwp_confined_pointer_v1::req::SET_REGION };
        if op == set_region {
            let r = a.uint();
            let r = self.region_arg(c, r);
            if let Some(k) = self.constraints.iter_mut().find(|x| x.id == k) {
                k.region = r;
            }
        } else if is_lock && op == l::req::SET_CURSOR_POSITION_HINT {
            let h = (a.fixed(), a.fixed());
            if let Some(k) = self.constraints.iter_mut().find(|x| x.id == k) {
                k.hint = Some(h);
            }
        }
    }

    pub fn active_constraint(&self) -> Option<&Constraint> {
        self.constraints.iter().find(|c| c.active)
    }

    /// Fare odağına göre kısıtı başlatır/bitirir.
    pub fn update_constraint(&mut self) {
        let focus = self.ptr.focus.map(|f| f.0);
        // Klavye odağı başka yerdeyse (ör. başlatıcı açıldı) işaretçi serbest kalmalı.
        let allowed = self.lock.is_none()
            && self.ptr.grab == Grab::None
            && self.ptr.focus.map(|f| f.1) == self.kb.focus.map(|f| f.1);
        let (x, y) = (self.ptr.sx.floor() as i32, self.ptr.sy.floor() as i32);
        let mut evs = Vec::new();
        let mut warp = None;
        for k in &mut self.constraints {
            let on = allowed
                && !k.spent
                && focus == Some(k.surf)
                && (k.active || k.region.as_ref().is_none_or(|r| r.contains(x, y)));
            if on == k.active {
                continue;
            }
            k.active = on;
            evs.push((k.client, k.obj, !on));
            if !on {
                k.spent = !k.persistent;
                if k.locked {
                    warp = k.hint.map(|h| (k.surf, h));
                }
            }
        }
        // LOCKED/CONFINED 0, UNLOCKED/UNCONFINED 1.
        for (c, o, off) in evs {
            self.ev(c, o, off as u16, &[]);
        }
        if let Some((s, h)) = warp {
            self.warp_to_hint(s, h);
        }
    }

    fn warp_to_hint(&mut self, sid: Sid, h: (f64, f64)) {
        if self.accepts_input(sid, h.0, h.1)
            && let Some((x, y)) = self.surface_pos(sid)
        {
            (self.ptr.x, self.ptr.y) = (x + h.0, y + h.1);
            self.clamp_pointer();
            self.pointer_moved();
        }
    }

    pub fn constraint_gone(&mut self, id: u32) {
        let Some(i) = self.constraints.iter().position(|c| c.id == id) else { return };
        let k = self.constraints.remove(i);
        if k.active && k.locked
            && let Some(h) = k.hint
        {
            self.warp_to_hint(k.surf, h);
        }
    }

    // ---- boşta kalma ----

    pub fn idle_inhibit_req(&mut self, c: Cid, op: u16, a: &mut Args) {
        if op != proto::zwp_idle_inhibit_manager_v1::req::CREATE_INHIBITOR {
            return;
        }
        let (n, s) = (a.uint(), a.uint());
        let Some(sid) = self.surf_arg(c, s) else { return };
        if !self.role_room(c, self.idle_inhibitors.iter().filter(|i| i.0 == c).count()) {
            return;
        }
        self.new_obj(c, n, &proto::zwp_idle_inhibitor_v1::INTERFACE, 1, Obj::IdleInhibitor(sid));
        self.idle_inhibitors.push((c, n, sid));
        self.idle_changed();
    }

    pub fn idle_notifier_req(&mut self, c: Cid, op: u16, ver: u32, a: &mut Args) {
        use proto::ext_idle_notifier_v1::req;
        if op == req::DESTROY {
            return;
        }
        let (n, ms) = (a.uint(), a.uint());
        if !self.role_room(c, self.idle.iter().filter(|i| i.client == c).count()) {
            return;
        }
        let id = self.new_id();
        self.new_obj(c, n, &proto::ext_idle_notification_v1::INTERFACE, ver, Obj::IdleNotification(id));
        self.idle.push(IdleNotif {
            id,
            client: c,
            obj: n,
            ms: ms as u64,
            idled: false,
            ignore_inhibit: op == req::GET_INPUT_IDLE_NOTIFICATION,
        });
        self.arm(Tm::Idle(id), ms as u64);
    }

    /// Görünen bir yüzey boşta kalmayı engelliyor mu.
    fn idle_inhibited(&self) -> bool {
        self.idle_inhibitors.iter().any(|(_, _, s)| match self.surfs.get(&self.root(*s)).map(|s| s.role) {
            Some(Role::Toplevel(w)) => self.wins.get(&w).is_some_and(|w| self.win_visible(w)),
            Some(Role::Layer(l)) => self.layers.get(&l).is_some_and(|l| l.mapped),
            _ => false,
        })
    }

    /// Engel kalkınca (yok edildi ya da yüzeyi görünmez oldu) süre o andan sayılır.
    pub fn idle_changed(&mut self) {
        let held = self.idle_inhibited();
        if std::mem::replace(&mut self.idle_held, held) && !held {
            self.last_activity = jw_sys::now_ns();
            let wait: Vec<_> = self.idle.iter().filter(|i| !i.idled).map(|i| (i.id, i.ms)).collect();
            for (id, ms) in wait {
                self.arm(Tm::Idle(id), ms);
            }
        }
    }

    /// Süre her girişte yeniden kurulmaz: zamanlayıcı çalınca gerçek boşluk ölçülür, erken ise kalanı kurulur.
    pub fn idle_timer(&mut self, id: u32) {
        let (inhibited, last) = (self.idle_inhibited(), self.last_activity);
        let Some(i) = self.idle.iter_mut().find(|i| i.id == id && !i.idled) else { return };
        let passed = jw_sys::now_ns().saturating_sub(last) / 1_000_000;
        let blocked = inhibited && !i.ignore_inhibit;
        if passed >= i.ms && !blocked {
            i.idled = true;
            let (c, o) = (i.client, i.obj);
            self.ev(c, o, proto::ext_idle_notification_v1::ev::IDLED, &[]);
        } else {
            let left = if blocked { i.ms.max(1000) } else { i.ms - passed };
            self.arm(Tm::Idle(id), left);
        }
    }

    pub fn activity(&mut self) {
        self.last_activity = jw_sys::now_ns();
        if !self.idle.iter().any(|i| i.idled) {
            return;
        }
        let woke: Vec<_> = self
            .idle
            .iter_mut()
            .filter(|i| i.idled)
            .map(|i| {
                i.idled = false;
                (i.id, i.client, i.obj, i.ms)
            })
            .collect();
        for (id, c, o, ms) in woke {
            self.ev(c, o, proto::ext_idle_notification_v1::ev::RESUMED, &[]);
            self.arm(Tm::Idle(id), ms);
        }
    }

    /// Sürükle-bırak başlıyor: istemci örtük tutuşa sahipse tutuş biter ve işaretçi yüzeyden ayrılır.
    pub fn ptr_drag_begin(&mut self, c: Cid, _origin: Sid, _serial: u32) -> bool {
        if self.ptr.buttons.is_empty() || self.ptr.grab != Grab::None || self.ptr.focus.is_none_or(|f| f.1 != c) {
            return false;
        }
        // Düğmelerin bırakılması artık sürüklemeyi bitirir; istemciye gitmez.
        let b = std::mem::take(&mut self.ptr.buttons);
        self.ptr.consumed.extend(b);
        self.set_ptr_focus(None);
        true
    }
}

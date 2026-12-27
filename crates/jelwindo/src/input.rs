//! Arka uçtan gelen giriş: kısayollar, fareyle taşıma/boyutlandırma, kaydırma, dokunmatik yüzey hareketleri.

use crate::seat::{CursorSrc, Grab, Swipe};
use crate::state::*;
use crate::{info, warn, wm};
use jw_backend::{BackendEvent, ScrollSource};
use jw_config::{Action, Bind, LayoutKind, TriggerKey, WorkspaceTarget, dedupe_binds};
use jw_layout::Dir;
use jw_wire::{Arg, proto};
use jw_xkb::{keysym_from_name, to_lower};

const KEY_BACKSPACE: u32 = 14;
const KEY_ESC: u32 = 1;
const CTRL_ALT: u32 = (1 << 2) | (1 << 3);
const SUPER_SHIFT: u32 = (1 << 6) | 1;
/// Çalışma alanı kaydırmasının eşiği (arka ucun swipe pikseli).
const SWIPE_STEP: f64 = 100.0;

/// Ctrl+Alt+F1..F12 → VT numarası. Düzen XF86Switch_VT_n vermese de ham tuş koduyla çalışır.
fn vt_key(code: u32, sym: u32) -> Option<u32> {
    match (sym, code) {
        (0x1008_fe01..=0x1008_fe0c, _) => Some(sym - 0x1008_fe00),
        (_, 59..=68) => Some(code - 58),
        (_, 87 | 88) => Some(code - 76),
        _ => None,
    }
}

const BTN_LEFT: u32 = 272;
/// Yüzen pencerenin kenarından tutulabildiği bant, mantıksal piksel: dışta geniş, içte dar (kaydırma çubuğu tıklanabilsin).
const EDGE_OUT: f64 = 8.0;
const EDGE_IN: f64 = 3.0;
/// Köşeye bu kadar yakınken iki eksen birden tutulur.
const EDGE_CORNER: f64 = 20.0;

/// (x, y) noktası `r`nin kenar bandındaysa tutulan kenar: sol/üst -1, sağ/alt 1.
fn edge_of(r: Rect, x: f64, y: f64) -> Option<(i32, i32)> {
    let (l, t) = (x - r.x as f64, y - r.y as f64);
    let (rt, bt) = (r.w as f64 - l, r.h as f64 - t);
    let near = l.min(t).min(rt).min(bt);
    if !(-EDGE_OUT..EDGE_IN).contains(&near) {
        return None;
    }
    let side = |a: f64, b: f64, m: f64| if a.min(b) >= m { 0 } else if a < b { -1 } else { 1 };
    let (x, y) = (side(l, rt, EDGE_IN), side(t, bt, EDGE_IN));
    Some((
        if x == 0 { side(l, rt, EDGE_CORNER) } else { x },
        if y == 0 { side(t, bt, EDGE_CORNER) } else { y },
    ))
}

fn edge_shape(edge: (i32, i32)) -> &'static str {
    match edge {
        (-1, -1) | (1, 1) => "nwse-resize",
        (1, -1) | (-1, 1) => "nesw-resize",
        (0, _) => "ns-resize",
        _ => "ew-resize",
    }
}

/// XK_KP_Space..=XK_KP_9
const KEYPAD: std::ops::RangeInclusive<u32> = 0xff80..=0xffb9;

/// `trigger`, bu basışa uyuyor mu. Shift'siz keysym esas alınır ki `SUPER+SHIFT+1` yazılabilsin. Sayısal tuş takımında
/// ise yalnızca üretilen keysym: `KP_End` Num Lock kapalıyken, `KP_1` açıkken çalışır.
fn matches_key(b: &Bind, mods: u32, code: u32, base: u32, sym: u32) -> bool {
    b.trigger.mods.bits() == mods
        && match &b.trigger.key {
            TriggerKey::Code(n) => *n == code + 8,
            TriggerKey::Keysym(name) => keysym_from_name(name).is_some_and(|k| {
                let k = to_lower(k);
                k != 0 && ((!KEYPAD.contains(&base) && k == to_lower(base)) || k == to_lower(sym))
            }),
            _ => false,
        }
}

/// Bu basış `workspace N` bağına uyuyorsa N. Rakam tuşu tanımak düzenden bağımsızdır: AZERTY'de `ampersand` ya da
/// `code:10` ile yazılmış bağ da çalışır. Bağı olmayan rakam tuşları kendi değerini verir (0 = 10).
fn digit_of(binds: &[Bind], mods: u32, code: u32, base: u32, sym: u32) -> Option<u32> {
    let mut hit = binds.iter().filter(|b| matches_key(b, mods, code, base, sym)).peekable();
    if hit.peek().is_none() {
        let d = [base, sym].into_iter().find(|s| (0x30..=0x39).contains(s))? - 0x30;
        return Some(if d == 0 { 10 } else { d });
    }
    hit.find_map(|b| match b.action {
        Action::Workspace(WorkspaceTarget::Id(n)) => Some(n),
        _ => None,
    })
}

impl Server {
    pub fn log_binds(&self) {
        for b in &self.cfg.binds {
            if let TriggerKey::Keysym(n) = &b.trigger.key
                && keysym_from_name(n).is_none()
            {
                warn!("ayar satır {}: bilinmeyen tuş adı '{n}'", b.line);
            }
        }
    }

    pub fn input_event(&mut self, e: BackendEvent) {
        self.activity();
        if !self.dpms {
            self.set_dpms(true);
        }
        match e {
            BackendEvent::Key { time, code, pressed } => self.key(time, code, pressed),
            BackendEvent::Motion { time, dx, dy, raw_dx, raw_dy } => self.motion(time, (dx, dy), (raw_dx, raw_dy)),
            BackendEvent::MotionAbs { time, output, x, y } => {
                let Some(o) = self.outs.iter().find(|o| o.idx == output) else { return };
                let to = (o.x as f64 + x * o.lw as f64, o.y as f64 + y * o.lh as f64);
                let d = (to.0 - self.ptr.x, to.1 - self.ptr.y);
                self.motion(time, d, d);
            }
            BackendEvent::Button { time, code, pressed } => self.button(time, code, pressed),
            BackendEvent::Scroll { time, source, dx, dy, v120, stop } => self.scroll(time, source, (dx, dy), v120, stop),
            BackendEvent::SwipeBegin { time, fingers } => {
                let ours = fingers == 3 && self.cfg.input.touchpad.workspace_swipe && self.lock.is_none();
                self.ptr.swipe = Some(Swipe { ours, dx: 0.0, done: false });
                if !ours {
                    self.gesture_begin(true, time, fingers);
                }
            }
            BackendEvent::SwipeUpdate { time, dx, dy } => self.swipe_update(time, dx, dy),
            BackendEvent::SwipeEnd { time, cancelled } => {
                if self.ptr.swipe.take().is_some_and(|s| !s.ours) {
                    self.gesture_end(true, time, cancelled);
                }
            }
            BackendEvent::PinchBegin { time, fingers } => {
                self.ptr.pinching = true;
                self.gesture_begin(false, time, fingers);
            }
            BackendEvent::PinchUpdate { time, dx, dy, scale, rotation } => {
                if let Some((_, c)) = self.ptr.focus {
                    let list = self.clients.get(&c).map(|c| c.seat.pinch.clone()).unwrap_or_default();
                    for g in list {
                        let args =
                            [Arg::Uint(time), Arg::fixed(dx), Arg::fixed(dy), Arg::fixed(scale), Arg::fixed(rotation)];
                        self.ev(c, g, proto::zwp_pointer_gesture_pinch_v1::ev::UPDATE, &args);
                    }
                }
            }
            BackendEvent::PinchEnd { time, cancelled } => {
                if std::mem::take(&mut self.ptr.pinching) {
                    self.gesture_end(false, time, cancelled);
                }
            }
            _ => {}
        }
    }

    // ---- klavye ----

    fn key(&mut self, time: u32, code: u32, pressed: bool) {
        // Aynı tuş iki klavyede: yalnızca ilk basış ve son bırakış sayılır.
        if pressed == self.kb.pressed.contains(&code) {
            return;
        }
        let st = &self.kb.state;
        let (sym, base, mods) = (st.keysym(code), st.base_keysym(code), st.mod_mask().bits());
        if pressed {
            self.kb.pressed.push(code);
        } else {
            self.kb.pressed.retain(|k| *k != code);
        }
        let changed = self.kb.state.key(code, pressed);
        let held = self.kb.state.mod_mask().bits();
        self.kb.digits = self.kb.digits.filter(|d| held & d.1 == d.1);
        self.check_digits();
        let eaten = if pressed {
            self.kb.repeat = None;
            self.disarm(Tm::BindRepeat);
            // Sıra önemli: çıkış yolları kilitten, durdurucudan ve ayardan önce gelir.
            self.escape_keys(code, sym, mods) || self.key_binds(code, base, sym, mods)
        } else {
            if self.kb.repeat.as_ref().is_some_and(|r| r.0 == code) {
                self.kb.repeat = None;
                self.disarm(Tm::BindRepeat);
            }
            self.kb.consumed.contains(&code)
        };
        if eaten {
            if pressed {
                self.kb.consumed.push(code);
            } else {
                self.kb.consumed.retain(|k| *k != code);
            }
        } else {
            // Bu basış odağı değiştirmiş olabilecek işlerden sonra değil, güncel odağa gitmeli.
            if self.dirty_focus {
                self.dirty_focus = false;
                self.update_kb_focus();
            }
            self.send_key(time, code, pressed);
        }
        if changed {
            self.send_modifiers();
            let l = self.kb.state.leds();
            self.backend.set_leds(l.caps, l.num, l.scroll);
        }
    }

    /// Ayardan ve oturum durumundan bağımsız, her zaman çalışan tuşlar.
    fn escape_keys(&mut self, code: u32, sym: u32, mods: u32) -> bool {
        if mods & CTRL_ALT != CTRL_ALT {
            return false;
        }
        if let Some(vt) = vt_key(code, sym) {
            info!("VT {vt}'e geçiliyor");
            self.backend.switch_vt(vt);
            return true;
        }
        if code == KEY_BACKSPACE {
            // Kilitliyken çıkmak, oturumu parolasız bırakırdı.
            if self.lock.is_some() {
                return false;
            }
            warn!("acil çıkış (Ctrl+Alt+Backspace)");
            self.running = false;
            return true;
        }
        false
    }

    fn key_binds(&mut self, code: u32, base: u32, sym: u32, mods: u32) -> bool {
        if code == KEY_ESC && std::mem::take(&mut self.kill_pick) {
            return true;
        }
        if code == KEY_ESC && self.drag_active() {
            self.drag_cancel();
            return true;
        }
        // Durdurucudan önce: dizi sürerken seçilen pencere kısayolları durdursa da rakamlar ona gitmez.
        if let Some((ws, m)) = self.kb.digits
            && m == mods
            && let Some(n) = digit_of(&self.cfg.binds, mods, code, base, sym)
        {
            if let Some(w) = self.windows_in_order(ws).get(n as usize - 1) {
                self.show_window(*w);
            }
            return true;
        }
        if self.shortcuts_inhibited() {
            // Kaçış: SUPER+SHIFT+Esc durdurucuyu kapatır.
            if mods == SUPER_SHIFT && code == KEY_ESC {
                self.break_inhibitor();
                return true;
            }
            return false;
        }
        let locked = self.lock.is_some();
        let hit = self.cfg.binds.iter().filter(|b| (!locked || b.locked) && matches_key(b, mods, code, base, sym));
        let hit: Vec<(Action, bool)> = dedupe_binds(hit).into_iter().map(|b| (b.action.clone(), b.repeat)).collect();
        if hit.is_empty() {
            return false;
        }
        let rep: Vec<Action> = hit.iter().filter(|h| h.1).map(|h| h.0.clone()).collect();
        if !rep.is_empty() && self.cfg.input.repeat_rate > 0 {
            self.kb.repeat = Some((code, rep));
            let d = self.cfg.input.repeat_delay as u64;
            self.arm(Tm::BindRepeat, d);
        }
        for (a, _) in &hit {
            self.action(a);
        }
        // Değiştiricisiz bağda dizinin biteceği an olmazdı.
        let first = hit.iter().find_map(|(a, _)| match a {
            Action::Workspace(WorkspaceTarget::Id(n)) => Some(*n as i32),
            _ => None,
        });
        self.kb.digits = first.filter(|_| mods != 0 && self.cfg.general.workspace_then_window).map(|ws| (ws, mods));
        true
    }

    /// Dizi; alan başka yoldan (IPC, çubuk, öteki ekran) değişince, oturum kilitlenince ve ayarda kapatılınca biter.
    pub fn check_digits(&mut self) {
        let ok = self.cfg.general.workspace_then_window && self.lock.is_none();
        let ws = self.current_ws();
        self.kb.digits = self.kb.digits.filter(|d| ok && d.0 == ws);
    }

    pub fn bind_repeat(&mut self) {
        let Some((_, acts)) = self.kb.repeat.clone() else { return };
        let ms = 1000 / self.cfg.input.repeat_rate.max(1) as u64;
        self.arm(Tm::BindRepeat, ms.max(1));
        for a in &acts {
            self.action(a);
        }
    }

    /// VT değişirken basılı kalanlar bırakılmış sayılır: olayları bize gelmeyecek.
    pub fn release_all_input(&mut self) {
        let t = jw_sys::now_ms();
        for k in self.kb.pressed.clone() {
            self.kb.state.key(k, false);
            self.send_key(t, k, false);
        }
        self.kb.pressed.clear();
        self.kb.consumed.clear();
        self.kb.digits = None;
        self.kb.repeat = None;
        self.disarm(Tm::BindRepeat);
        self.send_modifiers();
        for b in self.ptr.buttons.clone() {
            self.button(t, b, false);
        }
        self.ptr.consumed.clear();
        self.cancel_grabs();
        self.ptr.swipe = None;
    }

    // ---- fare ----

    pub fn center_pointer(&mut self) {
        if let Some(o) = self.outs.first() {
            (self.ptr.x, self.ptr.y) = (o.x as f64 + o.lw as f64 / 2.0, o.y as f64 + o.lh as f64 / 2.0);
        }
    }

    pub fn clamp_pointer(&mut self) {
        let (x, y) = (self.ptr.x, self.ptr.y);
        if self.output_at(x, y).is_some() {
            return;
        }
        // En yakın çıktının içine çek. Son piksel dahil olsun diye kenardan çok az içeride.
        let near = |o: &Output| {
            let e = 1.0 / 256.0;
            let cx = x.clamp(o.x as f64, (o.x + o.lw) as f64 - e);
            let cy = y.clamp(o.y as f64, (o.y + o.lh) as f64 - e);
            (cx, cy, (cx - x).powi(2) + (cy - y).powi(2))
        };
        let best = self.outs.iter().filter(|o| o.lw > 0 && o.lh > 0).map(near).min_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((x, y, _)) = best {
            (self.ptr.x, self.ptr.y) = (x, y);
        }
    }

    fn motion(&mut self, time: u32, d: (f64, f64), raw: (f64, f64)) {
        if ![d.0, d.1, raw.0, raw.1].iter().all(|v| v.is_finite()) {
            return;
        }
        let (locked, confine) = match self.active_constraint() {
            Some(c) if c.locked => (true, None),
            Some(c) => (false, Some((c.surf, c.region.clone()))),
            None => (false, None),
        };
        let mut moved = false;
        if !locked {
            let old = (self.ptr.x, self.ptr.y);
            (self.ptr.x, self.ptr.y) = (old.0 + d.0, old.1 + d.1);
            self.clamp_pointer();
            if let Some((sid, region)) = confine {
                self.confine(sid, region, old);
            }
            if (self.ptr.x, self.ptr.y) != old {
                self.pointer_moved();
                moved = self.track_pointer(time, true);
            }
        }
        let Some((_, c)) = self.ptr.focus.filter(|_| self.ptr.grab == Grab::None) else { return };
        let rel = self.clients.get(&c).map(|c| c.seat.relative.clone()).unwrap_or_default();
        if !rel.is_empty() {
            let us = jw_sys::now_ns() / 1000;
            for (r, _) in &rel {
                let args = [
                    Arg::Uint((us >> 32) as u32),
                    Arg::Uint(us as u32),
                    Arg::fixed(d.0),
                    Arg::fixed(d.1),
                    Arg::fixed(raw.0),
                    Arg::fixed(raw.1),
                ];
                self.ev(c, *r, proto::zwp_relative_pointer_v1::ev::RELATIVE_MOTION, &args);
            }
        }
        if moved || !rel.is_empty() {
            for p in self.pointers(c) {
                self.ev(c, p, proto::wl_pointer::ev::FRAME, &[]);
            }
        }
    }

    /// İşaretçiyi yüzeyin izin verdiği bölgede tutar; dışarı taşan eksen eski değerinde kalır.
    fn confine(&mut self, sid: Sid, region: Option<Region>, old: (f64, f64)) {
        let Some((ox, oy)) = self.surface_pos(sid) else { return };
        let mut r = self.input_region(sid);
        if let Some(k) = region {
            r.intersect_region(&k);
        }
        let inside = |x: f64, y: f64| r.contains((x - ox).floor() as i32, (y - oy).floor() as i32);
        let new = (self.ptr.x, self.ptr.y);
        let pick = [new, (new.0, old.1), (old.0, new.1), old].into_iter().find(|p| inside(p.0, p.1));
        (self.ptr.x, self.ptr.y) = pick.unwrap_or(old);
    }

    /// Sahne, işaretçi oynamadan değişti: altındaki yüzeyi günceller ama pencere odağını değiştirmez.
    pub fn refresh_pointer(&mut self) {
        let t = jw_sys::now_ms();
        if self.ptr.grab == Grab::None && self.track_pointer(t, false)
            && let Some((_, c)) = self.ptr.focus
        {
            for p in self.pointers(c) {
                self.ev(c, p, proto::wl_pointer::ev::FRAME, &[]);
            }
        }
    }

    /// İşaretçinin altını bulur ve odağı/konumu bildirir. `true` = `motion` gönderildi, `frame` bekliyor.
    fn track_pointer(&mut self, time: u32, real: bool) -> bool {
        match self.ptr.grab {
            Grab::Move { win, off } => {
                self.drag_window(win, off);
                return false;
            }
            Grab::Resize { win, edge, start, rect } => {
                self.drag_edge(win, edge, start, rect);
                return false;
            }
            Grab::None => {}
        }
        if self.drag_active() {
            let to = self.hit(self.ptr.x, self.ptr.y);
            self.drag_motion(time, to);
            return false;
        }
        let edge = self.edge_at();
        let shape = edge.map(|e| edge_shape(e.1));
        if self.ptr.shape_override != shape {
            self.ptr.shape_override = shape;
            self.ptr.image_dirty = true;
            self.schedule_all();
        }
        let to = if edge.is_some() {
            None
        } else if !self.ptr.buttons.is_empty() && self.ptr.focus.is_some() {
            // Örtük tutuş: düğme basılıyken olaylar ilk yüzeye gider.
            self.ptr.focus.and_then(|(s, _)| {
                let (x, y) = self.surface_pos(s)?;
                Some((s, self.ptr.x - x, self.ptr.y - y))
            })
        } else {
            self.hit(self.ptr.x, self.ptr.y).filter(|h| {
                // Popup tutuşu varken yalnızca sahibinin yüzeyleri olay alır.
                self.popup_grab.last().and_then(|p| self.popups.get(p)).is_none_or(|p| {
                    self.surfs.get(&h.0).is_some_and(|s| s.client == p.client)
                })
            })
        };
        let win = edge.map(|e| e.0).or_else(|| to.and_then(|t| self.window_of(t.0)));
        let moved = self.set_ptr_focus(to);
        if self.ptr.hover != win {
            self.ptr.hover = win;
            if real && self.may_follow() && let Some(w) = win && self.active != Some(w) {
                self.focus_still(w);
            }
        }
        if real && self.lock.is_none() && let Some(o) = self.output_at(self.ptr.x, self.ptr.y).map(|o| o.id)
            && o != self.focused_out
        {
            self.focus_output(o);
            if win.is_none() && self.cfg.general.focus_follows_mouse {
                match self.best_window() {
                    Some(w) => self.focus_still(w),
                    None => self.focus_best(),
                }
            }
        }
        if moved && let Some((_, c)) = self.ptr.focus {
            let (x, y) = (self.ptr.sx, self.ptr.sy);
            for p in self.pointers(c) {
                self.ev(c, p, proto::wl_pointer::ev::MOTION, &[Arg::Uint(time), Arg::fixed(x), Arg::fixed(y)]);
            }
        }
        if self.constraints.iter().any(|k| !k.active) {
            self.update_constraint();
        }
        moved
    }

    /// İşaretçi, boyutu değişebilen yüzen bir pencerenin kenarında mı? Üstünü başka pencere, çubuk ya da menü örtüyorsa hayır.
    fn edge_at(&self) -> Option<(Wid, (i32, i32))> {
        if self.lock.is_some()
            || self.kill_pick
            || !self.ptr.buttons.is_empty()
            || !self.popup_grab.is_empty()
            || self.constraints.iter().any(|k| k.active)
        {
            return None;
        }
        let (x, y) = (self.ptr.x, self.ptr.y);
        let oid = self.output_at(x, y)?.id;
        let key = |w: &wm::Win| (self.outs.iter().any(|o| o.special == Some(w.ws)), w.stack_key());
        let (w, edge) = self
            .wins
            .values()
            .filter(|w| w.floating && w.fs == 0 && self.win_visible(w))
            .filter(|w| w.min.0 == 0 || w.min != w.max)
            .filter(|w| self.wss.get(&w.ws).is_some_and(|s| s.out == oid))
            .filter_map(|w| Some((w, edge_of(w.rect, x, y)?)))
            .max_by_key(|(w, _)| key(w))?;
        let clear = match self.hit(x, y).map(|h| self.root(h.0)) {
            None => true,
            Some(s) => match self.surfs.get(&s)?.role {
                Role::Toplevel(u) => u == w.id || self.wins.get(&u).is_some_and(|u| key(u) < key(w)),
                // Duvar kâğıdı ve alt katman pencerelerin altındadır.
                Role::Layer(l) => self.layers.get(&l).is_some_and(|l| l.cur.layer < 2),
                _ => false,
            },
        };
        clear.then_some((w.id, edge))
    }

    fn may_follow(&self) -> bool {
        self.cfg.general.focus_follows_mouse
            && self.lock.is_none()
            && self.ptr.buttons.is_empty()
            && self.popup_grab.is_empty()
            && !(self.kb_layer.is_some() && self.kb.layer_sticky)
    }

    /// Yüzeyin (alt yüzey/popup dahil) ait olduğu pencere.
    pub fn window_of(&self, sid: Sid) -> Option<Wid> {
        let root = self.root(sid);
        match self.surfs.get(&root)?.role {
            Role::Toplevel(w) => Some(w),
            Role::Popup(p) => match self.surfs.get(&self.popup_root(p)?)?.role {
                Role::Toplevel(w) => Some(w),
                _ => None,
            },
            _ => None,
        }
    }

    fn button(&mut self, time: u32, code: u32, pressed: bool) {
        if !pressed {
            if let Some(i) = self.ptr.consumed.iter().position(|b| *b == code) {
                self.ptr.consumed.remove(i);
                if self.ptr.consumed.is_empty() {
                    if self.drag_active() {
                        self.drag_drop(time);
                    }
                    self.end_grab();
                }
                return;
            }
            if !self.ptr.buttons.contains(&code) {
                return;
            }
            self.ptr.buttons.retain(|b| *b != code);
            self.send_button(time, code, false);
            if self.ptr.buttons.is_empty() {
                self.dirty_pointer = true;
                if let Some(w) = self.ptr.clicked.take() {
                    self.reveal(w);
                }
            }
            return;
        }
        if self.ptr.grab != Grab::None || self.drag_active() {
            self.ptr.consumed.push(code);
            return;
        }
        if self.lock.is_none() && std::mem::take(&mut self.kill_pick) {
            self.ptr.consumed.push(code);
            let w = self.hit(self.ptr.x, self.ptr.y).and_then(|h| self.window_of(h.0));
            if let Some(c) = w.and_then(|w| self.wins.get(&w)).map(|w| w.client) {
                info!("istemci {c} kullanıcı isteğiyle koparılıyor");
                self.drop_client(c);
            }
            return;
        }
        if self.ptr.buttons.is_empty() {
            if self.dirty_layout || self.dirty_pointer {
                // Aynı döngüde sahne değiştiyse tıklama eski konuma gitmesin.
                self.dirty_pointer = false;
                self.refresh_pointer();
            }
            let mods = self.kb.state.mod_mask().bits();
            if self.mouse_binds(code, mods) {
                self.ptr.consumed.push(code);
                return;
            }
            if code == BTN_LEFT && let Some((w, edge)) = self.edge_at() {
                self.ptr.consumed.push(code);
                self.start_resize(w, edge);
                return;
            }
            let hit = self.hit(self.ptr.x, self.ptr.y).map(|h| h.0);
            if let Some(p) = self.popup_grab.last().and_then(|p| self.popups.get(p)) {
                let c = p.client;
                if hit.and_then(|s| self.surfs.get(&s)).map(|s| s.client) != Some(c) {
                    // Menünün dışına tıklama yalnızca menüyü kapatır.
                    self.dismiss_popups();
                    self.ptr.consumed.push(code);
                    return;
                }
            }
            if let Some(s) = hit {
                self.click_focus(s);
            }
        }
        if self.ptr.focus.is_some() {
            self.ptr.buttons.push(code);
            self.send_button(time, code, true);
        } else {
            self.ptr.consumed.push(code);
        }
    }

    fn click_focus(&mut self, sid: Sid) {
        if self.lock.is_some() || !self.popup_grab.is_empty() {
            return;
        }
        if let Some(w) = self.window_of(sid) {
            self.focus_still(w);
            self.ptr.clicked = Some(w);
            self.raise(w);
            return;
        }
        if let Some(Role::Layer(l)) = self.surfs.get(&self.root(sid)).map(|s| s.role)
            && self.layers.get(&l).is_some_and(|l| l.cur.kb != 0)
            && self.kb_layer != Some(l)
        {
            self.kb_layer = Some(l);
            self.kb.layer_sticky = false;
            self.dirty_focus = true;
        }
    }

    fn send_button(&mut self, time: u32, code: u32, pressed: bool) {
        // Tıklamayla değişen klavye odağı, düğmeden önce bildirilmeli.
        if self.dirty_focus {
            self.dirty_focus = false;
            self.update_kb_focus();
        }
        let Some((_, c)) = self.ptr.focus else { return };
        let serial = self.input_serial(c);
        for p in self.pointers(c) {
            let args = [Arg::Uint(serial), Arg::Uint(time), Arg::Uint(code), Arg::Uint(pressed as u32)];
            self.ev(c, p, proto::wl_pointer::ev::BUTTON, &args);
            self.ev(c, p, proto::wl_pointer::ev::FRAME, &[]);
        }
    }

    fn mouse_binds(&mut self, code: u32, mods: u32) -> bool {
        let locked = self.lock.is_some();
        let hit = self
            .cfg
            .binds
            .iter()
            .filter(|b| (!locked || b.locked) && b.trigger.mods.bits() == mods && b.trigger.key == TriggerKey::Mouse(code));
        let acts: Vec<Action> = dedupe_binds(hit).into_iter().map(|b| b.action.clone()).collect();
        for a in &acts {
            let win = self.hit(self.ptr.x, self.ptr.y).and_then(|h| self.window_of(h.0)).filter(|_| !locked);
            match (a, win) {
                (Action::MoveMouse, Some(w)) => self.start_move(w),
                (Action::ResizeMouse, Some(w)) => {
                    // Tutulan köşe, işaretçiye en yakın olandır.
                    let r = self.wins.get(&w).map(|w| w.rect).unwrap_or_default();
                    let near = |p: f64, s: i32, l: i32| if p < s as f64 + l as f64 / 2.0 { -1 } else { 1 };
                    self.start_resize(w, (near(self.ptr.x, r.x, r.w), near(self.ptr.y, r.y, r.h)));
                }
                (a, _) => self.action(a),
            }
        }
        if !acts.is_empty() {
            self.kb.digits = None;
        }
        !acts.is_empty()
    }

    // ---- fareyle taşıma ve boyutlandırma ----

    fn begin_grab(&mut self, win: Wid, g: Grab, shape: &'static str) {
        self.focus_still(win);
        self.ptr.clicked = None;
        self.raise(win);
        // İstemcide basılı düğmeler: bırakılmaları artık tutuşu bitirir, istemciye gitmez.
        let b = std::mem::take(&mut self.ptr.buttons);
        self.ptr.consumed.extend(b);
        self.set_ptr_focus(None);
        self.ptr.grab = g;
        self.ptr.shape_override = Some(shape);
        self.ptr.image_dirty = true;
        self.schedule_all();
    }

    pub fn start_move(&mut self, win: Wid) {
        let Some(w) = self.wins.get(&win).filter(|w| w.mapped && w.fs == 0) else { return };
        let off = (self.ptr.x - w.rect.x as f64, self.ptr.y - w.rect.y as f64);
        self.begin_grab(win, Grab::Move { win, off }, "grabbing");
    }

    pub fn start_resize(&mut self, win: Wid, edge: (i32, i32)) {
        let Some(w) = self.wins.get_mut(&win).filter(|w| w.mapped && w.fs == 0) else { return };
        w.resizing = Some(edge);
        let g = Grab::Resize { win, edge, start: (self.ptr.x, self.ptr.y), rect: w.rect };
        self.begin_grab(win, g, edge_shape(edge));
        self.update_conf(win, false);
    }

    fn drag_window(&mut self, win: Wid, off: (f64, f64)) {
        let to = self.output_at(self.ptr.x, self.ptr.y).map(|o| (o.id, o.special.unwrap_or(o.ws)));
        let Some(w) = self.wins.get_mut(&win) else { return };
        if !w.floating {
            return; // yer değiştirme bırakınca yapılır
        }
        w.rect.x = (self.ptr.x - off.0).round() as i32;
        w.rect.y = (self.ptr.y - off.1).round() as i32;
        w.float_rect = Some(w.rect);
        let ws = w.ws;
        if let Some((oid, target)) = to
            && self.wss.get(&ws).map(|s| s.out) != Some(oid)
        {
            // Pencere işaretçiyle birlikte öteki ekranın alanına geçer; konumu korunur.
            let keep = self.wins.get(&win).map(|w| w.rect);
            self.move_to_ws(win, target, true);
            if let (Some(w), Some(r)) = (self.wins.get_mut(&win), keep) {
                w.rect = r;
            }
        }
        self.schedule_all();
    }

    fn drag_edge(&mut self, win: Wid, edge: (i32, i32), start: (f64, f64), rect: Rect) {
        let Some(w) = self.wins.get_mut(&win) else { return };
        let d = ((self.ptr.x - start.0).round() as i32, (self.ptr.y - start.1).round() as i32);
        if w.floating {
            let b2 = (w.rect.w - w.size.0, w.rect.h - w.size.1);
            let want = (rect.w - b2.0 + d.0 * edge.0, rect.h - b2.1 + d.1 * edge.1);
            w.want = wm::clamp_size(w, want);
            self.update_conf(win, false);
            return;
        }
        let (ws, r) = (w.ws, w.rect);
        let scroll = self.cfg.general.layout == LayoutKind::Scroll;
        let Some((oid, area)) = self.win_out_area(ws) else { return };
        // Önceki adım henüz çizilmediyse bekle; `release_hold` son konumla sürdürür.
        if self.out(oid).is_some_and(|o| !o.hold.is_empty()) || self.dirty_layout {
            return;
        }
        let Some(s) = self.wss.get_mut(&ws) else { return };
        let mut done = false;
        // İstenen kenar ile şimdiki kenarın farkı: en küçük boyuta takılsa da işaretçiyle eşleşir.
        let want_x = if edge.0 < 0 { rect.x } else { rect.x + rect.w } + d.0;
        let now_x = if edge.0 < 0 { r.x } else { r.x + r.w };
        // Şerit sınırlarda kayınca kenar işaretçiden ayrılır; konuma bakmak genişliği her olayda büyütürdü.
        let dx = if scroll { (rect.w - r.w) * edge.0 + d.0 } else { want_x - now_x };
        let want_y = if edge.1 < 0 { rect.y } else { rect.y + rect.h } + d.1;
        let now_y = if edge.1 < 0 { r.y } else { r.y + r.h };
        for (e, delta, lo, hi) in
            [(edge.0, dx, Dir::Left, Dir::Right), (edge.1, want_y - now_y, Dir::Up, Dir::Down)]
        {
            if e != 0 && delta != 0 {
                done |= s.layout.move_edge(win, if e < 0 { lo } else { hi }, delta * e, wm::lrect(area));
            }
        }
        self.dirty_layout |= done;
    }

    fn win_out_area(&self, ws: i32) -> Option<(u32, Rect)> {
        let o = self.out(self.wss.get(&ws)?.out)?;
        Some((o.id, o.usable))
    }

    /// Bekleme bitti: fare bu arada ilerlediyse boyutlandırma yeni konumla sürer.
    pub fn continue_resize(&mut self) {
        if let Grab::Resize { win, edge, start, rect } = self.ptr.grab {
            self.drag_edge(win, edge, start, rect);
        }
    }

    fn end_grab(&mut self) {
        let g = std::mem::take(&mut self.ptr.grab);
        if self.ptr.shape_override.take().is_some() {
            self.ptr.image_dirty = true;
        }
        self.dirty_pointer = true;
        match g {
            Grab::None => {}
            Grab::Resize { win, .. } => {
                if let Some(w) = self.wins.get_mut(&win) {
                    w.resizing = None;
                    self.update_conf(win, false);
                }
                self.reveal(win);
            }
            Grab::Move { win, .. } => {
                let Some(w) = self.wins.get(&win).filter(|w| w.mapped && !w.floating) else { return };
                let ws = w.ws;
                let under = self.hit(self.ptr.x, self.ptr.y).and_then(|h| self.window_of(h.0));
                let to = self.output_at(self.ptr.x, self.ptr.y).map(|o| (o.id, o.special.unwrap_or(o.ws)));
                let same = under.filter(|u| *u != win && self.wins.get(u).is_some_and(|u| u.ws == ws && !u.floating));
                if let Some(u) = same {
                    if let Some(s) = self.wss.get_mut(&ws) {
                        self.dirty_layout |= s.layout.swap(win, u);
                    }
                } else if let Some((o, t)) = to
                    && self.wss.get(&ws).map(|s| s.out) != Some(o)
                {
                    self.move_to_ws(win, t, true);
                }
                self.reveal(win);
            }
        }
    }

    /// Tutuşları sonuçsuz bitirir (kilit, VT değişimi).
    pub fn cancel_grabs(&mut self) {
        if self.drag_active() {
            self.drag_cancel();
        }
        match self.ptr.grab {
            Grab::Resize { .. } => self.end_grab(),
            _ => self.ptr.grab = Grab::None,
        }
        self.ptr.shape_override = None;
        self.ptr.image_dirty = true;
    }

    pub fn ptr_grab_window_gone(&mut self, wid: Wid) {
        if let Grab::Move { win, .. } | Grab::Resize { win, .. } = self.ptr.grab
            && win == wid
        {
            self.ptr.grab = Grab::None;
            self.ptr.shape_override = None;
            self.ptr.image_dirty = true;
        }
        if self.ptr.hover == Some(wid) {
            self.ptr.hover = None;
        }
    }

    // ---- kaydırma ----

    fn scroll(&mut self, time: u32, source: ScrollSource, d: (f64, f64), v120: (i32, i32), stop: bool) {
        use proto::wl_pointer::{axis::*, axis_source, ev};
        if source == ScrollSource::Wheel && v120.1 != 0 && self.wheel_binds(v120.1) {
            return;
        }
        let Some((_, c)) = self.ptr.focus.filter(|_| self.ptr.grab == Grab::None) else { return };
        // Eski istemciler tam tık bekler; yüksek çözünürlüklü tekerlekte tıklar birikir.
        let mut clicks = (0, 0);
        if source == ScrollSource::Wheel {
            self.ptr.acc = (self.ptr.acc.0 + v120.0, self.ptr.acc.1 + v120.1);
            clicks = (self.ptr.acc.0 / 120, self.ptr.acc.1 / 120);
            self.ptr.acc = (self.ptr.acc.0 % 120, self.ptr.acc.1 % 120);
        }
        let was = self.ptr.axis_on;
        for p in self.pointers(c) {
            let ver = self.obj(c, p).map_or(1, |o| o.ver);
            let src = if source == ScrollSource::Wheel { axis_source::WHEEL } else { axis_source::FINGER };
            self.ev(c, p, ev::AXIS_SOURCE, &[Arg::Uint(src)]);
            for (axis, v, hi, click, on) in [
                (VERTICAL_SCROLL, d.1, v120.1, clicks.1, was.1),
                (HORIZONTAL_SCROLL, d.0, v120.0, clicks.0, was.0),
            ] {
                if v != 0.0 {
                    if source == ScrollSource::Wheel {
                        if ver >= 8 {
                            self.ev(c, p, ev::AXIS_VALUE120, &[Arg::Uint(axis), Arg::Int(hi)]);
                        } else if click != 0 {
                            self.ev(c, p, ev::AXIS_DISCRETE, &[Arg::Uint(axis), Arg::Int(click)]);
                        }
                    }
                    self.ev(c, p, ev::AXIS, &[Arg::Uint(time), Arg::Uint(axis), Arg::fixed(v)]);
                } else if stop && on {
                    self.ev(c, p, ev::AXIS_STOP, &[Arg::Uint(time), Arg::Uint(axis)]);
                }
            }
            self.ev(c, p, ev::FRAME, &[]);
        }
        self.ptr.axis_on = if stop || source == ScrollSource::Wheel {
            (false, false)
        } else {
            (was.0 || d.0 != 0.0, was.1 || d.1 != 0.0)
        };
    }

    fn wheel_binds(&mut self, v120: i32) -> bool {
        let mods = self.kb.state.mod_mask().bits();
        let key = if v120 < 0 { TriggerKey::WheelUp } else { TriggerKey::WheelDown };
        let locked = self.lock.is_some();
        let hit = self
            .cfg
            .binds
            .iter()
            .filter(|b| (!locked || b.locked) && b.trigger.mods.bits() == mods && b.trigger.key == key);
        let acts: Vec<Action> = dedupe_binds(hit).into_iter().map(|b| b.action.clone()).collect();
        if acts.is_empty() {
            self.ptr.bind_acc = 0;
            return false;
        }
        self.kb.digits = None;
        if self.ptr.bind_acc.signum() != v120.signum() {
            self.ptr.bind_acc = 0;
        }
        self.ptr.bind_acc += v120;
        while self.ptr.bind_acc.abs() >= 120 {
            self.ptr.bind_acc -= 120 * v120.signum();
            for a in &acts {
                self.action(a);
            }
        }
        true
    }

    // ---- dokunmatik yüzey hareketleri ----

    fn swipe_update(&mut self, time: u32, dx: f64, dy: f64) {
        let Some(mut s) = self.ptr.swipe else { return };
        if s.ours {
            s.dx += dx;
            // Hareket başına bir geçiş; sola kaydırma sonraki alandır (Hyprland varsayılanı).
            if !s.done && s.dx.abs() >= SWIPE_STEP {
                s.done = true;
                self.swipe_ws(if s.dx < 0.0 { 1 } else { -1 });
            }
            self.ptr.swipe = Some(s);
            return;
        }
        let Some((_, c)) = self.ptr.focus else { return };
        let list = self.clients.get(&c).map(|c| c.seat.swipe.clone()).unwrap_or_default();
        for g in list {
            let args = [Arg::Uint(time), Arg::fixed(dx), Arg::fixed(dy)];
            self.ev(c, g, proto::zwp_pointer_gesture_swipe_v1::ev::UPDATE, &args);
        }
    }

    /// Var olan komşu alana; sondaysa ve alan doluysa yeni boş alana.
    fn swipe_ws(&mut self, d: i32) {
        let cur = self.out(self.focused_out).map_or(1, |o| o.ws);
        let used = |s: &Server, i: i32| s.wins.values().any(|w| w.mapped && w.ws == i);
        let next = if d > 0 {
            let n = self.wss.keys().copied().find(|i| *i > cur && used(self, *i));
            n.or_else(|| used(self, cur).then_some(cur + 1))
        } else {
            self.wss.keys().rev().copied().find(|i| *i > 0 && *i < cur && used(self, *i)).or((cur > 1).then_some(cur - 1))
        };
        if let Some(n) = next.filter(|n| *n <= self.cfg.general.workspaces as i32) {
            self.action(&Action::Workspace(WorkspaceTarget::Id(n as u32)));
        }
    }

    fn gesture_begin(&mut self, swipe: bool, time: u32, fingers: u32) {
        let Some((s, c)) = self.ptr.focus else { return };
        let o = self.surfs.get(&s).map_or(0, |s| s.obj);
        let serial = self.input_serial(c);
        let list = self.clients.get(&c).map(|c| if swipe { c.seat.swipe.clone() } else { c.seat.pinch.clone() });
        for g in list.unwrap_or_default() {
            // begin/update/end numaraları iki arayüzde de aynıdır.
            let args = [Arg::Uint(serial), Arg::Uint(time), Arg::Object(o), Arg::Uint(fingers)];
            self.ev(c, g, proto::zwp_pointer_gesture_swipe_v1::ev::BEGIN, &args);
        }
    }

    fn gesture_end(&mut self, swipe: bool, time: u32, cancelled: bool) {
        let Some((_, c)) = self.ptr.focus else { return };
        let serial = self.next_serial();
        let list = self.clients.get(&c).map(|c| if swipe { c.seat.swipe.clone() } else { c.seat.pinch.clone() });
        for g in list.unwrap_or_default() {
            let args = [Arg::Uint(serial), Arg::Uint(time), Arg::Int(cancelled as i32)];
            self.ev(c, g, proto::zwp_pointer_gesture_swipe_v1::ev::END, &args);
        }
    }

    pub fn cursor_shape(&self) -> CursorSrc {
        match self.ptr.shape_override {
            Some(s) => CursorSrc::Shape(s),
            None => self.ptr.cursor.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_corners() {
        let r = Rect::new(100, 100, 400, 300);
        let e = |x: i32, y: i32| edge_of(r, x as f64, y as f64);
        assert_eq!((e(300, 250), e(110, 250), e(80, 250), e(300, 420)), (None, None, None, None));
        assert_eq!((e(95, 250), e(101, 250), e(505, 250)), (Some((-1, 0)), Some((-1, 0)), Some((1, 0))));
        assert_eq!((e(300, 95), e(300, 405)), (Some((0, -1)), Some((0, 1))));
        assert_eq!((e(95, 95), e(505, 390), e(490, 405)), (Some((-1, -1)), Some((1, 1)), Some((1, 1))));
    }

    #[test]
    fn vt_keys() {
        assert_eq!(vt_key(59, 0), Some(1));
        assert_eq!(vt_key(68, 0), Some(10));
        assert_eq!((vt_key(87, 0), vt_key(88, 0)), (Some(11), Some(12)));
        assert_eq!(vt_key(30, 0x1008_fe03), Some(3));
        assert_eq!(vt_key(30, b'a' as u32), None);
    }

    #[test]
    fn turkish_i_variants_run_once() {
        let cfg = jw_config::Config::builtin();
        let km = jw_xkb::Keymap::from_names("tr", "", "").unwrap();
        let mut st = jw_xkb::State::new(&km);
        st.key(125, true);
        for code in [23, 40] {
            // I ve İ tuşları
            let (b, s) = (st.base_keysym(code), st.keysym(code));
            let hit: Vec<&Bind> = cfg.binds.iter().filter(|x| matches_key(x, 1 << 6, code, b, s)).collect();
            assert!(!hit.is_empty(), "{code}");
            assert_eq!(dedupe_binds(hit).len(), 1);
        }
        st.key(42, true);
        let (b, s) = (st.base_keysym(2), st.keysym(2));
        assert_eq!(cfg.binds.iter().filter(|x| matches_key(x, 1 << 6 | 1, 2, b, s)).count(), 1, "SUPER+SHIFT+1");
        assert_eq!(cfg.binds.iter().filter(|x| matches_key(x, 1 << 6, 2, b, s)).count(), 1);
    }
}

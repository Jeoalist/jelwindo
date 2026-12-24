//! wlr-layer-shell: çubuklar, başlatıcılar, duvar kağıdı.

use crate::debug;
use crate::state::*;
use jw_ipc::IpcEvent;
use jw_wire::{Arg, proto};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LState {
    pub size: (i32, i32),
    pub anchor: u32,
    pub zone: i32,
    /// üst, sağ, alt, sol
    pub margin: (i32, i32, i32, i32),
    pub kb: u32,
    pub layer: u32,
    pub edge: u32,
}

pub struct LayerSurf {
    pub client: Cid,
    pub obj: u32,
    pub surf: Sid,
    pub out: u32,
    pub namespace: String,
    pub cur: LState,
    pend: LState,
    pub mapped: bool,
    /// İlk (tamponsuz) commit yapıldı.
    ready: bool,
    closed: bool,
    sent: Vec<u32>,
    acked: bool,
    last: Option<(i32, i32)>,
    /// Küresel mantıksal.
    pub rect: Rect,
}

const TOP: u32 = 1;
const BOTTOM: u32 = 2;
const LEFT: u32 = 4;
const RIGHT: u32 = 8;

/// Katmanı `area` içine yerleştirir.
fn layout(s: &LState, area: Rect) -> Rect {
    let axis = |lo: bool, hi: bool, start: i32, len: i32, size: i32, m0: i32, m1: i32| {
        if lo && hi && size == 0 {
            (start + m0, (len - m0 - m1).max(1))
        } else if lo == hi {
            (start + (len - size) / 2 + if lo { (m0 - m1) / 2 } else { 0 }, size)
        } else if lo {
            (start + m0, size)
        } else {
            (start + len - size - m1, size)
        }
    };
    let a = |b: u32| s.anchor & b != 0;
    let (x, w) = axis(a(LEFT), a(RIGHT), area.x, area.w, s.size.0, s.margin.3, s.margin.1);
    let (y, h) = axis(a(TOP), a(BOTTOM), area.y, area.h, s.size.1, s.margin.0, s.margin.2);
    Rect::new(x, y, w, h)
}

/// Ayırdığı kenar; belirsizse `None` (ör. köşeye bağlı ve v5 kenarı verilmemiş).
fn exclusive_edge(s: &LState) -> Option<u32> {
    if s.zone <= 0 {
        return None;
    }
    if s.edge != 0 {
        return Some(s.edge);
    }
    match s.anchor {
        a if a == TOP || a == TOP | LEFT | RIGHT => Some(TOP),
        a if a == BOTTOM || a == BOTTOM | LEFT | RIGHT => Some(BOTTOM),
        a if a == LEFT || a == LEFT | TOP | BOTTOM => Some(LEFT),
        a if a == RIGHT || a == RIGHT | TOP | BOTTOM => Some(RIGHT),
        _ => None,
    }
}

fn reserve(s: &LState, u: &mut Rect) {
    let take = |m: i32, len: i32| (s.zone.saturating_add(m)).clamp(0, (len - 1).max(0));
    match exclusive_edge(s) {
        Some(TOP) => {
            let z = take(s.margin.0, u.h);
            (u.y, u.h) = (u.y + z, u.h - z);
        }
        Some(BOTTOM) => u.h -= take(s.margin.2, u.h),
        Some(LEFT) => {
            let z = take(s.margin.3, u.w);
            (u.x, u.w) = (u.x + z, u.w - z);
        }
        Some(RIGHT) => u.w -= take(s.margin.1, u.w),
        _ => {}
    }
}

impl Server {
    pub fn layer_shell_req(&mut self, c: Cid, id: u32, op: u16, ver: u32, a: &mut Args) {
        use proto::zwlr_layer_shell_v1::{error, req};
        if op != req::GET_LAYER_SURFACE {
            return;
        }
        let (n, s, o, layer, ns) = (a.uint(), a.uint(), a.uint(), a.uint(), a.str());
        let Some(sid) = self.surf_arg(c, s) else { return };
        if !self.role_room(c, self.layers.values().filter(|l| l.client == c).count()) {
            return;
        }
        let lid = self.new_id();
        if layer > 3 {
            return self.perr(c, id, error::INVALID_LAYER, "geçersiz katman");
        }
        if self.surfs.get(&sid).is_some_and(|s| s.buf.is_some()) {
            return self.perr(c, id, error::ALREADY_CONSTRUCTED, "yüzeyde zaten tampon var");
        }
        if matches!(self.surfs.get(&sid).map(|s| s.role), Some(Role::Layer(l)) if self.layers.contains_key(&l))
            || !self.set_role(sid, Role::Layer(lid))
        {
            return self.perr(c, id, error::ROLE, "yüzeyin zaten rolü var");
        }
        let out = match self.obj(c, o).map(|o| &o.data) {
            Some(Obj::Output(o)) => *o,
            _ => self.focused_out,
        };
        let st = LState { layer, ..LState::default() };
        let l = LayerSurf {
            client: c,
            obj: n,
            surf: sid,
            out,
            namespace: crate::xdg::clip_text(ns.unwrap_or_default()),
            cur: st.clone(),
            pend: st,
            mapped: false,
            ready: false,
            closed: false,
            sent: Vec::new(),
            acked: false,
            last: None,
            rect: Rect::default(),
        };
        self.layers.insert(lid, l);
        self.new_obj(c, n, &proto::zwlr_layer_surface_v1::INTERFACE, ver, Obj::Layer(lid));
        if self.out(out).is_none() {
            return self.close_layer(lid);
        }
        self.set_tree_output(sid, Some(out));
    }

    pub fn layer_req(&mut self, c: Cid, id: u32, op: u16, lid: u32, a: &mut Args) {
        use proto::zwlr_layer_surface_v1::{error, req};
        let Some(l) = self.layers.get_mut(&lid) else { return };
        let p = &mut l.pend;
        let m = 1 << 16;
        match op {
            req::SET_SIZE => p.size = (a.uint().min(m) as i32, a.uint().min(m) as i32),
            req::SET_ANCHOR => {
                p.anchor = a.uint();
                if p.anchor > 15 {
                    self.perr(c, id, error::INVALID_ANCHOR, "geçersiz anchor");
                }
            }
            req::SET_EXCLUSIVE_ZONE => p.zone = a.int().clamp(-1, m as i32),
            req::SET_MARGIN => {
                let k = |v: i32| v.clamp(-(m as i32), m as i32);
                p.margin = (k(a.int()), k(a.int()), k(a.int()), k(a.int()));
            }
            req::SET_KEYBOARD_INTERACTIVITY => {
                p.kb = a.uint();
                if p.kb > 2 {
                    self.perr(c, id, error::INVALID_KEYBOARD_INTERACTIVITY, "geçersiz klavye kipi");
                }
            }
            req::GET_POPUP => {
                let (parent, n) = (l.surf, a.uint());
                if let Some(Obj::Popup(p)) = self.obj(c, n).map(|o| o.data.clone())
                    && let Some(p) = self.popups.get_mut(&p)
                {
                    p.parent = Some(parent);
                }
            }
            req::ACK_CONFIGURE => {
                let s = a.uint();
                match l.sent.iter().position(|x| *x == s) {
                    Some(i) => {
                        l.sent.drain(..=i);
                        l.acked = true;
                    }
                    None => self.perr(c, id, error::INVALID_SURFACE_STATE, "bilinmeyen configure"),
                }
            }
            req::SET_LAYER => {
                p.layer = a.uint();
                if p.layer > 3 {
                    self.perr(c, id, proto::zwlr_layer_shell_v1::error::INVALID_LAYER, "geçersiz katman");
                }
            }
            req::SET_EXCLUSIVE_EDGE => {
                p.edge = a.uint();
                if !matches!(p.edge, 0 | 1 | 2 | 4 | 8) {
                    self.perr(c, id, error::INVALID_EXCLUSIVE_EDGE, "geçersiz kenar");
                }
            }
            _ => {}
        }
    }

    pub fn layer_pre_commit(&mut self, c: Cid, lid: u32) -> bool {
        let Some(l) = self.layers.get(&lid) else { return true };
        if !l.acked && !l.closed {
            let o = l.obj;
            let e = proto::zwlr_layer_surface_v1::error::INVALID_SURFACE_STATE;
            self.perr(c, o, e, "configure onaylanmadan tampon verildi");
            return false;
        }
        true
    }

    pub fn layer_commit(&mut self, c: Cid, lid: u32, has_buf: bool) {
        let Some(l) = self.layers.get_mut(&lid).filter(|l| !l.closed) else { return };
        let old = std::mem::replace(&mut l.cur, l.pend.clone());
        let s = &l.cur;
        let both = |b: u32| s.anchor & b == b;
        if (s.size.0 == 0 && !both(LEFT | RIGHT)) || (s.size.1 == 0 && !both(TOP | BOTTOM)) {
            let o = l.obj;
            let e = proto::zwlr_layer_surface_v1::error::INVALID_SIZE;
            return self.perr(c, o, e, "0 boyut iki karşılıklı kenara bağlanmayı gerektirir");
        }
        let changed = old != l.cur;
        let kb_changed = old.kb != l.cur.kb || old.layer != l.cur.layer;
        if !l.ready {
            l.ready = true;
            self.dirty_layout = true;
        } else if l.mapped != has_buf {
            l.mapped = has_buf;
            let (ns, kb, layer) = (l.namespace.clone(), l.cur.kb, l.cur.layer);
            self.dirty_layout = true;
            self.dirty_focus = true;
            if has_buf {
                debug!("katman açıldı: '{ns}' düzey {layer}");
                self.ipc_events.push(IpcEvent::OpenLayer(ns));
                // Başlatıcı gibi klavye isteyen katman, açılınca odağı alır.
                if kb != 0 && layer >= 2 {
                    self.kb_layer = Some(lid);
                }
            } else {
                l.ready = false;
                l.acked = false;
                l.last = None;
                l.sent.clear();
                let sid = l.surf;
                self.ipc_events.push(IpcEvent::CloseLayer(ns));
                self.dismiss_children(sid);
            }
        } else if changed {
            self.dirty_layout = true;
        }
        if kb_changed {
            self.dirty_focus = true;
        }
    }

    /// Katmanları yerleştirir, kalan alanı `usable`'a yazar.
    pub fn arrange_layers(&mut self) {
        for i in 0..self.outs.len() {
            let (oid, full) = (self.outs[i].id, self.outs[i].logical());
            let mut usable = full;
            let mut ids: Vec<(u32, u32)> =
                self.layers.iter().filter(|(_, l)| l.out == oid && l.ready).map(|(i, l)| (*i, l.cur.layer)).collect();
            // Üst katman önce yer ayırır; aynı katmanda ilk açılan önce.
            ids.sort_by_key(|(i, l)| (std::cmp::Reverse(*l), *i));
            for pass in [true, false] {
                for (lid, _) in &ids {
                    let Some(l) = self.layers.get_mut(lid) else { continue };
                    if (l.cur.zone > 0) != pass {
                        continue;
                    }
                    l.rect = layout(&l.cur, if l.cur.zone == -1 { full } else { usable });
                    if l.mapped {
                        reserve(&l.cur, &mut usable);
                    }
                    let size = (l.rect.w, l.rect.h);
                    if l.last != Some(size) {
                        l.last = Some(size);
                        self.configure_layer(*lid);
                    }
                }
            }
            self.outs[i].usable = usable;
        }
    }

    fn configure_layer(&mut self, lid: u32) {
        let serial = self.next_serial();
        let Some(l) = self.layers.get_mut(&lid) else { return };
        l.sent.push(serial);
        let args = [Arg::Uint(serial), Arg::Uint(l.rect.w as u32), Arg::Uint(l.rect.h as u32)];
        let (c, o) = (l.client, l.obj);
        self.ev(c, o, proto::zwlr_layer_surface_v1::ev::CONFIGURE, &args);
    }

    fn close_layer(&mut self, lid: u32) {
        let Some(l) = self.layers.get_mut(&lid) else { return };
        l.closed = true;
        let was = std::mem::replace(&mut l.mapped, false);
        l.ready = false;
        let (c, o, ns) = (l.client, l.obj, l.namespace.clone());
        self.ev(c, o, proto::zwlr_layer_surface_v1::ev::CLOSED, &[]);
        if was {
            self.ipc_events.push(IpcEvent::CloseLayer(ns));
        }
        self.dirty_layout = true;
        self.dirty_focus = true;
    }

    pub fn close_output_layers(&mut self, out: u32) {
        let ids: Vec<u32> = self.layers.iter().filter(|(_, l)| l.out == out).map(|(i, _)| *i).collect();
        for l in ids {
            self.close_layer(l);
        }
    }

    pub fn layer_gone(&mut self, lid: u32) {
        let Some(l) = self.layers.remove(&lid) else { return };
        if l.mapped {
            self.ipc_events.push(IpcEvent::CloseLayer(l.namespace));
        }
        self.dismiss_children(l.surf);
        self.dirty_layout = true;
        self.dirty_focus = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const AREA: Rect = Rect { x: 0, y: 0, w: 1280, h: 800 };

    #[test]
    fn bar_reserves_and_wallpaper_ignores() {
        let bar = LState { size: (0, 30), anchor: TOP | LEFT | RIGHT, zone: 30, margin: (5, 10, 0, 10), ..Default::default() };
        assert_eq!(layout(&bar, AREA), Rect::new(10, 5, 1260, 30));
        let mut u = AREA;
        reserve(&bar, &mut u);
        assert_eq!(u, Rect::new(0, 35, 1280, 765));
        let wall = LState { anchor: 15, zone: -1, ..Default::default() };
        assert_eq!(layout(&wall, AREA), AREA);
        reserve(&wall, &mut u);
        assert_eq!(u.h, 765);
    }

    #[test]
    fn corners_centers_and_silly_zones() {
        let c = LState { size: (200, 100), ..Default::default() };
        assert_eq!(layout(&c, AREA), Rect::new(540, 350, 200, 100));
        let c = LState { size: (200, 100), anchor: BOTTOM | RIGHT, margin: (0, 7, 9, 0), zone: 50, ..Default::default() };
        assert_eq!(layout(&c, AREA), Rect::new(1073, 691, 200, 100));
        assert_eq!(exclusive_edge(&c), None);
        assert_eq!(exclusive_edge(&LState { edge: BOTTOM, ..c.clone() }), Some(BOTTOM));
        let mut u = AREA;
        reserve(&LState { zone: 1 << 16, anchor: LEFT, ..Default::default() }, &mut u);
        assert!(u.w >= 1);
    }
}

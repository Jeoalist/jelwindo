//! Pano (normal ve birincil seçim), veri denetimi (ext/wlr) ve sürükle-bırak.
//!
//! Veri hiçbir zaman sunucudan geçmez: alıcının verdiği boru ucu kaynağa iletilir ve bizde kapanır.
//! Kaynak ölmüşse boru yalnızca kapanır, alıcı EOF görür.

use crate::debug;
use crate::state::*;
use jw_sys::OwnedFd;
use jw_wire::{Arg, Interface, proto};
use proto::wl_data_device_manager::dnd_action;
use std::collections::HashMap;

const MAX_MIMES: usize = 512;
/// Bir kaynağın türlerinin toplam uzunluğu. Tür listesi kaynağı seçmemiş istemcilere de gönderilir; büyük liste
/// onların bağlantısını "okumuyor" diye düşürürdü. Gerçek programlarınki birkaç KB'yi geçmez.
const MAX_MIME_BYTES: usize = 32 << 10;
/// Okumayan kaynağa bundan fazla bayt biriktirilmez. `send` en az 16 bayt olduğundan bağlantının 256 fd
/// sınırına ulaşılmaz: ulaşılsaydı istek yağdıran bir istemci başkasının bağlantısını düşürebilirdi.
const MAX_SOURCE_BACKLOG: usize = 4 << 10;
const ALL_ACTIONS: u32 = dnd_action::COPY | dnd_action::MOVE | dnd_action::ASK;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sel {
    Clipboard,
    Primary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Wl,
    Primary,
    Ext,
    Wlr,
}

impl Kind {
    fn of_device(i: &Interface) -> Option<Kind> {
        Some(match i.name {
            "wl_data_device" => Kind::Wl,
            "zwp_primary_selection_device_v1" => Kind::Primary,
            "ext_data_control_device_v1" => Kind::Ext,
            "zwlr_data_control_device_v1" => Kind::Wlr,
            _ => return None,
        })
    }

    fn of_manager(i: &Interface) -> Option<Kind> {
        Some(match i.name {
            "wl_data_device_manager" => Kind::Wl,
            "zwp_primary_selection_device_manager_v1" => Kind::Primary,
            "ext_data_control_manager_v1" => Kind::Ext,
            "zwlr_data_control_manager_v1" => Kind::Wlr,
            _ => return None,
        })
    }

    fn source_iface(self) -> &'static Interface {
        match self {
            Kind::Wl => &proto::wl_data_source::INTERFACE,
            Kind::Primary => &proto::zwp_primary_selection_source_v1::INTERFACE,
            Kind::Ext => &proto::ext_data_control_source_v1::INTERFACE,
            Kind::Wlr => &proto::zwlr_data_control_source_v1::INTERFACE,
        }
    }

    fn device_iface(self) -> &'static Interface {
        match self {
            Kind::Wl => &proto::wl_data_device::INTERFACE,
            Kind::Primary => &proto::zwp_primary_selection_device_v1::INTERFACE,
            Kind::Ext => &proto::ext_data_control_device_v1::INTERFACE,
            Kind::Wlr => &proto::zwlr_data_control_device_v1::INTERFACE,
        }
    }

    fn offer_iface(self) -> &'static Interface {
        match self {
            Kind::Wl => &proto::wl_data_offer::INTERFACE,
            Kind::Primary => &proto::zwp_primary_selection_offer_v1::INTERFACE,
            Kind::Ext => &proto::ext_data_control_offer_v1::INTERFACE,
            Kind::Wlr => &proto::zwlr_data_control_offer_v1::INTERFACE,
        }
    }

    fn send_op(self) -> u16 {
        if self == Kind::Wl { proto::wl_data_source::ev::SEND } else { proto::ext_data_control_source_v1::ev::SEND }
    }

    fn cancelled_op(self) -> u16 {
        if self == Kind::Wl { proto::wl_data_source::ev::CANCELLED } else { proto::ext_data_control_source_v1::ev::CANCELLED }
    }

    fn selection_op(self, s: Sel) -> u16 {
        match (self, s) {
            (Kind::Wl, _) => proto::wl_data_device::ev::SELECTION,
            (Kind::Primary, _) => proto::zwp_primary_selection_device_v1::ev::SELECTION,
            (_, Sel::Clipboard) => proto::ext_data_control_device_v1::ev::SELECTION,
            (_, Sel::Primary) => proto::ext_data_control_device_v1::ev::PRIMARY_SELECTION,
        }
    }
}

struct Source {
    client: Cid,
    obj: u32,
    ver: u32,
    kind: Kind,
    mimes: Vec<String>,
    /// Yalnızca `set_actions` çağrıldıysa.
    actions: Option<u32>,
    used: bool,
    /// Sürüklemenin sonucu bildirildi (finished ya da cancelled).
    done: bool,
}

impl Source {
    fn dnd_actions(&self) -> u32 {
        if self.ver >= 3 { self.actions.unwrap_or(0) } else { dnd_action::COPY }
    }
}

/// Sürükleme teklifinin durumu.
#[derive(Clone, Copy, Debug)]
struct Dnd {
    actions: u32,
    preferred: u32,
    action: u32,
    accepted: bool,
    dropped: bool,
    finished: bool,
}

impl Dnd {
    fn new(ver: u32) -> Dnd {
        // v3 öncesi alıcı eylem bildiremez; kopyalama varsayılır.
        let a = if ver >= 3 { 0 } else { dnd_action::COPY };
        Dnd { actions: a, preferred: a, action: 0, accepted: false, dropped: false, finished: false }
    }

    fn can_drop(&self) -> bool {
        self.accepted && self.action != 0
    }

    fn can_finish(&self) -> bool {
        self.dropped && !self.finished && self.can_drop()
    }
}

struct Offer {
    client: Cid,
    obj: u32,
    ver: u32,
    source: u32,
    dnd: Option<Dnd>,
}

struct Target {
    surf: Sid,
    client: Cid,
    offers: Vec<u32>,
}

struct Drag {
    /// `None`: yalnızca başlatan istemcinin içinde geçerli.
    source: Option<u32>,
    client: Cid,
    origin: Sid,
    icon: Option<Sid>,
    target: Option<Target>,
}

#[derive(Default)]
pub struct Data {
    sources: HashMap<u32, Source>,
    offers: HashMap<u32, Offer>,
    clipboard: Option<u32>,
    primary: Option<u32>,
    drag: Option<Drag>,
    focus: Option<Cid>,
    /// ext/wlr veri denetimi aygıtları.
    control: Vec<(Cid, u32)>,
    /// Değişmiş, henüz duyurulmamış seçimler.
    stale: Vec<Sel>,
}

impl Data {
    fn sel(&mut self, s: Sel) -> &mut Option<u32> {
        match s {
            Sel::Clipboard => &mut self.clipboard,
            Sel::Primary => &mut self.primary,
        }
    }
}

/// İki tarafın eylemlerinden sonucu seçer: alıcının tercihi, yoksa kopyala > taşı > sor.
fn choose_action(source: u32, offer: u32, preferred: u32) -> u32 {
    let both = source & offer & ALL_ACTIONS;
    if preferred & both != 0 {
        return preferred;
    }
    both & both.wrapping_neg()
}

/// Seri numarası istemciye verilmişse ya da istemci odaktaysa kabul. Araç takımları kimi zaman eski
/// seri numarası gönderir; odaktaki istemciyi bu yüzden reddetmek kopyalamayı sessizce bozar.
fn selection_allowed(known: bool, focused: bool) -> bool {
    known || focused
}

impl Server {
    // ---- istekler ----

    pub fn data_manager_req(&mut self, c: Cid, op: u16, o: &Object, a: &mut Args) {
        let Some(kind) = Kind::of_manager(o.iface) else { return };
        // İlk iki istek dört yöneticide de aynı sırada.
        match op {
            0 => {
                let (n, id) = (a.uint(), self.new_id());
                let src = Source {
                    client: c,
                    obj: n,
                    ver: o.ver,
                    kind,
                    mimes: Vec::new(),
                    actions: None,
                    used: false,
                    done: false,
                };
                self.data.sources.insert(id, src);
                self.new_obj(c, n, kind.source_iface(), o.ver, Obj::Source(id));
            }
            1 => {
                let n = a.uint();
                self.new_obj(c, n, kind.device_iface(), o.ver, Obj::DataDevice);
                self.add_device(c, n, kind);
            }
            _ => {}
        }
    }

    fn add_device(&mut self, c: Cid, id: u32, kind: Kind) {
        let Some(cl) = self.clients.get_mut(&c) else { return };
        let list = match kind {
            Kind::Wl => &mut cl.seat.data,
            Kind::Primary => &mut cl.seat.primary,
            _ => {
                self.data.control.retain(|x| *x != (c, id));
                self.data.control.push((c, id));
                self.offer_selection(c, id, kind, Sel::Clipboard);
                return self.offer_selection(c, id, kind, Sel::Primary);
            }
        };
        if !list.contains(&id) {
            list.push(id);
        }
        // Odaktayken açılan aygıt seçimi hemen öğrenir.
        if self.data.focus == Some(c) {
            let s = if kind == Kind::Wl { Sel::Clipboard } else { Sel::Primary };
            self.offer_selection(c, id, kind, s);
        }
    }

    pub fn data_device_req(&mut self, c: Cid, id: u32, op: u16, iface: &'static Interface, a: &mut Args) {
        let Some(kind) = Kind::of_device(iface) else { return };
        match (kind, op) {
            (Kind::Wl, proto::wl_data_device::req::START_DRAG) => {
                let (src, origin, icon, serial) = (a.uint(), a.uint(), a.uint(), a.uint());
                self.start_drag(c, id, src, origin, icon, serial);
            }
            (Kind::Wl, proto::wl_data_device::req::SET_SELECTION) => {
                let (src, serial) = (a.uint(), a.uint());
                self.set_selection(c, id, kind, Sel::Clipboard, src, Some(serial));
            }
            (Kind::Primary, proto::zwp_primary_selection_device_v1::req::SET_SELECTION) => {
                let (src, serial) = (a.uint(), a.uint());
                self.set_selection(c, id, kind, Sel::Primary, src, Some(serial));
            }
            (Kind::Ext | Kind::Wlr, proto::ext_data_control_device_v1::req::SET_SELECTION) => {
                self.set_selection(c, id, kind, Sel::Clipboard, a.uint(), None);
            }
            (Kind::Ext | Kind::Wlr, proto::ext_data_control_device_v1::req::SET_PRIMARY_SELECTION) => {
                self.set_selection(c, id, kind, Sel::Primary, a.uint(), None);
            }
            _ => {}
        }
    }

    pub fn source_req(&mut self, c: Cid, id: u32, op: u16, sid: u32, a: &mut Args) {
        let Some(s) = self.data.sources.get_mut(&sid) else { return };
        // `offer` hepsinde 0, `destroy` hepsinde 1.
        if op == proto::wl_data_source::req::OFFER {
            if s.used && matches!(s.kind, Kind::Ext | Kind::Wlr) {
                let e = proto::ext_data_control_source_v1::error::INVALID_OFFER;
                return self.perr(c, id, e, "kullanılmış kaynağa tür eklenemez");
            }
            let m = a.str().unwrap_or_default();
            let room = MAX_MIME_BYTES - s.mimes.iter().map(String::len).sum::<usize>();
            if s.mimes.len() < MAX_MIMES && m.len() <= room && !s.mimes.contains(&m) {
                s.mimes.push(m);
            }
        } else if s.kind == Kind::Wl && op == proto::wl_data_source::req::SET_ACTIONS {
            use proto::wl_data_source::error;
            let v = a.uint();
            if v & !ALL_ACTIONS != 0 {
                return self.perr(c, id, error::INVALID_ACTION_MASK, "geçersiz eylem maskesi");
            }
            if s.actions.is_some() || s.used {
                return self.perr(c, id, error::INVALID_SOURCE, "eylemler yalnızca bir kez, kullanımdan önce verilebilir");
            }
            s.actions = Some(v);
        }
    }

    pub fn offer_req(&mut self, c: Cid, id: u32, op: u16, oid: u32, a: &mut Args) {
        use proto::wl_data_offer::{error, req};
        let Some(o) = self.data.offers.get(&oid) else { return };
        let (src, wl) = (o.source, self.obj(c, id).is_some_and(|x| x.iface == Kind::Wl.offer_iface()));
        if !wl {
            // Diğer üç teklifte `receive` 0.
            if op == proto::ext_data_control_offer_v1::req::RECEIVE {
                let (m, fd) = (a.str(), a.fd());
                self.send_to_source(src, m, fd);
            }
            return;
        }
        match op {
            req::RECEIVE => {
                let (m, fd) = (a.str(), a.fd());
                self.send_to_source(src, m, fd);
            }
            req::ACCEPT => {
                let (_serial, m) = (a.uint(), a.str());
                let Some(d) = self.data.offers.get_mut(&oid).and_then(|o| o.dnd.as_mut()) else { return };
                if d.finished {
                    return;
                }
                d.accepted = m.is_some();
                self.source_ev(src, proto::wl_data_source::ev::TARGET, &[Arg::Str(m)]);
                self.update_action(oid);
            }
            req::SET_ACTIONS => {
                let (acts, pref) = (a.uint(), a.uint());
                if acts & !ALL_ACTIONS != 0 {
                    return self.perr(c, id, error::INVALID_ACTION_MASK, "geçersiz eylem maskesi");
                }
                if pref != 0 && (pref & !ALL_ACTIONS != 0 || !pref.is_power_of_two()) {
                    return self.perr(c, id, error::INVALID_ACTION, "tercih tek bir eylem olmalı");
                }
                let Some(d) = self.data.offers.get_mut(&oid).and_then(|o| o.dnd.as_mut()) else {
                    return self.perr(c, id, error::INVALID_OFFER, "teklif sürükle-bırak için değil");
                };
                if d.finished {
                    return;
                }
                (d.actions, d.preferred) = (acts, pref);
                self.update_action(oid);
            }
            req::FINISH => {
                let Some(d) = self.data.offers.get_mut(&oid).and_then(|o| o.dnd.as_mut()) else {
                    return self.perr(c, id, error::INVALID_OFFER, "teklif sürükle-bırak için değil");
                };
                // Kaynak bu arada öldüyse alıcının suçu yok.
                if !d.can_finish() && self.data.sources.contains_key(&src) {
                    return self.perr(c, id, error::INVALID_FINISH, "bırakma tamamlanmadan finish");
                }
                d.finished = true;
                let ok = d.action != dnd_action::ASK;
                self.drag_result(src, ok);
            }
            _ => {}
        }
    }

    // ---- ortak yardımcılar ----

    /// Kaynağa olay gönderir. `op` kaynağın kendi arayüzüne aittir.
    fn source_ev(&mut self, sid: u32, op: u16, args: &[Arg]) {
        if let Some(s) = self.data.sources.get(&sid) {
            let (c, o) = (s.client, s.obj);
            self.ev(c, o, op, args);
        }
    }

    fn cancel_source(&mut self, sid: u32) {
        if let Some(s) = self.data.sources.get_mut(&sid) {
            s.done = true;
            let op = s.kind.cancelled_op();
            self.source_ev(sid, op, &[]);
        }
    }

    /// Alıcının borusunu kaynağa iletir. Her durumda bizdeki uç kapanır; hiçbir şey beklenmez.
    fn send_to_source(&mut self, sid: u32, mime: Option<String>, fd: Option<OwnedFd>) {
        let (Some(m), Some(fd)) = (mime, fd) else { return };
        let Some(s) = self.data.sources.get(&sid) else { return };
        let Some(cl) = self.clients.get_mut(&s.client) else { return };
        // Bu döngüde birikenler "okumuyor" sayılmasın; hata olursa flush_clients toplar.
        let _ = cl.conn.flush();
        if cl.conn.pending_out() >= MAX_SOURCE_BACKLOG {
            debug!("pano kaynağı okumuyor, istek düşürüldü");
            return;
        }
        let op = s.kind.send_op();
        self.source_ev(sid, op, &[Arg::Str(Some(m)), Arg::Fd(fd)]);
    }

    /// İstemcinin belirli türdeki yaşayan aygıtları.
    fn devices(&self, c: Cid, kind: Kind) -> Vec<(u32, u32)> {
        let Some(cl) = self.clients.get(&c) else { return Vec::new() };
        let l = if kind == Kind::Wl { &cl.seat.data } else { &cl.seat.primary };
        l.iter()
            .filter_map(|id| cl.objs.get(id).filter(|o| o.iface == kind.device_iface()).map(|o| (*id, o.ver)))
            .collect()
    }

    /// Teklif nesnesini açar ve türleri duyurur; dönen: (teklif kimliği, nesne).
    fn make_offer(&mut self, c: Cid, dev: u32, ver: u32, kind: Kind, src: u32, dnd: bool) -> Option<(u32, u32)> {
        let mimes = self.data.sources.get(&src)?.mimes.clone();
        let oid = self.new_id();
        let obj = self.server_obj(c, kind.offer_iface(), ver, Obj::Offer(oid));
        if obj == 0 {
            return None;
        }
        let dnd = dnd.then(|| Dnd::new(ver));
        self.data.offers.insert(oid, Offer { client: c, obj, ver, source: src, dnd });
        // DATA_OFFER ve OFFER her arayüzde 0.
        self.ev(c, dev, proto::wl_data_device::ev::DATA_OFFER, &[Arg::NewId(obj)]);
        for m in mimes {
            self.ev(c, obj, proto::wl_data_offer::ev::OFFER, &[Arg::Str(Some(m))]);
        }
        Some((oid, obj))
    }

    // ---- seçim ----

    fn set_selection(&mut self, c: Cid, dev: u32, kind: Kind, sel: Sel, src: u32, serial: Option<u32>) {
        let sid = match self.obj(c, src).map(|o| &o.data) {
            Some(Obj::Source(s)) => Some(*s),
            _ => None,
        };
        let cur = *self.data.sel(sel);
        if let Some(s) = sid {
            // Aynı kaynağı yeniden vermek zararsız.
            if cur == Some(s) {
                return;
            }
            let Some(x) = self.data.sources.get(&s) else { return };
            if kind == Kind::Wl && x.actions.is_some() {
                let e = proto::wl_data_source::error::INVALID_SOURCE;
                return self.perr(c, src, e, "sürükleme kaynağı seçim olamaz");
            }
            if x.used {
                if kind != Kind::Primary {
                    // USED_SOURCE üç arayüzde de 1.
                    self.perr(c, dev, proto::wl_data_device::error::USED_SOURCE, "kaynak zaten kullanıldı");
                }
                return;
            }
        }
        if let Some(n) = serial {
            let known = self.clients.get(&c).is_some_and(|cl| cl.seat.serials.contains(&n));
            if !selection_allowed(known, self.data.focus == Some(c)) {
                debug!("istemci {c} odakta değilken seçim istedi, reddedildi");
                if let Some(s) = sid {
                    self.cancel_source(s);
                }
                return;
            }
        }
        if let Some(x) = sid.and_then(|s| self.data.sources.get_mut(&s)) {
            x.used = true;
        }
        *self.data.sel(sel) = sid;
        if let Some(old) = cur {
            self.cancel_source(old);
        }
        self.data.stale.push(sel);
    }

    /// Değişen seçimleri duyurur. Döngüde bir kez: peş peşe seçim yapan istemci başkalarını olaya boğamasın.
    pub fn announce_selections(&mut self) {
        let stale = std::mem::take(&mut self.data.stale);
        for sel in [Sel::Clipboard, Sel::Primary] {
            if stale.contains(&sel) {
                self.broadcast_selection(sel);
            }
        }
    }

    fn broadcast_selection(&mut self, sel: Sel) {
        if let Some(c) = self.data.focus {
            self.offer_to_client(c, sel);
        }
        let mut ctl = std::mem::take(&mut self.data.control);
        ctl.retain(|(c, id)| {
            matches!(self.obj(*c, *id).and_then(|o| Kind::of_device(o.iface)), Some(Kind::Ext | Kind::Wlr))
        });
        self.data.control = ctl.clone();
        for (c, id) in ctl {
            if let Some(k) = self.obj(c, id).and_then(|o| Kind::of_device(o.iface)) {
                self.offer_selection(c, id, k, sel);
            }
        }
    }

    fn offer_to_client(&mut self, c: Cid, sel: Sel) {
        let kind = if sel == Sel::Clipboard { Kind::Wl } else { Kind::Primary };
        for (id, _) in self.devices(c, kind) {
            self.offer_selection(c, id, kind, sel);
        }
    }

    fn offer_selection(&mut self, c: Cid, dev: u32, kind: Kind, sel: Sel) {
        let Some(ver) = self.obj(c, dev).map(|o| o.ver) else { return };
        // wlr v1 birincil seçimi bilmez; duyurulamayacak teklif açılmasın.
        if kind == Kind::Wlr && sel == Sel::Primary && ver < 2 {
            return;
        }
        let src = *self.data.sel(sel);
        let obj = src.and_then(|s| self.make_offer(c, dev, ver, kind, s, false)).map_or(0, |o| o.1);
        self.ev(c, dev, kind.selection_op(sel), &[Arg::Object(obj)]);
    }

    /// Klavye odağı başka istemciye geçti; `wl_keyboard.enter`'dan hemen önce çağrılır.
    pub fn data_focus(&mut self, c: Option<Cid>) {
        if self.data.focus == c {
            return;
        }
        self.data.focus = c;
        if let Some(c) = c {
            self.offer_to_client(c, Sel::Clipboard);
            self.offer_to_client(c, Sel::Primary);
        }
    }

    pub fn source_gone(&mut self, sid: u32) {
        if self.data.sources.remove(&sid).is_none() {
            return;
        }
        if self.data.drag.as_ref().is_some_and(|d| d.source == Some(sid)) {
            self.end_drag();
        }
        for sel in [Sel::Clipboard, Sel::Primary] {
            if *self.data.sel(sel) == Some(sid) {
                *self.data.sel(sel) = None;
                self.data.stale.push(sel);
            }
        }
    }

    pub fn offer_gone(&mut self, oid: u32) {
        let Some(o) = self.data.offers.remove(&oid) else { return };
        if let Some(d) = o.dnd
            && d.dropped
            && !d.finished
        {
            // v3 öncesinde `finish` yok: teklifin yok edilmesi işin bittiği anlamına gelir.
            self.drag_result(o.source, o.ver < 3);
        }
    }

    // ---- sürükle-bırak ----

    fn start_drag(&mut self, c: Cid, dev: u32, src: u32, origin: u32, icon: u32, serial: u32) {
        let source = match self.obj(c, src).map(|o| &o.data) {
            Some(Obj::Source(s)) => Some(*s),
            _ => None,
        };
        if source.and_then(|s| self.data.sources.get(&s)).is_some_and(|s| s.used) {
            return self.perr(c, dev, proto::wl_data_device::error::USED_SOURCE, "kaynak zaten kullanıldı");
        }
        let Some(origin) = self.surf_arg(c, origin) else { return };
        let icon = self.surf_arg(c, icon);
        if let Some(i) = icon
            && !self.set_role(i, Role::DragIcon)
        {
            return self.perr(c, dev, proto::wl_data_device::error::ROLE, "simge yüzeyinin başka rolü var");
        }
        // Düğme bu arada bırakılmış olabilir; hata değil, sürükleme başlamadan biter.
        if self.data.drag.is_some() || !self.ptr_drag_begin(c, origin, serial) {
            debug!("istemci {c} sürükleyemedi: basılı düğme yok");
            if let Some(s) = source {
                self.cancel_source(s);
            }
            return;
        }
        if let Some(s) = source.and_then(|s| self.data.sources.get_mut(&s)) {
            s.used = true;
        }
        if let Some(i) = icon {
            let out = self.focused_out;
            self.set_tree_output(i, Some(out));
        }
        self.data.drag = Some(Drag { source, client: c, origin, icon, target: None });
        self.dirty_pointer = true;
        self.schedule_all();
    }

    pub fn drag_active(&self) -> bool {
        self.data.drag.is_some()
    }

    /// Simge yüzeyi ve imlece göre konumu (mantıksal).
    pub fn drag_icon(&self) -> Option<(Sid, (i32, i32))> {
        let i = self.data.drag.as_ref()?.icon?;
        self.surfs.get(&i).map(|s| (i, s.delta))
    }

    pub fn drag_motion(&mut self, time: u32, target: Option<(Sid, f64, f64)>) {
        let Some(d) = &self.data.drag else { return };
        if !self.clients.contains_key(&d.client) {
            return self.end_drag();
        }
        let (source, owner, old) = (d.source, d.client, d.target.as_ref().map(|t| t.surf));
        let target = target.and_then(|(s, x, y)| {
            let c = self.surfs.get(&s)?.client;
            // Kaynaksız sürükleme başka istemcilere gösterilmez.
            (source.is_some() || c == owner).then_some((s, c, x, y))
        });
        match target {
            Some((s, c, x, y)) if old == Some(s) => {
                for (dev, _) in self.devices(c, Kind::Wl) {
                    let args = [Arg::Uint(time), Arg::fixed(x), Arg::fixed(y)];
                    self.ev(c, dev, proto::wl_data_device::ev::MOTION, &args);
                }
            }
            Some((s, c, x, y)) => {
                self.leave_target(true);
                self.enter_target(source, s, c, x, y);
            }
            None => self.leave_target(true),
        }
    }

    fn enter_target(&mut self, source: Option<u32>, surf: Sid, c: Cid, x: f64, y: f64) {
        let Some(sobj) = self.surfs.get(&surf).map(|s| s.obj) else { return };
        let serial = self.next_serial();
        let mut offers = Vec::new();
        for (dev, ver) in self.devices(c, Kind::Wl) {
            let mut obj = 0;
            if let Some((oid, o)) = source.and_then(|s| self.make_offer(c, dev, ver, Kind::Wl, s, true)) {
                offers.push(oid);
                obj = o;
                let acts = source.and_then(|s| self.data.sources.get(&s)).map_or(0, |s| s.dnd_actions());
                self.ev(c, o, proto::wl_data_offer::ev::SOURCE_ACTIONS, &[Arg::Uint(acts)]);
            }
            let args = [Arg::Uint(serial), Arg::Object(sobj), Arg::fixed(x), Arg::fixed(y), Arg::Object(obj)];
            self.ev(c, dev, proto::wl_data_device::ev::ENTER, &args);
        }
        for o in &offers {
            self.update_action(*o);
        }
        if let Some(d) = &mut self.data.drag {
            d.target = Some(Target { surf, client: c, offers });
        }
    }

    /// Hedeften ayrılır. Bırakılmış teklifler yaşar, diğerleri artık kaynağı etkilemez.
    fn leave_target(&mut self, notify: bool) {
        let Some(t) = self.data.drag.as_mut().and_then(|d| d.target.take()) else { return };
        if notify {
            for (dev, _) in self.devices(t.client, Kind::Wl) {
                self.ev(t.client, dev, proto::wl_data_device::ev::LEAVE, &[]);
            }
        }
        let mut reset = None;
        for o in t.offers {
            let Some(x) = self.data.offers.get_mut(&o) else { continue };
            let Some(d) = x.dnd.as_mut().filter(|d| !d.dropped) else { continue };
            d.finished = true;
            if d.accepted || d.action != 0 {
                reset = Some(x.source);
            }
        }
        if let Some(s) = reset {
            self.source_ev(s, proto::wl_data_source::ev::TARGET, &[Arg::Str(None)]);
            self.source_ev(s, proto::wl_data_source::ev::ACTION, &[Arg::Uint(0)]);
        }
    }

    /// Eylemi yeniden seçer, değiştiyse iki tarafa bildirir.
    fn update_action(&mut self, oid: u32) {
        let Some(o) = self.data.offers.get_mut(&oid) else { return };
        let Some(s) = self.data.sources.get(&o.source) else { return };
        let Some(d) = &mut o.dnd else { return };
        let new = choose_action(s.dnd_actions(), d.actions, d.preferred);
        if new == d.action {
            return;
        }
        d.action = new;
        let (c, obj, src) = (o.client, o.obj, o.source);
        self.source_ev(src, proto::wl_data_source::ev::ACTION, &[Arg::Uint(new)]);
        self.ev(c, obj, proto::wl_data_offer::ev::ACTION, &[Arg::Uint(new)]);
    }

    /// Son düğme bırakıldı.
    pub fn drag_drop(&mut self, _time: u32) {
        let Some(d) = &self.data.drag else { return };
        let source = d.source;
        let target = d.target.as_ref().map(|t| (t.client, t.offers.clone()));
        let mut ok = false;
        if let Some((c, offers)) = target {
            for o in offers {
                if let Some(d) = self.data.offers.get_mut(&o).and_then(|o| o.dnd.as_mut())
                    && d.can_drop()
                {
                    d.dropped = true;
                    ok = true;
                }
            }
            // Kaynaksız sürüklemede kararı istemci kendi verir.
            if ok || source.is_none() {
                for (dev, _) in self.devices(c, Kind::Wl) {
                    self.ev(c, dev, proto::wl_data_device::ev::DROP, &[]);
                }
            }
        }
        if let (true, Some(s)) = (ok, source) {
            self.source_ev(s, proto::wl_data_source::ev::DND_DROP_PERFORMED, &[]);
        }
        self.finish_drag(ok);
    }

    pub fn drag_cancel(&mut self) {
        self.finish_drag(false);
    }

    fn finish_drag(&mut self, dropped: bool) {
        let Some(d) = &self.data.drag else { return };
        let source = d.source;
        self.end_drag();
        if let (false, Some(s)) = (dropped, source) {
            self.cancel_source(s);
        }
    }

    /// Herhangi bir yüzey öldüğünde çağrılır.
    pub fn data_surface_gone(&mut self, sid: Sid) {
        let Some(d) = &mut self.data.drag else { return };
        if d.icon == Some(sid) {
            d.icon = None;
        }
        let orphan = d.origin == sid && d.source.is_none();
        if d.target.as_ref().is_some_and(|t| t.surf == sid) {
            self.leave_target(false);
            self.dirty_pointer = true;
        }
        // Kaynaklı sürükleme, başlatan yüzey (ör. kapanan menü) ölse de sürer; kaynak ölünce biter.
        if orphan {
            self.end_drag();
        }
    }

    fn end_drag(&mut self) {
        self.leave_target(true);
        self.data.drag = None;
        self.dirty_pointer = true;
        self.schedule_all();
    }

    /// Bırakmanın sonucunu kaynağa bir kez bildirir.
    fn drag_result(&mut self, sid: u32, ok: bool) {
        let Some(s) = self.data.sources.get_mut(&sid).filter(|s| !s.done) else { return };
        if ok {
            s.done = true;
            self.source_ev(sid, proto::wl_data_source::ev::DND_FINISHED, &[]);
        } else {
            self.cancel_source(sid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dnd_action::{ASK, COPY, MOVE};

    #[test]
    fn action_choice() {
        assert_eq!(choose_action(COPY | MOVE, COPY | MOVE, MOVE), MOVE);
        assert_eq!(choose_action(COPY | MOVE, COPY | MOVE, 0), COPY);
        assert_eq!(choose_action(MOVE | ASK, COPY | MOVE | ASK, COPY), MOVE);
        assert_eq!(choose_action(COPY, MOVE, MOVE), 0);
        assert_eq!(choose_action(0, 7, COPY), 0);
        assert_eq!(choose_action(u32::MAX, u32::MAX, 0), COPY);
    }

    #[test]
    fn drop_and_finish_rules() {
        let mut d = Dnd::new(3);
        assert!(!d.can_drop() && !d.can_finish());
        d.accepted = true;
        assert!(!d.can_drop(), "eylem seçilmeden bırakılamaz");
        d.action = COPY;
        assert!(d.can_drop() && !d.can_finish(), "bırakılmadan bitirilemez");
        d.dropped = true;
        assert!(d.can_finish());
        d.finished = true;
        assert!(!d.can_finish());
        // Eski alıcı eylem bildirmeden kopyalama alır.
        let old = Dnd::new(2);
        assert_eq!(choose_action(COPY | MOVE, old.actions, old.preferred), COPY);
    }

    #[test]
    fn serial_rule() {
        assert!(selection_allowed(true, false) && selection_allowed(false, true));
        assert!(!selection_allowed(false, false));
    }

    /// Kod ext sabitlerini wlr/primary için, sayısal 0/1'i dört yönetici için kullanır.
    #[test]
    fn shared_opcodes_agree() {
        use proto::*;
        for k in [Kind::Wl, Kind::Primary, Kind::Ext, Kind::Wlr] {
            let (s, d, o) = (k.source_iface(), k.device_iface(), k.offer_iface());
            assert_eq!(s.requests[0].name, "offer");
            assert_eq!(s.events[k.send_op() as usize].name, "send");
            assert_eq!(s.events[k.cancelled_op() as usize].name, "cancelled");
            assert_eq!(d.events[0].name, "data_offer");
            assert_eq!(d.events[k.selection_op(Sel::Clipboard) as usize].name, "selection");
            assert_eq!(o.events[0].name, "offer");
            let r = if k == Kind::Wl { wl_data_offer::req::RECEIVE } else { ext_data_control_offer_v1::req::RECEIVE };
            assert_eq!(o.requests[r as usize].name, "receive");
            assert_eq!(Kind::of_device(d), Some(k));
        }
        for k in [Kind::Ext, Kind::Wlr] {
            let d = k.device_iface();
            assert_eq!(d.events[k.selection_op(Sel::Primary) as usize].name, "primary_selection");
            assert_eq!(d.requests[ext_data_control_device_v1::req::SET_PRIMARY_SELECTION as usize].name, "set_primary_selection");
        }
        for m in [
            &wl_data_device_manager::INTERFACE,
            &zwp_primary_selection_device_manager_v1::INTERFACE,
            &ext_data_control_manager_v1::INTERFACE,
            &zwlr_data_control_manager_v1::INTERFACE,
        ] {
            assert!(Kind::of_manager(m).is_some());
            assert!(m.requests[0].name.starts_with("create_") && m.requests[1].name.starts_with("get_"));
        }
        assert_eq!(wl_data_device::error::USED_SOURCE, ext_data_control_device_v1::error::USED_SOURCE);
        assert_eq!(wl_data_device::error::USED_SOURCE, zwlr_data_control_device_v1::error::USED_SOURCE);
    }
}

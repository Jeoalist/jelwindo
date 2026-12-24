//! wl_compositor, wl_surface, bölgeler, alt yüzeyler, viewporter, kesirli ölçek ve sunum zamanı.

use crate::state::*;
use jw_gpu::Texture;
use jw_render::Transform;
use jw_wire::{Arg, proto};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// Bir kez alınan rol türü değişmez (protokol kuralı); içindeki kimlik değişebilir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    None,
    Toplevel(Wid),
    Popup(u32),
    Layer(u32),
    Sub,
    Cursor,
    DragIcon,
    Lock(u32),
}

impl Role {
    fn same_kind(self, o: Role) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&o)
    }
}

/// `commit` ile uygulanacak değişiklikler. `None` = değişmedi.
#[derive(Default)]
pub struct Pending {
    pub buffer: Option<Option<Bid>>,
    pub offset: (i32, i32),
    /// Yüzey (mantıksal) koordinatında.
    damage: Region,
    damage_buf: Region,
    scale: Option<i32>,
    transform: Option<Transform>,
    opaque: Option<Region>,
    input: Option<Option<Region>>,
    vp_src: Option<Option<(f64, f64, f64, f64)>>,
    vp_dst: Option<Option<(i32, i32)>>,
    frames: Vec<u32>,
    feedbacks: Vec<u32>,
}

impl Pending {
    /// `newer`'ı üstüne ekler (eşzamanlı alt yüzeyin biriken durumu). Artık gereksiz tamponu döner.
    fn merge(&mut self, n: Pending) -> (Option<Bid>, Vec<u32>) {
        let mut old = None;
        if n.buffer.is_some() {
            old = self.buffer.take().flatten();
            self.buffer = n.buffer;
        }
        self.offset = (self.offset.0.saturating_add(n.offset.0), self.offset.1.saturating_add(n.offset.1));
        self.damage.add_region(&n.damage);
        self.damage_buf.add_region(&n.damage_buf);
        self.scale = n.scale.or(self.scale);
        self.transform = n.transform.or(self.transform);
        self.opaque = n.opaque.or(self.opaque.take());
        self.input = n.input.or(self.input.take());
        self.vp_src = n.vp_src.or(self.vp_src);
        self.vp_dst = n.vp_dst.or(self.vp_dst);
        self.frames.extend(n.frames);
        (old, std::mem::replace(&mut self.feedbacks, n.feedbacks))
    }
}

pub struct Sub {
    pub parent: Sid,
    pub pos: (i32, i32),
    pend_pos: Option<(i32, i32)>,
    sync: bool,
}

pub struct Surface {
    pub client: Cid,
    pub obj: u32,
    pub role: Role,
    pub pend: Pending,
    /// Eşzamanlı alt yüzeyde, üst yüzeyin commit'ini bekleyen durum.
    cache: Option<Pending>,
    pub buf: Option<Bid>,
    pub scale: i32,
    pub transform: Transform,
    pub vp_src: Option<(f64, f64, f64, f64)>,
    pub vp_dst: Option<(i32, i32)>,
    /// Mantıksal boyut; tampon yoksa (0, 0).
    pub size: (i32, i32),
    pub opaque: Region,
    /// `None` = sonsuz.
    pub input: Option<Region>,
    /// Alttan üste; kendisi de listededir.
    pub children: Vec<Sid>,
    pend_children: Option<Vec<Sid>>,
    pub sub: Option<Sub>,
    pub frames: Vec<u32>,
    pub feedbacks: Vec<u32>,
    /// İçerik sürümü ve son hasarlar (yüzey koordinatı); her çıktı kendi gördüğü sürümden devam eder.
    pub seq: u64,
    pub log: VecDeque<(u64, Region)>,
    /// GPU'daki shm kopyası ve ona henüz yüklenmemiş hasar (tampon pikseli).
    pub tex: Option<Texture>,
    pub tex_damage: Region,
    pub out: Option<u32>,
    pub frac_obj: u32,
    pub vp_obj: u32,
    /// İmleç/sürükleme simgesi için biriken `offset`.
    pub delta: (i32, i32),
    pub xdg: Option<crate::xdg::XdgSurf>,
}

const LOG_LEN: usize = 16;

/// İstemcinin seçtiği konum: sahne hesabı `i32`'yi taşırmasın.
fn near(v: i32) -> i32 {
    v.clamp(-(1 << 20), 1 << 20)
}

/// İç içe alt yüzey sınırı; `scene.rs` zaten 32 kattan derinini çizmez.
const MAX_DEPTH: usize = 64;

impl Surface {
    fn new(id: Sid, client: Cid, obj: u32) -> Surface {
        Surface {
            client,
            obj,
            role: Role::None,
            pend: Pending::default(),
            cache: None,
            buf: None,
            scale: 1,
            transform: Transform::Normal,
            vp_src: None,
            vp_dst: None,
            size: (0, 0),
            opaque: Region::new(),
            input: None,
            children: vec![id],
            pend_children: None,
            sub: None,
            frames: Vec::new(),
            feedbacks: Vec::new(),
            seq: 0,
            log: VecDeque::new(),
            tex: None,
            tex_damage: Region::new(),
            out: None,
            frac_obj: 0,
            vp_obj: 0,
            delta: (0, 0),
            xdg: None,
        }
    }

    /// `since` sürümünden bu yana olan hasar; geçmiş yetmezse `None` (tümü).
    pub fn damage_since(&self, since: u64) -> Option<Region> {
        if since >= self.seq {
            return Some(Region::new());
        }
        if self.log.front().is_none_or(|(s, _)| *s > since + 1) {
            return None;
        }
        let mut r = Region::new();
        for (_, d) in self.log.iter().filter(|(s, _)| *s > since) {
            r.add_region(d);
        }
        Some(r)
    }

    /// Kaynağı tampon pikseli olarak verir (dönüşümden önceki koordinat).
    pub fn source(&self, bw: i32, bh: i32) -> (f64, f64, f64, f64) {
        let (tw, th) = if self.transform.swaps_axes() { (bh, bw) } else { (bw, bh) };
        match self.vp_src {
            None => (0.0, 0.0, bw as f64, bh as f64),
            Some((x, y, w, h)) => {
                let s = self.scale as f64;
                self.transform.to_buffer((x * s, y * s, w * s, h * s), (tw as f64, th as f64))
            }
        }
    }
}

const BIG: Rect = Rect { x: -(1 << 29), y: -(1 << 29), w: 1 << 30, h: 1 << 30 };

impl Server {
    pub fn compositor_req(&mut self, c: Cid, op: u16, ver: u32, a: &mut Args) {
        use proto::wl_compositor::req;
        match op {
            req::CREATE_SURFACE => {
                let n = a.uint();
                let id = self.new_id();
                self.surfs.insert(id, Surface::new(id, c, n));
                self.new_obj(c, n, &proto::wl_surface::INTERFACE, ver, Obj::Surface(id));
            }
            req::CREATE_REGION => {
                let r = Obj::Region(Rc::new(RefCell::new(Region::new())));
                self.new_obj(c, a.uint(), &proto::wl_region::INTERFACE, 1, r);
            }
            _ => {}
        }
    }

    pub fn region_req(&mut self, op: u16, r: &Rc<RefCell<Region>>, a: &mut Args) {
        use proto::wl_region::req;
        if op == req::DESTROY {
            return;
        }
        let rect = Rect::new(a.int(), a.int(), a.int(), a.int());
        let mut r = r.borrow_mut();
        // Binlerce parçalı bölge her karede masraf olurdu.
        if r.rects().len() > 1024 {
            return;
        }
        if op == req::ADD { r.add(rect) } else { r.subtract(rect) }
    }

    pub fn surface_req(&mut self, c: Cid, id: u32, op: u16, sid: Sid, a: &mut Args) {
        use proto::wl_surface::{error, req};
        let ver = self.obj(c, id).map_or(1, |o| o.ver);
        match op {
            req::ATTACH => {
                let (b, dx, dy) = (a.uint(), a.int(), a.int());
                let buf = match self.obj(c, b).map(|o| &o.data) {
                    Some(Obj::Buffer(b)) => Some(*b),
                    _ => None,
                };
                if (dx, dy) != (0, 0) && ver >= 5 {
                    return self.perr(c, id, error::INVALID_OFFSET, "attach konumu v5'ten sonra 0 olmalı");
                }
                let Some(s) = self.surfs.get_mut(&sid) else { return };
                s.pend.buffer = Some(buf);
                if ver < 5 {
                    s.pend.offset = (dx, dy);
                }
            }
            req::DAMAGE | req::DAMAGE_BUFFER => {
                let r = Rect::new(a.int(), a.int(), a.int(), a.int());
                let Some(s) = self.surfs.get_mut(&sid) else { return };
                let d = if op == req::DAMAGE { &mut s.pend.damage } else { &mut s.pend.damage_buf };
                d.add(r);
                d.simplify(32);
            }
            req::FRAME => {
                let n = a.uint();
                self.new_obj(c, n, &proto::wl_callback::INTERFACE, 1, Obj::Inert);
                if let Some(s) = self.surfs.get_mut(&sid) {
                    s.pend.frames.push(n);
                }
            }
            req::SET_OPAQUE_REGION | req::SET_INPUT_REGION => {
                let r = a.uint();
                let r = self.region_arg(c, r);
                let Some(s) = self.surfs.get_mut(&sid) else { return };
                if op == req::SET_OPAQUE_REGION {
                    s.pend.opaque = Some(r.unwrap_or_default());
                } else {
                    s.pend.input = Some(r);
                }
            }
            req::COMMIT => self.commit(c, id, sid),
            req::SET_BUFFER_TRANSFORM => match u32::try_from(a.int()).ok().and_then(Transform::from_wl) {
                Some(t) => {
                    if let Some(s) = self.surfs.get_mut(&sid) {
                        s.pend.transform = Some(t);
                    }
                }
                None => self.perr(c, id, error::INVALID_TRANSFORM, "geçersiz dönüşüm"),
            },
            req::SET_BUFFER_SCALE => {
                let v = a.int();
                if v <= 0 {
                    return self.perr(c, id, error::INVALID_SCALE, "ölçek pozitif olmalı");
                }
                if let Some(s) = self.surfs.get_mut(&sid) {
                    s.pend.scale = Some(v);
                }
            }
            req::OFFSET => {
                if let Some(s) = self.surfs.get_mut(&sid) {
                    s.pend.offset = (a.int(), a.int());
                }
            }
            _ => {}
        }
    }

    /// Rol verir; yüzeyin farklı türde rolü varsa `false`.
    pub fn set_role(&mut self, sid: Sid, role: Role) -> bool {
        let Some(s) = self.surfs.get_mut(&sid) else { return false };
        if s.role != Role::None && !s.role.same_kind(role) {
            return false;
        }
        s.role = role;
        true
    }

    fn effectively_sync(&self, mut sid: Sid) -> bool {
        for _ in 0..MAX_DEPTH {
            match self.surfs.get(&sid).and_then(|s| s.sub.as_ref()) {
                Some(s) if s.sync => return true,
                Some(s) => sid = s.parent,
                None => return false,
            }
        }
        true
    }

    fn commit(&mut self, c: Cid, id: u32, sid: Sid) {
        let Some(s) = self.surfs.get_mut(&sid) else { return };
        let mut p = std::mem::take(&mut s.pend);
        // Tampon attach ile commit arasında yok edilmiş olabilir.
        if let Some(Some(b)) = p.buffer {
            if self.bufs.get(&b).is_some_and(|b| b.obj != 0) {
                self.lock_buf(b);
            } else {
                p.buffer = Some(None);
            }
        }
        if !self.pre_commit(c, sid, &p) {
            // Az önce kilitlendi; kimseye geçmezse belleği istemci gittikten sonra da kalırdı.
            if let Some(b) = p.buffer.flatten() {
                self.unlock_buf(b);
            }
            return;
        }
        if self.effectively_sync(sid) {
            let Some(s) = self.surfs.get_mut(&sid) else { return };
            let (old, dropped) = match &mut s.cache {
                Some(old) => old.merge(p),
                None => {
                    s.cache = Some(p);
                    (None, Vec::new())
                }
            };
            if let Some(b) = old {
                self.unlock_buf(b);
            }
            self.discard_feedbacks(c, dropped);
            return;
        }
        // Eşzamanlıdan çıkmış yüzeyin bekleyen durumu önce gelir.
        if let Some(old) = self.surfs.get_mut(&sid).and_then(|s| s.cache.take()) {
            self.apply(c, id, sid, old);
        }
        self.apply(c, id, sid, p);
    }

    fn discard_feedbacks(&mut self, c: Cid, list: Vec<u32>) {
        for f in list {
            self.ev(c, f, proto::wp_presentation_feedback::ev::DISCARDED, &[]);
            self.del_obj(c, f);
        }
    }

    fn apply(&mut self, c: Cid, id: u32, sid: Sid, p: Pending) {
        let Some(s) = self.surfs.get_mut(&sid) else { return };
        let new_buf = p.buffer.is_some();
        let old_buf = if let Some(b) = p.buffer { std::mem::replace(&mut s.buf, b) } else { None };
        let before = (s.size, s.scale, s.transform, s.vp_src, s.vp_dst);
        s.scale = p.scale.unwrap_or(s.scale);
        s.transform = p.transform.unwrap_or(s.transform);
        s.vp_src = p.vp_src.unwrap_or(s.vp_src);
        s.vp_dst = p.vp_dst.unwrap_or(s.vp_dst);
        if let Some(o) = p.opaque {
            s.opaque = o;
        }
        let mut input_changed = false;
        if let Some(i) = p.input {
            input_changed = s.input != i;
            s.input = i;
        }
        s.delta = (near(s.delta.0.saturating_add(p.offset.0)), near(s.delta.1.saturating_add(p.offset.1)));
        s.frames.extend(p.frames);
        let stale = std::mem::replace(&mut s.feedbacks, p.feedbacks);

        let dims = s.buf.and_then(|b| self.bufs.get(&b)).map(|b| (b.w, b.h));
        let old_dims = old_buf.and_then(|b| self.bufs.get(&b)).map(|b| (b.w, b.h));
        let Some(s) = self.surfs.get_mut(&sid) else { return };
        let mut bad_viewport = false;
        s.size = match dims {
            None => (0, 0),
            Some((bw, bh)) => {
                let (tw, th) = if s.transform.swaps_axes() { (bh, bw) } else { (bw, bh) };
                let (w, h) = (tw as f64 / s.scale as f64, th as f64 / s.scale as f64);
                if let Some((x, y, sw, sh)) = s.vp_src {
                    // 24.8 yuvarlaması için küçük pay.
                    bad_viewport = x + sw > w + 1.0 / 256.0 || y + sh > h + 1.0 / 256.0;
                }
                match (s.vp_dst, s.vp_src) {
                    (Some(d), _) => d,
                    (None, Some((_, _, w, h))) => (w as i32, h as i32),
                    // 0'a yuvarlanan yüzey hiç çizilmezdi.
                    _ => ((w as i32).max(1), (h as i32).max(1)),
                }
            }
        };
        let vp = s.vp_obj;
        let bad_size = s.vp_dst.is_none() && s.vp_src.is_some_and(|r| r.2.fract() != 0.0 || r.3.fract() != 0.0);
        // Hasar: ikisi de yüzey koordinatına ve (shm yükleme için) tampon koordinatına çevrilir.
        let mapped_same = before == (s.size, s.scale, s.transform, s.vp_src, s.vp_dst) && dims == old_dims.or(dims);
        let simple = s.transform == Transform::Normal && s.vp_src.is_none();
        let whole = Rect::new(0, 0, s.size.0, s.size.1);
        if let (Some((bw, bh)), true) = (dims, new_buf || !p.damage.is_empty() || !p.damage_buf.is_empty()) {
            let (mut surf_d, mut buf_d) = (p.damage, p.damage_buf);
            if !mapped_same || !simple || s.size.0 <= 0 || s.size.1 <= 0 {
                surf_d = Region::from_rects(&[whole]);
                buf_d = Region::from_rects(&[Rect::new(0, 0, bw, bh)]);
            } else {
                let (kx, ky) = (bw as f64 / s.size.0 as f64, bh as f64 / s.size.1 as f64);
                let to_buf: Vec<Rect> = surf_d.rects().iter().map(|r| scale_out(r, kx, ky)).collect();
                let to_surf: Vec<Rect> = buf_d.rects().iter().map(|r| scale_out(r, 1.0 / kx, 1.0 / ky)).collect();
                to_buf.into_iter().for_each(|r| buf_d.add(r));
                to_surf.into_iter().for_each(|r| surf_d.add(r));
                surf_d.intersect(whole);
                buf_d.intersect(Rect::new(0, 0, bw, bh));
            }
            surf_d.simplify(16);
            s.tex_damage.add_region(&buf_d);
            s.tex_damage.simplify(16);
            if !surf_d.is_empty() {
                s.seq += 1;
                s.log.push_back((s.seq, surf_d));
                if s.log.len() > LOG_LEN {
                    s.log.pop_front();
                }
            }
        }
        if dims.is_none() {
            s.tex = None;
        }
        let kids = s.pend_children.take();
        let old_size = before.0;
        let resized = old_size != s.size;
        if let Some(k) = kids {
            s.children = k;
        }
        let list: Vec<Sid> = s.children.iter().copied().filter(|x| *x != sid).collect();

        if let Some(b) = old_buf {
            self.unlock_buf(b);
        }
        self.discard_feedbacks(c, stale);
        if bad_viewport && vp != 0 {
            return self.perr(c, vp, proto::wp_viewport::error::OUT_OF_BUFFER, "kaynak tamponun dışında");
        }
        if bad_size && vp != 0 {
            return self.perr(c, vp, proto::wp_viewport::error::BAD_SIZE, "hedef boyut yokken kaynak boyutu tam sayı olmalı");
        }
        let _ = id;
        for k in list {
            let Some(ks) = self.surfs.get_mut(&k) else { continue };
            if let Some(sub) = &mut ks.sub {
                sub.pos = sub.pend_pos.take().unwrap_or(sub.pos);
            }
            let (kc, kid) = (ks.client, ks.obj);
            let cache = if ks.sub.as_ref().is_some_and(|s| s.sync) || self.effectively_sync(k) {
                self.surfs.get_mut(&k).and_then(|s| s.cache.take())
            } else {
                None
            };
            if let Some(cache) = cache {
                self.apply(kc, kid, k, cache);
            }
        }
        if resized || input_changed {
            self.dirty_pointer = true;
        }
        self.role_commit(c, sid);
        self.schedule_surface(sid);
    }

    /// Yüzeyin (alt yüzeyse kökünün) görünebileceği çıktıları çizim için işaretler.
    pub fn schedule_surface(&mut self, sid: Sid) {
        let root = self.root(sid);
        match self.surfs.get(&root).map(|s| (s.role, s.out)) {
            Some((Role::Cursor, _)) => self.ptr.image_dirty = true,
            Some((Role::DragIcon, _)) | Some((_, None)) => self.schedule_all(),
            Some((_, Some(o))) => self.schedule(o),
            None => {}
        }
    }

    pub fn root(&self, mut sid: Sid) -> Sid {
        for _ in 0..MAX_DEPTH {
            match self.surfs.get(&sid).and_then(|s| s.sub.as_ref()) {
                Some(s) => sid = s.parent,
                None => break,
            }
        }
        sid
    }

    /// Alt yüzeylerle birlikte yüzey ağacı.
    pub fn tree(&self, root: Sid) -> Vec<Sid> {
        let mut out = vec![root];
        let mut i = 0;
        while i < out.len() && out.len() < 4096 {
            let me = out[i];
            if let Some(s) = self.surfs.get(&me) {
                out.extend(s.children.iter().copied().filter(|k| *k != me));
            }
            i += 1;
        }
        out
    }

    pub fn surface_gone(&mut self, sid: Sid) {
        self.role_surface_gone(sid);
        let Some(mut s) = self.surfs.remove(&sid) else { return };
        if let Some(sub) = &s.sub {
            self.unlink(sub.parent, sid);
        }
        for k in s.children.iter().chain(s.pend_children.iter().flatten()).filter(|k| **k != sid) {
            if let Some(k) = self.surfs.get_mut(k) {
                k.sub = None;
            }
        }
        let c = s.client;
        let (mut cbs, mut fb) = (std::mem::take(&mut s.frames), std::mem::take(&mut s.feedbacks));
        let cache = s.cache.take().unwrap_or_default();
        for b in [s.buf, cache.buffer.flatten()].into_iter().flatten() {
            self.unlock_buf(b);
        }
        for p in [cache, s.pend] {
            cbs.extend(p.frames);
            fb.extend(p.feedbacks);
        }
        for f in cbs {
            self.del_obj(c, f);
        }
        self.discard_feedbacks(c, fb);
        self.schedule_all();
    }

    fn unlink(&mut self, parent: Sid, sid: Sid) {
        if let Some(p) = self.surfs.get_mut(&parent) {
            p.children.retain(|k| *k != sid);
            if let Some(k) = &mut p.pend_children {
                k.retain(|k| *k != sid);
            }
        }
        self.dirty_pointer = true;
        self.schedule_all();
    }

    // ---- alt yüzeyler ----

    pub fn subcompositor_req(&mut self, c: Cid, id: u32, op: u16, a: &mut Args) {
        use proto::wl_subcompositor::{error, req};
        if op != req::GET_SUBSURFACE {
            return;
        }
        let (n, s, p) = (a.uint(), a.uint(), a.uint());
        let (Some(s), Some(p)) = (self.surf_arg(c, s), self.surf_arg(c, p)) else { return };
        if self.root(p) == s {
            return self.perr(c, id, error::BAD_PARENT, "yüzey kendi altına bağlanamaz");
        }
        if !self.sub_depth_ok(s, p) {
            return self.perr(c, id, error::BAD_PARENT, "alt yüzeyler çok derin");
        }
        if self.surfs.get(&s).is_some_and(|x| x.sub.is_some()) || !self.set_role(s, Role::Sub) {
            return self.perr(c, id, error::BAD_SURFACE, "yüzeyin zaten rolü var");
        }
        if let Some(s) = self.surfs.get_mut(&s) {
            s.sub = Some(Sub { parent: p, pos: (0, 0), pend_pos: None, sync: true });
        }
        if let Some(p) = self.surfs.get_mut(&p) {
            let cur = p.children.clone();
            p.pend_children.get_or_insert(cur).push(s);
        }
        let out = self.surfs.get(&p).and_then(|p| p.out);
        self.set_tree_output(s, out);
        self.new_obj(c, n, &proto::wl_subsurface::INTERFACE, 1, Obj::Subsurface(s));
    }

    /// `s`, altındakilerle birlikte `p`'ye bağlanınca ağaç `MAX_DEPTH`'i aşmıyor mu? `apply` özyinelidir; derinliği
    /// istemci seçseydi yığını taşırıp oturumu düşürebilirdi.
    fn sub_depth_ok(&self, s: Sid, p: Sid) -> bool {
        let (mut depth, mut at) = (1, p);
        while let Some(sub) = self.surfs.get(&at).and_then(|x| x.sub.as_ref()) {
            (depth, at) = (depth + 1, sub.parent);
        }
        let mut level = vec![s];
        while depth < MAX_DEPTH {
            // `children` yüzeyin kendisini de tutar.
            let kids = |k: &Sid| {
                let (me, list) = (*k, self.surfs.get(k).map(|x| x.pend_children.as_ref().unwrap_or(&x.children)));
                list.into_iter().flatten().copied().filter(move |k| *k != me)
            };
            level = level.iter().flat_map(kids).collect();
            if level.is_empty() {
                return true;
            }
            depth += 1;
        }
        false
    }

    pub fn subsurface_req(&mut self, c: Cid, id: u32, op: u16, sid: Sid, a: &mut Args) {
        use proto::wl_subsurface::{error, req};
        let Some(sub) = self.surfs.get_mut(&sid).and_then(|s| s.sub.as_mut()) else { return };
        let parent = sub.parent;
        match op {
            req::SET_POSITION => sub.pend_pos = Some((near(a.int()), near(a.int()))),
            req::PLACE_ABOVE | req::PLACE_BELOW => {
                let other = a.uint();
                let other = self.surf_arg(c, other);
                let Some(p) = self.surfs.get_mut(&parent) else { return };
                let cur = p.children.clone();
                let list = p.pend_children.get_or_insert(cur);
                list.retain(|k| *k != sid);
                match other.and_then(|o| list.iter().position(|k| *k == o)) {
                    Some(i) => list.insert(i + (op == req::PLACE_ABOVE) as usize, sid),
                    None => {
                        list.push(sid);
                        self.perr(c, id, error::BAD_SURFACE, "başvurulan yüzey kardeş değil");
                    }
                }
            }
            req::SET_SYNC => sub.sync = true,
            req::SET_DESYNC => {
                sub.sync = false;
                if !self.effectively_sync(sid)
                    && let Some((p, obj)) = self.surfs.get_mut(&sid).and_then(|s| Some((s.cache.take()?, s.obj)))
                {
                    self.apply(c, obj, sid, p);
                }
            }
            _ => {}
        }
    }

    pub fn subsurface_gone(&mut self, sid: Sid) {
        if let Some(sub) = self.surfs.get_mut(&sid).and_then(|s| s.sub.take()) {
            self.unlink(sub.parent, sid);
        }
    }

    // ---- viewporter, kesirli ölçek, sunum zamanı ----

    pub fn viewporter_req(&mut self, c: Cid, id: u32, op: u16, a: &mut Args) {
        if op != proto::wp_viewporter::req::GET_VIEWPORT {
            return;
        }
        let (n, s) = (a.uint(), a.uint());
        let Some(sid) = self.surf_arg(c, s) else { return };
        let Some(s) = self.surfs.get_mut(&sid) else { return };
        if s.vp_obj != 0 {
            return self.perr(c, id, proto::wp_viewporter::error::VIEWPORT_EXISTS, "yüzeyin viewport'u var");
        }
        s.vp_obj = n;
        self.new_obj(c, n, &proto::wp_viewport::INTERFACE, 1, Obj::Viewport(sid));
    }

    pub fn viewport_req(&mut self, c: Cid, id: u32, op: u16, sid: Sid, a: &mut Args) {
        use proto::wp_viewport::{error, req};
        if op == req::DESTROY {
            return;
        }
        let Some(s) = self.surfs.get_mut(&sid) else {
            return self.perr(c, id, error::NO_SURFACE, "yüzey yok edilmiş");
        };
        if op == req::SET_SOURCE {
            let r = (a.fixed(), a.fixed(), a.fixed(), a.fixed());
            if r == (-1.0, -1.0, -1.0, -1.0) {
                s.pend.vp_src = Some(None);
            } else if r.0 < 0.0 || r.1 < 0.0 || r.2 <= 0.0 || r.3 <= 0.0 {
                self.perr(c, id, error::BAD_VALUE, "geçersiz kaynak");
            } else {
                s.pend.vp_src = Some(Some(r));
            }
        } else {
            match (a.int(), a.int()) {
                (-1, -1) => s.pend.vp_dst = Some(None),
                (w, h) if w > 0 && h > 0 => s.pend.vp_dst = Some(Some((w.min(1 << 16), h.min(1 << 16)))),
                _ => self.perr(c, id, error::BAD_VALUE, "geçersiz hedef"),
            }
        }
    }

    pub fn viewport_gone(&mut self, sid: Sid) {
        if let Some(s) = self.surfs.get_mut(&sid) {
            s.vp_obj = 0;
            s.pend.vp_src = Some(None);
            s.pend.vp_dst = Some(None);
        }
    }

    pub fn fractional_req(&mut self, c: Cid, id: u32, op: u16, a: &mut Args) {
        use proto::wp_fractional_scale_manager_v1 as p;
        if op != p::req::GET_FRACTIONAL_SCALE {
            return;
        }
        let (n, s) = (a.uint(), a.uint());
        let Some(sid) = self.surf_arg(c, s) else { return };
        let Some(s) = self.surfs.get_mut(&sid) else { return };
        if s.frac_obj != 0 {
            return self.perr(c, id, p::error::FRACTIONAL_SCALE_EXISTS, "yüzeyin ölçek nesnesi var");
        }
        s.frac_obj = n;
        // Çıktısı henüz belli değilse odaktaki çıktı en iyi tahmindir; ilk kare doğru ölçekte gelir.
        let out = s.out.unwrap_or(self.focused_out);
        self.new_obj(c, n, &proto::wp_fractional_scale_v1::INTERFACE, 1, Obj::Fractional(sid));
        let scale = self.out(out).map_or(1.0, |o| o.scale);
        self.ev(c, n, proto::wp_fractional_scale_v1::ev::PREFERRED_SCALE, &[Arg::Uint((scale * 120.0).round() as u32)]);
    }

    pub fn presentation_req(&mut self, c: Cid, op: u16, ver: u32, a: &mut Args) {
        if op != proto::wp_presentation::req::FEEDBACK {
            return;
        }
        let (s, n) = (a.uint(), a.uint());
        self.new_obj(c, n, &proto::wp_presentation_feedback::INTERFACE, ver, Obj::Inert);
        match self.surf_arg(c, s).and_then(|s| self.surfs.get_mut(&s)) {
            Some(s) => s.pend.feedbacks.push(n),
            None => self.discard_feedbacks(c, vec![n]),
        }
    }

    /// Yüzey ağacının çıktısını değiştirir: enter/leave ve tercih edilen ölçek olayları.
    pub fn set_tree_output(&mut self, root: Sid, out: Option<u32>) {
        for sid in self.tree(root) {
            let Some(s) = self.surfs.get_mut(&sid) else { continue };
            if s.out == out {
                continue;
            }
            let old = std::mem::replace(&mut s.out, out);
            let (c, obj, frac) = (s.client, s.obj, s.frac_obj);
            let bound = |srv: &Server, o: Option<u32>| -> Vec<u32> {
                let list = srv.clients.get(&c).map(|c| c.outputs.clone()).unwrap_or_default();
                list.into_iter().filter(|(_, x)| Some(*x) == o).map(|(i, _)| i).collect()
            };
            for i in bound(self, old) {
                self.ev(c, obj, proto::wl_surface::ev::LEAVE, &[Arg::Object(i)]);
            }
            for i in bound(self, out) {
                self.ev(c, obj, proto::wl_surface::ev::ENTER, &[Arg::Object(i)]);
            }
            if let Some(scale) = out.and_then(|o| self.out(o)).map(|o| o.scale) {
                self.send_scale(c, obj, frac, scale);
            }
        }
    }

    pub fn send_scale(&mut self, c: Cid, obj: u32, frac: u32, scale: f64) {
        self.ev(c, obj, proto::wl_surface::ev::PREFERRED_BUFFER_SCALE, &[Arg::Int(scale.ceil() as i32)]);
        self.ev(c, obj, proto::wl_surface::ev::PREFERRED_BUFFER_TRANSFORM, &[Arg::Uint(0)]);
        if frac != 0 {
            let v = (scale * 120.0).round() as u32;
            self.ev(c, frac, proto::wp_fractional_scale_v1::ev::PREFERRED_SCALE, &[Arg::Uint(v)]);
        }
    }

    /// Yüzey çıktıdayken istemci wl_output'a sonradan bağlandıysa `enter` şimdi gider.
    pub fn enter_bound_output(&mut self, c: Cid, id: u32, out: u32) {
        let list: Vec<u32> =
            self.surfs.values().filter(|s| s.client == c && s.out == Some(out)).map(|s| s.obj).collect();
        for s in list {
            self.ev(c, s, proto::wl_surface::ev::ENTER, &[Arg::Object(id)]);
        }
    }

    /// Yüzeyin giriş bölgesi bu noktayı kabul ediyor mu (yüzey koordinatı).
    pub fn accepts_input(&self, sid: Sid, x: f64, y: f64) -> bool {
        self.surfs.get(&sid).is_some_and(|s| {
            let (x, y) = (x.floor() as i32, y.floor() as i32);
            Rect::new(0, 0, s.size.0, s.size.1).contains(x, y) && s.input.as_ref().is_none_or(|r| r.contains(x, y))
        })
    }

    /// Kısıtlanmamış giriş bölgesi.
    pub fn input_region(&self, sid: Sid) -> Region {
        let Some(s) = self.surfs.get(&sid) else { return Region::new() };
        let mut r = s.input.clone().unwrap_or_else(|| Region::from_rects(&[BIG]));
        r.intersect(Rect::new(0, 0, s.size.0, s.size.1));
        r
    }
}

/// Ölçekler ve dışa yuvarlar.
pub fn scale_out(r: &Rect, kx: f64, ky: f64) -> Rect {
    let (x0, y0) = ((r.x as f64 * kx).floor(), (r.y as f64 * ky).floor());
    let (x1, y1) = (((r.x as f64 + r.w as f64) * kx).ceil(), ((r.y as f64 + r.h as f64) * ky).ceil());
    Rect::new(x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32)
}

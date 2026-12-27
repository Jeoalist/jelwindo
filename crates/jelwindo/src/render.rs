//! Çizim: hasar bulma, GPU/CPU boyama, sunum, kare geri çağrıları, bekletme ve bekçi.

use crate::buffer::{BufKind, Buffer, Feedback, dma_cpu_format, map_linear, shm_image};
use crate::compositor::Surface;
use crate::cursor::CursorImg;
use crate::scene::{Elem, Key, What, diff};
use crate::seat::CursorSrc;
use crate::state::*;
use crate::{debug, error, info, warn};
use jw_backend::Rect as BRect;
use jw_sys::AsRawFd;
use jw_gpu::{FrameCtx, Gpu, Target, Texture};
use jw_render::{Canvas, Format, Image, Transform, cursor::Theme};
use jw_wire::{Arg, proto};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::PathBuf;

/// İstemcilerin yeni boyuta yetişmesi için en uzun bekleme.
const HOLD_MS: u64 = 150;
const WATCHDOG_MS: u64 = 1000;
/// Bu kadar kare geriye dek hasar bilinir; daha eski tampon baştan çizilir.
const HISTORY: usize = 8;

#[derive(Default)]
pub struct Renderer {
    pub gpu: Option<Gpu>,
    pub feedback: Option<Feedback>,
    pub themes: HashMap<u32, Theme>,
    pub cursor: Option<CursorImg>,
    pub cursor_src: Option<CursorSrc>,
    pub cursor_seq: u64,
    pub cursor_scale: f64,
    pub cursor_out: u32,
    /// `cursor`'ın GPU kopyası ve sürümü.
    cursor_tex: Option<Texture>,
    cursor_tex_seq: u64,
    /// Arka uç fb göstermiyor: GPU'da çizilip geri okunur (headless).
    readback: bool,
    /// Ekran görüntüsü için ayrı hedef.
    shot: Option<(i32, i32, Target)>,
    losses: u32,
}

pub struct Prev {
    pub elem: Elem,
    /// Üstü tamamen örtülü değil.
    pub visible: bool,
}

pub struct Slot {
    target: Target,
    pub fb: Option<u32>,
    /// En son çizildiği kare numarası; 0 = hiç.
    frame: u64,
    front: bool,
}

/// Arka uca verilmiş, henüz ekrana çıktığı bildirilmemiş kare.
#[derive(Default)]
pub struct Inflight {
    frames: Vec<(Cid, u32)>,
    feedbacks: Vec<(Cid, u32)>,
    bufs: Vec<Bid>,
    scanout: Option<Bid>,
    slot: Option<usize>,
    locked: bool,
}

/// Boyama hedefi: GPU karesi ya da CPU tuvali.
enum Paint<'a, 'b> {
    Gpu(FrameCtx<'a>, Option<&'a Texture>),
    Cpu(Canvas<'b>),
}

impl Paint<'_, '_> {
    fn fill(&mut self, r: Rect, c: u32, clip: &[Rect]) {
        match self {
            Paint::Gpu(f, _) => f.fill(r, c, clip),
            Paint::Cpu(k) => k.fill(r, c, clip),
        }
    }

    fn surface(&mut self, s: &Surface, b: &Buffer, e: &Elem, clip: &[Rect]) {
        let What::Surf { src, tr, alpha } = e.what else { return };
        let op = e.opaque.rects();
        match self {
            Paint::Gpu(f, _) => {
                let t = if matches!(b.kind, BufKind::Shm { .. }) { &s.tex } else { &b.tex };
                if let Some(t) = t {
                    f.image(t, src, e.dst, tr, alpha, op, clip);
                }
            }
            Paint::Cpu(k) => match &b.kind {
                BufKind::Shm { pool, off, stride, fmt } => {
                    let p = pool.borrow();
                    k.image(&shm_image(p.as_slice(), *off, *stride, b.w, b.h, *fmt), src, e.dst, tr, alpha, op, clip);
                }
                BufKind::Dma(d) => {
                    if let (Some(m), Some(p), Some(f)) = (&b.map, d.planes.first(), dma_cpu_format(d.fourcc)) {
                        let i = shm_image(m.as_slice(), p.offset as usize, p.stride as usize, b.w, b.h, f);
                        k.image(&i, src, e.dst, tr, alpha, op, clip);
                    }
                }
                BufKind::Pixel(_) => {}
            },
        }
    }

    fn cursor(&mut self, c: &CursorImg, dst: Rect, clip: &[Rect]) {
        let src = (0.0, 0.0, c.w as f64, c.h as f64);
        match self {
            Paint::Gpu(f, Some(t)) => f.image(t, src, dst, Transform::Normal, 1.0, &[], clip),
            Paint::Gpu(..) => {}
            Paint::Cpu(k) => k.image(&cursor_image(c), src, dst, Transform::Normal, 1.0, &[], clip),
        }
    }
}

fn cursor_image(c: &CursorImg) -> Image<'_> {
    Image { data: &c.pixels, stride: c.w as usize * 4, w: c.w, h: c.h, format: Format::Argb8888 }
}

/// Üstten alta: her öğenin `area` içinde görünen parçası ve en altta kalan zemin.
fn occlude(scene: &[Elem], area: &Region) -> (Vec<Region>, Region) {
    let mut rest = area.clone();
    let mut v = vec![Region::new(); scene.len()];
    for (i, e) in scene.iter().enumerate().rev() {
        if rest.is_empty() {
            break;
        }
        let mut r = rest.clone();
        r.intersect(e.dst.intersect(&e.clip));
        if !r.is_empty() {
            rest.subtract_region(&e.opaque);
            v[i] = r;
        }
    }
    (v, rest)
}

struct Content<'a> {
    surfs: &'a HashMap<Sid, Surface>,
    bufs: &'a HashMap<Bid, Buffer>,
    cursor: Option<&'a CursorImg>,
    bg: u32,
    full: Rect,
}

fn paint(p: &mut Paint, scene: &[Elem], area: &Region, k: &Content) {
    let (vis, rest) = occlude(scene, area);
    p.fill(k.full, k.bg, rest.rects());
    for (e, clip) in scene.iter().zip(&vis).filter(|(_, c)| !c.is_empty()) {
        let clip = clip.rects();
        match (e.what, e.key) {
            (What::Fill(c), _) => p.fill(e.dst, c, clip),
            (What::Border { width, color }, _) => match p {
                Paint::Gpu(f, _) => f.border(e.dst, width, color, clip),
                Paint::Cpu(c) => c.border(e.dst, width, color, clip),
            },
            (What::Cursor, _) => {
                if let Some(c) = k.cursor {
                    p.cursor(c, e.dst, clip);
                }
            }
            (What::Surf { .. }, Key::Surf(sid)) => {
                if let Some(s) = k.surfs.get(&sid)
                    && let Some(b) = s.buf.and_then(|b| k.bufs.get(&b))
                {
                    p.surface(s, b, e, clip);
                }
            }
            _ => {}
        }
    }
}

fn brects(r: &Region) -> Vec<BRect> {
    r.rects().iter().map(|r| BRect { x: r.x, y: r.y, w: r.w, h: r.h }).collect()
}

enum Shown {
    Yes,
    /// Arka uç şu an kare almıyor; `Presented` ya da oturum dönüşüyle yeniden denenir.
    Busy,
    /// Bu yol çalışmadı.
    Failed(String),
}

impl Server {
    // ---- kurulum ----

    pub fn init_renderer(&mut self) {
        let headless = self.opts.backend_name == "headless";
        let want = match self.opts.renderer {
            RendererPref::Cpu => false,
            RendererPref::Gpu => true,
            RendererPref::Auto => !headless,
        };
        if want && !self.open_gpu() && self.opts.renderer == RendererPref::Gpu {
            warn!("--renderer gpu istendi ama GPU açılamadı, CPU ile sürülüyor");
        }
        if self.r.gpu.is_some() {
            self.enable_dmabuf();
        } else {
            info!("çizim: CPU");
        }
    }

    fn open_gpu(&mut self) -> bool {
        let node = std::env::var_os("JW_RENDER_NODE").map(PathBuf::from).or_else(|| self.backend.render_node());
        match Gpu::open(self.backend.drm_fd(), node.as_deref()) {
            Ok(g) => {
                self.r.readback = self.opts.backend_name == "headless";
                info!("çizim: GPU ({})", g.describe());
                self.r.gpu = Some(g);
                true
            }
            Err(e) => {
                warn!("GPU kullanılamıyor: {e}");
                false
            }
        }
    }

    /// GPU sıfırlandı ya da çizemiyor. Önce yeniden açılır, tekrarlarsa CPU'ya düşülür.
    fn lose_gpu(&mut self, why: &str, retry: bool) {
        error!("GPU yolu bırakıldı: {why}");
        self.r.losses += 1;
        self.r.cursor_tex = None;
        self.r.shot = None;
        for s in self.surfs.values_mut() {
            s.tex = None;
        }
        for b in self.bufs.values_mut() {
            b.tex = None;
            b.tex_failed = false;
        }
        for i in 0..self.outs.len() {
            self.drop_targets(i);
        }
        self.r.gpu = None;
        if !(retry && self.r.losses <= 3 && self.open_gpu()) {
            info!("çizim: CPU");
            // Yeni istemciler CPU'nun okuyamayacağı tampon ayırmasın.
            self.remove_global(G::Dmabuf);
        }
        self.damage_all();
    }

    pub fn drop_targets(&mut self, i: usize) {
        for s in std::mem::take(&mut self.outs[i].targets) {
            if let Some(fb) = s.fb {
                self.backend.destroy_fb(fb);
            }
        }
        self.outs[i].inflight.slot = None;
    }

    // ---- işaretleme ----

    pub fn schedule(&mut self, out: u32) {
        if let Some(o) = self.out_mut(out) {
            o.dirty = true;
            o.stats.queue();
        }
    }

    pub fn schedule_all(&mut self) {
        for o in &mut self.outs {
            o.dirty = true;
            o.stats.queue();
        }
    }

    /// Her şeyi baştan çiz: tampon içeriği bilinmiyor.
    pub fn damage_all(&mut self) {
        for o in &mut self.outs {
            o.dirty = true;
            o.full = true;
        }
        self.ptr.image_dirty = true;
    }

    pub fn set_dpms(&mut self, on: bool) {
        if self.dpms == on {
            return;
        }
        info!("ekran {}", if on { "açılıyor" } else { "kapatılıyor" });
        self.dpms = on;
        self.backend.set_dpms(on);
        self.forget_unlocked();
        if on {
            self.damage_all();
        } else if self.lock.is_some() {
            self.schedule_all();
        }
    }

    // ---- bekletme ----

    /// `wid`, `serial`'i uygulayan kareyi verene dek çıktı eski kareyi göstersin.
    pub fn begin_hold(&mut self, out: u32, wid: Wid, serial: u32) {
        if self.lock.is_some() {
            return;
        }
        let Some(o) = self.out_mut(out) else { return };
        o.hold.retain(|h| h.0 != wid);
        o.hold.push((wid, serial));
        o.dirty = true;
        if !self.armed(Tm::Hold(out)) {
            self.arm(Tm::Hold(out), HOLD_MS);
        }
    }

    pub fn release_hold(&mut self, out: u32, why: &str) {
        self.disarm(Tm::Hold(out));
        let Some(o) = self.out_mut(out) else { return };
        o.hold.clear();
        o.dirty = true;
        debug!("bekletme bitti: {why}");
        self.continue_resize();
    }

    // ---- kare ----

    pub fn render_dirty(&mut self) {
        self.update_cursor();
        let ids: Vec<u32> = self.outs.iter().filter(|o| o.dirty && !o.pending).map(|o| o.id).collect();
        for id in ids {
            self.render(id);
        }
    }

    fn render(&mut self, id: u32) {
        let Some(i) = self.outs.iter().position(|o| o.id == id) else { return };
        if !self.active_session || !self.dpms {
            // Ekranda hiçbir şey yok: kilit için bu da güvenli durumdur.
            if self.lock.is_some() {
                self.lock_shown(id);
            }
            return;
        }
        if !self.outs[i].hold.is_empty() && self.lock.is_none() {
            return self.arm_vblank(id);
        }
        if self.r.gpu.as_ref().is_some_and(|g| g.is_lost()) {
            self.lose_gpu("sürücü sıfırlandı", true);
        }
        let o = &self.outs[i];
        let sw = !self.ptr.hw && self.r.cursor_out == id;
        let scene = self.scene(o, sw);
        let whole = Rect::new(0, 0, o.w, o.h);
        let mut damage = if o.full {
            Region::from_rects(&[whole])
        } else {
            let old: Vec<Elem> = o.prev.iter().map(|p| p.elem.clone()).collect();
            diff(&old, &scene, |e, since| self.elem_damage(e, since))
        };
        damage.intersect(whole);
        damage.simplify(24);
        if damage.is_empty() {
            self.outs[i].dirty = false;
            self.outs[i].stats.queued = 0;
            self.set_prev(i, scene, whole);
            if self.lock.is_some() {
                self.lock_shown(id);
            }
            return self.arm_vblank(id);
        }
        self.outs[i].stats.begin();
        self.client_fences(i, &scene);
        let mut shown = Shown::Failed(String::new());
        if self.r.gpu.is_some() {
            shown = self.try_scanout(i, &scene, whole, &damage);
            if matches!(shown, Shown::Failed(_)) {
                self.outs[i].scanout = false;
                shown = self.render_gpu(i, &scene, whole, &damage);
                if let Shown::Failed(e) = &shown {
                    let e = e.clone();
                    self.lose_gpu(&e, false);
                    damage = Region::from_rects(&[whole]);
                }
            }
        }
        if matches!(shown, Shown::Failed(_)) {
            shown = self.render_cpu(i, &scene, whole, &damage);
        }
        match shown {
            Shown::Yes => {}
            Shown::Busy => return,
            Shown::Failed(e) => {
                error!("{}: kare gösterilemedi: {e}", self.outs[i].info.name);
                // Sürekli hata döngüyü meşgul etmesin; bekçi yeniden dener.
                self.outs[i].pending = true;
                return self.arm(Tm::Watchdog(id), WATCHDOG_MS);
            }
        }
        self.submitted(i, scene, whole, &damage);
    }

    fn submitted(&mut self, i: usize, scene: Vec<Elem>, whole: Rect, damage: &Region) {
        self.set_prev(i, scene, whole);
        let locked = self.lock.is_some();
        let headless = self.opts.backend_name == "headless";
        let o = &mut self.outs[i];
        if headless {
            // Sahte vblank gönderimden sayılır; geri okuma her kareyi geç gösterirdi.
            o.stats.begin();
        }
        o.stats.handed();
        o.dirty = false;
        o.full = false;
        o.pending = true;
        o.frame_no += 1;
        o.history.push_front(damage.clone());
        o.history.truncate(HISTORY);
        o.inflight.locked = locked;
        let id = o.id;
        let seen: Vec<Sid> = o.prev.iter().filter(|p| p.visible).filter_map(|p| surf_key(&p.elem)).collect();
        for sid in seen {
            let Some(s) = self.surfs.get_mut(&sid) else { continue };
            let (c, buf) = (s.client, s.buf);
            let (f, b) = (std::mem::take(&mut s.frames), std::mem::take(&mut s.feedbacks));
            let dma = buf.filter(|b| matches!(self.bufs.get(b).map(|b| &b.kind), Some(BufKind::Dma(_))));
            if let Some(b) = dma {
                // GPU okurken istemci üstüne yazmasın.
                self.lock_buf(b);
            }
            let fl = &mut self.outs[i].inflight;
            fl.frames.extend(f.into_iter().map(|f| (c, f)));
            fl.feedbacks.extend(b.into_iter().map(|f| (c, f)));
            fl.bufs.extend(dma);
        }
        self.disarm(Tm::Vblank(id));
        self.arm(Tm::Watchdog(id), WATCHDOG_MS);
        self.screencopy_damaged(id, damage);
    }

    /// İstemci tamponlarına hâlâ yazan GPU işleri; yalnızca zaman ölçümü için.
    fn client_fences(&mut self, i: usize, scene: &[Elem]) {
        for b in scene.iter().filter_map(surf_key).filter_map(|s| self.bufs.get(&self.surfs.get(&s)?.buf?)) {
            if let BufKind::Dma(d) = &b.kind
                && let Some(f) = d.planes.first().and_then(|p| jw_sys::dmabuf_fence(p.fd.as_raw_fd()).ok())
            {
                self.outs[i].stats.clients.push(f);
            }
        }
    }

    fn set_prev(&mut self, i: usize, scene: Vec<Elem>, whole: Rect) {
        let (vis, _) = occlude(&scene, &Region::from_rects(&[whole]));
        self.outs[i].prev =
            scene.into_iter().zip(vis).map(|(elem, v)| Prev { elem, visible: !v.is_empty() }).collect();
    }

    /// `age` kare önceki içeriğin üstüne çizilecek bölge.
    fn repaint_area(&self, i: usize, whole: Rect, damage: &Region, age: u64) -> Region {
        let o = &self.outs[i];
        if o.full || age == 0 || age as usize - 1 > o.history.len() {
            return Region::from_rects(&[whole]);
        }
        let mut r = damage.clone();
        for h in o.history.iter().take(age as usize - 1) {
            r.add_region(h);
        }
        r.simplify(24);
        r
    }

    // ---- CPU ----

    fn map_for_cpu(&mut self, scene: &[Elem]) {
        for sid in scene.iter().filter_map(surf_key) {
            let Some(b) = self.surfs.get(&sid).and_then(|s| s.buf).and_then(|b| self.bufs.get_mut(&b)) else { continue };
            if let BufKind::Dma(d) = &b.kind
                && b.map.is_none()
                && !b.tex_failed
            {
                b.map = map_linear(d);
                b.tex_failed = b.map.is_none();
            }
        }
    }

    fn render_cpu(&mut self, i: usize, scene: &[Elem], whole: Rect, damage: &Region) -> Shown {
        self.map_for_cpu(scene);
        let idx = self.outs[i].idx;
        let mut areas: Vec<Region> = Vec::new();
        for age in 0..=HISTORY as u64 + 1 {
            areas.push(self.repaint_area(i, whole, damage, age));
        }
        let Server { backend, surfs, bufs, r, cfg, .. } = self;
        let Some(f) = backend.begin_frame(idx) else { return Shown::Busy };
        let area = areas.get(f.age as usize).unwrap_or(&areas[0]);
        let k = Content { surfs, bufs, cursor: r.cursor.as_ref(), bg: cfg.general.background.premultiplied(), full: whole };
        let c = Canvas { pixels: f.pixels, stride: f.stride, w: f.w, h: f.h };
        paint(&mut Paint::Cpu(c), scene, area, &k);
        match backend.end_frame(idx, &brects(damage)) {
            Ok(()) => Shown::Yes,
            Err(e) if e.kind() == ErrorKind::WouldBlock => Shown::Busy,
            Err(e) => Shown::Failed(e.to_string()),
        }
    }

    // ---- GPU ----

    /// Sahnedeki shm içeriğini dokulara yükler; dönüş yüklenen bayt sayısıdır. Hata, o yüzeyi çizmemekle kalır.
    fn upload(&mut self, scene: &[Elem]) -> u64 {
        let Server { surfs, bufs, r, .. } = self;
        let Some(g) = &mut r.gpu else { return 0 };
        let mut bytes = 0;
        for sid in scene.iter().filter_map(surf_key) {
            let Some(s) = surfs.get_mut(&sid) else { continue };
            let Some(b) = s.buf.and_then(|b| bufs.get_mut(&b)) else { continue };
            match &b.kind {
                BufKind::Shm { pool, off, stride, fmt } => {
                    if s.tex.is_some() && s.tex_damage.is_empty() {
                        continue;
                    }
                    let p = pool.borrow();
                    let img = shm_image(p.as_slice(), *off, *stride, b.w, b.h, *fmt);
                    let whole = Rect::new(0, 0, b.w, b.h);
                    bytes += match &s.tex {
                        Some(t) if t.size() == (b.w, b.h) => s.tex_damage.rects().iter().map(|r| area(r.intersect(&whole))).sum(),
                        _ => area(whole),
                    };
                    if let Err(e) = g.upload(&mut s.tex, &img, s.tex_damage.rects())
                        && !b.tex_failed
                    {
                        b.tex_failed = true;
                        warn!("doku yüklenemedi ({}x{}): {e}", b.w, b.h);
                    }
                    s.tex_damage.clear();
                }
                // GPU yeniden açıldıysa doku da yeniden kurulur.
                BufKind::Dma(d) if b.tex.is_none() && !b.tex_failed => match g.import_dmabuf(d) {
                    Ok(t) => b.tex = Some(t),
                    Err(e) => {
                        b.tex_failed = true;
                        warn!("dmabuf yeniden alınamadı: {e}");
                    }
                },
                _ => {}
            }
        }
        if let Some(c) = &r.cursor
            && r.cursor_tex_seq != c.seq
        {
            match g.upload(&mut r.cursor_tex, &cursor_image(c), &[Rect::new(0, 0, c.w, c.h)]) {
                Ok(()) => r.cursor_tex_seq = c.seq,
                Err(e) => debug!("imleç dokusu: {e}"),
            }
        }
        bytes
    }

    /// Ekrana verilebilir hedefler: sürücünün önerdiği yerleşim, olmazsa LINEAR.
    fn make_targets(&mut self, i: usize) -> Result<(), String> {
        if !self.outs[i].targets.is_empty() {
            return Ok(());
        }
        let (w, h, idx) = (self.outs[i].w, self.outs[i].h, self.outs[i].idx);
        let formats = self.backend.scanout_formats(idx);
        let linear: Vec<(u32, Vec<u64>)> = formats.iter().map(|f| (f.0, vec![0])).collect();
        let mut last = String::from("hedef yok");
        for list in [formats, linear] {
            let mut v = Vec::new();
            while v.len() < 2 {
                let Some(g) = &mut self.r.gpu else { return Err("GPU yok".into()) };
                let t = match g.create_target(w, h, &list) {
                    Ok(t) => t,
                    Err(e) => {
                        last = e;
                        break;
                    }
                };
                let fb = if self.r.readback {
                    None
                } else {
                    match self.backend.import_fb(t.dmabuf()) {
                        Ok(f) => Some(f),
                        Err(e) => {
                            last = format!("import_fb (modifier {:#x}): {e}", t.dmabuf().modifier);
                            break;
                        }
                    }
                };
                v.push(Slot { target: t, fb, frame: 0, front: false });
            }
            if v.len() == 2 {
                debug!("{}: GPU hedefleri modifier {:#x}", self.outs[i].info.name, v[0].target.dmabuf().modifier);
                self.outs[i].targets = v;
                return Ok(());
            }
            v.iter().filter_map(|s: &Slot| s.fb).for_each(|f| self.backend.destroy_fb(f));
            warn!("GPU hedefi reddedildi: {last}");
        }
        Err(last)
    }

    fn render_gpu(&mut self, i: usize, scene: &[Elem], whole: Rect, damage: &Region) -> Shown {
        if let Err(e) = self.make_targets(i) {
            return Shown::Failed(e);
        }
        self.outs[i].stats.step(0);
        let bytes = self.upload(scene);
        self.outs[i].stats.step(1);
        self.outs[i].stats.now.uploaded = bytes;
        let o = &self.outs[i];
        let Some(n) = (0..o.targets.len()).filter(|n| !o.targets[*n].front).max_by_key(|n| o.targets[*n].frame) else {
            return Shown::Failed("boş hedef yok".into());
        };
        let next = o.frame_no + 1;
        let age = if o.targets[n].frame == 0 { 0 } else { next - o.targets[n].frame };
        let area = self.repaint_area(i, whole, damage, age);
        let idx = o.idx;
        let Server { backend, surfs, bufs, r, cfg, outs, .. } = self;
        let k = Content { surfs, bufs, cursor: r.cursor.as_ref(), bg: cfg.general.background.premultiplied(), full: whole };
        let Output { targets, inflight, stats, .. } = &mut outs[i];
        let slot = &mut targets[n];
        let Some(g) = &mut r.gpu else { return Shown::Failed("GPU yok".into()) };
        let ctx = match g.frame(&slot.target) {
            Ok(c) => c,
            Err(e) => return Shown::Failed(e),
        };
        let mut p = Paint::Gpu(ctx, r.cursor_tex.as_ref());
        paint(&mut p, scene, &area, &k);
        let Paint::Gpu(mut ctx, _) = p else { return Shown::Busy };
        // Yarıda kalırsa içerik bilinmez.
        slot.frame = 0;
        let res = if r.readback {
            let px = ctx.read_pixels(whole);
            if let Err(e) = ctx.finish() {
                return Shown::Failed(e);
            }
            let row = whole.w as usize * 4;
            if px.len() < row * whole.h as usize {
                return Shown::Failed("geri okuma başarısız".into());
            }
            let Some(f) = backend.begin_frame(idx) else { return Shown::Busy };
            for (d, s) in f.pixels.chunks_mut(f.stride).zip(px.chunks_exact(row)) {
                d[..row].copy_from_slice(s);
            }
            backend.end_frame(idx, &brects(damage))
        } else {
            let fence = match ctx.finish() {
                Ok(f) => f,
                Err(e) => return Shown::Failed(e),
            };
            let Some(fb) = slot.fb else { return Shown::Failed("fb yok".into()) };
            stats.drawn();
            stats.fence = fence.as_ref().and_then(|f| f.try_clone().ok());
            backend.present_fb(idx, fb, fence, &brects(damage))
        };
        match res {
            Ok(()) => {
                slot.frame = next;
                inflight.slot = Some(n);
                Shown::Yes
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => Shown::Busy,
            Err(e) => Shown::Failed(e.to_string()),
        }
    }

    /// Ekranı tek başına kaplayan opak dmabuf, bileştirmeden doğrudan taranır.
    fn try_scanout(&mut self, i: usize, scene: &[Elem], whole: Rect, damage: &Region) -> Shown {
        let no = || Shown::Failed(String::new());
        if self.r.readback {
            return no();
        }
        let Some(e) = scene.last().filter(|e| e.dst == whole && e.clip == whole && e.opaque.rects() == [whole]) else {
            return no();
        };
        let (Some(sid), What::Surf { src, tr: Transform::Normal, .. }) = (surf_key(e), e.what) else { return no() };
        let Some(bid) = self.surfs.get(&sid).and_then(|s| s.buf) else { return no() };
        let idx = self.outs[i].idx;
        let Server { backend, bufs, outs, .. } = self;
        let stats = &mut outs[i].stats;
        let Some(b) = bufs.get_mut(&bid) else { return no() };
        let BufKind::Dma(d) = &b.kind else { return no() };
        if b.no_scanout || (b.w, b.h) != (whole.w, whole.h) || src != (0.0, 0.0, b.w as f64, b.h as f64) {
            return no();
        }
        let fb = match b.fb {
            Some(f) => f,
            None => match backend.import_fb(d) {
                Ok(f) => *b.fb.insert(f),
                Err(e) => {
                    debug!("doğrudan tarama yok: {e}");
                    b.no_scanout = true;
                    return no();
                }
            },
        };
        if !backend.test_fb(idx, fb) {
            b.no_scanout = true;
            return no();
        }
        stats.drawn();
        match backend.present_fb(idx, fb, None, &brects(damage)) {
            Ok(()) => {
                self.lock_buf(bid);
                let o = &mut self.outs[i];
                o.inflight.scanout = Some(bid);
                if !std::mem::replace(&mut o.scanout, true) {
                    debug!("{}: doğrudan tarama", o.info.name);
                }
                Shown::Yes
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => Shown::Busy,
            Err(_) => {
                b.no_scanout = true;
                no()
            }
        }
    }

    // ---- sunum ----

    pub fn presented(&mut self, output: usize, time: u64, seq: u32) {
        let Some(o) = self.outs.iter_mut().find(|o| o.idx == output && o.pending) else { return };
        let time = if time == 0 { jw_sys::now_ns() } else { time };
        o.pending = false;
        o.last_present = time;
        o.stalls = 0;
        let (id, period) = (o.id, o.period());
        let fl = std::mem::take(&mut o.inflight);
        let t = o.stats.take();
        if let Some(s) = o.stats.shown(time, period, fl.scanout.is_some(), t) {
            info!("{}: {s}", o.info.name);
        }
        for (n, s) in o.targets.iter_mut().enumerate() {
            s.front = fl.slot == Some(n);
        }
        let old = std::mem::replace(&mut o.on_screen, fl.scanout);
        self.disarm(Tm::Watchdog(id));
        for b in fl.bufs.into_iter().chain(old) {
            self.unlock_buf(b);
        }
        self.send_frames(fl.frames);
        self.send_presented(id, fl.feedbacks, time, period, seq);
        if fl.locked {
            self.lock_shown(id);
        }
    }

    fn send_frames(&mut self, list: Vec<(Cid, u32)>) {
        let t = jw_sys::now_ms();
        for (c, f) in list {
            self.ev(c, f, proto::wl_callback::ev::DONE, &[Arg::Uint(t)]);
            self.del_obj(c, f);
        }
    }

    fn send_presented(&mut self, out: u32, list: Vec<(Cid, u32)>, time: u64, period: u64, seq: u32) {
        use proto::wp_presentation_feedback::{ev, kind};
        let s = time / 1_000_000_000;
        for (c, f) in list {
            let outs = self.clients.get(&c).map(|c| c.outputs.clone()).unwrap_or_default();
            for (o, _) in outs.into_iter().filter(|x| x.1 == out) {
                self.ev(c, f, ev::SYNC_OUTPUT, &[Arg::Object(o)]);
            }
            let args = [
                Arg::Uint((s >> 32) as u32),
                Arg::Uint(s as u32),
                Arg::Uint((time % 1_000_000_000) as u32),
                Arg::Uint(period as u32),
                Arg::Uint(0),
                Arg::Uint(seq),
                Arg::Uint(kind::VSYNC),
            ];
            self.ev(c, f, ev::PRESENTED, &args);
            self.del_obj(c, f);
        }
    }

    /// Ekranda görünen ve geri çağrı bekleyen yüzeyler (imleç dahil).
    fn waiting(&self, id: u32) -> Vec<Sid> {
        let Some(o) = self.out(id) else { return Vec::new() };
        let mut v: Vec<Sid> = o.prev.iter().filter(|p| p.visible).filter_map(|p| surf_key(&p.elem)).collect();
        if let CursorSrc::Surface(s) = self.ptr.cursor
            && self.r.cursor_out == id
        {
            v.push(s);
        }
        // Bekletme sürerken yeni açılan pencere henüz çizilmedi; geri çağrı almazsa beklenen kareyi de veremez.
        for w in o.hold.iter().filter_map(|h| self.wins.get(&h.0)) {
            v.extend(self.tree(w.surf).into_iter().filter(|s| !v.contains(s)).collect::<Vec<_>>());
        }
        v.retain(|s| self.surfs.get(s).is_some_and(|s| !s.frames.is_empty() || !s.feedbacks.is_empty()));
        v
    }

    /// Hasarsız commit'lerin geri çağrıları bir sonraki kare zamanında gider; bekleyen yoksa zamanlayıcı kurulmaz.
    pub fn arm_vblank(&mut self, id: u32) {
        if self.armed(Tm::Vblank(id)) || self.waiting(id).is_empty() {
            return;
        }
        let Some(o) = self.out(id) else { return };
        let (now, p) = (jw_sys::now_ns(), o.period());
        let next = o.last_present + (now.saturating_sub(o.last_present) / p + 1) * p;
        self.arm_ns(Tm::Vblank(id), next);
    }

    pub fn fake_vblank(&mut self, id: u32) {
        let mut frames = Vec::new();
        let mut fb = Vec::new();
        for s in self.waiting(id) {
            let Some(s) = self.surfs.get_mut(&s) else { continue };
            let c = s.client;
            frames.extend(std::mem::take(&mut s.frames).into_iter().map(|f| (c, f)));
            fb.extend(std::mem::take(&mut s.feedbacks).into_iter().map(|f| (c, f)));
        }
        self.send_frames(frames);
        self.discard(fb);
    }

    fn discard(&mut self, list: Vec<(Cid, u32)>) {
        for (c, f) in list {
            self.ev(c, f, proto::wp_presentation_feedback::ev::DISCARDED, &[]);
            self.del_obj(c, f);
        }
    }

    /// `Presented` gelmedi: sürücü flip olayını kaybetti ya da ekran kapandı.
    pub fn present_watchdog(&mut self, id: u32) {
        let asleep = !self.dpms || !self.active_session;
        let Some(o) = self.out_mut(id) else { return };
        if !o.pending {
            return;
        }
        let name = o.info.name.clone();
        if !asleep {
            o.stalls += 1;
        }
        let stalls = o.stalls;
        o.pending = false;
        o.full = true;
        o.dirty = true;
        self.drop_inflight(id);
        if asleep {
            return;
        }
        warn!("{name}: kare {WATCHDOG_MS} ms içinde ekrana çıkmadı ({stalls}. kez), yeniden çiziliyor");
        if stalls >= 2 && self.r.gpu.is_some() {
            self.lose_gpu("kareler ekrana çıkmıyor", false);
        }
    }

    /// Uçuştaki kareyi olmamış sayar; istemciler bekleyip kalmasın diye geri çağrıları gönderir.
    pub fn drop_inflight(&mut self, id: u32) {
        let Some(o) = self.out_mut(id) else { return };
        let fl = std::mem::take(&mut o.inflight);
        // Hangi tamponun ekranda olduğu belirsiz: hedefler baştan çizilir.
        for s in &mut o.targets {
            (s.frame, s.front) = (0, false);
        }
        for b in fl.bufs.into_iter().chain(fl.scanout) {
            self.unlock_buf(b);
        }
        self.send_frames(fl.frames);
        self.discard(fl.feedbacks);
    }

    // ---- geri okuma ----

    /// Çıktının `phys` bölgesi: BGRX, adım `w * 4`, üstten alta. Kilitliyken yalnızca kilit ekranı görünür.
    pub fn read_output(&mut self, out: u32, phys: Rect, cursor: bool) -> Option<Vec<u8>> {
        self.update_cursor();
        let o = self.out(out)?;
        let whole = Rect::new(0, 0, o.w, o.h);
        if phys.is_empty() || !whole.contains_rect(&phys) {
            return None;
        }
        let scene = self.scene(o, cursor && self.r.cursor_out == out);
        let area = Region::from_rects(&[phys]);
        let bg = self.cfg.general.background.premultiplied();
        if self.r.gpu.is_some() {
            self.upload(&scene);
            let Server { surfs, bufs, r, .. } = self;
            let g = r.gpu.as_mut()?;
            if r.shot.as_ref().is_none_or(|s| (s.0, s.1) != (whole.w, whole.h)) {
                let t = g.create_target(whole.w, whole.h, &[]).map_err(|e| warn!("ekran görüntüsü hedefi: {e}")).ok()?;
                r.shot = Some((whole.w, whole.h, t));
            }
            let k = Content { surfs, bufs, cursor: r.cursor.as_ref(), bg, full: whole };
            let ctx = g.frame(&r.shot.as_ref()?.2).map_err(|e| warn!("ekran görüntüsü: {e}")).ok()?;
            let mut p = Paint::Gpu(ctx, r.cursor_tex.as_ref());
            paint(&mut p, &scene, &area, &k);
            let Paint::Gpu(mut ctx, _) = p else { return None };
            let px = ctx.read_pixels(phys);
            let _ = ctx.finish();
            return (px.len() == phys.w as usize * phys.h as usize * 4).then_some(px);
        }
        self.map_for_cpu(&scene);
        let stride = whole.w as usize * 4;
        let mut px = vec![0u8; stride * whole.h as usize];
        let k = Content { surfs: &self.surfs, bufs: &self.bufs, cursor: self.r.cursor.as_ref(), bg, full: whole };
        let c = Canvas { pixels: &mut px, stride, w: whole.w, h: whole.h };
        paint(&mut Paint::Cpu(c), &scene, &area, &k);
        if phys == whole {
            return Some(px);
        }
        let (x, n) = (phys.x as usize * 4, phys.w as usize * 4);
        let rows = px.chunks_exact(stride).skip(phys.y as usize).take(phys.h as usize);
        Some(rows.flat_map(|r| r[x..x + n].iter().copied()).collect())
    }
}

/// Dikdörtgenin 32 bitlik piksellerle bayt sayısı.
fn area(r: Rect) -> u64 {
    if r.is_empty() { 0 } else { r.w as u64 * r.h as u64 * 4 }
}

fn surf_key(e: &Elem) -> Option<Sid> {
    match e.key {
        Key::Surf(s) => Some(s),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occlusion_skips_hidden_surfaces() {
        let whole = Rect::new(0, 0, 100, 100);
        let e = |s: Sid, r: Rect, op: bool| Elem {
            key: Key::Surf(s),
            what: What::Fill(0),
            dst: r,
            clip: whole,
            opaque: if op { Region::from_rects(&[r]) } else { Region::new() },
            seq: 0,
        };
        let scene = [e(1, Rect::new(10, 10, 20, 20), true), e(2, Rect::new(0, 0, 50, 100), true), e(3, whole, false)];
        let (v, rest) = occlude(&scene, &Region::from_rects(&[whole]));
        assert!(v[0].is_empty(), "tamamen örtülü");
        assert_eq!(v[1].bounds(), Rect::new(0, 0, 50, 100));
        assert_eq!(v[2].bounds(), whole);
        assert_eq!(rest.bounds(), Rect::new(50, 0, 50, 100));
    }
}

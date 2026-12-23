//! Bir karenin çizimi. Çağrılar hemen GL'e gitmez: dörtgenler tek köşe tamponunda toplanır, aynı
//! durumdaki ardışık çizimler birleşir ve hepsi `finish`/`read_pixels` anında gönderilir.

use crate::ctx::Ctx;
use crate::ffi::*;
use crate::shader::MAX_TAPS;
use crate::{Gpu, Target, TexInner, Texture};
use jw_render::{Rect, Region, Transform};
use jw_sys::OwnedFd;
use std::rc::Rc;

/// jw-render ile aynı eşikler (`axis.rs`): sonuçlar iki yolda da aynı görünmeli.
const AREA_RATIO: f64 = 1.25;
const SNAP: f64 = 1.0 / 128.0;

#[repr(C)]
#[derive(Clone, Copy)]
struct Vertex {
    pos: [f32; 2],
    /// Düz renk (RGBA, premultiplied); görüntülerde kullanılmaz.
    color: [u8; 4],
}

struct ImageDraw {
    tex: Rc<TexInner>,
    /// Program sırası: 0 tek örnek, 1 2x2 kutu, 2 döngülü kutu.
    kind: usize,
    filter: i32,
    mat: [f32; 4],
    off: [f32; 2],
    clamp: [f32; 4],
    modulate: [f32; 2],
    step: [f32; 2],
    n: [f32; 2],
}

struct Draw {
    /// `Batch::images` sırası; None düz renk.
    image: Option<usize>,
    blend: bool,
    first: usize,
    count: usize,
}

/// Kareler arasında saklanan (yeniden ayrılmayan) listeler ve köşe tamponu.
pub struct Batch {
    vbo: u32,
    vertices: Vec<Vertex>,
    draws: Vec<Draw>,
    images: Vec<ImageDraw>,
    rest: Vec<Rect>,
    spare: Vec<Rect>,
}

impl Batch {
    pub fn new(ctx: &Ctx) -> Batch {
        let mut vbo = 0;
        unsafe { (ctx.gl.glGenBuffers)(1, &mut vbo) };
        let batch =
            Batch { vbo, vertices: Vec::new(), draws: Vec::new(), images: Vec::new(), rest: Vec::new(), spare: Vec::new() };
        batch.bind(ctx);
        batch
    }

    /// Tek köşe tamponu ve düzeni vardır; `suspend` dışında bağlar değişmez.
    fn bind(&self, ctx: &Ctx) {
        let gl = &ctx.gl;
        let stride = size_of::<Vertex>() as i32;
        unsafe {
            (gl.glBindBuffer)(GL_ARRAY_BUFFER, self.vbo);
            (gl.glEnableVertexAttribArray)(0);
            (gl.glEnableVertexAttribArray)(1);
            (gl.glVertexAttribPointer)(0, 2, GL_FLOAT, 0, stride, std::ptr::null());
            (gl.glVertexAttribPointer)(1, 4, GL_UNSIGNED_BYTE, 1, stride, std::ptr::without_provenance(8));
        }
    }

    /// GL'i yabancı koda bırakmadan önce.
    pub fn suspend(&self, ctx: &Ctx) {
        ctx.unbind_all();
        unsafe {
            (ctx.gl.glDisableVertexAttribArray)(0);
            (ctx.gl.glDisableVertexAttribArray)(1);
            (ctx.gl.glBindBuffer)(GL_ARRAY_BUFFER, 0);
        }
    }

    /// Yabancı koddan sonra: bilinen durumu yeniden kurar.
    pub fn resume(&self, ctx: &Ctx) {
        let gl = &ctx.gl;
        unsafe {
            (gl.glActiveTexture)(GL_TEXTURE0);
            (gl.glDisable)(GL_SCISSOR_TEST);
            (gl.glDisable)(GL_DITHER);
            (gl.glBlendFunc)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
        }
        ctx.unbind_all();
        self.bind(ctx);
    }

    fn clear(&mut self) {
        self.vertices.clear();
        self.draws.clear();
        self.images.clear();
    }

    /// `first`'ten bu yana eklenen köşeleri çizim olarak kaydeder; öncekiyle aynı durumdaysa ona ekler.
    fn commit(&mut self, first: usize, image: Option<usize>, blend: bool) {
        let count = self.vertices.len() - first;
        if count == 0 {
            return;
        }
        match self.draws.last_mut() {
            Some(d) if d.image == image && d.blend == blend => d.count += count,
            _ => self.draws.push(Draw { image, blend, first, count }),
        }
    }
}

pub struct FrameCtx<'a> {
    gpu: &'a mut Gpu,
    target: &'a Target,
    bounds: Rect,
}

impl Drop for FrameCtx<'_> {
    fn drop(&mut self) {
        // Doku başvuruları kareden uzun yaşamasın.
        self.gpu.batch.clear();
    }
}

/// Örtüşen kırpma listesi yarı saydam pikselleri iki kez karıştırırdı.
fn disjoint(clip: &[Rect]) -> std::borrow::Cow<'_, [Rect]> {
    let overlap = clip.iter().enumerate().any(|(i, a)| clip[..i].iter().any(|b| !a.intersect(b).is_empty()));
    if overlap { Region::from_rects(clip).rects().to_vec().into() } else { clip.into() }
}

/// `r - hole` parçaları (en çok 4, ayrık).
fn subtract(r: Rect, hole: Rect, out: &mut Vec<Rect>) {
    let h = r.intersect(&hole);
    if h.is_empty() {
        return out.push(r);
    }
    let parts = [
        Rect::new(r.x, r.y, r.w, h.y - r.y),
        Rect::new(r.x, h.y + h.h, r.w, r.y + r.h - h.y - h.h),
        Rect::new(r.x, h.y, h.x - r.x, h.h),
        Rect::new(h.x + h.w, h.y, r.x + r.w - h.x - h.w, h.h),
    ];
    out.extend(parts.into_iter().filter(|p| !p.is_empty()));
}

/// Tek hedef ekseninin kaynağa eşlemesi: kaynak = `scale` * hedef pikseli + `off`.
struct Axis {
    scale: f64,
    off: f64,
    lo: f64,
    hi: f64,
    /// Kutu filtresi parça sayısı ve genişliği; 1 x 1 bilinear demektir.
    n: f64,
    step: f64,
    exact: bool,
}

impl Axis {
    fn new(start: f64, len: f64, size: i32, dst_at: i32, dst_len: i32, flip: bool) -> Option<Axis> {
        let sane = |v: f64| v.is_finite() && v.abs() <= 1e7;
        if !sane(start) || !sane(len) || len <= 0.0 {
            return None;
        }
        let (mut start, mut len, dst) = (start, len, dst_len as f64);
        let exact = (len - dst).abs() < SNAP && (start - start.round()).abs() < SNAP;
        if exact {
            (start, len) = (start.round(), dst);
        }
        // Kırpılan komşu pikseller sızmasın diye örnekler src'nin değdiği piksellere kenetlenir.
        let lo = start.floor().max(0.0);
        let hi = (start + len).ceil().max(lo + 1.0).min(size as f64);
        if lo >= hi || start + len <= 0.0 {
            return None;
        }
        let ratio = len / dst;
        let n = if ratio > AREA_RATIO { ratio.ceil().min(MAX_TAPS) } else { 1.0 };
        let (scale, origin) = if flip { (-ratio, start + len) } else { (ratio, start) };
        Some(Axis {
            scale,
            off: origin - scale * dst_at as f64,
            lo: lo + 0.5,
            hi: hi - 0.5,
            n,
            step: if ratio > AREA_RATIO { ratio / n } else { 1.0 },
            exact,
        })
    }
}

impl<'a> FrameCtx<'a> {
    pub(crate) fn new(gpu: &'a mut Gpu, target: &'a Target) -> FrameCtx<'a> {
        gpu.batch.clear();
        let bounds = Rect::new(0, 0, target.dmabuf.w, target.dmabuf.h);
        FrameCtx { gpu, target, bounds }
    }

    fn quad(&mut self, r: Rect, color: [u8; 4]) {
        // Hedefin 0. satırı bellekteki ilk satırdır: y çevrilmez.
        let (sx, sy) = (2.0 / self.bounds.w as f32, 2.0 / self.bounds.h as f32);
        let v = |x: i32, y: i32| Vertex { pos: [x as f32 * sx - 1.0, y as f32 * sy - 1.0], color };
        let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w, r.y + r.h);
        self.gpu.batch.vertices.extend([v(x0, y0), v(x1, y0), v(x0, y1), v(x1, y0), v(x1, y1), v(x0, y1)]);
    }

    /// Düz renk; alfa 255 değilse üstüne karıştırır.
    pub fn fill(&mut self, r: Rect, argb_premul: u32, clip: &[Rect]) {
        let r = r.intersect(&self.bounds);
        if argb_premul == 0 || r.is_empty() {
            return;
        }
        let [b, g, red, a] = argb_premul.to_le_bytes();
        let first = self.gpu.batch.vertices.len();
        for c in disjoint(clip).iter() {
            let c = c.intersect(&r);
            if !c.is_empty() {
                self.quad(c, [red, g, b, a]);
            }
        }
        self.gpu.batch.commit(first, None, a != 255);
    }

    /// `outer`'ın iç kenarına `width` kalınlığında çerçeve. `argb` da premultiplied.
    pub fn border(&mut self, outer: Rect, width: i32, argb: u32, clip: &[Rect]) {
        if outer.is_empty() || width <= 0 {
            return;
        }
        let Rect { x, y, w, h } = outer;
        if width >= w - width || width >= h - width {
            return self.fill(outer, argb, clip);
        }
        let (right, bottom) = (x.saturating_add(w - width), y.saturating_add(h - width));
        let (top, inner) = (y.saturating_add(width), h - 2 * width);
        self.fill(Rect::new(x, y, w, width), argb, clip);
        self.fill(Rect::new(x, bottom, w, width), argb, clip);
        self.fill(Rect::new(x, top, width, inner), argb, clip);
        self.fill(Rect::new(right, top, width, inner), argb, clip);
    }

    /// Dokuyu çizer; değişkenler `Canvas::image` ile aynıdır. Geçersiz değerde hiçbir şey çizmez.
    #[allow(clippy::too_many_arguments)]
    pub fn image(
        &mut self,
        tex: &Texture,
        src: (f64, f64, f64, f64),
        dst: Rect,
        tr: Transform,
        alpha: f32,
        opaque: &[Rect],
        clip: &[Rect],
    ) {
        let t = &tex.0;
        let visible = dst.intersect(&self.bounds);
        if visible.is_empty() || alpha.is_nan() || !Rc::ptr_eq(&t.ctx, &self.gpu.ctx) {
            return;
        }
        let m = (alpha.clamp(0.0, 1.0) * 255.0).round();
        if m == 0.0 {
            return;
        }
        // Birim karede sıfır boyutlu bir noktanın dönüşümü, hangi eksenlerin ters olduğunu verir.
        let swap = tr.swaps_axes();
        let o = tr.to_buffer((0.0, 0.0, 0.0, 0.0), (1.0, 1.0));
        let (flip_x, flip_y) = if swap { (o.1 != 0.0, o.0 != 0.0) } else { (o.0 != 0.0, o.1 != 0.0) };
        let (h, v) = ((src.0, src.2, t.w), (src.1, src.3, t.h));
        let (sx, sy) = if swap { (v, h) } else { (h, v) };
        let Some(ax) = Axis::new(sx.0, sx.1, sx.2, dst.x, dst.w, flip_x) else { return };
        let Some(ay) = Axis::new(sy.0, sy.1, sy.2, dst.y, dst.h, flip_y) else { return };

        // `ax` hedefin x'ini, `ay` y'sini izler; kaynak eksenlerine göre dizilir.
        let (u, w) = if swap { (&ay, &ax) } else { (&ax, &ay) };
        let mat = if swap { [0.0, ay.scale, ax.scale, 0.0] } else { [ax.scale, 0.0, 0.0, ay.scale] };
        let pair = |a: f64, b: f64| [a as f32, b as f32];
        let image = ImageDraw {
            tex: t.clone(),
            kind: match u.n.max(w.n) {
                1.0 => 0,
                2.0 if u.n == w.n => 1,
                _ => 2,
            },
            filter: if ax.exact && ay.exact && !t.yuv { GL_NEAREST } else { GL_LINEAR },
            mat: mat.map(|v| v as f32),
            off: pair(u.off, w.off),
            clamp: [u.lo as f32, w.lo as f32, u.hi as f32, w.hi as f32],
            modulate: pair(m as f64 / 255.0, if t.alpha { 0.0 } else { 1.0 }),
            step: pair(u.step, w.step),
            n: pair(u.n, w.n),
        };
        let index = self.gpu.batch.images.len();
        self.gpu.batch.images.push(image);

        let solid = m == 255.0;
        let copy_all = solid && !t.alpha;
        // İstemci devasa bir opak bölge verebilir; fazlası yalnızca karışım yoluna düşer.
        let opaque = if solid && !copy_all { &opaque[..opaque.len().min(64)] } else { &[] };
        let mut rest = std::mem::take(&mut self.gpu.batch.rest);
        let mut spare = std::mem::take(&mut self.gpu.batch.spare);
        rest.clear();
        rest.extend(disjoint(clip).iter().map(|c| c.intersect(&visible)).filter(|c| !c.is_empty()));

        let first = self.gpu.batch.vertices.len();
        if copy_all {
            rest.drain(..).for_each(|r| self.quad(r, [0; 4]));
        }
        for o in opaque {
            spare.clear();
            for r in &rest {
                let hit = r.intersect(o);
                if !hit.is_empty() {
                    self.quad(hit, [0; 4]);
                }
                subtract(*r, *o, &mut spare);
            }
            std::mem::swap(&mut rest, &mut spare);
        }
        self.gpu.batch.commit(first, Some(index), false);
        let first = self.gpu.batch.vertices.len();
        rest.iter().for_each(|r| self.quad(*r, [0; 4]));
        self.gpu.batch.commit(first, Some(index), true);
        self.gpu.batch.rest = rest;
        self.gpu.batch.spare = spare;
    }

    /// Bekleyen çizimleri GL'e verir. Kare sürerken düşürülen başka bir `Gpu`'nun kaynağı geçerli
    /// bağlamı değiştirmiş olabilir; bu yüzden bağlam her seferinde yeniden denetlenir.
    fn flush(&mut self) -> Result<(), String> {
        let Gpu { ctx, programs, batch, .. } = &mut *self.gpu;
        let entered = ctx.enter();
        if entered.is_err() || batch.draws.is_empty() {
            batch.clear();
            return entered;
        }
        let gl = &ctx.gl;
        ctx.bind_framebuffer(self.target.framebuffer);
        // Tek köşe tamponu her gönderimde yenilenir; sürücü eskisini GPU bitirene dek saklar.
        unsafe {
            (gl.glViewport)(0, 0, self.bounds.w, self.bounds.h);
            let bytes = std::mem::size_of_val(&batch.vertices[..]) as isize;
            (gl.glBufferData)(GL_ARRAY_BUFFER, bytes, batch.vertices.as_ptr().cast(), GL_STREAM_DRAW);
        }
        let mut current = None;
        for d in &batch.draws {
            match d.image {
                None => ctx.use_program(programs.fill),
                // Aynı görüntünün opak ve karışan parçaları: program ve değişkenler hazır.
                Some(i) if current == Some(i) => {}
                Some(i) => {
                    let im = &batch.images[i];
                    let t = &im.tex;
                    let Some(set) = &programs.image[(t.target != GL_TEXTURE_2D) as usize] else { continue };
                    let p = set[im.kind];
                    ctx.use_program(p.id);
                    ctx.bind_texture(t.target, t.id);
                    unsafe {
                        if t.filter.replace(im.filter) != im.filter {
                            (gl.glTexParameteri)(t.target, GL_TEXTURE_MIN_FILTER, im.filter);
                            (gl.glTexParameteri)(t.target, GL_TEXTURE_MAG_FILTER, im.filter);
                        }
                        let ([a, b, c, e], [x0, y0, x1, y1]) = (im.mat, im.clamp);
                        (gl.glUniform4f)(p.mat, a, b, c, e);
                        (gl.glUniform2f)(p.off, im.off[0], im.off[1]);
                        (gl.glUniform4f)(p.clamp, x0, y0, x1, y1);
                        (gl.glUniform2f)(p.inv, 1.0 / t.w as f32, 1.0 / t.h as f32);
                        (gl.glUniform2f)(p.modulate, im.modulate[0], im.modulate[1]);
                        if im.kind > 0 {
                            (gl.glUniform2f)(p.step, im.step[0], im.step[1]);
                            (gl.glUniform2f)(p.n, im.n[0], im.n[1]);
                        }
                    }
                }
            }
            current = d.image;
            ctx.set_blend(d.blend);
            unsafe { (gl.glDrawArrays)(GL_TRIANGLES, d.first as i32, d.count as i32) };
        }
        batch.clear();
        Ok(())
    }

    /// O ana dek çizilenleri bekleyip okur: `r.w * r.h * 4` bayt, satırlar üstten alta, B G R X.
    /// Hedefin dışında kalan pikseller sıfırdır. Geçersiz ya da aşırı büyük `r`'de ve GPU hatasında boş döner.
    pub fn read_pixels(&mut self, r: Rect) -> Vec<u8> {
        let ready = self.flush();
        let ctx = &self.gpu.ctx;
        let max = ctx.caps.max_size;
        if ready.is_err() || r.is_empty() || r.w > max || r.h > max {
            return Vec::new();
        }
        let inside = r.intersect(&self.bounds);
        let (row, line) = (r.w as usize * 4, inside.w.max(0) as usize * 4);
        let mut out = vec![0u8; row * r.h as usize];
        if inside.is_empty() {
            return out;
        }
        let mut tmp = Vec::new();
        let whole = inside == r;
        if !whole {
            tmp.resize(line * inside.h as usize, 0);
        }
        let pixels = if whole { &mut out } else { &mut tmp };
        ctx.bind_framebuffer(self.target.framebuffer);
        let mut read = |format| {
            let Rect { x, y, w, h } = inside;
            // Tampon tam w*h*4 bayttır; varsayılan PACK_ALIGNMENT (4) dolgu eklemez.
            unsafe { (ctx.gl.glReadPixels)(x, y, w, h, format, GL_UNSIGNED_BYTE, pixels.as_mut_ptr().cast()) };
            ctx.check("okuma").is_ok()
        };
        if !(ctx.caps.read_bgra && read(GL_BGRA_EXT)) {
            if !read(GL_RGBA) {
                return Vec::new();
            }
            pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
        }
        if !whole {
            let (dx, dy) = ((inside.x - r.x) as usize * 4, (inside.y - r.y) as usize);
            for (y, src) in tmp.chunks_exact(line).enumerate() {
                out[(dy + y) * row + dx..][..line].copy_from_slice(src);
            }
        }
        out
    }

    /// Kareyi GPU'ya gönderir. `Some`: çizim bitince işaretlenen sync_file; `None`: çizim bitti (glFinish).
    pub fn finish(mut self) -> Result<Option<OwnedFd>, String> {
        self.flush()?;
        let ctx = &self.gpu.ctx;
        let fence = ctx.export_fence();
        if fence.is_none() {
            unsafe { (ctx.gl.glFinish)() };
        }
        ctx.check("kare")?;
        Ok(fence)
    }
}

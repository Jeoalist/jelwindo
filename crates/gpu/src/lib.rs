//! jw-gpu: GLES ile bileştirme. Anlamca `jw_render::Canvas` ile aynı işlemler.
//! Ayrıntı: `docs/gpu.md`.

mod ctx;
mod ffi;
mod formats;
mod frame;
mod shader;
#[cfg(test)]
mod tests;

pub use frame::FrameCtx;

use ctx::Ctx;
use ffi::*;
use formats::{MOD_INVALID, MOD_LINEAR};
use jw_render::{Format, Image, Rect};
use jw_sys::{BorrowedFd, Dmabuf, DmabufPlane, OwnedFd, RawFd};
use std::cell::Cell;
use std::os::fd::FromRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub struct Gpu {
    ctx: Rc<Ctx>,
    programs: shader::Programs,
    batch: frame::Batch,
    formats: Vec<(u32, Vec<u64>)>,
    device: u64,
    /// GL'in doğrudan okuyamadığı adımlar için sıkı paketleme alanı.
    pack: Vec<u8>,
}

/// İstemci içeriği: shm kopyası ya da dmabuf. `Drop` ile serbest kalır.
pub struct Texture(Rc<TexInner>);

struct TexInner {
    ctx: Rc<Ctx>,
    id: u32,
    target: u32,
    image: Ptr,
    w: i32,
    h: i32,
    alpha: bool,
    /// Renk örnekleri alt örneklemeli olduğundan birebir çizimde bile doğrusal süzülür.
    yuv: bool,
    shm: Option<Format>,
    filter: Cell<i32>,
}

impl Texture {
    pub fn size(&self) -> (i32, i32) {
        (self.0.w, self.0.h)
    }

    pub fn has_alpha(&self) -> bool {
        self.0.alpha
    }
}

impl TexInner {
    /// Boş doku nesnesi; bağlı bırakılır.
    fn new(ctx: &Rc<Ctx>, target: u32, w: i32, h: i32, alpha: bool) -> TexInner {
        let gl = &ctx.gl;
        let mut id = 0;
        unsafe { (gl.glGenTextures)(1, &mut id) };
        ctx.bind_texture(target, id);
        unsafe {
            (gl.glTexParameteri)(target, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
            (gl.glTexParameteri)(target, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
            (gl.glTexParameteri)(target, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
            (gl.glTexParameteri)(target, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
        }
        TexInner {
            ctx: ctx.clone(),
            id,
            target,
            image: std::ptr::null_mut(),
            w,
            h,
            alpha,
            yuv: false,
            shm: None,
            filter: Cell::new(GL_NEAREST),
        }
    }
}

impl Drop for TexInner {
    fn drop(&mut self) {
        // Bağlam geçerli kılınamıyorsa kaynaklar onunla birlikte gider.
        if self.ctx.make_current().is_ok() {
            self.ctx.delete_texture(self.id);
        }
        if !self.image.is_null() {
            self.ctx.destroy_image(self.image);
        }
    }
}

/// Taranabilir çizim hedefi (GBM tamponu).
pub struct Target {
    ctx: Rc<Ctx>,
    dmabuf: Dmabuf,
    image: Ptr,
    renderbuffer: u32,
    framebuffer: u32,
}

impl Target {
    pub fn dmabuf(&self) -> &Dmabuf {
        &self.dmabuf
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        let gl = &self.ctx.gl;
        if self.ctx.make_current().is_ok() {
            if self.ctx.framebuffer.get() == self.framebuffer {
                self.ctx.framebuffer.set(0);
            }
            unsafe {
                (gl.glDeleteFramebuffers)(1, &self.framebuffer);
                (gl.glDeleteRenderbuffers)(1, &self.renderbuffer);
            }
        }
        if !self.image.is_null() {
            self.ctx.destroy_image(self.image);
        }
    }
}

/// GBM tamponu; dmabuf olarak dışa aktarılınca bellek fd'lerle yaşar.
struct Bo<'a>(&'a GbmFns, Ptr);

impl Drop for Bo<'_> {
    fn drop(&mut self) {
        unsafe { (self.0.gbm_bo_destroy)(self.1) }
    }
}

impl Gpu {
    /// Önce `render_node`, olmazsa `drm_fd` (kopyalanır, sahipliği alınmaz) ile açar.
    /// Sürücü eksikse ya da yazılım çizicisiyse `Err`: çağıran `jw-render`'a düşer.
    pub fn open(drm_fd: Option<RawFd>, render_node: Option<&Path>) -> Result<Gpu, String> {
        Self::open_es(drm_fd, render_node, 3)
    }

    fn open_es(drm_fd: Option<RawFd>, render_node: Option<&Path>, es: i32) -> Result<Gpu, String> {
        let mut errors = Vec::new();
        if let Some(path) = render_node {
            let r = std::fs::File::options().read(true).write(true).open(path).map_err(|e| e.to_string());
            match r.and_then(|f| Self::with_fd(f.into(), es)) {
                Ok(gpu) => return Ok(gpu),
                Err(e) => errors.push(format!("{}: {e}", path.display())),
            }
        }
        if let Some(fd) = drm_fd.filter(|fd| *fd >= 0) {
            // fd çağrı süresince çağıranındır; yalnızca kopyalanır.
            let r = unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned().map_err(|e| e.to_string());
            match r.and_then(|fd| Self::with_fd(fd, es)) {
                Ok(gpu) => return Ok(gpu),
                Err(e) => errors.push(format!("DRM fd: {e}")),
            }
        }
        Err(if errors.is_empty() { "DRM aygıtı verilmedi".into() } else { errors.join("; ") })
    }

    fn with_fd(fd: OwnedFd, es: i32) -> Result<Gpu, String> {
        let probe = std::fs::File::from(fd.try_clone().map_err(|e| e.to_string())?);
        let rdev = probe.metadata().map_err(|e| e.to_string())?.rdev();
        let device = render_node_of(rdev).and_then(|p| jw_sys::dev_id(&p).ok()).unwrap_or(rdev);
        let ctx = Rc::new(Ctx::open(fd, es)?);
        let programs = shader::Programs::new(&ctx)?;
        let batch = frame::Batch::new(&ctx);
        ctx.check("açılış")?;
        let formats = ctx.formats.iter().map(|f| (f.fourcc, f.mods.iter().map(|m| m.0).collect())).collect();
        Ok(Gpu { ctx, programs, batch, formats, device, pack: Vec::new() })
    }

    /// Render düğümünün `dev_t` değeri (yoksa açılan düğümünki).
    pub fn device_id(&self) -> u64 {
        self.device
    }

    /// Örneklenebilen biçimler. `DRM_FORMAT_MOD_INVALID` girdisi örtük yerleşim demektir.
    pub fn texture_formats(&self) -> &[(u32, Vec<u64>)] {
        &self.formats
    }

    /// Günlük için: sürücü adı ve etkin özellikler.
    pub fn describe(&self) -> String {
        let c = &self.ctx.caps;
        let yes = |b, s| if b { s } else { "" };
        format!(
            "{} (GLES{}{}{}{}{})",
            c.renderer,
            if c.es3 { 3 } else { 2 },
            yes(c.modifiers, ", modifier"),
            yes(c.fence, ", fence"),
            yes(c.robust, ", reset bildirimi"),
            yes(c.high_priority, ", yüksek öncelik"),
        )
    }

    /// GPU sıfırlandı mı. Bir kez `true` olunca öyle kalır; `Gpu` ve kaynakları yeniden kurulmalıdır.
    pub fn is_lost(&self) -> bool {
        self.ctx.poll_reset()
    }

    /// Taranabilir hedef. `formats`: ekran düzleminin kabul ettikleri; boşsa kısıt yok.
    ///
    /// Sıra: ortak modifier'lar, LINEAR, (listede INVALID varsa) örtük; önce XRGB8888. Hiçbiri olmazsa son
    /// çare örtük yerleşimdir ve `dmabuf().modifier == DRM_FORMAT_MOD_INVALID` döner. İçerik başta tanımsızdır.
    pub fn create_target(&mut self, w: i32, h: i32, formats: &[(u32, Vec<u64>)]) -> Result<Target, String> {
        self.ctx.enter()?;
        if w <= 0 || h <= 0 || w > self.ctx.caps.max_size || h > self.ctx.caps.max_size {
            return Err(format!("hedef boyutu geçersiz: {w}x{h}"));
        }
        let mut last = String::from("ortak biçim yok");
        for last_resort in [false, true] {
            for fourcc in formats::TARGET_FORMATS {
                let Some(driver) = self.ctx.formats.iter().find(|f| f.fourcc == fourcc) else { continue };
                let wanted: Vec<u64> =
                    formats.iter().filter(|f| f.0 == fourcc).flat_map(|f| f.1.iter().copied()).collect();
                if !formats.is_empty() && !formats.iter().any(|f| f.0 == fourcc) {
                    continue;
                }
                let any = wanted.is_empty();
                let allowed = |m: u64| any || wanted.contains(&m);
                let mut attempts: Vec<Vec<u64>> = Vec::new();
                if last_resort {
                    attempts.push(vec![MOD_INVALID]);
                } else {
                    // Yalnızca external örneklenebilenlere çizilemez.
                    let common: Vec<u64> = driver
                        .mods
                        .iter()
                        .filter(|m| !m.1 && m.0 != MOD_INVALID && allowed(m.0))
                        .map(|m| m.0)
                        .collect();
                    if !common.is_empty() {
                        attempts.push(common);
                    }
                    if allowed(MOD_LINEAR) {
                        attempts.push(vec![MOD_LINEAR]);
                    }
                    if allowed(MOD_INVALID) {
                        attempts.push(vec![MOD_INVALID]);
                    }
                }
                for mods in attempts {
                    match self.try_target(w, h, fourcc, &mods, &wanted) {
                        Ok(t) => return Ok(t),
                        Err(e) => last = e,
                    }
                }
            }
        }
        Err(format!("hedef oluşturulamadı: {last}"))
    }

    fn try_target(&self, w: i32, h: i32, fourcc: u32, mods: &[u64], wanted: &[u64]) -> Result<Target, String> {
        let dmabuf = self.allocate(w as u32, h as u32, fourcc, mods, wanted)?;
        let ctx = &self.ctx;
        let gl = &ctx.gl;
        let bind = gl.glEGLImageTargetRenderbufferStorageOES.ok_or("EGLImage işlevi yok")?;
        let image = ctx.create_image(&dmabuf, false)?;
        // Buradan sonra her hata yolunda temizliği Target'ın Drop'u yapar.
        let mut t = Target { ctx: ctx.clone(), dmabuf, image, renderbuffer: 0, framebuffer: 0 };
        let status = unsafe {
            (gl.glGenRenderbuffers)(1, &mut t.renderbuffer);
            (gl.glBindRenderbuffer)(GL_RENDERBUFFER, t.renderbuffer);
            bind(GL_RENDERBUFFER, image);
            (gl.glGenFramebuffers)(1, &mut t.framebuffer);
            ctx.bind_framebuffer(t.framebuffer);
            (gl.glFramebufferRenderbuffer)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_RENDERBUFFER, t.renderbuffer);
            (gl.glCheckFramebufferStatus)(GL_FRAMEBUFFER)
        };
        ctx.check("hedef")?;
        if status != GL_FRAMEBUFFER_COMPLETE {
            return Err(format!("{} çizim hedefi olamıyor: {status:#x}", formats::name(fourcc)));
        }
        Ok(t)
    }

    fn allocate(&self, w: u32, h: u32, fourcc: u32, mods: &[u64], wanted: &[u64]) -> Result<Dmabuf, String> {
        let (gbm, dev) = self.ctx.gbm();
        let flags = GBM_BO_USE_SCANOUT | GBM_BO_USE_RENDERING;
        let implicit = mods == [MOD_INVALID];
        let ptr = unsafe {
            if implicit {
                (gbm.gbm_bo_create)(dev, w, h, fourcc, flags)
            } else {
                let (list, n) = (mods.as_ptr(), mods.len() as u32);
                let mut p = match gbm.gbm_bo_create_with_modifiers2 {
                    Some(f) => f(dev, w, h, fourcc, list, n, flags),
                    None => (gbm.gbm_bo_create_with_modifiers)(dev, w, h, fourcc, list, n),
                };
                if p.is_null() && mods == [MOD_LINEAR] {
                    p = (gbm.gbm_bo_create)(dev, w, h, fourcc, flags | GBM_BO_USE_LINEAR);
                }
                p
            }
        };
        if ptr.is_null() {
            return Err(format!("GBM {} {w}x{h} ayıramadı", formats::name(fourcc)));
        }
        let bo = Bo(gbm, ptr);
        let mut modifier = unsafe { (gbm.gbm_bo_get_modifier)(bo.1) };
        if implicit && !wanted.contains(&modifier) {
            // Ekran bu modifier'ı duyurmadı: çekirdek yerleşimi tamponun kendisinden öğrensin.
            modifier = MOD_INVALID;
        }
        let count = unsafe { (gbm.gbm_bo_get_plane_count)(bo.1) };
        if !(1..=4).contains(&count) {
            return Err("GBM düzlem sayısı geçersiz".into());
        }
        let mut planes = Vec::with_capacity(count as usize);
        for i in 0..count {
            let fd = unsafe { (gbm.gbm_bo_get_fd_for_plane)(bo.1, i) };
            if fd < 0 {
                return Err("GBM tamponu dışa aktarılamadı".into());
            }
            planes.push(DmabufPlane {
                fd: unsafe { OwnedFd::from_raw_fd(fd) },
                offset: unsafe { (gbm.gbm_bo_get_offset)(bo.1, i) },
                stride: unsafe { (gbm.gbm_bo_get_stride_for_plane)(bo.1, i) },
            });
        }
        Ok(Dmabuf { w: w as i32, h: h as i32, fourcc, modifier, planes })
    }

    /// İstemci dmabuf'ını kopyasız doku yapar. Geçersiz ya da bu GPU'nun okuyamadığı tampon `Err` verir.
    pub fn import_dmabuf(&mut self, buf: &Dmabuf) -> Result<Texture, String> {
        self.ctx.enter()?;
        let ctx = &self.ctx;
        let unsupported =
            || format!("desteklenmeyen dmabuf: {} mod {:#x}", formats::name(buf.fourcc), buf.modifier);
        let info = formats::info(buf.fourcc).ok_or_else(unsupported)?;
        let driver = ctx.formats.iter().find(|f| f.fourcc == buf.fourcc).ok_or_else(unsupported)?;
        let external = driver.mods.iter().find(|m| m.0 == buf.modifier).ok_or_else(unsupported)?.1;
        formats::validate(buf, info, ctx.caps.max_size)?;
        let (gbm, dev) = ctx.gbm();
        if buf.modifier != MOD_INVALID
            && let Some(f) = gbm.gbm_device_get_format_modifier_plane_count
        {
            let n = unsafe { f(dev, buf.fourcc, buf.modifier) };
            if n > 0 && n as usize != buf.planes.len() {
                return Err(format!("dmabuf {} düzlemli, {n} bekleniyordu", buf.planes.len()));
            }
        }
        let bind = ctx.gl.glEGLImageTargetTexture2DOES.ok_or("EGLImage işlevi yok")?;
        let image = ctx.create_image(buf, info.yuv)?;
        let target = if external { GL_TEXTURE_EXTERNAL_OES } else { GL_TEXTURE_2D };
        let mut tex = TexInner::new(ctx, target, buf.w, buf.h, info.alpha);
        tex.image = image;
        tex.yuv = info.yuv;
        unsafe { bind(target, image) };
        ctx.check("dmabuf dokusu")?;
        Ok(Texture(Rc::new(tex)))
    }

    /// wl_shm içeriğini dokuya kopyalar. Boyut ve biçim aynıysa yalnızca `damage` (tampon pikseli) yüklenir;
    /// değilse doku yeniden kurulur ve tümü yüklenir. Hata durumunda `tex` eski hâlinde kalabilir.
    pub fn upload(&mut self, tex: &mut Option<Texture>, img: &Image, damage: &[Rect]) -> Result<(), String> {
        self.ctx.enter()?;
        let ctx = self.ctx.clone();
        let gl = &ctx.gl;
        if img.w <= 0 || img.h <= 0 || img.w > ctx.caps.max_size || img.h > ctx.caps.max_size {
            return Err(format!("shm boyutu geçersiz: {}x{}", img.w, img.h));
        }
        let row = img.w as usize * 4;
        // Son satırın dolgusu olmayabilir.
        let need = img.stride.checked_mul(img.h as usize - 1).and_then(|n| n.checked_add(row));
        if img.stride < row || need.is_none_or(|n| n > img.data.len()) {
            return Err(format!("shm verisi kısa: adım {}, {} bayt", img.stride, img.data.len()));
        }
        let ten_bit = !matches!(
            img.format,
            Format::Argb8888 | Format::Xrgb8888 | Format::Abgr8888 | Format::Xbgr8888
        );
        if ten_bit && !ctx.caps.es3 {
            return Err("10 bit shm GLES3 ister".into());
        }
        let bgr = matches!(
            img.format,
            Format::Argb8888 | Format::Xrgb8888 | Format::Argb2101010 | Format::Xrgb2101010
        );
        let (internal, format, ty) = match (ten_bit, bgr) {
            (true, _) => (GL_RGB10_A2, GL_RGBA, GL_UNSIGNED_INT_2_10_10_10_REV),
            (false, true) => (GL_BGRA_EXT, GL_BGRA_EXT, GL_UNSIGNED_BYTE),
            (false, false) => (GL_RGBA, GL_RGBA, GL_UNSIGNED_BYTE),
        };

        let full = [Rect::new(0, 0, img.w, img.h)];
        let mut rects = damage;
        let bounds;
        let reuse = tex.as_ref().filter(|t| {
            Rc::ptr_eq(&t.0.ctx, &ctx) && t.0.shm == Some(img.format) && (t.0.w, t.0.h) == (img.w, img.h)
        });
        let fresh = if let Some(t) = reuse {
            ctx.bind_texture(GL_TEXTURE_2D, t.0.id);
            // Çok parçalı hasarda tek büyük kopya daha ucuzdur.
            if damage.len() > 32 {
                bounds = [damage.iter().fold(Rect::default(), |a, r| a.union(&r.intersect(&full[0])))];
                rects = &bounds;
            }
            None
        } else {
            rects = &full;
            let mut t = TexInner::new(&ctx, GL_TEXTURE_2D, img.w, img.h, img.format.has_alpha());
            t.shm = Some(img.format);
            unsafe {
                if ten_bit && bgr {
                    (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_SWIZZLE_R, GL_BLUE);
                    (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_SWIZZLE_B, GL_RED);
                }
                let null = std::ptr::null();
                (gl.glTexImage2D)(GL_TEXTURE_2D, 0, internal as i32, img.w, img.h, 0, format, ty, null);
            }
            Some(Texture(Rc::new(t)))
        };

        for r in rects {
            let r = r.intersect(&full[0]);
            if r.is_empty() {
                continue;
            }
            let mut at = r.y as usize * img.stride + r.x as usize * 4;
            let mut data = img.data;
            let mut stride = img.stride;
            let line = r.w as usize * 4;
            // GL adımı piksel sayısı olarak ister; 4'ün katı değilse satırlar toplanır.
            if stride != line && (!ctx.caps.row_length || !stride.is_multiple_of(4) || stride / 4 > i32::MAX as usize) {
                self.pack.clear();
                for y in 0..r.h as usize {
                    self.pack.extend_from_slice(&img.data[at + y * stride..][..line]);
                }
                (data, stride, at) = (&self.pack, line, 0);
            }
            // GL'in okuyacağı son bayt dilimin içinde (yukarıdaki denetim; yine de burada kesinleşir).
            let bytes = &data[at..][..stride * (r.h as usize - 1) + line];
            let row_length = if stride == line { 0 } else { (stride / 4) as i32 };
            unsafe {
                if row_length != 0 {
                    (gl.glPixelStorei)(GL_UNPACK_ROW_LENGTH, row_length);
                }
                (gl.glTexSubImage2D)(GL_TEXTURE_2D, 0, r.x, r.y, r.w, r.h, format, ty, bytes.as_ptr().cast());
                if row_length != 0 {
                    (gl.glPixelStorei)(GL_UNPACK_ROW_LENGTH, 0);
                }
            }
        }
        ctx.check("shm yükleme")?;
        if fresh.is_some() {
            *tex = fresh;
        }
        Ok(())
    }

    /// `f`'yi bağlam geçerliyken ve GL durumu varsayılana yakınken çağırır; sonra kendi durumunu geri kurar.
    pub fn with_context<T>(&mut self, f: impl FnOnce() -> T) -> Result<T, String> {
        self.ctx.enter()?;
        self.batch.suspend(&self.ctx);
        let r = f();
        // Yabancı kod bağlamı değiştirmiş olabilir.
        self.ctx.make_current()?;
        self.batch.resume(&self.ctx);
        Ok(r)
    }

    /// `f(fbo)` hedefe doğrudan GL ile çizer. Dönen fd `FrameCtx::finish` ile aynı anlamdadır.
    pub fn draw_external(
        &mut self,
        target: &Target,
        f: impl FnOnce(u32) -> Result<(), String>,
    ) -> Result<Option<OwnedFd>, String> {
        if !Rc::ptr_eq(&self.ctx, &target.ctx) {
            return Err("hedef başka bir Gpu'ya ait".into());
        }
        self.with_context(|| f(target.framebuffer))??;
        let fence = self.ctx.export_fence();
        if fence.is_none() {
            unsafe { (self.ctx.gl.glFinish)() };
        }
        self.ctx.check("dış çizim")?;
        Ok(fence)
    }

    /// Hedefe çizime başlar. Hedefin önceki içeriği korunur (hasar tabanlı çizim).
    /// `finish` çağrılmadan düşürülürse bekleyen çizimler atılır.
    pub fn frame<'a>(&'a mut self, target: &'a Target) -> Result<FrameCtx<'a>, String> {
        self.ctx.enter()?;
        if !Rc::ptr_eq(&self.ctx, &target.ctx) {
            return Err("hedef başka bir Gpu'ya ait".into());
        }
        Ok(FrameCtx::new(self, target))
    }
}

/// Bir DRM düğümünün (card ya da render) aygıtına ait render düğümü.
fn render_node_of(rdev: u64) -> Option<PathBuf> {
    let major = ((rdev >> 8) & 0xfff) | ((rdev >> 32) & 0xffff_f000);
    let minor = (rdev & 0xff) | ((rdev >> 12) & 0xffff_ff00);
    std::fs::read_dir(format!("/sys/dev/char/{major}:{minor}/device/drm"))
        .ok()?
        .flatten()
        .map(|e| e.file_name())
        .find(|n| n.to_string_lossy().starts_with("renderD"))
        .map(|n| Path::new("/dev/dri").join(n))
}

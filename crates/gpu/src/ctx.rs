//! GBM aygıtı + EGL ekranı + GL bağlamı. Doku ve hedefler bunu `Rc` ile tutar: `Gpu` önce
//! düşürülse bile bağlam son kaynağa kadar yaşar.

use crate::ffi::*;
use crate::formats::{self, MOD_INVALID};
use jw_sys::{AsRawFd, Dmabuf, OwnedFd};
use std::cell::Cell;
use std::ffi::{CStr, CString};
use std::ptr::null_mut;

/// GL sürücüsünün desteklediği, davranışı değiştiren özellikler.
#[derive(Clone, Debug)]
pub struct Caps {
    pub es3: bool,
    pub row_length: bool,
    pub read_bgra: bool,
    pub external: bool,
    pub modifiers: bool,
    pub fence: bool,
    pub high_priority: bool,
    pub robust: bool,
    pub max_size: i32,
    pub renderer: String,
}

/// Bir biçimin sürücüdeki modifier'ları; `true`: yalnızca GL_TEXTURE_EXTERNAL_OES olarak örneklenebilir.
pub struct DriverFormat {
    pub fourcc: u32,
    pub mods: Vec<(u64, bool)>,
}

struct Device {
    gbm: GbmFns,
    ptr: Ptr,
    _fd: OwnedFd,
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { (self.gbm.gbm_device_destroy)(self.ptr) }
    }
}

struct Display {
    egl: EglFns,
    dpy: Ptr,
    ctx: Ptr,
    // Drop gövdesi bittikten sonra düşer: GBM aygıtı eglTerminate'ten uzun yaşamalı.
    dev: Device,
}

impl Drop for Display {
    fn drop(&mut self) {
        unsafe {
            if !self.ctx.is_null() {
                if (self.egl.eglGetCurrentContext)() == self.ctx {
                    (self.egl.eglMakeCurrent)(self.dpy, null_mut(), null_mut(), null_mut());
                }
                (self.egl.eglDestroyContext)(self.dpy, self.ctx);
            }
            (self.egl.eglTerminate)(self.dpy);
        }
    }
}

pub struct Ctx {
    display: Display,
    ext: EglExt,
    pub gl: GlFns,
    pub caps: Caps,
    pub formats: Vec<DriverFormat>,
    pub lost: Cell<bool>,
    // GL durum önbelleği: gereksiz sürücü çağrılarını eler.
    pub program: Cell<u32>,
    pub framebuffer: Cell<u32>,
    pub blend: Cell<Option<bool>>,
    texture_2d: Cell<u32>,
    texture_ext: Cell<u32>,
}

fn has(list: &str, name: &str) -> bool {
    list.split_ascii_whitespace().any(|e| e == name)
}

/// `s`: sürücünün döndürdüğü, NULL ya da NUL ile biten dizge.
unsafe fn string(s: *const std::ffi::c_char) -> String {
    if s.is_null() { String::new() } else { unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned() }
}

impl Ctx {
    /// `es`: istenen en yüksek GLES ana sürümü.
    pub fn open(fd: OwnedFd, es: i32) -> Result<Ctx, String> {
        let lib = |n: &str| jw_sys::dlopen(n).ok_or_else(|| format!("{n} yüklenemedi"));
        let (libgbm, libegl, libgl) = (lib("libgbm.so.1")?, lib("libEGL.so.1")?, lib("libGLESv2.so.2")?);
        let gbm = GbmFns::load(|n| libgbm.sym(n), |n| libgbm.sym(n))?;
        let egl = EglFns::load(|n| libegl.sym(n), |_| None)?;
        let get_proc = egl.eglGetProcAddress;
        let proc = |n: &str| {
            let n = CString::new(n).ok()?;
            let p = unsafe { get_proc(n.as_ptr()) };
            (!p.is_null()).then_some(p)
        };
        let ext = EglExt::load(|_| None, proc)?;
        let gl = GlFns::load(|n| libgl.sym(n), proc)?;

        // İstemci uzantıları: ekran açılmadan sorulur.
        let client = unsafe { string((egl.eglQueryString)(null_mut(), EGL_EXTENSIONS)) };
        if !has(&client, "EGL_KHR_platform_gbm") && !has(&client, "EGL_MESA_platform_gbm") {
            return Err("EGL, GBM platformunu desteklemiyor".into());
        }
        let get_display = ext.eglGetPlatformDisplayEXT.ok_or("eglGetPlatformDisplayEXT yok")?;

        let ptr = unsafe { (gbm.gbm_create_device)(fd.as_raw_fd()) };
        if ptr.is_null() {
            return Err("gbm_create_device başarısız".into());
        }
        let dev = Device { gbm, ptr, _fd: fd };
        let dpy = unsafe { get_display(EGL_PLATFORM_GBM_KHR, dev.ptr, std::ptr::null()) };
        if dpy.is_null() {
            return Err("EGL ekranı alınamadı".into());
        }
        let mut display = Display { egl, dpy, ctx: null_mut(), dev };
        let egl = &display.egl;
        let (mut major, mut minor) = (0, 0);
        if unsafe { (egl.eglInitialize)(dpy, &mut major, &mut minor) } == 0 {
            return Err(format!("eglInitialize: {:#x}", unsafe { (egl.eglGetError)() }));
        }
        let exts = unsafe { string((egl.eglQueryString)(dpy, EGL_EXTENSIONS)) };
        for need in ["EGL_KHR_surfaceless_context", "EGL_KHR_image_base", "EGL_EXT_image_dma_buf_import"] {
            if !has(&exts, need) {
                return Err(format!("{need} yok"));
            }
        }

        unsafe { (egl.eglBindAPI)(EGL_OPENGL_ES_API) };
        let mut config = null_mut();
        if !has(&exts, "EGL_KHR_no_config_context") && !has(&exts, "EGL_MESA_configless_context") {
            // GBM'de pbuffer yapılandırması olmayabilir: yüzey türü istenmez.
            let want = [EGL_SURFACE_TYPE, 0, EGL_RENDERABLE_TYPE, EGL_OPENGL_ES2_BIT, EGL_NONE];
            let mut n = 0;
            let ok = unsafe { (egl.eglChooseConfig)(dpy, want.as_ptr(), &mut config, 1, &mut n) };
            if ok == 0 || n < 1 {
                return Err("uygun EGL yapılandırması yok".into());
            }
        }

        let can_robust = has(&exts, "EGL_EXT_create_context_robustness");
        let can_prio = has(&exts, "EGL_IMG_context_priority");
        let mut ctx = null_mut();
        let mut robust = false;
        'search: for version in (2..=es).rev() {
            for (r, p) in [(true, true), (true, false), (false, true), (false, false)] {
                if (r && !can_robust) || (p && !can_prio) {
                    continue;
                }
                let mut attribs = vec![EGL_CONTEXT_CLIENT_VERSION, version];
                if r {
                    attribs.extend([
                        EGL_CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY_EXT,
                        EGL_LOSE_CONTEXT_ON_RESET_EXT,
                    ]);
                }
                if p {
                    attribs.extend([EGL_CONTEXT_PRIORITY_LEVEL_IMG, EGL_CONTEXT_PRIORITY_HIGH_IMG]);
                }
                attribs.push(EGL_NONE);
                ctx = unsafe { (egl.eglCreateContext)(dpy, config, null_mut(), attribs.as_ptr()) };
                if !ctx.is_null() {
                    robust = r;
                    break 'search;
                }
            }
        }
        if ctx.is_null() {
            return Err(format!("GLES bağlamı kurulamadı: {:#x}", unsafe { (egl.eglGetError)() }));
        }
        let mut level = 0;
        if can_prio {
            // Çekirdek yetki vermezse sürücü sessizce normal önceliğe düşer; gerçek değer sorulur.
            unsafe { (egl.eglQueryContext)(dpy, ctx, EGL_CONTEXT_PRIORITY_LEVEL_IMG, &mut level) };
        }
        display.ctx = ctx;
        let egl = &display.egl;
        if unsafe { (egl.eglMakeCurrent)(dpy, null_mut(), null_mut(), ctx) } == 0 {
            return Err(format!("eglMakeCurrent: {:#x}", unsafe { (egl.eglGetError)() }));
        }

        let gl_string = |n| unsafe { string((gl.glGetString)(n).cast()) };
        let (version, renderer, gl_ext) = (gl_string(GL_VERSION), gl_string(GL_RENDERER), gl_string(GL_EXTENSIONS));
        let soft = renderer.to_ascii_lowercase();
        if ["llvmpipe", "softpipe", "swrast"].iter().any(|s| soft.contains(s)) {
            return Err(format!("yazılım çizicisi ({renderer}); jw-render daha hızlı"));
        }
        // "OpenGL ES 3.2 Mesa ..."
        let es3 = es >= 3
            && version
                .strip_prefix("OpenGL ES ")
                .and_then(|v| v.split('.').next())
                .and_then(|v| v.parse::<u32>().ok())
                .is_some_and(|v| v >= 3);
        for need in ["GL_OES_EGL_image", "GL_EXT_texture_format_BGRA8888"] {
            if !has(&gl_ext, need) {
                return Err(format!("{need} yok"));
            }
        }
        if ext.eglCreateImageKHR.is_none()
            || ext.eglDestroyImageKHR.is_none()
            || gl.glEGLImageTargetTexture2DOES.is_none()
            || gl.glEGLImageTargetRenderbufferStorageOES.is_none()
        {
            return Err("EGLImage işlevleri yok".into());
        }
        let limit = |n| {
            let mut v = 0;
            unsafe { (gl.glGetIntegerv)(n, &mut v) };
            v
        };
        let caps = Caps {
            es3,
            row_length: es3 || has(&gl_ext, "GL_EXT_unpack_subimage"),
            read_bgra: has(&gl_ext, "GL_EXT_read_format_bgra"),
            external: has(&gl_ext, "GL_OES_EGL_image_external"),
            modifiers: has(&exts, "EGL_EXT_image_dma_buf_import_modifiers")
                && ext.eglQueryDmaBufFormatsEXT.is_some()
                && ext.eglQueryDmaBufModifiersEXT.is_some(),
            fence: has(&exts, "EGL_ANDROID_native_fence_sync")
                && ext.eglCreateSyncKHR.is_some()
                && ext.eglDestroySyncKHR.is_some()
                && ext.eglDupNativeFenceFDANDROID.is_some(),
            high_priority: level == EGL_CONTEXT_PRIORITY_HIGH_IMG,
            robust,
            max_size: limit(GL_MAX_TEXTURE_SIZE).min(limit(GL_MAX_RENDERBUFFER_SIZE)),
            renderer,
        };
        unsafe {
            (gl.glDisable)(GL_DITHER);
            (gl.glBlendFunc)(GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
        }
        let formats = query_formats(&caps, &ext, dpy);
        Ok(Ctx {
            display,
            ext,
            gl,
            caps,
            formats,
            lost: Cell::new(false),
            program: Cell::new(0),
            framebuffer: Cell::new(0),
            blend: Cell::new(None),
            texture_2d: Cell::new(0),
            texture_ext: Cell::new(0),
        })
    }

    /// Önbelleklenen bağları gerçekten sıfırlar; yabancı kod temiz bir durum görür.
    pub fn unbind_all(&self) {
        let gl = &self.gl;
        unsafe {
            (gl.glUseProgram)(0);
            (gl.glBindFramebuffer)(GL_FRAMEBUFFER, 0);
            (gl.glBindTexture)(GL_TEXTURE_2D, 0);
            if self.caps.external {
                (gl.glBindTexture)(GL_TEXTURE_EXTERNAL_OES, 0);
            }
            (gl.glDisable)(GL_BLEND);
        }
        self.program.set(0);
        self.framebuffer.set(0);
        self.texture_2d.set(0);
        self.texture_ext.set(0);
        self.blend.set(None);
    }

    pub fn gbm(&self) -> (&GbmFns, Ptr) {
        (&self.display.dev.gbm, self.display.dev.ptr)
    }

    /// Her GL işleminden önce: aynı süreçte birden çok `Gpu` olabilir.
    pub fn make_current(&self) -> Result<(), String> {
        let d = &self.display;
        unsafe {
            if (d.egl.eglGetCurrentContext)() == d.ctx
                || (d.egl.eglMakeCurrent)(d.dpy, null_mut(), null_mut(), d.ctx) != 0
            {
                return Ok(());
            }
            const EGL_CONTEXT_LOST: i32 = 0x300E;
            let e = (d.egl.eglGetError)();
            if e == EGL_CONTEXT_LOST {
                self.lost.set(true);
            }
            Err(format!("eglMakeCurrent: {e:#x}"))
        }
    }

    /// Bağlamı geçerli kılar; kayıpsa hata.
    pub fn enter(&self) -> Result<(), String> {
        if self.lost.get() {
            return Err("GPU bağlamı kayıp".into());
        }
        self.make_current()
    }

    /// Birikmiş GL hatası. Bağlam kaybı kalıcı olarak işaretlenir.
    pub fn check(&self, what: &str) -> Result<(), String> {
        let mut first = GL_NO_ERROR;
        // Kayıp bağlam sonsuza dek hata döndürebilir.
        for _ in 0..16 {
            let e = unsafe { (self.gl.glGetError)() };
            if e == GL_NO_ERROR {
                break;
            }
            if e == GL_CONTEXT_LOST {
                self.lost.set(true);
            }
            if first == GL_NO_ERROR {
                first = e;
            }
        }
        if first == GL_NO_ERROR { Ok(()) } else { Err(format!("{what}: GL hatası {first:#x}")) }
    }

    pub fn poll_reset(&self) -> bool {
        if self.lost.get() {
            return true;
        }
        if self.make_current().is_err() {
            // Bağlam geçerli kılınamıyorsa çizim de yapılamaz.
            self.lost.set(true);
            return true;
        }
        if self.caps.robust
            && let Some(f) = self.gl.glGetGraphicsResetStatusKHR.or(self.gl.glGetGraphicsResetStatusEXT)
            && unsafe { f() } != GL_NO_ERROR
        {
            self.lost.set(true);
        }
        self.lost.get()
    }

    pub fn bind_texture(&self, target: u32, id: u32) {
        let slot = if target == GL_TEXTURE_2D { &self.texture_2d } else { &self.texture_ext };
        if slot.replace(id) != id {
            unsafe { (self.gl.glBindTexture)(target, id) };
        }
    }

    pub fn delete_texture(&self, id: u32) {
        // Silinen adın bağı GL'de 0'a döner ve ad yeniden kullanılabilir.
        for slot in [&self.texture_2d, &self.texture_ext] {
            if slot.get() == id {
                slot.set(0);
            }
        }
        unsafe { (self.gl.glDeleteTextures)(1, &id) };
    }

    pub fn bind_framebuffer(&self, id: u32) {
        if self.framebuffer.replace(id) != id {
            unsafe { (self.gl.glBindFramebuffer)(GL_FRAMEBUFFER, id) };
        }
    }

    pub fn use_program(&self, id: u32) {
        if self.program.replace(id) != id {
            unsafe { (self.gl.glUseProgram)(id) };
        }
    }

    pub fn set_blend(&self, on: bool) {
        if self.blend.replace(Some(on)) != Some(on) {
            unsafe { if on { (self.gl.glEnable)(GL_BLEND) } else { (self.gl.glDisable)(GL_BLEND) } };
        }
    }

    /// Dmabuf'tan EGLImage. Çağıran boyutları denetlemiş olmalı (`formats::validate`).
    pub fn create_image(&self, buf: &Dmabuf, yuv: bool) -> Result<Ptr, String> {
        let mut a = vec![EGL_WIDTH, buf.w, EGL_HEIGHT, buf.h, EGL_LINUX_DRM_FOURCC_EXT, buf.fourcc as i32];
        let explicit = self.caps.modifiers && buf.modifier != MOD_INVALID;
        for (p, key) in buf.planes.iter().zip(EGL_DMA_BUF_PLANE) {
            a.extend([key[0], p.fd.as_raw_fd(), key[1], p.offset as i32, key[2], p.stride as i32]);
            if explicit {
                a.extend([key[3], buf.modifier as u32 as i32, key[4], (buf.modifier >> 32) as u32 as i32]);
            }
        }
        if yuv {
            // İstemci renk uzayını bildirmiyor; yaygın kabul: HD ve üstü BT.709, altı BT.601.
            let space = if buf.h >= 720 { EGL_ITU_REC709_EXT } else { EGL_ITU_REC601_EXT };
            a.extend([EGL_YUV_COLOR_SPACE_HINT_EXT, space, EGL_SAMPLE_RANGE_HINT_EXT, EGL_YUV_NARROW_RANGE_EXT]);
        }
        a.push(EGL_NONE);
        let create = self.ext.eglCreateImageKHR.ok_or("eglCreateImageKHR yok")?;
        let d = &self.display;
        let img = unsafe { create(d.dpy, null_mut(), EGL_LINUX_DMA_BUF_EXT, null_mut(), a.as_ptr()) };
        if img.is_null() {
            let e = unsafe { (d.egl.eglGetError)() };
            return Err(format!(
                "dmabuf içe aktarılamadı ({} {}x{} mod {:#x}): EGL {e:#x}",
                formats::name(buf.fourcc),
                buf.w,
                buf.h,
                buf.modifier
            ));
        }
        Ok(img)
    }

    pub fn destroy_image(&self, img: Ptr) {
        if let Some(f) = self.ext.eglDestroyImageKHR {
            unsafe { f(self.display.dpy, img) };
        }
    }

    /// O ana dek verilen GL komutlarının bitişini bildiren sync_file; desteklenmiyorsa `None`.
    pub fn export_fence(&self) -> Option<OwnedFd> {
        if !self.caps.fence {
            return None;
        }
        let dpy = self.display.dpy;
        unsafe {
            let sync = self.ext.eglCreateSyncKHR?(dpy, EGL_SYNC_NATIVE_FENCE_ANDROID, [EGL_NONE].as_ptr());
            if sync.is_null() {
                return None;
            }
            // fd ancak komutlar çekirdeğe gönderilince oluşur.
            (self.gl.glFlush)();
            let fd = self.ext.eglDupNativeFenceFDANDROID?(dpy, sync);
            self.ext.eglDestroySyncKHR?(dpy, sync);
            (fd >= 0).then(|| std::os::fd::FromRawFd::from_raw_fd(fd))
        }
    }
}

fn query_formats(caps: &Caps, ext: &EglExt, dpy: Ptr) -> Vec<DriverFormat> {
    let implicit = || {
        [formats::ARGB8888, formats::XRGB8888]
            .map(|fourcc| DriverFormat { fourcc, mods: vec![(MOD_INVALID, false)] })
            .into()
    };
    let (true, Some(q_fmt), Some(q_mod)) =
        (caps.modifiers, ext.eglQueryDmaBufFormatsEXT, ext.eglQueryDmaBufModifiersEXT)
    else {
        return implicit();
    };
    let mut n = 0;
    let mut list = Vec::new();
    unsafe {
        if q_fmt(dpy, 0, null_mut(), &mut n) == 0 || n <= 0 {
            return implicit();
        }
        list.resize(n as usize, 0i32);
        if q_fmt(dpy, n, list.as_mut_ptr(), &mut n) == 0 {
            return implicit();
        }
        list.truncate(n.max(0) as usize);
    }
    let mut out: Vec<DriverFormat> = Vec::new();
    for info in formats::KNOWN {
        if !list.contains(&(info.fourcc as i32)) || (info.yuv && !caps.external) {
            continue;
        }
        let f = info.fourcc as i32;
        let mut n = 0;
        let mut mods = Vec::new();
        unsafe {
            if q_mod(dpy, f, 0, null_mut(), null_mut(), &mut n) != 0 && n > 0 {
                let mut m = vec![0u64; n as usize];
                let mut e = vec![0u32; n as usize];
                if q_mod(dpy, f, n, m.as_mut_ptr(), e.as_mut_ptr(), &mut n) != 0 {
                    mods = m.into_iter().zip(e.into_iter().map(|e| e != 0)).take(n.max(0) as usize).collect();
                }
            }
        }
        // YUV'u örnekleyicide dönüştürmek yalnızca external dokuda tanımlıdır.
        mods.iter_mut().for_each(|m| m.1 |= info.yuv);
        mods.retain(|m| caps.external || !m.1);
        // Modifier bilmeyen istemciler için örtük yerleşim.
        if !mods.iter().any(|m| m.0 == MOD_INVALID) {
            mods.push((MOD_INVALID, info.yuv));
        }
        out.push(DriverFormat { fourcc: info.fourcc, mods });
    }
    if out.is_empty() { implicit() } else { out }
}

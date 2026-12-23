//! libmpv: elle yazılmış bildirimler (/usr/include/mpv/{client,render,render_gl}.h) ve ince bir sarmalayıcı.
//! Kitaplık link edilmez, `dlopen` ile yüklenir.

use crate::conf::Fit;
use jw_gpu::{Gpu, Target};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;

type Ptr = *mut c_void;

macro_rules! api {
    ($(fn $f:ident($($a:ty),*) $(-> $r:ty)?;)*) => {
        pub struct Api {
            $($f: unsafe extern "C" fn($($a),*) $(-> $r)?,)*
            egl_proc: Option<Ptr>,
        }
        impl Api {
            pub fn load() -> Result<Api, String> {
                let lib = jw_sys::dlopen("libmpv.so.2")
                    .ok_or("libmpv.so.2 yüklenemedi. jelpaper görüntüleri mpv ile çözer; Arch'ta: pacman -S mpv")?;
                let egl_proc = jw_sys::dlopen("libEGL.so.1").and_then(|l| l.sym("eglGetProcAddress"));
                let api = Api {
                    $($f: match lib.sym(stringify!($f)) {
                        // İmzalar başlık dosyalarıyla aynıdır; işaretçi NULL değildir.
                        Some(p) => unsafe { std::mem::transmute::<Ptr, unsafe extern "C" fn($($a),*) $(-> $r)?>(p) },
                        None => return Err(concat!("libmpv'de sembol yok: ", stringify!($f)).into()),
                    },)*
                    egl_proc,
                };
                let v = unsafe { (api.mpv_client_api_version)() };
                if v >> 16 != 2 {
                    return Err(format!("libmpv API sürümü desteklenmiyor: {}.{}", v >> 16, v & 0xffff));
                }
                Ok(api)
            }
        }
    };
}

api! {
    fn mpv_client_api_version() -> std::ffi::c_ulong;
    fn mpv_error_string(c_int) -> *const c_char;
    fn mpv_free(Ptr);
    fn mpv_create() -> Ptr;
    fn mpv_initialize(Ptr) -> c_int;
    fn mpv_terminate_destroy(Ptr);
    fn mpv_set_option_string(Ptr, *const c_char, *const c_char) -> c_int;
    fn mpv_set_property_async(Ptr, u64, *const c_char, c_int, *const c_void) -> c_int;
    fn mpv_get_property_string(Ptr, *const c_char) -> *mut c_char;
    fn mpv_command_async(Ptr, u64, *const *const c_char) -> c_int;
    fn mpv_wait_event(Ptr, f64) -> *const Event;
    fn mpv_set_wakeup_callback(Ptr, Option<unsafe extern "C" fn(Ptr)>, Ptr);
    fn mpv_render_context_create(*mut Ptr, Ptr, *const Param) -> c_int;
    fn mpv_render_context_set_update_callback(Ptr, Option<unsafe extern "C" fn(Ptr)>, Ptr);
    fn mpv_render_context_update(Ptr) -> u64;
    fn mpv_render_context_get_info(Ptr, Param) -> c_int;
    fn mpv_render_context_render(Ptr, *const Param) -> c_int;
    fn mpv_render_context_free(Ptr);
}

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    userdata: u64,
    data: *const c_void,
}

#[repr(C)]
struct EndFile {
    reason: c_int,
    error: c_int,
}

#[repr(C)]
struct Param {
    kind: c_int,
    data: *const c_void,
}

fn param<T>(kind: c_int, v: &T) -> Param {
    Param { kind, data: (v as *const T).cast() }
}

const END: Param = Param { kind: 0, data: std::ptr::null() };
const API_TYPE: c_int = 1;
const OPENGL_INIT: c_int = 2;
const OPENGL_FBO: c_int = 3;
const NEXT_FRAME_INFO: c_int = 11;
const BLOCK_FOR_TARGET_TIME: c_int = 12;
const SKIP_RENDERING: c_int = 13;
const DRM_DISPLAY_V2: c_int = 16;
const SW_SIZE: c_int = 17;
const SW_FORMAT: c_int = 18;
const SW_STRIDE: c_int = 19;
const SW_POINTER: c_int = 20;

const EV_NONE: c_int = 0;
const EV_SHUTDOWN: c_int = 1;
const EV_COMMAND_REPLY: c_int = 5;
const EV_END_FILE: c_int = 7;
const EV_FILE_LOADED: c_int = 8;
const END_ERROR: c_int = 4;
const END_REDIRECT: c_int = 5;
const FORMAT_FLAG: c_int = 3;
const UPDATE_FRAME: u64 = 1;
const FRAME_PRESENT: u64 = 1;
const FRAME_REDRAW: u64 = 2;

#[repr(C)]
struct GlInit {
    get_proc: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr,
    ctx: Ptr,
}

#[repr(C)]
struct GlFbo {
    fbo: c_int,
    w: c_int,
    h: c_int,
    internal_format: c_int,
}

#[repr(C)]
struct DrmParams {
    fd: c_int,
    crtc: c_int,
    connector: c_int,
    atomic: *mut Ptr,
    render_fd: c_int,
}

#[repr(C)]
#[derive(Default)]
struct FrameInfo {
    flags: u64,
    target_time: i64,
}

/// `ctx`, `eglGetProcAddress`'in kendisidir; böylece mpv onu istediği zaman çağırabilir.
unsafe extern "C" fn get_proc(ctx: Ptr, name: *const c_char) -> Ptr {
    let f = unsafe { std::mem::transmute::<Ptr, unsafe extern "C" fn(*const c_char) -> Ptr>(ctx) };
    unsafe { f(name) }
}

/// mpv'nin herhangi bir iş parçacığından gelir: yalnızca boruya bir bayt yazar.
unsafe extern "C" fn wake(d: Ptr) {
    use std::io::Write;
    use std::os::fd::FromRawFd;
    let mut f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(d as usize as RawFd) });
    // Boru doluysa ana döngü zaten uyanacaktır.
    let _ = f.write(&[1]);
}

pub struct Options<'a> {
    pub fit: Fit,
    pub background: u32,
    pub hwdec: &'a str,
    /// ör. "10%"; önizleme karesi için.
    pub start: Option<&'a str>,
    /// Boru yazma ucu; `Player`'dan uzun yaşamalıdır.
    pub wake_fd: RawFd,
}

pub enum Ev {
    Loaded,
    Failed(String),
}

pub struct Player {
    api: &'static Api,
    h: Ptr,
    rc: Ptr,
    gl: bool,
    /// vaapi için; `rc`'den uzun yaşar.
    _render: Option<OwnedFd>,
}

impl Player {
    /// `gpu` varsa OpenGL, yoksa yazılım çizicisi.
    pub fn open(
        api: &'static Api,
        path: &Path,
        o: &Options,
        gpu: Option<(&mut Gpu, Option<OwnedFd>)>,
    ) -> Result<Player, String> {
        let h = unsafe { (api.mpv_create)() };
        if h.is_null() {
            return Err("mpv_create başarısız".into());
        }
        let (gpu, render) = gpu.map_or((None, None), |(g, r)| (Some(g), r));
        let mut p = Player { api, h, rc: null_mut(), gl: gpu.is_some(), _render: render };
        let done = p.setup(path, o, gpu);
        if let Err(e) = done {
            // Hata yolunda çizim bağlamı kurulmamıştır.
            p.destroy();
            return Err(e);
        }
        Ok(p)
    }

    fn setup(&mut self, path: &Path, o: &Options, gpu: Option<&mut Gpu>) -> Result<(), String> {
        let bg = format!("#{:06x}", o.background & 0xff_ffff);
        let must = [("vo", "libmpv"), ("config", "no"), ("idle", "yes"), ("loop-file", "inf"), ("image-display-duration", "inf")];
        for (k, v) in must {
            self.check(k, self.option(k, v))?;
        }
        let debug = std::env::var_os("JELPAPER_MPV_LOG").is_some();
        // Sürüme göre bulunmayabilen seçenekler; hata önemsizdir.
        for (k, v) in [
            ("terminal", if debug { "yes" } else { "no" }),
            ("msg-level", if debug { "all=v" } else { "all=no" }),
            ("ytdl", "no"),
            ("load-scripts", "no"),
            ("load-auto-profiles", "no"),
            ("load-stats-overlay", "no"),
            ("load-console", "no"),
            ("load-commands", "no"),
            ("load-select", "no"),
            ("load-positioning", "no"),
            ("load-context-menu", "no"),
            ("osc", "no"),
            ("osd-level", "0"),
            ("input-default-bindings", "no"),
            ("access-references", "no"),
            ("audio", "no"),
            ("aid", "no"),
            ("sid", "no"),
            ("sub-auto", "no"),
            ("audio-file-auto", "no"),
            ("cover-art-auto", "no"),
            ("audio-display", "no"),
            ("save-position-on-quit", "no"),
            ("resume-playback", "no"),
            ("gpu-shader-cache", "no"),
            ("icc-cache", "no"),
            ("cache", "no"),
            ("demuxer-max-bytes", "16MiB"),
            ("demuxer-max-back-bytes", "0"),
            ("vd-lavc-threads", "4"),
            ("video-timing-offset", "0"),
            // Duvar kağıdı bir saate bağlı değil: geciken kare atlanmaz, gösterilir.
            ("framedrop", "no"),
            // "auto" bütün arayüzleri dener; bu da uyuyan harici kartı uyandırır.
            ("gpu-hwdec-interop", if o.hwdec.starts_with("vaapi") { "vaapi" } else { "auto" }),
            ("hwdec", if gpu.is_some() { o.hwdec } else { "no" }),
            ("background", "color"),
            ("background-color", &bg),
            ("border-background", "color"),
        ] {
            self.option(k, v);
        }
        match o.fit {
            Fit::Cover => self.option("panscan", "1.0"),
            Fit::Fill => self.option("keepaspect", "no"),
            // Yazılım yolunda kenarları daemon bırakır.
            Fit::Contain if !self.gl => self.option("keepaspect", "no"),
            Fit::Contain | Fit::Tile => 0,
        };
        if let Some(s) = o.start {
            self.option("start", s);
        }
        let r = unsafe { (self.api.mpv_initialize)(self.h) };
        self.check("mpv_initialize", r)?;

        let mut rc = null_mut();
        let r = match gpu {
            Some(gpu) => {
                let ctx = self.api.egl_proc.ok_or("eglGetProcAddress yok")?;
                let init = GlInit { get_proc, ctx };
                let fd = self._render.as_ref().map_or(-1, |f| f.as_raw_fd());
                let drm = DrmParams { fd: -1, crtc: 0, connector: 0, atomic: null_mut(), render_fd: fd };
                let api_type = Param { kind: API_TYPE, data: c"opengl".as_ptr().cast() };
                let mut params = vec![api_type, param(OPENGL_INIT, &init)];
                if fd >= 0 {
                    params.push(param(DRM_DISPLAY_V2, &drm));
                }
                params.push(END);
                gpu.with_context(|| unsafe { (self.api.mpv_render_context_create)(&mut rc, self.h, params.as_ptr()) })?
            }
            None => {
                let params = [Param { kind: API_TYPE, data: c"sw".as_ptr().cast() }, END];
                unsafe { (self.api.mpv_render_context_create)(&mut rc, self.h, params.as_ptr()) }
            }
        };
        self.check("mpv çizim bağlamı", r)?;
        self.rc = rc;
        let d = o.wake_fd as usize as Ptr;
        let file = CString::new(path.as_os_str().as_bytes()).map_err(|_| "yol geçersiz")?;
        let cmd = [c"loadfile".as_ptr(), file.as_ptr(), std::ptr::null()];
        let r = unsafe {
            (self.api.mpv_render_context_set_update_callback)(self.rc, Some(wake), d);
            (self.api.mpv_set_wakeup_callback)(self.h, Some(wake), d);
            (self.api.mpv_command_async)(self.h, 1, cmd.as_ptr())
        };
        if r < 0 {
            // Bağlam kuruldu ama GL'i burada bırakamayız; olay kuyruğu yeni açıldığından pratikte olmaz.
            eprintln!("jelpaper: loadfile gönderilemedi: {}", self.error(r));
        }
        Ok(())
    }

    fn option(&self, k: &str, v: &str) -> c_int {
        let (Ok(k), Ok(v)) = (CString::new(k), CString::new(v)) else { return -4 };
        unsafe { (self.api.mpv_set_option_string)(self.h, k.as_ptr(), v.as_ptr()) }
    }

    fn error(&self, code: c_int) -> String {
        unsafe { CStr::from_ptr((self.api.mpv_error_string)(code)) }.to_string_lossy().into_owned()
    }

    fn check(&self, what: &str, code: c_int) -> Result<(), String> {
        if code < 0 { Err(format!("{what}: {}", self.error(code))) } else { Ok(()) }
    }

    pub fn events(&mut self) -> Vec<Ev> {
        let mut out = Vec::new();
        loop {
            // Dönen işaretçi bir sonraki çağrıya dek geçerlidir.
            let ev = unsafe { &*(self.api.mpv_wait_event)(self.h, 0.0) };
            match ev.id {
                EV_NONE => return out,
                EV_SHUTDOWN => {
                    out.push(Ev::Failed("mpv kapandı".into()));
                    return out;
                }
                EV_COMMAND_REPLY if ev.error < 0 => out.push(Ev::Failed(self.error(ev.error))),
                EV_FILE_LOADED => out.push(Ev::Loaded),
                EV_END_FILE if !ev.data.is_null() => {
                    let e = unsafe { &*ev.data.cast::<EndFile>() };
                    match e.reason {
                        END_ERROR => out.push(Ev::Failed(self.error(e.error))),
                        END_REDIRECT => out.push(Ev::Failed("oynatma listeleri desteklenmiyor".into())),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    pub fn set_pause(&self, on: bool) {
        let v = on as c_int;
        unsafe { (self.api.mpv_set_property_async)(self.h, 0, c"pause".as_ptr(), FORMAT_FLAG, (&raw const v).cast()) };
    }

    pub fn property(&self, name: &CStr) -> Option<String> {
        unsafe {
            let p = (self.api.mpv_get_property_string)(self.h, name.as_ptr());
            if p.is_null() {
                return None;
            }
            let s = CStr::from_ptr(p).to_string_lossy().into_owned();
            (self.api.mpv_free)(p.cast());
            Some(s)
        }
    }

    pub fn is_image(&self) -> bool {
        self.property(c"current-tracks/video/image").as_deref() == Some("yes")
    }

    /// Görüntünün en/boy oranı uygulanmış boyutu.
    pub fn size(&self) -> Option<(i32, i32)> {
        let get = |n| self.property(n)?.parse::<i32>().ok().filter(|v| (1..=16384).contains(v));
        Some((get(c"dwidth")?, get(c"dheight")?))
    }

    /// Çizilecek yeni bir kare var mı. mpv'nin içeriksiz yeniden çizim istekleri sayılmaz.
    pub fn new_frame(&mut self) -> bool {
        unsafe {
            if (self.api.mpv_render_context_update)(self.rc) & UPDATE_FRAME == 0 {
                return false;
            }
            let mut info = FrameInfo::default();
            (self.api.mpv_render_context_get_info)(self.rc, Param { kind: NEXT_FRAME_INFO, data: (&raw mut info).cast() });
            info.flags & FRAME_PRESENT != 0 && info.flags & FRAME_REDRAW == 0
        }
    }

    fn render(&self, params: &[Param]) -> Result<(), String> {
        let r = unsafe { (self.api.mpv_render_context_render)(self.rc, params.as_ptr()) };
        self.check("mpv çizimi", r)
    }

    /// Dönen fd: GPU'nun bitiş işareti. Tampon ancak ondan sonra gösterilmelidir (her sürücü örtük eşitleme yapmaz).
    pub fn draw_gl(&mut self, gpu: &mut Gpu, target: &Target) -> Result<Option<OwnedFd>, String> {
        let (w, h) = (target.dmabuf().w, target.dmabuf().h);
        gpu.draw_external(target, |fbo| {
            let fbo = GlFbo { fbo: fbo as c_int, w, h, internal_format: 0 };
            self.render(&[param(OPENGL_FBO, &fbo), param(BLOCK_FOR_TARGET_TIME, &0i32), END])
        })
    }

    /// `pixels`: XRGB8888, en az `stride * h` bayt.
    pub fn draw_sw(&mut self, pixels: &mut [u8], stride: usize, w: i32, h: i32) -> Result<(), String> {
        if w <= 0 || h <= 0 || stride < w as usize * 4 || pixels.len() < stride * h as usize {
            return Err("tampon boyutu geçersiz".into());
        }
        let size = [w, h];
        self.render(&[
            param(SW_SIZE, &size),
            Param { kind: SW_FORMAT, data: c"bgr0".as_ptr().cast() },
            param(SW_STRIDE, &stride),
            Param { kind: SW_POINTER, data: pixels.as_mut_ptr().cast() },
            param(BLOCK_FOR_TARGET_TIME, &0i32),
            END,
        ])
    }

    /// Sıradaki kareyi çizmeden geçer (fps sınırı).
    pub fn skip(&mut self, gpu: Option<&mut Gpu>) {
        let fbo = GlFbo { fbo: 0, w: 16, h: 16, internal_format: 0 };
        let (size, stride) = ([16i32, 16], 64usize);
        let mut px = [0u8; 1024];
        let common = |mut v: Vec<Param>| {
            v.extend([param(BLOCK_FOR_TARGET_TIME, &0i32), param(SKIP_RENDERING, &1i32), END]);
            v
        };
        let _ = match gpu {
            Some(g) => g.with_context(|| self.render(&common(vec![param(OPENGL_FBO, &fbo)]))),
            None => Ok(self.render(&common(vec![
                param(SW_SIZE, &size),
                Param { kind: SW_FORMAT, data: c"bgr0".as_ptr().cast() },
                param(SW_STRIDE, &stride),
                Param { kind: SW_POINTER, data: px.as_mut_ptr().cast() },
            ]))),
        };
    }

    /// GL kaynakları bağlam geçerliyken bırakılmalıdır; bu yüzden `Drop` değil.
    pub fn close(mut self, gpu: Option<&mut Gpu>) {
        let (api, rc) = (self.api, std::mem::replace(&mut self.rc, null_mut()));
        if !rc.is_null() {
            unsafe { (api.mpv_render_context_set_update_callback)(rc, None, null_mut()) };
            let free = || unsafe { (api.mpv_render_context_free)(rc) };
            let freed = match gpu.filter(|_| self.gl) {
                Some(g) => g.with_context(free).is_ok(),
                // GL kaynakları bağlamsız bırakılamaz.
                None if self.gl => false,
                None => {
                    free();
                    true
                }
            };
            if !freed {
                // GPU kayıp: bağlamı bırakmak güvenli değil, sızdırmak güvenli.
                std::mem::forget(self);
                return;
            }
        }
        self.destroy();
    }

    fn destroy(&mut self) {
        unsafe {
            (self.api.mpv_set_wakeup_callback)(self.h, None, null_mut());
            (self.api.mpv_terminate_destroy)(self.h);
        }
        // Çözülmüş kareler onlarca MB'tır; glibc bunları kendiliğinden geri vermeyebilir.
        if let Some(trim) = jw_sys::dlopen("libc.so.6").and_then(|l| l.sym("malloc_trim")) {
            unsafe { std::mem::transmute::<Ptr, unsafe extern "C" fn(usize) -> c_int>(trim)(0) };
        }
    }
}

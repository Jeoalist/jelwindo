//! Sürücü kitaplıklarının elle yazılmış bildirimleri. İmza ve sabitler /usr/include içindeki
//! EGL/egl.h, EGL/eglext.h, GLES2/gl2.h, GLES2/gl2ext.h, GLES3/gl3.h ve gbm.h ile karşılaştırıldı.
//!
//! Hiçbir şey link edilmez: her tablo `dlopen` ile dolar, eksik zorunlu sembol `Err` olur.

use std::ffi::{c_char, c_void};

pub type Ptr = *mut c_void;

/// Fonksiyon işaretçisi tablosu üretir. `?` ile işaretlenenler isteğe bağlıdır.
macro_rules! table {
    ($name:ident { $(fn $f:ident($($a:ty),*) $(-> $r:ty)?;)* } optional { $(fn $of:ident($($oa:ty),*) $(-> $or:ty)?;)* }) => {
        #[allow(non_snake_case)]
        pub struct $name {
            $(pub $f: unsafe extern "C" fn($($a),*) $(-> $r)?,)*
            $(pub $of: Option<unsafe extern "C" fn($($oa),*) $(-> $or)?>,)*
        }
        impl $name {
            /// `get`: zorunlu semboller; `ext`: isteğe bağlı olanlar.
            #[allow(unused_variables)] // Tabloda iki türden biri boş olabilir.
            pub fn load(
                get: impl Fn(&str) -> Option<Ptr>,
                ext: impl Fn(&str) -> Option<Ptr>,
            ) -> Result<$name, String> {
                Ok($name {
                    $($f: match get(stringify!($f)) {
                        // İmzalar başlık dosyalarıyla aynıdır; işaretçi NULL değildir.
                        Some(p) => unsafe { std::mem::transmute::<Ptr, unsafe extern "C" fn($($a),*) $(-> $r)?>(p) },
                        None => return Err(concat!("sembol yok: ", stringify!($f)).into()),
                    },)*
                    $($of: ext(stringify!($of)).map(|p| unsafe {
                        std::mem::transmute::<Ptr, unsafe extern "C" fn($($oa),*) $(-> $or)?>(p)
                    }),)*
                })
            }
        }
    };
}

table!(GbmFns {
    fn gbm_create_device(i32) -> Ptr;
    fn gbm_device_destroy(Ptr);
    fn gbm_bo_create(Ptr, u32, u32, u32, u32) -> Ptr;
    fn gbm_bo_destroy(Ptr);
    fn gbm_bo_get_offset(Ptr, i32) -> u32;
    fn gbm_bo_get_stride_for_plane(Ptr, i32) -> u32;
    fn gbm_bo_get_modifier(Ptr) -> u64;
    fn gbm_bo_get_plane_count(Ptr) -> i32;
    fn gbm_bo_get_fd_for_plane(Ptr, i32) -> i32;
    fn gbm_bo_create_with_modifiers(Ptr, u32, u32, u32, *const u64, u32) -> Ptr;
} optional {
    fn gbm_bo_create_with_modifiers2(Ptr, u32, u32, u32, *const u64, u32, u32) -> Ptr;
    fn gbm_device_get_format_modifier_plane_count(Ptr, u32, u64) -> i32;
});

pub const GBM_BO_USE_SCANOUT: u32 = 1 << 0;
pub const GBM_BO_USE_RENDERING: u32 = 1 << 2;
pub const GBM_BO_USE_LINEAR: u32 = 1 << 4;

table!(EglFns {
    fn eglGetProcAddress(*const c_char) -> Ptr;
    fn eglQueryString(Ptr, i32) -> *const c_char;
    fn eglGetError() -> i32;
    fn eglInitialize(Ptr, *mut i32, *mut i32) -> u32;
    fn eglTerminate(Ptr) -> u32;
    fn eglBindAPI(u32) -> u32;
    fn eglChooseConfig(Ptr, *const i32, *mut Ptr, i32, *mut i32) -> u32;
    fn eglCreateContext(Ptr, Ptr, Ptr, *const i32) -> Ptr;
    fn eglDestroyContext(Ptr, Ptr) -> u32;
    fn eglMakeCurrent(Ptr, Ptr, Ptr, Ptr) -> u32;
    fn eglGetCurrentContext() -> Ptr;
    fn eglQueryContext(Ptr, Ptr, i32, *mut i32) -> u32;
} optional {
});

// Uzantılar: varlıkları uzantı dizgesinden denetlenir (eglGetProcAddress bilinmeyene de sap döndürebilir).
table!(EglExt {
} optional {
    fn eglGetPlatformDisplayEXT(u32, Ptr, *const i32) -> Ptr;
    fn eglCreateImageKHR(Ptr, Ptr, u32, Ptr, *const i32) -> Ptr;
    fn eglDestroyImageKHR(Ptr, Ptr) -> u32;
    fn eglQueryDmaBufFormatsEXT(Ptr, i32, *mut i32, *mut i32) -> u32;
    fn eglQueryDmaBufModifiersEXT(Ptr, i32, i32, *mut u64, *mut u32, *mut i32) -> u32;
    fn eglCreateSyncKHR(Ptr, u32, *const i32) -> Ptr;
    fn eglDestroySyncKHR(Ptr, Ptr) -> u32;
    fn eglDupNativeFenceFDANDROID(Ptr, Ptr) -> i32;
});

pub const EGL_NONE: i32 = 0x3038;
pub const EGL_EXTENSIONS: i32 = 0x3055;
pub const EGL_WIDTH: i32 = 0x3057;
pub const EGL_HEIGHT: i32 = 0x3056;
pub const EGL_SURFACE_TYPE: i32 = 0x3033;
pub const EGL_RENDERABLE_TYPE: i32 = 0x3040;
pub const EGL_OPENGL_ES2_BIT: i32 = 0x0004;
pub const EGL_CONTEXT_CLIENT_VERSION: i32 = 0x3098;
pub const EGL_OPENGL_ES_API: u32 = 0x30A0;
pub const EGL_PLATFORM_GBM_KHR: u32 = 0x31D7;
pub const EGL_CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY_EXT: i32 = 0x3138;
pub const EGL_LOSE_CONTEXT_ON_RESET_EXT: i32 = 0x31BF;
pub const EGL_CONTEXT_PRIORITY_LEVEL_IMG: i32 = 0x3100;
pub const EGL_CONTEXT_PRIORITY_HIGH_IMG: i32 = 0x3101;
pub const EGL_LINUX_DMA_BUF_EXT: u32 = 0x3270;
pub const EGL_LINUX_DRM_FOURCC_EXT: i32 = 0x3271;
/// Düzlem başına fd, offset, pitch, modifier_lo, modifier_hi.
pub const EGL_DMA_BUF_PLANE: [[i32; 5]; 4] = [
    [0x3272, 0x3273, 0x3274, 0x3443, 0x3444],
    [0x3275, 0x3276, 0x3277, 0x3445, 0x3446],
    [0x3278, 0x3279, 0x327A, 0x3447, 0x3448],
    [0x3440, 0x3441, 0x3442, 0x3449, 0x344A],
];
pub const EGL_YUV_COLOR_SPACE_HINT_EXT: i32 = 0x327B;
pub const EGL_SAMPLE_RANGE_HINT_EXT: i32 = 0x327C;
pub const EGL_ITU_REC601_EXT: i32 = 0x327F;
pub const EGL_ITU_REC709_EXT: i32 = 0x3280;
pub const EGL_YUV_NARROW_RANGE_EXT: i32 = 0x3283;
pub const EGL_SYNC_NATIVE_FENCE_ANDROID: u32 = 0x3144;

table!(GlFns {
    fn glGetString(u32) -> *const u8;
    fn glGetError() -> u32;
    fn glGetIntegerv(u32, *mut i32);
    fn glEnable(u32);
    fn glDisable(u32);
    fn glBlendFunc(u32, u32);
    fn glViewport(i32, i32, i32, i32);
    fn glFlush();
    fn glFinish();
    fn glPixelStorei(u32, i32);
    fn glReadPixels(i32, i32, i32, i32, u32, u32, Ptr);
    fn glGenTextures(i32, *mut u32);
    fn glDeleteTextures(i32, *const u32);
    fn glBindTexture(u32, u32);
    fn glTexParameteri(u32, u32, i32);
    fn glTexImage2D(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    fn glTexSubImage2D(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
    fn glGenBuffers(i32, *mut u32);
    fn glBindBuffer(u32, u32);
    fn glBufferData(u32, isize, *const c_void, u32);
    fn glEnableVertexAttribArray(u32);
    fn glDisableVertexAttribArray(u32);
    fn glActiveTexture(u32);
    fn glVertexAttribPointer(u32, i32, u32, u8, i32, *const c_void);
    fn glDrawArrays(u32, i32, i32);
    fn glGenFramebuffers(i32, *mut u32);
    fn glDeleteFramebuffers(i32, *const u32);
    fn glBindFramebuffer(u32, u32);
    fn glFramebufferRenderbuffer(u32, u32, u32, u32);
    fn glCheckFramebufferStatus(u32) -> u32;
    fn glGenRenderbuffers(i32, *mut u32);
    fn glDeleteRenderbuffers(i32, *const u32);
    fn glBindRenderbuffer(u32, u32);
    fn glCreateShader(u32) -> u32;
    fn glShaderSource(u32, i32, *const *const c_char, *const i32);
    fn glCompileShader(u32);
    fn glGetShaderiv(u32, u32, *mut i32);
    fn glGetShaderInfoLog(u32, i32, *mut i32, *mut c_char);
    fn glDeleteShader(u32);
    fn glCreateProgram() -> u32;
    fn glAttachShader(u32, u32);
    fn glBindAttribLocation(u32, u32, *const c_char);
    fn glLinkProgram(u32);
    fn glGetProgramiv(u32, u32, *mut i32);
    fn glGetProgramInfoLog(u32, i32, *mut i32, *mut c_char);
    fn glUseProgram(u32);
    fn glGetUniformLocation(u32, *const c_char) -> i32;
    fn glUniform2f(i32, f32, f32);
    fn glUniform4f(i32, f32, f32, f32, f32);
} optional {
    fn glEGLImageTargetTexture2DOES(u32, Ptr);
    fn glEGLImageTargetRenderbufferStorageOES(u32, Ptr);
    fn glGetGraphicsResetStatusKHR() -> u32;
    fn glGetGraphicsResetStatusEXT() -> u32;
});

pub const GL_NO_ERROR: u32 = 0;
pub const GL_CONTEXT_LOST: u32 = 0x0507;
pub const GL_VERSION: u32 = 0x1F02;
pub const GL_RENDERER: u32 = 0x1F01;
pub const GL_EXTENSIONS: u32 = 0x1F03;
pub const GL_MAX_TEXTURE_SIZE: u32 = 0x0D33;
pub const GL_MAX_RENDERBUFFER_SIZE: u32 = 0x84E8;
pub const GL_BLEND: u32 = 0x0BE2;
pub const GL_SCISSOR_TEST: u32 = 0x0C11;
pub const GL_TEXTURE0: u32 = 0x84C0;
pub const GL_DITHER: u32 = 0x0BD0;
pub const GL_ONE: u32 = 1;
pub const GL_ONE_MINUS_SRC_ALPHA: u32 = 0x0303;
pub const GL_UNPACK_ROW_LENGTH: u32 = 0x0CF2;
pub const GL_RGBA: u32 = 0x1908;
pub const GL_BGRA_EXT: u32 = 0x80E1;
pub const GL_RGB10_A2: u32 = 0x8059;
pub const GL_UNSIGNED_BYTE: u32 = 0x1401;
pub const GL_UNSIGNED_INT_2_10_10_10_REV: u32 = 0x8368;
pub const GL_FLOAT: u32 = 0x1406;
pub const GL_TEXTURE_2D: u32 = 0x0DE1;
pub const GL_TEXTURE_EXTERNAL_OES: u32 = 0x8D65;
pub const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
pub const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
pub const GL_TEXTURE_WRAP_S: u32 = 0x2802;
pub const GL_TEXTURE_WRAP_T: u32 = 0x2803;
pub const GL_TEXTURE_SWIZZLE_R: u32 = 0x8E42;
pub const GL_TEXTURE_SWIZZLE_B: u32 = 0x8E44;
pub const GL_RED: i32 = 0x1903;
pub const GL_BLUE: i32 = 0x1905;
pub const GL_NEAREST: i32 = 0x2600;
pub const GL_LINEAR: i32 = 0x2601;
pub const GL_CLAMP_TO_EDGE: i32 = 0x812F;
pub const GL_ARRAY_BUFFER: u32 = 0x8892;
pub const GL_STREAM_DRAW: u32 = 0x88E0;
pub const GL_TRIANGLES: u32 = 0x0004;
pub const GL_FRAMEBUFFER: u32 = 0x8D40;
pub const GL_RENDERBUFFER: u32 = 0x8D41;
pub const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
pub const GL_FRAMEBUFFER_COMPLETE: u32 = 0x8CD5;
pub const GL_VERTEX_SHADER: u32 = 0x8B31;
pub const GL_FRAGMENT_SHADER: u32 = 0x8B30;
pub const GL_COMPILE_STATUS: u32 = 0x8B81;
pub const GL_LINK_STATUS: u32 = 0x8B82;

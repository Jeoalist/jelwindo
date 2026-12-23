//! Gölgelendiriciler (GLSL ES 1.00: aynı kaynak GLES2 ve GLES3'te çalışır).

use crate::ctx::Ctx;
use crate::ffi::*;
use std::ffi::{CStr, CString};

const VERTEX: &str = "
attribute vec2 a_pos;
attribute vec4 a_col;
varying vec4 v_col;
void main() { v_col = a_col; gl_Position = vec4(a_pos, 0.0, 1.0); }
";

// Koşulsuz highp: GL_FRAGMENT_PRECISION_HIGH'a bakılmaz, çünkü NVIDIA highp desteklediği hâlde GLSL ES
// 1.00'de bu makroyu tanımlamıyor; mediump'a (16 bit) düşen konum hesabı büyük koordinatlarda kayıyordu.
// highp'siz bir GPU'da derleme hata verir ve CPU çizimine düşülür.
const PRECISION: &str = "precision highp float;\n";

const FILL: &str = "
varying vec4 v_col;
void main() { gl_FragColor = v_col; }
";

// Kaynak konumu köşelerden değil gl_FragCoord'dan hesaplanır: bir pikselin rengi yalnızca kendi
// konumuna bağlıdır, hangi kırpma dikdörtgeniyle çizildiğine değil. Ek yeri (dikiş) oluşamaz.
//
// TAPS 1: tek örnek (birebir ya da bilinear). TAPS 2 / 16: kutu (alan) filtresi. Kutu, eksen başına
// genişliği u_step <= 1 piksel olan u_n parçaya bölünür; böyle bir parça en çok iki kaynak piksele
// değer ve ortalaması tek bir bilinear okumayla tam olarak bulunur. 2 -> 1.5 için 2x2 okuma yeter.
const IMAGE: &str = "
uniform SAMPLER u_tex;
uniform vec4 u_mat;    // satır satır 2x2: hedef pikseli -> kaynak pikseli
uniform vec2 u_off;
uniform vec4 u_clamp;  // kaynak pikseli cinsinden en küçük, en büyük örnek merkezi
uniform vec2 u_inv;    // 1 / doku boyutu
uniform vec2 u_mod;    // x: alfa çarpanı, y: 1 ise dokunun alfası yok sayılır
#if TAPS > 1
uniform vec2 u_step;
uniform vec2 u_n;
#endif

vec4 tap(vec2 p) { return texture2D(u_tex, clamp(p, u_clamp.xy, u_clamp.zw) * u_inv); }

#if TAPS > 1
vec4 box(vec2 start, vec2 i) {
    vec2 end = start + (i + 1.0) * u_step;
    vec2 f = floor(end);
    return tap(f - 0.5 + min((end - f) / u_step, 1.0));
}
#endif

void main() {
    vec2 c = vec2(dot(u_mat.xy, gl_FragCoord.xy), dot(u_mat.zw, gl_FragCoord.xy)) + u_off;
#if TAPS == 1
    vec4 s = tap(c);
#else
    vec2 a = c - 0.5 * u_n * u_step;
    vec4 s = vec4(0.0);
#if TAPS == 2
    s = 0.25 * (box(a, vec2(0.0)) + box(a, vec2(1.0, 0.0)) + box(a, vec2(0.0, 1.0)) + box(a, vec2(1.0)));
#else
    for (int y = 0; y < TAPS; y++) {
        if (float(y) >= u_n.y) break;
        for (int x = 0; x < TAPS; x++) {
            if (float(x) >= u_n.x) break;
            s += box(a, vec2(float(x), float(y)));
        }
    }
    s /= u_n.x * u_n.y;
#endif
#endif
    gl_FragColor = vec4(s.rgb, max(s.a, u_mod.y)) * u_mod.x;
}
";

/// Eksen başına en çok parça; daha büyük küçültmede kutu seyrek örneklenir.
pub const MAX_TAPS: f64 = 16.0;

#[derive(Clone, Copy)]
pub struct ImageProgram {
    pub id: u32,
    pub mat: i32,
    pub off: i32,
    pub clamp: i32,
    pub inv: i32,
    pub modulate: i32,
    pub step: i32,
    pub n: i32,
}

pub struct Programs {
    pub fill: u32,
    /// [2D, external] x [1, 2x2, döngü]
    pub image: [Option<[ImageProgram; 3]>; 2],
}

impl Programs {
    pub fn new(ctx: &Ctx) -> Result<Programs, String> {
        let set = |external: bool| -> Result<[ImageProgram; 3], String> {
            Ok([image(ctx, external, 1)?, image(ctx, external, 2)?, image(ctx, external, MAX_TAPS as i32)?])
        };
        Ok(Programs {
            fill: link(ctx, &format!("{PRECISION}{FILL}"))?,
            image: [Some(set(false)?), if ctx.caps.external { Some(set(true)?) } else { None }],
        })
    }
}

fn image(ctx: &Ctx, external: bool, taps: i32) -> Result<ImageProgram, String> {
    let (ext, sampler) = if external {
        ("#extension GL_OES_EGL_image_external : require\n", "samplerExternalOES")
    } else {
        ("", "sampler2D")
    };
    let id = link(ctx, &format!("{ext}#define TAPS {taps}\n#define SAMPLER {sampler}\n{PRECISION}{IMAGE}"))?;
    let loc = |n: &CStr| unsafe { (ctx.gl.glGetUniformLocation)(id, n.as_ptr()) };
    // u_tex varsayılan olarak 0. birimi gösterir; yalnızca o kullanılır.
    Ok(ImageProgram {
        id,
        mat: loc(c"u_mat"),
        off: loc(c"u_off"),
        clamp: loc(c"u_clamp"),
        inv: loc(c"u_inv"),
        modulate: loc(c"u_mod"),
        step: loc(c"u_step"),
        n: loc(c"u_n"),
    })
}

fn compile(gl: &GlFns, kind: u32, src: &str) -> Result<u32, String> {
    let src = CString::new(src).map_err(|e| e.to_string())?;
    unsafe {
        let id = (gl.glCreateShader)(kind);
        (gl.glShaderSource)(id, 1, &src.as_ptr(), std::ptr::null());
        (gl.glCompileShader)(id);
        let mut ok = 0;
        (gl.glGetShaderiv)(id, GL_COMPILE_STATUS, &mut ok);
        if ok == 0 {
            let log = info_log(|n, len, p| (gl.glGetShaderInfoLog)(id, n, len, p));
            (gl.glDeleteShader)(id);
            return Err(format!("gölgelendirici derlenemedi: {log}"));
        }
        Ok(id)
    }
}

fn info_log(get: impl Fn(i32, *mut i32, *mut std::ffi::c_char)) -> String {
    let mut buf = [0u8; 1024];
    let mut len = 0;
    get(buf.len() as i32, &mut len, buf.as_mut_ptr().cast());
    String::from_utf8_lossy(&buf[..(len.max(0) as usize).min(buf.len())]).trim().to_string()
}

fn link(ctx: &Ctx, fragment: &str) -> Result<u32, String> {
    let gl = &ctx.gl;
    let vs = compile(gl, GL_VERTEX_SHADER, VERTEX)?;
    let fs = compile(gl, GL_FRAGMENT_SHADER, fragment);
    unsafe {
        let fs = match fs {
            Ok(fs) => fs,
            Err(e) => {
                (gl.glDeleteShader)(vs);
                return Err(e);
            }
        };
        let id = (gl.glCreateProgram)();
        (gl.glAttachShader)(id, vs);
        (gl.glAttachShader)(id, fs);
        (gl.glBindAttribLocation)(id, 0, c"a_pos".as_ptr());
        (gl.glBindAttribLocation)(id, 1, c"a_col".as_ptr());
        (gl.glLinkProgram)(id);
        // Programa bağlı kaldıkları sürece yaşarlar.
        (gl.glDeleteShader)(vs);
        (gl.glDeleteShader)(fs);
        let mut ok = 0;
        (gl.glGetProgramiv)(id, GL_LINK_STATUS, &mut ok);
        if ok == 0 {
            return Err(format!(
                "program bağlanamadı: {}",
                info_log(|n, len, p| (gl.glGetProgramInfoLog)(id, n, len, p))
            ));
        }
        Ok(id)
    }
}

//! DRM biçim tablosu ve istemci dmabuf'larının sürücüye verilmeden önceki denetimi.

use jw_sys::Dmabuf;
use std::io::{Seek, SeekFrom};

pub const MOD_LINEAR: u64 = 0;
/// "Örtük" modifier: yerleşimi sürücü tamponun kendisinden öğrenir.
pub const MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;

pub const fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*s)
}

pub const XRGB8888: u32 = fourcc(b"XR24");
pub const ARGB8888: u32 = fourcc(b"AR24");
#[cfg(test)]
pub const NV12: u32 = fourcc(b"NV12");

/// Hedef olarak denenen biçimler, tercih sırasıyla.
pub const TARGET_FORMATS: [u32; 8] = [
    XRGB8888,
    fourcc(b"XB24"),
    ARGB8888,
    fourcc(b"AB24"),
    fourcc(b"XR30"),
    fourcc(b"XB30"),
    fourcc(b"AR30"),
    fourcc(b"AB30"),
];

pub struct Info {
    pub fourcc: u32,
    pub alpha: bool,
    pub yuv: bool,
    /// Düzlem başına (yatay alt örnekleme, düşey alt örnekleme, örnek başına bayt).
    pub planes: &'static [(i32, i32, u32)],
}

const fn rgb(name: &[u8; 4], alpha: bool, planes: &'static [(i32, i32, u32)]) -> Info {
    Info { fourcc: fourcc(name), alpha, yuv: false, planes }
}
const fn yuv(name: &[u8; 4], planes: &'static [(i32, i32, u32)]) -> Info {
    Info { fourcc: fourcc(name), alpha: false, yuv: true, planes }
}

const P2: &[(i32, i32, u32)] = &[(1, 1, 2)];
const P4: &[(i32, i32, u32)] = &[(1, 1, 4)];
const P8: &[(i32, i32, u32)] = &[(1, 1, 8)];
const PACKED: &[(i32, i32, u32)] = &[(2, 1, 4)];
const NV: &[(i32, i32, u32)] = &[(1, 1, 1), (2, 2, 2)];
const NV16: &[(i32, i32, u32)] = &[(1, 1, 1), (2, 1, 2)];
const P01X: &[(i32, i32, u32)] = &[(1, 1, 2), (2, 2, 4)];
const I420: &[(i32, i32, u32)] = &[(1, 1, 1), (2, 2, 1), (2, 2, 1)];
const I444: &[(i32, i32, u32)] = &[(1, 1, 1), (1, 1, 1), (1, 1, 1)];

/// İstemciye duyurulabilecek biçimler; sürücünün verdiği listeyle kesiştirilir.
pub const KNOWN: &[Info] = &[
    rgb(b"AR24", true, P4),
    rgb(b"XR24", false, P4),
    rgb(b"AB24", true, P4),
    rgb(b"XB24", false, P4),
    rgb(b"RA24", true, P4),
    rgb(b"RX24", false, P4),
    rgb(b"BA24", true, P4),
    rgb(b"BX24", false, P4),
    rgb(b"AR30", true, P4),
    rgb(b"XR30", false, P4),
    rgb(b"AB30", true, P4),
    rgb(b"XB30", false, P4),
    rgb(b"AB4H", true, P8),
    rgb(b"XB4H", false, P8),
    rgb(b"AB48", true, P8),
    rgb(b"XB48", false, P8),
    rgb(b"RG16", false, P2),
    yuv(b"NV12", NV),
    yuv(b"NV21", NV),
    yuv(b"NV16", NV16),
    yuv(b"P010", P01X),
    yuv(b"P012", P01X),
    yuv(b"P016", P01X),
    yuv(b"YUYV", PACKED),
    yuv(b"YVYU", PACKED),
    yuv(b"UYVY", PACKED),
    yuv(b"VYUY", PACKED),
    yuv(b"YU12", I420),
    yuv(b"YV12", I420),
    yuv(b"YU24", I444),
    yuv(b"YV24", I444),
];

pub fn info(fourcc: u32) -> Option<&'static Info> {
    KNOWN.iter().find(|i| i.fourcc == fourcc)
}

pub fn name(f: u32) -> String {
    f.to_le_bytes().iter().map(|b| if b.is_ascii_graphic() { *b as char } else { '?' }).collect()
}

/// Boyut, düzlem sayısı, adım ve tampon uzunluğu denetimi. Sürücü bunların hepsine bakmaz;
/// kısa tamponda GPU'nun taşan okuması en iyi durumda çöp, en kötüsünde GPU sıfırlamasıdır.
pub fn validate(buf: &Dmabuf, info: &Info, max_size: i32) -> Result<(), String> {
    if buf.w <= 0 || buf.h <= 0 || buf.w > max_size || buf.h > max_size {
        return Err(format!("dmabuf boyutu geçersiz: {}x{}", buf.w, buf.h));
    }
    let n = buf.planes.len();
    // Modifier'lı tamponlarda fazladan (sıkıştırma) düzlemleri olabilir.
    if n > 4 || n < info.planes.len() || (buf.modifier == MOD_LINEAR && n != info.planes.len()) {
        return Err(format!("dmabuf düzlem sayısı geçersiz: {n}"));
    }
    for (i, p) in buf.planes.iter().enumerate() {
        if p.stride == 0 || p.stride > i32::MAX as u32 || p.offset > i32::MAX as u32 {
            return Err(format!("düzlem {i}: adım/konum geçersiz"));
        }
        let mut f = std::fs::File::from(p.fd.try_clone().map_err(|e| format!("fd kopyalanamadı: {e}"))?);
        let len = f.seek(SeekFrom::End(0)).map_err(|e| format!("düzlem {i}: dmabuf değil ({e})"))?;
        let (offset, stride) = (p.offset as u64, p.stride as u64);
        let need = match (buf.modifier, info.planes.get(i)) {
            (MOD_LINEAR | MOD_INVALID, Some(&(sx, sy, bytes))) => {
                let row = (buf.w as u64).div_ceil(sx as u64) * bytes as u64;
                if stride < row {
                    return Err(format!("düzlem {i}: adım {stride} < satır {row}"));
                }
                stride * ((buf.h as u64).div_ceil(sy as u64) - 1) + row
            }
            // Intel, AMD, NVIDIA döşemelerinde adım satır başına ortalama bayttır.
            (m, Some(&(_, sy, _))) if matches!(m >> 56, 1..=3) => stride * (buf.h as u64).div_ceil(sy as u64),
            _ => 1,
        };
        if offset + need > len {
            return Err(format!("düzlem {i}: tampon kısa ({len} < {})", offset + need));
        }
    }
    Ok(())
}

//! Yakalanan görüntü ve geometri. Buradaki her şey fiziksel pikseldir; görüntü her zaman diktir
//! (çıktı dönüşümü geri alınmış) ve bellekte B G R X sırasındadır.

use jw_sys::Mmap;
use jw_wire::proto::wl_shm::format as f;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    /// Kesişim yoksa boş (0x0) dikdörtgen.
    pub fn intersect(&self, o: &Rect) -> Rect {
        let (x0, y0) = (self.x.max(o.x), self.y.max(o.y));
        let x1 = self.x.saturating_add(self.w).min(o.x.saturating_add(o.w));
        let y1 = self.y.saturating_add(self.h).min(o.y.saturating_add(o.h));
        if x1 <= x0 || y1 <= y0 { Rect::default() } else { Rect::new(x0, y0, x1 - x0, y1 - y0) }
    }
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect::new(x, y, (self.x + self.w).max(o.x + o.w) - x, (self.y + self.h).max(o.y + o.h) - y)
    }
    pub fn grow(&self, n: i32) -> Rect {
        Rect::new(self.x - n, self.y - n, self.w + 2 * n, self.h + 2 * n)
    }
    pub fn contains(&self, x: f64, y: f64) -> bool {
        let (l, t) = (self.x as f64, self.y as f64);
        x >= l && y >= t && x < l + self.w as f64 && y < t + self.h as f64
    }
    /// İki pikseli de içeren dikdörtgen.
    pub fn span(a: (i32, i32), b: (i32, i32)) -> Rect {
        Rect::new(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs() + 1, (a.1 - b.1).abs() + 1)
    }
}

/// Mantıksal, çıktıya göre dikdörtgenin fiziksel karşılığı, çıktıya kırpılmış. Kenarlar compositor'daki
/// gibi ayrı ayrı yuvarlanır.
pub fn to_physical(r: Rect, scale: f64, bounds: Rect) -> Rect {
    let px = |v: i64| (v as f64 * scale).round().clamp(-1e6, 1e6) as i32;
    let (x0, y0) = (px(r.x as i64), px(r.y as i64));
    let (x1, y1) = (px(r.x as i64 + r.w as i64), px(r.y as i64 + r.h as i64));
    Rect::new(x0, y0, x1 - x0, y1 - y0).intersect(&bounds)
}

enum Pixels {
    Shm(Mmap),
    Vec(Vec<u8>),
}

pub struct Image {
    pub w: i32,
    pub h: i32,
    px: Pixels,
}

/// Paylaşılan bellekteki ham yakalama; compositor'ın bildirdiği biçimde.
pub struct Raw {
    pub map: Mmap,
    pub format: u32,
    pub w: i32,
    pub h: i32,
    pub stride: usize,
    pub y_invert: bool,
}

/// Biçimin piksel başına baytı; desteklenmiyorsa `None`.
pub fn bytes_per_pixel(format: u32) -> Option<usize> {
    match format {
        f::XRGB8888 | f::ARGB8888 | f::XBGR8888 | f::ABGR8888 => Some(4),
        f::XRGB2101010 | f::ARGB2101010 | f::XBGR2101010 | f::ABGR2101010 => Some(4),
        f::RGB888 | f::BGR888 => Some(3),
        _ => None,
    }
}

/// Tek pikseli B G R X'e çevirir. 10 bitlik kanalların üst 8 biti alınır.
fn to_bgrx(format: u32, s: &[u8]) -> [u8; 4] {
    let ten = |shift: u32| (u32::from_le_bytes([s[0], s[1], s[2], s[3]]) >> (shift + 2)) as u8;
    match format {
        f::XBGR8888 | f::ABGR8888 | f::BGR888 => [s[2], s[1], s[0], 255],
        f::XRGB2101010 | f::ARGB2101010 => [ten(0), ten(10), ten(20), 255],
        f::XBGR2101010 | f::ABGR2101010 => [ten(20), ten(10), ten(0), 255],
        _ => [s[0], s[1], s[2], 255],
    }
}

/// `wl_output.transform` uygulanmış `w`x`h` tamponda, dik görüntünün (x, y) pikselinin yeri.
fn source(transform: u32, w: i32, h: i32, x: i32, y: i32) -> (i32, i32) {
    let dw = if transform & 1 == 1 { h } else { w };
    let x = if transform & 4 != 0 { dw - 1 - x } else { x };
    match transform & 3 {
        1 => (y, h - 1 - x),
        2 => (w - 1 - x, h - 1 - y),
        3 => (w - 1 - y, x),
        _ => (x, y),
    }
}

impl Image {
    #[cfg(test)]
    pub fn new(w: i32, h: i32, px: Vec<u8>) -> Image {
        assert_eq!(px.len(), w as usize * h as usize * 4);
        Image { w, h, px: Pixels::Vec(px) }
    }

    /// Dikleştirir ve biçimi çevirir. Yaygın durumda (XRGB, dönüşümsüz) kopyalamaz.
    pub fn from_raw(r: Raw, transform: u32) -> Option<Image> {
        let bpp = bytes_per_pixel(r.format)?;
        let row = r.w as usize * bpp;
        if r.w <= 0 || r.h <= 0 || r.stride < row || r.map.len() < r.stride * (r.h as usize - 1) + row {
            return None;
        }
        let plain = matches!(r.format, f::XRGB8888 | f::ARGB8888);
        if plain && transform == 0 && !r.y_invert && r.stride == row {
            return Some(Image { w: r.w, h: r.h, px: Pixels::Shm(r.map) });
        }
        let src = r.map.as_slice();
        let (w, h) = if transform & 1 == 1 { (r.h, r.w) } else { (r.w, r.h) };
        let mut px = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = source(transform, r.w, r.h, x, y);
                let sy = if r.y_invert { r.h - 1 - sy } else { sy };
                let at = sy as usize * r.stride + sx as usize * bpp;
                px.extend(to_bgrx(r.format, &src[at..at + bpp]));
            }
        }
        Some(Image { w, h, px: Pixels::Vec(px) })
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }

    pub fn bytes(&self) -> &[u8] {
        match &self.px {
            Pixels::Shm(m) => m.as_slice(),
            Pixels::Vec(v) => v,
        }
    }

    pub fn row(&self, y: usize) -> &[u8] {
        let n = self.w as usize * 4;
        &self.bytes()[y * n..(y + 1) * n]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jw_render::{Canvas, Format, Image as RImage, Rect as RRect, Transform};
    use std::os::fd::AsRawFd;

    fn raw(format: u32, w: i32, h: i32, stride: usize, data: &[u8]) -> Raw {
        let fd = jw_sys::memfd("test", data, false).unwrap();
        let map = Mmap::map_ro(fd.as_raw_fd(), data.len(), 0).unwrap();
        Raw { map, format, w, h, stride, y_invert: false }
    }

    #[test]
    fn rect_math() {
        let a = Rect::new(0, 0, 100, 50);
        assert_eq!(a.intersect(&Rect::new(90, 40, 50, 50)), Rect::new(90, 40, 10, 10));
        assert!(a.intersect(&Rect::new(100, 0, 5, 5)).is_empty());
        assert_eq!(Rect::default().union(&a), a);
        assert_eq!(Rect::span((10, 20), (5, 40)), Rect::new(5, 20, 6, 21));
        assert!(a.contains(99.9, 0.0) && !a.contains(100.0, 0.0));
    }

    #[test]
    fn logical_to_physical_clips_and_shares_edges() {
        let b = Rect::new(0, 0, 1920, 1200);
        assert_eq!(to_physical(Rect::new(0, 0, 1280, 800), 1.5, b), b);
        let l = to_physical(Rect::new(0, 0, 333, 10), 1.5, b);
        let r = to_physical(Rect::new(333, 0, 333, 10), 1.5, b);
        assert_eq!(l.x + l.w, r.x);
        // Ekrandan taşan pencere.
        assert_eq!(to_physical(Rect::new(-20, 790, 100, 100), 1.25, Rect::new(0, 0, 1600, 1000)), Rect::new(0, 988, 100, 12));
        assert!(to_physical(Rect::new(5000, 0, 10, 10), 1.5, b).is_empty());
        assert!(to_physical(Rect::new(i32::MAX, i32::MIN, i32::MAX, i32::MAX), 2.0, b).is_empty());
    }

    /// jw-render'ın bağımsız dönüşüm koduyla karşılaştırma; sekiz dönüşümün hepsi, dik kırpma dahil.
    #[test]
    fn transforms_match_renderer() {
        let (w, h) = (7, 4);
        let data: Vec<u8> = (0..w * h).flat_map(|i| [i as u8, 100 + i as u8, 200 - i as u8, 255]).collect();
        for t in 0..8 {
            let tr = Transform::from_wl(t).unwrap();
            let (dw, dh) = if tr.swaps_axes() { (h, w) } else { (w, h) };
            let mut want = vec![0; data.len()];
            let mut c = Canvas { pixels: &mut want, stride: dw as usize * 4, w: dw, h: dh };
            let img = RImage { data: &data, stride: w as usize * 4, w, h, format: Format::Xrgb8888 };
            let all = [RRect::new(0, 0, dw, dh)];
            c.image(&img, (0.0, 0.0, w as f64, h as f64), all[0], tr, 1.0, &all, &all);
            let got = Image::from_raw(raw(f::XRGB8888, w, h, w as usize * 4, &data), t).unwrap();
            assert_eq!((got.w, got.h), (dw, dh));
            let rgb = |v: &[u8]| v.chunks(4).map(|p| [p[0], p[1], p[2]]).collect::<Vec<_>>();
            assert_eq!(rgb(got.bytes()), rgb(&want), "dönüşüm {t}");
        }
    }

    #[test]
    fn known_rotation() {
        // Tek satır A B; 90: tampon saat yönünün tersine döndürülmüş, geri alınca A üstte.
        let ab = [1, 1, 1, 0, 2, 2, 2, 0];
        let up = |t| Image::from_raw(raw(f::XRGB8888, 2, 1, 8, &ab), t).unwrap();
        let first = |i: &Image| (i.w, i.h, i.bytes()[0], i.bytes()[4]);
        assert_eq!(first(&up(1)), (1, 2, 1, 2));
        assert_eq!(first(&up(2)), (2, 1, 2, 1));
        assert_eq!(first(&up(3)), (1, 2, 2, 1));
        assert_eq!(first(&up(4)), (2, 1, 2, 1));
    }

    #[test]
    fn formats_stride_and_inversion() {
        let one = |fmt, d: &[u8]| Image::from_raw(raw(fmt, 1, 1, d.len(), d), 0).unwrap().bytes()[..3].to_vec();
        assert_eq!(one(f::XBGR8888, &[1, 2, 3, 0]), [3, 2, 1]);
        assert_eq!(one(f::BGR888, &[1, 2, 3]), [3, 2, 1]);
        assert_eq!(one(f::RGB888, &[1, 2, 3]), [1, 2, 3]);
        let ten = |hi: u32, mid: u32, lo: u32| (hi << 20 | mid << 10 | lo).to_le_bytes();
        assert_eq!(one(f::XRGB2101010, &ten(1023, 512, 4)), [1, 128, 255]);
        assert_eq!(one(f::XBGR2101010, &ten(1023, 512, 4)), [255, 128, 1]);
        // Satır dolgusu ve ters satırlar.
        let mut r = raw(f::XRGB8888, 1, 2, 8, &[1, 1, 1, 0, 9, 9, 9, 9, 2, 2, 2, 0, 9, 9, 9, 9]);
        r.y_invert = true;
        assert_eq!(Image::from_raw(r, 0).unwrap().bytes(), [2, 2, 2, 255, 1, 1, 1, 255]);
        // Bildirilenden kısa tampon ve tanınmayan biçim.
        assert!(Image::from_raw(raw(f::XRGB8888, 2, 2, 8, &[0; 12]), 0).is_none());
        assert!(Image::from_raw(raw(0x3231_564e, 1, 1, 4, &[0; 4]), 0).is_none());
    }
}

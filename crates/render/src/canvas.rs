//! Hedef tampon ve çizim işlemleri.

use crate::axis::{Axis, Spec};
use crate::simd::{self, Px};
use crate::{Rect, Region};

/// XRGB8888 hedef. X baytının değeri tanımsızdır (opak satırlar memcpy ile yazılır); okuyan yok saymalı.
pub struct Canvas<'a> {
    pub pixels: &'a mut [u8],
    pub stride: usize,
    pub w: i32,
    pub h: i32,
}

/// DRM/wl_shm adlandırması: ad, küçük uçlu 32 bitlik sözcüğün yüksek bitinden başlar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Premultiplied; bellekte B, G, R, A.
    Argb8888,
    Xrgb8888,
    Abgr8888,
    Xbgr8888,
    Argb2101010,
    Xrgb2101010,
    Abgr2101010,
    Xbgr2101010,
}

impl Format {
    pub fn has_alpha(self) -> bool {
        matches!(self, Format::Argb8888 | Format::Abgr8888 | Format::Argb2101010 | Format::Abgr2101010)
    }
}

/// `wl_surface.set_buffer_transform` değeri: istemcinin içeriğe uyguladığı dönüşüm
/// (önce düşey eksende çevirme, sonra saat yönünün tersine döndürme). Çizerken tersi alınır.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transform {
    #[default]
    Normal,
    R90,
    R180,
    R270,
    Flipped,
    Flipped90,
    Flipped180,
    Flipped270,
}

impl Transform {
    /// wl_output.transform protokol değerinden.
    pub fn from_wl(v: u32) -> Option<Transform> {
        use Transform::*;
        [Normal, R90, R180, R270, Flipped, Flipped90, Flipped180, Flipped270].get(v as usize).copied()
    }

    /// Genişlik ile yükseklik yer değiştiriyor mu.
    pub fn swaps_axes(self) -> bool {
        self.parts().0
    }

    /// (eksenler takaslı, hedef x ekseni ters, hedef y ekseni ters)
    fn parts(self) -> (bool, bool, bool) {
        match self {
            Transform::Normal => (false, false, false),
            Transform::R90 => (true, true, false),
            Transform::R180 => (false, true, true),
            Transform::R270 => (true, false, true),
            Transform::Flipped => (false, true, false),
            Transform::Flipped90 => (true, false, false),
            Transform::Flipped180 => (false, false, true),
            Transform::Flipped270 => (true, true, true),
        }
    }

    /// Dönüşümden sonraki (yüzey yönündeki) bir dikdörtgeni tampon koordinatına çevirir. `size`: dönüşümden
    /// sonraki tampon boyutu (90/270'te tamponun h x w'si). Viewporter kaynağını `image`'ın `src`'sine çevirmek için.
    pub fn to_buffer(self, r: (f64, f64, f64, f64), size: (f64, f64)) -> (f64, f64, f64, f64) {
        let (swap, fx, fy) = self.parts();
        let x = if fx { size.0 - r.0 - r.2 } else { r.0 };
        let y = if fy { size.1 - r.1 - r.3 } else { r.1 };
        if swap { (y, x, r.3, r.2) } else { (x, y, r.2, r.3) }
    }
}

#[derive(Clone, Copy)]
pub struct Image<'a> {
    pub data: &'a [u8],
    pub stride: usize,
    pub w: i32,
    pub h: i32,
    pub format: Format,
}

impl Image<'_> {
    fn valid(&self) -> bool {
        self.w > 0
            && self.h > 0
            && self.stride / 4 >= self.w as usize
            && self.stride.checked_mul(self.h as usize).is_some_and(|n| n <= self.data.len())
    }

    fn row(&self, y: usize) -> &[Px] {
        self.data[y * self.stride..][..self.w as usize * 4].as_chunks().0
    }
}

/// Örtüşen kırpma listesi yarı saydam pikselleri iki kez karıştırırdı; örtüşme varsa ayrıklaştırır.
fn disjoint(clip: &[Rect]) -> std::borrow::Cow<'_, [Rect]> {
    let overlap = clip.iter().enumerate().any(|(i, a)| clip[..i].iter().any(|b| !a.intersect(b).is_empty()));
    if overlap { Region::from_rects(clip).rects().to_vec().into() } else { clip.into() }
}

impl Canvas<'_> {
    /// Tamponun gerçekten yettiği çizilebilir alan.
    fn bounds(&self) -> Rect {
        let w = (self.w.max(0) as usize).min(self.stride / 4);
        if w == 0 || self.pixels.len() < w * 4 {
            return Rect::default();
        }
        let rows = (self.pixels.len() - w * 4) / self.stride + 1;
        Rect::new(0, 0, w as i32, (self.h.max(0) as usize).min(rows) as i32)
    }

    /// `r`, `bounds()` içinde olmalı.
    fn row(&mut self, r: &Rect, y: i32) -> &mut [Px] {
        let at = y as usize * self.stride + r.x as usize * 4;
        self.pixels[at..][..r.w as usize * 4].as_chunks_mut().0
    }

    /// Düz renk; alfa 255 değilse üstüne karıştırır.
    pub fn fill(&mut self, r: Rect, argb_premul: u32, clip: &[Rect]) {
        if argb_premul == 0 {
            return;
        }
        let px = argb_premul.to_le_bytes();
        let r = r.intersect(&self.bounds());
        for c in disjoint(clip).iter() {
            let c = c.intersect(&r);
            let line = if px[3] == 255 { Vec::new() } else { vec![px; c.w as usize] };
            for y in c.y..c.y + c.h {
                let row = self.row(&c, y);
                if px[3] == 255 {
                    row.fill(px);
                } else {
                    simd::blend_row(row, &line, 255, false);
                }
            }
        }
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
        let inner = h - 2 * width;
        self.fill(Rect::new(x, y, w, width), argb, clip);
        self.fill(Rect::new(x, bottom, w, width), argb, clip);
        self.fill(Rect::new(x, y.saturating_add(width), width, inner), argb, clip);
        self.fill(Rect::new(right, y.saturating_add(width), width, inner), argb, clip);
    }

    /// Görüntüyü çizer.
    ///
    /// - `src`: tampon pikseli cinsinden (dönüşümden önceki) kesirli dikdörtgen.
    /// - `dst`, `opaque`, `clip`: tuval koordinatları.
    /// - `opaque`: alfası yok sayılıp kopyalanacak bölge; `clip`: hasar, dışına çizilmez.
    ///
    /// Geçersiz boyut, kısa `data`, NaN/sonsuz değerlerde hiçbir şey çizmez.
    #[allow(clippy::too_many_arguments)]
    pub fn image(
        &mut self,
        img: &Image,
        src: (f64, f64, f64, f64),
        dst: Rect,
        tr: Transform,
        alpha: f32,
        opaque: &[Rect],
        clip: &[Rect],
    ) {
        if !img.valid() || alpha.is_nan() {
            return;
        }
        let m = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if m == 0 {
            return;
        }
        let (swap, flip_x, flip_y) = tr.parts();
        let h = Spec { start: src.0, len: src.2, size: img.w, dst: 0, flip: false };
        let v = Spec { start: src.1, len: src.3, size: img.h, dst: 0, flip: false };
        let (h, v) = if swap { (v, h) } else { (h, v) };
        let sx = Spec { dst: dst.w, flip: flip_x, ..h };
        let sy = Spec { dst: dst.h, flip: flip_y, ..v };

        let visible = dst.intersect(&self.bounds());
        let copy_all = m == 255 && !img.format.has_alpha();
        // İstemci devasa bir opak bölge verebilir; fazlası yalnızca karışım yoluna düşer.
        let opaque = if m == 255 && !copy_all { &opaque[..opaque.len().min(64)] } else { &[] };
        let mut job = Job { img, sx, sy, dst, swap, m, scratch: Scratch::default() };
        for c in disjoint(clip).iter() {
            let c = c.intersect(&visible);
            if c.is_empty() {
                continue;
            }
            if copy_all || opaque.is_empty() {
                job.draw(self, c, copy_all);
                continue;
            }
            let mut rest = Region::from_rects(&[c]);
            let mut solid = Region::new();
            opaque.iter().for_each(|o| solid.add(o.intersect(&c)));
            rest.subtract_region(&solid);
            solid.rects().iter().for_each(|r| job.draw(self, *r, true));
            rest.rects().iter().for_each(|r| job.draw(self, *r, false));
        }
    }

    /// Ekran görüntüsü için: sıkı paketlenmiş opak RGBA (`png::encode` girdisi). Geçersiz tuvalde None.
    pub fn to_rgba(&self) -> Option<Vec<u8>> {
        let b = self.bounds();
        if b.is_empty() || (b.w, b.h) != (self.w, self.h) {
            return None;
        }
        let mut out = Vec::with_capacity(b.w as usize * b.h as usize * 4);
        for row in self.pixels.chunks(self.stride).take(b.h as usize) {
            out.extend(row[..b.w as usize * 4].as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]));
        }
        Some(out)
    }
}

#[derive(Default)]
struct Scratch {
    /// Yatay işlenmiş kaynak satırları (halka) ve hangi örnek numarasını tuttukları.
    rows: Vec<Vec<Px>>,
    keys: Vec<usize>,
    /// Biçimi çevrilmiş ham kaynak satırı.
    raw: Vec<Px>,
    acc: Vec<u32>,
    line: Vec<Px>,
}

struct Job<'a> {
    img: &'a Image<'a>,
    sx: Spec,
    sy: Spec,
    dst: Rect,
    swap: bool,
    m: u8,
    scratch: Scratch,
}

impl Job<'_> {
    /// `r`: görünür ve kırpılmış, boş olmayan dikdörtgen. `copy`: hedefi okumadan yaz.
    fn draw(&mut self, canvas: &mut Canvas, r: Rect, copy: bool) {
        let local = |v: i32, o: i32| (v as i64 - o as i64) as i32;
        let (x0, y0) = (local(r.x, self.dst.x), local(r.y, self.dst.y));
        let Some(ax) = Axis::new(&self.sx, x0..x0 + r.w) else { return };
        let Some(ay) = Axis::new(&self.sy, y0..y0 + r.h) else { return };
        let n = r.w as usize;
        let native = matches!(self.img.format, Format::Argb8888 | Format::Xrgb8888) && !self.swap;
        let direct = native && ax.identity;
        let force = !self.img.format.has_alpha();
        let m = self.m;

        let s = &mut self.scratch;
        s.line.resize(n, [0; 4]);
        s.keys.clear();
        s.keys.resize(ay.max_taps.max(2), usize::MAX);
        if s.rows.len() < s.keys.len() {
            s.rows.resize_with(s.keys.len(), Vec::new);
        }

        for i in 0..r.h as usize {
            let (first, weights) = ay.entry(i);
            let slots = s.keys.len();
            if !direct {
                for t in first..first + weights.len() {
                    if s.keys[t % slots] != t {
                        s.keys[t % slots] = t;
                        let row = &mut s.rows[t % slots];
                        row.resize(n, [0; 4]);
                        self.img.load(ay.sample(t), &ax, self.swap, native, &mut s.raw, row);
                    }
                }
            }
            let get = |t: usize| -> &[Px] {
                if direct { &self.img.row(ay.sample(t))[ax.base..][..n] } else { &s.rows[t % slots][..n] }
            };
            let out = canvas.row(&r, r.y + i as i32);
            // İki örnekten birinin ağırlığı sıfırsa tek örnek sayılır.
            let single = match weights {
                [_] | [_, 0] => Some(first),
                [0, _] => Some(first + 1),
                _ => None,
            };
            if let Some(t) = single {
                if copy {
                    out.copy_from_slice(get(t));
                } else {
                    simd::blend_row(out, get(t), m, force);
                }
                continue;
            }
            let target: &mut [Px] = if copy { &mut *out } else { &mut s.line };
            if let [_, w1] = weights {
                simd::lerp_rows(target, get(first), get(first + 1), w1 >> 6);
            } else {
                s.acc.clear();
                s.acc.resize(n * 4, 0);
                for (k, w) in weights.iter().enumerate() {
                    simd::accumulate(&mut s.acc, get(first + k), *w as u32);
                }
                simd::resolve(target, &s.acc);
            }
            if !copy {
                simd::blend_row(out, &s.line, m, force);
            }
        }
    }
}

impl Image<'_> {
    /// Bir kaynak satırını (takaslıysa sütununu) yerel biçime çevirip yatay ekseni uygular.
    fn load(&self, line: usize, ax: &Axis, swap: bool, native: bool, raw: &mut Vec<Px>, out: &mut [Px]) {
        if native {
            return resample(&self.row(line)[ax.base..][..ax.span], ax, out);
        }
        if ax.identity {
            return self.fetch(line, ax.base, swap, out);
        }
        raw.resize(ax.span, [0; 4]);
        self.fetch(line, ax.base, swap, raw);
        resample(raw, ax, out);
    }

    fn fetch(&self, line: usize, base: usize, swap: bool, out: &mut [Px]) {
        if !swap {
            return convert(self.format, &self.row(line)[base..][..out.len()], out);
        }
        // Sütun: satır satır okunur, sonra yerinde çevrilir.
        for (k, d) in out.iter_mut().enumerate() {
            *d = self.row(base + k)[line];
        }
        if !matches!(self.format, Format::Argb8888 | Format::Xrgb8888) {
            let mut tmp = [[0; 4]; 256];
            for chunk in out.chunks_mut(256) {
                let tmp = &mut tmp[..chunk.len()];
                tmp.copy_from_slice(chunk);
                convert(self.format, tmp, chunk);
            }
        }
    }
}

fn convert(f: Format, src: &[Px], out: &mut [Px]) {
    match f {
        Format::Argb8888 | Format::Xrgb8888 => out.copy_from_slice(src),
        Format::Abgr8888 | Format::Xbgr8888 => simd::swap_rb(out, src),
        Format::Argb2101010 | Format::Xrgb2101010 => simd::unpack_10bit(out, src, false),
        Format::Abgr2101010 | Format::Xbgr2101010 => simd::unpack_10bit(out, src, true),
    }
}

/// `src`: `ax.base`'ten başlayan `ax.span` piksel.
fn resample(src: &[Px], ax: &Axis, out: &mut [Px]) {
    if ax.max_taps <= 2 {
        return simd::hscale2(out, src, &ax.i0, &ax.i1, &ax.w1);
    }
    simd::hscale_n(out, src, ax);
}

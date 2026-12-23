mod common;
use common::Rng;
use jw_render::{Canvas, Format, Image, Rect, Transform};

const FORMATS: [Format; 8] = [
    Format::Argb8888, Format::Xrgb8888, Format::Abgr8888, Format::Xbgr8888,
    Format::Argb2101010, Format::Xrgb2101010, Format::Abgr2101010, Format::Xbgr2101010,
];

fn transforms() -> impl Iterator<Item = Transform> {
    (0..8).map(|i| Transform::from_wl(i).unwrap())
}

struct Buf {
    px: Vec<u8>,
    w: i32,
    h: i32,
}

impl Buf {
    fn new(w: i32, h: i32) -> Buf {
        Buf { px: (0..w * h).flat_map(|i| [i as u8, (i * 3) as u8, (i * 7) as u8, 9]).collect(), w, h }
    }
    fn canvas(&mut self) -> Canvas<'_> {
        Canvas { pixels: &mut self.px, stride: self.w as usize * 4, w: self.w, h: self.h }
    }
    fn at(&self, x: i32, y: i32) -> [u8; 4] {
        let i = ((y * self.w + x) * 4) as usize;
        self.px[i..i + 4].try_into().unwrap()
    }
    fn full(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }
}

/// Premultiplied rastgele görüntü.
fn noise(g: &mut Rng, w: i32, h: i32) -> Vec<u8> {
    (0..w * h)
        .flat_map(|_| {
            let a = g.pick(&[0, 255, 255, 80, 200]);
            [g.int(0, a) as u8, g.int(0, a) as u8, g.int(0, a) as u8, a as u8]
        })
        .collect()
}

fn image(data: &[u8], w: i32, h: i32, format: Format) -> Image<'_> {
    Image { data, stride: w as usize * 4, w, h, format }
}

fn whole(i: &Image) -> (f64, f64, f64, f64) {
    (0.0, 0.0, i.w as f64, i.h as f64)
}

#[test]
fn one_to_one_is_exact() {
    let mut g = Rng(1);
    let d = noise(&mut g, 37, 23);
    let img = image(&d, 37, 23, Format::Xrgb8888);
    let mut b = Buf::new(60, 40);
    let before = Buf::new(60, 40);
    let f = b.full();
    // Kesirli kırpma: tam piksele oturuyorsa yine birebir.
    b.canvas().image(&img, (3.0, 2.0, 30.0, 20.0), Rect::new(5, 6, 30, 20), Transform::Normal, 1.0, &[], &[f]);
    for y in 0..40 {
        for x in 0..60 {
            let inside = Rect::new(5, 6, 30, 20).contains(x, y);
            let i = (((y - 4) * 37 + x - 2) * 4) as usize;
            let want = if inside { d[i..i + 4].try_into().unwrap() } else { before.at(x, y) };
            assert_eq!(b.at(x, y), want, "{x},{y}");
        }
    }
}

#[test]
fn transforms_follow_wayland() {
    // İçerik (yüzey yönü): 1 2 3 / 4 5 6. İstemcinin tamponu = içeriğe dönüşüm uygulanmış hali.
    let cases: [(u32, i32, &[u32]); 8] = [
        (0, 3, &[1, 2, 3, 4, 5, 6]),
        (1, 2, &[3, 6, 2, 5, 1, 4]), // 90 derece saat yönünün tersi
        (2, 3, &[6, 5, 4, 3, 2, 1]),
        (3, 2, &[4, 1, 5, 2, 6, 3]),
        (4, 3, &[3, 2, 1, 6, 5, 4]),
        (5, 2, &[1, 4, 2, 5, 3, 6]), // çevir (3 2 1 / 6 5 4), sonra 90
        (6, 3, &[4, 5, 6, 1, 2, 3]),
        (7, 2, &[6, 3, 5, 2, 4, 1]),
    ];
    for (tr, w, px) in cases {
        let d: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
        let img = image(&d, w, 6 / w, Format::Xrgb8888);
        let mut b = Buf::new(3, 2);
        let f = b.full();
        let tr = Transform::from_wl(tr).unwrap();
        b.canvas().image(&img, whole(&img), f, tr, 1.0, &[], &[f]);
        let got: Vec<u8> = (0..6).map(|i| b.at(i % 3, i / 3)[0]).collect();
        assert_eq!(got, [1, 2, 3, 4, 5, 6], "{tr:?}");
        // to_buffer: yüzeydeki tek piksel (2,0) = 3
        let s = tr.to_buffer((2.0, 0.0, 1.0, 1.0), (3.0, 2.0));
        b.canvas().image(&img, s, Rect::new(0, 0, 1, 1), tr, 1.0, &[], &[f]);
        assert_eq!(b.at(0, 0)[0], 3, "{tr:?}");
    }
}

/// Bağımsız kayan noktalı başvuru: (kaynak piksel, ağırlık) listesi.
fn taps(start: f64, len: f64, size: i32, dst: i32, i: i32) -> Vec<(i32, f64)> {
    let (lo, hi) = ((start.floor() as i32).max(0), ((start + len).ceil() as i32).min(size));
    let r = len / dst as f64;
    if r <= 1.25 {
        let c = start + (i as f64 + 0.5) * r - 0.5;
        let f = c.floor();
        let k = |v: f64| (v as i32).clamp(lo, hi - 1);
        return vec![(k(f), 1.0 - (c - f)), (k(f + 1.0), c - f)];
    }
    let (a, b) = (start + i as f64 * r, start + (i + 1) as f64 * r);
    (lo..hi).map(|p| (p, (b.min(p as f64 + 1.0) - a.max(p as f64)).max(0.0) / r)).collect()
}

#[test]
fn random_images_match_reference() {
    let mut g = Rng(42);
    for round in 0..600 {
        let (w, h) = (g.int(1, 40), g.int(1, 40));
        let d = noise(&mut g, w, h);
        let format = g.pick(&[Format::Argb8888, Format::Xrgb8888, Format::Abgr8888]);
        let img = image(&d, w, h, format);
        let tr = Transform::from_wl(round % 8).unwrap();
        let q = |v: f64| (v * 256.0).round() / 256.0;
        let (sx, sy) = (q(g.unit() * w as f64 * 0.5), q(g.unit() * h as f64 * 0.5));
        let src = if round % 3 == 0 { whole(&img) } else { (sx, sy, q((w as f64 - sx) * 0.9), q((h as f64 - sy) * 0.9)) };
        if src.2 <= 0.0 || src.3 <= 0.0 {
            continue;
        }
        let dst = Rect::new(g.int(-9, 20), g.int(-9, 20), g.int(1, 50), g.int(1, 50));
        let alpha = g.pick(&[1.0f32, 1.0, 0.5]);
        let mut b = Buf::new(48, 48);
        let old = Buf::new(48, 48);
        let f = b.full();
        b.canvas().image(&img, src, dst, tr, alpha, &[], &[f]);
        // Eksen haritası: to_buffer ile bir hedef pikselin tampondaki yönü bulunur.
        let sw = tr.swaps_axes();
        let (dw, dh) = (dst.w, dst.h);
        for y in 0..48 {
            for x in 0..48 {
                if !dst.contains(x, y) {
                    assert_eq!(b.at(x, y), old.at(x, y));
                    continue;
                }
                let cell = ((x - dst.x) as f64, (y - dst.y) as f64, 1.0, 1.0);
                let (bx, by, ..) = tr.to_buffer(cell, (dw as f64, dh as f64));
                let (bw, bh) = if sw { (dh, dw) } else { (dw, dh) };
                let (tx, ty) = (taps(src.0, src.2, w, bw, bx as i32), taps(src.1, src.3, h, bh, by as i32));
                let mut c = [0.0; 4];
                for (px, wx) in &tx {
                    for (py, wy) in &ty {
                        let i = ((py * w + px) * 4) as usize;
                        (0..4).for_each(|k| c[k] += d[i + k] as f64 * wx * wy);
                    }
                }
                if format == Format::Abgr8888 {
                    c.swap(0, 2);
                }
                if format == Format::Xrgb8888 {
                    c[3] = 255.0;
                }
                let (got, bg) = (b.at(x, y), old.at(x, y));
                for k in 0..3 {
                    let m = (alpha as f64 * 255.0).round() / 255.0;
                    let want = c[k] * m + bg[k] as f64 * (1.0 - c[3] * m / 255.0);
                    let diff = (got[k] as f64 - want).abs();
                    assert!(diff <= 3.0, "{tr:?} {format:?} {src:?} {dst:?} ({x},{y})[{k}] {got:?} {want}");
                }
            }
        }
    }
}

#[test]
fn split_clips_have_no_seams() {
    let mut g = Rng(5);
    for round in 0..600 {
        let (w, h) = (g.int(1, 200), g.int(1, 120));
        let d = noise(&mut g, w, h);
        let img = image(&d, w, h, FORMATS[round % 8]);
        let tr = Transform::from_wl(g.int(0, 7) as u32).unwrap();
        let src = match round % 3 {
            0 => whole(&img),
            _ => (g.unit() * 9.0, g.unit() * 9.0, g.unit() * w as f64 + 0.01, g.unit() * h as f64 + 0.01),
        };
        let dst = Rect::new(g.int(-20, 20), g.int(-20, 20), g.int(1, 120), g.int(1, 120));
        let alpha = g.pick(&[1.0f32, 0.3]);
        let opaque = [Rect::new(g.int(0, 40), g.int(0, 40), g.int(0, 60), g.int(0, 60))];
        let (mut a, mut b) = (Buf::new(100, 90), Buf::new(100, 90));
        let f = a.full();
        a.canvas().image(&img, src, dst, tr, alpha, &opaque, &[f]);
        let (mut xs, mut ys) = (vec![0, 100], vec![0, 90]);
        (0..4).for_each(|_| xs.push(g.int(0, 100)));
        (0..4).for_each(|_| ys.push(g.int(0, 90)));
        xs.sort();
        ys.sort();
        let mut clip = Vec::new();
        for y in ys.windows(2) {
            for x in xs.windows(2) {
                clip.push(Rect::new(x[0], y[0], x[1] - x[0], y[1] - y[0]));
            }
        }
        b.canvas().image(&img, src, dst, tr, alpha, &opaque, &clip);
        assert!(a.px == b.px, "dikiş: tur {round} {tr:?} {src:?} {dst:?}");
    }
}

#[test]
fn nothing_outside_clip() {
    let mut g = Rng(8);
    let d = noise(&mut g, 64, 64);
    let img = image(&d, 64, 64, Format::Argb8888);
    let clip = [Rect::new(10, 10, 7, 3), Rect::new(30, 20, 1, 30), Rect::new(-5, 60, 20, 100)];
    for op in 0..4 {
        let (mut b, old) = (Buf::new(70, 70), Buf::new(70, 70));
        let r = Rect::new(-3, -3, 90, 90);
        match op {
            0 => b.canvas().fill(r, 0xffaabbcc, &clip),
            1 => b.canvas().fill(r, 0x40102030, &clip),
            2 => b.canvas().border(Rect::new(8, 8, 50, 50), 6, 0xffffffff, &clip),
            _ => b.canvas().image(&img, whole(&img), r, Transform::R90, 1.0, &[r], &clip),
        }
        for y in 0..70 {
            for x in 0..70 {
                assert!(clip.iter().any(|c| c.contains(x, y)) || b.at(x, y) == old.at(x, y));
            }
        }
    }
}

#[test]
fn overlapping_clips_blend_once() {
    let (mut a, mut b) = (Buf::new(20, 20), Buf::new(20, 20));
    let f = a.full();
    a.canvas().fill(f, 0x80404040, &[f]);
    b.canvas().fill(f, 0x80404040, &[f, Rect::new(3, 3, 9, 9)]);
    assert_eq!(a.px, b.px);
}

#[test]
fn border_geometry() {
    let mut b = Buf { px: vec![0; 400], w: 10, h: 10 };
    let f = b.full();
    b.canvas().border(Rect::new(1, 1, 8, 7), 2, 0x80808080, &[f]);
    for y in 0..10 {
        for x in 0..10 {
            let on = Rect::new(1, 1, 8, 7).contains(x, y) && !Rect::new(3, 3, 4, 3).contains(x, y);
            assert_eq!(b.at(x, y)[0], if on { 0x80 } else { 0 }, "{x},{y}");
        }
    }
    b.canvas().border(Rect::new(i32::MAX - 3, i32::MIN, i32::MAX, i32::MAX), i32::MAX, !0, &[f]);
    b.canvas().border(f, i32::MAX, 0xffffffff, &[f]);
    assert!(b.px.iter().all(|v| *v == 255));
}

#[test]
fn constant_color_survives_scaling() {
    // Tek renk premultiplied görüntü: kenarlarda koyulaşma/saçak olmamalı, her oranda aynı renk çıkmalı.
    let px = [30u8, 60, 90, 120];
    for (w, h) in [(1, 1), (7, 5), (64, 48), (2560, 40), (9000, 3)] {
        let d = px.repeat((w * h) as usize);
        let img = image(&d, w, h, Format::Argb8888);
        for tr in transforms() {
            for (dw, dh) in [(1, 1), (5, 7), (48, 36), (61, 200)] {
                let mut b = Buf { px: vec![0; 61 * 200 * 4], w: 61, h: 200 };
                let f = b.full();
                b.canvas().image(&img, whole(&img), Rect::new(0, 0, dw, dh), tr, 1.0, &[], &[f]);
                for (x, y) in [(0, 0), (dw - 1, 0), (0, dh - 1), (dw - 1, dh - 1), (dw / 2, dh / 2)] {
                    assert_eq!(b.at(x, y), px, "{w}x{h} {dw}x{dh} {tr:?}");
                }
            }
        }
    }
}

#[test]
fn crop_does_not_bleed() {
    // Sol yarı beyaz, sağ yarı kırmızı; yalnızca sol yarı büyütülür.
    let d: Vec<u8> = (0..64).flat_map(|i| if i % 8 < 4 { [255; 4] } else { [0, 0, 255, 255] }).collect();
    let img = image(&d, 8, 8, Format::Argb8888);
    let mut b = Buf::new(30, 30);
    let f = b.full();
    b.canvas().image(&img, (0.0, 0.0, 4.0, 8.0), f, Transform::Normal, 1.0, &[], &[f]);
    assert!(b.px.iter().all(|v| *v == 255));
}

#[test]
fn hostile_input_never_panics() {
    let mut g = Rng(1234);
    let fs = [0.0, -0.0, 1.0, -1.0, 0.5, 1e-300, 1e9, 1e300, -1e300, 9.99e6, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 31.9, 32.0];
    let is = [i32::MIN, i32::MIN + 1, -100, -1, 0, 1, 2, 31, 32, 33, 1000, i32::MAX - 1, i32::MAX];
    let us = [0, 1, 3, 4, 127, 128, 129, 4096, usize::MAX / 2, usize::MAX];
    for _ in 0..60_000 {
        let data = vec![0x7f; g.pick(&[0, 3, 4, 128, 4096, 4097])];
        let mut px = vec![0; g.pick(&[0, 1, 4, 127, 128, 4095, 4096, 9000])];
        let dim = |g: &mut Rng| if g.int(0, 1) == 0 { 32 } else { g.pick(&is) };
        let (w, h, cw, ch) = (dim(&mut g), dim(&mut g), dim(&mut g), dim(&mut g));
        let stride = |g: &mut Rng| if g.int(0, 1) == 0 { 128 } else { g.pick(&us) };
        let (is_, cs) = (stride(&mut g), stride(&mut g));
        let img = Image { data: &data, stride: is_, w, h, format: g.pick(&FORMATS) };
        let rect = |g: &mut Rng| match g.int(0, 2) {
            0 => Rect::new(0, 0, 32, 32),
            1 => Rect::new(g.int(-40, 40), g.int(-40, 40), g.int(-5, 90), g.int(-5, 90)),
            _ => Rect::new(g.pick(&is), g.pick(&is), g.pick(&is), g.pick(&is)),
        };
        let (dst, o, c1, c2) = (rect(&mut g), rect(&mut g), rect(&mut g), rect(&mut g));
        let src = match g.int(0, 2) {
            0 => (0.0, 0.0, 32.0, 32.0),
            1 => (g.unit() * 50.0 - 9.0, g.unit() * 50.0 - 9.0, g.unit() * 60.0, g.unit() * 60.0),
            _ => (g.pick(&fs), g.pick(&fs), g.pick(&fs), g.pick(&fs)),
        };
        let tr = Transform::from_wl(g.int(0, 7) as u32).unwrap();
        let alpha = g.pick(&[1.0, 0.5, 0.0, -3.0, 1e30, f32::NAN, f32::INFINITY]);
        let mut c = Canvas { pixels: &mut px, stride: cs, w: cw, h: ch };
        c.image(&img, src, dst, tr, alpha, &[o], &[c1, c2]);
        c.fill(dst, 0x80808080, &[c1, c2]);
        c.border(dst, g.pick(&is), !0, &[c1, c2]);
        c.to_rgba();
    }
}

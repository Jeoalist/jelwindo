//! 1920x1200 tam kare süreleri: `cargo run --release -p jw-render --example bench`
use jw_render::{Canvas, Format, Image, Rect, Transform};
use std::time::Instant;

const W: i32 = 1920;
const H: i32 = 1200;

fn main() {
    let full = Rect::new(0, 0, W, H);
    let (n, f) = (Transform::Normal, Format::Argb8888);
    let half = |x: i32, y: i32| ((x ^ y) as u32 & 0x3f) * 0x01010101 + 0x40000000;
    let solid = |x: i32, y: i32| (x * 7 + y * 13) as u32 | 0xff000000;
    println!("{:<44} {:>8} {:>8}", "1920x1200 tam kare", "medyan", "en iyi");
    run("opak kopya (XRGB 1:1)", W, H, Format::Xrgb8888, n, 1.0, &[], solid);
    run("ARGB 1:1, opaque bölgesi tam", W, H, f, n, 1.0, &[full], solid);
    run("ARGB 1:1, pikseller opak, bölge yok", W, H, f, n, 1.0, &[], solid);
    run("alfa karışımı (yarı saydam ARGB 1:1)", W, H, f, n, 1.0, &[], half);
    run("alfa karışımı + alpha=0.8 (XRGB)", W, H, Format::Xrgb8888, n, 0.8, &[], solid);
    run("2 -> 1.5 küçültme, opak", 2560, 1600, Format::Xrgb8888, n, 1.0, &[], solid);
    run("2 -> 1.5 küçültme, alfa karışımı", 2560, 1600, f, n, 1.0, &[], half);
    run("1 -> 1.5 büyütme, opak", 1280, 800, Format::Xrgb8888, n, 1.0, &[], solid);
    run("1 -> 1.5 büyütme, alfa karışımı", 1280, 800, f, n, 1.0, &[], half);
    run("3 -> 1.5 küçültme, opak", 3840, 2400, Format::Xrgb8888, n, 1.0, &[], solid);
    run("5 -> 1.5 küçültme (genel yol), opak", 6400, 4000, Format::Xrgb8888, n, 1.0, &[], solid);
    run("4 -> 1.5 küçültme (genel yol), opak", 5120, 3200, Format::Xrgb8888, n, 1.0, &[], solid);
    run("XBGR 1:1", W, H, Format::Xbgr8888, n, 1.0, &[], solid);
    run("XRGB2101010 1:1", W, H, Format::Xrgb2101010, n, 1.0, &[], solid);
    run("90 derece dönük 1:1", H, W, Format::Xrgb8888, Transform::R90, 1.0, &[], solid);
    fill();
    measure("to_rgba + png::encode (hata ayıklama)", |c| {
        std::hint::black_box(jw_render::png::encode(&c.to_rgba().unwrap(), W as u32, H as u32));
    });
}

#[allow(clippy::too_many_arguments)]
fn run(name: &str, w: i32, h: i32, format: Format, tr: Transform, alpha: f32, opaque: &[Rect], px: impl Fn(i32, i32) -> u32) {
    let data: Vec<u8> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| px(x, y).to_le_bytes()).collect();
    let img = Image { data: &data, stride: w as usize * 4, w, h, format };
    let full = Rect::new(0, 0, W, H);
    measure(name, |c| c.image(&img, (0.0, 0.0, w as f64, h as f64), full, tr, alpha, opaque, &[full]));
}

fn fill() {
    let full = Rect::new(0, 0, W, H);
    measure("düz dolgu", |c| c.fill(full, 0xff1e2326, &[full]));
}

fn measure(name: &str, mut draw: impl FnMut(&mut Canvas)) {
    let mut pixels = vec![0x55u8; (W * H * 4) as usize];
    let mut c = Canvas { pixels: &mut pixels, stride: W as usize * 4, w: W, h: H };
    (0..5).for_each(|_| draw(&mut c));
    let mut t: Vec<f64> = (0..101)
        .map(|_| {
            let s = Instant::now();
            draw(&mut c);
            s.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    std::hint::black_box(&c.pixels);
    t.sort_by(f64::total_cmp);
    println!("{name:<44} {:>6.2}ms {:>6.2}ms", t[50], t[0]);
}

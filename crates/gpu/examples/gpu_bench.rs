//! 1920x1200 kare süreleri, GPU'nun bitirmesi dahil.
//! `cargo run -p jw-gpu --release --example gpu_bench -- /dev/dri/renderD129 [kare]`

use jw_gpu::{FrameCtx, Gpu, Target, Texture};
use jw_render::{Canvas, Format, Image, Rect, Transform};
use jw_sys::{AsRawFd, Epoll};
use std::time::Instant;

const W: i32 = 1920;
const H: i32 = 1200;
const FULL: Rect = Rect::new(0, 0, W, H);

fn pixels(w: i32, h: i32) -> Vec<u8> {
    (0..w * h).flat_map(|i| (i as u32).wrapping_mul(0x9E37_79B9).to_le_bytes().map(|b| b / 2)).collect()
}

fn image(data: &[u8], w: i32, h: i32, format: Format) -> Image<'_> {
    Image { data, stride: w as usize * 4, w, h, format }
}

struct Stats(Vec<f64>);

impl Stats {
    fn row(mut self, name: &str) {
        self.0.sort_by(f64::total_cmp);
        let at = |p: f64| self.0[((self.0.len() - 1) as f64 * p) as usize];
        println!("| {name} | {:.3} | {:.3} | {:.3} |", at(0.5), at(0.99), at(1.0));
    }
}

/// Fence işaretlenene dek bekler.
fn wait(ep: &Epoll, fence: Option<jw_sys::OwnedFd>) {
    let Some(f) = fence else { return };
    ep.add(f.as_raw_fd(), 0, true, false).unwrap();
    let mut ev = Vec::new();
    while ev.is_empty() {
        ep.wait(&mut ev, 1000).unwrap();
    }
    ep.remove(f.as_raw_fd()).unwrap();
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(node) = args.next() else {
        eprintln!("kullanım: gpu_bench /dev/dri/renderD* [kare]");
        return;
    };
    let frames: usize = args.next().and_then(|n| n.parse().ok()).unwrap_or(500);
    let start = Instant::now();
    let mut gpu = match Gpu::open(None, Some(node.as_ref())) {
        Ok(g) => g,
        Err(e) => return eprintln!("GPU açılamadı: {e}"),
    };
    println!("{} — açılış {:.1} ms", gpu.describe(), start.elapsed().as_secs_f64() * 1e3);
    let targets: [Target; 3] = std::array::from_fn(|_| gpu.create_target(W, H, &[]).unwrap());
    println!("hedef modifier {:#x}, {frames} kare", targets[0].dmabuf().modifier);

    let big = pixels(2560, 1600);
    // İstemci tamponları gibi döşenmiş dmabuf'lar: shm içeriği bir hedefe çizilip dokuya alınır.
    let mut client = |w: i32, h: i32, format: Format| -> Texture {
        let mut shm = None;
        gpu.upload(&mut shm, &image(&big, w, h, format), &[]).unwrap();
        let fourcc = if format == Format::Argb8888 { *b"AR24" } else { *b"XR24" };
        let mods = gpu.texture_formats().iter().find(|f| f.0 == u32::from_le_bytes(fourcc)).unwrap().1.clone();
        let t = gpu.create_target(w, h, &[(u32::from_le_bytes(fourcc), mods)]).unwrap();
        let r = Rect::new(0, 0, w, h);
        let mut f = gpu.frame(&t).unwrap();
        f.image(&shm.unwrap(), (0.0, 0.0, w as f64, h as f64), r, Transform::Normal, 1.0, &[r], &[r]);
        f.finish().unwrap();
        gpu.import_dmabuf(t.dmabuf()).unwrap()
    };
    let opaque = client(W, H, Format::Xrgb8888);
    let alpha = client(W, H, Format::Argb8888);
    let hidpi = client(2560, 1600, Format::Xrgb8888);
    // 1.5 ölçekte iki yarım ekran pencere: istemciler 2x çizer.
    let window = client(1264, 1480, Format::Argb8888);
    let bar = client(W, 48, Format::Argb8888);

    let ep = Epoll::new().unwrap();
    println!("\n| senaryo | ortanca ms | %99 ms | en kötü ms |\n|---|---|---|---|");
    let run = |gpu: &mut Gpu, name: &str, draw: &dyn Fn(&mut FrameCtx)| {
        let mut s = Vec::new();
        for i in 0..frames + 20 {
            let t = Instant::now();
            let mut f = gpu.frame(&targets[i % 3]).unwrap();
            draw(&mut f);
            wait(&ep, f.finish().unwrap());
            // İlk kareler: gölgelendirici derleme ve saat hızı ısınması.
            if i >= 20 {
                s.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
        Stats(s).row(name);
    };
    let one = (0.0, 0.0, W as f64, H as f64);
    let n = Transform::Normal;
    run(&mut gpu, "boş kare (yalnız fence)", &|_| {});
    run(&mut gpu, "opak kopya", &|f| f.image(&opaque, one, FULL, n, 1.0, &[], &[FULL]));
    run(&mut gpu, "alfa karışımı", &|f| f.image(&alpha, one, FULL, n, 1.0, &[], &[FULL]));
    run(&mut gpu, "2 -> 1.5 küçültme (2560x1600)", &|f| {
        f.image(&hidpi, (0.0, 0.0, 2560.0, 1600.0), FULL, n, 1.0, &[], &[FULL])
    });
    let desktop = |f: &mut FrameCtx, clip: &[Rect]| {
        f.image(&opaque, one, FULL, n, 1.0, &[], clip);
        for x in [15, 963] {
            let r = Rect::new(x, 66, 942, 1119);
            let inner = Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4);
            // Kenarlarda yarı saydam şerit, gerisi opak.
            let solid = Rect::new(inner.x + 12, inner.y + 12, inner.w - 24, inner.h - 24);
            f.image(&window, (0.0, 0.0, 1264.0, 1480.0), inner, n, 1.0, &[solid], clip);
            f.border(r, 2, 0xffa7_c080, clip);
        }
        f.image(&bar, (0.0, 0.0, W as f64, 48.0), Rect::new(0, 0, W, 48), n, 1.0, &[], clip);
    };
    run(&mut gpu, "masaüstü, tam hasar", &|f| desktop(f, &[FULL]));
    run(&mut gpu, "masaüstü, 300x40 hasar", &|f| desktop(f, &[Rect::new(400, 500, 300, 40)]));

    // CPU tarafı: yalnızca komut hazırlama + gönderme (GPU beklenmez).
    let mut s = Vec::new();
    for i in 0..frames {
        let t = Instant::now();
        let mut f = gpu.frame(&targets[i % 3]).unwrap();
        desktop(&mut f, &[FULL]);
        let fence = f.finish().unwrap();
        s.push(t.elapsed().as_secs_f64() * 1e3);
        wait(&ep, fence);
    }
    Stats(s).row("masaüstü, yalnız CPU süresi");

    let mut tex = None;
    let img = image(&big, W, H, Format::Xrgb8888);
    for (name, damage) in [("shm yükleme, tam ekran + çizim", FULL), ("shm yükleme, 300x40 + çizim", Rect::new(9, 9, 300, 40))] {
        let mut s = Vec::new();
        for i in 0..frames {
            let t = Instant::now();
            gpu.upload(&mut tex, &img, &[damage]).unwrap();
            let mut f = gpu.frame(&targets[i % 3]).unwrap();
            f.image(tex.as_ref().unwrap(), one, FULL, n, 1.0, &[], &[damage]);
            wait(&ep, f.finish().unwrap());
            s.push(t.elapsed().as_secs_f64() * 1e3);
        }
        Stats(s).row(name);
    }

    // Karşılaştırma: aynı işlemler jw-render ile.
    let mut px = vec![0u8; (W * H * 4) as usize];
    let argb = image(&big, W, H, Format::Argb8888);
    let large = image(&big, 2560, 1600, Format::Xrgb8888);
    type CpuDraw<'a> = &'a dyn Fn(&mut Canvas);
    let cases: [(&str, CpuDraw); 3] = [
        ("CPU (jw-render): opak kopya", &|c| c.image(&img, one, FULL, n, 1.0, &[], &[FULL])),
        ("CPU (jw-render): alfa karışımı", &|c| c.image(&argb, one, FULL, n, 1.0, &[], &[FULL])),
        ("CPU (jw-render): 2 -> 1.5", &|c| {
            c.image(&large, (0.0, 0.0, 2560.0, 1600.0), FULL, n, 1.0, &[], &[FULL])
        }),
    ];
    for (name, draw) in cases {
        let mut s = Vec::new();
        for _ in 0..(frames / 10).max(10) {
            let mut c = Canvas { pixels: &mut px, stride: W as usize * 4, w: W, h: H };
            let t = Instant::now();
            draw(&mut c);
            s.push(t.elapsed().as_secs_f64() * 1e3);
        }
        Stats(s).row(name);
    }
}

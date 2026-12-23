//! Ekran dışı testler: yalnızca render düğümü açılır. GPU yoksa mesaj basıp geçer.
//! Düğüm: `JW_GPU_NODE`, yoksa açılış ekranının (boot_vga) render düğümü, o da yoksa ilki.

use crate::formats::{self, MOD_INVALID, MOD_LINEAR, NV12, XRGB8888, fourcc};
use crate::{Gpu, Target, Texture};
use jw_render::{Canvas, Format, Image, Rect, Region, Transform};
use jw_sys::{AsRawFd, Dmabuf, DmabufPlane, Epoll, Mmap, OwnedFd, dmabuf_sync, memfd};
use std::path::PathBuf;

const W: i32 = 200;
const H: i32 = 120;
const BG: u32 = 0xff30_6090;

fn nodes() -> Vec<PathBuf> {
    let mut v: Vec<(bool, PathBuf)> = std::fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        .map(|e| {
            let boot = std::fs::read_to_string(e.path().join("device/boot_vga")).is_ok_and(|s| s.trim() == "1");
            (!boot, PathBuf::from("/dev/dri").join(e.file_name()))
        })
        .collect();
    v.sort();
    v.into_iter().map(|n| n.1).collect()
}

fn open_es(es: i32) -> Option<Gpu> {
    let node = std::env::var_os("JW_GPU_NODE").map(PathBuf::from).or_else(|| nodes().into_iter().next());
    let Some(node) = node else {
        eprintln!("ATLANDI: render düğümü yok");
        return None;
    };
    match Gpu::open_es(None, Some(&node), es) {
        Ok(g) => Some(g),
        Err(e) => {
            eprintln!("ATLANDI: GPU açılamadı: {e}");
            None
        }
    }
}

macro_rules! gpu {
    () => {
        match open_es(3) {
            Some(g) => g,
            None => return,
        }
    };
}

fn target(gpu: &mut Gpu) -> Target {
    gpu.create_target(W, H, &[]).unwrap()
}

/// Belirlenimci gürültü; premultiplied (renk <= alfa).
fn noise(w: i32, h: i32, seed: u32) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9E37_79B9) | 1;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    (0..w * h)
        .flat_map(|_| {
            let [b, g, r, a] = next().to_le_bytes();
            let a = match a {
                0..=60 => 0,
                200.. => 255,
                a => a,
            };
            let p = |c: u8| (c as u32 * a as u32 / 255) as u8;
            [p(b), p(g), p(r), a]
        })
        .collect()
}

fn image(data: &[u8], w: i32, h: i32, format: Format) -> Image<'_> {
    Image { data, stride: w as usize * 4, w, h, format }
}

fn load(gpu: &mut Gpu, img: &Image) -> Texture {
    let mut t = None;
    gpu.upload(&mut t, img, &[]).unwrap();
    t.unwrap()
}

/// X baytı dışında en büyük fark.
fn diff(a: &[u8], b: &[u8]) -> u8 {
    assert_eq!(a.len(), b.len());
    a.chunks(4).zip(b.chunks(4)).flat_map(|(a, b)| (0..3).map(|i| a[i].abs_diff(b[i]))).max().unwrap()
}

const FULL: Rect = Rect::new(0, 0, W, H);

fn cpu(draw: impl FnOnce(&mut Canvas)) -> Vec<u8> {
    let mut px = vec![0u8; (W * H * 4) as usize];
    let mut c = Canvas { pixels: &mut px, stride: W as usize * 4, w: W, h: H };
    c.fill(FULL, BG, &[FULL]);
    draw(&mut c);
    px
}

struct Op<'a> {
    src: (f64, f64, f64, f64),
    dst: Rect,
    tr: Transform,
    alpha: f32,
    opaque: &'a [Rect],
    clip: &'a [Rect],
}

fn both(gpu: &mut Gpu, t: &Target, img: &Image, op: &Op) -> (Vec<u8>, Vec<u8>) {
    let tex = load(gpu, img);
    let mut f = gpu.frame(t).unwrap();
    f.fill(FULL, BG, &[FULL]);
    f.image(&tex, op.src, op.dst, op.tr, op.alpha, op.opaque, op.clip);
    let got = f.read_pixels(FULL);
    f.finish().unwrap();
    let want = cpu(|c| c.image(img, op.src, op.dst, op.tr, op.alpha, op.opaque, op.clip));
    (got, want)
}

const TRANSFORMS: [Transform; 8] = [
    Transform::Normal,
    Transform::R90,
    Transform::R180,
    Transform::R270,
    Transform::Flipped,
    Transform::Flipped90,
    Transform::Flipped180,
    Transform::Flipped270,
];

#[test]
fn open_errors_are_clean() {
    assert!(Gpu::open(None, None).is_err());
    assert!(Gpu::open(Some(-1), Some("/dev/dri/yok".as_ref())).is_err());
    assert!(Gpu::open(None, Some("/dev/null".as_ref())).is_err());
    let null = std::fs::File::open("/dev/null").unwrap();
    assert!(Gpu::open(Some(null.as_raw_fd()), None).is_err());
}

#[test]
fn open_from_fd_and_ids() {
    let gpu = gpu!();
    println!("{} aygıt {:#x}", gpu.describe(), gpu.device_id());
    println!("biçimler: {:?}", gpu.texture_formats().iter().map(|f| (formats::name(f.0), f.1.len())).collect::<Vec<_>>());
    let node = std::env::var_os("JW_GPU_NODE").map_or_else(|| nodes()[0].clone(), PathBuf::from);
    assert_eq!(gpu.device_id(), jw_sys::dev_id(&node).unwrap());
    let f = std::fs::File::options().read(true).write(true).open(&node).unwrap();
    let mut b = Gpu::open(Some(f.as_raw_fd()), None).unwrap();
    drop(f);
    assert_eq!(b.device_id(), gpu.device_id());
    target(&mut b);
    assert!(!gpu.is_lost() && !b.is_lost());
}

#[test]
fn fills_and_borders_match_canvas() {
    let mut gpu = gpu!();
    let t = target(&mut gpu);
    let clip = [Rect::new(0, 0, 90, 70), Rect::new(90, 0, 110, 70), Rect::new(0, 70, 200, 50)];
    let overlap = [Rect::new(10, 10, 60, 60), Rect::new(40, 40, 60, 60), Rect::new(-50, -50, 70, 70)];
    let mut f = gpu.frame(&t).unwrap();
    f.fill(FULL, BG, &[FULL]);
    f.fill(Rect::new(5, 5, 37, 21), 0xffa7_c080, &clip);
    f.border(Rect::new(20, 30, 150, 70), 3, 0xff12_3456, &clip);
    f.border(Rect::new(i32::MIN, -5, i32::MAX, 20), 3, 0xffff_ffff, &clip);
    f.border(Rect::new(180, 100, 6, 6), 9, 0xffff_0000, &clip);
    f.fill(FULL, 0, &clip);
    f.fill(FULL, 0xff00_0000, &[]);
    let got = f.read_pixels(FULL);
    f.fill(FULL, 0x8040_2010, &overlap);
    let blended = f.read_pixels(FULL);
    f.finish().unwrap();
    let solid = |c: &mut Canvas| {
        c.fill(Rect::new(5, 5, 37, 21), 0xffa7_c080, &clip);
        c.border(Rect::new(20, 30, 150, 70), 3, 0xff12_3456, &clip);
        c.border(Rect::new(i32::MIN, -5, i32::MAX, 20), 3, 0xffff_ffff, &clip);
        c.border(Rect::new(180, 100, 6, 6), 9, 0xffff_0000, &clip);
    };
    assert_eq!(diff(&got, &cpu(solid)), 0);
    let want = cpu(|c| {
        solid(c);
        c.fill(FULL, 0x8040_2010, &overlap);
    });
    assert!(diff(&blended, &want) <= 1);
}

const FORMATS: [Format; 8] = [
    Format::Argb8888,
    Format::Xrgb8888,
    Format::Abgr8888,
    Format::Xbgr8888,
    Format::Argb2101010,
    Format::Xrgb2101010,
    Format::Abgr2101010,
    Format::Xbgr2101010,
];

#[test]
fn one_to_one_is_exact_in_all_formats_and_transforms() {
    let mut gpu = gpu!();
    let t = target(&mut gpu);
    let data = noise(64, 48, 1);
    for format in FORMATS {
        let img = image(&data, 64, 48, format);
        let ten = format!("{format:?}").contains("2101010");
        for tr in TRANSFORMS {
            let (w, h) = if tr.swaps_axes() { (31, 40) } else { (40, 31) };
            let dst = Rect::new(-7, 13, w, h);
            let mut op = Op {
                src: (3.0, 5.0, 40.0, 31.0),
                dst,
                tr,
                alpha: 1.0,
                opaque: &[FULL],
                clip: &[Rect::new(0, 0, 17, 50), Rect::new(17, 0, 100, 44)],
            };
            let (got, want) = both(&mut gpu, &t, &img, &op);
            // 10 -> 8 bit yuvarlaması dışında birebir.
            assert!(diff(&got, &want) <= ten as u8, "{format:?} {tr:?} {}", diff(&got, &want));
            if ten && format.has_alpha() {
                continue; // Gürültü 10 bitte premultiplied değil; karışım karşılaştırması anlamsız.
            }
            op.opaque = &[];
            let (got, want) = both(&mut gpu, &t, &img, &op);
            assert!(diff(&got, &want) <= 1, "karışım {format:?} {tr:?} {}", diff(&got, &want));
            op.alpha = 0.6;
            op.opaque = &[FULL];
            let (got, want) = both(&mut gpu, &t, &img, &op);
            assert!(diff(&got, &want) <= 2, "alfa {format:?} {tr:?} {}", diff(&got, &want));
        }
    }
}

#[test]
fn scaling_matches_canvas() {
    let mut gpu = gpu!();
    let t = target(&mut gpu);
    let data = noise(160, 100, 7);
    let mut worst = 0;
    for format in [Format::Xrgb8888, Format::Argb8888] {
        let img = image(&data, 160, 100, format);
        for tr in TRANSFORMS {
            for (src, dst) in [
                ((0.0, 0.0, 160.0, 100.0), (120, 75)),   // 2 -> 1.5
                ((0.0, 0.0, 160.0, 100.0), (107, 67)),   // 1.5 -> 1
                ((0.0, 0.0, 160.0, 100.0), (199, 119)),  // büyütme
                ((0.0, 0.0, 160.0, 100.0), (150, 95)),   // hafif küçültme (bilinear)
                ((10.5, 20.25, 99.5, 60.75), (120, 40)), // eksenlerde farklı oran
                ((3.3, 1.7, 80.0, 60.0), (80, 60)),      // kesirli kayma
                ((0.0, 0.0, 160.0, 100.0), (33, 21)),    // ~4.8 kat
                ((0.0, 0.0, 160.0, 100.0), (11, 7)),     // ~14.5 kat
            ] {
                let (w, h) = if tr.swaps_axes() { (dst.1, dst.0) } else { dst };
                let op = Op { src, dst: Rect::new(1, 1, w, h), tr, alpha: 1.0, opaque: &[], clip: &[FULL] };
                let (got, want) = both(&mut gpu, &t, &img, &op);
                let d = diff(&got, &want);
                worst = worst.max(d);
                assert!(d <= 3, "{format:?} {tr:?} {src:?} -> {dst:?}: {d}");
            }
        }
    }
    println!("ölçeklemede en büyük fark: {worst}");
}

#[test]
fn clip_splitting_leaves_no_seams() {
    let mut gpu = gpu!();
    let t = target(&mut gpu);
    let data = noise(160, 100, 3);
    let img = image(&data, 160, 100, Format::Argb8888);
    let mut tiles = Vec::new();
    for y in (0..H).step_by(7) {
        for x in (0..W).step_by(11) {
            tiles.push(Rect::new(x, y, 11, 7));
        }
    }
    for (w, h) in [(120, 75), (199, 119), (160, 100), (40, 30)] {
        for opaque in [&[][..], &[Rect::new(10, 10, 50, 30), Rect::new(40, 20, 70, 60)]] {
            let mut op = Op {
                src: (0.0, 0.0, 160.0, 100.0),
                dst: Rect::new(0, 0, w, h),
                tr: Transform::Normal,
                alpha: 1.0,
                opaque,
                clip: &[FULL],
            };
            let (whole, want) = both(&mut gpu, &t, &img, &op);
            assert!(diff(&whole, &want) <= 3);
            op.clip = &tiles;
            let (split, _) = both(&mut gpu, &t, &img, &op);
            assert!(whole == split, "{w}x{h}: kırpma sonucu değiştirdi");
        }
    }
}

#[test]
fn bad_draw_arguments_draw_nothing() {
    let mut gpu = gpu!();
    let t = target(&mut gpu);
    let data = noise(16, 16, 3);
    let tex = load(&mut gpu, &image(&data, 16, 16, Format::Xrgb8888));
    let mut f = gpu.frame(&t).unwrap();
    f.fill(FULL, BG, &[FULL]);
    let dst = Rect::new(0, 0, 50, 50);
    for src in [
        (f64::NAN, 0.0, 16.0, 16.0),
        (0.0, 0.0, f64::INFINITY, 16.0),
        (0.0, 0.0, 0.0, 16.0),
        (0.0, 0.0, 16.0, -4.0),
        (100.0, 0.0, 16.0, 16.0),
        (-50.0, 0.0, 16.0, 16.0),
        (1e300, 0.0, 16.0, 16.0),
    ] {
        f.image(&tex, src, dst, Transform::Normal, 1.0, &[], &[FULL]);
    }
    let src = (0.0, 0.0, 16.0, 16.0);
    f.image(&tex, src, dst, Transform::Normal, f32::NAN, &[], &[FULL]);
    f.image(&tex, src, dst, Transform::Normal, 0.0, &[], &[FULL]);
    f.image(&tex, src, Rect::new(0, 0, -5, 9), Transform::Normal, 1.0, &[], &[FULL]);
    f.image(&tex, src, dst, Transform::Normal, 1.0, &[], &[]);
    assert_eq!(diff(&f.read_pixels(FULL), &cpu(|_| {})), 0);
    // Dev koordinatlar taşmamalı.
    let huge = Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
    f.image(&tex, src, huge, Transform::R90, 1.0, &[huge], &[huge, FULL]);
    f.finish().unwrap();
}

#[test]
fn upload_damage_and_strides() {
    let mut gpu = gpu!();
    let t = target(&mut gpu);
    let (a, b) = (noise(60, 40, 1), noise(60, 40, 2));
    let show = |gpu: &mut Gpu, tex: &Texture| {
        let mut f = gpu.frame(&t).unwrap();
        f.image(tex, (0.0, 0.0, 60.0, 40.0), Rect::new(0, 0, 60, 40), Transform::Normal, 1.0, &[FULL], &[FULL]);
        f.read_pixels(Rect::new(0, 0, 60, 40))
    };
    let mut tex = None;
    gpu.upload(&mut tex, &image(&a, 60, 40, Format::Argb8888), &[]).unwrap();
    let id = tex.as_ref().unwrap().0.id;
    gpu.upload(&mut tex, &image(&a, 60, 40, Format::Argb8888), &[FULL]).unwrap();
    let damage = [Rect::new(10, 5, 20, 10), Rect::new(50, 30, 100, 100), Rect::new(-5, -5, 8, 8)];
    gpu.upload(&mut tex, &image(&b, 60, 40, Format::Argb8888), &damage).unwrap();
    assert_eq!(tex.as_ref().unwrap().0.id, id, "aynı doku yeniden kullanılmalı");
    let mut want = a.clone();
    for (i, px) in want.chunks_mut(4).enumerate() {
        if damage.iter().any(|r| r.contains(i as i32 % 60, i as i32 / 60)) {
            px.copy_from_slice(&b[i * 4..][..4]);
        }
    }
    assert_eq!(diff(&show(&mut gpu, tex.as_ref().unwrap()), &want), 0);
    // Dolgulu ve 4'ün katı olmayan adımlar; son satırda dolgu yok.
    for stride in [240usize, 256, 243] {
        let mut data = vec![0xEE; stride * 39 + 240];
        for y in 0..40 {
            data[y * stride..][..240].copy_from_slice(&b[y * 240..][..240]);
        }
        let img = Image { data: &data, stride, w: 60, h: 40, format: Format::Argb8888 };
        let mut tex = None;
        gpu.upload(&mut tex, &img, &[]).unwrap();
        gpu.upload(&mut tex, &img, &[Rect::new(3, 3, 9, 9)]).unwrap();
        assert_eq!(diff(&show(&mut gpu, tex.as_ref().unwrap()), &b), 0);
    }
    // Çok parçalı hasar.
    let many: Vec<Rect> = (0..40).map(|i| Rect::new(i, i, 1, 1)).collect();
    gpu.upload(&mut tex, &image(&b, 60, 40, Format::Argb8888), &many).unwrap();
}

#[test]
fn bad_uploads_are_errors() {
    let mut gpu = gpu!();
    let data = vec![0u8; 64 * 64 * 4];
    let ok = image(&data, 64, 64, Format::Xrgb8888);
    let mut tex = Some(load(&mut gpu, &ok));
    for img in [
        Image { data: &data[1..], ..ok },
        Image { data: &[], ..ok },
        Image { stride: 255, ..ok },
        Image { stride: 0, ..ok },
        Image { stride: usize::MAX, ..ok },
        Image { stride: usize::MAX / 63, ..ok },
        Image { w: 0, ..ok },
        Image { h: -1, ..ok },
        Image { w: i32::MAX, h: i32::MAX, stride: usize::MAX, ..ok },
    ] {
        assert!(gpu.upload(&mut tex, &img, &[FULL]).is_err());
        assert_eq!(tex.as_ref().unwrap().size(), (64, 64));
    }
    gpu.upload(&mut tex, &ok, &[Rect::new(i32::MIN, 0, i32::MAX, i32::MAX), Rect::new(63, 63, i32::MAX, i32::MAX)])
        .unwrap();
}

#[test]
fn target_format_selection() {
    let mut gpu = gpu!();
    if linear(&mut gpu, W, H).is_none() {
        return;
    }
    let t = gpu.create_target(W, H, &[(XRGB8888, vec![MOD_LINEAR])]).unwrap();
    assert_eq!((t.dmabuf().fourcc, t.dmabuf().modifier), (XRGB8888, MOD_LINEAR));
    // XRGB8888 tercih edilir, liste sırası önemsizdir.
    let all = [(fourcc(b"XR30"), vec![MOD_LINEAR]), (XRGB8888, vec![MOD_INVALID, MOD_LINEAR])];
    assert_eq!(gpu.create_target(W, H, &all).unwrap().dmabuf().fourcc, XRGB8888);
    let t = gpu.create_target(W, H, &all[..1]).unwrap();
    assert_eq!(t.dmabuf().fourcc, fourcc(b"XR30"));
    // Modifier bilmeyen ekran: örtük yerleşim öyle de bildirilir.
    let t = gpu.create_target(W, H, &[(XRGB8888, vec![MOD_INVALID])]).unwrap();
    assert_eq!(t.dmabuf().modifier, MOD_INVALID);
    // Uyuşmayan modifier: son çare örtük.
    let t = gpu.create_target(W, H, &[(XRGB8888, vec![0x7f00_0000_0000_1234])]).unwrap();
    assert_eq!(t.dmabuf().modifier, MOD_INVALID);
    assert!(gpu.create_target(W, H, &[(fourcc(b"ABCD"), vec![0])]).is_err());
    assert!(gpu.create_target(0, 5, &[]).is_err());
    assert!(gpu.create_target(1 << 20, 5, &[]).is_err());
}

/// Her modifier'la: hedefe çiz, dmabuf'ını doku olarak al, ikinci hedefe birebir çiz, karşılaştır.
#[test]
fn dmabuf_round_trip_every_modifier() {
    let mut gpu = gpu!();
    let data = noise(W, H, 9);
    let tex = load(&mut gpu, &image(&data, W, H, Format::Xrgb8888));
    let src = (0.0, 0.0, W as f64, H as f64);
    let out = target(&mut gpu);
    let list = gpu.texture_formats().to_vec();
    let mut tried = Vec::new();
    for f in [XRGB8888, fourcc(b"AR24"), fourcc(b"XB24"), fourcc(b"XR30")] {
        for m in list.iter().filter(|x| x.0 == f).flat_map(|x| x.1.clone()) {
            let Ok(a) = gpu.create_target(W, H, &[(f, vec![m])]) else { continue };
            let mut fr = gpu.frame(&a).unwrap();
            fr.image(&tex, src, FULL, Transform::Normal, 1.0, &[], &[FULL]);
            assert_eq!(diff(&fr.read_pixels(FULL), &data), 0, "okuma {m:#x}");
            fr.finish().unwrap();
            let copy = gpu.import_dmabuf(&a.dmabuf().try_clone().unwrap()).unwrap();
            assert_eq!(copy.size(), (W, H));
            drop(a);
            let mut fr = gpu.frame(&out).unwrap();
            fr.image(&copy, src, FULL, Transform::Normal, 1.0, &[FULL], &[FULL]);
            assert_eq!(diff(&fr.read_pixels(FULL), &data), 0, "doku {m:#x}");
            tried.push(format!("{}:{m:#x}", formats::name(f)));
        }
    }
    println!("denenen: {tried:?}");
    assert!(!tried.is_empty());
}

/// CPU'dan yazılabilen LINEAR tampon: `rows` satır, satır başına `stride` bayt (sürücü seçer).
/// Sürücü LINEAR'a çizemiyorsa (NVIDIA) None.
fn linear(gpu: &mut Gpu, w: i32, rows: i32) -> Option<Dmabuf> {
    match gpu.create_target(w, rows, &[(XRGB8888, vec![MOD_LINEAR])]) {
        Ok(t) if t.dmabuf().modifier == MOD_LINEAR => Some(t.dmabuf().try_clone().unwrap()),
        _ => {
            eprintln!("ATLANDI: sürücü LINEAR hedef vermiyor");
            None
        }
    }
}

fn write(buf: &Dmabuf, f: impl FnOnce(&mut [u8])) {
    let fd = buf.planes[0].fd.as_raw_fd();
    let len = buf.planes[0].stride as usize * buf.h as usize;
    let mut m = Mmap::map_rw(fd, len, 0).unwrap();
    dmabuf_sync(fd, true, true).unwrap();
    f(m.as_mut_slice());
    dmabuf_sync(fd, false, true).unwrap();
}

fn planes(buf: &Dmabuf, at: &[(u32, u32)]) -> Vec<DmabufPlane> {
    let fd = || buf.planes[0].fd.try_clone().unwrap();
    at.iter().map(|&(offset, stride)| DmabufPlane { fd: fd(), offset, stride }).collect()
}

#[test]
fn yuv_dmabufs() {
    let mut gpu = gpu!();
    let out = target(&mut gpu);
    let Some(store) = linear(&mut gpu, 64, 96) else { return };
    let s = store.planes[0].stride;
    let supported = |gpu: &Gpu, f| gpu.texture_formats().iter().any(|x| x.0 == f && x.1.contains(&MOD_LINEAR));
    // BT.601 sınırlı aralıkta kırmızı: Y=81 U=90 V=240.
    let (y, u, v) = (81u8, 90u8, 240u8);
    let wide = |c: u8| ((c as u16) << 8).to_le_bytes();
    // (biçim, düzlemlerin konum/adımı, (satır, bayt) -> değer)
    type Case<'a> = (u32, Vec<(u32, u32)>, Box<dyn Fn(usize, usize) -> u8 + 'a>);
    let cases: [Case; 3] = [
        (NV12, vec![(0, s), (s * 64, s)], Box::new(move |row, x| if row < 64 { y } else { [u, v][x % 2] })),
        (fourcc(b"YUYV"), vec![(0, s)], Box::new(move |_, x| [y, u, y, v][x % 4])),
        (
            fourcc(b"P010"),
            vec![(0, s), (s * 64, s)],
            Box::new(move |row, x| if row < 64 { wide(y)[x % 2] } else { wide([u, v][x / 2 % 2])[x % 2] }),
        ),
    ];
    for (f, at, fill) in cases {
        if !supported(&gpu, f) {
            println!("sürücüde yok: {}", formats::name(f));
            continue;
        }
        write(&store, |m| m.iter_mut().enumerate().for_each(|(i, b)| *b = fill(i / s as usize, i % s as usize)));
        let buf = Dmabuf { w: 64, h: 64, fourcc: f, modifier: MOD_LINEAR, planes: planes(&store, &at) };
        let tex = gpu.import_dmabuf(&buf).unwrap();
        assert!(!tex.has_alpha());
        for dst in [Rect::new(0, 0, 64, 64), Rect::new(0, 0, 48, 48), Rect::new(0, 0, 10, 10)] {
            let mut fr = gpu.frame(&out).unwrap();
            fr.fill(FULL, BG, &[FULL]);
            fr.image(&tex, (0.0, 0.0, 64.0, 64.0), dst, Transform::Normal, 1.0, &[], &[FULL]);
            let px = fr.read_pixels(dst);
            for p in px.chunks(4) {
                assert!(p[0] < 6 && p[1] < 6 && p[2] > 249, "{} {dst:?}: {p:?}", formats::name(f));
            }
        }
        println!("tamam: {}", formats::name(f));
    }
}

#[test]
fn malformed_dmabufs_are_errors() {
    let mut gpu = gpu!();
    let Some(good) = linear(&mut gpu, 64, 64) else { return };
    let s = good.planes[0].stride;
    let make = |w, h, fourcc, modifier, at: &[(u32, u32)]| Dmabuf { w, h, fourcc, modifier, planes: planes(&good, at) };
    gpu.import_dmabuf(&make(64, 64, XRGB8888, MOD_LINEAR, &[(0, s)])).unwrap();
    for (name, bad) in [
        ("düzlemsiz", make(64, 64, XRGB8888, MOD_LINEAR, &[])),
        ("fazla düzlem", make(64, 64, XRGB8888, MOD_LINEAR, &[(0, s), (0, s)])),
        ("5 düzlem", make(64, 64, XRGB8888, MOD_INVALID, &[(0, s); 5])),
        ("sıfır en", make(0, 64, XRGB8888, MOD_LINEAR, &[(0, s)])),
        ("eksi boy", make(64, -64, XRGB8888, MOD_LINEAR, &[(0, s)])),
        ("dev", make(i32::MAX, i32::MAX, XRGB8888, MOD_LINEAR, &[(0, u32::MAX)])),
        ("sıfır adım", make(64, 64, XRGB8888, MOD_LINEAR, &[(0, 0)])),
        ("küçük adım", make(64, 64, XRGB8888, MOD_LINEAR, &[(0, 64)])),
        ("kısa tampon", make(64, 4096, XRGB8888, MOD_LINEAR, &[(0, s)])),
        ("kısa tampon, örtük", make(64, 4096, XRGB8888, MOD_INVALID, &[(0, s)])),
        ("uzak konum", make(64, 64, XRGB8888, MOD_LINEAR, &[(0x7fff_0000, s)])),
        ("bilinmeyen biçim", make(64, 64, fourcc(b"ABCD"), MOD_LINEAR, &[(0, s)])),
        ("bilinmeyen modifier", make(64, 64, XRGB8888, 0x7f00_0000_0000_0001, &[(0, s)])),
        // NVIDIA blok döşemesi: başka GPU'nun tamponu.
        ("yabancı modifier", make(64, 64, XRGB8888, 0x0300_0000_0060_6014, &[(0, s)])),
        ("NV12 tek düzlem", make(64, 32, NV12, MOD_LINEAR, &[(0, s)])),
        ("NV12 kısa renk düzlemi", make(64, 64, NV12, MOD_LINEAR, &[(0, s), (s * 62, s)])),
    ] {
        let e = gpu.import_dmabuf(&bad).err().unwrap_or_else(|| panic!("{name} kabul edildi"));
        println!("{name}: {e}");
    }
    // dmabuf olmayan fd'ler.
    let fake = |fd: OwnedFd| Dmabuf {
        w: 64,
        h: 64,
        fourcc: XRGB8888,
        modifier: MOD_LINEAR,
        planes: vec![DmabufPlane { fd, offset: 0, stride: 256 }],
    };
    let e = gpu.import_dmabuf(&fake(memfd("sahte", &[0; 1 << 16], false).unwrap())).err();
    println!("memfd: {}", e.expect("memfd kabul edildi"));
    let e = gpu.import_dmabuf(&fake(jw_sys::pipe().unwrap().0)).err();
    println!("boru: {}", e.expect("boru kabul edildi"));
    // Hatalardan sonra bağlam sağlam.
    assert!(!gpu.is_lost());
    let t = target(&mut gpu);
    let mut f = gpu.frame(&t).unwrap();
    f.fill(FULL, BG, &[FULL]);
    assert_eq!(diff(&f.read_pixels(FULL), &cpu(|_| {})), 0);
}

#[test]
fn read_pixels_partial() {
    let mut gpu = gpu!();
    let t = target(&mut gpu);
    let data = noise(W, H, 5);
    let tex = load(&mut gpu, &image(&data, W, H, Format::Xrgb8888));
    let mut f = gpu.frame(&t).unwrap();
    f.image(&tex, (0.0, 0.0, W as f64, H as f64), FULL, Transform::Normal, 1.0, &[], &[FULL]);
    for r in [Rect::new(3, 7, 11, 13), Rect::new(-4, -2, 20, 10), Rect::new(190, 110, 30, 30), Rect::new(500, 0, 3, 3)] {
        let px = f.read_pixels(r);
        assert_eq!(px.len(), (r.w * r.h * 4) as usize);
        for (i, p) in px.chunks(4).enumerate() {
            let (x, y) = (r.x + i as i32 % r.w, r.y + i as i32 / r.w);
            let want = if FULL.contains(x, y) { &data[((y * W + x) * 4) as usize..][..3] } else { &[0; 3] };
            assert_eq!(&p[..3], want, "{r:?} {x},{y}");
        }
    }
    assert!(f.read_pixels(Rect::new(0, 0, 0, 5)).is_empty());
    assert!(f.read_pixels(Rect::new(0, 0, i32::MAX, i32::MAX)).is_empty());
}

fn wait(fence: &OwnedFd) -> bool {
    let e = Epoll::new().unwrap();
    e.add(fence.as_raw_fd(), 1, true, false).unwrap();
    let mut out = Vec::new();
    e.wait(&mut out, 2000).unwrap();
    !out.is_empty()
}

#[test]
fn fence_signals_and_content_persists() {
    let mut gpu = gpu!();
    let t = target(&mut gpu);
    let start = jw_sys::now_ns();
    let mut f = gpu.frame(&t).unwrap();
    f.fill(FULL, BG, &[FULL]);
    match f.finish().unwrap() {
        Some(fence) => {
            assert!(wait(&fence), "fence işaretlenmedi");
            let t = jw_sys::fence_time(fence.as_raw_fd()).expect("bitmiş fence'in zamanı var");
            assert!((start..=jw_sys::now_ns()).contains(&t), "zaman CLOCK_MONOTONIC değil");
        }
        None => println!("sürücü fence vermiyor; glFinish kullanıldı"),
    }
    // finish'siz düşürülen kare hiçbir şey çizmez; içerik kareler arasında korunur.
    gpu.frame(&t).unwrap().fill(FULL, 0xffff_ffff, &[FULL]);
    let mut f = gpu.frame(&t).unwrap();
    assert_eq!(diff(&f.read_pixels(FULL), &cpu(|_| {})), 0);
    f.finish().unwrap();
}

#[test]
fn drop_order_and_several_gpus() {
    let (mut a, mut b) = (gpu!(), gpu!());
    let data = noise(32, 32, 1);
    let img = image(&data, 32, 32, Format::Xrgb8888);
    let (ta, tb) = (target(&mut a), target(&mut b));
    let (xa, xb) = (load(&mut a, &img), load(&mut b, &img));
    let src = (0.0, 0.0, 32.0, 32.0);
    let dst = Rect::new(0, 0, 32, 32);
    assert!(a.frame(&tb).is_err(), "yabancı hedef");
    // Kare sürerken düşürülen doku ve öbür bağlamda araya giren düşürme.
    let mut f = a.frame(&ta).unwrap();
    f.image(&xa, src, dst, Transform::Normal, 1.0, &[], &[FULL]);
    f.image(&xb, src, Rect::new(40, 0, 32, 32), Transform::Normal, 1.0, &[], &[FULL]);
    drop(xa);
    drop(xb);
    assert_eq!(diff(&f.read_pixels(dst), &data), 0);
    f.finish().unwrap();
    // Gpu, kaynaklarından önce gider.
    let xb = load(&mut b, &img);
    drop(b);
    drop(tb);
    drop(xb);
    // Silinen doku adı yeniden kullanılınca önbellek yanıltmamalı.
    for seed in 0..5 {
        let data = noise(32, 32, seed);
        let x = load(&mut a, &image(&data, 32, 32, Format::Xrgb8888));
        let mut f = a.frame(&ta).unwrap();
        f.image(&x, src, dst, Transform::Normal, 1.0, &[], &[FULL]);
        assert_eq!(diff(&f.read_pixels(dst), &data), 0);
    }
}

#[test]
fn gles2_path() {
    let Some(mut gpu) = open_es(2) else { return };
    // Sürücü ES2 istense de 3.x verebilir; ES2'de olmayabilen özellikler elle kapatılır.
    let ctx = std::rc::Rc::get_mut(&mut gpu.ctx).unwrap();
    ctx.caps.row_length = false;
    ctx.caps.read_bgra = false;
    ctx.caps.fence = false;
    let t = target(&mut gpu);
    let data = noise(160, 100, 4);
    let img = image(&data, 160, 100, Format::Argb8888);
    let mut tex = Some(load(&mut gpu, &img));
    gpu.upload(&mut tex, &img, &[Rect::new(5, 5, 50, 50)]).unwrap();
    assert!(gpu.upload(&mut None, &image(&data, 160, 100, Format::Argb2101010), &[]).is_err());
    let op = Op {
        src: (0.0, 0.0, 160.0, 100.0),
        dst: Rect::new(0, 0, 120, 75),
        tr: Transform::Normal,
        alpha: 1.0,
        opaque: &[],
        clip: &[FULL],
    };
    let (got, want) = both(&mut gpu, &t, &img, &op);
    assert!(diff(&got, &want) <= 3);
    assert!(gpu.frame(&t).unwrap().finish().unwrap().is_none());
}

/// Elle: `cargo test -p jw-gpu -- --ignored --nocapture`. Öbür GPU'larda ayrılan tamponların alınması;
/// uymayan modifier temiz bir `Err` olmalı.
#[test]
#[ignore = "bütün GPU'ları uyandırır"]
fn buffers_from_other_gpus() {
    let mut gpu = gpu!();
    let out = target(&mut gpu);
    for node in nodes() {
        let mut other = match Gpu::open(None, Some(&node)) {
            Ok(o) => o,
            Err(e) => {
                println!("{}: {e}", node.display());
                continue;
            }
        };
        println!("{}: {}", node.display(), other.describe());
        for mods in [vec![], vec![MOD_LINEAR], vec![MOD_INVALID]] {
            let t = match other.create_target(W, H, &[(XRGB8888, mods.clone())]) {
                Ok(t) => t,
                Err(e) => {
                    println!("  {mods:x?}: ayrılamadı: {e}");
                    continue;
                }
            };
            let mut f = other.frame(&t).unwrap();
            f.fill(FULL, BG, &[FULL]);
            f.border(FULL, 9, 0xffff_8040, &[FULL]);
            let own = f.read_pixels(FULL);
            f.finish().unwrap();
            match gpu.import_dmabuf(t.dmabuf()) {
                Err(e) => println!("  mod {:#x}: {e}", t.dmabuf().modifier),
                Ok(tex) => {
                    let mut f = gpu.frame(&out).unwrap();
                    let src = (0.0, 0.0, W as f64, H as f64);
                    f.image(&tex, src, FULL, Transform::Normal, 1.0, &[], &[FULL]);
                    let d = diff(&f.read_pixels(FULL), &own);
                    println!("  mod {:#x}: içe aktarıldı, en büyük fark {d}", t.dmabuf().modifier);
                }
            }
        }
    }
    assert!(!gpu.is_lost());
}

#[test]
fn opaque_region_is_a_true_copy() {
    let mut gpu = gpu!();
    let t = target(&mut gpu);
    let data = noise(W, H, 11);
    let img = image(&data, W, H, Format::Argb8888);
    let region = Region::from_rects(&[Rect::new(20, 20, 60, 40), Rect::new(60, 40, 90, 60)]);
    let op = Op {
        src: (0.0, 0.0, W as f64, H as f64),
        dst: FULL,
        tr: Transform::Normal,
        alpha: 1.0,
        opaque: region.rects(),
        clip: &[Rect::new(0, 0, 100, H), Rect::new(100, 0, 100, 77)],
    };
    let (got, want) = both(&mut gpu, &t, &img, &op);
    assert!(diff(&got, &want) <= 1);
    for (i, (g, s)) in got.chunks(4).zip(data.chunks(4)).enumerate() {
        let (x, y) = (i as i32 % W, i as i32 / W);
        if region.contains(x, y) && op.clip.iter().any(|c| c.contains(x, y)) {
            assert_eq!(g[..3], s[..3]);
        }
    }
}

#[test]
fn lost_context_is_reported() {
    let mut gpu = gpu!();
    let t = target(&mut gpu);
    let data = noise(8, 8, 1);
    let img = image(&data, 8, 8, Format::Xrgb8888);
    let mut tex = Some(load(&mut gpu, &img));
    let ctx = gpu.ctx.clone();
    let mut f = gpu.frame(&t).unwrap();
    f.fill(FULL, BG, &[FULL]);
    // Gerçek GPU sıfırlaması kışkırtılmaz; yalnızca bayrak yolu sınanır.
    ctx.lost.set(true);
    assert!(f.read_pixels(FULL).is_empty());
    assert!(f.finish().is_err());
    assert!(gpu.is_lost());
    assert!(gpu.frame(&t).is_err());
    assert!(gpu.create_target(W, H, &[]).is_err());
    assert!(gpu.import_dmabuf(t.dmabuf()).is_err());
    assert!(gpu.upload(&mut tex, &img, &[]).is_err());
}

/// Konum hesabının hassasiyeti ekran boyutunda da yetmeli (16 bit kayan nokta büyük koordinatlarda kayar).
#[test]
fn full_size_copy_is_exact() {
    let mut gpu = gpu!();
    let (w, h) = (2560, 1600);
    let t = gpu.create_target(w, h, &[]).unwrap();
    let data = noise(w, h, 6);
    let tex = load(&mut gpu, &image(&data, w, h, Format::Xrgb8888));
    let full = Rect::new(0, 0, w, h);
    let mut f = gpu.frame(&t).unwrap();
    f.image(&tex, (0.0, 0.0, w as f64, h as f64), full, Transform::Normal, 1.0, &[], &[full]);
    assert_eq!(diff(&f.read_pixels(full), &data), 0);
}

use jw_render::cursor::{parse, Theme};
use jw_render::png;
use std::path::PathBuf;

/// (nominal boyut, w, h, gecikme, dolgu) karelerinden Xcursor dosyası üretir.
fn xcursor(images: &[(u32, u32, u32, u32, u8)]) -> Vec<u8> {
    let mut toc = Vec::new();
    let mut body = Vec::new();
    let base = 16 + images.len() * 12;
    for (size, w, h, delay, fill) in images {
        for v in [0xfffd0002, *size, (base + body.len()) as u32] {
            toc.extend(v.to_le_bytes());
        }
        for v in [36, 0xfffd0002, *size, 1, *w, *h, 1, 2, *delay] {
            body.extend(v.to_le_bytes());
        }
        body.extend(vec![*fill; (w * h * 4) as usize]);
    }
    let mut out = b"Xcur".to_vec();
    for v in [16, 0x10000, images.len() as u32] {
        out.extend(v.to_le_bytes());
    }
    [out, toc, body].concat()
}

#[test]
fn nearest_size_and_animation() {
    let f = xcursor(&[(24, 4, 4, 50, 1), (24, 4, 4, 30, 2), (48, 8, 8, 0, 3)]);
    let c = parse(&f, 30).unwrap();
    assert_eq!((c.frames.len(), c.frames[0].hot_x, c.frames[0].hot_y), (2, 1, 2));
    assert_eq!(c.frame_at(0), (&c.frames[0], Some(50)));
    assert_eq!(c.frame_at(80 * 7 + 60), (&c.frames[1], Some(20)));
    assert_eq!(parse(&f, 36).unwrap().frames[0].w, 8); // eşit uzaklıkta büyük olan
    assert_eq!(parse(&f, 300).unwrap().frame_at(9).1, None);
}

#[test]
fn corrupt_files_never_panic() {
    let f = xcursor(&[(24, 4, 4, 50, 1), (32, 5, 3, 30, 2)]);
    for n in 0..f.len() {
        parse(&f[..n], 24);
    }
    for i in 0..f.len().min(120) {
        for v in [0, 1, 0x7f, 0x80, 0xff] {
            let mut g = f.clone();
            g[i] = v;
            parse(&g, 24);
            g[i | 3] = 0xff;
            parse(&g, 24);
        }
    }
}

#[test]
fn inheritance_aliases_and_fallback() {
    let root = std::env::temp_dir().join(format!("jw-render-{}", std::process::id()));
    let put = |p: &str, d: &[u8]| {
        let p = root.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, d).unwrap();
    };
    put("a/child/index.theme", b"[Icon Theme]\nName=x\nInherits = loop, parent\n");
    put("a/loop/index.theme", b"[Icon Theme]\nInherits=child\n");
    put("b/child/cursors/hand2", &xcursor(&[(24, 2, 2, 0, 1)]));
    put("b/parent/cursors/xterm", &xcursor(&[(24, 3, 3, 0, 1)]));
    put("b/parent/cursors/left_ptr", &xcursor(&[(24, 5, 5, 0, 1)]));
    put("b/parent/cursors/watch", b"bozuk");
    let paths: Vec<PathBuf> = vec![root.join("a"), root.join("b")];
    let mut t = Theme::load_from(&paths, "child", 24);
    let mut w = |s: &str| t.get(s).map(|c| c.frames[0].w);
    assert_eq!(w("pointer"), Some(2));
    assert_eq!(w("text"), Some(3));
    assert_eq!(w("ibeam"), Some(3)); // eski ad -> grup
    assert_eq!(w("wait"), Some(5)); // bozuk dosya -> tema oku
    assert_eq!(w("../../etc/passwd"), Some(5));
    assert_eq!(w("none"), None);
    // Hiç tema yoksa gömülü ok.
    let mut t = Theme::load_from(&[], "yok", 48);
    let c = t.get("default").unwrap();
    assert_eq!((c.frames[0].w, c.frames[0].h, c.frames[0].pixels.len()), (24, 34, 24 * 34 * 4));
    std::fs::remove_dir_all(&root).unwrap();
}

/// Makinedeki temayı gösterir: `cargo test -p jw-render -- --ignored --nocapture system_theme`
#[test]
#[ignore]
fn system_theme() {
    let shapes = [
        "default", "context-menu", "help", "pointer", "progress", "wait", "cell", "crosshair", "text", "vertical-text",
        "alias", "copy", "move", "no-drop", "not-allowed", "grab", "grabbing", "e-resize", "n-resize", "ne-resize",
        "nw-resize", "s-resize", "se-resize", "sw-resize", "w-resize", "ew-resize", "ns-resize", "nesw-resize",
        "nwse-resize", "col-resize", "row-resize", "all-scroll", "zoom-in", "zoom-out", "dnd-ask", "all-resize",
    ];
    for name in ["default"] {
        let mut t = Theme::load(name, 36);
        let arrow = t.get("default").unwrap().clone();
        for s in shapes {
            let c = t.get(s).unwrap();
            let f = &c.frames[0];
            let same = if *c == arrow { " (= ok)" } else { "" };
            println!("{name} {s}: {}x{} nokta {},{} kare {}{same}", f.w, f.h, f.hot_x, f.hot_y, c.frames.len());
        }
    }
}

/// Gerçek çözücüyle (python zlib) piksel piksel karşılaştırır; python3 yoksa atlanır.
#[test]
fn png_decodes_with_python() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    const SCRIPT: &str = r#"
import sys, struct, zlib
d = sys.stdin.buffer.read()
n = struct.unpack('<I', d[:4])[0]
png, raw = d[4:4+n], d[4+n:]
assert png[:8] == b'\x89PNG\r\n\x1a\n'
p, idat = 8, b''
while p < len(png):
    l = struct.unpack('>I', png[p:p+4])[0]; k = png[p+4:p+8]; c = png[p+8:p+8+l]
    assert zlib.crc32(k + c) == struct.unpack('>I', png[p+8+l:p+12+l])[0]
    if k == b'IHDR': w, h = struct.unpack('>II', c[:8]); assert c[8:] == b'\x08\x06\0\0\0'
    if k == b'IDAT': idat += c
    p += 12 + l
assert k == b'IEND' and p == len(png)
s = zlib.decompress(idat); L = w * 4; assert len(s) == (L + 1) * h
prev = bytes(L); out = b''
for y in range(h):
    f = s[y*(L+1)]; r = bytearray(s[y*(L+1)+1:(y+1)*(L+1)])
    if f == 1:
        for i in range(4, L): r[i] = (r[i] + r[i-4]) & 255
    elif f == 2:
        for i in range(L): r[i] = (r[i] + prev[i]) & 255
    else: assert f == 0
    out += r; prev = r
assert out == raw
"#;
    let mut x = 1u32;
    let mut rnd = move || {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        (x >> 24) as u8
    };
    let (w, h) = (301usize, 170usize);
    let noise: Vec<u8> = (0..w * h * 4).map(|_| rnd()).collect();
    let flat = vec![0x33; w * h * 4];
    let ui: Vec<u8> = (0..w * h).flat_map(|i| [(i / 40) as u8, (i % w / 9) as u8, ((i / w) % 17) as u8 * 15, 255]).collect();
    for (name, d) in [("gürültü", noise), ("düz", flat), ("arayüz", ui)] {
        let p = png::encode(&d, w as u32, h as u32);
        println!("{name}: {} -> {} bayt", d.len(), p.len());
        let Ok(mut c) = Command::new("python3").args(["-I", "-c", SCRIPT]).stdin(Stdio::piped()).spawn() else {
            eprintln!("python3 yok, atlandı");
            return;
        };
        let input = [&(p.len() as u32).to_le_bytes()[..], &p, &d].concat();
        c.stdin.take().unwrap().write_all(&input).unwrap();
        assert!(c.wait().unwrap().success(), "{name}");
    }
}

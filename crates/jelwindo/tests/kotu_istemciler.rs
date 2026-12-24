//! Bozuk ve kötü niyetli istemciler: sunucu ayakta kalmalı, başka istemci çalışmayı sürdürmeli.

mod common;
use common::*;
use jw_wire::proto::*;
use jw_wire::Arg;
use std::fs::File;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

/// Ham bayt gönderir, sunucunun bağlantıyı kapatmasını bekler.
fn raw(s: &Srv, bytes: &[u8]) {
    let mut k = s.connect_raw();
    k.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let _ = k.write_all(bytes);
    let mut buf = [0; 4096];
    loop {
        match k.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => break,
            Err(e) => panic!("bozuk istemci koparılmadı ({:02x?}): {e}", &bytes[..bytes.len().min(16)]),
        }
    }
    s.assert_alive();
}
fn msg(obj: u32, op: u16, size: u16, body: &[u8]) -> Vec<u8> {
    let mut v = obj.to_le_bytes().to_vec();
    v.extend(((size as u32) << 16 | op as u32).to_le_bytes());
    v.extend(body);
    v
}

#[test]
fn malformed_messages() {
    let s = Srv::start();
    let good = s.client();
    let w = s.window(&good, "iyi", 0x00ffff);
    raw(&s, &msg(1, 0, 4, &[])); // boyut < 8
    raw(&s, &msg(1, 0, 0, &[]));
    raw(&s, &msg(1, 0, 13, &[0; 5])); // 4'ün katı değil
    raw(&s, &msg(1, 0, 8, &[])); // eksik değer
    raw(&s, &msg(1, 99, 12, &[3, 0, 0, 0])); // olmayan istek
    raw(&s, &msg(777, 0, 8, &[])); // olmayan nesne
    raw(&s, &msg(0, 0, 8, &[])); // boş nesne
    raw(&s, &msg(1, 1, 12, &1u32.to_le_bytes())); // kullanılan kimlik
    raw(&s, &msg(1, 1, 12, &0xff00_0001u32.to_le_bytes())); // sunucu aralığından kimlik
    raw(&s, &[0xff; 4096]);
    s.sync(&good);
    assert!(good.drawn(w).is_some() && s.rect("iyi").is_some());
    s.assert_healthy();
}

#[test]
fn random_garbage() {
    let s = Srv::start();
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    for _ in 0..200 {
        // Geçerli bir registry bağlantısının ardından rastgele içerikli iletiler.
        let mut b = msg(1, 1, 12, &2u32.to_le_bytes());
        for _ in 0..rnd() % 20 {
            let n = (rnd() % 12) as usize * 4;
            let body: Vec<u8> = (0..n).map(|_| if rnd() % 3 == 0 { rnd() as u8 } else { 0 }).collect();
            b.extend(msg((rnd() % 4) as u32, (rnd() % 3) as u16, 8 + n as u16, &body));
        }
        let mut k = s.connect_raw();
        let _ = k.write_all(&b);
    }
    s.assert_healthy();
}

#[test]
fn bad_objects_and_buffers() {
    let s = Srv::start();
    let surf = &wl_surface::INTERFACE;
    let attach = |b: u32| [Arg::Object(b), Arg::Int(0), Arg::Int(0)];

    // Hiç var olmamış ve türü yanlış tampon: protokol hatası.
    for kind in 0..2 {
        let c = s.client();
        let w = s.window(&c, "k", 0x808080);
        let bad = if kind == 0 { 60_000 } else { c.role(w) };
        c.req(w, surf, wl_surface::req::ATTACH, &attach(bad));
        c.commit(w);
        s.wait("hatalı istemci koparılsın", || c.is_closed());
        assert!(c.has(1, "error"));
        s.wait("penceresi kapansın", || s.rect("k").is_none());
    }
    // attach + yok et + commit: ölümcül olmak zorunda değil, sunucuyu da düşürmemeli.
    let c = s.client();
    let w = s.window(&c, "k", 0x808080);
    let b = c.solid(50, 50, 0xffffff);
    c.req(w, surf, wl_surface::req::ATTACH, &attach(b));
    c.req(b, &wl_buffer::INTERFACE, wl_buffer::req::DESTROY, &[]);
    c.commit(w);
    s.idle(50);
    s.assert_healthy();
    s.kill_client(c);

    // Havuzun dışına taşan ve anlamsız boyutlu tamponlar.
    let m = i32::MAX;
    for (off, w, h, stride) in [(0, 100, 100, 400), (-4, 1, 1, 4), (0, -1, 10, 40), (0, 0, 0, 0), (0, m, m, m), (m, 1, 1, 4), (0, 10, 10, 4)] {
        let c = s.client();
        let fd = jw_sys::memfd("kucuk", &[0; 4096], false).unwrap();
        c.buffer(&fd, 4096, off, w, h, stride);
        s.wait("geçersiz tampon reddedilsin", || c.is_closed());
    }
    s.assert_healthy();
}

#[test]
fn truncated_shm_pool() {
    let s = Srv::start();
    let c = s.client();
    let w = s.window(&c, "k", 0x808080);
    let (bw, bh) = c.drawn(w).unwrap();
    for _ in 0..3 {
        let len = bw * bh * 4;
        let fd = jw_sys::memfd("kes", &vec![0xff; len as usize], false).unwrap();
        let b = c.buffer(&fd, len, 0, bw, bh, bw * 4);
        File::from(fd).set_len(0).unwrap();
        c.attach(w, b, bw, bh);
        s.idle(50);
        s.assert_alive();
    }
    s.kill_client(c);
    s.assert_healthy();
}

#[test]
fn client_that_never_reads() {
    let s = Srv::start();
    let good = s.client();
    s.window(&good, "iyi", 0x00ffff);
    // Yanıtı büyük istek yağmuru: her get_registry tüm global listesini döndürür. Hiç okunmaz.
    let mut k = s.connect_raw();
    k.set_write_timeout(Some(Duration::from_millis(200))).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    let mut id = 2u32;
    let mut cut = false;
    while Instant::now() < end && !cut {
        let mut b = Vec::new();
        for _ in 0..500 {
            b.extend(msg(1, 1, 12, &id.to_le_bytes()));
            id += 1;
        }
        // Yazma zaman aşımı yarım ileti bırakır; bu da kabul edilen bir kötü davranıştır.
        cut = k.write_all(&b).is_err();
    }
    s.assert_alive();
    assert!(cut, "okumayan istemci ne koparıldı ne de yavaşlatıldı");
    drop(k);
    s.sync(&good);
    s.assert_healthy();
}

#[test]
fn disconnects_at_every_stage() {
    let s = Srv::start();
    let c = s.client();
    c.with(|i| i.auto = false);
    let w = c.toplevel("yarim", 0);
    s.wait("configure", || c.has(c.xdg_surface(w), "configure"));
    s.kill_client(c); // onaylamadan gider

    let c = s.client();
    s.window(&c, "k", 0x808080);
    c.with(|i| i.auto = false);
    s.window(&s.client(), "l", 0x404040); // k yeni boyut alır, yanıt vermez
    s.kill_client(c); // yerleşim beklerken gider
    s.wait("kopanın penceresi kapansın", || s.rect("k").is_none());

    for _ in 0..50 {
        let c = s.client();
        c.toplevel("hizli", 0x111111);
        c.pump();
        s.kill_client(c);
    }
    s.wait("hepsi temizlensin", || s.json("clients").arr().len() == 1);
    s.assert_healthy();
}

#[test]
fn unresponsive_client_does_not_block_layout() {
    let s = Srv::start();
    let c = s.client();
    s.window(&c, "donuk", 0x808080);
    c.with(|i| i.auto = false);
    let c2 = s.client();
    let w = s.window(&c2, "canli", 0x00ffff);
    s.wait("canlı pencere yerleşsin", || s.settled(&c2, w, "canli"));
    let r = s.rect("canli").unwrap();
    s.wait_pixel(r.0 + 5, r.1 + 5, 0x00ffff, "yanıtsız istemci beklenmemeli");
}

#[test]
fn thousands_of_objects() {
    let s = Srv::start();
    let good = s.client();
    s.window(&good, "iyi", 0x00ffff);
    let c = s.client();
    for n in 0..20_000 {
        c.surface();
        if n % 500 == 0 {
            s.pump();
        }
    }
    s.sync(&good);
    for n in 0..100 {
        c.toplevel(&format!("cok{n}"), 0x303030);
    }
    s.wait("100 pencere", || c.is_closed() || s.json("clients").arr().len() == 101);
    s.kill_client(c);
    s.wait("temizlik", || s.json("clients").arr().len() == 1);
    s.assert_healthy();
}

#[test]
fn protocol_misuse_is_isolated() {
    let s = Srv::start();
    // Aynı yüzeye iki rol
    let c = s.client();
    let w = s.window(&c, "k", 0x808080);
    let l = c.obj(&zwlr_layer_surface_v1::INTERFACE);
    let shell = c.global(&zwlr_layer_shell_v1::INTERFACE);
    let args = [Arg::NewId(l), Arg::Object(w), Arg::Object(0), Arg::Uint(2), Arg::Str(Some("x".into()))];
    c.req(shell, &zwlr_layer_shell_v1::INTERFACE, zwlr_layer_shell_v1::req::GET_LAYER_SURFACE, &args);
    s.wait("rol hatası", || c.is_closed());
    // Gönderilmemiş configure'u onaylamak
    let c = s.client();
    let w = s.window(&c, "k2", 0x808080);
    c.req(c.xdg_surface(w), &xdg_surface::INTERFACE, xdg_surface::req::ACK_CONFIGURE, &[Arg::Uint(0xdead_beef)]);
    s.wait("seri hatası", || c.is_closed());
    // Kilit sahibi olmayan istemcinin kilidi açması mümkün değil: `locked` gelmeden unlock hatadır.
    let owner = s.client();
    let (lock, _) = owner.lock(0x00ff00);
    s.wait("kilit", || owner.has(lock, "locked"));
    let thief = s.client();
    let (l2, _) = thief.lock(0xff0000);
    s.wait("ikinci kilit reddedilsin", || thief.has(l2, "finished"));
    thief.unlock(l2);
    s.wait("hırsız koparılsın", || thief.is_closed());
    assert!(s.json("locked").get("locked").truthy(), "oturum kilitli kalmalı");
    owner.unlock(lock);
    s.wait("kilit açılsın", || !s.json("locked").get("locked").truthy());
    s.assert_healthy();
}

/// Hedef boyut yokken kesirli kaynak boyutu `bad_size`; hedef varsa ya da boyut tam sayıysa geçerlidir.
#[test]
fn fractional_viewport_source_needs_a_destination() {
    let s = Srv::start();
    let vp = &wp_viewport::INTERFACE;
    for (size, dst, bad) in [(10.5, false, true), (10.5, true, false), (10.0, false, false)] {
        let c = s.client();
        let w = s.window(&c, "v", 0x808080);
        let v = c.obj(vp);
        let m = c.global(&wp_viewporter::INTERFACE);
        c.req(m, &wp_viewporter::INTERFACE, wp_viewporter::req::GET_VIEWPORT, &[Arg::NewId(v), Arg::Object(w)]);
        c.req(v, vp, wp_viewport::req::SET_SOURCE, &[0.5, 0.0, size, 10.0].map(Arg::fixed));
        if dst {
            c.req(v, vp, wp_viewport::req::SET_DESTINATION, &[Arg::Int(20), Arg::Int(20)]);
        }
        c.commit(w);
        if bad {
            s.wait("bad_size", || c.is_closed());
            let e = c.last(1, "error", |e| (e.u(0), e.u(1)));
            assert_eq!(e, Some((v, wp_viewport::error::BAD_SIZE)));
        } else {
            s.sync(&c);
            assert!(!c.is_closed());
            s.kill_client(c);
        }
        s.wait("pencere kapansın", || s.rect("v").is_none());
    }
    s.assert_healthy();
}

fn subsurface(c: &Client, s: u32, parent: u32) -> u32 {
    let m = c.global(&wl_subcompositor::INTERFACE);
    let o = c.obj(&wl_subsurface::INTERFACE);
    let args = [Arg::NewId(o), Arg::Object(s), Arg::Object(parent)];
    c.req(m, &wl_subcompositor::INTERFACE, wl_subcompositor::req::GET_SUBSURFACE, &args);
    o
}

/// Eşzamanlı alt yüzey zinciri kök commit'inde özyinelemeyle uygulanır; sınırsız derinlik yığını taşırıyordu.
#[test]
fn deep_subsurface_chains() {
    let s = Srv::start();
    let make = |c: &Client, n: usize, down: bool| {
        let v: Vec<u32> = (0..n).map(|_| c.surface()).collect();
        let link = |i: usize| {
            subsurface(c, v[i + 1], v[i]);
            if i % 500 == 0 {
                s.pump();
            }
        };
        if down { (0..n - 1).for_each(link) } else { (0..n - 1).rev().for_each(link) }
        // Her birinin saklı durumu olsun; kök en son.
        v.iter().rev().for_each(|k| c.commit(*k));
        v
    };
    for down in [true, false] {
        let c = s.client();
        make(&c, 30_000, down);
        s.wait("derin zincir reddedilsin", || c.is_closed());
        assert_eq!(c.last(1, "error", |e| e.u(1)), Some(wl_subcompositor::error::BAD_PARENT));
    }
    // Olağan derinlik geçerli; ama uçları birleştirip halka yapılamaz.
    let c = s.client();
    let v = make(&c, 64, false);
    s.sync(&c);
    subsurface(&c, v[0], v[63]);
    s.wait("halka reddedilsin", || c.is_closed());
    s.assert_healthy();
}

/// Pencere, popup, katman ve boşta nesnelerinin listeleri taranır: 40 bin popup'ı yıkmak oturumu 7 sn donduruyordu.
#[test]
fn too_many_windows_popups_layers_and_idle_objects() {
    use ext_idle_notifier_v1::{INTERFACE as N, req::GET_IDLE_NOTIFICATION};
    use zwp_idle_inhibit_manager_v1::{INTERFACE as I, req::CREATE_INHIBITOR};
    let s = Srv::start();
    let good = s.client();
    s.window(&good, "iyi", 0x00ffff);
    for kind in 0..5 {
        let c = s.client();
        // Yanıt verilmez: pencereler eşlenmeden kalır.
        c.with(|i| i.auto = false);
        let first = if kind == 1 { c.toplevel("k", 0) } else { c.surface() };
        let mut top = first;
        let mut add = |c: &Client| match kind {
            0 => _ = c.toplevel("k", 0),
            1 => top = c.popup(top, (0, 0, 1, 1), (10, 10), 0, None, 0),
            2 => _ = c.layer("k", 1, 0, (10, 10), 0, 0, 0),
            3 => {
                let (m, seat, o) = (c.global(&N), c.global(&wl_seat::INTERFACE), c.obj(&ext_idle_notification_v1::INTERFACE));
                c.req(m, &N, GET_IDLE_NOTIFICATION, &[Arg::NewId(o), Arg::Uint(100_000), Arg::Object(seat)]);
            }
            _ => {
                let (m, o) = (c.global(&I), c.obj(&zwp_idle_inhibitor_v1::INTERFACE));
                c.req(m, &I, CREATE_INHIBITOR, &[Arg::NewId(o), Arg::Object(first)]);
            }
        };
        (0..1000).for_each(|_| add(&c));
        s.sync(&c);
        assert!(!c.is_closed(), "{kind}: 1000 tanesi olağan sayılmalı");
        (0..100).for_each(|_| add(&c));
        s.wait("sınırı aşan koparılsın", || c.is_closed());
        assert_eq!(c.last(1, "error", |e| e.u(1)), Some(wl_display::error::NO_MEMORY), "{kind}");
        s.kill_client(c);
    }
    s.sync(&good);
    s.assert_healthy();
}

/// configure onaylanmadan tampon bağlamak hatadır; o tamponun eşlemesi istemciyle birlikte gitmeli.
#[test]
fn rejected_commit_does_not_leak_its_buffer() {
    let s = Srv::start();
    let maps = || std::fs::read_to_string(format!("/proc/{}/maps", s.pid())).unwrap().matches("memfd:test").count();
    for _ in 0..5 {
        let c = s.client();
        c.with(|i| i.auto = false);
        let w = c.toplevel("erken", 0);
        c.attach(w, c.solid(10, 10, 0), 10, 10);
        s.wait("erken tampon reddedilsin", || c.is_closed());
        s.kill_client(c);
    }
    s.wait("havuzlar bırakılsın", || maps() == 0);
    s.assert_healthy();
}

/// Uygulanmadan yok edilen eşzamanlı alt yüzeyin frame ve sunum nesneleri istemcide de sunucuda da kalıyordu.
#[test]
fn destroyed_subsurface_releases_its_cached_callbacks() {
    let s = Srv::start();
    let c = s.client();
    let w = s.window(&c, "k", 0x808080);
    let k = c.surface();
    let o = subsurface(&c, k, w);
    let (cb, fb) = (c.obj(&wl_callback::INTERFACE), c.obj(&wp_presentation_feedback::INTERFACE));
    c.req(k, &wl_surface::INTERFACE, wl_surface::req::FRAME, &[Arg::NewId(cb)]);
    let p = c.global(&wp_presentation::INTERFACE);
    c.req(p, &wp_presentation::INTERFACE, wp_presentation::req::FEEDBACK, &[Arg::Object(k), Arg::NewId(fb)]);
    c.commit(k);
    c.req(o, &wl_subsurface::INTERFACE, wl_subsurface::req::DESTROY, &[]);
    c.req(k, &wl_surface::INTERFACE, wl_surface::req::DESTROY, &[]);
    s.sync(&c);
    assert!(c.has(fb, "discarded"));
    let freed = |id| c.with(|i| i.events.iter().any(|e| e.name == "delete_id" && e.u(0) == id));
    assert!(freed(cb) && freed(fb), "istemci kimlikleri yeniden kullanamaz");
}

#[test]
fn extreme_surface_offsets() {
    let s = Srv::start();
    let c = s.client();
    let p = c.pointer();
    let w = s.window(&c, "k", 0x808080);
    let r = s.rect("k").unwrap();
    s.point(r.0 + 20, r.1 + 20);
    s.wait("fare girsin", || c.has(p, "enter"));
    let serial = c.last(p, "enter", |e| e.u(0)).unwrap();
    let cur = c.surface();
    for (x, y) in [(i32::MAX, i32::MAX), (i32::MIN, i32::MIN), (i32::MAX - 100, 0), (7, i32::MIN + 5)] {
        // İç içe iki alt yüzey ve imleç aynı uç değerle.
        let (k, k2) = (c.surface(), c.surface());
        for (k, o) in [(k2, subsurface(&c, k2, k)), (k, subsurface(&c, k, w))] {
            c.req(o, &wl_subsurface::INTERFACE, wl_subsurface::req::SET_POSITION, &[Arg::Int(x), Arg::Int(y)]);
            c.attach(k, c.solid(50, 50, 0xffffff), 50, 50);
        }
        c.commit(w);
        let args = [Arg::Uint(serial), Arg::Object(cur), Arg::Int(y), Arg::Int(x)];
        c.req(p, &wl_pointer::INTERFACE, wl_pointer::req::SET_CURSOR, &args);
        c.req(cur, &wl_surface::INTERFACE, wl_surface::req::OFFSET, &[Arg::Int(x), Arg::Int(y)]);
        c.attach(cur, c.solid(16, 16, 0xffffff), 16, 16);
        s.sync(&c);
        s.point(r.0 + 30, r.1 + 30);
        s.idle(30);
    }
    assert!(!c.is_closed());
    s.assert_healthy();
}

/// 64 megapiksellik tamponu 16x16 imlece küçültmek her commit'te sunucuyu 300 ms tutuyordu.
#[test]
fn huge_cursor_buffer_is_not_resampled() {
    let s = Srv::start();
    let c = s.client();
    let p = c.pointer();
    s.window(&c, "k", 0x808080);
    let r = s.rect("k").unwrap();
    s.point(r.0 + 20, r.1 + 20);
    s.wait("fare girsin", || c.has(p, "enter"));
    let serial = c.last(p, "enter", |e| e.u(0)).unwrap();
    let k = c.surface();
    let (m, v) = (c.global(&wp_viewporter::INTERFACE), c.obj(&wp_viewport::INTERFACE));
    c.req(m, &wp_viewporter::INTERFACE, wp_viewporter::req::GET_VIEWPORT, &[Arg::NewId(v), Arg::Object(k)]);
    c.req(v, &wp_viewport::INTERFACE, wp_viewport::req::SET_DESTINATION, &[Arg::Int(16), Arg::Int(16)]);
    c.req(p, &wl_pointer::INTERFACE, wl_pointer::req::SET_CURSOR, &[Arg::Uint(serial), Arg::Object(k), Arg::Int(0), Arg::Int(0)]);
    // Seyrek dosya: okunsa da yalnızca boş sayfa eşlenir.
    let (bw, bh) = (16384, 4096);
    let f = File::from(jw_sys::memfd("dev", &[], false).unwrap());
    f.set_len(bw as u64 * bh as u64 * 4).unwrap();
    let b = c.buffer(&f.into(), bw * bh * 4, 0, bw, bh, bw * 4);
    s.sync(&c);
    let t = Instant::now();
    for _ in 0..10 {
        c.attach(k, b, 16, 16);
        s.sync(&c);
    }
    assert!(!c.is_closed());
    assert!(t.elapsed() < Duration::from_secs(1), "10 commit {:?} sürdü", t.elapsed());
}

/// Kip, ölçek ya da konum değişince eski ekran tamponları arka uca geri verilmeli. İç içe sunucuda bunlar dışarıdakinin
/// tuttuğu dmabuf'lardır; KMS'te sızan her takım ekran boyunda video belleğidir.
#[test]
fn output_changes_do_not_leak_framebuffers() {
    if std::env::var("JW_TEST_RENDERER").as_deref() != Ok("gpu") {
        return;
    }
    let host = Srv::start();
    let conf = |scale: f64| config("", "").replace("scale = 1.0", &format!("scale = {scale}"));
    assert_ne!(conf(1.0), conf(1.5), "ayardaki ölçek satırı bulunamadı");
    let s = Srv::with_env(&conf(1.0), &["--backend", "nested"], &[("WAYLAND_DISPLAY", host.display.to_str().unwrap())]);
    let held = || {
        let fds = std::fs::read_dir(format!("/proc/{}/fd", host.pid())).unwrap().flatten();
        fds.filter(|f| std::fs::read_link(f.path()).is_ok_and(|l| l.to_string_lossy().contains("dmabuf"))).count()
    };
    s.wait("ilk kareler", || held() > 0);
    let step = |scale: f64| {
        s.write_config(&conf(scale));
        s.wait("ölçek", || s.ipc("j/monitors").contains(&format!("\"scale\": {scale},")));
        s.idle(100);
        held()
    };
    step(1.5);
    let first = step(1.0);
    for _ in 0..4 {
        step(1.5);
        step(1.0);
    }
    assert!(held() <= first + 1, "dışarıdaki sunucudaki dmabuf'lar {first} -> {}", held());
}

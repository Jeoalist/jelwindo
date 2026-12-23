//! Uçtan uca testler: döşeme, odak, tuşlar, katmanlar, popup, ayar yenileme, kilit, çıkış.

mod common;
use common::*;
use jw_wire::proto::{xdg_popup, xdg_positioner::constraint_adjustment as adj, xdg_toplevel, zwlr_layer_surface_v1 as ls};
use jw_wire::Arg;
use std::time::{Duration, Instant};

type R = (i32, i32, i32, i32);

/// Kenarlıkla birlikte kaplanan alan.
fn outer(r: R) -> R {
    grow(r, BORDER)
}
fn grow(r: R, d: i32) -> R {
    (r.0 - d, r.1 - d, r.2 + 2 * d, r.3 + 2 * d)
}
fn overlap(a: R, b: R) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}
fn center(r: R) -> (i32, i32) {
    (r.0 + r.2 / 2, r.1 + r.3 / 2)
}
const FULL: R = (EDGE, EDGE, W - 2 * EDGE, H - 2 * EDGE);

#[test]
fn one_window_fills_area_and_border_is_drawn() {
    let s = Srv::start();
    let c = s.client();
    let w = s.window(&c, "a", 0xff0000);
    assert_eq!(s.rect("a"), Some(FULL));
    assert_eq!(c.drawn(w), Some((FULL.2, FULL.3)));
    s.wait_pixel(100, 100, 0xff0000, "pencere içi");
    let shot = s.capture().unwrap();
    assert_eq!((shot.w, shot.h), (W, H));
    // Dört kenarda, kenarlığın hem ilk hem son pikseli.
    for d in 0..BORDER {
        for (x, y) in [(GAP_OUT + d, 300), (W - GAP_OUT - 1 - d, 300), (300, GAP_OUT + d), (300, H - GAP_OUT - 1 - d)] {
            assert_eq!(shot.at(x, y), ACTIVE, "kenarlık ({x},{y})");
        }
    }
    assert_eq!(shot.at(GAP_OUT - 1, 300), BACKGROUND, "boşluk");
    assert_eq!(shot.at(EDGE, EDGE), 0xff0000, "ilk içerik pikseli");
}

#[test]
fn tiles_without_overlap_and_reflows() {
    let s = Srv::start();
    let c = s.client();
    let apps = ["a", "b", "c", "d"];
    let mut wins = Vec::new();
    for n in 1..=4 {
        wins.push(s.window(&c, apps[n - 1], 0x202020 * n as u32));
        let open = &apps[..n];
        s.wait("herkes yeni boyutta", || open.iter().zip(&wins).all(|(a, w)| s.settled(&c, *w, a)));
        let r: Vec<R> = open.iter().map(|a| outer(s.rect(a).unwrap())).collect();
        for i in 0..n {
            let (x, y, w, h) = r[i];
            assert!(x >= GAP_OUT && y >= GAP_OUT && x + w <= W - GAP_OUT && y + h <= H - GAP_OUT, "{n}: taşma {r:?}");
            for j in 0..i {
                assert!(!overlap(grow(r[i], GAP_IN), grow(r[j], GAP_IN)), "{n}: çakışma ya da eksik boşluk {r:?}");
            }
        }
    }
    // İki pencere yan yana: genişlik + ara boşluk alanı tam doldurur.
    c.destroy_toplevel(wins.pop().unwrap());
    c.destroy_toplevel(wins.pop().unwrap());
    s.wait("iki pencere kalsın", || s.json("clients").arr().len() == 2);
    s.wait("yeniden yerleşsin", || apps.iter().zip(&wins).all(|(a, w)| s.settled(&c, *w, a)));
    let (a, b) = (outer(s.rect("a").unwrap()), outer(s.rect("b").unwrap()));
    assert_eq!(a.2 + b.2 + 2 * GAP_IN, W - 2 * GAP_OUT);
    assert_eq!((a.3, b.3), (H - 2 * GAP_OUT, H - 2 * GAP_OUT));
    // Biri kapanınca öbürü ekranı kaplar.
    c.destroy_toplevel(wins.pop().unwrap());
    s.wait("tek pencere", || s.rect("a") == Some(FULL) && s.settled(&c, wins[0], "a"));
}
#[test]
fn focus_by_motion_and_ipc() {
    let s = Srv::start();
    let c = s.client();
    s.window(&c, "a", 0xff0000);
    s.window(&c, "b", 0x00ffff);
    s.wait("yeni pencere odakta", || s.active() == "b");
    for app in ["a", "b", "a"] {
        let (x, y) = center(s.rect(app).unwrap());
        s.point(x, y);
        s.wait("fareyle odak", || s.active() == app);
    }
    s.ok("dispatch movefocus r");
    s.wait("IPC ile odak", || s.active() == "b");
    s.ok("dispatch focuswindow class:a");
    s.wait("seçiciyle odak", || s.active() == "a");
    let (a, b) = (s.rect("a").unwrap(), s.rect("b").unwrap());
    s.wait_pixel(a.0 - 1, 300, ACTIVE, "etkin kenarlık");
    s.wait_pixel(b.0 - 1, 300, INACTIVE, "etkin olmayan kenarlık");
}

#[test]
fn focus_by_click_only_when_not_following() {
    let g = format!("gaps_in = {GAP_IN}\ngaps_out = {GAP_OUT}\nborder_size = {BORDER}\nfocus_follows_mouse = false");
    let s = Srv::with(&config(&g, ""), &[]);
    let c = s.client();
    let p = c.pointer();
    s.window(&c, "a", 0xff0000);
    s.window(&c, "b", 0x00ffff);
    let (x, y) = center(s.rect("a").unwrap());
    s.point(x, y);
    s.idle(100);
    assert_eq!(s.active(), "b", "fare hareketi odağı değiştirmemeli");
    s.click();
    s.wait("tıklamayla odak", || s.active() == "a");
    s.wait("tıklama istemciye ulaşsın", || c.count(p, "button") == 2);
}

#[test]
fn keys_reach_only_focused_client() {
    let s = Srv::start();
    let (c1, c2) = (s.client(), s.client());
    let (k1, k2) = (c1.keyboard(), c2.keyboard());
    let w1 = s.window(&c1, "a", 0xff0000);
    s.wait("a odakta", || c1.kb_focus(k1) == Some(w1));
    assert!(c1.has(k1, "keymap") && c1.has(k1, "modifiers"));
    let w2 = s.window(&c2, "b", 0x00ffff);
    s.wait("odak b'ye geçsin", || c2.kb_focus(k2) == Some(w2) && c1.kb_focus(k1).is_none());
    s.chord(&[key::A]);
    s.wait("tuş b'ye", || c2.keys(k2) == [(key::A, true), (key::A, false)]);
    assert!(c1.keys(k1).is_empty(), "odaksız istemci tuş aldı");
}

#[test]
fn bound_key_never_leaks() {
    let s = Srv::start();
    let c = s.client();
    let k = c.keyboard();
    let w = s.window(&c, "a", 0xff0000);
    s.wait("odak", || c.kb_focus(k) == Some(w));
    let leaked = || c.keys(k).iter().any(|e| e.0 == key::Q);
    s.chord(&[key::SUPER, key::Q]);
    s.wait("kısayol çalışsın", || s.marks() == 1);
    // SUPER önce bırakılırsa Q'nun bırakılması yine sızmamalı.
    for (code, down) in [(key::SUPER, true), (key::Q, true), (key::SUPER, false), (key::Q, false)] {
        s.key(code, down);
    }
    s.wait("ikinci kez", || s.marks() == 2);
    s.sync(&c);
    assert!(!leaked(), "kısayol tuşu istemciye sızdı: {:?}", c.keys(k));
    // SUPER'siz Q sıradan bir tuştur.
    s.chord(&[key::Q]);
    s.wait("düz Q", || c.keys(k).iter().filter(|e| e.0 == key::Q).count() == 2);
    assert_eq!(s.marks(), 2);
}

#[test]
fn workspaces() {
    let s = Srv::start();
    let c = s.client();
    s.window(&c, "a", 0xff0000);
    s.wait_pixel(100, 100, 0xff0000, "1. alan");
    let ws = || s.json("activeworkspace").get("id").int();
    s.chord(&[key::SUPER, key::K2]);
    s.wait("2. alan", || ws() == 2);
    s.wait_pixel(100, 100, BACKGROUND, "boş alan");
    assert_eq!(s.active(), "");
    s.window(&c, "b", 0x00ffff);
    assert_eq!(s.rect("b"), Some(FULL), "alanlar birbirinden bağımsız");
    // ags-rs'in kullandığı biçim
    s.ok("dispatch workspace 1");
    s.wait("1. alan", || ws() == 1 && s.active() == "a");
    s.wait_pixel(100, 100, 0xff0000, "1. alana dönüş");
    s.chord(&[key::SUPER, key::SHIFT, key::K2]);
    s.wait("a 2. alana taşınsın", || s.info("a").is_some_and(|i| i.get("workspace").get("id").int() == 2));
}

#[test]
fn layer_bar_reserves_space() {
    let s = Srv::start();
    let c = s.client();
    let w = s.window(&c, "a", 0xff0000);
    let anchor = ls::anchor::TOP | ls::anchor::LEFT | ls::anchor::RIGHT;
    let bar = c.layer("bar", 2, anchor, (0, 30), 30, 0, 0xffff00);
    s.wait("çubuk çizilsin", || c.drawn(bar) == Some((W, 30)));
    s.wait("pencere küçülsün", || s.rect("a") == Some((FULL.0, FULL.1 + 30, FULL.2, FULL.3 - 30)) && s.settled(&c, w, "a"));
    s.wait_pixel(5, 5, 0xffff00, "çubuk");
    assert!(s.ipc("layers").contains("bar"));
    c.destroy_layer(bar);
    s.wait("alan geri gelsin", || s.rect("a") == Some(FULL));
}

/// jestart: ortada, klavyeyi tek başına alan katman.
#[test]
fn exclusive_layer_takes_keyboard() {
    let s = Srv::start();
    let (app, menu) = (s.client(), s.client());
    let (ka, km) = (app.keyboard(), menu.keyboard());
    let w = s.window(&app, "a", 0xff0000);
    s.wait("pencere odakta", || app.kb_focus(ka) == Some(w));
    let l = menu.layer("jestart", 3, ls::anchor::TOP, (400, 60), 0, ls::keyboard_interactivity::EXCLUSIVE, 0xff00ff);
    s.wait("katman odakta", || menu.kb_focus(km) == Some(l) && app.kb_focus(ka).is_none());
    app.clear();
    s.chord(&[key::A]);
    s.wait("tuş katmana", || menu.keys(km).len() == 2);
    assert!(app.keys(ka).is_empty());
    s.wait_pixel(W / 2, 30, 0xff00ff, "katman yatayda ortalı");
    assert_eq!(s.rect("a"), Some(FULL), "zone 0 yer ayırmaz");
    menu.destroy_layer(l);
    s.wait("odak geri dönsün", || app.kb_focus(ka) == Some(w));
}

#[test]
fn popup_placement_and_dismissal() {
    let s = Srv::start();
    let (c, other) = (s.client(), s.client());
    let p = c.pointer();
    let w = s.window(&c, "a", 0xff0000);
    s.window(&other, "b", 0x00ffff);
    s.wait("yerleşim", || s.settled(&c, w, "a"));
    let r = s.rect("a").unwrap();
    s.point(r.0 + 20, r.1 + 20);
    s.click();
    s.wait("tıklama", || c.count(p, "button") == 2);
    let serial = c.with(|i| i.events.iter().find(|e| e.obj == p && e.name == "button").map(|e| e.u(0))).unwrap();
    let pop = c.popup(w, (10, 10, 50, 20), (120, 80), 0, Some(serial), 0xffffff);
    s.wait("popup çizilsin", || c.drawn(pop) == Some((120, 80)));
    let pos = |pop: u32| c.last(c.role(pop), "configure", |e| (e.i(0), e.i(1), e.i(2), e.i(3)));
    assert_eq!(pos(pop), Some((10, 30, 120, 80)));
    s.wait_pixel(r.0 + 15, r.1 + 35, 0xffffff, "popup pikseli");
    // Başka istemciye tıklamak kapatır.
    let (x, y) = center(s.rect("b").unwrap());
    s.point(x, y);
    s.click();
    s.wait("popup_done", || c.has(c.role(pop), "popup_done"));

    // Ekranın altına taşan popup yukarı döner.
    let rect = (10, r.3 - 30, 50, 20);
    let flip = c.popup(w, rect, (120, 80), adj::FLIP_Y, None, 0xffffff);
    s.wait("dönen popup", || c.drawn(flip).is_some());
    assert_eq!(pos(flip), Some((10, r.3 - 30 - 80, 120, 80)));
    c.req(c.role(flip), &xdg_popup::INTERFACE, xdg_popup::req::DESTROY, &[]);
    s.sync(&c);
    assert!(!c.is_closed());
}

#[test]
fn fullscreen_by_ipc_and_by_client() {
    let s = Srv::start();
    let c = s.client();
    let w = s.window(&c, "a", 0xff0000);
    let t = c.role(w);
    let full = |on: bool| {
        s.wait("tam ekran değişsin", || c.drawn(w) == Some(if on { (W, H) } else { (FULL.2, FULL.3) }));
        assert_eq!(s.info("a").unwrap().get("fullscreen").truthy(), on);
    };
    s.ok("dispatch fullscreen 0");
    full(true);
    s.wait_pixel(0, 0, 0xff0000, "köşeye kadar dolu");
    s.ok("dispatch fullscreen 0");
    full(false);
    s.wait_pixel(GAP_OUT, 300, ACTIVE, "kenarlık geri geldi");
    c.req(t, &xdg_toplevel::INTERFACE, xdg_toplevel::req::SET_FULLSCREEN, &[Arg::Object(0)]);
    full(true);
    c.req(t, &xdg_toplevel::INTERFACE, xdg_toplevel::req::UNSET_FULLSCREEN, &[]);
    full(false);
}

#[test]
fn close_by_ipc_asks_client() {
    let s = Srv::start();
    let c = s.client();
    let w = s.window(&c, "a", 0xff0000);
    s.ok("dispatch killactive");
    s.wait("close olayı", || c.has(c.role(w), "close"));
    assert!(s.rect("a").is_some(), "pencereyi istemci kapatır");
}

#[test]
fn config_reload_and_malformed_config() {
    let s = Srv::start();
    let c = s.client();
    let w = s.window(&c, "a", 0xff0000);
    let g = "gaps_in = 5\ngaps_out = 40\nborder_size = 4\nfocus_follows_mouse = true";
    s.write_config(&config(g, "").replace("#00ff00", "#ff8000"));
    let want = (44, 44, W - 88, H - 88);
    s.wait("yeni boşluklar", || s.rect("a") == Some(want) && s.settled(&c, w, "a"));
    s.wait_pixel(41, 300, 0xff8000, "yeni kenarlık rengi");
    s.write_config("[general\ngaps_out = = 3\n");
    s.idle(400);
    s.assert_alive();
    assert_eq!(s.rect("a"), Some(want), "bozuk ayar eskisini değiştirmemeli");
    s.wait_pixel(41, 300, 0xff8000, "eski renk korunur");
    s.write_config(&config("", ""));
    s.wait("düzelince uygulanır", || s.rect("a") == Some(FULL));
}

/// `border_size = 0` ve geri dönüş, çalışırken: kenarlık da ondan kalan boşluk da olmamalı.
#[test]
fn border_zero_and_back_live() {
    let s = Srv::start();
    let c = s.client();
    let general = |b: i32| format!("gaps_in = {GAP_IN}\ngaps_out = {GAP_OUT}\nborder_size = {b}\nfocus_follows_mouse = false");
    let w = s.window(&c, "a", 0xff0000);
    s.window(&c, "b", 0xffff00);
    s.ok("dispatch togglefloating");
    s.wait("b yüzsün", || s.info("b").is_some_and(|i| i.get("floating").truthy()));
    s.idle(100);
    let float_size = s.rect("b").map(|r| (r.2, r.3)).unwrap();
    for b in [0, 3, 0, BORDER] {
        s.write_config(&config(&general(b), ""));
        let e = GAP_OUT + b;
        s.wait("döşenen boyut", || s.rect("a") == Some((e, e, W - 2 * e, H - 2 * e)) && s.settled(&c, w, "a"));
        let line = if b == 0 { BACKGROUND } else { INACTIVE };
        s.wait_pixel(e, 700, 0xff0000, "döşenen içerik kenarı");
        s.wait_pixel(e - 1, 700, line, "döşenenin hemen dışı");
        // Yüzen: boyutu değişmez, kenara yaslanınca kenarlığıyla birlikte tam gaps_out kalır.
        s.ok("dispatch movewindow r");
        s.ok("dispatch movewindow d");
        let want = (W - e - float_size.0, H - e - float_size.1, float_size.0, float_size.1);
        s.idle(50);
        assert_eq!(s.rect("b"), Some(want), "yüzen pencere, border_size = {b}");
        s.wait_pixel(W - e - 1, H - e - 1, 0xffff00, "yüzen içerik köşesi");
        s.wait_pixel(want.0 - 1, want.1 + 50, if b == 0 { 0xff0000 } else { ACTIVE }, "yüzenin hemen dışı");
    }
    s.write_config(&config(&general(0), ""));
    s.ok("dispatch fullscreen");
    s.wait("tam ekran", || s.rect("b") == Some((0, 0, W, H)));
    for (x, y) in [(0, 0), (W - 1, 0), (0, H - 1), (W - 1, H - 1)] {
        s.wait_pixel(x, y, 0xffff00, "tam ekran köşesi");
    }
}

#[test]
fn screenshot_command_writes_png() {
    let s = Srv::start();
    let c = s.client();
    s.window(&c, "a", 0xff0000);
    let p = s.dir.join("ekran.png");
    s.ok(&format!("screenshot {}", p.display()));
    s.wait("dosya yazılsın", || std::fs::read(&p).is_ok_and(|b| b.ends_with(b"IEND\xaeB`\x82")));
    let b = std::fs::read(&p).unwrap();
    assert!(b.starts_with(b"\x89PNG\r\n\x1a\n"));
    let n = |i: usize| i32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    assert_eq!((n(16), n(20)), (W, H));
}

#[test]
fn exit_after_without_clients() {
    let t = Instant::now();
    let s = Srv::with(&config("", ""), &["--exit-after", "1"]);
    let st = s.wait_exit(Duration::from_secs(5)).expect("--exit-after çalışmadı");
    assert!(st.success(), "{st}");
    assert!(t.elapsed() >= Duration::from_millis(900), "erken çıktı");
}

#[test]
fn emergency_quit() {
    let s = Srv::start();
    let c = s.client();
    s.window(&c, "a", 0xff0000);
    s.key(key::CTRL, true);
    s.key(key::ALT, true);
    let _ = s.try_ipc(&format!("test key {} 1", key::BACKSPACE));
    let st = s.wait_exit(Duration::from_secs(3)).expect("Ctrl+Alt+Backspace çalışmadı");
    assert!(st.success(), "{st}");
}

#[test]
fn session_lock_hides_everything_and_survives_client_death() {
    let s = Srv::start();
    let app = s.client();
    let ka = app.keyboard();
    let secret = 0xff0000;
    let w = s.window(&app, "gizli", secret);
    s.wait("odak", || app.kb_focus(ka) == Some(w));
    s.wait_pixel(100, 100, secret, "kilitten önce");

    let locker = s.client();
    let (lock, surf) = locker.lock(0x00ffff);
    s.wait("kilitlensin", || locker.has(lock, "locked") && locker.drawn(surf) == Some((W, H)));
    // Yakalama ya reddedilir ya da pencereyi göstermez.
    let hidden = |when: &str| {
        for _ in 0..5 {
            assert!(!s.capture().is_some_and(|i| i.contains(secret)), "{when}: pencere görünüyor");
            s.idle(20);
        }
        app.clear();
        s.chord(&[key::A]);
        s.idle(50);
        assert!(app.keys(ka).is_empty(), "{when}: pencere tuş aldı");
    };
    hidden("kilitli");
    // Kilitliyken acil çıkış çalışmaz.
    s.chord(&[key::CTRL, key::ALT, key::BACKSPACE]);
    s.idle(200);
    s.assert_alive();
    // Kilit programı ölünce oturum kilitli kalır.
    s.kill_client(locker);
    s.idle(100);
    hidden("kilit programı öldü");
    let _ = s.ipc("dispatch workspace 2");
    let _ = s.ipc("dispatch workspace 1");
    hidden("alan değiştirildi");
    // Yeni kilit programı devralıp açabilir.
    let locker = s.client();
    let (lock, _) = locker.lock(0x00ffff);
    s.wait("yeniden kilitlensin", || locker.has(lock, "locked"));
    locker.unlock(lock);
    s.wait_pixel(100, 100, secret, "kilit açıldı");
    s.wait("odak geri gelsin", || app.kb_focus(ka) == Some(w));
}

/// GTK başlık çubuğunu buna göre çizer ya da çizmez.
#[test]
fn kde_decoration_is_always_server_side() {
    use jw_wire::proto::{org_kde_kwin_server_decoration as deco, org_kde_kwin_server_decoration_manager as mgr};
    let s = Srv::start();
    let c = s.client();
    let m = c.global(&mgr::INTERFACE);
    s.wait("default_mode", || c.last(m, "default_mode", |e| e.u(0)) == Some(mgr::mode::SERVER));
    // GTK, yüzeye rol vermeden önce de sorar.
    let surf = c.surface();
    let d = c.obj(&deco::INTERFACE);
    c.req(m, &mgr::INTERFACE, mgr::req::CREATE, &[Arg::NewId(d), Arg::Object(surf)]);
    s.wait("ilk kip", || c.count(d, "mode") == 1);
    for want in [deco::mode::CLIENT, deco::mode::NONE, 99] {
        c.req(d, &deco::INTERFACE, deco::req::REQUEST_MODE, &[Arg::Uint(want)]);
        let cb = c.sync();
        s.wait("istek işlendi", || c.has(cb, "done"));
        // Yanıt verilirse zen ile sonsuz döngü oluşur.
        assert_eq!(c.count(d, "mode"), 1);
        assert_eq!(c.last(d, "mode", |e| e.u(0)), Some(deco::mode::SERVER));
    }
    c.req(d, &deco::INTERFACE, deco::req::RELEASE, &[]);
    let cb = c.sync();
    s.wait("bırakınca kopmadı", || c.has(cb, "done"));
}

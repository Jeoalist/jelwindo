//! Kaydırmalı düzen ve `SUPER+alan+pencere` rakam dizisi.

mod common;
use common::*;
use jw_wire::proto::{wl_callback, wl_surface, xdg_positioner::constraint_adjustment as adj};
use jw_wire::Arg;

const COLORS: [u32; 5] = [0xff0000, 0x00ffff, 0xffff00, 0xff00ff, 0xc0c0c0];
const K3: u32 = 4;
const K4: u32 = 5;
const K5: u32 = 6;
const K0: u32 = 11;
/// Boşluklar düşülünce 1190 piksel kalır; sütun hücresi 0.6667 x 1190 = 793, pencere 783, içerik 779.
const CELL: i32 = 793;
const INNER: i32 = CELL - 2 * GAP_IN - 2 * BORDER;

fn scroll(tail: &str) -> String {
    let g = format!(
        "gaps_in = {GAP_IN}\ngaps_out = {GAP_OUT}\nborder_size = {BORDER}\nfocus_follows_mouse = true\nlayout = \"scroll\""
    );
    let more = "[[bind]]\nkey = \"SUPER+W\"\naction = \"cyclewidth\"\n[[bind]]\nkey = \"SUPER+3\"\naction = \"workspace\"\narg = \"3\"\nrepeat = true\n";
    config(&g, &format!("{more}{tail}"))
}

/// a, b, c... pencerelerini açar; son açılan odaktadır.
fn open(s: &Srv, c: &Client, n: usize) -> Vec<u32> {
    let w: Vec<u32> = (0..n).map(|i| s.window(c, &name(i), COLORS[i])).collect();
    s.wait("yerleşim otursun", || (0..n).all(|i| s.settled(c, w[i], &name(i))));
    w
}
/// İki ekran, yan yana.
const TWO: &[&str] = &["--size", "1200x800", "--size", "1200x800"];

fn name(i: usize) -> String {
    ((b'a' + i as u8) as char).to_string()
}
fn xs(s: &Srv, n: usize) -> Vec<i32> {
    (0..n).map(|i| s.rect(&name(i)).unwrap().0).collect()
}
fn visible(s: &Srv, app: &str) -> bool {
    s.info(app).unwrap().get("visible").truthy()
}

#[test]
fn strip_scrolls_and_partial_column_is_clipped() {
    let s = Srv::with(&scroll(""), &[]);
    let c = s.client();
    s.window(&c, "a", COLORS[0]);
    assert_eq!(s.rect("a"), Some((EDGE, EDGE, W - 2 * EDGE, H - 2 * EDGE)), "tek pencere alanı kaplar");
    s.window(&c, "b", COLORS[1]);
    s.window(&c, "c", COLORS[2]);
    // c sağa yaslı; toplam 3 x 793, görünüm 1190.
    let first = EDGE - (3 * CELL - (W - 2 * GAP_IN));
    s.wait("şerit", || xs(&s, 3) == [first, first + CELL, first + 2 * CELL]);
    assert!((0..3).all(|i| s.rect(&name(i)).unwrap().2 == INNER));
    assert_eq!((visible(&s, "a"), visible(&s, "b"), visible(&s, "c")), (false, true, true));
    let b = s.rect("b").unwrap();
    s.wait_pixel(0, 400, COLORS[1], "b soldan taşıyor");
    let shot = s.capture().unwrap();
    let end = b.0 + b.2;
    assert_eq!((shot.at(0, 400), shot.at(end - 1, 400)), (COLORS[1], COLORS[1]));
    assert_eq!((shot.at(end, 400), shot.at(end + BORDER - 1, 400)), (INACTIVE, INACTIVE));
    assert_eq!((shot.at(end + BORDER, 400), shot.at(end + BORDER + 2 * GAP_IN - 1, 400)), (BACKGROUND, BACKGROUND));
    assert_eq!(shot.at(end + BORDER + 2 * GAP_IN, 400), ACTIVE);
    // Üst kenarlık görünümün solunda kesilir ama kaybolmaz.
    assert_eq!((shot.at(0, GAP_OUT), shot.at(0, GAP_OUT - 1)), (INACTIVE, BACKGROUND));
    assert!(!shot.contains(COLORS[0]));

    s.ok("dispatch movefocus l");
    s.wait("yalnızca gerektiği kadar", || xs(&s, 3)[1] == EDGE && s.active() == "b");
    s.ok("dispatch movefocus l");
    s.wait("şeridin başı", || xs(&s, 3)[0] == EDGE && s.active() == "a");
    s.ok("dispatch movefocus l");
    s.ok("dispatch movefocus u");
    assert_eq!((s.active(), xs(&s, 3)[0]), ("a".into(), EDGE));
    // Yer değiştirme, genişlik, kapanma.
    s.ok("dispatch movewindow r");
    s.wait("a ile b yer değiştirdi", || xs(&s, 3)[1] == EDGE - (2 * CELL - (W - 2 * GAP_IN)));
    s.chord(&[key::SUPER, 17]);
    s.wait("tam genişlik", || s.rect("a").unwrap().2 == W - 2 * EDGE && xs(&s, 3)[0] == EDGE);
    s.ok("dispatch layoutmsg cyclewidth");
    s.wait("yarım genişlik", || s.rect("a").unwrap().2 == (W - 2 * GAP_IN) / 2 - 2 * GAP_IN - 2 * BORDER);
    s.ok("dispatch resizeactive 100 0");
    s.wait("elle", || s.rect("a").unwrap().2 == (W - 2 * GAP_IN) / 2 - 2 * GAP_IN - 2 * BORDER + 100);
    let wide = s.rect("a").unwrap().2;
    s.ok("dispatch movetoworkspace 2");
    s.wait("tek başına", || s.rect("a").unwrap().2 == W - 2 * EDGE);
    s.ok("dispatch movetoworkspace 1");
    s.wait("genişlik taşındı", || s.rect("a").unwrap().2 == wide);
    s.assert_healthy();
}

#[test]
fn closing_focuses_a_neighbour_and_new_windows_open_right_of_focus() {
    let s = Srv::with(&scroll(""), &[]);
    let c = s.client();
    let w = open(&s, &c, 4);
    s.ok("dispatch focuswindow class:a");
    s.ok("dispatch focuswindow class:c");
    s.window(&c, "e", COLORS[4]);
    s.wait("e, c'nin sağında", || s.rect("e").unwrap().0 == s.rect("c").unwrap().0 + CELL && s.active() == "e");
    s.ok("dispatch focuswindow class:c");
    // En son kullanılan e; d hiç komşu değil. e kapanınca sıra yine komşuda.
    c.destroy_toplevel(w[2]);
    s.wait("e'ye geçsin", || s.active() == "e");
    s.wait("delik yok", || s.rect("d").unwrap().0 == s.rect("e").unwrap().0 + CELL);
    s.ok("dispatch focuswindow class:a");
    c.destroy_toplevel(w[0]);
    s.wait("komşu b", || s.active() == "b" && s.rect("b").unwrap().0 == EDGE);
}

#[test]
fn hover_focuses_without_scrolling_and_click_reveals_on_release() {
    let s = Srv::with(&scroll(""), &[]);
    let c = s.client();
    let p = c.pointer();
    open(&s, &c, 3);
    let before = xs(&s, 3);
    s.point(700, 400);
    s.point(100, 400);
    s.wait("fareyle odak", || s.active() == "b");
    s.idle(100);
    assert_eq!(xs(&s, 3), before, "üstüne gelmek şeridi kaydırdı");
    s.point(700, 400);
    s.wait("geri", || s.active() == "c");
    assert_eq!(xs(&s, 3), before);
    s.point(100, 400);
    s.ok("test button 272 1");
    s.wait("basış istemcide", || c.count(p, "button") == 1);
    s.idle(50);
    assert_eq!(xs(&s, 3), before, "düğme basılıyken kaydı");
    s.ok("test button 272 0");
    s.wait("bırakınca bütünüyle görünür", || s.rect("b").unwrap().0 == EDGE && s.active() == "b");
    s.idle(50);
    assert_eq!(s.active(), "b", "şerit kayınca odak işaretçinin altındakine kaçtı");
}

#[test]
fn mouse_resize_follows_the_pointer_at_the_strip_end() {
    let s = Srv::with(&scroll("[[bind]]\nkey = \"SUPER+mouse:273\"\naction = \"resizemouse\"\n"), &[]);
    let c = s.client();
    open(&s, &c, 3);
    // c sağ kenarda: büyürken şerit kayar, genişlik yine de yalnızca fare kadar değişir.
    s.point(1000, 600);
    s.key(key::SUPER, true);
    s.ok("test button 273 1");
    for i in 1..=10 {
        s.point(1000 + 10 * i, 600);
        s.wait("adım", || s.rect("c").unwrap().2 == INNER + 10 * i);
    }
    s.point(950, 600);
    s.wait("geri", || s.rect("c").unwrap().2 == INNER - 50);
    s.ok("test button 273 0");
    s.key(key::SUPER, false);
    s.wait("sağa yaslı", || s.rect("c").map(|r| r.0 + r.2) == Some(W - EDGE));
}

#[test]
fn columns_out_of_view_are_idle() {
    let s = Srv::with(&scroll(""), &[]);
    let c = s.client();
    let w = open(&s, &c, 3);
    let frame = |w: u32| {
        let cb = c.obj(&wl_callback::INTERFACE);
        c.req(w, &wl_surface::INTERFACE, wl_surface::req::FRAME, &[Arg::NewId(cb)]);
        c.req(w, &wl_surface::INTERFACE, wl_surface::req::DAMAGE, &[0, 0, 50, 50].map(Arg::Int));
        c.commit(w);
        cb
    };
    let (off, half) = (frame(w[0]), frame(w[1]));
    s.wait("kısmen görünen sütun kare alır", || c.has(half, "done"));
    s.idle(200);
    assert!(!c.has(off, "done"), "görünmeyen sütuna kare olayı gitti");
    s.ok("dispatch focuswindow class:a");
    s.wait("görününce gelir", || c.has(off, "done"));
}

#[test]
fn popups_stay_on_screen_and_close_when_the_strip_moves() {
    let s = Srv::with(&scroll(""), &[]);
    let c = s.client();
    let w = open(&s, &c, 3);
    // b'nin solu ekran dışında; oradaki menü içeri kayar.
    let p = c.popup(w[1], (0, 100, 50, 20), (200, 100), adj::SLIDE_X, None, 0x123456);
    s.wait_pixel(5, 200, 0x123456, "menü ekranın içinde");
    s.ok("dispatch movefocus l");
    s.wait("şerit kayınca kapanır", || c.has(c.role(p), "popup_done"));
}

#[test]
fn strip_does_not_reach_the_next_output() {
    let s = Srv::with(&scroll(""), &["--size", "1200x800", "--size", "800x600"]);
    let c = s.client();
    open(&s, &c, 3);
    s.ok("dispatch focuswindow class:a");
    s.wait("başta", || xs(&s, 3)[0] == EDGE);
    // b'nin sağ yarısı ikinci ekranın koordinatlarına düşer, c de tümüyle oradadır.
    let b = s.rect("b").unwrap();
    assert!(b.0 < W && b.0 + b.2 > W + 100, "{b:?}");
    assert_eq!((visible(&s, "b"), visible(&s, "c")), (true, false));
    s.point(W + 100, 300);
    s.idle(100);
    // Boş ekran odağı alır; b'nin oraya düşen kısmı ne tıklanır ne çizilir.
    assert_eq!(s.active(), "", "öteki ekranda b'ye isabet etti");
    let shoot = |f: &str| {
        let p = s.dir.join(f);
        s.ok(&format!("screenshot {}", p.display()));
        std::fs::read(p).unwrap()
    };
    let with_strip = shoot("1.png");

    s.point(W - 5, 300);
    s.wait("ilk ekrandaki parçası", || s.active() == "b");
    // Sona gelince sağdaki ekrana geçilir; önce şeridin kalanı gezilir.
    s.ok("dispatch movefocus r");
    s.wait("c", || s.active() == "c");
    s.window(&c, "ara", 0x112233);
    s.ok("dispatch movewindow r");
    s.wait("pencere öteki ekranda", || s.rect("ara").unwrap().0 == W + EDGE);
    s.ok("dispatch movefocus l");
    s.wait("geri", || s.active() == "c");
    // Pencereler gidince ikinci ekranın görüntüsü aynı kalmalı.
    s.kill_client(c);
    s.point(W + 100, 300);
    s.wait("hepsi kapandı", || s.json("clients").arr().is_empty());
    s.idle(50);
    assert!(with_strip == shoot("2.png"), "şerit ikinci ekrana taştı");
}

#[test]
fn layout_switches_live_and_keeps_order_and_widths() {
    let s = Srv::with(&scroll(""), &[]);
    let c = s.client();
    let w = open(&s, &c, 3);
    s.ok("dispatch focuswindow class:b");
    s.ok("dispatch layoutmsg cyclewidth");
    s.wait("b tam", || s.rect("b").unwrap().2 == W - 2 * EDGE);
    for other in ["dwindle", "master"] {
        s.write_config(&scroll("").replace("\"scroll\"", &format!("\"{other}\"")));
        s.wait("öteki düzen", || (0..3).all(|i| visible(&s, &name(i)) && s.settled(&c, w[i], &name(i))));
        assert!(xs(&s, 3).iter().all(|x| (0..W).contains(x)));
        s.write_config(&scroll(""));
        s.wait("yine şerit", || {
            let x = xs(&s, 3);
            x[1] == EDGE && x[0] == EDGE - CELL && x[2] > W && s.rect("b").unwrap().2 == W - 2 * EDGE
        });
    }
    // Varsayılan genişlik canlı değişir; elle ayarlanan kalır.
    s.write_config(&scroll("[scroll]\ncolumn_width = 0.5\n"));
    s.wait("yeni genişlik", || s.rect("a").unwrap().2 == 595 - 14 && s.rect("b").unwrap().2 == W - 2 * EDGE);
}

#[test]
fn fractional_scale_does_not_resize_while_scrolling() {
    for width in ["0.6667", "0.601", "0.7135"] {
        let cfg = scroll(&format!("[scroll]\ncolumn_width = {width}\n")).replace("scale = 1.0", "scale = 1.5");
        let s = Srv::with(&cfg, &[]);
        let c = s.client();
        let w = open(&s, &c, 4);
        let sizes = || (0..4).map(|i| (s.rect(&name(i)).unwrap().2, c.drawn(w[i]).unwrap().0)).collect::<Vec<_>>();
        s.wait("son boyutlar", || (0..4).all(|i| s.settled(&c, w[i], &name(i))));
        let first = sizes();
        assert!(first.iter().all(|v| *v == first[0]), "{first:?}");
        for d in ["l", "l", "l", "r", "r", "r"] {
            s.ok(&format!("dispatch movefocus {d}"));
            s.idle(40);
            assert_eq!(sizes(), first, "{width}");
        }
    }
}

#[test]
fn floating_fullscreen_and_special_work_in_the_strip() {
    let s = Srv::with(&scroll(""), &[]);
    let c = s.client();
    open(&s, &c, 3);
    s.ok("dispatch focuswindow class:a");
    s.ok("dispatch fullscreen");
    s.wait("tam ekran", || s.rect("a") == Some((0, 0, W, H)));
    s.ok("dispatch fullscreen");
    s.wait("yerine döndü", || s.rect("a").is_some_and(|r| r.0 == EDGE && r.2 == INNER));
    s.ok("dispatch togglefloating");
    s.wait("şerit kapandı", || s.rect("b").unwrap().0 == EDGE || s.rect("c").unwrap().0 == s.rect("b").unwrap().0 + CELL);
    assert!(visible(&s, "a"));
    s.ok("dispatch togglefloating");
    s.wait("odakta ve görünür", || s.active() == "a" && s.rect("a").unwrap().0 >= EDGE && s.rect("a").unwrap().2 == INNER);
    // Tam ekranın bulunduğu alana odakla taşınan pencere arkada kalmaz.
    s.ok("dispatch focuswindow class:b");
    s.ok("dispatch movetoworkspacesilent 2");
    s.ok("dispatch fullscreen");
    s.ok("dispatch workspace 2");
    s.ok("dispatch movetoworkspace 1");
    s.wait("tam ekran kapandı", || s.active() == "b" && visible(&s, "b") && s.rect("b").unwrap().2 == INNER);
    s.ok("dispatch focuswindow class:a");
    s.ok("dispatch movetoworkspace special:x");
    s.wait("özel alanda tek", || s.rect("a").unwrap().2 == W - 2 * EDGE);
    s.ok("dispatch togglespecialworkspace x");
    s.wait("kalanlardan biri", || ["b", "c"].contains(&s.active().as_str()));
    s.assert_healthy();
}

/// Sessiz taşıma odağı kaynak ekranda bırakır ve hedef ekranı kaydırmaz; hedefin açık ya da gizli olması fark etmez.
#[test]
fn silent_move_to_the_other_output_keeps_focus_and_view() {
    for layout in ["scroll", "dwindle", "master"] {
        let s = Srv::with(&scroll("").replace("\"scroll\"", &format!("\"{layout}\"")), TWO);
        let c = s.client();
        let kb = c.keyboard();
        open(&s, &c, 3);
        s.ok("dispatch focuswindow class:a");
        s.wait("başta", || layout != "scroll" || xs(&s, 3)[0] == EDGE);
        s.ok("dispatch workspace 2");
        s.point(W + 100, 300);
        let d = s.window(&c, "d", COLORS[3]);
        s.window(&c, "e", COLORS[4]);
        let view = xs(&s, 3)[0];
        s.ok("dispatch movetoworkspacesilent 1");
        s.wait("taşındı", || s.info("e").unwrap().get("workspace").get("id").int() == 1);
        assert_eq!((s.active(), ws(&s)), ("d".into(), 2), "{layout}");
        s.wait("d klavyede", || c.kb_focus(kb) == Some(d));
        if layout == "scroll" {
            assert_eq!(xs(&s, 3)[0], view, "hedefin görünümü kaydı");
        }
        // Son pencere de gidince odak boş alanda kalır.
        s.ok("dispatch movetoworkspacesilent 1");
        s.wait("odak boş", || s.active().is_empty());
        assert_eq!(ws(&s), 2, "{layout}");
        s.ok("dispatch focuswindow class:d");
        s.wait("d görünür", || s.active() == "d" && visible(&s, "d") && ws(&s) == 1);
    }
}

/// Tohumlu rastgele işlemler; her adımdan sonra yerleşimin ve odağın değişmezleri.
#[test]
fn random_operations_keep_invariants() {
    for (layout, seed) in [("scroll", 1u64), ("scroll", 2), ("scroll", 3), ("dwindle", 4), ("master", 5)] {
        let s = Srv::with(&scroll("").replace("\"scroll\"", &format!("\"{layout}\"")), TWO);
        let c = s.client();
        let mut x = 0x9e37_79b9_7f4a_7c15u64.wrapping_mul(seed);
        let mut rnd = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) % n
        };
        let mut open: Vec<(u32, String)> = Vec::new();
        let mut log = Vec::new();
        for step in 0..400 {
            let some = (!open.is_empty()).then(|| open[rnd(open.len() as u64) as usize].1.clone());
            let ws = rnd(4) + 1;
            let mut say = |cmd: String| {
                let r = s.ipc(&format!("dispatch {cmd}"));
                log.push(format!("{cmd} -> {r}"));
            };
            match rnd(16) {
                0..=2 if open.len() < 9 => {
                    let app = format!("w{step}");
                    open.push((s.window(&c, &app, COLORS[step % 5]), app.clone()));
                    say(format!("focuswindow class:{app}"));
                }
                3 if open.len() > 2 => {
                    let (w, app) = open.swap_remove(rnd(open.len() as u64) as usize);
                    c.destroy_toplevel(w);
                    s.wait("kapandı", || s.info(&app).is_none());
                    say(format!("workspace {ws}"));
                }
                4..=6 => say(format!("movefocus {}", ["l", "r", "u", "d"][rnd(4) as usize])),
                7 => say(format!("movewindow {}", ["l", "r"][rnd(2) as usize])),
                8 if layout == "scroll" => say("layoutmsg cyclewidth".into()),
                9 => say("togglefloating".into()),
                10 => say("fullscreen".into()),
                11 => say(format!("workspace {ws}")),
                12 => say(format!("movetoworkspace {ws}")),
                13 => say(format!("movetoworkspacesilent {ws}")),
                14 => say("togglespecialworkspace x".into()),
                _ => {
                    if let Some(app) = some {
                        say(format!("focuswindow class:{app}"));
                    }
                }
            }
            if let Err(e) = invariants(&s, layout) {
                panic!("{layout}, tohum {seed}, adım {step}: {e}\nson işlemler: {:#?}", &log[log.len().saturating_sub(8)..]);
            }
        }
        s.assert_healthy();
    }
}

fn invariants(s: &Srv, layout: &str) -> Result<(), String> {
    let (mons, all, active) = (s.json("monitors"), s.json("clients"), s.json("activewindow"));
    let id = |j: &J| if j.get("id") == J::Null { 0 } else { j.get("id").int() };
    let quad = |w: &J| (w.get("at").at(0).int(), w.get("at").at(1).int(), w.get("size").at(0).int(), w.get("size").at(1).int());
    let full = |ws: i32| all.arr().iter().any(|w| id(&w.get("workspace")) == ws && w.get("fullscreen").int() != 0);
    let mut stack: Vec<i32> = all.arr().iter().map(|w| w.get("stackOrder").int()).collect();
    stack.sort();
    if !stack.iter().copied().eq(0..stack.len() as i32) {
        return Err(format!("çizim sırası {stack:?}"));
    }
    let focused = mons.arr().iter().find(|m| m.get("focused").truthy()).ok_or("odakta ekran yok")?;
    for m in mons.arr() {
        let (x, w) = (m.get("x").int(), m.get("width").int());
        for ws in [id(&m.get("activeWorkspace")), id(&m.get("specialWorkspace"))] {
            // Tam ekran varken ötekiler arkada, eski yerlerindedir.
            if ws == 0 || full(ws) {
                continue;
            }
            let tiled = all.arr().iter().filter(|w| id(&w.get("workspace")) == ws && !w.get("floating").truthy());
            let mut r: Vec<_> = tiled.map(quad).collect();
            r.sort();
            if let Some(b) = r.iter().find(|r| r.2 <= 0 || r.3 <= 0) {
                return Err(format!("boş pencere {b:?}"));
            }
            for (i, a) in r.iter().enumerate() {
                if let Some(b) = r[i + 1..].iter().find(|b| a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3) {
                    return Err(format!("çakışma {a:?} {b:?}"));
                }
            }
            if layout != "scroll" || r.is_empty() {
                continue;
            }
            let step = 2 * (GAP_IN + BORDER);
            if let Some(p) = r.windows(2).find(|p| p[1].0 != p[0].0 + p[0].2 + step) {
                return Err(format!("şeritte delik {p:?}"));
            }
            let (first, last) = (r[0].0, r[r.len() - 1].0 + r[r.len() - 1].2);
            if first > x + EDGE || (first < x + EDGE && last < x + w - EDGE) {
                return Err(format!("şeridin ucunda boşluk: {first}..{last}, ekran {x}+{w}"));
            }
        }
    }
    if active.get("class").str().is_empty() {
        return Ok(());
    }
    let (ws, app) = (id(&active.get("workspace")), active.get("class").str().to_string());
    if !active.get("visible").truthy() {
        return Err(format!("odaktaki {app} görünmüyor"));
    }
    if ws != id(&focused.get("activeWorkspace")) && ws != id(&focused.get("specialWorkspace")) {
        return Err(format!("odaktaki {app} başka ekranda"));
    }
    let (r, x, w) = (quad(&active), focused.get("x").int(), focused.get("width").int());
    if layout == "scroll" && !active.get("floating").truthy() && !full(ws) && (r.0 < x + EDGE || r.0 + r.2 > x + w - EDGE) {
        return Err(format!("odaktaki {app} bütünüyle görünmüyor: {r:?}"));
    }
    Ok(())
}

// ---- rakam dizisi ----

fn tap(s: &Srv, k: u32) {
    s.key(k, true);
    s.key(k, false);
}
fn ws(s: &Srv) -> i32 {
    s.json("activeworkspace").get("id").int()
}

/// 2. alanda a..d; etkin alan 1.
fn four_on_two(s: &Srv, c: &Client) {
    s.ok("dispatch workspace 2");
    open(s, c, 4);
    s.ok("dispatch workspace 1");
}

#[test]
fn digits_after_the_workspace_pick_windows_until_super_is_released() {
    for cfg in [scroll(""), scroll("").replace("\"scroll\"", "\"master\"")] {
        let s = Srv::with(&cfg, &[]);
        let c = s.client();
        let kb = c.keyboard();
        four_on_two(&s, &c);
        // Soldan sağa, sonra yukarıdan aşağı.
        let mut order: Vec<_> = (0..4).map(|i| (s.rect(&name(i)).unwrap(), name(i))).collect();
        order.sort();
        let nth = |n: usize| order[n - 1].1.clone();
        s.key(key::SUPER, true);
        tap(&s, key::K2);
        assert_eq!(ws(&s), 2, "alan beklemeden açılır");
        tap(&s, K4);
        assert_eq!((ws(&s), s.active()), (2, nth(4)));
        tap(&s, key::K1);
        assert_eq!((ws(&s), s.active()), (2, nth(1)));
        // Olmayan pencere: hiçbir şey değişmez, dizi sürer.
        tap(&s, K5);
        tap(&s, K0);
        assert_eq!((ws(&s), s.active()), (2, nth(1)));
        tap(&s, K3);
        assert_eq!((ws(&s), s.active()), (2, nth(3)), "bağı olan rakam da alan değiştirmez");
        s.key(key::SUPER, false);
        s.key(key::SUPER, true);
        tap(&s, K3);
        assert_eq!(ws(&s), 3, "bırakınca dizi biter");
        s.key(key::SUPER, false);
        // Etkin alanın rakamıyla da başlar.
        s.ok("dispatch workspace 2");
        s.key(key::SUPER, true);
        tap(&s, key::K2);
        tap(&s, key::K2);
        assert_eq!((ws(&s), s.active()), (2, nth(2)));
        s.key(key::SUPER, false);
        s.sync(&c);
        assert!(c.keys(kb).iter().all(|k| k.0 == key::SUPER), "istemci rakam aldı: {:?}", c.keys(kb));
    }
}

#[test]
fn other_binds_and_repeat_do_not_pick_windows() {
    let s = Srv::with(&scroll(""), &[]);
    let c = s.client();
    four_on_two(&s, &c);
    // Başka bağ diziyi bitirir: 1 yine alan 1'dir.
    s.key(key::SUPER, true);
    tap(&s, key::K2);
    tap(&s, key::Q);
    tap(&s, key::K1);
    assert_eq!(ws(&s), 1);
    s.key(key::SUPER, false);
    // SUPER+SHIFT+2 pencereyi taşır.
    let w = s.window(&c, "e", COLORS[4]);
    s.chord(&[key::SUPER, key::SHIFT, key::K2]);
    s.wait("taşındı", || s.json("clients").arr().iter().filter(|c| c.get("workspace").get("id").int() == 2).count() == 5);
    c.destroy_toplevel(w);
    s.wait("e kapandı", || s.info("e").is_none());
    // Tuş tekrarı pencere seçmez: üç pencereli 3. alanda `SUPER+3` (repeat = true) basılı tutulur.
    for a in ["a", "b", "c"] {
        s.ok(&format!("dispatch movetoworkspacesilent 3,class:{a}"));
    }
    s.ok("dispatch workspace 3");
    s.ok("dispatch focuswindow class:a");
    s.ok("dispatch workspace 1");
    s.key(key::SUPER, true);
    s.key(K3, true);
    s.idle(900);
    assert_eq!((ws(&s), s.active()), (3, "a".into()));
    s.key(K3, false);
    s.key(key::SUPER, false);
}

#[test]
fn picking_leaves_fullscreen_counts_floating_last_and_can_be_turned_off() {
    let s = Srv::with(&scroll(""), &[]);
    let c = s.client();
    four_on_two(&s, &c);
    s.ok("dispatch workspace 2");
    s.ok("dispatch focuswindow class:a");
    s.ok("dispatch togglefloating");
    s.ok("dispatch focuswindow class:c");
    s.ok("dispatch fullscreen");
    s.wait("tam ekran", || s.rect("c") == Some((0, 0, W, H)));
    s.key(key::SUPER, true);
    tap(&s, key::K2);
    tap(&s, K4); // yüzen a sonda; tam ekranın üstünde görünür
    assert_eq!(s.active(), "a");
    assert!(visible(&s, "a") && s.info("c").unwrap().get("fullscreen").int() == 2);
    tap(&s, key::K1);
    assert_eq!(s.active(), "b");
    s.key(key::SUPER, false);
    assert!(visible(&s, "b") && s.info("c").unwrap().get("fullscreen").int() == 0, "seçilen, tam ekranın arkasında kaldı");
    s.write_config(&scroll("").replace("layout =", "workspace_then_window = false\nlayout ="));
    s.wait("ayar", || s.log().contains("ayar yenilendi"));
    s.key(key::SUPER, true);
    tap(&s, key::K2);
    tap(&s, key::K1);
    s.key(key::SUPER, false);
    assert_eq!(ws(&s), 1, "kapalıyken rakam yine alandır");
}

/// Rakamlar düzenden değil bağdan tanınır: AZERTY'de rakam sırası Shift'siz rakam vermez.
#[test]
fn azerty_digits() {
    let mut tail = String::from("[input]\nkb_layout = \"fr\"\n");
    for (k, n) in [("ampersand", 1), ("eacute", 2), ("code:12", 3)] {
        tail += &format!("[[bind]]\nkey = \"SUPER+{k}\"\naction = \"workspace\"\narg = {n}\n");
    }
    let s = Srv::with(&scroll(&tail), &[]);
    let c = s.client();
    four_on_two(&s, &c);
    s.key(key::SUPER, true);
    tap(&s, key::K2);
    assert_eq!(ws(&s), 2);
    tap(&s, K3);
    assert_eq!((ws(&s), s.active()), (2, "c".into()));
    tap(&s, key::K1);
    assert_eq!((ws(&s), s.active()), (2, "a".into()));
    s.key(key::SUPER, false);
}

/// Alan başka yoldan değişince, ayar kapanınca ve kilitlenince dizi biter; rakamın basışı ve bırakılışı hep birlikte gider.
#[test]
fn sequence_ends_when_the_workspace_changes_or_the_setting_goes_off() {
    let s = Srv::with(&scroll(""), &[]);
    let c = s.client();
    let kb = c.keyboard();
    four_on_two(&s, &c);
    let digits = || c.keys(kb).into_iter().filter(|k| k.0 != key::SUPER).collect::<Vec<_>>();
    let begin = || {
        s.ok("dispatch workspace 1");
        s.key(key::SUPER, true);
        tap(&s, key::K2);
        assert_eq!(ws(&s), 2);
        c.clear();
    };
    begin();
    s.ok("dispatch workspace 1");
    s.ok("dispatch workspace 2");
    tap(&s, K3);
    assert_eq!(ws(&s), 3, "IPC alanı değiştirdi, dizi sürdü");
    s.key(key::SUPER, false);

    // Rakam basılıyken dizi biter: basışı yutulduysa bırakılışı da yutulur.
    begin();
    s.key(K4, true);
    s.ok("dispatch workspace 1");
    s.ok("dispatch workspace 2");
    s.key(K4, false);
    s.sync(&c);
    assert_eq!(digits(), [], "yarım tuş");
    // Bağı olmayan rakam artık olağan bir tuştur; ikisi de istemciye gider.
    tap(&s, K4);
    s.wait("rakam istemcide", || digits() == [(K4, true), (K4, false)]);
    s.key(key::SUPER, false);

    // Kilit açılınca eski dizi sürmez.
    begin();
    let locker = s.client();
    let (lock, _) = locker.lock(0x00ffff);
    s.wait("kilitlensin", || locker.has(lock, "locked"));
    locker.unlock(lock);
    s.wait("açıldı", || s.pixel(0, 0) != 0x00ffff);
    tap(&s, K3);
    assert_eq!(ws(&s), 3, "dizi kilitten sağ çıktı");
    s.key(key::SUPER, false);

    begin();
    s.write_config(&scroll("").replace("layout =", "workspace_then_window = false\nlayout ="));
    s.ok("reload");
    tap(&s, K3);
    assert_eq!(ws(&s), 3, "kapatılan ayar diziyi bitirmedi");
    s.key(key::SUPER, false);
}

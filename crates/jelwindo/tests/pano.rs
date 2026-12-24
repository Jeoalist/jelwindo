//! Uçtan uca testler: uygulama panosu, odakla teklif yenileme ve sürükle-bırak.

mod common;
use common::*;
use jw_wire::proto::{
    wl_data_device as dev, wl_data_device_manager as mgr, wl_data_offer as offer, wl_data_source as src, wl_seat,
};
use jw_wire::{Arg, Interface};
use mgr::dnd_action::{COPY, MOVE};
use std::io::Read;

const MIME: &str = "text/plain";

fn text(s: &str) -> Arg {
    Arg::Str(Some(s.into()))
}
fn device(c: &Client) -> u32 {
    let (m, seat) = (c.global(&mgr::INTERFACE), c.global(&wl_seat::INTERFACE));
    let d = c.obj(&dev::INTERFACE);
    c.req(m, &mgr::INTERFACE, mgr::req::GET_DATA_DEVICE, &[Arg::NewId(d), Arg::Object(seat)]);
    d
}
fn source(c: &Client, actions: Option<u32>) -> u32 {
    let m = c.global(&mgr::INTERFACE);
    let s = c.obj(&src::INTERFACE);
    c.req(m, &mgr::INTERFACE, mgr::req::CREATE_DATA_SOURCE, &[Arg::NewId(s)]);
    c.req(s, &src::INTERFACE, src::req::OFFER, &[text(MIME)]);
    if let Some(a) = actions {
        c.req(s, &src::INTERFACE, src::req::SET_ACTIONS, &[Arg::Uint(a)]);
    }
    s
}
fn select(c: &Client, d: u32, s: u32, serial: u32) {
    c.req(d, &dev::INTERFACE, dev::req::SET_SELECTION, &[Arg::Object(s), Arg::Uint(serial)]);
}
/// Teklifi okur; kaynak istemci `answer` yazar.
fn transfer(s: &Srv, from: &Client, source: u32, to: &Client, off: u32, answer: &str) -> String {
    let (r, w) = jw_sys::pipe().unwrap();
    to.req(off, &offer::INTERFACE, offer::req::RECEIVE, &[text(MIME), Arg::Fd(w)]);
    s.wait("send olayı", || from.has(source, "send"));
    let fd = from.with(|i| {
        let e = i.events.iter().rev().find(|e| e.obj == source && e.name == "send").unwrap();
        let Arg::Fd(f) = &e.args[1] else { panic!() };
        f.try_clone().unwrap()
    });
    from.clear();
    std::io::Write::write_all(&mut std::fs::File::from(fd), answer.as_bytes()).unwrap();
    // Sunucuda kopya kalsaydı burada EOF gelmez, test asılırdı.
    let mut out = String::new();
    std::fs::File::from(r).read_to_string(&mut out).unwrap();
    out
}

#[test]
fn selection_follows_focus_and_survives_source_death() {
    let s = Srv::start();
    let (a, b) = (s.client(), s.client());
    let (da, db) = (device(&a), device(&b));
    s.window(&a, "a", 0xff0000);
    let sa = source(&a, None);
    // Odaktayken eski/uydurma seri numarası reddedilmez.
    select(&a, da, sa, 0);
    s.wait("a kendi teklifini görür", || a.last(da, "selection", |e| e.u(0)).is_some_and(|o| o != 0));
    assert!(!b.has(db, "selection"), "odakta olmayan istemci panoyu görmemeli");

    s.window(&b, "b", 0x00ff00);
    s.wait("odak b'ye geçince teklif", || b.last(db, "selection", |e| e.u(0)).is_some_and(|o| o != 0));
    let off = b.last(db, "selection", |e| e.u(0)).unwrap();
    assert_eq!(transfer(&s, &a, sa, &b, off, "merhaba"), "merhaba");

    // Odakta olmayan istemci, tanınmayan seri numarasıyla panoyu ele geçiremez.
    let sneaky = source(&a, None);
    select(&a, da, sneaky, 0xdead_beef);
    s.wait("reddedilen kaynak iptal", || a.has(sneaky, "cancelled"));
    assert!(!a.has(sa, "cancelled"));

    s.kill_client(a);
    s.wait("kaynak ölünce boş seçim", || b.last(db, "selection", |e| e.u(0)) == Some(0));
    // Ölü kaynağın teklifi boruyu kapatır.
    let (r, w) = jw_sys::pipe().unwrap();
    b.req(off, &offer::INTERFACE, offer::req::RECEIVE, &[text(MIME), Arg::Fd(w)]);
    s.sync(&b);
    let mut v = Vec::new();
    std::fs::File::from(r).read_to_end(&mut v).unwrap();
    assert!(v.is_empty());
    s.assert_healthy();
}

struct Dnd {
    s: Srv,
    a: Client,
    b: Client,
    da: u32,
    db: u32,
    src: u32,
    wb: u32,
    pb: u32,
}

/// a'da düğmeye basar, sürüklemeyi başlatır ve b'nin üstüne gelir.
fn drag(actions: u32) -> (Dnd, u32) {
    let s = Srv::start();
    let (a, b) = (s.client(), s.client());
    let (da, db) = (device(&a), device(&b));
    let pa = a.pointer();
    let pb = b.pointer();
    let wa = s.window(&a, "a", 0xff0000);
    let wb = s.window(&b, "b", 0x00ff00);
    s.wait("yerleşim", || s.settled(&a, wa, "a") && s.settled(&b, wb, "b"));
    over(&s, "a");
    s.ok("test button 272 1");
    s.wait("düğme", || a.has(pa, "button"));
    let serial = a.last(pa, "button", |e| e.u(0)).unwrap();
    let src = source(&a, Some(actions));
    let icon = a.surface();
    let args = [Arg::Object(src), Arg::Object(wa), Arg::Object(icon), Arg::Uint(serial)];
    a.req(da, &dev::INTERFACE, dev::req::START_DRAG, &args);
    let buf = a.solid(16, 16, 0x0000ff);
    a.attach(icon, buf, 16, 16);
    s.sync(&a);
    assert!(a.has(pa, "leave"), "sürükleme başlayınca wl_pointer ayrılır");
    b.clear();
    over(&s, "b");
    s.wait("b'ye giriş", || b.has(db, "enter"));
    let off = b.last(db, "enter", |e| e.u(4)).unwrap();
    assert_eq!(b.last(db, "enter", |e| e.u(1)), Some(wb));
    assert!(b.has(off, "offer"));
    assert_eq!(b.last(off, "source_actions", |e| e.u(0)), Some(actions));
    (Dnd { s, a, b, da, db, src, wb, pb }, off)
}
fn over(s: &Srv, app: &str) {
    let r = s.rect(app).unwrap();
    s.point(r.0 + r.2 / 2, r.1 + r.3 / 2);
}
fn off_req(c: &Client, o: u32, op: u16, args: &[Arg]) {
    let i: &'static Interface = &offer::INTERFACE;
    c.req(o, i, op, args);
}

#[test]
fn drag_and_drop_transfers_and_finishes() {
    let (d, off) = drag(COPY | MOVE);
    off_req(&d.b, off, offer::req::ACCEPT, &[Arg::Uint(0), text(MIME)]);
    off_req(&d.b, off, offer::req::SET_ACTIONS, &[Arg::Uint(COPY | MOVE), Arg::Uint(MOVE)]);
    d.s.wait("eylem iki tarafta", || {
        d.a.last(d.src, "action", |e| e.u(0)) == Some(MOVE) && d.b.last(off, "action", |e| e.u(0)) == Some(MOVE)
    });
    assert!(d.a.has(d.src, "target"));
    assert!(!d.b.has(d.pb, "enter"), "sürüklerken wl_pointer olayı gitmemeli");
    d.s.ok("test button 272 0");
    d.s.wait("bırakma", || d.b.has(d.db, "drop") && d.a.has(d.src, "dnd_drop_performed"));
    assert_eq!(transfer(&d.s, &d.a, d.src, &d.b, off, "dosya"), "dosya");
    off_req(&d.b, off, offer::req::FINISH, &[]);
    off_req(&d.b, off, offer::req::DESTROY, &[]);
    d.s.wait("bitti", || d.a.has(d.src, "dnd_finished"));
    assert!(!d.a.has(d.src, "cancelled"));
    d.s.wait("imleç normale döner", || d.b.has(d.pb, "enter"));
    d.s.assert_healthy();
}

#[test]
fn unaccepted_drop_and_escape_cancel() {
    let (d, _) = drag(COPY);
    d.s.ok("test button 272 0");
    d.s.wait("iptal", || d.a.has(d.src, "cancelled"));
    d.s.sync(&d.b);
    assert!(!d.b.has(d.db, "drop") && d.b.has(d.db, "leave"));

    let (d, _) = drag(COPY);
    d.s.key(1, true);
    d.s.wait("Escape iptal eder", || d.a.has(d.src, "cancelled") && d.b.has(d.db, "leave"));
    d.s.key(1, false);
    d.s.ok("test button 272 0");
    d.s.sync(&d.b);
    assert!(!d.b.has(d.db, "drop"));
    d.s.assert_healthy();
}

#[test]
fn deaths_during_drag() {
    // Kaynak istemci ölür.
    let (d, _) = drag(COPY);
    d.s.kill_client(d.a);
    d.s.wait("hedeften ayrılma", || d.b.has(d.db, "leave"));
    d.s.ok("test button 272 0");
    d.s.assert_healthy();
    // Hedef pencere kapanır; sürükleme sürer ve boşta bırakılınca iptal olur.
    let (d, _) = drag(COPY);
    d.b.destroy_toplevel(d.wb);
    d.s.wait("pencere kapansın", || d.s.rect("b").is_none());
    assert!(!d.a.has(d.src, "cancelled"));
    d.s.point(2, 2);
    d.s.ok("test button 272 0");
    d.s.wait("iptal", || d.a.has(d.src, "cancelled"));
    d.s.assert_healthy();
}

#[test]
fn protocol_abuse_only_hurts_the_abuser() {
    // Bırakılmadan finish.
    let (d, off) = drag(COPY);
    off_req(&d.b, off, offer::req::FINISH, &[]);
    d.s.wait("b kapatılır", || d.b.is_closed());
    d.s.ok("test button 272 0");
    d.s.wait("a haberdar", || d.a.has(d.src, "cancelled"));
    // Kullanılmış kaynak yeniden kullanılamaz.
    select(&d.a, d.da, d.src, 0);
    d.s.wait("a kapatılır", || d.a.is_closed());
    d.s.assert_healthy();
}

/// Seçim odaktaki istemciye sorulmadan duyurulur: dev tür listesi ya da seçim yağmuru onu düşürmemeli.
#[test]
fn huge_or_rapid_selections_do_not_disconnect_the_focused_client() {
    use jw_wire::proto::{zwlr_data_control_device_v1 as cd, zwlr_data_control_manager_v1 as cm, zwlr_data_control_source_v1 as cs};
    let s = Srv::start();
    let b = s.client();
    let db = device(&b);
    s.window(&b, "b", 0x0000ff);
    let a = s.client();
    let (m, seat) = (a.global(&cm::INTERFACE), a.global(&wl_seat::INTERFACE));
    let new_source = |mimes: usize, len: usize| {
        let o = a.obj(&cs::INTERFACE);
        a.req(m, &cm::INTERFACE, cm::req::CREATE_DATA_SOURCE, &[Arg::NewId(o)]);
        for n in 0..mimes {
            a.req(o, &cs::INTERFACE, cs::req::OFFER, &[text(&format!("{n}/{}", "x".repeat(len)))]);
            s.pump();
        }
        o
    };
    let all: Vec<u32> = std::iter::once(new_source(400, 60_000)).chain((0..400).map(|_| new_source(8, 4000))).collect();
    let last = new_source(1, 1);
    s.sync(&a);
    let d = a.obj(&cd::INTERFACE);
    a.req(m, &cm::INTERFACE, cm::req::GET_DATA_DEVICE, &[Arg::NewId(d), Arg::Object(seat)]);
    for o in all.iter().chain([&last]) {
        a.req(d, &cd::INTERFACE, cd::req::SET_SELECTION, &[Arg::Object(*o)]);
    }
    // Hemen yok edilir: saldırgan kendi tekliflerini almaz.
    a.req(d, &cd::INTERFACE, cd::req::DESTROY, &[]);
    s.sync(&a);
    s.sync(&b);
    assert!(!b.is_closed(), "odaktaki istemci koparıldı");
    let off = b.last(db, "selection", |e| e.u(0)).unwrap();
    s.wait("son seçimin türü", || b.last(off, "offer", |e| matches!(&e.args[0], Arg::Str(Some(m)) if m == "0/x")) == Some(true));
}

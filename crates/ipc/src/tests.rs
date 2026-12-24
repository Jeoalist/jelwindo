use crate::*;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Fake {
    snap: Snapshot,
    ran: Vec<Command>,
}
impl Host for Fake {
    fn snapshot(&self) -> Snapshot {
        self.snap.clone()
    }
    fn run(&mut self, cmd: Command) -> Result<(), String> {
        self.ran.push(cmd);
        Ok(())
    }
}

fn fake() -> Fake {
    let ws = |id: i32| WsRef { id, name: id.to_string() };
    let win = |addr, id, class: &str, title: &str| Client {
        addr,
        workspace: ws(id),
        class: class.into(),
        title: title.into(),
        pid: addr as i32,
        ..Default::default()
    };
    Fake {
        snap: Snapshot {
            monitors: vec![Monitor {
                name: "eDP-2".into(),
                w: 1920,
                h: 1200,
                scale: 1.5,
                focused: true,
                active_workspace: ws(1),
                ..Default::default()
            }],
            workspaces: [1, 2, 5]
                .map(|id| Workspace { id, name: id.to_string(), windows: 1, ..Default::default() })
                .to_vec(),
            clients: vec![win(0xa1, 1, "ghostty", "a \"b\"\n\\"), win(0xb2, 2, "code", "gemini-popup")],
            active_workspace: 1,
            active_window: Some(0xa1),
            ..Default::default()
        },
        ran: Vec::new(),
    }
}

fn ask(h: &mut Fake, req: &str) -> String {
    request::handle(req, h, false)
}

fn disp(req: &str) -> Dispatch {
    let mut h = fake();
    let r = ask(&mut h, &format!("/dispatch {req}"));
    assert_eq!(r, "ok", "{req}");
    match h.ran.pop() {
        Some(Command::Dispatch(d)) => d,
        o => panic!("{req}: {o:?}"),
    }
}

#[test]
fn classic_and_lua_agree() {
    for (classic, lua, want) in [
        ("workspace 3", "hl.dsp.focus({ workspace = 3 })", Dispatch::Workspace(WsSel::Id(3))),
        ("workspace e+1", "hl.dsp.focus({workspace='e+1'})", Dispatch::Workspace(WsSel::RelativeOpen(1))),
        ("exec foo \"a b\"", r#"hl.dsp.exec_cmd("foo \"a b\"")"#, Dispatch::Exec("foo \"a b\"".into())),
        ("exit", "return hl.dispatch(hl.dsp.exit());", Dispatch::Exit),
        ("killactive", "hl.dsp.window.close()", Dispatch::CloseWindow(Sel::Active)),
        ("togglefloating", "hl.dsp.window.float({ action = \"toggle\" })", Dispatch::ToggleFloating(Sel::Active)),
        ("fullscreen 1", "hl.dsp.window.fullscreen({ mode = \"maximized\" })", Dispatch::Fullscreen(Sel::Active, 1)),
        (
            "movetoworkspacesilent special:magic",
            "hl.dsp.window.move({ workspace = \"special:magic\", follow = false })",
            Dispatch::MoveToWorkspace { ws: WsSel::Special("magic".into()), silent: true, win: Sel::Active },
        ),
        ("togglespecialworkspace magic", "hl.dsp.workspace.toggle_special(\"magic\")", Dispatch::ToggleSpecial("magic".into())),
        ("movefocus l", "hl.dsp.focus({ direction = \"left\" })", Dispatch::MoveFocus(Dir::Left)),
        ("togglesplit", "hl.dsp.layout(\"togglesplit\")", Dispatch::ToggleSplit),
        ("layoutmsg cyclewidth", "hl.dsp.layout(\"colresize +conf\")", Dispatch::CycleWidth),
        (
            "resizeactive exact 50% 300",
            "hl.dsp.window.resize({ x = 640, y = 300, relative = false })",
            Dispatch::ResizeActive { dx: 640, dy: 300, exact: true },
        ),
        (
            "movewindowpixel exact 10 20,title:gemini-popup",
            "hl.dsp.window.move({ x = 10, y = 20, window = \"title:gemini-popup\" })",
            Dispatch::MoveWindowPixel { win: Sel::Title("gemini-popup".into()), dx: 10, dy: 20, exact: true },
        ),
        ("dpms off", "hl.dsp.dpms({ action = \"off\" })", Dispatch::Dpms(Some(false))),
    ] {
        assert_eq!(disp(classic), want);
        assert_eq!(disp(lua), want);
    }
}

#[test]
fn bad_dispatches_never_run() {
    for r in [
        "",
        "nosuch",
        "workspace",
        "workspace x",
        "workspace 0",
        "workspace 99999999999",
        "exec",
        "closewindow",
        "closewindow class:nosuch",
        "closewindow address:0xzz",
        "movefocus q",
        "resizeactive 1",
        "resizeactive exact 0 0",
        "resizeactive nan inf",
        "hl.dsp.focus({ workspace = 3, foo = 1 })",
        "hl.dsp.focus(",
        "hl.dsp.exec_cmd(\"a",
        "hl.dsp.exec_cmd(os.getenv(\"X\"))",
        "hl.dsp.exit() hl.dsp.exit()",
        "hl.dsp.window.kill()",
        "hl.exec_cmd('x')",
        "hl.dsp.focus({ workspace = {{{{{{{}}}}}}} })",
    ] {
        let mut h = fake();
        let out = ask(&mut h, &format!("/dispatch {r}"));
        assert!(out != "ok" && !out.is_empty() && h.ran.is_empty(), "{r}: {out}");
    }
}

#[test]
fn set_unset_is_idempotent() {
    let mut h = fake();
    assert_eq!(ask(&mut h, "/dispatch settiled"), "ok");
    assert!(h.ran.is_empty());
    assert_eq!(ask(&mut h, "/dispatch hl.dsp.window.float({ action = \"set\" })"), "ok");
    assert_eq!(h.ran, [Command::Dispatch(Dispatch::ToggleFloating(Sel::Active))]);
}

#[test]
fn batch_flags_and_misc() {
    let mut h = fake();
    h.snap.cursor = (10.7, 20.0);
    assert_eq!(ask(&mut h, "cursorpos"), "10, 20");
    assert_eq!(ask(&mut h, "[[BATCH]]cursorpos ; j/cursorpos;"), "10, 20\n\n\n\n{\n    \"x\": 10,\n    \"y\": 20\n}\n");
    assert_eq!(ask(&mut h, "[[BATCH]]/dispatch exec sh -c \"a; b\";/dispatch hl.dsp.exit()"), "ok\n\n\nok");
    assert_eq!(h.ran.len(), 2);
    assert_eq!(ask(&mut h, "[[BATCH]]/notify 1 2 0 don't;/reload"), "ok\n\n\nok");
    assert!(ask(&mut h, &("[[BATCH]]".to_owned() + &"splash;".repeat(9999))).ends_with("batch too large"));
    let n = h.ran.len();
    for r in ["keyword general:gaps_in 5", "setcursor ../x 24", "setcursor a 0", "screenshot rel.png", "test key 30 1", "bogus", ""] {
        assert_ne!(ask(&mut h, r), "ok", "{r}");
    }
    assert_eq!(h.ran.len(), n);
    assert_eq!(ask(&mut h, "getoption animations:enabled"), "bool: false\nset: true");
    assert_eq!(ask(&mut h, "j/getoption nosuch"), "no such option");
}

#[test]
fn test_input_needs_flag() {
    let mut h = fake();
    assert_eq!(request::handle("test key 30 1", &mut h, true), "ok");
    assert_eq!(request::handle("test swipe update 5 -1", &mut h, true), "ok");
    assert_eq!(request::handle("test motion nan 1", &mut h, true), "invalid test input");
    assert_eq!(h.ran.len(), 2);
}

#[test]
fn json_escapes_and_empty_states() {
    let mut h = fake();
    assert!(ask(&mut h, "j/clients").contains(r#""title": "a \"b\"\n\\""#));
    assert!(ask(&mut h, "clients").contains("\ttitle: a \"b\" \\\n"));
    let mut e = Fake::default();
    assert_eq!(ask(&mut e, "j/clients"), "[]");
    assert_eq!(ask(&mut e, "j/activewindow"), "{}");
    assert_eq!(ask(&mut e, "activewindow"), "Invalid");
}

#[test]
fn selectors() {
    let s = fake().snap;
    assert_eq!(WsSel::RelativeOpen(1).resolve(&s), Some(2));
    assert_eq!(WsSel::RelativeOpen(-1).resolve(&s), Some(5));
    assert!(WsSel::RelativeOpen(i32::MIN).resolve(&s).is_some());
    assert_eq!(WsSel::Relative(i32::MIN).resolve(&s), Some(1));
    assert_eq!(WsSel::Empty.resolve(&s), Some(3));
    assert_eq!(Sel::Title("^(gemini-popup)$".into()).resolve(&s), Some(0xb2));
    assert_eq!(Sel::Class("gho.*".into()).resolve(&s), Some(0xa1));
    assert_eq!(Sel::Class("gho".into()).resolve(&s), None);
    let m = |p: &str, t: &str| Pattern::new(p).unwrap().matches(t);
    assert!(m("a+b?c*", "aac") && !m("a+", "") && m("x|yy", "yy") && m("a\\.b", "a.b") && !m("a\\.b", "axb"));
    assert!(m(&"a*".repeat(500), &"a".repeat(3000)));
    assert!(Pattern::new("[a]").is_err() && Pattern::new("*").is_err() && Pattern::new("(a").is_err());
}

// ---- soketler ----

struct Rig {
    ipc: Ipc,
    host: Fake,
    dir: PathBuf,
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
impl Rig {
    fn new() -> Rig {
        static N: AtomicU32 = AtomicU32::new(0);
        // sun_path 108 baytla sınırlı: kısa yol.
        let dir = PathBuf::from(format!("/tmp/jwipc-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir(&dir).unwrap();
        Rig { ipc: Ipc::new(&dir, "jelwindo_1_2").unwrap(), host: fake(), dir }
    }
    fn connect(&mut self, name: &str) -> UnixStream {
        let s = UnixStream::connect(self.dir.join("hypr/jelwindo_1_2").join(name)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        self.pump();
        s
    }
    fn pump(&mut self) {
        for _ in 0..8 {
            self.ipc.dispatch(self.ipc.fds()[0].0, &mut self.host);
        }
    }
}

#[test]
fn request_roundtrip_with_large_reply() {
    let mut r = Rig::new();
    r.host.snap.clients = (0..2000).map(|i| Client { addr: i + 1, title: "x".repeat(100), ..Default::default() }).collect();
    let mut c = r.connect(".socket.sock");
    c.write_all(b"j/clients").unwrap();
    c.set_nonblocking(true).unwrap();
    let mut out = Vec::new();
    let end = Instant::now() + Duration::from_secs(4);
    loop {
        r.pump();
        let mut b = [0; 65536];
        match c.read(&mut b) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&b[..n]),
            Err(_) => assert!(Instant::now() < end),
        }
    }
    assert!(out.len() > 1_000_000 && out.ends_with(b"}]"));
    assert_eq!(r.ipc.peer_count(), 0);
}

#[test]
fn hostile_clients_are_bounded() {
    let mut r = Rig::new();
    // Sessiz bağlantılar yenisini engellemez.
    let idle: Vec<_> = (0..100).map(|_| r.connect(".socket.sock")).collect();
    assert!(r.ipc.peer_count() <= 64);
    let mut c = r.connect(".socket.sock");
    c.write_all(b"splash").unwrap();
    r.pump();
    let mut s = String::new();
    c.read_to_string(&mut s).unwrap();
    assert_eq!(s, "jelwindo");
    // Süre dolunca hepsi kapanır; zamanlayıcı fd'yi uyandırır.
    std::thread::sleep(crate::server::REQUEST_TIMEOUT + Duration::from_millis(50));
    r.pump();
    assert_eq!(r.ipc.peer_count(), 0);
    drop(idle);
    // Bitmeyen istek kesilir.
    let mut c = r.connect(".socket.sock");
    c.set_nonblocking(true).unwrap();
    let mut sent = 0;
    while let Ok(n) = c.write(&[b'a'; 4096]) {
        sent += n;
    }
    assert!(sent > 65536);
    r.pump();
    assert_eq!(r.ipc.peer_count(), 0);
    // Geçersiz UTF-8 paniklemez.
    let mut c = r.connect(".socket.sock");
    c.write_all(&[0xff, 0xfe, 0, b'/', 0xc3]).unwrap();
    r.pump();
    let mut s = String::new();
    c.read_to_string(&mut s).unwrap();
    assert_eq!(s, "unknown request");
}

#[test]
fn events_reach_listeners_and_slow_ones_are_dropped() {
    let mut r = Rig::new();
    let mut good = r.connect(".socket2.sock");
    let _slow = r.connect(".socket2.sock");
    good.write_all(b"gereksiz").unwrap();
    r.pump();
    r.ipc.emit(&IpcEvent::Workspace { id: 3, name: "3".into() });
    r.ipc.emit(&IpcEvent::ActiveWindow { class: "c".into(), title: "a\nb".into(), addr: Some(0xa1) });
    r.ipc.emit(&IpcEvent::ActiveWindow { class: String::new(), title: String::new(), addr: None });
    let mut b = [0; 4096];
    let n = good.read(&mut b).unwrap();
    assert_eq!(
        std::str::from_utf8(&b[..n]).unwrap(),
        "workspace>>3\nworkspacev2>>3,3\nactivewindow>>c,a b\nactivewindowv2>>a1\nactivewindow>>,\nactivewindowv2>>\n"
    );
    r.ipc.emit(&IpcEvent::OpenLayer("ş".repeat(3000)));
    let n = good.read(&mut b).unwrap();
    assert!(n <= 1025 && std::str::from_utf8(&b[..n]).is_ok());
    for _ in 0..2000 {
        r.ipc.emit(&IpcEvent::OpenLayer("x".repeat(900)));
        while good.read(&mut b).unwrap() == b.len() {}
    }
    assert_eq!(r.ipc.peer_count(), 1);
    drop(good);
    r.pump();
    assert_eq!(r.ipc.peer_count(), 0);
}

#[test]
fn files_and_double_start() {
    let r = Rig::new();
    let d = r.dir.join("hypr/jelwindo_1_2");
    r.ipc.set_wayland_display("wayland-7").unwrap();
    assert_eq!(std::fs::read_to_string(d.join("hyprland.lock")).unwrap(), format!("{}\nwayland-7\n", std::process::id()));
    assert!(Ipc::new(&r.dir, "jelwindo_1_2").is_err());
    assert!(Ipc::new(&r.dir, "../x").is_err());
    let dir = r.dir.clone();
    let other = Ipc::new(&dir, "jelwindo_3_4").unwrap();
    drop(other);
    assert!(!dir.join("hypr/jelwindo_3_4").exists() && d.exists());
}

//! `hyprctl` uyumunu denemek için pencere sistemi olmayan sahte sunucu.
//!
//!   scripts/test-env.sh bash -c 'target/debug/examples/fake_server & sleep .3; . $XDG_RUNTIME_DIR/env; hyprctl monitors'
//!
//! Çalıştırılan komutları stderr'e yazar; exec gerçekten çalıştırılmaz. Canlı oturumda başlatılmaz.

use jw_ipc::*;
use jw_sys::Epoll;

struct Fake {
    snap: Snapshot,
    events: Vec<IpcEvent>,
    exit: bool,
}

impl Host for Fake {
    fn snapshot(&self) -> Snapshot {
        self.snap.clone()
    }
    fn run(&mut self, cmd: Command) -> Result<(), String> {
        eprintln!("komut: {cmd:?}");
        match cmd {
            Command::Dispatch(Dispatch::Workspace(sel)) => {
                let id = sel.resolve(&self.snap).ok_or("workspace not found")?;
                self.snap.active_workspace = id;
                self.snap.monitors[0].active_workspace = ws(id);
                self.events.push(IpcEvent::Workspace { id, name: id.to_string() });
            }
            Command::Dispatch(Dispatch::Exit) => self.exit = true,
            Command::Reload => self.events.push(IpcEvent::ConfigReloaded),
            _ => {}
        }
        Ok(())
    }
    fn option(&self, name: &str) -> Option<OptionValue> {
        Some(match name {
            "general:gaps_in" => OptionValue::Gaps([1; 4]),
            "general:border_size" => OptionValue::Int(1),
            "general:layout" => OptionValue::Str("dwindle".into()),
            "input:sensitivity" => OptionValue::Float(0.0),
            "general:col.active_border" => OptionValue::Gradient(vec![0xeea7c080, 0xee83c092], 45),
            _ => return None,
        })
    }
    fn binds(&self) -> Vec<Bind> {
        vec![Bind { modmask: 64, key: "Q".into(), action: "exec".into(), arg: "ghostty".into(), ..Default::default() }]
    }
}

fn ws(id: i32) -> WsRef {
    WsRef { id, name: id.to_string() }
}

fn main() -> std::io::Result<()> {
    if std::env::var_os("JW_TEST_ENV").is_none() {
        eprintln!("yalnızca scripts/test-env.sh içinde çalışır");
        std::process::exit(1);
    }
    let run = std::path::PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").expect("XDG_RUNTIME_DIR"));
    let window = |addr, id, class: &str, title: &str, hist| Client {
        addr,
        at: (11, 11),
        size: (1258, 778),
        workspace: ws(id),
        class: class.into(),
        title: title.into(),
        initial_class: class.into(),
        initial_title: title.into(),
        pid: 4060,
        focus_history_id: hist,
        stable_id: 0x18000000 + addr,
        ..Default::default()
    };
    let wspace = |id: i32, last, title: &str| Workspace {
        id,
        name: id.to_string(),
        monitor: "eDP-2".into(),
        windows: 1,
        last_window: Some(last),
        last_window_title: title.into(),
        layout: "dwindle".into(),
        ..Default::default()
    };
    let layer = |addr, level, h, ns: &str| Layer {
        addr,
        monitor: "eDP-2".into(),
        level,
        w: 1280,
        h,
        namespace: ns.into(),
        pid: 1174,
        ..Default::default()
    };
    let mut host = Fake {
        snap: Snapshot {
            monitors: vec![Monitor {
                name: "eDP-2".into(),
                description: "China Star Optoelectronics Technology Co., Ltd MNG007QX2-1".into(),
                make: "China Star Optoelectronics Technology Co., Ltd".into(),
                model: "MNG007QX2-1".into(),
                w: 1920,
                h: 1200,
                mm_w: 340,
                mm_h: 220,
                refresh_mhz: 144002,
                scale: 1.5,
                focused: true,
                active_workspace: ws(1),
                modes: vec![(1920, 1200, 144002), (1920, 1200, 60001)],
                ..Default::default()
            }],
            workspaces: vec![wspace(1, 0xa1, "uçbirim"), wspace(2, 0xb2, "gemini-popup")],
            clients: vec![window(0xa1, 1, "com.mitchellh.ghostty", "uçbirim", 0), window(0xb2, 2, "gjs", "gemini-popup", 1)],
            layers: vec![layer(0xc3, 0, 800, "hyprpaper"), layer(0xd4, 2, 29, "bar")],
            active_workspace: 1,
            active_window: Some(0xa1),
            cursor: (544.4, 541.9),
            devices: Devices {
                mice: vec![Mouse { addr: 1, name: "fare".into(), scroll_factor: -1.0, ..Default::default() }],
                keyboards: vec![Keyboard {
                    addr: 2,
                    name: "klavye".into(),
                    layout: "tr".into(),
                    active_keymap: "Turkish".into(),
                    main: true,
                    ..Default::default()
                }],
                switches: vec![(3, "Lid Switch".into())],
            },
            version: env!("CARGO_PKG_VERSION").into(),
        },
        events: Vec::new(),
        exit: false,
    };
    let mut ipc = Ipc::new(&run, &make_signature())?;
    ipc.set_wayland_display("wayland-9")?;
    ipc.set_test_enabled(std::env::args().any(|a| a == "--test-ipc"));
    std::fs::write(run.join("env"), format!("export HYPRLAND_INSTANCE_SIGNATURE={}\n", ipc.signature()))?;

    let epoll = Epoll::new()?;
    for (fd, write) in ipc.fds() {
        epoll.add(fd, fd as u64, true, write)?;
    }
    let mut ready = Vec::new();
    while !host.exit {
        epoll.wait(&mut ready, -1)?;
        for e in &ready {
            ipc.dispatch(e.token as i32, &mut host);
        }
        for ev in std::mem::take(&mut host.events) {
            ipc.emit(&ev);
        }
    }
    Ok(())
}

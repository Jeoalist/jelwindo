//! Hyprland uyumlu IPC'nin sunucu tarafı: durum görüntüsü ve komutlar. Protokol `jw-ipc`'dedir.
//!
//! Pencere adresi `Wid`'dir. Olaylar oluştukları yerde `Server::ipc_events`'e konur, burada üretilmez.

use crate::state::*;
use crate::{info, warn};
use jw_backend::{BackendEvent, ScrollSource};
use jw_config::{Action, Direction, LayoutKind, TriggerKey, WorkspaceTarget};
use jw_ipc::{self as ipc, Command, Dispatch, Host, OptionValue, Sel, TestInput, WsSel};
use std::path::Path;

/// Tekerleğin bir tıkı: 15 birim = 120 (v120).
const WHEEL_STEP: f64 = 15.0;

fn dir(d: ipc::Dir) -> Direction {
    match d {
        ipc::Dir::Left => Direction::Left,
        ipc::Dir::Right => Direction::Right,
        ipc::Dir::Up => Direction::Up,
        ipc::Dir::Down => Direction::Down,
    }
}

fn layout_name(k: LayoutKind) -> &'static str {
    match k {
        LayoutKind::Dwindle => "dwindle",
        LayoutKind::Master => "master",
        LayoutKind::Scroll => "scroll",
    }
}

/// Keymap metnindeki grup adı, ör. `Turkish`. `xkb_types` bölümünde de `name[1]` vardır, o atlanır.
fn keymap_name(text: &str) -> Option<&str> {
    let text = &text[text.find("xkb_symbols")?..];
    let at = text.find("name[1]=").or_else(|| text.find("name[Group1]="))?;
    text[at..].split('"').nth(1)
}

/// Eylemin ayar dosyasındaki adı ve değeri.
fn describe(a: &Action) -> (&'static str, String) {
    let d = |d: &Direction| {
        match d {
            Direction::Left => "left",
            Direction::Right => "right",
            Direction::Up => "up",
            Direction::Down => "down",
        }
        .to_string()
    };
    let w = |t: &WorkspaceTarget| match t {
        WorkspaceTarget::Id(n) => n.to_string(),
        WorkspaceTarget::Relative(n) => format!("{n:+}"),
        WorkspaceTarget::Existing(n) => format!("e{n:+}"),
    };
    let none = String::new;
    match a {
        Action::Exec(c) => ("exec", c.clone()),
        Action::Close => ("close", none()),
        Action::Quit => ("quit", none()),
        Action::Float => ("float", none()),
        Action::Fullscreen => ("fullscreen", none()),
        Action::ToggleSplit => ("togglesplit", none()),
        Action::CycleWidth => ("cyclewidth", none()),
        Action::Focus(x) => ("focus", d(x)),
        Action::MoveWindow(x) => ("movewindow", d(x)),
        Action::Workspace(t) => ("workspace", w(t)),
        Action::MoveToWorkspace(t) => ("movetoworkspace", w(t)),
        Action::ToggleSpecial(n) => ("togglespecial", n.clone()),
        Action::MoveToSpecial(n) => ("movetospecial", n.clone()),
        Action::MoveMouse => ("movemouse", none()),
        Action::ResizeMouse => ("resizemouse", none()),
        Action::Reload => ("reload", none()),
        Action::Pseudo => ("pseudo", none()),
    }
}

/// BGRX → RGBA.
fn to_rgba(mut px: Vec<u8>) -> Vec<u8> {
    for p in px.chunks_exact_mut(4) {
        p.swap(0, 2);
        p[3] = 255;
    }
    px
}

impl Server {
    /// Kenarlıksız içerik: küresel mantıksal konum ve boyut.
    fn content_rect(&self, w: &Win) -> Rect {
        let Some(o) = self.win_out(w) else { return w.rect };
        let b = self.win_box(w, o);
        let (x, y) = self.surface_origin(w.surf).unwrap_or((w.rect.x, w.rect.y));
        let (sw, sh) = if w.floating && w.fs == 0 { w.size } else { b.size };
        Rect::new(x, y, sw, sh)
    }

    fn snap_monitors(&self) -> Vec<ipc::Monitor> {
        self.outs
            .iter()
            .map(|o| {
                let (i, l, u) = (&o.info, o.logical(), o.usable);
                ipc::Monitor {
                    id: o.id as i32,
                    name: i.name.clone(),
                    description: format!("{} {}", i.make, i.model),
                    make: i.make.clone(),
                    model: i.model.clone(),
                    w: o.w,
                    h: o.h,
                    mm_w: i.mm_w,
                    mm_h: i.mm_h,
                    refresh_mhz: i.refresh_mhz,
                    x: o.x,
                    y: o.y,
                    active_workspace: self.ws_ref(o.ws),
                    special_workspace: o.special.map(|s| self.ws_ref(s)),
                    reserved: [u.x - l.x, u.y - l.y, l.x + l.w - u.x - u.w, l.y + l.h - u.y - u.h],
                    scale: o.scale,
                    focused: o.id == self.focused_out,
                    dpms: self.dpms,
                    modes: i.modes.clone(),
                    hw_cursor: self.ptr.hw,
                    backend: self.opts.backend_name.into(),
                    ..Default::default()
                }
            })
            .collect()
    }

    fn snap_workspaces(&self) -> Vec<ipc::Workspace> {
        self.wss
            .values()
            .map(|s| {
                let wins = || self.wins.values().filter(|w| w.mapped && w.ws == s.id);
                let last = wins().max_by_key(|w| w.focus_at);
                ipc::Workspace {
                    id: s.id,
                    name: s.name.clone(),
                    monitor: self.out(s.out).map(|o| o.info.name.clone()).unwrap_or_default(),
                    monitor_id: s.out as i32,
                    windows: wins().count() as u32,
                    has_fullscreen: s.fullscreen.is_some(),
                    last_window: last.map(|w| w.id),
                    last_window_title: last.map(|w| w.title.clone()).unwrap_or_default(),
                    persistent: false,
                    layout: layout_name(self.cfg.general.layout).into(),
                }
            })
            .collect()
    }

    fn snap_clients(&self) -> Vec<ipc::Client> {
        let mut order: Vec<(u64, Wid)> = self.wins.values().filter(|w| w.mapped).map(|w| (w.focus_at, w.id)).collect();
        order.sort_unstable_by(|a, b| b.cmp(a));
        // `places()` ile aynı sıra: özel alan açık olduğu ekranda ötekilerin üstündedir.
        let special = |w: &Win| self.outs.iter().any(|o| o.special == Some(w.ws));
        let mut stack: Vec<&Win> = self.wins.values().filter(|w| w.mapped).collect();
        stack.sort_by_key(|w| (special(w), w.stack_key()));
        let idle: Vec<Sid> = self.idle_inhibitors.iter().map(|i| self.root(i.2)).collect();
        self.wins
            .values()
            .filter(|w| w.mapped)
            .map(|w| {
                let r = self.content_rect(w);
                let visible = self.win_visible(w);
                ipc::Client {
                    addr: w.id,
                    visible,
                    accepts_input: visible,
                    at: (r.x, r.y),
                    size: (r.w, r.h),
                    workspace: self.ws_ref(w.ws),
                    floating: w.floating,
                    monitor: self.wss.get(&w.ws).map_or(-1, |s| s.out as i32),
                    class: w.app_id.clone(),
                    title: w.title.clone(),
                    initial_class: w.initial_app_id.clone(),
                    initial_title: w.initial_title.clone(),
                    pid: self.clients.get(&w.client).map_or(-1, |c| c.pid),
                    xwayland: self.is_x11(w.client),
                    pinned: w.pinned,
                    fullscreen: w.fs,
                    fullscreen_client: w.fs,
                    focus_history_id: order.iter().position(|o| o.1 == w.id).unwrap_or(0) as i32,
                    inhibiting_idle: idle.contains(&w.surf),
                    stable_id: w.id,
                    stack: stack.iter().position(|s| s.id == w.id).unwrap_or(0) as i32,
                    pixels: self.win_out(w).map_or([0; 4], |o| {
                        let c = self.win_box(w, o).content;
                        [c.x, c.y, c.w, c.h]
                    }),
                    ..Default::default()
                }
            })
            .collect()
    }

    fn snap_layers(&self) -> Vec<ipc::Layer> {
        self.layers
            .iter()
            .filter(|(_, l)| l.mapped)
            .map(|(id, l)| ipc::Layer {
                addr: *id as u64,
                monitor: self.out(l.out).map(|o| o.info.name.clone()).unwrap_or_default(),
                level: l.cur.layer.min(3) as u8,
                x: l.rect.x,
                y: l.rect.y,
                w: l.rect.w,
                h: l.rect.h,
                namespace: l.namespace.clone(),
                pid: self.clients.get(&l.client).map_or(-1, |c| c.pid),
            })
            .collect()
    }

    /// Arka uç aygıtları tek tek bildirmez; hepsi tek klavye ve tek fare olarak görünür.
    fn snap_devices(&self) -> ipc::Devices {
        let (i, leds) = (&self.cfg.input, self.kb.state.leds());
        ipc::Devices {
            mice: vec![ipc::Mouse {
                addr: 1,
                name: "jelwindo-pointer".into(),
                default_speed: i.sensitivity,
                scroll_factor: i.touchpad.scroll_factor,
            }],
            keyboards: vec![ipc::Keyboard {
                addr: 2,
                name: "jelwindo-keyboard".into(),
                layout: i.kb_layout.clone(),
                variant: i.kb_variant.clone(),
                options: i.kb_options.clone(),
                active_keymap: keymap_name(self.kb.keymap.text()).unwrap_or(&i.kb_layout).into(),
                caps_lock: leds.caps,
                num_lock: leds.num,
                main: true,
                ..Default::default()
            }],
            switches: Vec::new(),
        }
    }

    fn pick(&self, s: &Sel) -> Result<Wid, String> {
        let w = match s {
            Sel::Active => self.active,
            s => s.resolve(&self.snapshot()),
        };
        w.filter(|w| self.wins.get(w).is_some_and(|w| w.mapped)).ok_or_else(|| "pencere bulunamadı".into())
    }

    fn pick_ws(&mut self, s: &WsSel) -> Result<i32, String> {
        match s {
            WsSel::Id(n) if *n >= 1 => Ok(*n),
            WsSel::Id(n) => Err(format!("geçersiz çalışma alanı {n}")),
            // Ayardaki kısayollarla aynı sınırlar geçerli olsun.
            WsSel::Relative(d) => {
                let max = self.cfg.general.workspaces as i32;
                Ok(self.resolve_ws(WorkspaceTarget::Relative((*d).clamp(-max, max))))
            }
            WsSel::RelativeOpen(d) => Ok(self.resolve_ws(WorkspaceTarget::Existing(d % (1 << 16)))),
            WsSel::Previous => self.out(self.focused_out).map(|o| o.prev_ws).ok_or_else(|| "çıktı yok".into()),
            WsSel::Special(n) => Ok(self.special_id(n)),
            WsSel::Name(n) => match self.wss.values().find(|w| w.name == *n) {
                Some(w) => Ok(w.id),
                None => Err(format!("'{n}' adlı çalışma alanı yok")),
            },
            WsSel::Empty => s.resolve(&self.snapshot()).ok_or_else(|| "boş çalışma alanı yok".into()),
        }
    }

    fn resize_window(&mut self, w: Wid, dx: i32, dy: i32, exact: bool) -> Result<(), String> {
        let (dx, dy) = if exact {
            if dx < 1 || dy < 1 {
                return Err("boyut pozitif olmalı".into());
            }
            let win = self.wins.get(&w).ok_or("pencere bulunamadı")?;
            let cur = if win.floating { win.want } else { (win.rect.w, win.rect.h) };
            (dx.saturating_sub(cur.0), dy.saturating_sub(cur.1))
        } else {
            (dx, dy)
        };
        self.resize_by(w, dx, dy);
        Ok(())
    }

    fn move_window(&mut self, w: Wid, dx: i32, dy: i32, exact: bool) -> Result<(), String> {
        let win = self.wins.get(&w).ok_or("pencere bulunamadı")?;
        if !win.floating {
            return Err("yalnızca yüzen pencere taşınabilir".into());
        }
        let (dx, dy) = if exact {
            let at = self.content_rect(win);
            (dx.saturating_sub(at.x), dy.saturating_sub(at.y))
        } else {
            (dx, dy)
        };
        self.move_by(w, dx, dy);
        Ok(())
    }

    fn ipc_dispatch(&mut self, d: Dispatch) -> Result<(), String> {
        match d {
            Dispatch::Exec(c) => return self.exec(&c),
            Dispatch::CloseWindow(s) => {
                let w = self.pick(&s)?;
                self.close_window(w);
            }
            Dispatch::Workspace(WsSel::Special(n)) => self.toggle_special(&n),
            Dispatch::Workspace(s) => {
                let id = self.pick_ws(&s)?;
                self.switch_ws(id);
            }
            Dispatch::MoveToWorkspace { ws, silent, win } => {
                let w = self.pick(&win)?;
                let id = self.pick_ws(&ws)?;
                self.move_to_ws(w, id, !silent);
            }
            Dispatch::ToggleSpecial(n) => self.toggle_special(&n),
            Dispatch::ToggleFloating(s) => {
                let w = self.pick(&s)?;
                self.toggle_float(w);
            }
            Dispatch::Fullscreen(s, mode) => {
                let w = self.pick(&s)?;
                let want = if mode == 1 { 1 } else { 2 };
                let now = self.wins.get(&w).map_or(0, |w| w.fs);
                self.set_fullscreen(w, if now == want { 0 } else { want });
            }
            Dispatch::MoveFocus(d) => self.focus_dir(dir(d)),
            Dispatch::MoveWindow(d) => self.move_dir(dir(d)),
            Dispatch::FocusWindow(s) => {
                let w = self.pick(&s)?;
                self.show_window(w);
            }
            Dispatch::ToggleSplit => {
                let w = self.pick(&Sel::Active)?;
                self.toggle_split(w);
            }
            Dispatch::CycleWidth => {
                let w = self.pick(&Sel::Active)?;
                self.cycle_width(w);
            }
            Dispatch::Pseudo => {
                let w = self.pick(&Sel::Active)?;
                self.toggle_pseudo(w);
            }
            Dispatch::Pin(s) => {
                let w = self.pick(&s)?;
                if !self.wins.get(&w).is_some_and(|w| w.floating) {
                    return Err("yalnızca yüzen pencere sabitlenebilir".into());
                }
                self.set_pinned(w);
            }
            Dispatch::ResizeActive { dx, dy, exact } => {
                let w = self.pick(&Sel::Active)?;
                return self.resize_window(w, dx, dy, exact);
            }
            Dispatch::MoveActive { dx, dy, exact } => {
                let w = self.pick(&Sel::Active)?;
                return self.move_window(w, dx, dy, exact);
            }
            Dispatch::ResizeWindow { win, dx, dy, exact } => {
                let w = self.pick(&win)?;
                return self.resize_window(w, dx, dy, exact);
            }
            Dispatch::MoveWindowPixel { win, dx, dy, exact } => {
                let w = self.pick(&win)?;
                return self.move_window(w, dx, dy, exact);
            }
            Dispatch::Dpms(on) => {
                let on = on.unwrap_or(!self.dpms);
                self.set_dpms(on);
            }
            Dispatch::Exit => {
                info!("IPC: çıkış istendi");
                self.running = false;
            }
        }
        Ok(())
    }

    /// Odaktaki çıktının PNG'si. Kilitliyken yalnızca kilit ekranı görünür (`read_output` sahneyi öyle kurar).
    fn screenshot(&mut self, path: &Path) -> Result<(), String> {
        let o = self.out(self.focused_out).ok_or("çıktı yok")?;
        let (id, w, h) = (o.id, o.w, o.h);
        let px = self.read_output(id, Rect::new(0, 0, w, h), true).ok_or("ekran okunamadı")?;
        if px.len() < w as usize * h as usize * 4 {
            return Err("ekran okunamadı".into());
        }
        let png = jw_render::png::encode(&to_rgba(px), w as u32, h as u32);
        std::fs::write(path, png).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn test_input(&mut self, t: TestInput) -> Result<(), String> {
        let time = jw_sys::now_ms();
        let e = match t {
            TestInput::Key { code, pressed } => BackendEvent::Key { time, code, pressed },
            TestInput::Motion { dx, dy } => BackendEvent::Motion { time, dx, dy, raw_dx: dx, raw_dy: dy },
            TestInput::MotionAbs { x, y } => {
                let o = self.output_at(x, y).ok_or("konum hiçbir çıktıda değil")?;
                let (x, y) = ((x - o.x as f64) / o.lw as f64, (y - o.y as f64) / o.lh as f64);
                BackendEvent::MotionAbs { time, output: o.idx, x, y }
            }
            TestInput::Button { code, pressed } => BackendEvent::Button { time, code, pressed },
            TestInput::Scroll { dx, dy } => {
                let v = |d: f64| (d / WHEEL_STEP * 120.0).round() as i32;
                let v120 = (v(dx), v(dy));
                BackendEvent::Scroll { time, source: ScrollSource::Wheel, dx, dy, v120, stop: false }
            }
            TestInput::SwipeBegin { fingers } => BackendEvent::SwipeBegin { time, fingers },
            TestInput::SwipeUpdate { dx, dy } => BackendEvent::SwipeUpdate { time, dx, dy },
            TestInput::SwipeEnd { cancelled } => BackendEvent::SwipeEnd { time, cancelled },
        };
        self.input_event(e);
        Ok(())
    }
}

impl Host for Server {
    fn snapshot(&self) -> ipc::Snapshot {
        ipc::Snapshot {
            monitors: self.snap_monitors(),
            workspaces: self.snap_workspaces(),
            clients: self.snap_clients(),
            layers: self.snap_layers(),
            active_workspace: self.out(self.focused_out).map_or(1, |o| o.ws),
            active_window: self.active,
            cursor: (self.ptr.x, self.ptr.y),
            devices: self.snap_devices(),
            version: env!("CARGO_PKG_VERSION").into(),
        }
    }

    fn run(&mut self, cmd: Command) -> Result<(), String> {
        match cmd {
            Command::Dispatch(d) => self.ipc_dispatch(d),
            Command::Reload => {
                self.reload_config();
                Ok(())
            }
            Command::SetCursor(theme, size) => {
                self.cfg.cursor.theme = theme;
                self.cfg.cursor.size = size.clamp(8, 256);
                self.r.themes.clear();
                self.ptr.image_dirty = true;
                self.dirty_pointer = true;
                self.schedule_all();
                Ok(())
            }
            Command::Kill => {
                self.kill_pick = true;
                Ok(())
            }
            Command::Notify(t) => {
                // Bildirimleri çizmiyoruz; dunst gibi bir araç D-Bus'tan gösterir.
                info!("bildirim: {t}");
                Ok(())
            }
            Command::Screenshot(p) => self.screenshot(&p).inspect_err(|e| warn!("ekran görüntüsü alınamadı: {e}")),
            Command::Test(t) => self.test_input(t),
        }
    }

    fn option(&self, name: &str) -> Option<OptionValue> {
        let (g, i, c) = (&self.cfg.general, &self.cfg.input, &self.cfg.colors);
        Some(match name {
            "general:gaps_in" => OptionValue::Gaps([g.gaps_in; 4]),
            "general:gaps_out" => OptionValue::Gaps([g.gaps_out; 4]),
            "general:border_size" => OptionValue::Int(g.border_size as i64),
            "general:layout" => OptionValue::Str(layout_name(g.layout).into()),
            "general:col.active_border" => OptionValue::Gradient(vec![c.active_border.argb()], 0),
            "general:col.inactive_border" => OptionValue::Gradient(vec![c.inactive_border.argb()], 0),
            "input:kb_layout" => OptionValue::Str(i.kb_layout.clone()),
            "input:kb_variant" => OptionValue::Str(i.kb_variant.clone()),
            "input:kb_options" => OptionValue::Str(i.kb_options.clone()),
            "input:repeat_rate" => OptionValue::Int(i.repeat_rate as i64),
            "input:repeat_delay" => OptionValue::Int(i.repeat_delay as i64),
            "input:sensitivity" => OptionValue::Float(i.sensitivity),
            "input:follow_mouse" => OptionValue::Int(g.focus_follows_mouse as i64),
            "input:natural_scroll" => OptionValue::Bool(i.natural_scroll),
            "xwayland:enabled" => OptionValue::Bool(self.x11.display().is_some()),
            "input:touchpad:natural_scroll" => OptionValue::Bool(i.touchpad.natural_scroll),
            "input:touchpad:scroll_factor" => OptionValue::Float(i.touchpad.scroll_factor),
            "input:touchpad:disable_while_typing" => OptionValue::Bool(i.touchpad.disable_while_typing),
            _ => return None,
        })
    }

    fn binds(&self) -> Vec<ipc::Bind> {
        self.cfg
            .binds
            .iter()
            .map(|b| {
                let (key, keycode, mouse) = match &b.trigger.key {
                    TriggerKey::Keysym(k) => (k.clone(), 0, false),
                    TriggerKey::Code(n) => (String::new(), *n, false),
                    TriggerKey::Mouse(n) => (format!("mouse:{n}"), 0, true),
                    // Hyprland'de adlar tekerleğin tersinedir.
                    TriggerKey::WheelUp => ("mouse_down".into(), 0, false),
                    TriggerKey::WheelDown => ("mouse_up".into(), 0, false),
                };
                let (action, arg) = describe(&b.action);
                ipc::Bind {
                    modmask: b.trigger.mods.bits(),
                    key,
                    keycode,
                    action: action.into(),
                    arg,
                    repeat: b.repeat,
                    locked: b.locked,
                    mouse,
                }
            })
            .collect()
    }

    fn config_errors(&self) -> Vec<String> {
        self.cfg_errors.clone()
    }

    fn locked(&self) -> bool {
        self.lock.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keymap_group_name_is_found() {
        let (k, _) = jw_xkb::Keymap::from_names_or_embedded("tr", "", "");
        assert_eq!(keymap_name(k.text()), Some("Turkish"));
        assert_eq!(keymap_name("name[1]="), None);
    }

    #[test]
    fn pixels_become_opaque_rgba() {
        assert_eq!(to_rgba(vec![1, 2, 3, 0, 4, 5, 6, 7]), [3, 2, 1, 255, 6, 5, 4, 255]);
    }

    #[test]
    fn actions_keep_their_config_names() {
        for (name, arg) in [("exec", "foo"), ("workspace", "3"), ("workspace", "e+1"), ("focus", "left"), ("togglespecial", "magic")] {
            let a = Action::parse(name, arg, 10).unwrap();
            assert_eq!(describe(&a), (name, arg.to_string()));
        }
    }
}

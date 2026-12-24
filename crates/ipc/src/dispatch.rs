//! Dispatcher metinleri → `Command`. Klasik (`workspace 3`) ve Lua (`hl.dsp.focus({...})`) biçimleri.
//!
//! "set"/"unset" gibi mutlak eylemler burada görüntüye bakılarak aç/kapa komutuna çevrilir;
//! zaten istenen durumdaysa komut üretilmez (`Ok(None)`).

use crate::lua::{self, Call, Value};
use crate::types::*;

pub type Parsed = Result<Option<Command>, String>;

pub fn parse(text: &str, s: &Snapshot) -> Parsed {
    let text = text.trim();
    // Klasik adlarda '.' ve '(' yoktur.
    if text.starts_with("hl.") || text.starts_with("return ") {
        return from_lua(lua::parse_call(text)?, s);
    }
    let (name, arg) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    classic(name, arg.trim(), s)
}

fn cmd(d: Dispatch) -> Parsed {
    Ok(Some(Command::Dispatch(d)))
}

fn classic(name: &str, arg: &str, s: &Snapshot) -> Parsed {
    match name {
        "exec" | "execr" => {
            // `exec [kurallar] komut`: kurallar desteklenmez, komut yine de çalışır.
            let c = match arg.strip_prefix('[').and_then(|r| r.split_once(']')) {
                Some((_, rest)) if name == "exec" => rest.trim(),
                _ => arg,
            };
            exec(c)
        }
        "workspace" | "focusworkspaceoncurrentmonitor" => cmd(Dispatch::Workspace(ws(arg)?)),
        "movetoworkspace" | "movetoworkspacesilent" => {
            let (w, sel) = arg.split_once(',').unwrap_or((arg, ""));
            move_to(ws(w)?, name.ends_with("silent"), selector(sel)?, s)
        }
        "togglespecialworkspace" => cmd(Dispatch::ToggleSpecial(special_name(arg))),
        "togglefloating" => toggled(Kind::Float, "toggle", selector(arg)?, s),
        "setfloating" => toggled(Kind::Float, "set", selector(arg)?, s),
        "settiled" => toggled(Kind::Float, "unset", selector(arg)?, s),
        "pin" => toggled(Kind::Pin, "toggle", selector(arg)?, s),
        "fullscreen" => {
            let mut it = arg.split_whitespace();
            let mode = match it.next().unwrap_or("0") {
                "0" => 0,
                "1" => 1,
                m => return Err(format!("fullscreen: unsupported mode '{m}'")),
            };
            toggled(Kind::Full(mode), it.next().unwrap_or("toggle"), Sel::Active, s)
        }
        "movefocus" => cmd(Dispatch::MoveFocus(dir(arg)?)),
        "movewindow" => cmd(Dispatch::MoveWindow(dir(arg)?)),
        "focuswindow" if !arg.is_empty() => on_window(selector(arg)?, s, Dispatch::FocusWindow),
        "killactive" => on_window(Sel::Active, s, Dispatch::CloseWindow),
        "closewindow" if !arg.is_empty() => on_window(selector(arg)?, s, Dispatch::CloseWindow),
        "togglesplit" => cmd(Dispatch::ToggleSplit),
        "layoutmsg" => layout(arg),
        "pseudo" => cmd(Dispatch::Pseudo),
        "resizeactive" | "moveactive" => {
            let (dx, dy, exact) = offset(arg, s)?;
            geometry(name == "resizeactive", Sel::Active, dx, dy, exact, s)
        }
        "resizewindowpixel" | "movewindowpixel" => {
            let (v, sel) = arg.split_once(',').ok_or("expected '<x> <y>,<window>'")?;
            let (dx, dy, exact) = offset(v, s)?;
            geometry(name == "resizewindowpixel", selector(sel)?, dx, dy, exact, s)
        }
        "dpms" => dpms(arg.split_whitespace().next().unwrap_or("toggle")),
        "exit" => cmd(Dispatch::Exit),
        "" => Err("not enough args".into()),
        _ => Err(format!("Invalid dispatcher: {name}")),
    }
}

fn from_lua(c: Call, s: &Snapshot) -> Parsed {
    let a = Args::new(&c)?;
    let r = match c.path.as_str() {
        // İkinci bağımsız değişken (pencere kuralları) klasik biçimdeki gibi yok sayılır.
        "exec_cmd" | "exec_raw" => return exec(&a.str0().ok_or("exec_cmd: expected a command string")?),
        "exit" => cmd(Dispatch::Exit),
        "no_op" => Ok(None),
        "reload_config" => Ok(Some(Command::Reload)),
        "layout" => layout(&a.str0().unwrap_or_default()),
        "dpms" => {
            a.only(&["action"])?;
            dpms(&a.str0().or_else(|| a.text("action")).unwrap_or("toggle".into()))
        }
        "focus" => {
            a.only(&["workspace", "direction", "window", "on_current_monitor"])?;
            match (a.text("workspace"), a.text("direction"), a.text("window")) {
                (Some(w), None, None) => cmd(Dispatch::Workspace(ws(&w)?)),
                (None, Some(d), None) => cmd(Dispatch::MoveFocus(dir(&d)?)),
                (None, None, Some(w)) => on_window(selector(&w)?, s, Dispatch::FocusWindow),
                _ => Err("focus: expected exactly one of workspace, direction, window".into()),
            }
        }
        "workspace.toggle_special" => cmd(Dispatch::ToggleSpecial(special_name(&a.str0().unwrap_or_default()))),
        "window.close" => {
            a.only(&["window"])?;
            on_window(a.window()?, s, Dispatch::CloseWindow)
        }
        "window.pseudo" => {
            a.only(&["window"])?;
            only_active("window.pseudo", a.window()?, s)?;
            cmd(Dispatch::Pseudo)
        }
        "window.float" | "window.pin" => {
            a.only(&["action", "window"])?;
            let kind = if c.path == "window.pin" { Kind::Pin } else { Kind::Float };
            toggled(kind, &a.text("action").unwrap_or("toggle".into()), a.window()?, s)
        }
        "window.fullscreen" => {
            a.only(&["mode", "action", "window"])?;
            let mode = match a.text("mode").as_deref() {
                None | Some("fullscreen" | "0") => 0,
                Some("maximized" | "maximize" | "1") => 1,
                Some(m) => return Err(format!("fullscreen: unsupported mode '{m}'")),
            };
            toggled(Kind::Full(mode), &a.text("action").unwrap_or("toggle".into()), a.window()?, s)
        }
        "window.move" => {
            a.only(&["workspace", "direction", "x", "y", "relative", "window", "follow", "silent"])?;
            let win = a.window()?;
            if let Some(w) = a.text("workspace") {
                let silent = a.flag("silent")?.unwrap_or(false) || !a.flag("follow")?.unwrap_or(true);
                move_to(ws(&w)?, silent, win, s)
            } else if let Some(d) = a.text("direction") {
                only_active("window.move({ direction })", win, s)?;
                cmd(Dispatch::MoveWindow(dir(&d)?))
            } else {
                let (x, y, exact) = a.offset(s)?;
                geometry(false, win, x, y, exact, s)
            }
        }
        "window.resize" => {
            a.only(&["x", "y", "relative", "window"])?;
            let (x, y, exact) = a.offset(s)?;
            geometry(true, a.window()?, x, y, exact, s)
        }
        p => Err(format!("Invalid dispatcher: hl.dsp.{p}")),
    };
    if c.args.len() > 1 { Err(format!("hl.dsp.{}: too many arguments", c.path)) } else { r }
}

/// Lua çağrısının ilk bağımsız değişkeni: tablo ya da tek değer.
struct Args<'a> {
    first: Option<&'a Value>,
    table: &'a [(String, Value)],
}

impl<'a> Args<'a> {
    fn new(c: &'a Call) -> Result<Self, String> {
        let first = c.args.first();
        let table = match first {
            Some(Value::Table(t)) => t.as_slice(),
            _ => &[],
        };
        Ok(Args { first, table })
    }
    /// Bilinmeyen alan sessizce yutulmaz: istenenden başka bir şey yapmış oluruz.
    fn only(&self, keys: &[&str]) -> Result<(), String> {
        match self.table.iter().find(|(k, _)| !keys.contains(&k.as_str())) {
            Some((k, _)) => Err(format!("unsupported field '{k}'")),
            None => Ok(()),
        }
    }
    fn get(&self, key: &str) -> Option<&Value> {
        self.table.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    fn text(&self, key: &str) -> Option<String> {
        self.get(key).and_then(to_text)
    }
    fn str0(&self) -> Option<String> {
        self.first.and_then(to_text)
    }
    fn flag(&self, key: &str) -> Result<Option<bool>, String> {
        match self.get(key) {
            None | Some(Value::Nil) => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(_) => Err(format!("'{key}' must be a boolean")),
        }
    }
    fn window(&self) -> Result<Sel, String> {
        selector(&self.text("window").or_else(|| self.str0()).unwrap_or_default())
    }
    fn offset(&self, s: &Snapshot) -> Result<(i32, i32, bool), String> {
        let (Some(x), Some(y)) = (self.text("x"), self.text("y")) else {
            return Err("expected x and y".into());
        };
        let exact = !self.flag("relative")?.unwrap_or(false);
        let (mw, mh) = monitor_size(s);
        Ok((coord(&x, mw)?, coord(&y, mh)?, exact))
    }
}

fn to_text(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) => Some(s.clone()),
        Value::Num(n) => Some(n.to_string()),
        _ => None,
    }
}

fn exec(c: &str) -> Parsed {
    if c.is_empty() { Err("exec: empty command".into()) } else { cmd(Dispatch::Exec(c.to_owned())) }
}

fn layout(arg: &str) -> Parsed {
    match arg.trim() {
        "togglesplit" => cmd(Dispatch::ToggleSplit),
        // İkincisi Hyprland'ın kaydırma düzenindeki adıdır.
        "cyclewidth" | "colresize +conf" => cmd(Dispatch::CycleWidth),
        a => Err(format!("unsupported layout message '{a}'")),
    }
}

fn dpms(arg: &str) -> Parsed {
    cmd(Dispatch::Dpms(match arg {
        "on" | "enable" | "set" => Some(true),
        "off" | "disable" | "unset" => Some(false),
        "toggle" => None,
        a => return Err(format!("dpms: unknown action '{a}'")),
    }))
}

fn find<'a>(sel: &Sel, s: &'a Snapshot) -> Result<&'a Client, String> {
    sel.resolve(s).and_then(|a| s.clients.iter().find(|c| c.addr == a)).ok_or_else(|| "No such window found".into())
}

/// Pencerenin var olduğunu denetler; komuta özgün seçiciyi koyar.
fn on_window(sel: Sel, s: &Snapshot, f: impl Fn(Sel) -> Dispatch) -> Parsed {
    find(&sel, s)?;
    cmd(f(sel))
}

fn only_active(what: &str, sel: Sel, s: &Snapshot) -> Result<(), String> {
    if find(&sel, s)?.addr == s.active_window.unwrap_or(0) {
        Ok(())
    } else {
        Err(format!("{what} only works on the active window"))
    }
}

fn move_to(ws: WsSel, silent: bool, win: Sel, s: &Snapshot) -> Parsed {
    find(&win, s)?;
    cmd(Dispatch::MoveToWorkspace { ws, silent, win })
}

enum Kind {
    Float,
    Pin,
    Full(u8),
}

fn toggled(kind: Kind, action: &str, sel: Sel, s: &Snapshot) -> Parsed {
    let c = find(&sel, s)?;
    let now = match kind {
        Kind::Float => c.floating,
        Kind::Pin => c.pinned,
        Kind::Full(0) => c.fullscreen >= 2,
        Kind::Full(_) => c.fullscreen == 1,
    };
    let want = match action {
        "toggle" => !now,
        "set" | "on" | "enable" => true,
        "unset" | "off" | "disable" => false,
        a => return Err(format!("unknown action '{a}'")),
    };
    if want == now {
        return Ok(None);
    }
    cmd(match kind {
        Kind::Float => Dispatch::ToggleFloating(sel),
        Kind::Pin => Dispatch::Pin(sel),
        Kind::Full(m) => Dispatch::Fullscreen(sel, m),
    })
}

fn geometry(resize: bool, win: Sel, dx: i32, dy: i32, exact: bool, s: &Snapshot) -> Parsed {
    find(&win, s)?;
    if resize && exact && (dx < 1 || dy < 1) {
        return Err("size must be positive".into());
    }
    cmd(match (win, resize) {
        (Sel::Active, true) => Dispatch::ResizeActive { dx, dy, exact },
        (Sel::Active, false) => Dispatch::MoveActive { dx, dy, exact },
        (win, true) => Dispatch::ResizeWindow { win, dx, dy, exact },
        (win, false) => Dispatch::MoveWindowPixel { win, dx, dy, exact },
    })
}

fn monitor_size(s: &Snapshot) -> (f64, f64) {
    let Some(m) = s.monitors.iter().find(|m| m.focused).or(s.monitors.first()) else { return (0.0, 0.0) };
    let (w, h) = if m.transform % 2 == 1 { (m.h, m.w) } else { (m.w, m.h) };
    let sc = if m.scale > 0.0 { m.scale } else { 1.0 };
    (w as f64 / sc, h as f64 / sc)
}

/// Piksel ya da `50%` (monitöre göre).
fn coord(t: &str, full: f64) -> Result<i32, String> {
    let (n, k) = match t.strip_suffix('%') {
        Some(n) => (n, full / 100.0),
        None => (t, 1.0),
    };
    match n.parse::<f64>() {
        Ok(v) if v.is_finite() && (v * k).abs() <= 100_000.0 => Ok((v * k).round() as i32),
        _ => Err(format!("bad coordinate '{t}'")),
    }
}

/// `10 -20` | `exact 800 600` | `exact 50% 50%`
fn offset(arg: &str, s: &Snapshot) -> Result<(i32, i32, bool), String> {
    let v: Vec<&str> = arg.split_whitespace().collect();
    let (exact, v) = match v.split_first() {
        Some((&"exact", rest)) => (true, rest),
        _ => (false, v.as_slice()),
    };
    let [x, y] = v else { return Err("expected '[exact] <x> <y>'".into()) };
    let (mw, mh) = monitor_size(s);
    Ok((coord(x, mw)?, coord(y, mh)?, exact))
}

fn dir(t: &str) -> Result<Dir, String> {
    Ok(match t.trim() {
        "l" | "left" => Dir::Left,
        "r" | "right" => Dir::Right,
        "u" | "t" | "up" | "top" => Dir::Up,
        "d" | "b" | "down" | "bottom" => Dir::Down,
        t => return Err(format!("unknown direction '{t}'")),
    })
}

fn special_name(t: &str) -> String {
    let t = t.trim();
    match t.strip_prefix("special") {
        Some(r) if r.is_empty() || r.starts_with(':') => r.trim_start_matches(':').to_owned(),
        _ => t.to_owned(),
    }
}

pub fn ws(t: &str) -> Result<WsSel, String> {
    let t = t.trim();
    let bad = || format!("invalid workspace '{t}'");
    let rel = |r: &str| r.parse::<i32>().map_err(|_| bad());
    Ok(match t {
        "" => return Err("not enough args".into()),
        "previous" | "previous_per_monitor" => WsSel::Previous,
        "special" => WsSel::Special(String::new()),
        _ if t.starts_with("empty") => WsSel::Empty,
        _ if t.starts_with("special:") => WsSel::Special(special_name(t)),
        _ if t.starts_with("name:") && t.len() > 5 => WsSel::Name(t[5..].to_owned()),
        _ if t.starts_with(['+', '-']) => WsSel::Relative(rel(t)?),
        _ if t.starts_with("r+") || t.starts_with("r-") => WsSel::Relative(rel(&t[1..])?),
        _ if ["e+", "e-", "m+", "m-"].iter().any(|p| t.starts_with(p)) => WsSel::RelativeOpen(rel(&t[1..])?),
        _ => match t.parse::<i32>() {
            Ok(n) if n > 0 => WsSel::Id(n),
            _ => return Err(bad()),
        },
    })
}

pub fn selector(t: &str) -> Result<Sel, String> {
    let t = t.trim();
    let pat = |p: &str| crate::Pattern::new(p).map(|_| p.to_owned());
    Ok(match t.split_once(':') {
        None => match t {
            "" | "active" | "activewindow" => Sel::Active,
            "floating" => Sel::Floating,
            "tiled" => Sel::Tiled,
            // Hyprland'de öneksiz seçici sınıf desenidir.
            t => Sel::Class(pat(t)?),
        },
        Some(("address", a)) => {
            let h = a.trim().trim_start_matches("0x");
            Sel::Addr(u64::from_str_radix(h, 16).map_err(|_| format!("bad window address '{a}'"))?)
        }
        Some(("pid", p)) => Sel::Pid(p.trim().parse().map_err(|_| format!("bad pid '{p}'"))?),
        Some(("class", p)) => Sel::Class(pat(p)?),
        Some(("initialclass" | "initialClass", p)) => Sel::InitialClass(pat(p)?),
        Some(("title", p)) => Sel::Title(pat(p)?),
        Some(("initialtitle" | "initialTitle", p)) => Sel::InitialTitle(pat(p)?),
        Some((k, _)) => return Err(format!("unsupported window selector '{k}:'")),
    })
}

//! Hyprland 0.57.2 biçiminde metin ve JSON yanıtları.
//! Boşluklar ve satır sonları bilerek birebir aynıdır (`hyprctl` sona bir satır sonu daha ekler).

use crate::types::*;
use crate::{HYPRLAND_COMPAT, OptionValue};
use std::fmt::Write;

/// JSON dizgesi (tırnaklarıyla).
pub fn js(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            '\u{8}' => o.push_str("\\b"),
            '\u{c}' => o.push_str("\\f"),
            c if c < ' ' => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Metin yanıtlarında satır düzenini bozacak karakterler boşluk olur.
fn line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

/// Sonlu olmayan sayılar geçersiz JSON üretir.
fn num(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn b(v: bool) -> u8 {
    v as u8
}
fn yn(v: bool) -> &'static str {
    if v { "yes" } else { "no" }
}

/// Dizi: öğeler `{...}` ve `,` ile bitişik; Hyprland'in `[{\n...\n},{\n...\n}]` düzeni.
fn array(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(","))
}

fn ws_kind(id: i32) -> &'static str {
    if id < 0 { "special" } else { "normal" }
}
fn ws_addr(w: &WsRef) -> String {
    if w.id < 0 { w.name.clone() } else { w.id.to_string() }
}

/// İç içe çalışma alanı nesnesi; `None` ise Hyprland gibi `id` alanı yoktur.
fn ws_ref(w: Option<&WsRef>) -> String {
    match w {
        Some(w) => format!(
            "{{\n        \"address\": {},\n        \"id\": {},\n        \"type\": \"{}\",\n        \"name\": {}\n    }}",
            js(&ws_addr(w)),
            w.id,
            ws_kind(w.id),
            js(&w.name)
        ),
        None => "{\n        \"address\": \"\",\n        \"type\": \"\",\n        \"name\": \"\"\n    }".into(),
    }
}

pub fn monitors(s: &Snapshot, json: bool) -> String {
    let hz = |m: i32| m as f64 / 1000.0;
    if json {
        return array(s.monitors.iter().map(|m| {
            let modes: Vec<String> =
                m.modes.iter().map(|(w, h, r)| format!("\"{w}x{h}@{:.2}Hz\"", hz(*r))).collect();
            let [r0, r1, r2, r3] = m.reserved;
            format!(
                r#"{{
    "id": {},
    "name": {},
    "description": {},
    "make": {},
    "model": {},
    "serial": {},
    "width": {},
    "height": {},
    "physicalWidth": {},
    "physicalHeight": {},
    "refreshRate": {:.5},
    "x": {},
    "y": {},
    "activeWorkspace": {},
    "specialWorkspace": {},
    "reserved": [{r0}, {r1}, {r2}, {r3}],
    "scale": {},
    "transform": {},
    "focused": {},
    "dpmsStatus": {},
    "vrr": {},
    "solitary": "0",
    "solitaryBlockedBy": [],
    "activelyTearing": false,
    "tearingBlockedBy": ["USER"],
    "directScanoutTo": "0",
    "directScanoutBlockedBy": [],
    "disabled": false,
    "currentFormat": {},
    "mirrorOf": "none",
    "availableModes": [{}],
    "colorManagementPreset": "srgb",
    "sdrBrightness": 1,
    "sdrSaturation": 1,
    "sdrMinLuminance": 0.2,
    "sdrMaxLuminance": 80,
    "hardwareCursorsInUse": {},
    "hardwareDetails": {{
        "backend": {},
        "hdr": false,
        "chroma": false,
        "bt2020": false,
        "vrrCapable": false
    }}
}}"#,
                m.id,
                js(&m.name),
                js(&m.description.replace(',', "")),
                js(&m.make),
                js(&m.model),
                js(&m.serial),
                m.w,
                m.h,
                m.mm_w,
                m.mm_h,
                hz(m.refresh_mhz),
                m.x,
                m.y,
                ws_ref(Some(&m.active_workspace)),
                ws_ref(m.special_workspace.as_ref()),
                num(m.scale) as f32,
                m.transform,
                m.focused,
                m.dpms,
                m.vrr,
                js(&m.format),
                modes.join(","),
                m.hw_cursor,
                js(&m.backend),
            )
        }));
    }
    let mut o = String::new();
    for m in &s.monitors {
        let mut modes = String::new();
        for (w, h, r) in &m.modes {
            let _ = write!(modes, "{w}x{h}@{:.2}Hz ", hz(*r));
        }
        let special = match &m.special_workspace {
            Some(w) => format!("{} ({})", w.id, line(&w.name)),
            None => " ()".into(),
        };
        let [r0, r1, r2, r3] = m.reserved;
        let _ = write!(
            o,
            "Monitor {} (ID {}):\n\t{}x{}@{:.5} at {}x{}\n\tdescription: {}\n\tmake: {}\n\tmodel: {}\n\t\
             physical size (mm): {}x{}\n\tserial: {}\n\tactive workspace: {} ({})\n\tspecial workspace: {}\n\t\
             reserved: {r0} {r1} {r2} {r3}\n\tscale: {}\n\ttransform: {}\n\tfocused: {}\n\tdpmsStatus: {}\n\t\
             vrr: {}\n\tsolitary: 0\n\tsolitaryBlockedBy: \n\tactivelyTearing: false\n\t\
             tearingBlockedBy: user settings\n\tdirectScanoutTo: 0\n\tdirectScanoutBlockedBy: \n\t\
             disabled: false\n\tcurrentFormat: {}\n\tmirrorOf: none\n\tavailableModes: {}\n\t\
             colorManagementPreset: srgb\n\tsdrBrightness: 1\n\tsdrSaturation: 1\n\tsdrMinLuminance: 0.2\n\t\
             sdrMaxLuminance: 80\n\thardwareCursorsInUse: {}\n\thardwareDetails:\n\t\tbackend: {}\n\t\t\
             hdr: no\n\t\tchroma: no\n\t\tbt2020: no\n\t\tvrrCapable: no\n\n",
            line(&m.name),
            m.id,
            m.w,
            m.h,
            hz(m.refresh_mhz),
            m.x,
            m.y,
            line(&m.description.replace(',', "")),
            line(&m.make),
            line(&m.model),
            m.mm_w,
            m.mm_h,
            line(&m.serial),
            m.active_workspace.id,
            line(&m.active_workspace.name),
            special,
            num(m.scale) as f32,
            m.transform,
            yn(m.focused),
            b(m.dpms),
            m.vrr,
            m.format,
            modes,
            m.hw_cursor,
            m.backend,
        );
    }
    o
}

fn workspace(w: &Workspace, json: bool) -> String {
    let last = w.last_window.unwrap_or(0);
    if json {
        let r = WsRef { id: w.id, name: w.name.clone() };
        format!(
            r#"{{
    "address": {},
    "id": {},
    "type": "{}",
    "name": {},
    "monitor": {},
    "monitorID": {},
    "windows": {},
    "hasfullscreen": {},
    "lastwindow": "0x{last:x}",
    "lastwindowtitle": {},
    "ispersistent": {},
    "tiledLayout": {}
}}"#,
            js(&ws_addr(&r)),
            w.id,
            ws_kind(w.id),
            js(&w.name),
            js(&w.monitor),
            w.monitor_id,
            w.windows,
            w.has_fullscreen,
            js(&w.last_window_title),
            w.persistent,
            js(&w.layout),
        )
    } else {
        format!(
            "workspace {} ({}) on monitor {}:\n\tmonitorID: {}\n\twindows: {}\n\thasfullscreen: {}\n\t\
             lastwindow: 0x{last:x}\n\tlastwindowtitle: {}\n\tispersistent: {}\n\ttiledLayout: {}\n\n",
            w.id,
            line(&w.name),
            line(&w.monitor),
            w.monitor_id,
            w.windows,
            b(w.has_fullscreen),
            line(&w.last_window_title),
            b(w.persistent),
            line(&w.layout),
        )
    }
}

pub fn workspaces(s: &Snapshot, json: bool) -> String {
    let all = s.workspaces.iter().map(|w| workspace(w, json));
    if json { array(all) } else { all.collect() }
}

pub fn active_workspace(s: &Snapshot, json: bool) -> String {
    match s.workspaces.iter().find(|w| w.id == s.active_workspace) {
        Some(w) => workspace(w, json),
        // Boş etkin alan listede olmayabilir; ags-rs yine de `id` bekler.
        None => {
            let mon = s.monitors.iter().find(|m| m.active_workspace.id == s.active_workspace);
            let w = Workspace {
                id: s.active_workspace,
                name: mon.map_or_else(|| s.active_workspace.to_string(), |m| m.active_workspace.name.clone()),
                monitor: mon.map(|m| m.name.clone()).unwrap_or_default(),
                monitor_id: mon.map_or(-1, |m| m.id),
                ..Default::default()
            };
            workspace(&w, json)
        }
    }
}

fn client(c: &Client, json: bool) -> String {
    if json {
        let tags: Vec<String> = c.tags.iter().map(|t| js(t)).collect();
        format!(
            r#"{{
    "address": "0x{:x}",
    "mapped": {},
    "hidden": {},
    "visible": {},
    "acceptsInput": {},
    "at": [{}, {}],
    "size": [{}, {}],
    "workspace": {},
    "floating": {},
    "monitor": {},
    "class": {},
    "title": {},
    "initialClass": {},
    "initialTitle": {},
    "pid": {},
    "xwayland": {},
    "pinned": {},
    "pinFullscreened": false,
    "fullscreen": {},
    "fullscreenClient": {},
    "fullscreenHandler": "default",
    "allowedOverFullscreen": {},
    "grouped": [],
    "tags": [{}],
    "swallowing": "0x0",
    "focusHistoryID": {},
    "inhibitingIdle": {},
    "xdgTag": {},
    "xdgDescription": {},
    "contentType": {},
    "tearingHint": false,
    "stableId": "{:x}",
    "stackOrder": {},
    "pixelRect": [{}, {}, {}, {}]
}}"#,
            c.addr,
            c.mapped,
            c.hidden,
            c.visible,
            c.accepts_input,
            c.at.0,
            c.at.1,
            c.size.0,
            c.size.1,
            ws_ref(Some(&c.workspace)),
            c.floating,
            c.monitor,
            js(&c.class),
            js(&c.title),
            js(&c.initial_class),
            js(&c.initial_title),
            c.pid,
            c.xwayland,
            c.pinned,
            c.fullscreen,
            c.fullscreen_client,
            c.floating,
            tags.join(", "),
            c.focus_history_id,
            c.inhibiting_idle,
            js(&c.xdg_tag),
            js(&c.xdg_description),
            js(&c.content_type),
            c.stable_id,
            c.stack,
            c.pixels[0],
            c.pixels[1],
            c.pixels[2],
            c.pixels[3],
        )
    } else {
        format!(
            "Window {:x} -> {}:\n\tmapped: {}\n\thidden: {}\n\tvisible: {}\n\tacceptsInput: {}\n\tat: {},{}\n\t\
             size: {},{}\n\tworkspace: {} ({})\n\tfloating: {}\n\tmonitor: {}\n\tclass: {}\n\ttitle: {}\n\t\
             initialClass: {}\n\tinitialTitle: {}\n\tpid: {}\n\txwayland: {}\n\tpinned: {}\n\t\
             pinFullscreened: 0\n\tfullscreen: {}\n\tfullscreenClient: {}\n\tfullscreenHandler: default\n\t\
             allowedOverFullscreen: {}\n\tgrouped: 0\n\ttags: {}\n\tswallowing: 0\n\tfocusHistoryID: {}\n\t\
             inhibitingIdle: {}\n\txdgTag: {}\n\txdgDescription: {}\n\tcontentType: {}\n\ttearingHint: 0\n\t\
             stableID: {:x}\n\n",
            c.addr,
            line(&c.title),
            b(c.mapped),
            b(c.hidden),
            b(c.visible),
            b(c.accepts_input),
            c.at.0,
            c.at.1,
            c.size.0,
            c.size.1,
            c.workspace.id,
            line(&c.workspace.name),
            b(c.floating),
            c.monitor,
            line(&c.class),
            line(&c.title),
            line(&c.initial_class),
            line(&c.initial_title),
            c.pid,
            b(c.xwayland),
            b(c.pinned),
            c.fullscreen,
            c.fullscreen_client,
            b(c.floating),
            line(&c.tags.join(", ")),
            c.focus_history_id,
            b(c.inhibiting_idle),
            line(&c.xdg_tag),
            line(&c.xdg_description),
            c.content_type,
            c.stable_id,
        )
    }
}

pub fn clients(s: &Snapshot, json: bool) -> String {
    let all = s.clients.iter().map(|c| client(c, json));
    if json {
        array(all)
    } else if s.clients.is_empty() {
        "no open windows".into()
    } else {
        all.collect()
    }
}

pub fn active_window(s: &Snapshot, json: bool) -> String {
    match s.active_window.and_then(|a| s.clients.iter().find(|c| c.addr == a)) {
        Some(c) => client(c, json),
        None if json => "{}".into(),
        None => "Invalid".into(),
    }
}

const LEVELS: [&str; 4] = ["background", "bottom", "top", "overlay"];

pub fn layers(s: &Snapshot, json: bool) -> String {
    let at = |mon: &str, lv: usize| {
        let mon = mon.to_owned();
        s.layers.iter().filter(move |l| l.monitor == mon && l.level as usize == lv)
    };
    if json {
        let mons: Vec<String> = s
            .monitors
            .iter()
            .map(|m| {
                let levels: Vec<String> = (0..4)
                    .map(|lv| {
                        let items: Vec<String> = at(&m.name, lv)
                            .map(|l| {
                                format!(
                                    r#"                {{
                    "address": "0x{:x}",
                    "x": {},
                    "y": {},
                    "w": {},
                    "h": {},
                    "alpha": 1,
                    "namespace": {},
                    "pid": {}
                }}"#,
                                    l.addr,
                                    l.x,
                                    l.y,
                                    l.w,
                                    l.h,
                                    js(&l.namespace),
                                    l.pid
                                )
                            })
                            .collect();
                        let body =
                            if items.is_empty() { String::new() } else { items.join(",\n") + "\n        " };
                        format!("        \"{lv}\": [\n{body}]")
                    })
                    .collect();
                format!("{}: {{\n    \"levels\": {{\n\n{}\n    }}\n}}", js(&m.name), levels.join(",\n"))
            })
            .collect();
        return format!("{{\n{}\n}}\n", mons.join(",\n"));
    }
    let mut o = String::new();
    for m in &s.monitors {
        let _ = writeln!(o, "Monitor {}:", line(&m.name));
        for (lv, name) in LEVELS.iter().enumerate() {
            let _ = writeln!(o, "\tLayer level {lv} ({name}):");
            for l in at(&m.name, lv) {
                let _ = writeln!(
                    o,
                    "\t\tLayer {:x}: xywh: {} {} {} {}, a: 1, namespace: {}, pid: {}",
                    l.addr,
                    l.x,
                    l.y,
                    l.w,
                    l.h,
                    line(&l.namespace),
                    l.pid
                );
            }
        }
        o.push('\n');
    }
    o.push('\n');
    o
}

pub fn devices(s: &Snapshot, json: bool) -> String {
    let d = &s.devices;
    if json {
        let mice: Vec<String> = d
            .mice
            .iter()
            .map(|m| {
                format!(
                    "    {{\n        \"address\": \"0x{:x}\",\n        \"name\": {},\n        \"defaultSpeed\": {:.5},\n        \"scrollFactor\": {:.2}\n    }}",
                    m.addr, js(&m.name), num(m.default_speed), num(m.scroll_factor)
                )
            })
            .collect();
        let kbs: Vec<String> = d
            .keyboards
            .iter()
            .map(|k| {
                format!(
                    r#"    {{
        "address": "0x{:x}",
        "name": {},
        "rules": {},
        "model": {},
        "layout": {},
        "variant": {},
        "options": {},
        "active_layout_index": {},
        "active_keymap": {},
        "capsLock": {},
        "numLock": {},
        "main": {}
    }}"#,
                    k.addr,
                    js(&k.name),
                    js(&k.rules),
                    js(&k.model),
                    js(&k.layout),
                    js(&k.variant),
                    js(&k.options),
                    k.active_layout_index,
                    js(&k.active_keymap),
                    k.caps_lock,
                    k.num_lock,
                    k.main
                )
            })
            .collect();
        let sw: Vec<String> = d
            .switches
            .iter()
            .map(|(a, n)| format!("    {{\n        \"address\": \"0x{a:x}\",\n        \"name\": {}\n    }}", js(n)))
            .collect();
        return format!(
            "{{\n\"mice\": [\n{}\n],\n\"keyboards\": [\n{}\n],\n\"tablets\": [\n\n],\n\"touch\": [\n\n],\n\"switches\": [\n{}\n]\n}}\n",
            mice.join(","),
            kbs.join(","),
            sw.join(",")
        );
    }
    let mut o = String::from("mice:\n");
    for m in &d.mice {
        let _ = write!(
            o,
            "\tMouse at {:x}:\n\t\t{}\n\t\t\tdefault speed: {:.5}\n\t\t\tscroll factor: {:.2}\n",
            m.addr,
            line(&m.name),
            m.default_speed,
            m.scroll_factor
        );
    }
    o.push_str("\n\nKeyboards:\n");
    for k in &d.keyboards {
        let _ = write!(
            o,
            "\tKeyboard at {:x}:\n\t\t{}\n\t\t\trules: r \"{}\", m \"{}\", l \"{}\", v \"{}\", o \"{}\"\n\t\t\t\
             active layout index: {}\n\t\t\tactive keymap: {}\n\t\t\tcapsLock: {}\n\t\t\tnumLock: {}\n\t\t\tmain: {}\n",
            k.addr,
            line(&k.name),
            k.rules,
            k.model,
            k.layout,
            k.variant,
            k.options,
            k.active_layout_index,
            k.active_keymap,
            yn(k.caps_lock),
            yn(k.num_lock),
            yn(k.main)
        );
    }
    o.push_str("\n\nTablets:\n\n\nTouch:\n\n\nSwitches:\n");
    for (a, n) in &d.switches {
        let _ = write!(o, "\tSwitch Device at {a:x}:\n\t\t{}\n", line(n));
    }
    o
}

pub fn version(s: &Snapshot, json: bool) -> String {
    let v = &s.version;
    if json {
        format!(
            r#"{{
    "branch": "jelwindo",
    "commit": "",
    "version": "{HYPRLAND_COMPAT}",
    "dirty": false,
    "commit_message": {},
    "commit_date": "",
    "tag": "v{HYPRLAND_COMPAT}",
    "commits": "0",
    "compositor": "jelwindo",
    "compositorVersion": {},
    "flags": []
}}"#,
            js(&format!("jelwindo {v}")),
            js(v)
        )
    } else {
        format!("jelwindo {} (Hyprland {HYPRLAND_COMPAT} IPC compatible)\nTag: v{HYPRLAND_COMPAT}\n\nno flags were set\n", line(v))
    }
}

pub fn cursorpos(s: &Snapshot, json: bool) -> String {
    let (x, y) = (s.cursor.0.floor() as i64, s.cursor.1.floor() as i64);
    if json { format!("\n{{\n    \"x\": {x},\n    \"y\": {y}\n}}\n") } else { format!("{x}, {y}") }
}

pub fn option(name: &str, v: &OptionValue, json: bool) -> String {
    let (key, jkey, text, quoted) = match v {
        OptionValue::Int(i) => ("int", "int", i.to_string(), false),
        OptionValue::Float(f) => ("float", "float", format!("{:.6}", num(*f)), false),
        OptionValue::Bool(b) => ("bool", "bool", b.to_string(), false),
        OptionValue::Str(s) => ("str", "str", s.clone(), true),
        OptionValue::Gaps([t, r, b, l]) => ("css gap data", "css", format!("{t} {r} {b} {l}"), true),
        OptionValue::Gradient(c, deg) => {
            let mut t = String::new();
            for c in c {
                let _ = write!(t, "{c:x} ");
            }
            ("gradient data", "gradient", format!("{t}{deg}deg"), true)
        }
    };
    if json {
        let val = if quoted { js(&text) } else { text };
        format!("{{\"option\": {}, \"{jkey}\": {val}, \"set\": true }}", js(name))
    } else {
        format!("{key}: {}\nset: true", line(&text))
    }
}

pub fn binds(list: &[Bind], json: bool) -> String {
    if json {
        let all: Vec<String> = list
            .iter()
            .map(|k| {
                format!(
                    r#"{{
    "locked": {},
    "mouse": {},
    "release": false,
    "repeat": {},
    "longPress": false,
    "non_consuming": false,
    "auto_consuming": false,
    "has_description": false,
    "modmask": {},
    "submap": "",
    "submap_universal": "false",
    "key": {},
    "keycode": {},
    "catch_all": false,
    "description": "",
    "allow_input_capture": false,
    "dispatcher": {},
    "arg": {}
}}"#,
                    k.locked,
                    k.mouse,
                    k.repeat,
                    k.modmask,
                    js(&k.key),
                    k.keycode,
                    js(&k.action),
                    js(&k.arg)
                )
            })
            .collect();
        return if all.is_empty() { "[]".into() } else { format!("[\n{}]", all.join(",\n")) };
    }
    let mut o = String::new();
    for k in list {
        let _ = write!(
            o,
            "bind{}{}{}\n\tflags: \n\tmodmask: {}\n\tsubmap: \n\tkey: {}\n\tkeycode: {}\n\tcatchall: false\n\t\
             description: \n\tdispatcher: {}\n\targ: {}\n\n",
            if k.locked { "l" } else { "" },
            if k.mouse { "m" } else { "" },
            if k.repeat { "e" } else { "" },
            k.modmask,
            line(&k.key),
            k.keycode,
            line(&k.action),
            line(&k.arg)
        );
    }
    o
}

pub fn config_errors(errs: &[String], json: bool) -> String {
    if json {
        let list: Vec<String> =
            if errs.is_empty() { vec!["\t\"\"".into()] } else { errs.iter().map(|e| format!("\t{}", js(e))).collect() };
        format!("[\n{}\n]\n", list.join(",\n"))
    } else {
        errs.iter().map(|e| line(e)).collect::<Vec<_>>().join("\n") + "\n"
    }
}

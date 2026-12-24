//! TOML ağacından `Config`'e: tip denetimi, sınırlama, varsayılanlar ve uyarılar.

use crate::toml::{Item, Table, Value};
use crate::{Action, Bind, Color, Config, LayoutKind, Mode, Output, Pattern, Position, Rule, Trigger, TriggerKey, Warning};

/// Sütun genişliğinin sınırları.
const WIDTH: (f64, f64) = (0.1, 1.0);

pub(crate) fn read(doc: Table, home: &str) -> (Config, Vec<Warning>) {
    let mut c = Config::default();
    let mut w = Vec::new();
    let mut root = Section::new("", doc, 1);

    if let Some(mut s) = root.table("general", &mut w) {
        let g = &mut c.general;
        s.int("gaps_in", 0, 200, &mut g.gaps_in, &mut w);
        s.int("gaps_out", 0, 500, &mut g.gaps_out, &mut w);
        s.int("border_size", 0, 50, &mut g.border_size, &mut w);
        s.parsed("layout", &mut g.layout, &mut w, |v| match v {
            "dwindle" => Ok(LayoutKind::Dwindle),
            "master" => Ok(LayoutKind::Master),
            "scroll" => Ok(LayoutKind::Scroll),
            _ => Err("dwindle, master veya scroll beklenir".into()),
        });
        s.int("workspaces", 1, 100, &mut g.workspaces, &mut w);
        s.bool("focus_follows_mouse", &mut g.focus_follows_mouse, &mut w);
        s.bool("workspace_then_window", &mut g.workspace_then_window, &mut w);
        s.parsed("background", &mut g.background, &mut w, color);
        s.finish(&mut w);
    }
    if let Some(mut s) = root.table("scroll", &mut w) {
        s.float("column_width", WIDTH.0, WIDTH.1, &mut c.scroll.column_width, &mut w);
        s.widths(&mut c.scroll.widths, &mut w);
        s.finish(&mut w);
    }
    if let Some(mut s) = root.table("colors", &mut w) {
        s.parsed("active_border", &mut c.colors.active_border, &mut w, color);
        s.parsed("inactive_border", &mut c.colors.inactive_border, &mut w, color);
        s.finish(&mut w);
    }
    if let Some(mut s) = root.table("input", &mut w) {
        let i = &mut c.input;
        s.str("kb_layout", &mut i.kb_layout, &mut w);
        s.str("kb_variant", &mut i.kb_variant, &mut w);
        s.str("kb_options", &mut i.kb_options, &mut w);
        s.int("repeat_rate", 0, 1000, &mut i.repeat_rate, &mut w);
        s.int("repeat_delay", 1, 10_000, &mut i.repeat_delay, &mut w);
        s.float("sensitivity", -1.0, 1.0, &mut i.sensitivity, &mut w);
        s.bool("natural_scroll", &mut i.natural_scroll, &mut w);
        if let Some(mut t) = s.table("touchpad", &mut w) {
            let p = &mut i.touchpad;
            t.bool("natural_scroll", &mut p.natural_scroll, &mut w);
            t.bool("tap", &mut p.tap, &mut w);
            t.float("scroll_factor", 0.05, 20.0, &mut p.scroll_factor, &mut w);
            t.bool("disable_while_typing", &mut p.disable_while_typing, &mut w);
            t.bool("workspace_swipe", &mut p.workspace_swipe, &mut w);
            t.finish(&mut w);
        }
        s.finish(&mut w);
    }
    if let Some(mut s) = root.table("cursor", &mut w) {
        s.str("theme", &mut c.cursor.theme, &mut w);
        s.int("size", 8, 256, &mut c.cursor.size, &mut w);
        s.finish(&mut w);
    }
    if let Some(mut s) = root.table("xwayland", &mut w) {
        let x = &mut c.xwayland;
        s.bool("enabled", &mut x.enabled, &mut w);
        s.parsed("path", &mut x.path, &mut w, |v| match v.trim() {
            "" => Err("program adı ya da yolu beklenir".into()),
            v if v.contains('\0') => Err("geçersiz yol".into()),
            v => Ok(expand_home(v, home)),
        });
        s.finish(&mut w);
    }
    for mut s in root.tables("output", &mut w) {
        let mut o = Output { name: "*".into(), mode: Mode::Preferred, scale: 0.0, position: Position::Auto };
        s.str("name", &mut o.name, &mut w);
        s.parsed("mode", &mut o.mode, &mut w, mode);
        s.scale(&mut o.scale, &mut w);
        s.parsed("position", &mut o.position, &mut w, position);
        s.finish(&mut w);
        if o.name.is_empty() {
            o.name = "*".into();
        }
        c.outputs.push(o);
    }
    if let Some(s) = root.table("env", &mut w) {
        for (key, item) in s.table.entries {
            let value = match item.value {
                Value::Str(v) => expand_home(&v, home),
                Value::Int(v) => v.to_string(),
                Value::Float(v) => v.to_string(),
                Value::Bool(v) => v.to_string(),
                other => {
                    warn(&mut w, item.line, format!("env.{key}: metin beklenir, {} verilmiş", other.type_name()));
                    continue;
                }
            };
            // Bunlar execve ortamında ifade edilemez.
            if key.is_empty() || key.contains(['=', '\0']) || value.contains('\0') {
                warn(&mut w, item.line, format!("env.{key:?}: geçersiz ortam değişkeni, atlandı"));
                continue;
            }
            c.env.push((key, value));
        }
    }
    if let Some(mut s) = root.table("startup", &mut w) {
        if let Some(item) = s.take("commands") {
            match item.value {
                Value::Array(items) => {
                    for item in items {
                        match item.value {
                            Value::Str(cmd) if !cmd.trim().is_empty() && !cmd.contains('\0') => c.startup.push(cmd),
                            _ => warn(&mut w, item.line, "startup.commands: boş olmayan metin beklenir, atlandı"),
                        }
                    }
                }
                other => warn(&mut w, item.line, format!("startup.commands: dizi beklenir, {} verilmiş", other.type_name())),
            }
        }
        s.finish(&mut w);
    }
    for s in root.tables("bind", &mut w) {
        c.binds.extend(read_bind(s, c.general.workspaces, &mut w));
    }
    for s in root.tables("rule", &mut w) {
        c.rules.extend(read_rule(s, c.general.workspaces, &mut w));
    }
    root.finish(&mut w);
    w.sort_by_key(|w| w.line);
    (c, w)
}

fn read_bind(mut s: Section, workspaces: u32, w: &mut Vec<Warning>) -> Option<Bind> {
    let (mut key, mut action, mut arg) = (String::new(), String::new(), String::new());
    let (mut repeat, mut locked) = (false, false);
    s.str("key", &mut key, w);
    s.str("action", &mut action, w);
    // Settings sayfası `arg = 3` yazabilir; sayı da kabul edilir.
    match s.take("arg") {
        Some(Item { value: Value::Int(n), .. }) => arg = n.to_string(),
        Some(Item { value: Value::Str(v), .. }) => arg = v,
        Some(item) => s.type_warning("arg", "metin", &item, w),
        None => {}
    }
    s.bool("repeat", &mut repeat, w);
    s.bool("locked", &mut locked, w);
    let line = s.line;
    s.finish(w);
    let parsed = Trigger::parse(&key)
        .map_err(|e| format!("key: {e}"))
        .and_then(|t| Ok((t, Action::parse(action.trim(), &arg, workspaces).map_err(|e| format!("action: {e}"))?)));
    let (trigger, action) = match parsed {
        Ok(p) => p,
        Err(e) => {
            warn(w, line, format!("bind \"{key}\" atlandı: {e}"));
            return None;
        }
    };
    if matches!(action, Action::MoveMouse | Action::ResizeMouse) && !matches!(trigger.key, TriggerKey::Mouse(_)) {
        warn(w, line, format!("bind \"{key}\" atlandı: movemouse/resizemouse bir mouse:N tetikleyicisi ister"));
        return None;
    }
    Some(Bind { trigger, action, repeat, locked, line })
}

fn read_rule(mut s: Section, workspaces: u32, w: &mut Vec<Warning>) -> Option<Rule> {
    let mut r = Rule {
        app_id: s.pattern("app_id", w),
        title: s.pattern("title", w),
        opacity: 1.0,
        float: false,
        pin: false,
        border: true,
        fullscreen: false,
        workspace: 0,
        line: s.line,
    };
    s.float("opacity", 0.0, 1.0, &mut r.opacity, w);
    s.bool("float", &mut r.float, w);
    s.bool("pin", &mut r.pin, w);
    s.bool("border", &mut r.border, w);
    s.bool("fullscreen", &mut r.fullscreen, w);
    s.int("workspace", 0, workspaces, &mut r.workspace, w);
    s.finish(w);
    if r.app_id.is_none() && r.title.is_none() {
        warn(w, r.line, "rule atlandı: app_id veya title gerekir (her pencere için app_id = \".*\")");
        return None;
    }
    Some(r)
}

fn warn(w: &mut Vec<Warning>, line: u32, msg: impl Into<String>) {
    w.push(Warning { line, msg: msg.into() });
}

fn color(s: &str) -> Result<Color, String> {
    Color::parse(s).ok_or_else(|| "renk #rgb, #rrggbb veya #rrggbbaa biçiminde olmalı".into())
}

fn mode(s: &str) -> Result<Mode, String> {
    if s == "preferred" {
        return Ok(Mode::Preferred);
    }
    let parse = || {
        let (size, hz) = match s.split_once('@') {
            Some((size, hz)) => (size, hz.trim().trim_end_matches("Hz").parse::<f64>().ok()?),
            None => (s, 0.0),
        };
        let (width, height) = size.split_once('x')?;
        let (w, h) = (width.trim().parse::<i32>().ok()?, height.trim().parse::<i32>().ok()?);
        let ok = (1..=32_768).contains(&w) && (1..=32_768).contains(&h) && (0.0..=2000.0).contains(&hz);
        ok.then_some(Mode::Fixed { w, h, refresh_mhz: (hz * 1000.0).round() as i32 })
    };
    parse().ok_or_else(|| "\"preferred\" veya \"1920x1200@144\" biçimi beklenir".into())
}

fn position(s: &str) -> Result<Position, String> {
    if s == "auto" {
        return Ok(Position::Auto);
    }
    let parse = || {
        let (x, y) = s.split_once('x')?;
        let (x, y) = (x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?);
        let ok = |v: i32| (-100_000..=100_000).contains(&v);
        (ok(x) && ok(y)).then_some(Position::At { x, y })
    };
    parse().ok_or_else(|| "\"auto\" veya \"0x0\" biçimi beklenir".into())
}

/// Baştaki `~`/`~/` ile her yerdeki `$HOME`/`${HOME}`; `$HOMEDIR` gibi başka adlara dokunmaz.
fn expand_home(value: &str, home: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    if let Some(tail) = value.strip_prefix('~').filter(|t| t.is_empty() || t.starts_with('/')) {
        out.push_str(home);
        rest = tail;
    }
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        let var = &rest[i..];
        let plain = var
            .strip_prefix("$HOME")
            .filter(|t| !t.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
        match var.strip_prefix("${HOME}").or(plain) {
            Some(tail) => {
                out.push_str(home);
                rest = tail;
            }
            None => {
                out.push('$');
                rest = &var[1..];
            }
        }
    }
    out + rest
}

/// Okundukça boşalan tablo; geriye kalanlar bilinmeyen anahtarlardır.
struct Section {
    name: String,
    table: Table,
    line: u32,
}

impl Section {
    fn new(name: &str, table: Table, line: u32) -> Section {
        Section { name: name.to_string(), table, line }
    }

    fn path(&self, key: &str) -> String {
        if self.name.is_empty() { key.to_string() } else { format!("{}.{key}", self.name) }
    }

    fn take(&mut self, key: &str) -> Option<Item> {
        let i = self.table.entries.iter().position(|(k, _)| k == key)?;
        Some(self.table.entries.remove(i).1)
    }

    fn type_warning(&self, key: &str, want: &str, item: &Item, w: &mut Vec<Warning>) {
        let msg = format!("{}: {want} beklenir, {} verilmiş; varsayılan kullanılıyor", self.path(key), item.value.type_name());
        warn(w, item.line, msg);
    }

    fn table(&mut self, key: &str, w: &mut Vec<Warning>) -> Option<Section> {
        let item = self.take(key)?;
        if !matches!(item.value, Value::Table(_)) {
            self.type_warning(key, "tablo", &item, w);
        }
        match item.value {
            Value::Table(t) => Some(Section::new(&self.path(key), t, item.line)),
            _ => None,
        }
    }

    /// `[[key]]`; tek bir `[key]` yazılmışsa o da kabul edilir.
    fn tables(&mut self, key: &str, w: &mut Vec<Warning>) -> Vec<Section> {
        let items = match self.take(key) {
            None => return Vec::new(),
            Some(Item { value: Value::Array(items), .. }) => items,
            Some(item) => vec![item],
        };
        let mut out = Vec::new();
        for item in items {
            match item.value {
                Value::Table(t) => out.push(Section::new(key, t, item.line)),
                other => warn(w, item.line, format!("{key}: [[{key}]] tablosu beklenir, {} verilmiş", other.type_name())),
            }
        }
        out
    }

    fn str(&mut self, key: &str, out: &mut String, w: &mut Vec<Warning>) {
        match self.take(key) {
            Some(Item { value: Value::Str(v), .. }) => *out = v,
            Some(item) => self.type_warning(key, "metin", &item, w),
            None => {}
        }
    }

    fn bool(&mut self, key: &str, out: &mut bool, w: &mut Vec<Warning>) {
        match self.take(key) {
            Some(Item { value: Value::Bool(v), .. }) => *out = v,
            Some(item) => self.type_warning(key, "true/false", &item, w),
            None => {}
        }
    }

    fn int<T: TryFrom<i64>>(&mut self, key: &str, min: i64, max: impl Into<i64>, out: &mut T, w: &mut Vec<Warning>) {
        let max = max.into();
        match self.take(key) {
            Some(Item { value: Value::Int(v), line }) => {
                let clamped = v.clamp(min, max);
                if clamped != v {
                    warn(w, line, format!("{}: {v} aralık dışında ({min}..{max}), {clamped} kullanılıyor", self.path(key)));
                }
                if let Ok(v) = T::try_from(clamped) {
                    *out = v;
                }
            }
            Some(item) => self.type_warning(key, "tam sayı", &item, w),
            None => {}
        }
    }

    fn float(&mut self, key: &str, min: f64, max: f64, out: &mut f64, w: &mut Vec<Warning>) {
        let Some(item) = self.take(key) else { return };
        let v = match item.value {
            Value::Float(v) if !v.is_nan() => v,
            Value::Int(v) => v as f64,
            _ => return self.type_warning(key, "sayı", &item, w),
        };
        *out = v.clamp(min, max);
        if *out != v {
            warn(w, item.line, format!("{}: {v} aralık dışında ({min}..{max}), {out} kullanılıyor", self.path(key)));
        }
    }

    /// `widths`: hatalı öğe atlanır; geriye hiç kalmazsa varsayılan durur.
    fn widths(&mut self, out: &mut Vec<f64>, w: &mut Vec<Warning>) {
        let Some(item) = self.take("widths") else { return };
        let Value::Array(items) = item.value else { return self.type_warning("widths", "dizi", &item, w) };
        let mut list = Vec::new();
        for i in items {
            let v = match i.value {
                Value::Float(v) => v,
                Value::Int(v) => v as f64,
                _ => f64::NAN,
            };
            if (WIDTH.0..=WIDTH.1).contains(&v) {
                list.push(v);
            } else {
                warn(w, i.line, format!("{}: {}..{} arasında sayı beklenir, atlandı", self.path("widths"), WIDTH.0, WIDTH.1));
            }
        }
        if list.is_empty() {
            warn(w, item.line, format!("{}: geçerli genişlik yok, varsayılan kullanılıyor", self.path("widths")));
        } else {
            *out = list;
        }
    }

    /// `scale`: 0 "otomatik" demektir, onun dışında 0.5..4.
    fn scale(&mut self, out: &mut f64, w: &mut Vec<Warning>) {
        let zero = matches!(self.table.get("scale"), Some(Item { value: Value::Int(0), .. }))
            || matches!(self.table.get("scale"), Some(Item { value: Value::Float(v), .. }) if *v == 0.0);
        if zero {
            self.take("scale");
            *out = 0.0;
        } else {
            self.float("scale", 0.5, 4.0, out, w);
        }
    }

    fn parsed<T>(&mut self, key: &str, out: &mut T, w: &mut Vec<Warning>, parse: impl Fn(&str) -> Result<T, String>) {
        match self.take(key) {
            Some(Item { value: Value::Str(v), line }) => match parse(v.trim()) {
                Ok(v) => *out = v,
                Err(e) => warn(w, line, format!("{}: geçersiz değer \"{v}\": {e}", self.path(key))),
            },
            Some(item) => self.type_warning(key, "metin", &item, w),
            None => {}
        }
    }

    fn pattern(&mut self, key: &str, w: &mut Vec<Warning>) -> Option<Pattern> {
        let line = self.table.get(key).map_or(self.line, |i| i.line);
        let mut source = String::new();
        self.str(key, &mut source, w);
        if source.is_empty() {
            return None;
        }
        let (pattern, suspicious) = Pattern::new(&source);
        if let Some(c) = suspicious {
            let msg = format!("{}: '{c}' işleci desteklenmiyor, düz karakter sayıldı (yalnızca ^ $ .*)", self.path(key));
            warn(w, line, msg);
        }
        Some(pattern)
    }

    fn finish(self, w: &mut Vec<Warning>) {
        for (key, item) in &self.table.entries {
            warn(w, item.line, format!("bilinmeyen anahtar '{}'", self.path(key)));
        }
    }
}

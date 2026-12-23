//! Tek bir istek metnini (bayraklar, `[[BATCH]]`) yanıta çevirir.

use crate::types::*;
use crate::{Host, dispatch, reply};
use std::path::PathBuf;

const MAX_BATCH: usize = 256;
/// Bir isteğin üretebileceği en büyük yanıt.
pub const MAX_REPLY: usize = 4 << 20;

/// İstek boyunca aynı görüntü kullanılır; durum değiştiren her komuttan sonra yenilenir.
struct Ctx<'a> {
    host: &'a mut dyn Host,
    snap: Option<Snapshot>,
    test: bool,
}

impl Ctx<'_> {
    fn snap(&mut self) -> &Snapshot {
        self.snap.get_or_insert_with(|| self.host.snapshot())
    }
    fn run(&mut self, c: Command) -> String {
        self.snap = None;
        match self.host.run(c) {
            Ok(()) => "ok".into(),
            Err(e) => e,
        }
    }
}

pub fn handle(req: &str, host: &mut dyn Host, test: bool) -> String {
    let req = req.trim_matches(['\0', '\n', '\r', ' ']);
    let mut cx = Ctx { host, snap: None, test };
    let (flags, body) = split_flags(req);
    let Some(batch) = body.strip_prefix("[[BATCH]]") else { return one(req, false, &mut cx) };
    let mut out = String::new();
    for (i, c) in split_batch(batch).into_iter().enumerate() {
        if i >= MAX_BATCH || out.len() >= MAX_REPLY {
            out.push_str("\n\n\nerror: batch too large");
            break;
        }
        if i > 0 {
            out.push_str("\n\n\n");
        }
        out.push_str(&one(c, flags.contains('j'), &mut cx));
    }
    out
}

/// `j/monitors` → ("j", "monitors"). Yol içeren isteklerle karışmasın diye önek yalnızca harftir.
fn split_flags(t: &str) -> (&str, &str) {
    match t.split_once('/') {
        Some((f, rest)) if f.len() <= 8 && f.chars().all(|c| c.is_ascii_alphabetic() || c == '-') => (f, rest),
        _ => ("", t),
    }
}

/// `;` ile böler; tırnak ve parantez içindekiler (Lua, `sh -c "a; b"`) bölünmez.
/// Tırnaklar dengesizse Hyprland gibi düz bölünür.
fn split_batch(t: &str) -> Vec<&str> {
    let (mut out, mut start, mut depth, mut quote, mut esc) = (Vec::new(), 0, 0i32, None, false);
    for (i, c) in t.char_indices() {
        if esc {
            esc = false;
            continue;
        }
        match (quote, c) {
            (Some(_), '\\') => esc = true,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(' | '{') => depth += 1,
            (None, ')' | '}') => depth -= 1,
            (None, ';') if depth == 0 => {
                out.push(&t[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&t[start..]);
    if quote.is_some() || depth != 0 {
        out = t.split(';').collect();
    }
    out.into_iter().map(str::trim).filter(|c| !c.is_empty()).collect()
}

fn one(req: &str, json: bool, cx: &mut Ctx) -> String {
    let (flags, body) = split_flags(req);
    let json = json || flags.contains('j');
    let (name, arg) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
    let arg = arg.trim();
    match name {
        // `monitors all`: kapalı ekran kavramı yok, aynı liste.
        "monitors" => reply::monitors(cx.snap(), json),
        "workspaces" => reply::workspaces(cx.snap(), json),
        "activeworkspace" => reply::active_workspace(cx.snap(), json),
        "clients" => reply::clients(cx.snap(), json),
        "activewindow" => reply::active_window(cx.snap(), json),
        "layers" => reply::layers(cx.snap(), json),
        "devices" => reply::devices(cx.snap(), json),
        "version" => reply::version(cx.snap(), json),
        "cursorpos" => reply::cursorpos(cx.snap(), json),
        "binds" => reply::binds(&cx.host.binds(), json),
        "configerrors" => reply::config_errors(&cx.host.config_errors(), json),
        "locked" => {
            let l = cx.host.locked();
            if json { format!("\n{{\n    \"locked\": {l}\n}}\n") } else { l.to_string() }
        }
        "getoption" => getoption(arg, json, cx),
        "splash" => "jelwindo".into(),
        "submap" => if json { "\"default\"\n" } else { "default\n" }.into(),
        "workspacerules" => if json { "[]" } else { "" }.into(),
        "globalshortcuts" => if json { "[]\n" } else { "none" }.into(),
        "status" if json => "\n{\n    \"configProvider\": \"toml\",\n    \"backend\": \"jelwindo\"\n}\n".into(),
        "status" => "\nconfigProvider: toml\nbackend: jelwindo\n".into(),
        "dispatch" => run_parsed(dispatch::parse(arg, cx.snap()), cx),
        // Lua yorumlayıcısı yok; yalnızca tek `hl.dispatch(hl.dsp...)` çağrısı.
        "eval" if arg.starts_with("hl.dispatch") || arg.starts_with("return hl.dispatch") => {
            run_parsed(dispatch::parse(arg, cx.snap()), cx)
        }
        "eval" | "repl" => "error: jelwindo has no Lua interpreter; only eval 'hl.dispatch(hl.dsp...)' is supported".into(),
        "reload" => cx.run(Command::Reload),
        "keyword" => {
            "error: keyword is not supported by jelwindo; edit ~/.config/jelwindo/config.toml (applied on save)".into()
        }
        "kill" => cx.run(Command::Kill),
        "setcursor" => match arg.rsplit_once(char::is_whitespace) {
            Some((theme, size)) if valid_theme(theme.trim()) => match size.parse::<u32>() {
                Ok(n) if (1..=512).contains(&n) => cx.run(Command::SetCursor(theme.trim().into(), n)),
                _ => "size not int".into(),
            },
            Some(_) => "invalid theme name".into(),
            None => "not enough args".into(),
        },
        "notify" => {
            // simge süre_ms renk mesaj
            let p: Vec<&str> = arg.splitn(4, ' ').collect();
            match p[..] {
                [icon, time, _, msg] if icon.parse::<i32>().is_ok() && time.parse::<u32>().is_ok() => {
                    cx.run(Command::Notify(msg.trim().into()))
                }
                [_, _, _, _] => "invalid icon or time".into(),
                _ => "not enough args".into(),
            }
        }
        "dismissnotify" => "ok".into(),
        "screenshot" => {
            let p = PathBuf::from(arg);
            if p.is_absolute() { cx.run(Command::Screenshot(p)) } else { "screenshot: absolute path required".into() }
        }
        "test" if cx.test => match test_input(arg) {
            Some(t) => cx.run(Command::Test(t)),
            None => "invalid test input".into(),
        },
        _ => "unknown request".into(),
    }
}

fn run_parsed(p: dispatch::Parsed, cx: &mut Ctx) -> String {
    match p {
        Ok(Some(c)) => cx.run(c),
        Ok(None) => "ok".into(),
        Err(e) => e,
    }
}

/// Tema adı dosya yoluna girer.
fn valid_theme(t: &str) -> bool {
    !t.is_empty() && t.len() <= 128 && !t.starts_with('.') && !t.contains(['/', '\0'])
}

fn getoption(name: &str, json: bool, cx: &Ctx) -> String {
    let builtin = || match name {
        // jelwindo'da hiç bulunmayan özellikler: betikler "kapalı" görür.
        "animations:enabled" | "decoration:blur:enabled" | "decoration:shadow:enabled" | "misc:vfr"
        | "general:allow_tearing" | "xwayland:enabled" => Some(OptionValue::Bool(name == "misc:vfr")),
        "decoration:rounding" => Some(OptionValue::Int(0)),
        _ => None,
    };
    match cx.host.option(name).or_else(builtin) {
        Some(v) => reply::option(name, &v, json),
        None => "no such option".into(),
    }
}

/// `key 30 1` | `motion 5 -3` | `motionabs 100 200` | `button 272 1` | `scroll 0 15`
/// | `swipe begin 3` | `swipe update 10 0` | `swipe end [cancel]`
fn test_input(arg: &str) -> Option<TestInput> {
    let v: Vec<&str> = arg.split_whitespace().collect();
    let f = |t: &str| t.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() <= 1e6);
    let u = |t: &str| t.parse::<u32>().ok();
    let on = |t: &str| match t {
        "1" | "down" => Some(true),
        "0" | "up" => Some(false),
        _ => None,
    };
    Some(match v[..] {
        ["key", c, p] => TestInput::Key { code: u(c).filter(|c| *c < 0x300)?, pressed: on(p)? },
        ["motion", x, y] => TestInput::Motion { dx: f(x)?, dy: f(y)? },
        ["motionabs", x, y] => TestInput::MotionAbs { x: f(x)?, y: f(y)? },
        ["button", c, p] => TestInput::Button { code: u(c).filter(|c| *c < 0x300)?, pressed: on(p)? },
        ["scroll", x, y] => TestInput::Scroll { dx: f(x)?, dy: f(y)? },
        ["swipe", "begin", n] => TestInput::SwipeBegin { fingers: u(n).filter(|n| (1..=5).contains(n))? },
        ["swipe", "update", x, y] => TestInput::SwipeUpdate { dx: f(x)?, dy: f(y)? },
        ["swipe", "end"] => TestInput::SwipeEnd { cancelled: false },
        ["swipe", "end", "cancel"] => TestInput::SwipeEnd { cancelled: true },
        _ => return None,
    })
}

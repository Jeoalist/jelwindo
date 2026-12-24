use jw_config::*;
use std::path::Path;

fn ok(text: &str) -> (Config, Vec<Warning>) {
    Config::parse_with_home(text, "/home/u").expect("sözdizimi geçerli olmalı")
}

fn syntax_line(text: &str) -> u32 {
    match Config::parse(text) {
        Err(LoadError::Syntax { line, .. }) => line,
        other => panic!("sözdizimi hatası beklenirdi: {other:?}"),
    }
}

#[test]
fn default_config_carries_the_users_setup() {
    let (c, w) = ok(DEFAULT_CONFIG);
    assert_eq!(w, []);
    assert_eq!(c.binds.len(), 68);
    assert_eq!(c.rules.len(), 5);
    assert_eq!(c.startup.len(), 3);
    assert!(!DEFAULT_CONFIG.contains("/home/"));
    assert!(c.env.contains(&("HYPRSHOT_DIR".into(), "/home/u/ekranresmikayıtları".into())));
    // Varsayılanlar ile örnek dosyanın ortak kısmı ayrışmamalı. Tek bilinçli fark: örnek kaydırmalı düzeni açar,
    // `layout` yazmayan eski dosyalar dwindle kalır.
    let d = Config::default();
    assert_eq!((c.general.layout, d.general.layout), (LayoutKind::Scroll, LayoutKind::Dwindle));
    let general = General { layout: d.general.layout, ..c.general.clone() };
    assert_eq!((&general, &c.colors, &c.input, &c.cursor), (&d.general, &d.colors, &d.input, &d.cursor));
    assert_eq!((&c.scroll, &c.xwayland), (&d.scroll, &d.xwayland));

    let on = |key: &str| -> Vec<&Action> {
        let t = Trigger::parse(key).unwrap();
        c.binds.iter().filter(|b| b.trigger == t).map(|b| &b.action).collect()
    };
    assert_eq!(on("SUPER+F"), [&Action::Fullscreen]);
    assert_eq!(on("SUPER+S").len(), 1);
    assert_eq!(on("SUPER+Z").len(), 1);
    assert_eq!(on("SUPER+M"), [&Action::Quit]);
    assert_eq!(on("SUPER+W"), [&Action::CycleWidth]);
    assert_eq!(on("SUPER+0"), [&Action::Workspace(WorkspaceTarget::Id(10))]);
    assert_eq!(on("SUPER+wheel_up"), [&Action::Workspace(WorkspaceTarget::Existing(1))]);
    let vol = c.binds.iter().find(|b| b.trigger == Trigger::parse("XF86AudioMute").unwrap()).unwrap();
    assert!(vol.repeat && vol.locked);
}

#[test]
fn gemini_binds_dedupe_to_one() {
    let (c, _) = ok(DEFAULT_CONFIG);
    let toggles = c.binds.iter().filter(|b| matches!(&b.action, Action::Exec(a) if a.ends_with("toggle.sh")));
    assert_eq!(toggles.clone().count(), 6);
    assert_eq!(dedupe_binds(toggles).len(), 1);
    // Farklı eylemler korunur.
    let (c, _) = ok("[[bind]]\nkey = \"SUPER+F\"\naction = \"fullscreen\"\n[[bind]]\nkey = \"SUPER+F\"\naction = \"exec\"\narg = \"x\"\n");
    assert_eq!(dedupe_binds(c.binds.iter()).len(), 2);
}

#[test]
fn xwayland_section() {
    let (c, w) = ok("[xwayland]\nenabled = false\npath = \"~/bin/xws\"\n");
    assert_eq!((c.xwayland, w.len()), (Xwayland { enabled: false, path: "/home/u/bin/xws".into() }, 0));
    let (c, w) = ok("[xwayland]\nenabled = \"evet\"\npath = \" \"\nport = 1\n");
    assert_eq!((c.xwayland, w.len()), (Config::default().xwayland, 3));
}

#[test]
fn bad_values_warn_with_line_and_fall_back() {
    let (c, w) = ok("[general]\ngaps_in = \"x\"\ngaps_out = 9999\nlayout = \"spiral\"\nnope = 1\n\
                     [input]\nsensitivity = nan\nrepeat_rate = -5\n[colors]\nactive_border = \"#12\"\n[wat]\n");
    assert_eq!(c.general.gaps_in, 1);
    assert_eq!(c.general.gaps_out, 500);
    assert_eq!(c.general.layout, LayoutKind::Dwindle);
    assert_eq!(c.input.sensitivity, 0.0);
    assert_eq!(c.input.repeat_rate, 0);
    assert_eq!(c.colors, Config::default().colors);
    assert_eq!(w.iter().map(|w| w.line).collect::<Vec<_>>(), [2, 3, 4, 5, 7, 8, 10, 11]);
}

#[test]
fn colors() {
    assert_eq!(Color::parse("#fa0"), Some(Color(0xffffaa00)));
    assert_eq!(Color::parse("#a7c080"), Some(Color(0xffa7c080)));
    assert_eq!(Color::parse("#a7c080ee"), Some(Color(0xeea7c080)));
    assert_eq!(Color(0x80ff0000).premultiplied(), 0x80800000);
    assert_eq!(Color(0xffa7c080).premultiplied(), 0xffa7c080);
    for bad in ["", "#", "a7c080", "#+12", "#ggg", "#12345", "#ığü"] {
        assert_eq!(Color::parse(bad), None, "{bad}");
    }
}

#[test]
fn outputs() {
    let (c, w) = ok("[[output]]\nname='eDP-2'\nmode='1920x1200@59.95'\nposition='-1920x0'\nscale=2\n\
                     [[output]]\nname='*'\nmode='1920x1200'\nscale=0\n[[output]]\nname='bad'\nmode='foo'\nscale=0.1\n");
    assert_eq!(c.outputs[0].mode, Mode::Fixed { w: 1920, h: 1200, refresh_mhz: 59950 });
    assert_eq!(c.outputs[0].position, Position::At { x: -1920, y: 0 });
    assert_eq!(c.output_for("HDMI-A-1").unwrap().mode, Mode::Fixed { w: 1920, h: 1200, refresh_mhz: 0 });
    assert_eq!((c.outputs[2].mode, c.outputs[2].scale), (Mode::Preferred, 0.5));
    assert_eq!(w.len(), 2);
}

#[test]
fn triggers() {
    let t = Trigger::parse("super + Shift+code:31").unwrap();
    assert_eq!(t, Trigger { mods: Mods::SUPER | Mods::SHIFT, key: TriggerKey::Code(31) });
    assert_eq!(Trigger::parse("Print").unwrap().key, TriggerKey::Keysym("Print".into()));
    for bad in ["", "SUPER", "SUPER+", "+", "HYPERR+A", "SUPER++", "code:3", "code:x", "mouse:-1", "mouse:99999999999", "SUPER+ş"] {
        assert!(Trigger::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn bad_binds_are_dropped() {
    let (c, w) = ok("[[bind]]\nkey='SUPER+A'\naction='exec'\n[[bind]]\nkey='SUPER+A'\naction='workspace'\narg=11\n\
                     [[bind]]\nkey='SUPER+A'\naction='movemouse'\n[[bind]]\nkey='SUPER+A'\naction='workspace'\narg=3\n\
                     [[bind]]\nkey='A'\naction='focus'\narg='yan'\n[[bind]]\nkey='A'\naction='close'\narg='x'\n");
    assert_eq!(c.binds.len(), 1);
    assert_eq!(c.binds[0].action, Action::Workspace(WorkspaceTarget::Id(3)));
    assert_eq!(w.len(), 5);
}

#[test]
fn rules_merge() {
    let (c, w) = ok("[[rule]]\napp_id='^code$'\nopacity=0.8\n[[rule]]\ntitle='gemini'\nfloat=true\nborder=false\nopacity=1.0\n\
                     [[rule]]\nfloat=true\n[[rule]]\napp_id='(a|b)'\n");
    assert_eq!(c.rules.len(), 3);
    assert_eq!(w.len(), 2);
    let a = c.rules_for("code", "x gemini y");
    assert_eq!(a, Applied { opacity: 0.8, float: true, pin: false, border: false, fullscreen: false, workspace: 0 });
    assert_eq!(c.rules_for("vscode", "").opacity, 1.0);
}

#[test]
fn env_expansion() {
    let (c, _) = ok("[env]\nA='~/x'\nB='a:$HOME/b:${HOME}'\nC='$HOMER ~ $'\nD=3\nE=true\nF='~x'\n\"G=\"='1'\n");
    let v: Vec<&str> = c.env.iter().map(|(_, v)| v.as_str()).collect();
    assert_eq!(v, ["/home/u/x", "a:/home/u/b:/home/u", "$HOMER ~ $", "3", "true", "~x"]);
}

#[test]
fn toml_strings_numbers_tables() {
    use toml::Value::*;
    let t = toml::parse(
        "a = \"x\\t\\u0131\\\"\"\nb = 'c:\\n'\nc = \"\"\"\nbir\\\n   iki\"\"\"\"\nd = '''\r\nq'r''s'''\n\
         e = 0x_f\n",
    );
    assert_eq!(t.unwrap_err().line, 8);
    let t = toml::parse(
        "a = \"x\\t\\u0131\\\"\"\nb = 'c:\\n'\nc = \"\"\"\nbir\\\n   iki\"\"\"\"\nd = '''\r\nq'r''s'''\n\
         e = [0xff, 1_000, -3, 0b11,\n # yorum\n 1.5e3, ]\nf.g.h = {i.j = 1, k = []}\n[f.x]\ny = 1\n[[z]]\n[z.w]\nq=1\n[[z]]\n",
    )
    .unwrap();
    let get = |k: &str| &t.get(k).unwrap().value;
    assert_eq!(get("a"), &Str("x\tı\"".into()));
    assert_eq!(get("b"), &Str("c:\\n".into()));
    assert_eq!(get("c"), &Str("biriki\"".into()));
    assert_eq!(get("d"), &Str("q'r''s".into()));
    let Array(e) = get("e") else { panic!() };
    let e: Vec<_> = e.iter().map(|i| i.value.clone()).collect();
    assert_eq!(e, [Int(255), Int(1000), Int(-3), Int(3), Float(1500.0)]);
    let Array(z) = get("z") else { panic!() };
    assert_eq!(z.len(), 2);
    assert_eq!(t.get("z").unwrap().line, 14);
}

#[test]
fn toml_syntax_errors_have_lines() {
    for (text, line) in [
        ("a = 1\nb = \n", 2),
        ("a = 1\na = 2", 2),
        ("[a]\n[a]", 2),
        ("a = 1\n[a]", 2),
        ("a = {b=1}\n[a.c]", 2),
        ("a = {b=1}\na.c=2", 2),
        ("a = [{b=1}]\n[[a]]", 2),
        ("\n\nx = \"abc", 3),
        ("x = \"\\.\"", 1),
        ("x = '''a\nb", 1),
        ("x = 1 2", 1),
        ("x = 01", 1),
        ("x = 1__0", 1),
        ("x = .5", 1),
        ("x = 2020-01-01", 1),
        ("x = \"\\ud800\"", 1),
        ("[a", 1),
        ("[[a]", 1),
        ("= 1", 1),
        ("x", 1),
        ("a.b = 1\n[a]", 2),
        ("x = 99999999999999999999", 1),
    ] {
        assert_eq!(syntax_line(text), line, "{text:?}");
    }
    let deep = format!("a = {}", "[".repeat(200_000));
    assert_eq!(syntax_line(&deep), 1);
    let deep = format!("a = {}", "{a=".repeat(200_000));
    assert_eq!(syntax_line(&deep), 1);
}

#[test]
fn load_paths() {
    assert!(matches!(Config::load(Path::new("/nonexistent/x")), Err(LoadError::Io(_))));
    let dir = std::env::temp_dir().join(format!("jw-config-test-{}", std::process::id()));
    let file = dir.join("sub/config.toml");
    let (c, w) = Config::load_or_create(&file).unwrap();
    assert!(w.is_empty() && c.binds.len() == 68);
    std::fs::write(&file, b"a = 1\n\xff").unwrap();
    // Var olan dosya ezilmez.
    assert!(matches!(Config::load_or_create(&file), Err(LoadError::Syntax { line: 2, .. })));
    std::fs::remove_dir_all(&dir).unwrap();
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[test]
fn fuzz_never_panics() {
    let mut r = Rng(0x9e3779b97f4a7c15);
    let bits = ["[", "]", "[[", "]]", "{", "}", "=", ".", ",", "\"", "'", "\"\"\"", "'''", "\\", "\\u", "\n", "\r\n", "#", "bind",
        "general", "key", "arg", "gaps_in", "1", "-", "nan", "-inf", "1e999", "0x", "_", "ı", "\0", " ", "true", "~", "$HOME", "output",
        "scale", "9223372036854775807", "-9223372036854775808", "rule", "app_id", "^", "$", ".*", "mouse:", "+", "SUPER"];
    for _ in 0..60_000 {
        let text: String = (0..r.below(40)).map(|_| bits[r.below(bits.len())]).collect();
        let _ = Config::parse(&text);
        let _ = Trigger::parse(&text);
        let _ = Pattern::new(&text).0.is_match(&text);
    }
    // Gerçek dosyanın bozulmuş halleri.
    let base: Vec<char> = DEFAULT_CONFIG.chars().collect();
    for _ in 0..1500 {
        let mut s = base.clone();
        for _ in 0..1 + r.below(4) {
            if s.is_empty() {
                break;
            }
            let i = r.below(s.len());
            match r.below(3) {
                0 => drop(s.remove(i)),
                1 => s[i] = ['"', '[', '=', '\n', '\\', '9', '{', '\0'][r.below(8)],
                _ => s.truncate(i),
            }
        }
        let _ = Config::parse(&s.into_iter().collect::<String>());
    }
}

/// Eşleştiriciyi geri izlemeli, açıkça doğru bir uygulamayla karşılaştırır.
#[test]
fn matcher_agrees_with_backtracking() {
    fn here(p: &[char], t: &[char]) -> bool {
        match p {
            [] => true,
            ['$'] => t.is_empty(),
            ['.', '*', rest @ ..] => (0..=t.len()).any(|i| here(rest, &t[i..])),
            [c, rest @ ..] => t.first() == Some(c) && here(rest, &t[1..]),
        }
    }
    let naive = |p: &[char], t: &[char]| match p {
        ['^', rest @ ..] => here(rest, t),
        _ => (0..=t.len()).any(|i| here(p, &t[i..])),
    };
    let mut r = Rng(42);
    for _ in 0..200_000 {
        let mut p = String::new();
        if r.below(2) == 0 {
            p.push('^');
        }
        for _ in 0..r.below(6) {
            p.push_str(["a", "b", ".*"][r.below(3)]);
        }
        if r.below(2) == 0 {
            p.push('$');
        }
        let t: String = (0..r.below(7)).map(|_| ['a', 'b'][r.below(2)]).collect();
        let (pc, tc): (Vec<char>, Vec<char>) = (p.chars().collect(), t.chars().collect());
        assert_eq!(Pattern::new(&p).0.is_match(&t), naive(&pc, &tc), "{p:?} {t:?}");
    }
    assert!(Pattern::new(r"^a\.b$").0.is_match("a.b"));
    assert!(!Pattern::new(r"^a\.b$").0.is_match("axb"));
    assert!(Pattern::new("^$").0.is_match("") && !Pattern::new("^$").0.is_match("a"));
}

#[test]
fn scroll_section() {
    let (c, w) = ok("[general]\nlayout = 'scroll'\nworkspace_then_window = false\n[scroll]\ncolumn_width = 0.5\nwidths = [0.25, 1]\n");
    assert_eq!(w, []);
    assert_eq!((c.general.layout, c.general.workspace_then_window), (LayoutKind::Scroll, false));
    assert_eq!(c.scroll, Scroll { column_width: 0.5, widths: vec![0.25, 1.0] });
    // Kötü öğeler atlanır, sınır dışı genişlik çekilir.
    let (c, w) = ok("[scroll]\ncolumn_width = 3\nwidths = [0.5, 0, 'x', 1.5, nan]\n");
    assert_eq!(c.scroll, Scroll { column_width: 1.0, widths: vec![0.5] });
    assert_eq!(w.len(), 5);
    for bad in ["[]", "3", "['a']"] {
        let (c, w) = ok(&format!("[scroll]\nwidths = {bad}\n"));
        assert_eq!(c.scroll, Config::default().scroll, "{bad}");
        assert!(!w.is_empty(), "{bad}");
    }
}

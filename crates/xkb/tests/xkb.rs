use jw_xkb::*;

const SHIFT: u32 = 42;
const CAPS: u32 = 58;
const NUM: u32 = 69;
const ALTGR: u32 = 100;
const SUPER: u32 = 125;

fn state(layout: &str) -> State {
    State::new(&Keymap::from_names(layout, "", "").unwrap())
}

fn tap(s: &mut State, code: u32) {
    s.key(code, true);
    s.key(code, false);
}

/// libxkbcommon 1.13.2 ile (depo dışındaki küçük bir C programında) aynı sırayla hesaplanmış özet:
/// 256 değiştirici birleşimi x 702 tuşun keysym'i, maskeler ve tekrar bilgisi.
#[test]
fn matches_libxkbcommon_golden_hash() {
    for (layout, golden) in [("tr", 0x9ce734091612101e), ("us", 0xc2eb312fb11903ee)] {
        let map = Keymap::from_names(layout, "", "").unwrap();
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut add = |v: u32| h = (h ^ u64::from(v)).wrapping_mul(0x100_0000_01b3);
        for bits in 0..256 {
            let mut s = State::new(&map);
            for (i, k) in [CAPS, NUM].into_iter().enumerate() {
                if bits >> (6 + i) & 1 == 1 {
                    tap(&mut s, k);
                }
            }
            for (i, k) in [SHIFT, 56, 29, SUPER, ALTGR, 195].into_iter().enumerate() {
                if bits >> i & 1 == 1 {
                    s.key(k, true);
                }
            }
            add(s.mods().depressed);
            add(s.mods().locked);
            (0..=701).for_each(|k| add(s.keysym(k)));
        }
        (0..=701).for_each(|k| add(u32::from(map.repeats(k))));
        assert_eq!(h, golden, "{layout}");
    }
}

#[test]
fn turkish_i_keys() {
    let mut s = state("tr");
    let name = |s: &State, k| keysym_name(s.keysym(k)).unwrap();
    // evdev 23 = XKB 31 (ı tuşu), evdev 40 = XKB 48 (i tuşu).
    assert_eq!((name(&s, 23), name(&s, 40)), ("idotless".into(), "i".into()));
    assert!(s.key(SHIFT, true));
    assert_eq!((name(&s, 23), name(&s, 40)), ("I".into(), "Iabovedot".into()));
    assert_eq!(keysym_name(s.base_keysym(23)).unwrap(), "idotless");
    assert!(s.key(SHIFT, false));
    s.key(ALTGR, true);
    assert_eq!(name(&s, 16), "at");
    assert_eq!(s.mods().depressed, 0x80);
}

#[test]
fn modifiers_and_leds() {
    let mut s = state("us");
    assert!(!s.key(30, true) && !s.key(30, false));
    // İki Shift: biri bırakılınca Shift sürer.
    s.key(42, true);
    assert!(!s.key(54, true));
    assert!(!s.key(42, false));
    assert!(s.active(ModMask::SHIFT));
    assert!(s.key(54, false));
    s.key(SUPER, true);
    s.key(SHIFT, true);
    assert!(s.active(ModMask::SUPER | ModMask::SHIFT) && !s.active(ModMask::CTRL));
    assert_eq!(s.mod_mask(), ModMask::SUPER | ModMask::SHIFT);
    s.key(SUPER, false);
    s.key(SHIFT, false);
    tap(&mut s, CAPS);
    tap(&mut s, NUM);
    assert_eq!(s.leds(), Leds { caps: true, num: true, scroll: false });
    assert_eq!(s.mods(), Mods { depressed: 0, latched: 0, locked: 0x12, group: 0 });
    assert_eq!(s.mod_mask(), ModMask::NONE);
    let mut other = state("tr");
    other.set_locked(s.mods().locked);
    assert!(other.leds().caps);
    tap(&mut s, CAPS);
    assert!(!s.leds().caps);
}

#[test]
fn latch_applies_to_one_key() {
    let text = state_text().replace("[         Shift_L ]", "[ ISO_Level2_Latch ]");
    let mut s = State::new(&Keymap::from_text(&text).unwrap());
    tap(&mut s, SHIFT);
    assert_eq!(s.mods().latched, 1);
    assert_eq!(s.keysym(30), 'A' as u32);
    tap(&mut s, 30);
    assert_eq!(s.mods(), Mods::default());
    tap(&mut s, SHIFT);
    tap(&mut s, SHIFT);
    assert_eq!(s.mods().locked, 1);
}

fn state_text() -> String {
    Keymap::from_names("us", "", "").unwrap().text().to_string()
}

#[test]
fn names() {
    for (n, v) in [("a", 0x61), ("A", 0x41), ("1", 0x31), ("Left", 0xff51), ("left", 0xff51), ("return", 0xff0d), ("U20BA", 0x10020ba),
        ("U00e9", 0xe9), ("XF86AudioRaiseVolume", 0x1008ff13), ("xf86audiomute", 0x1008ff12), ("0xff0d", 0xff0d), ("idotless", 0x2b9)] {
        assert_eq!(keysym_from_name(n), Some(v), "{n}");
    }
    for bad in ["", "NoSymbol", "yok_boyle", "U110000", "0x20000000", "Uzz", "+", "ş", "U123456789"] {
        assert_eq!(keysym_from_name(bad), None, "{bad}");
    }
    assert_eq!(keysym_name(0x10020ba).unwrap(), "U20BA");
    assert_eq!(keysym_name(u32::MAX), None);
    assert_eq!((to_lower(0x2a9), to_upper(0x2b9)), (0x69, 0x49));
    assert_eq!(keysym_to_char(0x2b9), Some('ı'));
}

#[test]
fn every_named_keysym_round_trips() {
    for k in (0..0x20000u32).chain(0x1008_0000..0x1009_0000) {
        let n = keysym_name(k).unwrap();
        if k != 0 {
            assert_eq!(keysym_from_name(&n), Some(k), "{n}");
        }
    }
}

#[test]
fn fallback_reports_error() {
    let (k, err) = Keymap::from_names_or_embedded("boyle-bir-duzen-yok", "", "");
    assert!(err.is_some());
    assert_eq!(k.text(), state_text());
    let (k, err) = Keymap::from_names_or_embedded("tr", "", "");
    assert!(err.is_none() && k.text().starts_with("xkb_keymap"));
}

#[test]
fn compiles_other_layouts_when_xkbcli_exists() {
    if std::process::Command::new("xkbcli").arg("--version").output().is_err() {
        return;
    }
    let map = Keymap::from_names("us,de", "", "grp:alt_shift_toggle").unwrap();
    let mut s = State::new(&map);
    assert_eq!(s.keysym(21), 'y' as u32);
    s.key(56, true);
    s.key(SHIFT, true);
    s.key(SHIFT, false);
    s.key(56, false);
    assert_eq!((s.mods().group, s.keysym(21)), (1, 'z' as u32));
}

#[test]
fn garbage_never_panics() {
    let mut seed = 0x1234_5678_9abc_def1u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for t in ["", "xkb_keymap", "xkb_keymap {", "xkb_keymap { };", "}", "\"", "<", "ş", "xkb_keymap { xkb_symbols { key <A> { [a] }; }; };"] {
        assert!(Keymap::from_text(t).is_err(), "{t:?}");
    }
    let base = state_text();
    let toks: Vec<&str> = base.split_inclusive([' ', '\t', '\n']).collect();
    let junk = ["{", "}", "[", "]", "(", ")", ";", "=", ",", "\"", "<X>", "0xffffffff", "99999999999", "-", "+", "type", "group", "ı"];
    for round in 0..400 {
        let mut t = toks.clone();
        for _ in 0..1 + rnd(4) {
            let i = rnd(t.len());
            match rnd(4) {
                0 => drop(t.remove(i)),
                1 => t[i] = junk[rnd(junk.len())],
                2 => t[i] = toks[rnd(toks.len())],
                _ if round % 8 == 0 => t.truncate(i + 1),
                _ => t.swap(i, 0),
            }
        }
        let Ok(map) = Keymap::from_text(&t.concat()) else { continue };
        let mut s = State::new(&map);
        for _ in 0..200 {
            let k = [rnd(710) as u32, SHIFT, CAPS, ALTGR, u32::MAX][rnd(5)];
            s.key(k, rnd(2) == 0);
            s.keysym(k);
            s.base_keysym(k);
            s.leds();
        }
    }
}

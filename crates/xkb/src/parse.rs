//! `xkbcli compile-keymap` çıktısının ayrıştırıcısı: keycodes, types, compatibility, symbols.
//!
//! Girdi xkbcommon'ın kendi serileştiricisinden gelir (include'lar çözülmüş, interpret'ler öncelik
//! sırasında). Tanınmayan deyimler atlanır; yapı bozuksa `Err` döner.

use std::collections::HashMap;

use crate::keysym::{self, NO_SYMBOL};

/// evdev en çok 0x2ff kod tanımlar; üstündekiler zaten üretilemez.
const MAX_KEYCODE: usize = 0x2ff + 8;
/// Bir gruptaki düzey ve bir tuştaki grup sayısı için makul üst sınır.
const MAX_GROUPS: usize = 32;
const REAL_MODS: [&str; 8] = ["Shift", "Lock", "Control", "Mod1", "Mod2", "Mod3", "Mod4", "Mod5"];

/// Ayrıştırma sırasındaki değiştirici kümesi: 0..8 gerçek, 8..32 sanal değiştiriciler.
type VMask = u32;

#[derive(Clone, Debug, Default)]
pub(crate) struct KeymapData {
    pub text: String,
    /// XKB tuş kodu ile indekslenir.
    pub keys: Vec<Key>,
    pub types: Vec<KeyType>,
    pub indicators: Vec<Indicator>,
    pub num_groups: usize,
    pub alt: u32,
    pub super_: u32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Key {
    pub groups: Vec<Group>,
    pub repeats: bool,
    pub out_of_range: OutOfRange,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum OutOfRange {
    #[default]
    Wrap,
    Clamp,
    Redirect(usize),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Group {
    pub ty: usize,
    pub levels: Vec<Level>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Level {
    pub syms: Vec<u32>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct KeyType {
    name: String,
    vmods: VMask,
    raw: Vec<(VMask, usize, VMask)>,
    /// Gerçek değiştirici maskesi.
    pub mask: u32,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry {
    pub mask: u32,
    pub level: usize,
    pub preserve: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    SetMods { mask: u32, clear_locks: bool },
    LatchMods { mask: u32, clear_locks: bool, latch_to_lock: bool },
    LockMods { mask: u32, lock: bool, unlock: bool },
    SetGroup { group: i32, absolute: bool, clear_locks: bool },
    LatchGroup { group: i32, absolute: bool, clear_locks: bool, latch_to_lock: bool },
    LockGroup { group: i32, absolute: bool },
    /// Durumu değiştirmeyen eylem; `true` ise bekleyen latch'i bozar.
    Other(bool),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Indicator {
    pub name: String,
    vmods: VMask,
    pub mask: u32,
    pub groups: u32,
    pub which: Which,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Which {
    #[default]
    Effective,
    Depressed,
    Latched,
    Locked,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok<'a> {
    Word(&'a str),
    Str(&'a str),
    Key(&'a str),
    P(char),
}

struct Lexed<'a> {
    toks: Vec<Tok<'a>>,
    lines: Vec<u32>,
}

fn lex(s: &str) -> Result<Lexed<'_>, String> {
    let b = s.as_bytes();
    let (mut i, mut line) = (0, 1u32);
    let mut out = Lexed { toks: Vec::new(), lines: Vec::new() };
    let until = |from: usize, what: &dyn Fn(u8) -> bool| b[from..].iter().position(|&c| what(c)).map(|n| from + n);
    while let Some(&c) = b.get(i) {
        let start_line = line;
        // Dilimler yalnızca ASCII sınırlarında kesildiği için UTF-8 bölünmez.
        let tok = match c {
            b'\n' => {
                line += 1;
                i += 1;
                continue;
            }
            _ if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'#' => {
                i = until(i, &|c| c == b'\n').unwrap_or(b.len());
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i = until(i, &|c| c == b'\n').unwrap_or(b.len());
                continue;
            }
            b'"' => {
                let mut end = i + 1;
                while b.get(end).is_some_and(|&c| c != b'"') {
                    end += if b[end] == b'\\' { 2 } else { 1 };
                }
                let text = s.get(i + 1..end).filter(|_| end < b.len());
                let text = text.ok_or(format!("satır {line}: metin kapanmamış"))?;
                line += text.matches('\n').count() as u32;
                i = end + 1;
                Tok::Str(text)
            }
            b'<' => {
                let end = until(i, &|c| c == b'>' || c == b'\n').filter(|&e| b[e] == b'>');
                let end = end.ok_or(format!("satır {line}: tuş adı kapanmamış"))?;
                let name = &s[i + 1..end];
                i = end + 1;
                Tok::Key(name)
            }
            _ if c.is_ascii_alphanumeric() || c == b'_' => {
                let end = until(i, &|c| !(c.is_ascii_alphanumeric() || c == b'_')).unwrap_or(b.len());
                let word = &s[i..end];
                i = end;
                Tok::Word(word)
            }
            _ if c.is_ascii() => {
                i += 1;
                Tok::P(char::from(c))
            }
            _ => return Err(format!("satır {line}: beklenmeyen karakter")),
        };
        out.toks.push(tok);
        out.lines.push(start_line);
    }
    Ok(out)
}

fn number(w: &str) -> Option<u32> {
    match w.strip_prefix("0x") {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => w.parse().ok(),
    }
}

/// Derinlik 0'daki `sep`'lerden böler; boş son parça atılır.
fn split<'t, 'a>(toks: &'t [Tok<'a>], sep: char) -> Vec<&'t [Tok<'a>]> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0i32, 0);
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::P('{' | '[' | '(') => depth += 1,
            Tok::P('}' | ']' | ')') => depth -= 1,
            Tok::P(c) if *c == sep && depth == 0 => {
                out.push(&toks[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < toks.len() {
        out.push(&toks[start..]);
    }
    out
}

/// `... { içerik }` → (başlık, içerik).
fn block<'t, 'a>(stmt: &'t [Tok<'a>]) -> Option<(&'t [Tok<'a>], &'t [Tok<'a>])> {
    let open = stmt.iter().position(|t| *t == Tok::P('{'))?;
    let (last, _) = stmt.split_last()?;
    (*last == Tok::P('}') && open < stmt.len() - 1).then(|| (&stmt[..open], &stmt[open + 1..stmt.len() - 1]))
}

/// `sol = sağ`; `=` yoksa sağ boş döner.
fn assign<'t, 'a>(stmt: &'t [Tok<'a>]) -> (&'t [Tok<'a>], &'t [Tok<'a>]) {
    let mut parts = split(stmt, '=').into_iter();
    let left = parts.next().unwrap_or_default();
    (left, stmt.get(left.len() + 1..).unwrap_or_default())
}

fn word_is(t: Option<&Tok>, want: &str) -> bool {
    matches!(t, Some(Tok::Word(w)) if w.eq_ignore_ascii_case(want))
}

fn truthy(t: &[Tok]) -> bool {
    matches!(t, [Tok::Word(w)] if ["true", "yes", "on"].iter().any(|y| w.eq_ignore_ascii_case(y)))
}

struct Interp {
    /// `None` = Any.
    sym: Option<u32>,
    pred: Pred,
    mods: u32,
    level_one_only: bool,
    repeat: bool,
    vmod: VMask,
    action: Option<RawAction>,
}

#[derive(Clone, Copy)]
enum Pred {
    NoneOf,
    AnyOfOrNone,
    AnyOf,
    AllOf,
    Exactly,
}

impl Interp {
    fn matches(&self, sym: u32, level: usize, modmap: u32) -> bool {
        if self.sym.is_some_and(|s| s != sym) {
            return false;
        }
        let mods = if self.level_one_only && level != 0 { 0 } else { modmap };
        match self.pred {
            Pred::NoneOf => self.mods & mods == 0,
            Pred::AnyOfOrNone => mods == 0 || self.mods & mods != 0,
            Pred::AnyOf => self.mods & mods != 0,
            Pred::AllOf => self.mods & mods == self.mods,
            Pred::Exactly => self.mods == mods,
        }
    }
}

/// Değiştiricileri henüz gerçek maskeye çevrilmemiş eylem. `mods: None` = modMapMods.
#[derive(Clone, Copy)]
struct RawAction {
    mods: Option<VMask>,
    action: Action,
}

/// `key <X> {...}` içeriği; tipler ve interpret'ler sonra uygulanır.
#[derive(Default)]
struct RawKey {
    code: usize,
    types: Vec<Option<String>>,
    default_type: Option<String>,
    groups: Vec<Vec<Vec<u32>>>,
    actions: Vec<Vec<Vec<RawAction>>>,
    repeat: Option<bool>,
    vmods: Option<VMask>,
    out_of_range: OutOfRange,
}

#[derive(Default)]
struct Parser<'a> {
    codes: HashMap<&'a str, usize>,
    vmods: Vec<&'a str>,
    /// Sanal değiştiricilerin gerçek karşılığı.
    vmap: Vec<u32>,
    interps: Vec<Interp>,
    default_level_one: bool,
    default_repeat: bool,
    raw: Vec<RawKey>,
    modmap: HashMap<usize, u32>,
    data: KeymapData,
}

pub(crate) fn parse(text: &str) -> Result<KeymapData, String> {
    let lexed = lex(text)?;
    let toks = &lexed.toks;
    let at = |i: usize| lexed.lines.get(i).or(lexed.lines.last()).copied().unwrap_or(1);
    // Ayraçlar dengeli değilse deyim bölme anlamsızlaşır; en başta reddet.
    let mut stack = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        let close = match t {
            Tok::P('{') => '}',
            Tok::P('[') => ']',
            Tok::P('(') => ')',
            Tok::P(c @ ('}' | ']' | ')')) => {
                if stack.pop() != Some(*c) {
                    return Err(format!("satır {}: eşleşmeyen '{c}'", at(i)));
                }
                continue;
            }
            _ => continue,
        };
        stack.push(close);
    }
    if !stack.is_empty() {
        return Err("keymap yarım: kapanmamış ayraç".into());
    }
    let keymap = split(toks, ';').into_iter().find_map(|s| block(s).filter(|(h, _)| word_is(h.last(), "xkb_keymap")));
    let (_, body) = keymap.ok_or("xkb_keymap bloğu bulunamadı")?;
    let mut p = Parser::default();
    for stmt in split(body, ';') {
        let Some((head, body)) = block(stmt) else { continue };
        let kind = head.iter().rev().find_map(|t| if let Tok::Word(w) = t { Some(*w) } else { None });
        let body = split(body, ';');
        match kind {
            Some("xkb_keycodes") => p.keycodes(&body),
            Some("xkb_types") => p.types(&body),
            Some("xkb_compatibility" | "xkb_compat") => p.compat(&body),
            Some("xkb_symbols") => p.symbols(&body),
            _ => {}
        }
    }
    p.finish(text)
}

impl<'a> Parser<'a> {
    fn mods(&self, toks: &[Tok]) -> VMask {
        toks.iter().fold(0, |m, t| match t {
            Tok::Word(w) => m | self.modifier(w),
            _ => m,
        })
    }

    fn modifier(&self, name: &str) -> VMask {
        if let Some(i) = REAL_MODS.iter().position(|m| m.eq_ignore_ascii_case(name)) {
            return 1 << i;
        }
        if name.eq_ignore_ascii_case("all") {
            return 0xff;
        }
        if let Some(i) = self.vmods.iter().position(|v| *v == name) {
            return 1 << (i + 8);
        }
        number(name).map_or(0, |n| n & 0xff)
    }

    fn declare_vmods(&mut self, toks: &[Tok<'a>]) {
        for item in split(toks, ',') {
            let (name, value) = assign(item);
            let Some(Tok::Word(name)) = name.first() else { continue };
            let i = match self.vmods.iter().position(|v| v == name) {
                Some(i) => i,
                None if self.vmods.len() < 24 => {
                    self.vmods.push(name);
                    self.vmap.push(0);
                    self.vmods.len() - 1
                }
                None => continue,
            };
            if let [Tok::Word(v)] = value {
                self.vmap[i] |= number(v).unwrap_or(0);
            }
        }
    }

    fn resolve(&self, m: VMask) -> u32 {
        let virt = self.vmap.iter().enumerate().filter(|(i, _)| m >> (i + 8) & 1 != 0);
        virt.fold(m & 0xff, |acc, (_, real)| acc | real)
    }

    fn keycodes(&mut self, body: &[&[Tok<'a>]]) {
        for stmt in body {
            match stmt {
                [Tok::Key(name), Tok::P('='), Tok::Word(n)] => {
                    if let Some(code) = number(n).map(|n| n as usize).filter(|&n| n <= MAX_KEYCODE) {
                        self.codes.insert(name, code);
                    }
                }
                [Tok::Word("alias"), Tok::Key(alias), Tok::P('='), Tok::Key(real)] => {
                    if let Some(&code) = self.codes.get(real) {
                        self.codes.entry(alias).or_insert(code);
                    }
                }
                _ => {}
            }
        }
    }

    fn types(&mut self, body: &[&[Tok<'a>]]) {
        for stmt in body {
            if word_is(stmt.first(), "virtual_modifiers") {
                self.declare_vmods(&stmt[1..]);
                continue;
            }
            let Some(([.., Tok::Word("type"), Tok::Str(name)], body)) = block(stmt) else { continue };
            let mut ty = KeyType { name: name.to_string(), ..KeyType::default() };
            for field in split(body, ';') {
                let (left, right) = assign(field);
                match left {
                    [Tok::Word("modifiers")] => ty.vmods = self.mods(right),
                    [Tok::Word("map"), Tok::P('['), mods @ .., Tok::P(']')] => {
                        let (mods, level) = (self.mods(mods), level_index(right));
                        match ty.raw.iter_mut().find(|e| e.0 == mods) {
                            Some(e) => e.1 = level,
                            None => ty.raw.push((mods, level, 0)),
                        }
                    }
                    [Tok::Word("preserve"), Tok::P('['), mods @ .., Tok::P(']')] => {
                        let (mods, keep) = (self.mods(mods), self.mods(right));
                        match ty.raw.iter_mut().find(|e| e.0 == mods) {
                            Some(e) => e.2 = keep,
                            None => ty.raw.push((mods, 0, keep)),
                        }
                    }
                    _ => {}
                }
            }
            self.data.types.push(ty);
        }
    }

    fn compat(&mut self, body: &[&[Tok<'a>]]) {
        for stmt in body {
            if word_is(stmt.first(), "virtual_modifiers") {
                self.declare_vmods(&stmt[1..]);
                continue;
            }
            if let Some((head, body)) = block(stmt) {
                match head {
                    [Tok::Word("interpret"), rest @ ..] => self.interpret(rest, body),
                    [.., Tok::Word("indicator"), Tok::Str(name)] => self.indicator(name, body),
                    _ => {}
                }
                continue;
            }
            let (left, right) = assign(stmt);
            if let [Tok::Word("interpret"), Tok::P('.'), Tok::Word(field)] = left {
                if field.eq_ignore_ascii_case("repeat") {
                    self.default_repeat = truthy(right);
                } else if field.eq_ignore_ascii_case("useModMapMods") {
                    self.default_level_one = is_level_one(right);
                }
            }
        }
    }

    fn interpret(&mut self, head: &[Tok<'a>], body: &[Tok<'a>]) {
        let Some(Tok::Word(sym)) = head.first() else { return };
        let sym = if *sym == "Any" { None } else { Some(parse_sym(sym)) };
        let (pred, mods) = match &head[1..] {
            [Tok::P('+'), Tok::Word(p), Tok::P('('), mods @ .., Tok::P(')')] => {
                let pred = match p.to_ascii_lowercase().as_str() {
                    "noneof" => Pred::NoneOf,
                    "anyof" => Pred::AnyOf,
                    "allof" => Pred::AllOf,
                    "exactly" => Pred::Exactly,
                    _ => Pred::AnyOfOrNone,
                };
                (pred, self.mods(mods))
            }
            [Tok::P('+'), mods @ ..] => (Pred::Exactly, self.mods(mods)),
            _ => (Pred::AnyOfOrNone, 0xff),
        };
        let mut it = Interp {
            sym,
            pred,
            mods: mods & 0xff,
            level_one_only: self.default_level_one,
            repeat: self.default_repeat,
            vmod: 0,
            action: None,
        };
        for field in split(body, ';') {
            let (left, right) = assign(field);
            let [Tok::Word(name)] = left else { continue };
            match name.to_ascii_lowercase().as_str() {
                "virtualmodifier" | "virtualmod" => it.vmod = self.mods(right),
                "usemodmapmods" | "usemodmap" => it.level_one_only = is_level_one(right),
                "repeat" => it.repeat = truthy(right),
                "action" => it.action = self.action(right),
                _ => {}
            }
        }
        self.interps.push(it);
    }

    fn indicator(&mut self, name: &str, body: &[Tok<'a>]) {
        let mut ind = Indicator { name: name.to_string(), ..Indicator::default() };
        for field in split(body, ';') {
            let (left, right) = assign(field);
            let [Tok::Word(field)] = left else { continue };
            match field.to_ascii_lowercase().as_str() {
                "modifiers" | "mods" => ind.vmods = self.mods(right),
                "groups" => {
                    ind.groups = right.iter().fold(0, |m, t| match t {
                        Tok::Word("all" | "All") => u32::MAX,
                        Tok::Word(w) => m | number(w).unwrap_or(0),
                        _ => m,
                    });
                }
                "whichmodstate" | "whichmodifierstate" => {
                    ind.which = match right.first() {
                        t if word_is(t, "locked") => Which::Locked,
                        t if word_is(t, "latched") => Which::Latched,
                        t if word_is(t, "depressed") || word_is(t, "base") => Which::Depressed,
                        _ => Which::Effective,
                    }
                }
                _ => {}
            }
        }
        self.data.indicators.push(ind);
    }

    /// `SetMods(modifiers=Shift,clearLocks)` gibi bir eylem; `None` = NoAction.
    fn action(&self, toks: &[Tok<'a>]) -> Option<RawAction> {
        let [Tok::Word(name), Tok::P('('), args @ .., Tok::P(')')] = toks else { return None };
        let (mut mods, mut group, mut absolute) = (Some(0), 0i32, false);
        let (mut clear, mut to_lock, mut lock, mut unlock) = (false, false, true, true);
        for arg in split(args, ',') {
            let (not, arg) = match arg {
                [Tok::P('!' | '~'), rest @ ..] => (true, rest),
                _ => (false, arg),
            };
            let (left, right) = assign(arg);
            let [Tok::Word(key)] = left else { continue };
            let flag = if right.is_empty() { !not } else { truthy(right) };
            match key.to_ascii_lowercase().as_str() {
                "modifiers" | "mods" => {
                    let modmap = word_is(right.first(), "modMapMods") || word_is(right.first(), "useModMapMods");
                    mods = if modmap { None } else { Some(self.mods(right)) };
                }
                "clearlocks" => clear = flag,
                "latchtolock" => to_lock = flag,
                "affect" => match right.first() {
                    t if word_is(t, "lock") => unlock = false,
                    t if word_is(t, "unlock") => lock = false,
                    t if word_is(t, "neither") => (lock, unlock) = (false, false),
                    _ => {}
                },
                "group" => {
                    let (sign, value) = match right {
                        [Tok::P('+'), Tok::Word(n)] => (1, number(n)),
                        [Tok::P('-'), Tok::Word(n)] => (-1, number(n)),
                        [Tok::Word(n)] => {
                            absolute = true;
                            (1, number(n.trim_start_matches(|c: char| c.is_ascii_alphabetic())))
                        }
                        _ => continue,
                    };
                    let value = value.unwrap_or(1).min(MAX_GROUPS as u32) as i32;
                    group = if absolute { (value - 1).max(0) } else { sign * value };
                }
                _ => {}
            }
        }
        let action = match name.to_ascii_lowercase().as_str() {
            "noaction" => return None,
            "setmods" => Action::SetMods { mask: 0, clear_locks: clear },
            "latchmods" => Action::LatchMods { mask: 0, clear_locks: clear, latch_to_lock: to_lock },
            "lockmods" => Action::LockMods { mask: 0, lock, unlock },
            "setgroup" => Action::SetGroup { group, absolute, clear_locks: clear },
            "latchgroup" => Action::LatchGroup { group, absolute, clear_locks: clear, latch_to_lock: to_lock },
            "lockgroup" => Action::LockGroup { group, absolute },
            "movepointer" | "moveptr" | "setptrdflt" | "setpointerdefault" | "private" => Action::Other(false),
            _ => Action::Other(true),
        };
        Some(RawAction { mods, action })
    }

    fn symbols(&mut self, body: &[&[Tok<'a>]]) {
        for stmt in body {
            if word_is(stmt.first(), "virtual_modifiers") {
                self.declare_vmods(&stmt[1..]);
                continue;
            }
            match block(stmt) {
                Some(([.., Tok::Word("key"), Tok::Key(name)], body)) => {
                    if let Some(&code) = self.codes.get(name) {
                        let key = self.key(code, body);
                        self.raw.push(key);
                    }
                }
                Some(([Tok::Word("modifier_map" | "modmap" | "mod_map"), Tok::Word(m)], body)) => {
                    let mask = self.modifier(m) & 0xff;
                    for t in body {
                        // Serileştirici yalnızca <TUŞ> yazar; keysym biçimi çıktıda bulunmaz.
                        if let Tok::Key(k) = t
                            && let Some(&code) = self.codes.get(k)
                        {
                            // Bir tuş tek gerçek değiştiriciye bağlanabilir; son satır geçerlidir.
                            self.modmap.insert(code, mask);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn key(&self, code: usize, body: &[Tok<'a>]) -> RawKey {
        let mut key = RawKey { code, ..RawKey::default() };
        for item in split(body, ',') {
            if let [Tok::P('['), list @ .., Tok::P(']')] = item {
                let syms = split(list, ',').into_iter().map(parse_syms).collect();
                key.groups.push(syms);
                continue;
            }
            let (left, right) = assign(item);
            let Some(Tok::Word(name)) = left.first() else { continue };
            let index = match &left[1..] {
                [Tok::P('['), Tok::Word(g), Tok::P(']')] => {
                    number(g.trim_start_matches(|c: char| c.is_ascii_alphabetic())).unwrap_or(1).saturating_sub(1) as usize
                }
                _ => 0,
            };
            if index >= MAX_GROUPS {
                continue;
            }
            let list = match right {
                [Tok::P('['), list @ .., Tok::P(']')] => list,
                _ => &[],
            };
            match name.to_ascii_lowercase().as_str() {
                "type" => {
                    let Some(Tok::Str(ty)) = right.first() else { continue };
                    if left.len() == 1 {
                        key.default_type = Some(ty.to_string());
                    } else {
                        put(&mut key.types, index, Some(ty.to_string()));
                    }
                }
                "symbols" => put(&mut key.groups, index, split(list, ',').into_iter().map(parse_syms).collect()),
                "actions" => {
                    let level = |t: &[Tok<'a>]| match t {
                        [Tok::P('{'), many @ .., Tok::P('}')] => split(many, ',').iter().filter_map(|a| self.action(a)).collect(),
                        one => self.action(one).into_iter().collect(),
                    };
                    put(&mut key.actions, index, split(list, ',').into_iter().map(level).collect());
                }
                "repeat" | "repeats" => key.repeat = Some(truthy(right)),
                "virtualmods" | "vmods" | "virtualmodifiers" => key.vmods = Some(self.mods(right)),
                "groupswrap" | "wrapgroups" => key.out_of_range = OutOfRange::Wrap,
                "groupsclamp" | "clampgroups" => key.out_of_range = OutOfRange::Clamp,
                "groupsredirect" | "redirectgroups" => {
                    let to = match right.first() {
                        Some(Tok::Word(w)) => number(w.trim_start_matches(|c: char| c.is_ascii_alphabetic())),
                        _ => None,
                    };
                    key.out_of_range = OutOfRange::Redirect(to.unwrap_or(1).saturating_sub(1) as usize);
                }
                _ => {}
            }
        }
        key
    }

    fn finish(mut self, text: &str) -> Result<KeymapData, String> {
        if self.raw.is_empty() {
            return Err("keymap'te hiç tuş tanımı yok".into());
        }
        // 1. interpret'ler: sanal değiştiricilerin gerçek karşılıkları burada ortaya çıkar.
        let raw = std::mem::take(&mut self.raw);
        let mut interpreted = Vec::with_capacity(raw.len());
        for mut key in raw {
            let modmap = self.modmap.get(&key.code).copied().unwrap_or(0);
            let mut repeats = false;
            let mut vmods = 0;
            // Eylemleri açıkça yazılmış gruplara interpret uygulanmaz.
            key.actions.resize_with(key.actions.len().max(key.groups.len()), Vec::new);
            for (g, (levels, actions)) in key.groups.iter().zip(&mut key.actions).enumerate() {
                if !actions.is_empty() {
                    continue;
                }
                for (l, syms) in levels.iter().enumerate() {
                    let mut level_actions = Vec::new();
                    for &sym in syms {
                        let hit = self.interps.iter().find(|i| i.matches(sym, l, modmap));
                        if (g, l) == (0, 0) {
                            repeats |= hit.is_none_or(|i| i.repeat);
                        }
                        let Some(i) = hit else { continue };
                        if (g, l) == (0, 0) || !i.level_one_only {
                            vmods |= i.vmod;
                        }
                        level_actions.extend(i.action);
                    }
                    actions.push(level_actions);
                }
            }
            let vmods = key.vmods.unwrap_or(vmods);
            for (i, real) in self.vmap.iter_mut().enumerate() {
                if vmods >> (i + 8) & 1 != 0 {
                    *real |= modmap;
                }
            }
            interpreted.push((key, modmap, repeats));
        }

        // 2. Artık bütün maskeler gerçek değiştiricilere çevrilebilir.
        let mut types = std::mem::take(&mut self.data.types);
        for ty in &mut types {
            ty.mask = self.resolve(ty.vmods);
            ty.entries = ty
                .raw
                .iter()
                .map(|&(m, level, keep)| (m, Entry { mask: self.resolve(m), level, preserve: self.resolve(keep) }))
                // Karşılığı olmayan sanal değiştirici isteyen satır hiçbir zaman etkin değildir.
                .filter(|(m, e)| *m == 0 || e.mask != 0)
                .map(|(_, e)| e)
                .collect();
        }
        let mut indicators = std::mem::take(&mut self.data.indicators);
        for i in &mut indicators {
            i.mask = self.resolve(i.vmods);
        }

        // 3. Tuşlar.
        types.push(KeyType::default()); // bulunamayan tip: tek düzey
        let fallback = types.len() - 1;
        let find = |name: &str| types.iter().position(|t| t.name == name).unwrap_or(fallback);
        let mut keys = vec![Key::default(); MAX_KEYCODE + 1];
        for (raw, modmap, repeats) in interpreted {
            let count = raw.groups.len().max(raw.actions.len()).min(MAX_GROUPS);
            let mut groups = Vec::with_capacity(count);
            let mut actions = raw.actions.into_iter();
            let mut syms = raw.groups.into_iter();
            for g in 0..count {
                let syms = syms.next().unwrap_or_default();
                let actions = actions.next().unwrap_or_default();
                let ty = raw.types.get(g).cloned().flatten().or_else(|| raw.default_type.clone());
                let ty = ty.map_or_else(|| find(automatic_type(&syms)), |n| find(&n));
                let mut levels = vec![Level::default(); syms.len().max(actions.len())];
                for (l, s) in levels.iter_mut().zip(syms) {
                    l.syms = s;
                }
                for (l, a) in levels.iter_mut().zip(actions) {
                    l.actions = a.iter().map(|a| self.real_action(a, modmap)).collect();
                }
                groups.push(Group { ty, levels });
            }
            self.data.num_groups = self.data.num_groups.max(groups.len());
            keys[raw.code] = Key { groups, repeats: raw.repeat.unwrap_or(repeats), out_of_range: raw.out_of_range };
        }

        let vmod = |name: &str, default: u32| match self.vmods.iter().position(|v| *v == name) {
            Some(i) if self.vmap[i] != 0 => self.vmap[i],
            _ => default,
        };
        Ok(KeymapData {
            text: text.to_string(),
            keys,
            types,
            indicators,
            num_groups: self.data.num_groups.max(1),
            alt: vmod("Alt", 1 << 3),
            super_: vmod("Super", 1 << 6),
        })
    }

    fn real_action(&self, raw: &RawAction, modmap: u32) -> Action {
        let real = raw.mods.map_or(modmap, |m| self.resolve(m));
        let mut action = raw.action;
        if let Action::SetMods { mask, .. } | Action::LatchMods { mask, .. } | Action::LockMods { mask, .. } = &mut action {
            *mask = real;
        }
        action
    }
}

fn put<T: Default>(v: &mut Vec<T>, index: usize, value: T) {
    if v.len() <= index {
        v.resize_with(index + 1, T::default);
    }
    v[index] = value;
}

fn is_level_one(t: &[Tok]) -> bool {
    word_is(t.first(), "level1") || word_is(t.first(), "levelone")
}

fn level_index(t: &[Tok]) -> usize {
    match t.first() {
        Some(Tok::Word(w)) => {
            number(w.trim_start_matches(|c: char| c.is_ascii_alphabetic())).unwrap_or(1).saturating_sub(1) as usize
        }
        _ => 0,
    }
}

fn parse_sym(w: &str) -> u32 {
    // Tek rakam, sayı değil o rakamın keysym'idir; `exact` ikisini de doğru çözer.
    keysym::exact(w).or_else(|| number(w)).unwrap_or(NO_SYMBOL)
}

/// Bir düzeyin sembolleri: `a`, `NoSymbol` ya da `{ a, b }`.
fn parse_syms(toks: &[Tok]) -> Vec<u32> {
    toks.iter()
        .filter_map(|t| match t {
            Tok::Word(w) => Some(parse_sym(w)),
            _ => None,
        })
        .filter(|&s| s != NO_SYMBOL)
        .collect()
}

/// Tip yazılmamışsa libxkbcommon'ın sembollere bakarak seçtiği tip.
fn automatic_type(levels: &[Vec<u32>]) -> &'static str {
    let sym = |i: usize| match levels.get(i).map(Vec::as_slice) {
        Some([s]) => *s,
        _ => NO_SYMBOL,
    };
    let alphabetic = |i: usize| keysym::is_lower(sym(i)) && keysym::is_upper(sym(i + 1));
    let keypad = keysym::is_keypad(sym(0)) || keysym::is_keypad(sym(1));
    match levels.len() {
        0 | 1 => "ONE_LEVEL",
        2 if alphabetic(0) => "ALPHABETIC",
        2 if keypad => "KEYPAD",
        2 => "TWO_LEVEL",
        3 | 4 if alphabetic(0) && alphabetic(2) => "FOUR_LEVEL_ALPHABETIC",
        3 | 4 if alphabetic(0) => "FOUR_LEVEL_SEMIALPHABETIC",
        3 | 4 if keypad => "FOUR_LEVEL_KEYPAD",
        3 | 4 => "FOUR_LEVEL",
        5..=8 if alphabetic(0) && alphabetic(2) => "EIGHT_LEVEL_ALPHABETIC",
        5..=8 if alphabetic(0) => "EIGHT_LEVEL_SEMIALPHABETIC",
        _ => "EIGHT_LEVEL",
    }
}

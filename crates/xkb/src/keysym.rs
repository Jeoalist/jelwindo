//! Keysym adı <-> değer, karakter karşılığı ve büyük/küçük harf dönüşümü.

use crate::keysyms::{BY_NAME, BY_VALUE, CHARS};

const UNICODE: u32 = 0x0100_0000;
const MAX: u32 = 0x1fff_ffff;
/// Tuşta sembol yok.
pub const NO_SYMBOL: u32 = 0;

/// Ayar dosyası için ad çözümü: önce birebir, bulunamazsa ASCII büyük/küçük harf duyarsız
/// (`left` → `Left`); birden çok aday varsa küçük harfli olan seçilir.
pub fn keysym_from_name(name: &str) -> Option<u32> {
    exact(name).or_else(|| {
        let mut hits = BY_NAME.iter().filter(|(n, k)| *k != NO_SYMBOL && n.eq_ignore_ascii_case(name)).map(|h| h.1);
        let first = hits.next()?;
        Some(hits.fold(first, |best, k| if to_lower(best) == k { k } else { best }))
    })
}

/// libxkbcommon'ın `xkb_keysym_from_name`'i ile aynı, büyük/küçük harf duyarlı.
pub(crate) fn exact(name: &str) -> Option<u32> {
    if let Ok(i) = BY_NAME.binary_search_by(|(n, _)| (*n).cmp(name)) {
        return Some(BY_NAME[i].1).filter(|&k| k != NO_SYMBOL);
    }
    let hex = |s: &str| {
        let ok = (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit());
        ok.then(|| u32::from_str_radix(s, 16).ok()).flatten()
    };
    if let Some(cp) = name.strip_prefix('U').and_then(hex) {
        return (1..=0x10_ffff).contains(&cp).then(|| from_code_point(cp));
    }
    if let Some(v) = name.strip_prefix("0x").or_else(|| name.strip_prefix("0X")).and_then(hex) {
        return (1..=MAX).contains(&v).then_some(v);
    }
    // Eski yazım: XF86_AudioMute.
    let rest = name.strip_prefix("XF86_")?;
    let joined = format!("XF86{rest}");
    BY_NAME.binary_search_by(|(n, _)| (*n).cmp(joined.as_str())).ok().map(|i| BY_NAME[i].1)
}

/// Asıl ad; adı olmayanlarda `Uxxxx` ya da `0x...`. Geçersiz değerde `None`.
pub fn keysym_name(sym: u32) -> Option<String> {
    if let Ok(i) = BY_VALUE.binary_search_by_key(&sym, |e| e.0) {
        return Some(BY_VALUE[i].1.to_string());
    }
    match sym {
        0x0100_0100..=0x0110_ffff => Some(format!("U{:04X}", sym - UNICODE)),
        0..=MAX => Some(format!("0x{sym:08x}")),
        _ => None,
    }
}

/// Keysym'in ürettiği karakter (yoksa `None`).
pub fn keysym_to_char(sym: u32) -> Option<char> {
    let cp = match sym {
        0x20..=0x7e | 0xa0..=0xff => sym,
        UNICODE..=0x0110_ffff => sym - UNICODE,
        _ => CHARS.binary_search_by_key(&sym, |e| e.0).ok().map(|i| CHARS[i].1)?,
    };
    char::from_u32(cp)
}

fn from_code_point(cp: u32) -> u32 {
    match cp {
        0x20..=0x7e | 0xa0..=0xff => cp,
        // Backspace, Tab, Linefeed, Clear, Return, Escape, Delete.
        0x08..=0x0b | 0x0d | 0x1b => 0xff00 | cp,
        0x7f => 0xffff,
        _ => UNICODE | cp,
    }
}

/// Aynı kümede (eski ya da Unicode) kalarak karakteri keysym'e çevirir.
fn replace_char(sym: u32, c: char) -> u32 {
    let cp = u32::from(c);
    if (0x20..=0x7e).contains(&cp) || (0xa0..=0xff).contains(&cp) {
        return cp;
    }
    if sym < UNICODE
        && let Some(&(k, _)) = CHARS.iter().find(|&&(_, u)| u == cp)
    {
        return k;
    }
    UNICODE | cp
}

/// 0x01000000..0x010000ff standart dışıdır; libxkbcommon bunların harf durumuna dokunmaz.
fn cased_char(sym: u32) -> Option<char> {
    keysym_to_char(sym).filter(|_| !(UNICODE..UNICODE + 0x100).contains(&sym))
}

pub fn to_upper(sym: u32) -> u32 {
    let Some(c) = cased_char(sym) else { return sym };
    let up = match c {
        'ß' => 'ẞ',
        _ => single(c.to_uppercase()).unwrap_or(c),
    };
    if up == c { sym } else { replace_char(sym, up) }
}

pub fn to_lower(sym: u32) -> u32 {
    let Some(c) = cased_char(sym) else { return sym };
    let low = match c {
        'İ' => 'i',
        _ => single(c.to_lowercase()).unwrap_or(c),
    };
    if low == c { sym } else { replace_char(sym, low) }
}

/// Tek karakterlik dönüşüm; birden çok karaktere açılanlar (ŉ gibi) dönüştürülmez.
fn single(mut it: impl Iterator<Item = char>) -> Option<char> {
    let c = it.next()?;
    it.next().is_none().then_some(c)
}

/// Unicode "Lowercase" özelliği (ª, ʷ gibi büyüğü olmayanlar dahil).
pub(crate) fn is_lower(sym: u32) -> bool {
    cased_char(sym).is_some_and(char::is_lowercase)
}

/// Büyük harf ya da ǅ gibi başlık harfi.
pub(crate) fn is_upper(sym: u32) -> bool {
    cased_char(sym).is_some_and(|c| c.is_uppercase() || to_lower(sym) != sym)
}

pub(crate) fn is_keypad(sym: u32) -> bool {
    (0xff80..=0xffbd).contains(&sym)
}

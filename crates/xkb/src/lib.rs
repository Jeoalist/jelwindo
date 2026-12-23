//! XKB: keymap ayrıştırma, klavye durumu ve keysym tablosu. libxkbcommon kullanılmaz; derlenmiş keymap
//! metni gömülüdür (tr, us) ya da `xkbcli compile-keymap` sürecinden alınır.

mod keysym;
mod keysyms;
mod parse;
mod state;

use std::io::Read;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

pub use keysym::{NO_SYMBOL, keysym_from_name, keysym_name, keysym_to_char, to_lower, to_upper};
pub use state::State;

const TR: &str = include_str!("../data/tr.xkb");
const US: &str = include_str!("../data/us.xkb");
/// `xkbcli` takılırsa compositor bundan uzun beklemez.
const XKBCLI_TIMEOUT: Duration = Duration::from_secs(3);

/// Derlenmiş klavye düzeni; kopyalaması ucuzdur.
#[derive(Clone)]
pub struct Keymap {
    data: Rc<parse::KeymapData>,
}

impl std::fmt::Debug for Keymap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Keymap({} bayt, {} düzen)", self.data.text.len(), self.data.num_groups)
    }
}

impl Keymap {
    /// Seçeneksiz `tr` ve `us` gömülüdür; geri kalanı `xkbcli` derler.
    pub fn from_names(layout: &str, variant: &str, options: &str) -> Result<Keymap, String> {
        match (layout, variant, options) {
            ("tr", "", "") => Keymap::from_text(TR),
            ("us" | "", "", "") => Keymap::from_text(US),
            _ => Keymap::from_text(&compile(layout, variant, options)?),
        }
    }

    /// `from_names`; başarısızsa gömülü düzene (listede `tr` varsa tr, yoksa us) düşer ve nedenini döner.
    pub fn from_names_or_embedded(layout: &str, variant: &str, options: &str) -> (Keymap, Option<String>) {
        let error = match Keymap::from_names(layout, variant, options) {
            Ok(k) => return (k, None),
            Err(e) => e,
        };
        let name = if layout.split(',').any(|l| l.trim() == "tr") { "tr" } else { "us" };
        let text = if name == "tr" { TR } else { US };
        // Gömülü metinlerin ayrıştığı testle güvencede; yine de panik yerine boş keymap.
        let map = Keymap::from_text(text).unwrap_or_else(|_| Keymap { data: Rc::default() });
        (map, Some(format!("klavye düzeni \"{layout}\" yüklenemedi, gömülü \"{name}\" kullanılıyor: {error}")))
    }

    /// Hazır bir XKB_V1 metninden.
    pub fn from_text(text: &str) -> Result<Keymap, String> {
        Ok(Keymap { data: Rc::new(parse::parse(text)?) })
    }

    /// İstemciye `wl_keyboard.keymap` ile gönderilecek metin (sonlandırıcı NUL'u gönderen ekler).
    pub fn text(&self) -> &str {
        &self.data.text
    }

    /// Bu keymap'te tuş basılı tutulunca yinelenir mi.
    pub fn repeats(&self, code_evdev: u32) -> bool {
        self.data.keys.get(code_evdev.saturating_add(8) as usize).is_some_and(|k| k.repeats)
    }
}

fn compile(layout: &str, variant: &str, options: &str) -> Result<String, String> {
    let names = ["--layout", layout, "--variant", variant, "--options", options];
    // XKB_V1: istemciler yalnızca bu biçimi bekler. Eski xkbcli --format'ı tanımaz ama zaten V1 yazar.
    let with_format = [&["compile-keymap", "--format", "v1"][..], &names].concat();
    let plain = [&["compile-keymap"][..], &names].concat();
    run_xkbcli(&with_format).or_else(|_| run_xkbcli(&plain))
}

fn run_xkbcli(args: &[&str]) -> Result<String, String> {
    let mut child = Command::new("xkbcli")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("xkbcli çalıştırılamadı: {e}"))?;
    let mut out = child.stdout.take().ok_or("xkbcli çıktısı alınamadı")?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let result = out.read_to_string(&mut text).map(|_| text);
        let _ = tx.send(result);
    });
    let result = rx.recv_timeout(XKBCLI_TIMEOUT);
    if result.is_err() {
        let _ = child.kill();
    }
    // Sunucu SIGCHLD'ı yok sayıyorsa wait başarısız olabilir; o durumda çıktının kendisine güvenilir.
    let failed = child.wait().is_ok_and(|s| !s.success());
    match result {
        Err(_) => Err("xkbcli zaman aşımına uğradı".into()),
        Ok(Err(e)) => Err(format!("xkbcli çıktısı okunamadı: {e}")),
        Ok(Ok(text)) if failed || text.is_empty() => Err("xkbcli bu düzeni derleyemedi".into()),
        Ok(Ok(text)) => Ok(text),
    }
}

/// `wl_keyboard.modifiers` olayının alanları.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub depressed: u32,
    pub latched: u32,
    pub locked: u32,
    pub group: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Leds {
    pub caps: bool,
    pub num: bool,
    pub scroll: bool,
}

/// Kısayollarda kullanılan değiştiriciler; bitler `jw_config::Mods` ile aynıdır.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ModMask(pub u32);

impl ModMask {
    pub const NONE: ModMask = ModMask(0);
    pub const SHIFT: ModMask = ModMask(1);
    pub const CTRL: ModMask = ModMask(1 << 2);
    pub const ALT: ModMask = ModMask(1 << 3);
    pub const SUPER: ModMask = ModMask(1 << 6);

    pub fn bits(self) -> u32 {
        self.0
    }

    pub fn contains(self, other: ModMask) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for ModMask {
    type Output = ModMask;
    fn bitor(self, o: ModMask) -> ModMask {
        ModMask(self.0 | o.0)
    }
}

/// Keymap'ten bağımsız yaklaşık yanıt: değiştirici ve kilit tuşları dışındaki her tuş yinelenir.
/// Elinizde keymap varsa [`Keymap::repeats`] kesindir.
pub fn repeats(code_evdev: u32) -> bool {
    // KEY_LEFTCTRL, LEFTSHIFT, RIGHTSHIFT, LEFTALT, CAPSLOCK, NUMLOCK, SCROLLLOCK, RIGHTCTRL, RIGHTALT, LEFTMETA, RIGHTMETA
    !matches!(code_evdev, 29 | 42 | 54 | 56 | 58 | 69 | 70 | 97 | 100 | 125 | 126)
}

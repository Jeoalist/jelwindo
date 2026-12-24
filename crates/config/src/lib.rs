//! jelwindo ayar dosyası: kendi TOML ayrıştırıcımız, tipli `Config` ve pencere kuralı eşleştiricisi.
//!
//! Hatalı *değer* uyarı üretir ve varsayılana döner; hatalı *sözdizimi* `Err` döner ve sunucu eski
//! ayarı korur. Hiçbir girdi paniğe yol açmaz.

mod bind;
mod matcher;
mod read;
pub mod toml;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

pub use bind::{Action, Bind, Direction, Mods, Trigger, TriggerKey, WorkspaceTarget, dedupe_binds};
pub use matcher::Pattern;

/// Depodaki `config.example.toml`; kullanıcının dosyası yoksa bu yazılır.
pub const DEFAULT_CONFIG: &str = include_str!("../../../config.example.toml");

/// Düz (premultiplied olmayan) 0xAARRGGBB renk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    /// `#rgb`, `#rrggbb` veya `#rrggbbaa`.
    pub fn parse(s: &str) -> Option<Color> {
        let hex = s.trim().strip_prefix('#')?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(hex, 16).ok()?;
        match hex.len() {
            3 => {
                let (r, g, b) = (v >> 8 & 15, v >> 4 & 15, v & 15);
                Some(Color(0xff00_0000 | (r * 17) << 16 | (g * 17) << 8 | (b * 17)))
            }
            6 => Some(Color(0xff00_0000 | v)),
            8 => Some(Color(v.rotate_right(8))),
            _ => None,
        }
    }

    pub fn argb(self) -> u32 {
        self.0
    }

    /// `jw-render`'ın beklediği premultiplied ARGB.
    pub fn premultiplied(self) -> u32 {
        let a = self.0 >> 24;
        let m = |shift: u32| (((self.0 >> shift & 255) * a + 127) / 255) << shift;
        a << 24 | m(16) | m(8) | m(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutKind {
    Dwindle,
    Master,
    Scroll,
}

/// `layout = "scroll"` ayarları; genişlikler kullanılabilir alana orandır.
#[derive(Clone, Debug, PartialEq)]
pub struct Scroll {
    pub column_width: f64,
    /// `cyclewidth` bunlar arasında döner; hiç boş kalmaz.
    pub widths: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct General {
    pub gaps_in: i32,
    pub gaps_out: i32,
    pub border_size: i32,
    pub layout: LayoutKind,
    pub workspaces: u32,
    pub focus_follows_mouse: bool,
    /// SUPER basılıyken alan rakamından sonraki rakamlar o alanın penceresini seçer.
    pub workspace_then_window: bool,
    pub background: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    pub active_border: Color,
    pub inactive_border: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub kb_layout: String,
    pub kb_variant: String,
    pub kb_options: String,
    /// Saniyedeki tekrar; 0 = tekrar kapalı.
    pub repeat_rate: i32,
    pub repeat_delay: i32,
    pub sensitivity: f64,
    pub natural_scroll: bool,
    pub touchpad: Touchpad,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Touchpad {
    pub natural_scroll: bool,
    pub tap: bool,
    pub scroll_factor: f64,
    pub disable_while_typing: bool,
    pub workspace_swipe: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    pub theme: String,
    pub size: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Xwayland {
    pub enabled: bool,
    /// `xwayland-satellite`: PATH'te aranan ad ya da yol (`~` açılmış).
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Preferred,
    /// `refresh_mhz` 0 ise en yüksek yenileme hızı seçilir.
    Fixed { w: i32, h: i32, refresh_mhz: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Auto,
    At { x: i32, y: i32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    /// `*` ya da bağlayıcı adı (`eDP-2`).
    pub name: String,
    pub mode: Mode,
    /// 0 = otomatik.
    pub scale: f64,
    pub position: Position,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    /// `None` = bu alana bakılmaz.
    pub app_id: Option<Pattern>,
    pub title: Option<Pattern>,
    pub opacity: f64,
    pub float: bool,
    pub pin: bool,
    pub border: bool,
    pub fullscreen: bool,
    /// 0 = yönlendirme yok.
    pub workspace: u32,
    pub line: u32,
}

impl Rule {
    pub fn matches(&self, app_id: &str, title: &str) -> bool {
        self.app_id.as_ref().is_none_or(|p| p.is_match(app_id))
            && self.title.as_ref().is_none_or(|p| p.is_match(title))
    }
}

/// Bir pencereye uyan bütün kuralların birleşimi (bkz. [`Config::rules_for`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Applied {
    pub opacity: f64,
    pub float: bool,
    pub pin: bool,
    pub border: bool,
    pub fullscreen: bool,
    pub workspace: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub general: General,
    pub scroll: Scroll,
    pub colors: Colors,
    pub input: Input,
    pub cursor: Cursor,
    pub xwayland: Xwayland,
    pub outputs: Vec<Output>,
    /// Dosyadaki sırayla; değerlerde `~` ve `$HOME` açılmış durumda.
    pub env: Vec<(String, String)>,
    pub startup: Vec<String>,
    pub binds: Vec<Bind>,
    pub rules: Vec<Rule>,
}

impl Default for Config {
    /// Boş bir dosyanın karşılığı: kısayol, kural ve başlangıç komutu yok.
    fn default() -> Config {
        Config {
            general: General {
                gaps_in: 1,
                gaps_out: 10,
                border_size: 1,
                layout: LayoutKind::Dwindle,
                workspaces: 10,
                focus_follows_mouse: true,
                workspace_then_window: true,
                background: Color(0xff1e2326),
            },
            scroll: Scroll { column_width: 0.6667, widths: vec![0.5, 0.6667, 1.0] },
            colors: Colors {
                active_border: Color(0xffa7c080),
                inactive_border: Color(0xff374145),
            },
            input: Input {
                kb_layout: "tr".into(),
                kb_variant: String::new(),
                kb_options: String::new(),
                repeat_rate: 25,
                repeat_delay: 600,
                sensitivity: 0.0,
                natural_scroll: false,
                touchpad: Touchpad {
                    natural_scroll: false,
                    tap: true,
                    scroll_factor: 1.0,
                    disable_while_typing: true,
                    workspace_swipe: true,
                },
            },
            cursor: Cursor { theme: "default".into(), size: 24 },
            xwayland: Xwayland { enabled: true, path: "xwayland-satellite".into() },
            outputs: Vec::new(),
            env: Vec::new(),
            startup: Vec::new(),
            binds: Vec::new(),
            rules: Vec::new(),
        }
    }
}

/// Dosya yüklendi ama bu satırdaki değer kullanılamadı.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub line: u32,
    pub msg: String,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "satır {}: {}", self.line, self.msg)
    }
}

/// Dosya hiç yüklenemedi.
#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    Syntax { line: u32, msg: String },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Io(e) => write!(f, "ayar dosyası okunamadı: {e}"),
            LoadError::Syntax { line, msg } => write!(f, "satır {line}: sözdizimi hatası: {msg}"),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<io::Error> for LoadError {
    fn from(e: io::Error) -> LoadError {
        LoadError::Io(e)
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<(Config, Vec<Warning>), LoadError> {
        let bytes = std::fs::read(path)?;
        let text = std::str::from_utf8(&bytes).map_err(|e| {
            let before = &bytes[..e.valid_up_to()];
            let line = before.iter().filter(|&&b| b == b'\n').count() as u32 + 1;
            LoadError::Syntax { line, msg: "dosya geçerli UTF-8 değil".into() }
        })?;
        Config::parse(text)
    }

    /// `load` gibi; dosya yoksa önce dizini ve [`DEFAULT_CONFIG`] içeriğini yazar.
    pub fn load_or_create(path: &Path) -> Result<(Config, Vec<Warning>), LoadError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // create_new: arada başkası yazdıysa kullanıcının dosyasını ezmeyiz.
        match std::fs::File::create_new(path) {
            Ok(mut f) => io::Write::write_all(&mut f, DEFAULT_CONFIG.as_bytes())?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        Config::load(path)
    }

    pub fn parse(text: &str) -> Result<(Config, Vec<Warning>), LoadError> {
        let home = std::env::var("HOME").unwrap_or_default();
        Config::parse_with_home(text, &home)
    }

    /// `parse`, ama `~`/`$HOME` için verilen dizini kullanır.
    pub fn parse_with_home(text: &str, home: &str) -> Result<(Config, Vec<Warning>), LoadError> {
        let doc = toml::parse(text)
            .map_err(|e| LoadError::Syntax { line: e.line, msg: e.msg })?;
        Ok(read::read(doc, home))
    }

    /// Gömülü örnek ayar: açılışta kullanıcının dosyası bozuksa kullanılacak yedek.
    pub fn builtin() -> Config {
        Config::parse(DEFAULT_CONFIG).map(|(c, _)| c).unwrap_or_default()
    }

    /// `$XDG_CONFIG_HOME/jelwindo/config.toml`, yoksa `~/.config/jelwindo/config.toml`.
    pub fn default_path() -> PathBuf {
        let base = match std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
            // XDG: göreli yollar geçersizdir.
            Some(p) if p.is_absolute() => p,
            _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"),
        };
        base.join("jelwindo/config.toml")
    }

    /// Ada tam uyan ilk `[[output]]`, yoksa ilk `*`.
    pub fn output_for(&self, name: &str) -> Option<&Output> {
        let find = |n: &str| self.outputs.iter().find(|o| o.name == n);
        find(name).or_else(|| find("*"))
    }

    /// Uyan kuralları birleştirir: float/pin/fullscreen herhangi birinde `true` ise açık, border
    /// herhangi birinde `false` ise kapalı; opacity (1 dışındaki) ve workspace'te (0 dışındaki) son kural geçerli.
    pub fn rules_for(&self, app_id: &str, title: &str) -> Applied {
        let mut a = Applied {
            opacity: 1.0,
            float: false,
            pin: false,
            border: true,
            fullscreen: false,
            workspace: 0,
        };
        for r in self.rules.iter().filter(|r| r.matches(app_id, title)) {
            a.float |= r.float;
            a.pin |= r.pin;
            a.fullscreen |= r.fullscreen;
            a.border &= r.border;
            if r.opacity != 1.0 {
                a.opacity = r.opacity;
            }
            if r.workspace != 0 {
                a.workspace = r.workspace;
            }
        }
        a
    }
}

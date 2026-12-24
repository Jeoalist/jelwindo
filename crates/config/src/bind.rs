//! Kısayollar: tetikleyici ve eylem metinlerinin tipli karşılıkları.

/// Değiştirici tuşlar. Bitler X11/XKB gerçek değiştirici bitleridir ve `jw_xkb::ModMask` ile aynıdır.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods(pub u32);

impl Mods {
    pub const NONE: Mods = Mods(0);
    pub const SHIFT: Mods = Mods(1);
    pub const CTRL: Mods = Mods(1 << 2);
    pub const ALT: Mods = Mods(1 << 3);
    pub const SUPER: Mods = Mods(1 << 6);

    pub fn bits(self) -> u32 {
        self.0
    }

    pub fn contains(self, other: Mods) -> bool {
        self.0 & other.0 == other.0
    }

    fn from_name(name: &str) -> Option<Mods> {
        Some(match name.to_ascii_uppercase().as_str() {
            "SUPER" | "WIN" | "LOGO" | "MOD4" => Mods::SUPER,
            "SHIFT" => Mods::SHIFT,
            "CTRL" | "CONTROL" => Mods::CTRL,
            "ALT" | "MOD1" => Mods::ALT,
            _ => return None,
        })
    }
}

impl std::ops::BitOr for Mods {
    type Output = Mods;
    fn bitor(self, o: Mods) -> Mods {
        Mods(self.0 | o.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TriggerKey {
    /// XKB keysym adı, dosyada yazıldığı gibi. Sunucu `jw_xkb::keysym_from_name` ile çözer.
    Keysym(String),
    /// `code:N`: XKB tuş kodu (evdev kodu + 8).
    Code(u32),
    /// `mouse:N`: evdev düğme kodu (272 = sol).
    Mouse(u32),
    /// Tekerlek yukarı/ileri (wl_pointer dikey ekseninde negatif değer).
    WheelUp,
    WheelDown,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Trigger {
    pub mods: Mods,
    pub key: TriggerKey,
}

impl Trigger {
    pub fn parse(text: &str) -> Result<Trigger, String> {
        let mut mods = Mods::NONE;
        let mut parts = text.split('+').map(str::trim).peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_some() {
                mods = mods | Mods::from_name(part).ok_or_else(|| {
                    if part.is_empty() {
                        "'+' çevresinde boş parça var (artı tuşu için 'plus' yazın)".to_string()
                    } else {
                        format!("bilinmeyen değiştirici '{part}' (SUPER, SHIFT, CTRL, ALT)")
                    }
                })?;
            } else {
                return Ok(Trigger { mods, key: parse_key(part)? });
            }
        }
        Err("boş tuş".into())
    }
}

fn parse_key(part: &str) -> Result<TriggerKey, String> {
    if part.is_empty() {
        return Err("tuş adı eksik (artı tuşu için 'plus' yazın)".into());
    }
    if Mods::from_name(part).is_some() {
        return Err(format!("'{part}' değiştiricisinden sonra bir tuş gerekir"));
    }
    let number = |s: &str, max: u32| {
        s.parse::<u32>().ok().filter(|n| *n <= max).ok_or_else(|| format!("geçersiz sayı: '{part}'"))
    };
    if let Some(n) = part.strip_prefix("code:") {
        let code = number(n, 0x2ff + 8)?;
        // İlk 8 XKB kodu evdev'de karşılıksızdır; sunucu 8 çıkarır.
        return if code < 8 { Err(format!("'{part}': kod en az 8 olmalı")) } else { Ok(TriggerKey::Code(code)) };
    }
    if let Some(n) = part.strip_prefix("mouse:") {
        return Ok(TriggerKey::Mouse(number(n, 0x2ff)?));
    }
    match part {
        "wheel_up" => Ok(TriggerKey::WheelUp),
        "wheel_down" => Ok(TriggerKey::WheelDown),
        _ if part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') => Ok(TriggerKey::Keysym(part.into())),
        _ => Err(format!("geçersiz tuş adı '{part}' (keysym adı beklenir, ör. 'comma', 'idotless')")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkspaceTarget {
    /// 1'den başlar; `general.workspaces`'ı aşmadığı denetlenmiştir.
    Id(u32),
    /// `+1` / `-1`: numaraya göre.
    Relative(i32),
    /// `e+1` / `e-1`: yalnızca var olan (dolu ya da görünen) alanlar arasında.
    Existing(i32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Exec(String),
    Close,
    Quit,
    Float,
    Fullscreen,
    ToggleSplit,
    /// Kaydırmalı düzende sütunu `scroll.widths`'teki sıradaki genişliğe getirir.
    CycleWidth,
    Focus(Direction),
    MoveWindow(Direction),
    Workspace(WorkspaceTarget),
    MoveToWorkspace(WorkspaceTarget),
    /// Özel çalışma alanının adı.
    ToggleSpecial(String),
    MoveToSpecial(String),
    MoveMouse,
    ResizeMouse,
    Reload,
    Pseudo,
}

/// `arg` verilmediğinde kullanılan özel çalışma alanı adı.
const DEFAULT_SPECIAL: &str = "special";

impl Action {
    pub fn parse(name: &str, arg: &str, workspaces: u32) -> Result<Action, String> {
        let trimmed = arg.trim();
        let special = || match trimmed {
            "" => DEFAULT_SPECIAL.to_string(),
            s => s.to_string(),
        };
        let action = match name {
            "exec" if trimmed.is_empty() => return Err("exec için arg (komut) gerekir".into()),
            "exec" if arg.contains('\0') => return Err("komutta NUL karakteri olamaz".into()),
            "exec" => return Ok(Action::Exec(arg.to_string())),
            "focus" => return direction(trimmed).map(Action::Focus),
            "movewindow" => return direction(trimmed).map(Action::MoveWindow),
            "workspace" => return workspace(trimmed, workspaces).map(Action::Workspace),
            "movetoworkspace" => return workspace(trimmed, workspaces).map(Action::MoveToWorkspace),
            "togglespecial" => return Ok(Action::ToggleSpecial(special())),
            "movetospecial" => return Ok(Action::MoveToSpecial(special())),
            "close" => Action::Close,
            "quit" => Action::Quit,
            "float" => Action::Float,
            "fullscreen" => Action::Fullscreen,
            "togglesplit" => Action::ToggleSplit,
            "cyclewidth" => Action::CycleWidth,
            "movemouse" => Action::MoveMouse,
            "resizemouse" => Action::ResizeMouse,
            "reload" => Action::Reload,
            "pseudo" => Action::Pseudo,
            _ => return Err(format!("bilinmeyen eylem '{name}'")),
        };
        if trimmed.is_empty() { Ok(action) } else { Err(format!("'{name}' arg almaz")) }
    }
}

fn direction(s: &str) -> Result<Direction, String> {
    match s {
        "left" => Ok(Direction::Left),
        "right" => Ok(Direction::Right),
        "up" => Ok(Direction::Up),
        "down" => Ok(Direction::Down),
        _ => Err(format!("geçersiz yön '{s}' (left, right, up, down)")),
    }
}

fn workspace(s: &str, workspaces: u32) -> Result<WorkspaceTarget, String> {
    let bad = || format!("geçersiz çalışma alanı '{s}' (1..{workspaces}, +1, -1, e+1, e-1)");
    let step = |s: &str| s.parse::<i32>().ok().filter(|n| *n != 0 && n.unsigned_abs() <= 1000).ok_or_else(bad);
    if let Some(rel) = s.strip_prefix('e').filter(|r| r.starts_with(['+', '-'])) {
        return step(rel).map(WorkspaceTarget::Existing);
    }
    if s.starts_with(['+', '-']) {
        return step(s).map(WorkspaceTarget::Relative);
    }
    let id = s.parse::<u32>().map_err(|_| bad())?;
    if (1..=workspaces).contains(&id) { Ok(WorkspaceTarget::Id(id)) } else { Err(bad()) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bind {
    pub trigger: Trigger,
    pub action: Action,
    pub repeat: bool,
    pub locked: bool,
    /// `[[bind]]` başlığının satırı; sunucunun kendi uyarıları için.
    pub line: u32,
}

/// Tek bir tuş basışına uyan bağlardan, eylemi (arg dahil) aynı olanların yalnızca ilkini bırakır.
///
/// `i`, `I`, `Iabovedot` ve `code:48` aynı basışa uyabilir; aç/kapa yapan bir komut iki kez
/// çalışırsa kendini iptal eder. Sunucu, basışa uyan bağları bununla süzüp çalıştırmalıdır.
pub fn dedupe_binds<'a>(matching: impl IntoIterator<Item = &'a Bind>) -> Vec<&'a Bind> {
    let mut out: Vec<&Bind> = Vec::new();
    for bind in matching {
        if !out.iter().any(|b| b.action == bind.action) {
            out.push(bind);
        }
    }
    out
}

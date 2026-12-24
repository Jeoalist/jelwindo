//! Sunucuyla paylaşılan türler: durum görüntüsü, komutlar, olaylar.
//!
//! Tüm yapılar `Default` verir; sunucu yalnızca bildiği alanları doldurup gerisini
//! `..Default::default()` ile bırakabilir. Pencere/katman adresleri sıfırdan farklı `u64` kimliklerdir.

use std::path::PathBuf;

/// Çalışma alanı başvurusu. Özel alanların kimliği negatif, adı `special:<ad>` olmalıdır.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WsRef {
    pub id: i32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub id: i32,
    pub name: String,
    pub description: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    /// Kipin fiziksel pikseli (ölçek ve dönüş uygulanmadan).
    pub w: i32,
    pub h: i32,
    pub mm_w: i32,
    pub mm_h: i32,
    pub refresh_mhz: i32,
    /// Mantıksal konum.
    pub x: i32,
    pub y: i32,
    pub active_workspace: WsRef,
    pub special_workspace: Option<WsRef>,
    /// Katmanların ayırdığı alan: sol, üst, sağ, alt.
    pub reserved: [i32; 4],
    pub scale: f64,
    /// wl_output.transform değeri (0..=7).
    pub transform: u8,
    pub focused: bool,
    pub dpms: bool,
    pub vrr: bool,
    /// Ör. `XRGB8888`.
    pub format: String,
    /// (genişlik, yükseklik, mHz)
    pub modes: Vec<(i32, i32, i32)>,
    pub hw_cursor: bool,
    /// `drm`, `wayland`, `headless`.
    pub backend: String,
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor {
            id: 0,
            name: String::new(),
            description: String::new(),
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            w: 0,
            h: 0,
            mm_w: 0,
            mm_h: 0,
            refresh_mhz: 0,
            x: 0,
            y: 0,
            active_workspace: WsRef::default(),
            special_workspace: None,
            reserved: [0; 4],
            scale: 1.0,
            transform: 0,
            focused: false,
            dpms: true,
            vrr: false,
            format: "XRGB8888".into(),
            modes: Vec::new(),
            hw_cursor: false,
            backend: "drm".into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workspace {
    pub id: i32,
    pub name: String,
    /// Monitör adı ve kimliği.
    pub monitor: String,
    pub monitor_id: i32,
    pub windows: u32,
    pub has_fullscreen: bool,
    pub last_window: Option<u64>,
    pub last_window_title: String,
    pub persistent: bool,
    /// `dwindle` | `master` | `scroll`
    pub layout: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Client {
    pub addr: u64,
    pub mapped: bool,
    pub hidden: bool,
    pub visible: bool,
    pub accepts_input: bool,
    /// Mantıksal, küresel konum ve boyut (kenarlık hariç).
    pub at: (i32, i32),
    pub size: (i32, i32),
    pub workspace: WsRef,
    pub floating: bool,
    pub monitor: i32,
    pub class: String,
    pub title: String,
    pub initial_class: String,
    pub initial_title: String,
    pub pid: i32,
    pub xwayland: bool,
    pub pinned: bool,
    /// Hyprland değerleri: 0 yok, 1 büyütülmüş, 2 tam ekran.
    pub fullscreen: u8,
    pub fullscreen_client: u8,
    pub tags: Vec<String>,
    /// 0 = şu an odakta, 1 = bir önceki...
    pub focus_history_id: i32,
    pub inhibiting_idle: bool,
    pub xdg_tag: String,
    pub xdg_description: String,
    /// `none` | `photo` | `video` | `game`
    pub content_type: String,
    pub stable_id: u64,
    /// Çizim sırası; büyük olan üsttedir. Hyprland'de yoktur (`stackOrder`).
    pub stack: i32,
    /// `at`/`size`'ın yuvarlanmamış hâli: monitörün sol üstüne göre fiziksel piksel. Hyprland'de yoktur (`pixelRect`).
    pub pixels: [i32; 4],
}

impl Default for Client {
    fn default() -> Self {
        Client {
            addr: 0,
            mapped: true,
            hidden: false,
            visible: true,
            accepts_input: true,
            at: (0, 0),
            size: (0, 0),
            workspace: WsRef::default(),
            floating: false,
            monitor: 0,
            class: String::new(),
            title: String::new(),
            initial_class: String::new(),
            initial_title: String::new(),
            pid: 0,
            xwayland: false,
            pinned: false,
            fullscreen: 0,
            fullscreen_client: 0,
            tags: Vec::new(),
            focus_history_id: 0,
            inhibiting_idle: false,
            xdg_tag: String::new(),
            xdg_description: String::new(),
            content_type: "none".into(),
            stable_id: 0,
            stack: 0,
            pixels: [0; 4],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    pub addr: u64,
    /// Monitör adı.
    pub monitor: String,
    /// 0 background, 1 bottom, 2 top, 3 overlay
    pub level: u8,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub namespace: String,
    pub pid: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mouse {
    pub addr: u64,
    pub name: String,
    pub default_speed: f64,
    pub scroll_factor: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keyboard {
    pub addr: u64,
    pub name: String,
    pub rules: String,
    pub model: String,
    pub layout: String,
    pub variant: String,
    pub options: String,
    pub active_layout_index: u32,
    /// Ör. `Turkish`.
    pub active_keymap: String,
    pub caps_lock: bool,
    pub num_lock: bool,
    pub main: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    pub mice: Vec<Mouse>,
    pub keyboards: Vec<Keyboard>,
    /// (adres, ad), ör. `Lid Switch`
    pub switches: Vec<(u64, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub monitors: Vec<Monitor>,
    pub workspaces: Vec<Workspace>,
    pub clients: Vec<Client>,
    pub layers: Vec<Layer>,
    pub active_workspace: i32,
    pub active_window: Option<u64>,
    pub cursor: (f64, f64),
    pub devices: Devices,
    /// jelwindo sürümü, ör. `0.1.0`.
    pub version: String,
}

/// Bir kısayol; `binds` isteği için.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bind {
    /// Hyprland maskesi: SHIFT 1, CTRL 4, ALT 8, SUPER 64
    pub modmask: u32,
    pub key: String,
    pub keycode: u32,
    pub action: String,
    pub arg: String,
    pub repeat: bool,
    pub locked: bool,
    pub mouse: bool,
}

/// `getoption` yanıtı.
#[derive(Clone, Debug, PartialEq)]
pub enum OptionValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    /// üst sağ alt sol
    Gaps([i32; 4]),
    /// `aarrggbb` renkleri ve açı
    Gradient(Vec<u32>, i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Dispatch(Dispatch),
    Reload,
    SetCursor(String, u32),
    /// Tıklanan pencereyi öldürme kipi (`hyprctl kill`).
    Kill,
    Notify(String),
    /// Mutlak yola PNG yaz.
    Screenshot(PathBuf),
    /// Yalnızca `Ipc::set_test_enabled(true)` ise üretilir.
    Test(TestInput),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dispatch {
    Exec(String),
    CloseWindow(Sel),
    Workspace(WsSel),
    MoveToWorkspace { ws: WsSel, silent: bool, win: Sel },
    /// Özel alanın `special:` öneksiz adı; adsızsa boş.
    ToggleSpecial(String),
    ToggleFloating(Sel),
    /// Aç/kapa. 0 = tam ekran, 1 = büyütme (çubuk görünür kalır).
    Fullscreen(Sel, u8),
    MoveFocus(Dir),
    MoveWindow(Dir),
    FocusWindow(Sel),
    ToggleSplit,
    /// Kaydırmalı düzende sütunu sıradaki genişliğe getirir.
    CycleWidth,
    Pseudo,
    Pin(Sel),
    /// `exact` ise dx,dy yeni boyuttur.
    ResizeActive { dx: i32, dy: i32, exact: bool },
    /// `exact` ise dx,dy yeni konumdur.
    MoveActive { dx: i32, dy: i32, exact: bool },
    ResizeWindow { win: Sel, dx: i32, dy: i32, exact: bool },
    MoveWindowPixel { win: Sel, dx: i32, dy: i32, exact: bool },
    /// None = tersine çevir.
    Dpms(Option<bool>),
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Pencere seçici. `resolve` ile kimliğe çevrilir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sel {
    Active,
    Addr(u64),
    Class(String),
    InitialClass(String),
    Title(String),
    InitialTitle(String),
    Pid(i32),
    /// Etkin alandaki ilk yüzen / döşeli pencere
    Floating,
    Tiled,
}

impl Sel {
    pub fn resolve(&self, s: &Snapshot) -> Option<u64> {
        let find = |f: &dyn Fn(&Client) -> bool| s.clients.iter().find(|c| c.mapped && f(c)).map(|c| c.addr);
        let re = |p: &str, get: &dyn Fn(&Client) -> &str| {
            let m = crate::pattern::Pattern::new(p).ok()?;
            find(&|c| m.matches(get(c)))
        };
        match self {
            Sel::Active => s.active_window,
            Sel::Addr(a) => find(&|c| c.addr == *a),
            Sel::Class(p) => re(p, &|c| &c.class),
            Sel::InitialClass(p) => re(p, &|c| &c.initial_class),
            Sel::Title(p) => re(p, &|c| &c.title),
            Sel::InitialTitle(p) => re(p, &|c| &c.initial_title),
            Sel::Pid(p) => find(&|c| c.pid == *p),
            Sel::Floating => find(&|c| c.floating && c.workspace.id == s.active_workspace),
            Sel::Tiled => find(&|c| !c.floating && c.workspace.id == s.active_workspace),
        }
    }
}

/// Çalışma alanı seçici.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WsSel {
    Id(i32),
    Name(String),
    /// `+1` / `-1`: boş olanlar dahil
    Relative(i32),
    /// `e+1` / `e-1` (ve `m±n`): var olanlar arasında, sonda başa sarar
    RelativeOpen(i32),
    Previous,
    /// Penceresi olmayan ilk alan
    Empty,
    /// `special:` öneksiz ad; adsızsa boş
    Special(String),
}

impl WsSel {
    /// Sayısal kimliğe çevirir. `Previous`, `Special` ve bilinmeyen `Name` için `None`:
    /// bunları yalnızca sunucu bilir.
    pub fn resolve(&self, s: &Snapshot) -> Option<i32> {
        match self {
            WsSel::Id(n) => Some(*n),
            WsSel::Name(n) => s.workspaces.iter().find(|w| w.name == *n).map(|w| w.id),
            WsSel::Relative(d) => Some(s.active_workspace.saturating_add(*d).max(1)),
            WsSel::RelativeOpen(d) => {
                let mut ids: Vec<i32> = s.workspaces.iter().map(|w| w.id).filter(|i| *i > 0).collect();
                ids.push(s.active_workspace.max(1));
                ids.sort_unstable();
                ids.dedup();
                let at = ids.iter().position(|i| *i == s.active_workspace.max(1))? as i64;
                Some(ids[(at + *d as i64).rem_euclid(ids.len() as i64) as usize])
            }
            WsSel::Empty => {
                (1..i32::MAX).find(|i| !s.workspaces.iter().any(|w| w.id == *i && w.windows > 0))
            }
            WsSel::Previous | WsSel::Special(_) => None,
        }
    }
}

/// Test için giriş enjeksiyonu; `hyprctl test ...`.
#[derive(Clone, Debug, PartialEq)]
pub enum TestInput {
    /// evdev kodu
    Key { code: u32, pressed: bool },
    /// Göreli hareket
    Motion { dx: f64, dy: f64 },
    /// Mantıksal, küresel konum
    MotionAbs { x: f64, y: f64 },
    /// BTN_LEFT = 272
    Button { code: u32, pressed: bool },
    Scroll { dx: f64, dy: f64 },
    SwipeBegin { fingers: u32 },
    SwipeUpdate { dx: f64, dy: f64 },
    SwipeEnd { cancelled: bool },
}

/// socket2 olayları. v1 ve v2 biçimleri birlikte yazılır.
#[derive(Clone, Debug, PartialEq)]
pub enum IpcEvent {
    Workspace { id: i32, name: String },
    FocusedMon { mon: String, ws: WsRef },
    /// Odak yoksa `addr: None`.
    ActiveWindow { class: String, title: String, addr: Option<u64> },
    OpenWindow { addr: u64, workspace: String, class: String, title: String },
    CloseWindow { addr: u64 },
    MoveWindow { addr: u64, ws: WsRef },
    WindowTitle { addr: u64, title: String },
    CreateWorkspace { id: i32, name: String },
    DestroyWorkspace { id: i32, name: String },
    MoveWorkspace { id: i32, name: String, mon: String },
    /// Kapandıysa `ws: None`.
    ActiveSpecial { ws: Option<WsRef>, mon: String },
    Fullscreen(bool),
    ChangeFloating { addr: u64, floating: bool },
    Pin { addr: u64, pinned: bool },
    Urgent { addr: u64 },
    OpenLayer(String),
    CloseLayer(String),
    MonitorAdded { id: i32, name: String, description: String },
    MonitorRemoved { id: i32, name: String, description: String },
    ActiveLayout { keyboard: String, layout: String },
    /// Ekran yakalama başladı/bitti; owner: 0 monitör, 1 pencere
    Screencast { active: bool, owner: u8 },
    ConfigReloaded,
}

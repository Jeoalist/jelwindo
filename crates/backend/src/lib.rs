//! jw-backend: ekran (KMS), giriş (evdev), oturum (logind) ve test/iç içe arka uçları.
//!
//! Sunucu yalnızca [`Backend`] özelliğini görür; hangi arka ucun çalıştığını bilmez.

use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::path::PathBuf;

pub mod accel;
pub mod dbus;
mod drm;
pub mod edid;
pub mod evdev;
mod ffi;
pub mod headless;
mod input;
pub mod kms;
pub mod logind;
mod nested;
mod shadow;
pub mod touchpad;
mod uevent;

pub use jw_sys::{Dmabuf, DmabufPlane};

pub use headless::{HeadlessHandle, open_headless_with_handle};

/// evdev düğme kodları (linux/input-event-codes.h).
pub const BTN_LEFT: u32 = 0x110;
pub const BTN_RIGHT: u32 = 0x111;
pub const BTN_MIDDLE: u32 = 0x112;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Çizilecek arka tampon, XRGB8888. Bellek önbelleklidir: okumak da ucuzdur.
pub struct Frame<'a> {
    pub pixels: &'a mut [u8],
    pub stride: usize,
    pub w: i32,
    pub h: i32,
    /// İçeriğin kaç kare eski olduğu; 0 = bilinmiyor, tümünü çiz.
    pub age: u32,
}

/// İmleç görüntüsü: premultiplied ARGB8888.
#[derive(Clone, Copy)]
pub struct CursorImage<'a> {
    pub pixels: &'a [u8],
    pub stride: usize,
    pub w: i32,
    pub h: i32,
    pub hot_x: i32,
    pub hot_y: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutputInfo {
    pub name: String,
    pub make: String,
    pub model: String,
    pub w: i32,
    pub h: i32,
    pub refresh_mhz: i32,
    pub mm_w: i32,
    pub mm_h: i32,
    /// (genişlik, yükseklik, mHz)
    pub modes: Vec<(i32, i32, i32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InputConfig {
    /// -1.0 ..= 1.0
    pub sensitivity: f64,
    /// Fare tekerleği için doğal kaydırma.
    pub natural_scroll: bool,
    pub tap: bool,
    /// Yalnızca touchpad kaydırması.
    pub scroll_factor: f64,
    pub touchpad_natural_scroll: bool,
    pub disable_while_typing: bool,
}

impl Default for InputConfig {
    fn default() -> Self {
        InputConfig {
            sensitivity: 0.0,
            natural_scroll: false,
            tap: true,
            scroll_factor: 1.0,
            touchpad_natural_scroll: false,
            disable_while_typing: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollSource {
    Wheel,
    Finger,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BackendEvent {
    Key { time: u32, code: u32, pressed: bool },
    Motion { time: u32, dx: f64, dy: f64, raw_dx: f64, raw_dy: f64 },
    /// x, y: 0..1 (çıktının içinde)
    MotionAbs { time: u32, output: usize, x: f64, y: f64 },
    Button { time: u32, code: u32, pressed: bool },
    /// Pozitif dy = aşağı/içerik ileri. `stop` geldiğinde dx = dy = 0.
    Scroll { time: u32, source: ScrollSource, dx: f64, dy: f64, v120: (i32, i32), stop: bool },
    SwipeBegin { time: u32, fingers: u32 },
    SwipeUpdate { time: u32, dx: f64, dy: f64 },
    SwipeEnd { time: u32, cancelled: bool },
    PinchBegin { time: u32, fingers: u32 },
    /// `scale` başlangıca göre mutlak, `rotation` son olaydan beri derece (saat yönü pozitif).
    PinchUpdate { time: u32, dx: f64, dy: f64, scale: f64, rotation: f64 },
    PinchEnd { time: u32, cancelled: bool },
    Lid { closed: bool },
    Presented { output: usize, time_ns: u64, seq: u32 },
    OutputsChanged,
    FdsChanged,
    SessionPaused,
    SessionResumed,
    /// Günlüğe yazılacak bilgi (KMS yolu, bulunan aygıt); işlenmesi gerekmez.
    Note(String),
    Quit,
}

pub trait Backend {
    /// epoll'a eklenecek (okuma) fd'leri; değişirse `BackendEvent::FdsChanged`.
    fn fds(&self) -> Vec<RawFd>;
    fn dispatch(&mut self, out: &mut Vec<BackendEvent>) -> io::Result<()>;
    fn outputs(&self) -> &[OutputInfo];
    /// None = flip bekliyor ya da ekran kapalı/oturum duraklatılmış.
    fn begin_frame(&mut self, output: usize) -> Option<Frame<'_>>;
    fn end_frame(&mut self, output: usize, damage: &[Rect]) -> io::Result<()>;
    /// Donanım imleci. Sonuç için ardından `has_hw_cursor` sorulur.
    fn set_cursor(&mut self, img: Option<CursorImage<'_>>);
    /// İmlecin sıcak noktasının çıktı içindeki yeri, fiziksel piksel.
    fn move_cursor(&mut self, output: usize, x: i32, y: i32);
    /// false ise sunucu imleci kendisi çizer.
    fn has_hw_cursor(&self) -> bool;
    fn switch_vt(&mut self, vt: u32);
    fn set_dpms(&mut self, on: bool);
    /// Son gösterilen kare bir daha kendiliğinden gösterilmesin (ekran kapalıyken ya da başka VT'deyken oturum
    /// kilitlendi). Dönüşte ekran, sunucunun vereceği ilk kareye dek eski içerikle yakılmaz.
    fn forget_frames(&mut self) {}
    fn render_node(&self) -> Option<PathBuf>;

    // --- GPU yolu ---
    /// GBM aygıtı açmak için fd. KMS'in kullandığı dosya tanımından AYRIDIR (bkz. docs/backend.md).
    fn drm_fd(&self) -> Option<RawFd> {
        None
    }
    /// (fourcc, modifier listesi). Modifier bilinmiyorsa liste yalnızca `DRM_FORMAT_MOD_INVALID` taşır.
    fn scanout_formats(&self, _output: usize) -> Vec<(u32, Vec<u64>)> {
        Vec::new()
    }
    /// `buf` çağıranda kalır; dönen numara `destroy_fb`'ye dek geçerlidir.
    fn import_fb(&mut self, _buf: &Dmabuf) -> io::Result<u32> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Ekranda ya da sıradaki fb için güvenlidir: gerçek silme, yerine yenisi gelince yapılır.
    fn destroy_fb(&mut self, _fb: u32) {}
    /// Flip beklerken, ekran kapalıyken ya da oturum duraklatılmışken `WouldBlock` döner.
    fn present_fb(&mut self, _output: usize, _fb: u32, _fence: Option<OwnedFd>, _damage: &[Rect]) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn test_fb(&mut self, _output: usize, _fb: u32) -> bool {
        false
    }

    fn set_input_config(&mut self, cfg: &InputConfig);
    fn set_leds(&mut self, caps: bool, num: bool, scroll: bool);
    /// Mod tercihlerini çalışırken değiştirir (ayar yenileme). Desteklemeyen arka uçta etkisizdir.
    fn set_preferred_modes(&mut self, _modes: &[(String, i32, i32, i32)]) {}
}

/// logind + KMS + evdev. `preferred_modes`: (ad ya da "*", genişlik, yükseklik, mHz; 0 = en yüksek).
pub fn open_drm(
    cfg: &InputConfig,
    preferred_modes: &[(String, i32, i32, i32)],
) -> io::Result<Box<dyn Backend>> {
    Ok(Box::new(drm::DrmBackend::open(cfg, preferred_modes)?))
}

/// Başka bir compositor içinde pencere (wl_shm).
pub fn open_nested(w: i32, h: i32) -> io::Result<Box<dyn Backend>> {
    Ok(Box::new(nested::Nested::open(w, h)?))
}

/// Bellek içi çıktılar. Olay enjekte etmek için [`open_headless_with_handle`].
pub fn open_headless(outputs: &[(i32, i32)]) -> io::Result<Box<dyn Backend>> {
    Ok(Box::new(headless::Headless::new(outputs)?.0))
}

pub(crate) fn err<S: Into<String>>(msg: S) -> io::Error {
    io::Error::other(msg.into())
}

/// GPU çizimini bekler (sync_file işaretlenince okunabilir olur). Süre dolarsa hata.
pub(crate) fn wait_fence(fence: &OwnedFd, timeout_ms: i32) -> io::Result<()> {
    let ep = jw_sys::Epoll::new()?;
    ep.add(fence.as_raw_fd(), 0, true, false)?;
    let end = jw_sys::now_ns() + timeout_ms as u64 * 1_000_000;
    let mut evs = Vec::new();
    loop {
        let left = end.saturating_sub(jw_sys::now_ns()).div_ceil(1_000_000);
        ep.wait(&mut evs, left as i32)?;
        if !evs.is_empty() {
            return Ok(());
        }
        if left == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
    }
}

//! jw-wire: Wayland tel protokolü. Çerçeveleme, kodlama/çözme ve üretilmiş protokol tabloları.
//!
//! Yön bağımsızdır: sunucu istekleri `take`, olayları `send` eder; istemci tersini yapar.

mod conn;
#[rustfmt::skip]
pub mod proto;

pub use conn::{Conn, MAX_MESSAGE};

use std::fmt;
use std::os::fd::OwnedFd;

pub struct Interface {
    pub name: &'static str,
    pub version: u32,
    pub requests: &'static [Message],
    pub events: &'static [Message],
}

// Arayüzler birbirine döngüsel başvurur; türetilmiş Debug sonsuz özyinelerdi.
impl fmt::Debug for Interface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Interface({} v{})", self.name, self.version)
    }
}

/// Ad, protokoller arasında tekildir.
impl PartialEq for Interface {
    fn eq(&self, other: &Interface) -> bool {
        self.name == other.name
    }
}
impl Eq for Interface {}

#[derive(Debug)]
pub struct Message {
    pub name: &'static str,
    pub since: u32,
    pub args: &'static [ArgKind],
    pub destructor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    Int,
    Uint,
    Fixed,
    Str { nullable: bool },
    Object { nullable: bool, iface: Option<&'static Interface> },
    /// `iface: None` telde (string ad, uint sürüm, new_id) olarak taşınır.
    NewId { iface: Option<&'static Interface> },
    Array,
    Fd,
}

#[derive(Debug)]
pub enum Arg {
    Int(i32),
    Uint(u32),
    /// 24.8 sabit noktalı.
    Fixed(i32),
    Str(Option<String>),
    /// 0 = null; `take` yalnızca nullable argümanda 0 döndürür.
    Object(u32),
    NewId(u32),
    NewIdDyn { name: String, version: u32, id: u32 },
    Array(Vec<u8>),
    Fd(OwnedFd),
}

impl Arg {
    /// f64'ten `Fixed`; aralık dışı değer sınıra yapışır, NaN 0 olur.
    pub fn fixed(v: f64) -> Arg {
        Arg::Fixed((v * 256.0).round() as i32)
    }
}

/// `Arg::Fixed` içeriğini f64'e çevirir.
pub fn fixed_to_f64(v: i32) -> f64 {
    v as f64 / 256.0
}

/// Karşı tarafın bozuk verisi. Akış artık güvenilir değildir; bağlantı kapatılmalıdır.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    /// Başlıktaki boy 8'den küçük ya da 4'ün katı değil.
    BadSize(u16),
    /// `take`, tam bir mesaj yokken çağrıldı.
    Incomplete,
    /// Argümanlar mesajın boyuna sığmıyor.
    Truncated,
    /// Argümanlardan sonra fazladan veri var.
    TrailingData,
    /// String NUL ile bitmiyor ya da içinde NUL var.
    BadString,
    /// Null olamayacak string, nesne ya da new_id null geldi.
    UnexpectedNull,
    /// Mesaj fd bekliyor ama kuyrukta fd yok.
    MissingFd,
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::BadSize(n) => write!(f, "geçersiz mesaj boyu: {n}"),
            WireError::Incomplete => f.write_str("tamamlanmamış mesaj"),
            WireError::Truncated => f.write_str("argümanlar mesaja sığmıyor"),
            WireError::TrailingData => f.write_str("mesaj sonunda fazladan veri"),
            WireError::BadString => f.write_str("geçersiz string"),
            WireError::UnexpectedNull => f.write_str("null olamayan argüman null"),
            WireError::MissingFd => f.write_str("beklenen fd gelmedi"),
        }
    }
}

impl std::error::Error for WireError {}

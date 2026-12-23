//! jw-ipc: Hyprland uyumlu IPC'nin sunucudan bağımsız kısmı.
//!
//! `Ipc` soketleri yönetir, istekleri çözümler ve yanıtlar; durum ve eylemler `Host`'tan gelir.
//! Ayrıntı: `docs/ipc.md`.

mod dispatch;
mod lua;
mod pattern;
mod reply;
mod request;
mod server;
mod types;

#[cfg(test)]
mod tests;

pub use pattern::Pattern;
pub use server::{Ipc, make_signature};
pub use types::*;

/// Yanıtladığımız Hyprland IPC sürümü.
pub const HYPRLAND_COMPAT: &str = "0.57.2";

/// Sunucunun gerçeklediği arayüz.
pub trait Host {
    fn snapshot(&self) -> Snapshot;
    /// Hata metni istemciye aynen yazılır.
    fn run(&mut self, cmd: Command) -> Result<(), String>;

    /// `getoption`, ör. `general:gaps_in`. None ise sabit yanıtlara, sonra "no such option"a düşülür.
    fn option(&self, _name: &str) -> Option<OptionValue> {
        None
    }
    fn binds(&self) -> Vec<Bind> {
        Vec::new()
    }
    /// Ayar dosyasındaki uyarılar (`configerrors`).
    fn config_errors(&self) -> Vec<String> {
        Vec::new()
    }
    fn locked(&self) -> bool {
        false
    }
}

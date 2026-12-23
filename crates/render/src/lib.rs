//! jw-render: CPU ile bileştirme, bölge (region) aritmetiği, Xcursor okuyucu ve PNG yazıcı.
//! Ayrıntı: `docs/render.md`.

mod axis;
mod canvas;
pub mod cursor;
pub mod png;
mod region;
mod simd;

pub use canvas::{Canvas, Format, Image, Transform};
pub use region::{Rect, Region};

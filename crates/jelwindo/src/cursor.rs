//! İmleç: tema ya da istemci yüzeyinden tek bir görüntü üretir; donanım düzlemine verir, olmazsa sahneye ekler.

use crate::buffer::{BufKind, Buffer, shm_image};
use crate::compositor::Surface;
use crate::render::Renderer;
use crate::seat::CursorSrc;
use crate::state::*;
use crate::wm::px;
use crate::info;
use jw_backend::CursorImage;
use jw_render::{Format, Transform, cursor::Theme};

/// Fiziksel piksel, premultiplied ARGB.
pub struct CursorImg {
    pub pixels: Vec<u8>,
    pub w: i32,
    pub h: i32,
    pub hot: (i32, i32),
    pub seq: u64,
}

/// ARGB'yi `w`x`h` boyutuna getirir. `Canvas` hedef alfayı korumadığından burada ayrı yapılır.
fn resample(src: &[u8], stride: usize, sw: i32, sh: i32, alpha: bool, w: i32, h: i32) -> Option<Vec<u8>> {
    if sw <= 0 || sh <= 0 || w <= 0 || h <= 0 || src.len() < stride * (sh as usize - 1) + sw as usize * 4 {
        return None;
    }
    let px = |x: i32, y: i32| {
        let i = y as usize * stride + x as usize * 4;
        [src[i], src[i + 1], src[i + 2], if alpha { src[i + 3] } else { 255 }]
    };
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    // Kaynak dikdörtgeninin alan ortalaması; büyütmede en yakın piksele iner.
    for y in 0..h {
        let (y0, y1) = (y * sh / h, ((y + 1) * sh + h - 1) / h);
        for x in 0..w {
            let (x0, x1) = (x * sw / w, ((x + 1) * sw + w - 1) / w);
            let mut sum = [0u32; 4];
            for yy in y0..y1.max(y0 + 1) {
                for xx in x0..x1.max(x0 + 1) {
                    let p = px(xx, yy);
                    (0..4).for_each(|i| sum[i] += p[i] as u32);
                }
            }
            let n = ((y1 - y0).max(1) * (x1 - x0).max(1)) as u32;
            out.extend(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    Some(out)
}

fn from_surface(s: &Surface, b: &Buffer, scale: f64, hot: (i32, i32)) -> Option<CursorImg> {
    let (w, h) = (px(s.size.0, scale), px(s.size.1, scale));
    // Dev tamponu imleç boyuna indirmek her commit'te yüzlerce ms sürerdi.
    if w > 512 || h > 512 || b.w > 2048 || b.h > 2048 || s.transform != Transform::Normal || s.vp_src.is_some() {
        return None;
    }
    let pixels = match &b.kind {
        BufKind::Shm { pool, off, stride, fmt } if matches!(fmt, Format::Argb8888 | Format::Xrgb8888) => {
            let p = pool.borrow();
            let i = shm_image(p.as_slice(), *off, *stride, b.w, b.h, *fmt);
            resample(i.data, *stride, b.w, b.h, fmt.has_alpha(), w, h)?
        }
        BufKind::Pixel(c) => c.to_le_bytes().repeat((w * h).max(0) as usize),
        _ => return None,
    };
    let hot = (px(hot.0 - s.delta.0, scale), px(hot.1 - s.delta.1, scale));
    Some(CursorImg { pixels, w, h, hot, seq: 0 })
}

impl Renderer {
    fn themed(&mut self, name: &str, theme: &str, size: u32, ms: u64) -> (Option<CursorImg>, Option<u32>) {
        let t = self.themes.entry(size).or_insert_with(|| Theme::load(theme, size));
        let Some(f) = t.get(name) else { return (None, None) };
        let (f, next) = f.frame_at(ms);
        let img = CursorImg { pixels: f.pixels.clone(), w: f.w, h: f.h, hot: (f.hot_x, f.hot_y), seq: 0 };
        (Some(img), next)
    }
}

impl Server {
    /// İmleç görüntüsü değiştiyse yeniden üretir ve arka uca verir.
    pub fn update_cursor(&mut self) {
        if !std::mem::take(&mut self.ptr.image_dirty) {
            return;
        }
        self.disarm(Tm::Cursor);
        let Some((oid, scale)) = self.output_at(self.ptr.x, self.ptr.y).map(|o| (o.id, o.scale)) else { return };
        let src = self.cursor_shape();
        if self.r.cursor_src.as_ref() != Some(&src) {
            self.r.cursor_src = Some(src.clone());
            self.ptr.anim_start = jw_sys::now_ns();
        }
        self.r.cursor_scale = scale;
        let mut surface = None;
        let img = match src {
            CursorSrc::Hidden => None,
            CursorSrc::Surface(sid) => {
                surface = Some(sid);
                let s = self.surfs.get(&sid);
                match s.and_then(|s| Some((s, self.bufs.get(&s.buf?)?))) {
                    // GPU tamponlu imleç çözülemez; ok, hiç imleç olmamasından iyidir.
                    Some((s, b)) => match from_surface(s, b, scale, self.ptr.hot) {
                        Some(i) => Some(i),
                        None => self.shape_image("default", scale),
                    },
                    None => None,
                }
            }
            CursorSrc::Shape(n) => self.shape_image(n, scale),
        };
        self.r.cursor_seq += 1;
        let seq = self.r.cursor_seq;
        self.r.cursor = img.map(|i| CursorImg { seq, ..i });
        let c = self.r.cursor.as_ref().map(|c| CursorImage {
            pixels: &c.pixels,
            stride: c.w as usize * 4,
            w: c.w,
            h: c.h,
            hot_x: c.hot.0,
            hot_y: c.hot.1,
        });
        self.backend.set_cursor(c);
        let hw = self.backend.has_hw_cursor();
        if hw != self.ptr.hw {
            self.ptr.hw = hw;
            info!("imleç: {}", if hw { "donanım" } else { "yazılım" });
            self.schedule_all();
        }
        self.pointer_moved();
        if let Some(sid) = surface {
            self.set_tree_output(sid, Some(oid));
            self.arm_vblank(oid);
        }
    }

    fn shape_image(&mut self, name: &str, scale: f64) -> Option<CursorImg> {
        let size = ((self.cfg.cursor.size as f64 * scale).round() as u32).clamp(8, 512);
        let ms = jw_sys::now_ns().saturating_sub(self.ptr.anim_start) / 1_000_000;
        let theme = self.cfg.cursor.theme.clone();
        let (img, next) = self.r.themed(name, &theme, size, ms);
        if let Some(n) = next {
            self.arm(Tm::Cursor, n.max(10) as u64);
        }
        img
    }

    /// Canlandırmalı imlecin sonraki karesi.
    pub fn cursor_tick(&mut self) {
        // Ekran kapalıyken boşuna uyanma; açılınca `damage_all` yeniden başlatır.
        if self.dpms && self.active_session {
            self.ptr.image_dirty = true;
        }
    }

    /// İmlecin konumu değişti.
    pub fn pointer_moved(&mut self) {
        let Some(o) = self.output_at(self.ptr.x, self.ptr.y) else { return };
        let (id, idx, scale) = (o.id, o.idx, o.scale);
        let x = ((self.ptr.x - o.x as f64) * scale).floor() as i32;
        let y = ((self.ptr.y - o.y as f64) * scale).floor() as i32;
        if scale != self.r.cursor_scale {
            self.ptr.image_dirty = true;
        }
        let old = std::mem::replace(&mut self.r.cursor_out, id);
        if self.ptr.hw {
            self.backend.move_cursor(idx, x, y);
        }
        if !self.ptr.hw || self.drag_active() {
            self.schedule(id);
            if old != id {
                self.schedule(old);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_keeps_alpha_and_size() {
        let src = [10u8, 20, 30, 40].repeat(4);
        assert_eq!(resample(&src, 8, 2, 2, true, 2, 2).unwrap(), src);
        assert_eq!(resample(&src, 8, 2, 2, true, 3, 1).unwrap(), [10u8, 20, 30, 40].repeat(3));
        assert_eq!(resample(&src, 8, 2, 2, false, 1, 1).unwrap(), [10, 20, 30, 255]);
        assert!(resample(&src, 8, 2, 3, true, 1, 1).is_none());
    }
}

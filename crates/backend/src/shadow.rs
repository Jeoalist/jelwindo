//! Önbellekli gölge tampon ve hasar kopyalama.

use crate::Rect;

/// Tampon sınırına kırpılmış, boş olmayan dikdörtgenler. Çok sayıda parça tek sınır kutusuna iner.
pub fn clip(damage: &[Rect], w: i32, h: i32) -> Vec<Rect> {
    let mut v: Vec<Rect> = damage
        .iter()
        .filter_map(|r| {
            let (x0, y0) = (r.x.clamp(0, w), r.y.clamp(0, h));
            let (x1, y1) = (r.x.saturating_add(r.w).clamp(0, w), r.y.saturating_add(r.h).clamp(0, h));
            (x1 > x0 && y1 > y0).then_some(Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
        })
        .collect();
    simplify(&mut v);
    v
}

const MAX_RECTS: usize = 24;

pub fn simplify(v: &mut Vec<Rect>) {
    if v.len() > MAX_RECTS {
        let x0 = v.iter().map(|r| r.x).min().unwrap_or(0);
        let y0 = v.iter().map(|r| r.y).min().unwrap_or(0);
        let x1 = v.iter().map(|r| r.x + r.w).max().unwrap_or(0);
        let y1 = v.iter().map(|r| r.y + r.h).max().unwrap_or(0);
        *v = vec![Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }];
    }
}

/// `rects` önceden `clip`'ten geçmiş olmalıdır. Hedef yalnızca yazılır (write-combined olabilir).
pub fn copy(src: &[u8], src_stride: usize, dst: &mut [u8], dst_stride: usize, rects: &[Rect]) {
    for r in rects {
        let (x, n) = (r.x as usize * 4, r.w as usize * 4);
        for y in r.y as usize..(r.y + r.h) as usize {
            let (s, d) = (y * src_stride + x, y * dst_stride + x);
            dst[d..d + n].copy_from_slice(&src[s..s + n]);
        }
    }
}

pub struct Shadow {
    pub pixels: Vec<u8>,
    pub stride: usize,
    /// Son gösterilen karenin içeriğini taşıyor mu.
    pub valid: bool,
}

impl Shadow {
    pub fn new(w: i32, h: i32) -> Shadow {
        let stride = w as usize * 4;
        Shadow { pixels: vec![0; stride * h as usize], stride, valid: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clip_and_copy() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        assert_eq!(clip(&[r(-5, -5, 7, 7), r(9, 0, 5, 5), r(20, 20, 5, 5), r(1, 1, -3, 2)], 10, 4), [r(0, 0, 2, 2), r(9, 0, 1, 4)]);
        assert_eq!(clip(&[r(i32::MAX, 0, i32::MAX, 1)], 10, 10), []);
        assert_eq!(clip(&[r(2, 2, 1, 1); 100], 10, 10), [r(2, 2, 1, 1)]);
        let src: Vec<u8> = (0..4 * 4 * 3).collect();
        let mut dst = vec![0u8; 20 * 3];
        copy(&src, 16, &mut dst, 20, &[r(1, 1, 2, 1)]);
        assert_eq!(dst[24..32], src[20..28]);
        assert_eq!(dst.iter().filter(|&&b| b != 0).count(), 8);
    }
}

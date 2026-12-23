//! wlr-screencopy: ekran görüntüsü (grim) ve kayıt araçları.
//!
//! İstek yalnızca kaydedilir; okuma `run_copies` içinde, döngü sonunda yapılır. Böylece bekleyen yerleşim
//! ve kare önce biter, görüntü yarım kalmış bir düzeni göstermez.

use crate::buffer::BufKind;
use crate::debug;
use crate::state::*;
use crate::wm::px_rect;
use jw_render::Format;
use jw_wire::{Arg, proto};

/// `wl_shm.format.xrgb8888`
const XRGB8888: u32 = 1;
/// Hasar listesi bundan uzunsa sınır dikdörtgenine iner.
const MAX_DAMAGE: usize = 16;

pub struct Copy {
    /// 0: çerçeve değil, istemcinin bu çıktıda son kopyasından beri biriken hasarı (`dmg`).
    pub id: u32,
    client: Cid,
    obj: u32,
    out: u32,
    /// Çıktıya göre fiziksel piksel.
    rect: Rect,
    cursor: bool,
    /// `copy` istendi; hedef tampon.
    buf: Option<Bid>,
    with_damage: bool,
    used: bool,
    dmg: Region,
}

/// Mantıksal, çıktıya göre bölgenin fiziksel karşılığı. Pencerelerle aynı yuvarlama: kenarlar tutar.
fn capture_rect(r: Rect, scale: f64, w: i32, h: i32) -> Rect {
    // Taşan değerler yuvarlamadan önce kırpılır.
    let lim = |v: i32| v.clamp(-(1 << 20), 1 << 20);
    let (x0, y0) = (lim(r.x), lim(r.y));
    let (x1, y1) = (lim(r.x.saturating_add(r.w.max(0))), lim(r.y.saturating_add(r.h.max(0))));
    px_rect(Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0)), scale).intersect(&Rect::new(0, 0, w, h))
}

/// BGRX satırlarını hedefe yazar ve alfayı doldurur (tuvalin X baytı tanımsızdır). Sığmazsa `false`.
fn write_rows(dst: &mut [u8], off: usize, stride: usize, src: &[u8], w: usize, h: usize) -> bool {
    let row = w * 4;
    if row == 0 || h == 0 || stride < row || src.len() < row * h {
        return false;
    }
    match (h - 1).checked_mul(stride).and_then(|n| n.checked_add(off)?.checked_add(row)) {
        Some(end) if end <= dst.len() => {}
        _ => return false,
    }
    for (y, line) in src.chunks_exact(row).take(h).enumerate() {
        let at = off + y * stride;
        for (d, s) in dst[at..at + row].chunks_exact_mut(4).zip(line.chunks_exact(4)) {
            d.copy_from_slice(&[s[0], s[1], s[2], 255]);
        }
    }
    true
}

impl Server {
    pub fn screencopy_req(&mut self, c: Cid, op: u16, ver: u32, a: &mut Args) {
        use proto::zwlr_screencopy_frame_v1::ev;
        use proto::zwlr_screencopy_manager_v1::req;
        if op != req::CAPTURE_OUTPUT && op != req::CAPTURE_OUTPUT_REGION {
            return;
        }
        let (n, cursor, o) = (a.uint(), a.int() != 0, a.uint());
        let part = (op == req::CAPTURE_OUTPUT_REGION).then(|| Rect::new(a.int(), a.int(), a.int(), a.int()));
        let out = match self.obj(c, o).map(|o| &o.data) {
            Some(Obj::Output(i)) => *i,
            _ => 0,
        };
        let id = self.new_id();
        self.new_obj(c, n, &proto::zwlr_screencopy_frame_v1::INTERFACE, ver, Obj::Screencopy(id));
        let rect = self.out(out).map_or(Rect::default(), |o| match part {
            Some(r) => capture_rect(r, o.scale, o.w, o.h),
            None => Rect::new(0, 0, o.w, o.h),
        });
        if rect.is_empty() {
            return self.ev(c, n, ev::FAILED, &[]);
        }
        self.copies.push(Copy {
            id,
            client: c,
            obj: n,
            out,
            rect,
            cursor,
            buf: None,
            with_damage: false,
            used: false,
            dmg: Region::default(),
        });
        let (w, h) = (rect.w as u32, rect.h as u32);
        self.ev(c, n, ev::BUFFER, &[Arg::Uint(XRGB8888), Arg::Uint(w), Arg::Uint(h), Arg::Uint(w * 4)]);
        self.ev(c, n, ev::BUFFER_DONE, &[]);
    }

    pub fn screencopy_frame_req(&mut self, c: Cid, id: u32, op: u16, fid: u32, a: &mut Args) {
        use proto::zwlr_screencopy_frame_v1::{error, req};
        if op != req::COPY && op != req::COPY_WITH_DAMAGE {
            return;
        }
        let b = a.uint();
        // Başarısız çerçeve listede yoktur; `failed` zaten gönderildi.
        let Some(f) = self.copies.iter().find(|x| x.id == fid) else { return };
        if f.used {
            return self.perr(c, id, error::ALREADY_USED, "çerçeve zaten kullanıldı");
        }
        let (w, h) = (f.rect.w, f.rect.h);
        let bid = match self.obj(c, b).map(|o| &o.data) {
            Some(Obj::Buffer(b)) => *b,
            _ => 0,
        };
        let ok = self.bufs.get(&bid).is_some_and(|b| {
            (b.w, b.h) == (w, h)
                && matches!(b.kind, BufKind::Shm { stride, fmt: Format::Xrgb8888 | Format::Argb8888, .. } if stride >= w as usize * 4)
        });
        if !ok {
            return self.perr(c, id, error::INVALID_BUFFER, &format!("{w}x{h} xrgb8888 wl_shm tamponu gerekli"));
        }
        if let Some(f) = self.copies.iter_mut().find(|x| x.id == fid) {
            f.used = true;
            f.buf = Some(bid);
            f.with_damage = op == req::COPY_WITH_DAMAGE;
        }
    }

    /// Bir çıktıya yeni kare çizildi. `damage`: çıktıya göre fiziksel piksel.
    pub fn screencopy_damaged(&mut self, out: u32, damage: &Region) {
        for t in self.copies.iter_mut().filter(|t| t.id == 0 && t.out == out) {
            t.dmg.add_region(damage);
            t.dmg.simplify(MAX_DAMAGE);
        }
    }

    /// Bekleyen kopyaları yapar. Döngü sonunda, çizimden sonra çağrılır; iş yoksa bedavadır.
    pub fn run_copies(&mut self) {
        if self.copies.is_empty() {
            return;
        }
        let (clients, outs) = (&self.clients, &self.outs);
        self.copies.retain(|t| t.id != 0 || (clients.contains_key(&t.client) && outs.iter().any(|o| o.id == t.out)));
        for id in self.copies.iter().filter(|f| f.id != 0).map(|f| f.id).collect::<Vec<_>>() {
            self.run_copy(id);
        }
    }

    fn run_copy(&mut self, id: u32) {
        use proto::zwlr_screencopy_frame_v1::ev;
        let Some(i) = self.copies.iter().position(|f| f.id == id) else { return };
        let f = &self.copies[i];
        let (c, obj, out, rect, cursor) = (f.client, f.obj, f.out, f.rect, f.cursor);
        let (buf, with_damage) = (f.buf, f.with_damage);
        // Çıktı gitti ya da boyutu değişti: istemci yeniden istemeli.
        if !self.out(out).is_some_and(|o| Rect::new(0, 0, o.w, o.h).contains_rect(&rect)) {
            self.copies.remove(i);
            return self.ev(c, obj, ev::FAILED, &[]);
        }
        let Some(buf) = buf else { return };
        let track = self.copies.iter().position(|t| t.id == 0 && t.client == c && t.out == out);
        let mut dmg = match track {
            Some(t) => self.copies[t].dmg.clone(),
            None => Region::from_rects(&[rect]),
        };
        dmg.intersect(rect);
        if with_damage && dmg.is_empty() {
            return;
        }
        self.copies.remove(i);
        if !self.copy_into(buf, out, rect, cursor) {
            debug!("ekran kopyası başarısız (istemci {c})");
            return self.ev(c, obj, ev::FAILED, &[]);
        }
        // Yalnızca alınan bölgenin hasarı kapanır; istemci başka bölgeyi ayrıca izliyor olabilir.
        match self.copies.iter_mut().find(|t| t.id == 0 && t.client == c && t.out == out) {
            Some(t) => t.dmg.subtract(rect),
            None if with_damage => {
                let o = self.out(out).map_or(rect, |o| Rect::new(0, 0, o.w, o.h));
                let mut rest = Region::from_rects(&[o]);
                rest.subtract(rect);
                self.copies.push(Copy {
                    id: 0,
                    client: c,
                    obj: 0,
                    out,
                    rect: o,
                    cursor: false,
                    buf: None,
                    with_damage: false,
                    used: false,
                    dmg: rest,
                });
            }
            None => {}
        }
        // Satırlar üstten alta: `Y_INVERT` yok.
        self.ev(c, obj, ev::FLAGS, &[Arg::Uint(0)]);
        if with_damage {
            for r in dmg.rects() {
                let v = [r.x - rect.x, r.y - rect.y, r.w, r.h].map(|v| Arg::Uint(v as u32));
                self.ev(c, obj, ev::DAMAGE, &v);
            }
        }
        let now = jw_sys::now_ns();
        let s = now / 1_000_000_000;
        let t = [(s >> 32) as u32, s as u32, (now % 1_000_000_000) as u32].map(Arg::Uint);
        self.ev(c, obj, ev::READY, &t);
    }

    fn copy_into(&mut self, buf: Bid, out: u32, rect: Rect, cursor: bool) -> bool {
        // İstemci tamponu bu arada yok etmiş olabilir.
        if !self.bufs.contains_key(&buf) {
            return false;
        }
        let Some(px) = self.read_output(out, rect, cursor) else { return false };
        let Some(b) = self.bufs.get(&buf) else { return false };
        let BufKind::Shm { pool, off, stride, .. } = &b.kind else { return false };
        let mut pool = pool.borrow_mut();
        // Salt okunur havuz: yazılamaz.
        let Some(dst) = pool.as_mut_slice() else { return false };
        write_rows(dst, *off, *stride, &px, rect.w as usize, rect.h as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_round_like_windows_and_stay_inside() {
        assert_eq!(capture_rect(Rect::new(0, 0, 1280, 800), 1.5, 1920, 1200), Rect::new(0, 0, 1920, 1200));
        let (a, b) = (Rect::new(0, 0, 333, 10), Rect::new(333, 0, 333, 10));
        let (a, b) = (capture_rect(a, 1.5, 1920, 1200), capture_rect(b, 1.5, 1920, 1200));
        assert_eq!(a.x + a.w, b.x);
        assert_eq!(capture_rect(Rect::new(1270, 790, 50, 50), 1.5, 1920, 1200), Rect::new(1905, 1185, 15, 15));
        for r in [Rect::new(5000, 0, 10, 10), Rect::new(0, 0, -5, 10), Rect::new(i32::MAX, i32::MIN, i32::MAX, i32::MAX)] {
            assert!(capture_rect(r, 1.5, 1920, 1200).is_empty(), "{r:?}");
        }
    }

    #[test]
    fn rows_are_opaque_and_bounded() {
        let src = [1, 2, 3, 0, 4, 5, 6, 9, 7, 8, 9, 0, 10, 11, 12, 0];
        let mut dst = vec![0xee; 4 + 12 * 2];
        assert!(write_rows(&mut dst, 4, 12, &src, 2, 2));
        assert_eq!(dst[4..12], [1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(dst[12..16], [0xee; 4], "satır dolgusuna dokunulmaz");
        assert_eq!(dst[16..24], [7, 8, 9, 255, 10, 11, 12, 255]);
        assert!(!write_rows(&mut dst, 20, 12, &src, 2, 2));
        assert!(!write_rows(&mut dst, 0, 4, &src, 2, 2));
        assert!(!write_rows(&mut dst, usize::MAX, 12, &src, 2, 2));
        assert!(!write_rows(&mut dst, 0, 12, &src[..8], 2, 2));
    }
}

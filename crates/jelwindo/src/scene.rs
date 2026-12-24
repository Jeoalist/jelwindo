//! Sahne: bir çıktıda ne, hangi sırayla, hangi pikselde. Çizim de fare isabeti de aynı listeden türetilir;
//! böylece görünen ile tıklanan hiç ayrışmaz.

use crate::buffer::{BufKind, Buffer};
use crate::compositor::{Surface, scale_out};
use crate::state::*;
use crate::wm::{px, px_rect};
use jw_render::Transform;

/// Kareler arasında aynı öğeyi tanıyan anahtar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Black(u32),
    Border(Wid),
    Surf(Sid),
    Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Fill(u32),
    Border { width: i32, color: u32 },
    Surf { src: (f64, f64, f64, f64), tr: Transform, alpha: f32 },
    Cursor,
}

/// Çizilecek öğe. Tüm dikdörtgenler çıktıya göre fiziksel pikseldir.
#[derive(Clone, Debug)]
pub struct Elem {
    pub key: Key,
    pub what: What,
    pub dst: Rect,
    pub clip: Rect,
    pub opaque: Region,
    pub seq: u64,
}

/// Kök yüzey ağacının ya da süslemenin sahnedeki yeri.
struct Place {
    root: Option<Sid>,
    key: Key,
    what: What,
    /// Pencere geometrisi köşesinin pikseli; `root` yoksa dikdörtgenin kendisi.
    at: Rect,
    clip: Rect,
    /// Kök yüzeyin köşesinin geometri köşesine göre mantıksal konumu.
    shift: (i32, i32),
    alpha: f32,
}

/// İçe yuvarlar: opak denmeyen pikseli opak saymak arkasındaki pencereyi delerdi.
fn scale_in(r: &Rect, kx: f64, ky: f64) -> Rect {
    let e = 1e-6;
    let (x0, y0) = ((r.x as f64 * kx - e).ceil(), (r.y as f64 * ky - e).ceil());
    let (x1, y1) = (((r.x as f64 + r.w as f64) * kx + e).floor(), ((r.y as f64 + r.h as f64) * ky + e).floor());
    Rect::new(x0 as i32, y0 as i32, (x1 - x0).max(0.0) as i32, (y1 - y0).max(0.0) as i32)
}

/// Yüzey koordinatındaki hasarın çıktıdaki karşılığı. Ölçekli çizimde süzgeç komşu piksele taşar.
fn to_screen(r: &Rect, s: &Surface, dst: &Rect) -> Rect {
    let (kx, ky) = (dst.w as f64 / s.size.0.max(1) as f64, dst.h as f64 / s.size.1.max(1) as f64);
    let q = scale_out(r, kx, ky);
    Rect::new(q.x + dst.x - 1, q.y + dst.y - 1, q.w + 2, q.h + 2)
}

fn surf_elem(sid: Sid, s: &Surface, b: &Buffer, dst: Rect, clip: Rect, alpha: f32) -> Elem {
    let mut opaque = Region::new();
    if alpha >= 1.0 && dst.w > 0 && dst.h > 0 && s.size.0 > 0 && s.size.1 > 0 {
        if b.has_alpha() {
            let (kx, ky) = (dst.w as f64 / s.size.0 as f64, dst.h as f64 / s.size.1 as f64);
            for r in s.opaque.rects().iter().take(64) {
                let r = r.intersect(&Rect::new(0, 0, s.size.0, s.size.1));
                opaque.add(scale_in(&r, kx, ky).translate(dst.x, dst.y));
            }
        } else {
            opaque.add(dst);
        }
        opaque.intersect(clip);
    }
    let what = match b.kind {
        BufKind::Pixel(c) => What::Fill(fade(c, alpha)),
        _ => What::Surf { src: s.source(b.w, b.h), tr: s.transform, alpha },
    };
    Elem { key: Key::Surf(sid), what, dst, clip, opaque, seq: s.seq }
}

fn fade(c: u32, a: f32) -> u32 {
    let m = |s: u32| (((c >> s & 255) as f32 * a.clamp(0.0, 1.0)).round() as u32) << s;
    m(24) | m(16) | m(8) | m(0)
}

/// Önceki kareyle karşılaştırıp hasarı bulur. `surf`, yüzeyin içerik hasarını verir (`None` = tümü).
pub fn diff(prev: &[Elem], next: &[Elem], surf: impl Fn(&Elem, u64) -> Option<Region>) -> Region {
    let mut d = Region::new();
    let vis = |e: &Elem| e.dst.intersect(&e.clip);
    for p in prev.iter().filter(|p| !next.iter().any(|n| n.key == p.key)) {
        d.add(vis(p));
    }
    for n in next {
        let Some(p) = prev.iter().find(|p| p.key == n.key) else {
            d.add(vis(n));
            continue;
        };
        if (p.what, p.dst, p.clip) != (n.what, n.dst, n.clip) {
            d.add(vis(p));
            d.add(vis(n));
        } else if p.seq != n.seq {
            match surf(n, p.seq) {
                Some(mut r) => {
                    r.intersect(vis(n));
                    d.add_region(&r);
                }
                None => d.add(vis(n)),
            }
        }
    }
    // Sırası değişen ortak öğeler: üst üste geldikleri yer farklı görünür.
    let a = prev.iter().filter(|p| next.iter().any(|n| n.key == p.key));
    let b = next.iter().filter(|n| prev.iter().any(|p| p.key == n.key));
    for (x, y) in a.zip(b).filter(|(x, y)| x.key != y.key) {
        d.add(vis(x));
        d.add(vis(y));
    }
    d
}

impl Server {
    /// Ağacı çizim sırasıyla düzleştirir: (yüzey, köke göre mantıksal konum).
    fn flatten(&self, sid: Sid, x: i32, y: i32, depth: u32, out: &mut Vec<(Sid, i32, i32)>) {
        let Some(s) = self.surfs.get(&sid) else { return };
        // Üst yüzeyi görünmeyen alt yüzey de görünmez.
        if s.buf.is_none() || depth > 32 || out.len() > 4096 {
            return;
        }
        for k in &s.children {
            if *k == sid {
                out.push((sid, x, y));
            } else if let Some(p) = self.surfs.get(k).and_then(|k| k.sub.as_ref()).map(|s| s.pos) {
                self.flatten(*k, x.saturating_add(p.0), y.saturating_add(p.1), depth + 1, out);
            }
        }
    }

    /// Alttan üste yerleşim.
    fn places(&self, o: &Output) -> Vec<Place> {
        let full = Rect::new(0, 0, o.w, o.h);
        let mut v = Vec::new();
        let black = |n: u32| Place {
            root: None,
            key: Key::Black(n),
            what: What::Fill(0xff00_0000),
            at: full,
            clip: full,
            shift: (0, 0),
            alpha: 1.0,
        };
        let tree = |sid: Sid, x: i32, y: i32, clip: Rect, shift: (i32, i32), alpha: f32| Place {
            root: Some(sid),
            key: Key::Surf(sid),
            what: What::Cursor,
            at: Rect::new(x, y, 0, 0),
            clip,
            shift,
            alpha,
        };
        // GÜVENLİK: kilitliyken başka hiçbir yüzey listeye giremez.
        if let Some(l) = &self.lock {
            v.push(black(0));
            v.extend(l.surfs.iter().filter(|s| s.mapped && s.out == o.id).map(|s| tree(s.surf, 0, 0, full, (0, 0), 1.0)));
            return v;
        }
        let layers = |v: &mut Vec<Place>, n: u32| {
            for l in self.layers.values().filter(|l| l.mapped && l.out == o.id && l.cur.layer == n) {
                v.push(tree(l.surf, px(l.rect.x - o.x, o.scale), px(l.rect.y - o.y, o.scale), full, (0, 0), 1.0));
            }
        };
        layers(&mut v, 0);
        layers(&mut v, 1);
        let mut covered = false;
        let mut roots = Vec::new();
        for (n, ws) in [Some(o.ws), o.special].into_iter().enumerate().filter_map(|(n, w)| Some((n, w?))) {
            let mut list: Vec<&Win> = self.wins.values().filter(|w| w.ws == ws && self.win_visible(w)).collect();
            list.sort_by_key(|w| w.stack_key());
            for w in list {
                let b = self.win_box(w, o);
                // Kısmen dışarıda kalan sütun yandaki dikey çubuğun altına girmesin.
                let full = if self.scrolls(w) { px_rect(o.usable.translate(-o.x, -o.y), o.scale).intersect(&full) } else { full };
                if w.fs == 2 {
                    covered = true;
                    v.push(black(1 + n as u32));
                }
                if b.border > 0 {
                    let c = b.content;
                    let col = &self.cfg.colors;
                    let color = if self.active == Some(w.id) { col.active_border } else { col.inactive_border };
                    v.push(Place {
                        root: None,
                        key: Key::Border(w.id),
                        what: What::Border { width: b.border, color: color.premultiplied() },
                        at: Rect::new(c.x - b.border, c.y - b.border, c.w + 2 * b.border, c.h + 2 * b.border),
                        clip: full,
                        shift: (0, 0),
                        alpha: 1.0,
                    });
                }
                let g = self.geometry(w.surf);
                let clip = b.content.intersect(&full);
                v.push(tree(w.surf, b.content.x, b.content.y, clip, (-g.x, -g.y), w.opacity));
                roots.push(w.surf);
            }
        }
        let popups = |v: &mut Vec<Place>, ok: &dyn Fn(Sid) -> bool| {
            for (i, p) in self.popups.iter().filter(|(_, p)| p.mapped) {
                if self.popup_root(*i).is_some_and(ok)
                    && let Some((x, y)) = self.surface_origin(p.surf)
                {
                    let g = self.geometry(p.surf);
                    v.push(tree(p.surf, px(x - o.x, o.scale), px(y - o.y, o.scale), full, (-g.x, -g.y), 1.0));
                }
            }
        };
        popups(&mut v, &|r| roots.contains(&r));
        if !covered {
            layers(&mut v, 2);
        }
        layers(&mut v, 3);
        popups(&mut v, &|r| {
            matches!(self.surfs.get(&r).map(|s| s.role), Some(Role::Layer(l))
                if self.layers.get(&l).is_some_and(|l| l.mapped && l.out == o.id && !(covered && l.cur.layer == 2)))
        });
        v
    }

    fn surf_dst(&self, p: &Place, s: &Surface, x: i32, y: i32, scale: f64) -> Rect {
        let mut size = (px(s.size.0, scale), px(s.size.1, scale));
        // X11 menüsünün piksel boyu mantıksala tam bölünmeyebilir; 1 piksel germek bütün yazıyı bulandırırdı.
        if matches!(s.role, Role::Popup(_))
            && self.is_x11(s.client)
            && let Some(b) = s.buf.and_then(|b| self.bufs.get(&b))
            && (b.w - size.0).abs() <= 1
            && (b.h - size.1).abs() <= 1
        {
            size = (b.w, b.h);
        }
        Rect::new(
            p.at.x + px(x.saturating_add(p.shift.0), scale),
            p.at.y + px(y.saturating_add(p.shift.1), scale),
            size.0,
            size.1,
        )
    }

    /// Çıktının tüm öğeleri, alttan üste. `cursor`: yazılım imleci eklensin mi.
    pub fn scene(&self, o: &Output, cursor: bool) -> Vec<Elem> {
        let full = Rect::new(0, 0, o.w, o.h);
        let mut v = Vec::new();
        let mut places = self.places(o);
        let at = (((self.ptr.x - o.x as f64) * o.scale).floor() as i32, ((self.ptr.y - o.y as f64) * o.scale).floor() as i32);
        if self.lock.is_none()
            && let Some((sid, d)) = self.drag_icon()
        {
            places.push(Place {
                root: Some(sid),
                key: Key::Surf(sid),
                what: What::Cursor,
                at: Rect::new(at.0, at.1, 0, 0),
                clip: full,
                shift: d,
                alpha: 1.0,
            });
        }
        let mut flat = Vec::new();
        for p in &places {
            let Some(root) = p.root else {
                let mut opaque = Region::new();
                match p.what {
                    What::Fill(c) if c >> 24 == 255 => opaque.add(p.at),
                    What::Border { width, color } if color >> 24 == 255 => {
                        opaque.add(p.at);
                        opaque.subtract(Rect::new(p.at.x + width, p.at.y + width, p.at.w - 2 * width, p.at.h - 2 * width));
                    }
                    _ => {}
                }
                opaque.intersect(p.clip);
                v.push(Elem { key: p.key, what: p.what, dst: p.at, clip: p.clip, opaque, seq: 0 });
                continue;
            };
            flat.clear();
            self.flatten(root, 0, 0, 0, &mut flat);
            for (sid, x, y) in &flat {
                let Some(s) = self.surfs.get(sid) else { continue };
                let Some(b) = s.buf.and_then(|b| self.bufs.get(&b)) else { continue };
                let dst = self.surf_dst(p, s, *x, *y, o.scale);
                if !dst.intersect(&p.clip).is_empty() {
                    v.push(surf_elem(*sid, s, b, dst, p.clip, p.alpha));
                }
            }
        }
        if cursor && let Some(c) = &self.r.cursor {
            let dst = Rect::new(at.0 - c.hot.0, at.1 - c.hot.1, c.w, c.h);
            if !dst.intersect(&full).is_empty() {
                v.push(Elem { key: Key::Cursor, what: What::Cursor, dst, clip: full, opaque: Region::new(), seq: c.seq });
            }
        }
        v
    }

    /// `diff` için: yüzeyin `since`'ten beri değişen yeri, çıktı pikselinde.
    pub fn elem_damage(&self, e: &Elem, since: u64) -> Option<Region> {
        let Key::Surf(sid) = e.key else { return None };
        let s = self.surfs.get(&sid)?;
        let r: Vec<Rect> = s.damage_since(since)?.rects().iter().map(|r| to_screen(r, s, &e.dst)).collect();
        Some(Region::from_rects(&r))
    }

    /// Küresel mantıksal noktanın altındaki, girdi kabul eden en üst yüzey ve yerel koordinat.
    pub fn hit(&self, x: f64, y: f64) -> Option<(Sid, f64, f64)> {
        let o = self.output_at(x, y)?;
        let (fx, fy) = ((x - o.x as f64) * o.scale, (y - o.y as f64) * o.scale);
        let mut flat = Vec::new();
        for p in self.places(o).iter().rev() {
            let Some(root) = p.root else { continue };
            if !p.clip.contains(fx.floor() as i32, fy.floor() as i32) {
                continue;
            }
            flat.clear();
            self.flatten(root, 0, 0, 0, &mut flat);
            for (sid, sx, sy) in flat.iter().rev() {
                let Some(s) = self.surfs.get(sid) else { continue };
                let d = self.surf_dst(p, s, *sx, *sy, o.scale);
                let (lx, ly) = ((fx - d.x as f64) / o.scale, (fy - d.y as f64) / o.scale);
                if self.accepts_input(*sid, lx, ly) {
                    return Some((*sid, lx, ly));
                }
            }
        }
        None
    }

    /// Yüzeyin köşesinin küresel mantıksal konumu; sahnede değilse `None`.
    pub fn surface_pos(&self, sid: Sid) -> Option<(f64, f64)> {
        let root = self.root(sid);
        let mut flat = Vec::new();
        for o in &self.outs {
            for p in self.places(o).iter().filter(|p| p.root == Some(root)) {
                flat.clear();
                self.flatten(root, 0, 0, 0, &mut flat);
                let Some((_, x, y)) = flat.iter().find(|f| f.0 == sid) else { continue };
                let d = self.surf_dst(p, self.surfs.get(&sid)?, *x, *y, o.scale);
                return Some((o.x as f64 + d.x as f64 / o.scale, o.y as f64 + d.y as f64 / o.scale));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(key: Key, x: i32, seq: u64) -> Elem {
        let r = Rect::new(x, 0, 10, 10);
        Elem { key, what: What::Fill(1), dst: r, clip: Rect::new(0, 0, 100, 10), opaque: Region::new(), seq }
    }
    fn area(r: &Region) -> i32 {
        r.rects().iter().map(|r| r.w * r.h).sum()
    }

    #[test]
    fn diff_finds_only_what_changed() {
        let (a, b, c) = (Key::Surf(1), Key::Surf(2), Key::Cursor);
        let old = [e(a, 0, 1), e(b, 20, 1)];
        let one = |_: &Elem, _: u64| Some(Region::from_rects(&[Rect::new(0, 0, 3, 3)]));
        assert!(diff(&old, &old, one).is_empty());
        assert_eq!(diff(&old, &[e(a, 0, 2), e(b, 20, 1)], one).rects(), [Rect::new(0, 0, 3, 3)]);
        assert_eq!(area(&diff(&old, &[e(a, 0, 2), e(b, 20, 1)], |_, _| None)), 100);
        assert_eq!(area(&diff(&old, &[e(a, 5, 1), e(b, 20, 1)], one)), 150, "eski ve yeni yer");
        assert_eq!(area(&diff(&old, &[e(a, 0, 1)], one)), 100, "kaldırılan");
        assert_eq!(area(&diff(&old, &[e(a, 0, 1), e(b, 20, 1), e(c, 50, 0)], one)), 100, "eklenen");
        assert_eq!(area(&diff(&old, &[e(b, 20, 1), e(a, 0, 1)], one)), 200, "sıra");
    }

    #[test]
    fn opaque_rounds_inward_but_keeps_full_size() {
        assert_eq!(scale_in(&Rect::new(0, 0, 333, 1), 500.0 / 333.0, 1.5), Rect::new(0, 0, 500, 1));
        assert_eq!(scale_in(&Rect::new(1, 1, 1, 1), 1.5, 1.5), Rect::new(2, 2, 1, 1));
        assert_eq!(fade(0xff80_4020, 0.5), 0x8040_2010);
    }
}

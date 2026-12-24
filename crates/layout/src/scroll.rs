//! Kaydırmalı şerit: her pencere tam boy bir sütundur; şerit alandan geniş olabilir ve yatay kayar.
//!
//! Öteki düzenlerin tersine dikdörtgenler alanın dışına taşabilir ve alan boş kalabilir.

use std::cell::Cell;

use crate::{Dir, Gaps, Layout, Rect};

/// Sütunun alana oranı için sınırlar.
const WIDTHS: (f64, f64) = (0.05, 1.0);

#[derive(Clone, Copy, Debug)]
struct Col {
    win: u64,
    /// `None`: varsayılan genişlik.
    width: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Scroll {
    cols: Vec<Col>,
    default: f64,
    /// Tümü görünür tutulan sütun; `None` ise görünüm yalnızca şeridin uçlarında sınırlanır.
    shown: Option<u64>,
    /// Alanın sol kenarındaki şerit pikseli. Alan ancak `arrange`'da bilindiğinden orada yerine oturur.
    offset: Cell<i64>,
    gaps: Cell<Gaps>,
}

impl Scroll {
    /// `width`: yeni sütunun, kullanılabilir genişliğe oranı.
    pub fn new(width: f64) -> Scroll {
        let default = if width.is_finite() { width.clamp(WIDTHS.0, WIDTHS.1) } else { WIDTHS.1 };
        Scroll { cols: Vec::new(), default, shown: None, offset: Cell::new(0), gaps: Cell::default() }
    }

    fn index(&self, win: u64) -> Option<usize> {
        self.cols.iter().position(|c| c.win == win)
    }

    /// Hücre genişliği. Aşağı yuvarlanır: 0.5 + 0.5 alanı aşıp şeridi 1 piksel kaydırmasın. Tek pencere alanı kaplar.
    fn len(&self, c: &Col, view: i32, gaps: Gaps) -> i32 {
        if self.cols.len() == 1 {
            return view;
        }
        let w = (f64::from(view) * c.width.unwrap_or(self.default) + 1e-6).floor() as i32;
        w.max(gaps.min_cell()).min(view)
    }

    /// Hücreler; görünümü de gereken en az miktarda kaydırır. Değişen bir şey yoksa aynı sonucu verir.
    fn cells(&self, area: Rect, gaps: Gaps) -> Vec<Rect> {
        let area = gaps.cells(area);
        let view = i64::from(area.w);
        let mut spans = Vec::with_capacity(self.cols.len());
        let mut total = 0i64;
        for c in &self.cols {
            let w = self.len(c, area.w, gaps);
            spans.push((total, w));
            total += i64::from(w);
        }
        let mut at = self.offset.get();
        if let Some((x, w)) = self.shown.and_then(|w| self.index(w)).map(|i| spans[i]) {
            at = at.max(x + i64::from(w) - view).min(x);
        }
        at = at.min(total - view).max(0);
        self.offset.set(at);
        let far = i64::from(crate::LIMIT) * 4;
        spans.into_iter().map(|(x, w)| Rect { x: (i64::from(area.x) + x - at).clamp(-far, far) as i32, w, ..area }).collect()
    }
}

impl Layout for Scroll {
    /// Odaktakinin hemen sağına; odaktaki yoksa sona.
    fn insert(&mut self, win: u64, focused: Option<u64>, _area: Rect) {
        if self.index(win).is_none() {
            let at = focused.and_then(|f| self.index(f)).map_or(self.cols.len(), |i| i + 1);
            self.cols.insert(at, Col { win, width: None });
        }
    }

    fn remove(&mut self, win: u64) -> bool {
        let Some(i) = self.index(win) else { return false };
        self.cols.remove(i);
        if self.shown == Some(win) {
            self.shown = None;
        }
        true
    }

    fn toggle_split(&mut self, _win: u64) -> bool {
        false
    }

    /// Yalnızca genişlik değişir. Sol kenar çekilince sağ kenar, şeridin ucuna gelinmedikçe yerinde kalır.
    fn move_edge(&mut self, win: u64, edge: Dir, delta: i32, area: Rect) -> bool {
        let Some(i) = self.index(win) else { return false };
        if self.cols.len() < 2 || matches!(edge, Dir::Up | Dir::Down) {
            return false;
        }
        let gaps = self.gaps.get();
        let view = gaps.cells(area).w;
        if view > 0 {
            let old = self.len(&self.cols[i], view, gaps);
            let new = old.saturating_add(delta).max(gaps.min_cell()).min(view);
            self.cols[i].width = Some(f64::from(new) / f64::from(view));
            if edge == Dir::Left {
                self.offset.set(self.offset.get() + i64::from(new - old));
            }
        }
        true
    }

    /// Genişlik pencereyle birlikte gider.
    fn swap(&mut self, a: u64, b: u64) -> bool {
        let (Some(i), Some(j)) = (self.index(a), self.index(b)) else { return false };
        self.cols.swap(i, j);
        true
    }

    fn arrange(&self, area: Rect, gaps_in: i32, gaps_out: i32) -> Vec<(u64, Rect)> {
        let gaps = Gaps::new(gaps_in, gaps_out);
        self.gaps.set(gaps);
        let inner = |c: Rect| {
            // Yalnızca düşeyde kırpılır; yatayda taşmak bu düzenin işidir.
            let r = c.inset(gaps.inner);
            r.clip(Rect { x: r.x, w: r.w, ..area.sane() })
        };
        self.cell_rects(area).into_iter().map(|(w, c)| (w, inner(c))).collect()
    }

    fn cell_rects(&self, area: Rect) -> Vec<(u64, Rect)> {
        self.windows().into_iter().zip(self.cells(area, self.gaps.get())).collect()
    }

    fn windows(&self) -> Vec<u64> {
        self.cols.iter().map(|c| c.win).collect()
    }

    fn reveal(&mut self, win: Option<u64>) -> bool {
        let win = win.filter(|w| self.index(*w).is_some());
        std::mem::replace(&mut self.shown, win) != win && win.is_some()
    }

    fn width(&self, win: u64) -> Option<f64> {
        self.cols[self.index(win)?].width
    }

    fn set_width(&mut self, win: u64, width: Option<f64>) {
        if let Some(i) = self.index(win) {
            self.cols[i].width = width.filter(|w| w.is_finite()).map(|w| w.clamp(WIDTHS.0, WIDTHS.1));
        }
    }

    fn cycle_width(&mut self, win: u64, widths: &[f64]) -> bool {
        let Some(i) = self.index(win).filter(|_| self.cols.len() > 1) else { return false };
        let now = self.cols[i].width.unwrap_or(self.default);
        let next = match widths.iter().position(|w| (w - now).abs() < 0.005) {
            Some(k) => widths.get(k + 1).or(widths.first()),
            // Elle ayarlanmış genişlikten, listedeki bir sonraki geniş olana.
            None => widths.iter().find(|w| **w > now).or(widths.first()),
        };
        self.set_width(win, next.copied().or(self.cols[i].width));
        true
    }
}

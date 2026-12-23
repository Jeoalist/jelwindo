//! Ana pencere + yığın. Yeni pencere ana pencere olur (`new_status = "master"`), eskisi yığının başına geçer.

use std::cell::Cell;

use crate::{Axis, Dir, Gaps, Layout, Rect, edge, split_len};

const DEFAULT_RATIO: f64 = 0.55;

#[derive(Clone, Debug)]
pub struct Master {
    /// (pencere, yığındaki ağırlığı); ilk eleman ana penceredir ve ağırlığı kullanılmaz.
    wins: Vec<(u64, f64)>,
    ratio: f64,
    /// Ana pencere ile yığının ayrıldığı eksen.
    axis: Axis,
    gaps: Cell<Gaps>,
}

impl Default for Master {
    fn default() -> Master {
        Master { wins: Vec::new(), ratio: DEFAULT_RATIO, axis: Axis::X, gaps: Cell::default() }
    }
}

impl Master {
    pub fn new() -> Master {
        Master::default()
    }

    fn index(&self, win: u64) -> Option<usize> {
        self.wins.iter().position(|w| w.0 == win)
    }

    fn cells(&self, area: Rect, gaps: Gaps) -> Vec<Rect> {
        let area = gaps.cells(area);
        let stack = self.wins.get(1..).unwrap_or_default();
        if stack.is_empty() {
            return vec![area; self.wins.len()];
        }
        let min = i64::from(gaps.min_cell());
        let (master, mut rest) = self.axis.cut(area, split_len(self.axis.len(area), self.ratio, min, min));
        let mut cells = vec![master];
        let mut weight: f64 = stack.iter().map(|w| w.1).sum();
        for (i, w) in stack.iter().enumerate() {
            let left = (stack.len() - i - 1) as i64;
            let total = self.axis.flip().len(rest);
            // Son pencere kalanın tamamını alır: piksel kaybolmaz.
            let len = if left == 0 { total } else { split_len(total, w.1 / weight.max(f64::MIN_POSITIVE), min, min * left) };
            let (cell, tail) = self.axis.flip().cut(rest, len);
            cells.push(cell);
            rest = tail;
            weight -= w.1;
        }
        cells
    }
}

impl Layout for Master {
    fn insert(&mut self, win: u64, _focused: Option<u64>, _area: Rect) {
        if self.index(win).is_some() {
            return;
        }
        // Yığına inen eski ana pencere ortalama pay alır; ötekilerin birbirine oranı değişmez.
        let stack = self.wins.get(1..).unwrap_or_default();
        let average = if stack.is_empty() { 1.0 } else { stack.iter().map(|w| w.1).sum::<f64>() / stack.len() as f64 };
        if let Some(old) = self.wins.first_mut() {
            old.1 = average;
        }
        self.wins.insert(0, (win, 1.0));
    }

    fn remove(&mut self, win: u64) -> bool {
        let Some(i) = self.index(win) else { return false };
        self.wins.remove(i);
        true
    }

    fn toggle_split(&mut self, win: u64) -> bool {
        let found = self.index(win).is_some();
        if found {
            self.axis = self.axis.flip();
        }
        found
    }

    fn move_edge(&mut self, win: u64, dir: Dir, delta: i32, area: Rect) -> bool {
        let Some(i) = self.index(win) else { return false };
        if self.wins.len() < 2 {
            return false;
        }
        let gaps = self.gaps.get();
        let min = i64::from(gaps.min_cell());
        let cells = self.cells(area, gaps);
        let (axis, at_end) = edge(dir);
        let shift = i64::from(if at_end { delta } else { delta.saturating_neg() });
        if axis == self.axis {
            // Ana pencerenin yalnızca yığına, yığının yalnızca ana pencereye bakan kenarı oynar.
            if (i == 0) != at_end {
                return false;
            }
            let total = i64::from(axis.len(gaps.cells(area)));
            if total >= 2 * min && total > 0 {
                let len = (i64::from(axis.len(cells[0])) + shift).clamp(min, total - min);
                self.ratio = len as f64 / total as f64;
            }
            return true;
        }
        let (a, b) = if at_end { (i, i + 1) } else { (i.wrapping_sub(1), i) };
        if i == 0 || a == 0 || b >= self.wins.len() {
            return false;
        }
        let len = |k: usize| i64::from(axis.len(cells[k]));
        let pair = len(a) + len(b);
        if pair >= 2 * min {
            let first = (len(a) + shift).clamp(min, pair - min);
            // Ağırlıklar ekrandaki piksellere sabitlenir; öteki pencereler kımıldamaz.
            for (k, w) in self.wins.iter_mut().enumerate().skip(1) {
                w.1 = f64::from(axis.len(cells[k]).max(1));
            }
            self.wins[a].1 = first as f64;
            self.wins[b].1 = (pair - first) as f64;
        }
        true
    }

    fn swap(&mut self, a: u64, b: u64) -> bool {
        let (Some(i), Some(j)) = (self.index(a), self.index(b)) else { return false };
        self.wins[i].0 = b;
        self.wins[j].0 = a;
        true
    }

    fn arrange(&self, area: Rect, gaps_in: i32, gaps_out: i32) -> Vec<(u64, Rect)> {
        let gaps = Gaps::new(gaps_in, gaps_out);
        self.gaps.set(gaps);
        self.cell_rects(area).into_iter().map(|(w, cell)| (w, gaps.window(cell, area))).collect()
    }

    fn cell_rects(&self, area: Rect) -> Vec<(u64, Rect)> {
        self.wins.iter().map(|w| w.0).zip(self.cells(area, self.gaps.get())).collect()
    }

    fn windows(&self) -> Vec<u64> {
        self.wins.iter().map(|w| w.0).collect()
    }
}

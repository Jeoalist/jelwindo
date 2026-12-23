//! İkili ağaç düzeni. Yeni pencere odaktakinin hücresini, uzun kenarı boyunca ikiye böler ve ikinci
//! yarıya yerleşir. Bölünme yönü ekleme anında sabitlenir (`preserve_split`).
//!
//! Ağaç indeksli bir dizide tutulur ve özyinelemesiz gezilir: binlerce pencere yığını taşıramaz.

use std::cell::Cell;

use crate::{Axis, Dir, Gaps, Layout, Rect, edge, split_len};

#[derive(Clone, Copy, Debug)]
enum Kind {
    Leaf(u64),
    Split { axis: Axis, ratio: f64, first: usize, second: usize },
    /// Yeniden kullanılacak boş yer.
    Free,
}

#[derive(Clone, Copy, Debug)]
struct Node {
    parent: Option<usize>,
    kind: Kind,
}

#[derive(Clone, Debug, Default)]
pub struct Dwindle {
    nodes: Vec<Node>,
    free: Vec<usize>,
    root: Option<usize>,
    /// Son `arrange` boşlukları: `move_edge` ekrandaki piksellerle aynı ölçüyü kullansın.
    gaps: Cell<Gaps>,
}

impl Dwindle {
    pub fn new() -> Dwindle {
        Dwindle::default()
    }

    fn leaf(&self, win: u64) -> Option<usize> {
        self.nodes.iter().position(|n| matches!(n.kind, Kind::Leaf(w) if w == win))
    }

    fn alloc(&mut self, node: Node) -> usize {
        match self.free.pop() {
            Some(i) => {
                self.nodes[i] = node;
                i
            }
            None => {
                self.nodes.push(node);
                self.nodes.len() - 1
            }
        }
    }

    fn release(&mut self, i: usize) {
        self.nodes[i] = Node { parent: None, kind: Kind::Free };
        self.free.push(i);
    }

    /// Kökten yapraklara, ebeveyn çocuktan önce ve ilk çocuk ikinciden önce gelecek sırada.
    fn preorder(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<usize> = self.root.into_iter().collect();
        while let Some(i) = stack.pop() {
            order.push(i);
            if let Kind::Split { first, second, .. } = self.nodes[i].kind {
                stack.extend([second, first]);
            }
        }
        order
    }

    /// Her düğümün en küçük (genişlik, yükseklik) gereksinimi.
    fn minimums(&self, order: &[usize], min_cell: i32) -> Vec<(i64, i64)> {
        let leaf = (i64::from(min_cell), i64::from(min_cell));
        let mut min = vec![leaf; self.nodes.len()];
        for &i in order.iter().rev() {
            if let Kind::Split { axis, first, second, .. } = self.nodes[i].kind {
                let (a, b) = (min[first], min[second]);
                min[i] = match axis {
                    Axis::X => (a.0 + b.0, a.1.max(b.1)),
                    Axis::Y => (a.0.max(b.0), a.1 + b.1),
                };
            }
        }
        min
    }

    /// Düğümlerin hücreleri; `order` sırasıyla değil düğüm indeksiyle.
    fn cells(&self, area: Rect, gaps: Gaps) -> (Vec<usize>, Vec<(i64, i64)>, Vec<Rect>) {
        let order = self.preorder();
        let min = self.minimums(&order, gaps.min_cell());
        let mut cells = vec![Rect::default(); self.nodes.len()];
        if let Some(root) = self.root {
            cells[root] = gaps.cells(area);
        }
        for &i in &order {
            if let Kind::Split { axis, ratio, first, second } = self.nodes[i].kind {
                let (a, b) = pick(axis, min[first], min[second]);
                let len = split_len(axis.len(cells[i]), ratio, a, b);
                (cells[first], cells[second]) = axis.cut(cells[i], len);
            }
        }
        (order, min, cells)
    }
}

fn pick(axis: Axis, a: (i64, i64), b: (i64, i64)) -> (i64, i64) {
    match axis {
        Axis::X => (a.0, b.0),
        Axis::Y => (a.1, b.1),
    }
}

impl Layout for Dwindle {
    fn insert(&mut self, win: u64, focused: Option<u64>, area: Rect) {
        if self.leaf(win).is_some() {
            return;
        }
        // Odak bilinmiyorsa sarmalın ucu, yani sıradaki son yaprak bölünür.
        let target = focused.and_then(|f| self.leaf(f)).or_else(|| self.preorder().last().copied());
        let Some(target) = target else {
            self.root = Some(self.alloc(Node { parent: None, kind: Kind::Leaf(win) }));
            return;
        };
        let cell = self.cells(area, self.gaps.get()).2[target];
        let axis = if cell.w >= cell.h { Axis::X } else { Axis::Y };
        // `target` bölünmeye dönüşür, eski yaprak onun ilk çocuğu olur.
        let old = self.nodes[target].kind;
        let first = self.alloc(Node { parent: Some(target), kind: old });
        let second = self.alloc(Node { parent: Some(target), kind: Kind::Leaf(win) });
        self.nodes[target].kind = Kind::Split { axis, ratio: 0.5, first, second };
    }

    fn remove(&mut self, win: u64) -> bool {
        let Some(leaf) = self.leaf(win) else { return false };
        let parent = self.nodes[leaf].parent;
        self.release(leaf);
        let Some(parent) = parent else {
            self.root = None;
            return true;
        };
        if let Kind::Split { first, second, .. } = self.nodes[parent].kind {
            // Kardeş, ebeveynin yerini alır; ağacın geri kalanı değişmez.
            let sibling = if first == leaf { second } else { first };
            let kind = self.nodes[sibling].kind;
            self.nodes[parent].kind = kind;
            if let Kind::Split { first, second, .. } = kind {
                self.nodes[first].parent = Some(parent);
                self.nodes[second].parent = Some(parent);
            }
            self.release(sibling);
        }
        true
    }

    fn toggle_split(&mut self, win: u64) -> bool {
        let Some(parent) = self.leaf(win).and_then(|l| self.nodes[l].parent) else { return false };
        if let Kind::Split { axis, .. } = &mut self.nodes[parent].kind {
            *axis = axis.flip();
        }
        true
    }

    fn move_edge(&mut self, win: u64, dir: Dir, delta: i32, area: Rect) -> bool {
        let Some(mut child) = self.leaf(win) else { return false };
        let (want, at_end) = edge(dir);
        // Bu kenarı oluşturan en yakın bölünme: sağ/alt kenar için pencere ilk yanda olmalı.
        while let Some(parent) = self.nodes[child].parent {
            if let Kind::Split { axis, first, second, .. } = self.nodes[parent].kind
                && axis == want
                && (first == child) == at_end
            {
                let (_, min, cells) = self.cells(area, self.gaps.get());
                let total = i64::from(axis.len(cells[parent]));
                let (a, b) = pick(axis, min[first], min[second]);
                if total > 0 && a + b <= total {
                    let shift = i64::from(if at_end { delta } else { delta.saturating_neg() });
                    let len = (i64::from(axis.len(cells[first])) + shift).clamp(a, total - b);
                    if let Kind::Split { ratio, .. } = &mut self.nodes[parent].kind {
                        *ratio = len as f64 / total as f64;
                    }
                }
                return true;
            }
            child = parent;
        }
        false
    }

    fn swap(&mut self, a: u64, b: u64) -> bool {
        let (Some(i), Some(j)) = (self.leaf(a), self.leaf(b)) else { return false };
        self.nodes[i].kind = Kind::Leaf(b);
        self.nodes[j].kind = Kind::Leaf(a);
        true
    }

    fn arrange(&self, area: Rect, gaps_in: i32, gaps_out: i32) -> Vec<(u64, Rect)> {
        let gaps = Gaps::new(gaps_in, gaps_out);
        self.gaps.set(gaps);
        self.cell_rects(area).into_iter().map(|(w, cell)| (w, gaps.window(cell, area))).collect()
    }

    fn cell_rects(&self, area: Rect) -> Vec<(u64, Rect)> {
        let (order, _, cells) = self.cells(area, self.gaps.get());
        let leaf = |i: usize| match self.nodes[i].kind {
            Kind::Leaf(w) => Some((w, cells[i])),
            _ => None,
        };
        order.into_iter().filter_map(leaf).collect()
    }

    fn windows(&self) -> Vec<u64> {
        let leaf = |i: usize| match self.nodes[i].kind {
            Kind::Leaf(w) => Some(w),
            _ => None,
        };
        self.preorder().into_iter().filter_map(leaf).collect()
    }
}

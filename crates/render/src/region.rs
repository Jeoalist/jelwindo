//! Tamsayı dikdörtgen ve ayrık dikdörtgenlerden oluşan bölge.

/// Yarı açık dikdörtgen: `[x, x+w) x [y, y+h)`. `w <= 0` veya `h <= 0` boş demektir.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

fn sat(v: i64) -> i32 {
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    /// Kenarlardan (sol, üst, sağ, alt) kurar; ters kenarlar boş dikdörtgen verir.
    fn from_edges(x0: i64, y0: i64, x1: i64, y1: i64) -> Rect {
        if x1 <= x0 || y1 <= y0 {
            return Rect::default();
        }
        Rect { x: sat(x0), y: sat(y0), w: sat(x1 - x0), h: sat(y1 - y0) }
    }

    /// Taşmasız kenarlar.
    fn edges(&self) -> (i64, i64, i64, i64) {
        let (x, y) = (self.x as i64, self.y as i64);
        (x, y, x + self.w as i64, y + self.h as i64)
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    /// Kesişim; yoksa boş dikdörtgen.
    pub fn intersect(&self, o: &Rect) -> Rect {
        if self.is_empty() || o.is_empty() {
            return Rect::default();
        }
        let (a, b) = (self.edges(), o.edges());
        Rect::from_edges(a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3))
    }

    /// İkisini de içeren en küçük dikdörtgen; boş olan yok sayılır.
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return if o.is_empty() { Rect::default() } else { *o };
        }
        if o.is_empty() {
            return *self;
        }
        let (a, b) = (self.edges(), o.edges());
        Rect::from_edges(a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        let (x0, y0, x1, y1) = self.edges();
        let (x, y) = (x as i64, y as i64);
        x >= x0 && x < x1 && y >= y0 && y < y1
    }

    pub fn contains_rect(&self, o: &Rect) -> bool {
        !o.is_empty() && self.intersect(o) == *o
    }

    pub fn translate(&self, dx: i32, dy: i32) -> Rect {
        Rect { x: self.x.saturating_add(dx), y: self.y.saturating_add(dy), ..*self }
    }
}

/// Bölge koordinatları bu sınıra kırpılır; böylece hiçbir kenar i32'yi taşırmaz.
const LIMIT: i64 = 1 << 30;

fn limited(r: &Rect) -> Rect {
    if r.is_empty() {
        return Rect::default();
    }
    let (a, b, c, d) = r.edges();
    let k = |v: i64| v.clamp(-LIMIT, LIMIT);
    Rect::from_edges(k(a), k(b), k(c), k(d))
}

#[derive(Clone, Copy)]
enum Op {
    Or,
    And,
    Sub,
}

/// Örtüşmeyen dikdörtgen kümesi. Dikdörtgenler y'ye göre bantlar halinde, bant içinde x'e göre
/// sıralı ve bitişik olmayan aralıklar olarak tutulur; aynı aralıklı ardışık bantlar birleştirilir.
/// Bu biçim tektir: aynı alan her zaman aynı listeyi verir, işlem sayısı arttıkça parçalanma birikmez.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Region {
    rects: Vec<Rect>,
}

impl Region {
    pub const fn new() -> Region {
        Region { rects: Vec::new() }
    }

    pub fn from_rects(rects: &[Rect]) -> Region {
        let mut r = Region::new();
        rects.iter().for_each(|x| r.add(*x));
        r
    }

    pub fn rects(&self) -> &[Rect] {
        &self.rects
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    pub fn clear(&mut self) {
        self.rects.clear();
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.rects.iter().any(|r| r.contains(x, y))
    }

    /// Sınırlayıcı kutu.
    pub fn bounds(&self) -> Rect {
        self.rects.iter().fold(Rect::default(), |a, r| a.union(r))
    }

    pub fn add(&mut self, r: Rect) {
        let r = limited(&r);
        if r.is_empty() || self.rects.iter().any(|e| e.contains_rect(&r)) {
            return;
        }
        self.apply(&[r], Op::Or);
    }

    pub fn subtract(&mut self, r: Rect) {
        let r = limited(&r);
        if self.rects.iter().any(|e| !e.intersect(&r).is_empty()) {
            self.apply(&[r], Op::Sub);
        }
    }

    pub fn intersect(&mut self, r: Rect) {
        let r = limited(&r);
        if r.is_empty() {
            self.clear();
        } else {
            self.apply(&[r], Op::And);
        }
    }

    pub fn add_region(&mut self, o: &Region) {
        self.apply(&o.rects, Op::Or);
    }

    pub fn subtract_region(&mut self, o: &Region) {
        self.apply(&o.rects, Op::Sub);
    }

    pub fn intersect_region(&mut self, o: &Region) {
        self.apply(&o.rects, Op::And);
    }

    pub fn translate(&mut self, dx: i32, dy: i32) {
        let moved: Vec<Rect> = self.rects.iter().map(|r| limited(&r.translate(dx, dy))).collect();
        // Sınıra çarpan dikdörtgenler çakışabilir; yalnızca o zaman yeniden kur.
        let clipped = moved.iter().zip(&self.rects).any(|(m, r)| (m.w, m.h) != (r.w, r.h));
        *self = if clipped { Region::from_rects(&moved) } else { Region { rects: moved } };
    }

    /// Hasar için: `max` dikdörtgenden fazlaysa sınırlayıcı kutuya indirger (alan büyür, asla küçülmez).
    pub fn simplify(&mut self, max: usize) {
        if self.rects.len() > max.max(1) {
            let b = self.bounds();
            self.rects.clear();
            self.rects.push(b);
        }
    }

    fn apply(&mut self, b: &[Rect], op: Op) {
        self.rects = combine(&self.rects, b, op);
    }
}

/// `y` satırındaki etkin bandı ve bir sonraki değişim satırını verir; geçilmiş bantları atlar.
fn band<'a>(rects: &mut &'a [Rect], y: i32) -> (&'a [Rect], i32) {
    while rects.first().is_some_and(|r| r.y + r.h <= y) {
        *rects = &rects[1..];
    }
    match rects.first() {
        None => (&[], i32::MAX),
        Some(r) if r.y > y => (&[], r.y),
        Some(r) => {
            let n = rects.iter().take_while(|k| k.y == r.y).count();
            (&rects[..n], r.y + r.h)
        }
    }
}

/// İki bantlı liste üzerinde tek geçişli birleştirme: O(n + m).
fn combine(mut a: &[Rect], mut b: &[Rect], op: Op) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::with_capacity(a.len() + b.len() + 2);
    let mut prev = 0; // son bandın başlangıcı
    let mut y = i32::MIN;
    loop {
        let (ra, na) = band(&mut a, y);
        let (rb, nb) = band(&mut b, y);
        let next = na.min(nb);
        if next == i32::MAX {
            return out;
        }
        let start = out.len();
        spans(ra, rb, op, |x0, x1| out.push(Rect { x: x0, y, w: x1 - x0, h: next - y }));
        let same = start > prev
            && out[prev].y + out[prev].h == y
            && out.len() - start == start - prev
            && (0..start - prev).all(|i| (out[prev + i].x, out[prev + i].w) == (out[start + i].x, out[start + i].w));
        if same {
            out.truncate(start);
            out[prev..].iter_mut().for_each(|r| r.h = next - r.y);
        } else if out.len() > start {
            prev = start;
        }
        y = next;
    }
}

fn spans(a: &[Rect], b: &[Rect], op: Op, mut emit: impl FnMut(i32, i32)) {
    let edge = |r: &[Rect], i: usize| {
        r.get(i / 2).map_or(i32::MAX, |k| if i & 1 == 0 { k.x } else { k.x + k.w })
    };
    let (mut i, mut j) = (0, 0); // tek sayı: içerideyiz
    let mut open = None;
    loop {
        let (ea, eb) = (edge(a, i), edge(b, j));
        let x = ea.min(eb);
        if x == i32::MAX {
            return;
        }
        i += (ea == x) as usize;
        j += (eb == x) as usize;
        let (ia, ib) = (i % 2 == 1, j % 2 == 1);
        let inside = match op {
            Op::Or => ia || ib,
            Op::And => ia && ib,
            Op::Sub => ia && !ib,
        };
        match (open, inside) {
            (None, true) => open = Some(x),
            (Some(s), false) => {
                emit(s, x);
                open = None;
            }
            _ => {}
        }
    }
}

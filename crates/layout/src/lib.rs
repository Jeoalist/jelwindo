//! Döşeme düzenleri: Dwindle, Master ve Scroll. Saf mantık; pencereler `u64` kimlik, çıktı mantıksal piksel.
//!
//! Değişmezler: dikdörtgenler çakışmaz, boşluklar 0 iken alanı tam kaplar, hiçbir girdi paniğe yol açmaz.
//! Scroll alanı tam kaplamak zorunda değildir ve dışına taşabilir.

mod dwindle;
mod master;
mod scroll;

pub use dwindle::Dwindle;
pub use master::Master;
pub use scroll::Scroll;

/// Bir pencerenin (boşluklar hariç) inmemeye çalışılan en küçük kenarı. Alan yetmezse eşit paylaşılır.
pub const MIN_SIZE: i32 = 32;

/// Koordinat ve boyutlar bu aralığa kırpılır; ara hesaplar `i32`'de taşamaz.
const LIMIT: i32 = 1 << 24;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    fn sane(self) -> Rect {
        Rect {
            x: self.x.clamp(-LIMIT, LIMIT),
            y: self.y.clamp(-LIMIT, LIMIT),
            w: self.w.clamp(0, LIMIT),
            h: self.h.clamp(0, LIMIT),
        }
    }

    /// `area` dışına taşan kısmı keser (`gaps_out < gaps_in` iken çok küçük alanlarda gerekir).
    fn clip(self, area: Rect) -> Rect {
        let cut = |p: i32, l: i32, ap: i32, al: i32| {
            let start = p.clamp(ap, ap + al);
            (start, (p + l).clamp(start, ap + al) - start)
        };
        let ((x, w), (y, h)) = (cut(self.x, self.w, area.x, area.w), cut(self.y, self.h, area.y, area.h));
        Rect { x, y, w, h }
    }

    /// Her kenardan `by` kadar küçültür (negatifse büyütür); en az 1 piksel bırakır, 0 olan 0 kalır.
    fn inset(self, by: i32) -> Rect {
        let shrink = |pos: i32, len: i32| {
            let by = by.min((len - 1).max(0) / 2);
            (pos + by, len - 2 * by)
        };
        let ((x, w), (y, h)) = (shrink(self.x, self.w), shrink(self.y, self.h));
        Rect { x, y, w, h }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Bölünme ekseni.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    /// Yan yana.
    X,
    /// Üst üste.
    Y,
}

impl Axis {
    fn flip(self) -> Axis {
        match self {
            Axis::X => Axis::Y,
            Axis::Y => Axis::X,
        }
    }

    fn len(self, r: Rect) -> i32 {
        match self {
            Axis::X => r.w,
            Axis::Y => r.h,
        }
    }

    /// `r`'yi baştan `first` piksellik bir parça ve kalanı olarak ayırır.
    fn cut(self, r: Rect, first: i32) -> (Rect, Rect) {
        match self {
            Axis::X => (Rect { w: first, ..r }, Rect { x: r.x + first, w: r.w - first, ..r }),
            Axis::Y => (Rect { h: first, ..r }, Rect { y: r.y + first, h: r.h - first, ..r }),
        }
    }
}

/// Yönün ekseni ve o yöndeki kenarın alanın sonunda (sağ/alt) olup olmadığı.
fn edge(dir: Dir) -> (Axis, bool) {
    match dir {
        Dir::Left => (Axis::X, false),
        Dir::Right => (Axis::X, true),
        Dir::Up => (Axis::Y, false),
        Dir::Down => (Axis::Y, true),
    }
}

/// Boşluklar: hücreler, `gaps_out - gaps_in` kadar içeri alınmış alanı tam böler; her pencere
/// hücresinden `gaps_in` kadar içeridedir. Böylece kenarda `gaps_out`, iki pencere arasında
/// `2 * gaps_in` kalır ve kenardaki pencereler ortadakilerden küçük olmaz.
#[derive(Clone, Copy, Debug, Default)]
struct Gaps {
    inner: i32,
    outer: i32,
}

impl Gaps {
    fn new(gaps_in: i32, gaps_out: i32) -> Gaps {
        Gaps { inner: gaps_in.clamp(0, 10_000), outer: gaps_out.clamp(0, 10_000) }
    }

    fn cells(self, area: Rect) -> Rect {
        area.sane().inset(self.outer - self.inner)
    }

    fn window(self, cell: Rect, area: Rect) -> Rect {
        cell.inset(self.inner).clip(area.sane())
    }

    /// En küçük hücre kenarı.
    fn min_cell(self) -> i32 {
        MIN_SIZE + 2 * self.inner
    }
}

/// `total` pikseli ikiye böler; iki yanın en küçük boyutu sığıyorsa korunur, sığmıyorsa orantılı kısılır.
fn split_len(total: i32, ratio: f64, min_a: i64, min_b: i64) -> i32 {
    let t = i64::from(total.max(0));
    let first = if min_a + min_b > t {
        t * min_a / (min_a + min_b).max(1)
    } else {
        ((t as f64 * ratio).round() as i64).clamp(min_a, t - min_b)
    };
    first as i32
}

pub trait Layout {
    /// Pencereyi ekler. `focused` düzende yoksa düzen kendi seçer; zaten ekli pencere yok sayılır.
    fn insert(&mut self, win: u64, focused: Option<u64>, area: Rect);
    /// Çıkarır; pencere yoksa `false`.
    fn remove(&mut self, win: u64) -> bool;
    /// Pencerenin içinde bulunduğu bölünmeyi yan yana / üst üste çevirir.
    fn toggle_split(&mut self, win: u64) -> bool;
    /// Pencerenin `edge` kenarını `delta` piksel dışarı (negatifse içeri) iter. O kenar ekran
    /// kenarıysa ya da pencere yoksa `false`. Fareyle boyutlandırmada tutulan kenar buraya verilir.
    fn move_edge(&mut self, win: u64, edge: Dir, delta: i32, area: Rect) -> bool;
    /// İki pencerenin yerini değiştirir.
    fn swap(&mut self, a: u64, b: u64) -> bool;
    /// Bütün pencerelerin dikdörtgenleri (kenarlık bu dikdörtgenin içinde kalmalıdır). Alan pencere
    /// sayısına yetmeyecek kadar küçükse bazı boyutlar 0 olabilir.
    fn arrange(&self, area: Rect, gaps_in: i32, gaps_out: i32) -> Vec<(u64, Rect)>;
    /// Pencerelerin, birbirine değen boşluksuz hücreleri (son `arrange` boşluklarına göre).
    fn cell_rects(&self, area: Rect) -> Vec<(u64, Rect)>;
    /// Pencereler, `arrange` ile aynı sırada.
    fn windows(&self) -> Vec<u64>;

    // Yalnızca `Scroll`'da anlamlı olanlar.

    /// Bundan sonra görünümde bütünüyle tutulacak pencere; `None` görünümü olduğu yerde bırakır. `true`: yeniden yerleştir.
    fn reveal(&mut self, _win: Option<u64>) -> bool {
        false
    }
    /// Pencereye özel genişlik (alana oran); varsayılandaysa `None`.
    fn width(&self, _win: u64) -> Option<f64> {
        None
    }
    fn set_width(&mut self, _win: u64, _width: Option<f64>) {}
    /// Genişliği listedeki bir sonrakine geçirir.
    fn cycle_width(&mut self, _win: u64, _widths: &[f64]) -> bool {
        false
    }

    /// Pencereyi `dx`, `dy` kadar büyütür (negatifse küçültür): önce sağ/alt kenarı, o ekran
    /// kenarıysa sol/üst kenarı oynatır.
    fn resize(&mut self, win: u64, dx: i32, dy: i32, area: Rect) -> bool {
        let mut done = false;
        for (delta, first, second) in [(dx, Dir::Right, Dir::Left), (dy, Dir::Down, Dir::Up)] {
            if delta != 0 {
                done |= self.move_edge(win, first, delta, area) || self.move_edge(win, second, delta, area);
            }
        }
        done
    }

    /// `win`'in `dir` yönündeki komşusu.
    fn neighbor(&self, win: u64, dir: Dir, area: Rect) -> Option<u64> {
        neighbor(&self.cell_rects(area), win, dir)
    }
}

/// Dikdörtgenler arasında yön araması; yüzen pencereler karışıkken de kullanılabilir.
///
/// Aday, merkezi o yönde olan ve dik eksende `win` ile örtüşen penceredir. En yakın olan, eşitlikte
/// en çok örtüşen, yine eşitlikte listede önce gelen seçilir.
pub fn neighbor(rects: &[(u64, Rect)], win: u64, dir: Dir) -> Option<u64> {
    let (axis, forward) = edge(dir);
    // (yön ekseninde başlangıç, uzunluk, dik eksende başlangıç, uzunluk)
    let project = |r: Rect| {
        let (x, y, w, h) = (i64::from(r.x), i64::from(r.y), i64::from(r.w), i64::from(r.h));
        match axis {
            Axis::X => (x, w, y, h),
            Axis::Y => (y, h, x, w),
        }
    };
    let (pos, len, across, breadth) = project(rects.iter().find(|(id, _)| *id == win)?.1);
    let mut best: Option<((i64, i64), u64)> = None;
    for &(id, r) in rects {
        let (p, l, a, b) = project(r);
        let ahead = if forward { 2 * p + l > 2 * pos + len } else { 2 * p + l < 2 * pos + len };
        let overlap = (across + breadth).min(a + b) - across.max(a);
        if id == win || !ahead || overlap <= 0 {
            continue;
        }
        let distance = if forward { p - (pos + len) } else { pos - (p + l) };
        let score = (distance.max(0), -overlap);
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, id));
        }
    }
    best.map(|(_, id)| id)
}

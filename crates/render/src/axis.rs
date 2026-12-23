//! Tek eksen için örnekleme tablosu: her hedef piksele hangi kaynak pikseller hangi ağırlıkla katkı verir.
//!
//! Bir hedef pikselin girdisi yalnızca mutlak konumuna bağlıdır, istenen aralığa değil; bitişik
//! kırpma dikdörtgenlerinin birebir aynı pikselleri üretmesi buna dayanır.

use std::ops::Range;

/// Bu oranın üstünde küçültme alan (kutu) filtresiyle yapılır; altında bilinear.
const AREA_RATIO: f64 = 1.25;
/// Bundan büyük küçültmelerde kaynak seyreltilir; maliyet istemcinin tampon boyutuyla sınırsız büyümez.
const MAX_RATIO: f64 = 32.0;
/// Ağırlık toplamı.
pub const ONE: u32 = 1 << 14;
/// Kaynak konumu/ölçüsü birebir sayılma payı (wl_fixed çözünürlüğü 1/256).
const SNAP: f64 = 1.0 / 128.0;

pub struct Spec {
    /// Kaynak başlangıcı ve uzunluğu.
    pub start: f64,
    pub len: f64,
    /// Görüntünün bu eksendeki piksel sayısı.
    pub size: i32,
    /// Hedefin toplam uzunluğu.
    pub dst: i32,
    pub flip: bool,
}

#[derive(Default)]
pub struct Axis {
    /// Kaynakta dokunulan ilk piksel ve dokunulan aralığın uzunluğu. Aşağıdaki dizinler `base`'e görelidir.
    pub base: usize,
    pub span: usize,
    /// Birebir ve ileri yönde: kaynak satırı olduğu gibi kullanılabilir.
    pub identity: bool,
    pub max_taps: usize,
    /// En çok iki örnekli girdiler: i0, i1 < span; w1 iki 16 bitlik yarıda da tekrarlı (0..=256).
    pub i0: Vec<i32>,
    pub i1: Vec<i32>,
    pub w1: Vec<u32>,
    /// Genel girdiler: ilk örnek numarası, örnek sayısı, `max_taps` adımlı ağırlıklar.
    pub first: Vec<usize>,
    pub taps: Vec<usize>,
    pub weights: Vec<u16>,
    step: usize,
    lo: usize,
    hi: usize,
}

impl Axis {
    /// `range`: hedefin başına göre piksel aralığı. Çizilecek bir şey yoksa None.
    pub fn new(s: &Spec, range: Range<i32>) -> Option<Axis> {
        let sane = |v: f64| v.is_finite() && v.abs() <= 1e7;
        if !sane(s.start) || !sane(s.len) || s.len <= 0.0 || s.dst <= 0 || s.size <= 0 || range.is_empty() {
            return None;
        }
        let (mut start, mut len) = (s.start, s.len);
        if (len - s.dst as f64).abs() < SNAP && (start - start.round()).abs() < SNAP {
            (start, len) = (start.round(), s.dst as f64);
        }
        // Örnekleme src dikdörtgeninin değdiği piksellere kenetlenir: kırpılan komşular sızmaz.
        let lo = start.floor().max(0.0);
        let hi = (start + len).ceil().max(lo + 1.0).min(s.size as f64);
        if lo >= hi || start + len <= 0.0 {
            return None;
        }
        let ratio = len / s.dst as f64;
        let step = if ratio > MAX_RATIO { (ratio / MAX_RATIO).ceil() } else { 1.0 };
        let mut ax = Axis { step: step as usize, lo: lo as usize, hi: hi as usize, ..Axis::default() };

        let n = range.len();
        let mut all: Vec<f64> = Vec::with_capacity(n * 2);
        for i in range {
            let i = if s.flip { s.dst as i64 - 1 - i as i64 } else { i as i64 } as f64;
            let before = all.len();
            if ratio <= AREA_RATIO {
                let c = start + (i + 0.5) * ratio - 0.5;
                let (f, frac) = (c.floor(), c - c.floor());
                let (a, b) = (f.clamp(lo, hi - 1.0), (f + 1.0).clamp(lo, hi - 1.0));
                ax.first.push(a as usize);
                if a == b {
                    all.push(1.0);
                } else {
                    all.extend([1.0 - frac, frac]);
                }
            } else {
                let a = (start + i * ratio).clamp(lo, hi);
                let b = (start + (i + 1.0) * ratio).clamp(lo, hi);
                // Kenardaki ihmal edilebilir dilimler atılır (kayan nokta gürültüsü fazladan örnek doğurmasın).
                let eps = ratio / 1024.0;
                let m0 = ((a + eps) / step).floor().min(((hi - 1.0) / step).floor());
                let m1 = ((b - eps) / step).ceil().max(m0 + 1.0);
                ax.first.push(m0 as usize);
                let mut m = m0;
                while m < m1 {
                    all.push((b.min((m + 1.0) * step) - a.max(m * step)).max(0.0));
                    m += 1.0;
                }
            }
            ax.taps.push(all.len() - before);
        }

        ax.max_taps = ax.taps.iter().copied().max().unwrap_or(1);
        ax.weights = vec![0; n * ax.max_taps];
        let mut at = 0;
        for i in 0..n {
            let t = ax.taps[i];
            quantize(&all[at..at + t], &mut ax.weights[i * ax.max_taps..][..t]);
            at += t;
        }

        // Dokunulan aralık ve iki örnekli hızlı yol tabloları.
        let (mut min, mut max) = (usize::MAX, 0);
        for i in 0..n {
            min = min.min(ax.sample(ax.first[i]));
            max = max.max(ax.sample(ax.first[i] + ax.taps[i] - 1));
        }
        ax.base = min;
        ax.span = max - min + 1;
        if ax.max_taps <= 2 {
            for i in 0..n {
                let (f, t) = (ax.first[i], ax.taps[i]);
                let w = if t == 2 { ax.weights[i * ax.max_taps + 1] as u32 >> 6 } else { 0 };
                ax.i0.push((ax.sample(f) - min) as i32);
                ax.i1.push((ax.sample(f + t - 1) - min) as i32);
                ax.w1.push(w * 0x10001);
            }
            ax.identity = ax.w1.iter().all(|w| *w == 0) && ax.i0.iter().enumerate().all(|(k, v)| *v as usize == k);
        }
        Some(ax)
    }

    /// Örnek numarasını kaynak piksel konumuna çevirir (her zaman `lo..hi` içinde).
    #[inline(always)]
    pub fn sample(&self, m: usize) -> usize {
        let p = if self.step == 1 { m } else { m * self.step + self.step / 2 };
        p.clamp(self.lo, self.hi - 1)
    }

    #[inline(always)]
    pub fn entry(&self, i: usize) -> (usize, &[u16]) {
        (self.first[i], &self.weights[i * self.max_taps..][..self.taps[i]])
    }

    #[inline(always)]
    pub fn contiguous(&self) -> bool {
        self.step == 1
    }
}

/// Ağırlıkları toplamı tam `ONE` olacak şekilde sabit noktaya çevirir. Bir-iki örneklide 8 bit çözünürlük
/// kullanılır ki hızlı (8 bit) ve genel (14 bit) yollar birebir aynı sonucu versin.
fn quantize(w: &[f64], out: &mut [u16]) {
    let unit = if w.len() <= 2 { 64 } else { 1 };
    let levels = (ONE / unit) as f64;
    let sum: f64 = w.iter().sum();
    if sum <= 0.0 {
        out[0] = ONE as u16;
        return;
    }
    let mut left = ONE as i64;
    let mut big = 0;
    for i in 0..w.len() {
        let q = (w[i] / sum * levels).round() as u32 * unit;
        out[i] = q as u16;
        left -= q as i64;
        if w[i] > w[big] {
            big = i;
        }
    }
    out[big] = (out[big] as i64 + left) as u16;
}

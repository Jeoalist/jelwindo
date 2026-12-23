//! İşaretçi hızlandırması: libinput'un uyarlanır eğrisine benzer, parçalı doğrusal basit eğriler.

/// Son hareketlerden yumuşatılmış hız (birim/ms).
#[derive(Default, Debug)]
pub struct Velocity {
    last_us: u64,
    v: f64,
}

impl Velocity {
    pub fn reset(&mut self) {
        *self = Velocity::default();
    }

    pub fn update(&mut self, time_us: u64, dx: f64, dy: f64) -> f64 {
        let dt_ms = time_us.saturating_sub(self.last_us) as f64 / 1000.0;
        let fresh = self.last_us == 0 || dt_ms > 100.0;
        self.last_us = time_us;
        // Aynı anda gelen iki paket sonsuz hız üretmesin; uzun aradan sonraki ilk paketin hızı bilinmez.
        let inst = dx.hypot(dy) / if fresh { 10.0 } else { dt_ms.max(1.0) };
        self.v = if fresh { inst } else { self.v * 0.5 + inst * 0.5 };
        self.v
    }
}

fn sane(s: f64) -> f64 {
    if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 }
}

/// Fare: `v` sayım/ms. Yavaşta hassas (≤1), hızlıda artan, üstten sınırlı kazanç.
pub fn mouse_gain(v: f64, sensitivity: f64) -> f64 {
    let s = sane(sensitivity);
    let threshold = (0.4 - s * 0.25).max(0.2);
    let max = 2.0 + s * 1.5;
    let incline = 1.1 + s * 0.75;
    let g = if v < 0.07 {
        10.0 * v + 0.3
    } else if v < threshold {
        1.0
    } else {
        incline * (v - threshold) + 1.0
    };
    g.min(max)
}

/// Touchpad'de hızlandırmasız bir milimetrenin piksel karşılığı (kaydırma ve hareketler de bunu kullanır).
pub const TOUCHPAD_PX_PER_MM: f64 = 10.5;

/// Touchpad: `v` mm/ms. Sonuç piksel/mm.
pub fn touchpad_gain(v: f64, sensitivity: f64) -> f64 {
    let speed = v * 1000.0; // mm/s
    let speed_adj = (sane(sensitivity) + 1.0).powf(2.38) * 0.95 + 0.05;
    let curve = if speed < 7.0 {
        (0.1 * speed + 0.3).min(1.0)
    } else if speed < 130.0 {
        1.0
    } else {
        (1.0 + 0.0028 * (speed / 130.0) * (speed - 130.0)).min(4.5)
    };
    curve * speed_adj * TOUCHPAD_PX_PER_MM
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gains_are_monotonic_and_bounded() {
        for s in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            let (mut pm, mut pt) = (0.0, 0.0);
            for i in 0..2000 {
                let v = i as f64 * 0.005;
                let m = mouse_gain(v, s);
                let t = touchpad_gain(v, s);
                assert!(m >= pm && m <= 3.5 && m > 0.0, "fare s={s} v={v}: {m} < {pm}");
                assert!(t >= pt && t.is_finite() && t > 0.0, "touchpad s={s} v={v}");
                (pm, pt) = (m, t);
            }
        }
        assert!(mouse_gain(3.0, 1.0) > mouse_gain(3.0, -1.0));
        assert!(touchpad_gain(0.1, 0.5) > touchpad_gain(0.1, 0.0));
        assert_eq!(mouse_gain(1.0, f64::NAN), mouse_gain(1.0, 0.0));
    }

    #[test]
    fn velocity_handles_zero_dt() {
        let mut v = Velocity::default();
        v.update(1000, 5.0, 0.0);
        assert!(v.update(1000, 5.0, 0.0).is_finite());
    }
}

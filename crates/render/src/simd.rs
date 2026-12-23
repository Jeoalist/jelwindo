//! Satır çekirdekleri. Gövdeler taşınabilir Rust; x86_64'te çalışma anında AVX2 sürümü seçilir.
//! SIMD ve skaler yollar bit düzeyinde aynı sonucu verir (dikişsiz kırpma için şart; testle doğrulanır).

use crate::axis::Axis;

/// Bellekteki sırayla B, G, R, A.
pub type Px = [u8; 4];

/// Gövdeyi AVX2 açıkken yeniden derleyip çalışma anında seçen sarmalayıcı.
macro_rules! multiversion {
    ($(#[$m:meta])* pub fn $name:ident($($a:ident: $t:ty),*) $body:block) => {
        $(#[$m])*
        pub fn $name($($a: $t),*) {
            #[inline(always)]
            fn body($($a: $t),*) $body
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2")]
                fn wide($($a: $t),*) { body($($a),*) }
                if std::is_x86_feature_detected!("avx2") {
                    // GÜVENLİK: AVX2 varlığı hemen üstte denetlendi; gövde güvenli Rust.
                    return unsafe { wide($($a),*) };
                }
            }
            body($($a),*)
        }
    };
}

/// round(v / 255), v <= 255*255.
#[inline(always)]
fn div255(v: u16) -> u16 {
    let t = v + 128;
    (t + (t >> 8)) >> 8
}

multiversion! {
    /// dst = a*(256-w)/256 + b*w/256, yuvarlamalı. w <= 256.
    pub fn lerp_rows(dst: &mut [Px], a: &[Px], b: &[Px], w: u16) {
        let w0 = 256 - w;
        for ((d, a), b) in dst.as_flattened_mut().iter_mut().zip(a.as_flattened()).zip(b.as_flattened()) {
            *d = ((*a as u16 * w0 + *b as u16 * w + 128) >> 8) as u8;
        }
    }
}

multiversion! {
    pub fn accumulate(acc: &mut [u32], src: &[Px], w: u32) {
        for (a, s) in acc.iter_mut().zip(src.as_flattened()) {
            *a += *s as u32 * w;
        }
    }
}

multiversion! {
    pub fn resolve(dst: &mut [Px], acc: &[u32]) {
        for (d, a) in dst.as_flattened_mut().iter_mut().zip(acc) {
            *d = ((*a + (1 << 13)) >> 14) as u8;
        }
    }
}

multiversion! {
    pub fn swap_rb(dst: &mut [Px], src: &[Px]) {
        for (d, s) in dst.iter_mut().zip(src) {
            let v = u32::from_le_bytes(*s);
            *d = ((v & 0xff00_ff00) | ((v >> 16) & 0xff) | ((v & 0xff) << 16)).to_le_bytes();
        }
    }
}

multiversion! {
    /// 2:10:10:10 -> 8888. `bgr`: kırmızı düşük bitlerde.
    pub fn unpack_10bit(dst: &mut [Px], src: &[Px], bgr: bool) {
        let (rs, bs) = if bgr { (0, 20) } else { (20, 0) };
        for (d, s) in dst.iter_mut().zip(src) {
            let v = u32::from_le_bytes(*s);
            let c = |sh: u32| (((v >> sh) & 0x3ff) * 255 + 512) >> 10;
            *d = (((v >> 30) * 85) << 24 | c(rs) << 16 | c(10) << 8 | c(bs)).to_le_bytes();
        }
    }
}

/// Yatay genel (ikiden çok örnekli) yeniden örnekleme. `src`: `ax.base`'ten başlayan `ax.span` piksel.
pub fn hscale_n(dst: &mut [Px], src: &[Px], ax: &Axis) {
    #[cfg(target_arch = "x86_64")]
    if ax.contiguous() && std::is_x86_feature_detected!("avx2") {
        // GÜVENLİK: AVX2 denetlendi; gövde yalnızca sınır denetimli erişim yapar.
        return unsafe { x86::hscale_n(dst, src, ax) };
    }
    hscale_n_scalar(dst, src, ax);
}

fn hscale_n_scalar(dst: &mut [Px], src: &[Px], ax: &Axis) {
    for (i, d) in dst.iter_mut().enumerate() {
        let (first, weights) = ax.entry(i);
        let mut acc = [1u32 << 13; 4];
        for (k, w) in weights.iter().enumerate() {
            let p = src[ax.sample(first + k) - ax.base];
            (0..4).for_each(|c| acc[c] += p[c] as u32 * *w as u32);
        }
        *d = acc.map(|a| (a >> 14) as u8);
    }
}

/// Yatay iki örnekli yeniden örnekleme. Dizinler `src` içinde olmalı; değilse panik (UB değil).
pub fn hscale2(dst: &mut [Px], src: &[Px], i0: &[i32], i1: &[i32], w: &[u32]) {
    let n = dst.len();
    let (i0, i1, w) = (&i0[..n], &i1[..n], &w[..n]);
    #[allow(unused_mut)]
    let mut done = 0;
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        // GÜVENLİK: AVX2 denetlendi; dizin sınırları çağrılan işlevin içinde denetlenir.
        done = unsafe { x86::hscale2(dst, src, i0, i1, w) };
    }
    for k in done..n {
        let (a, b) = (src[i0[k] as usize], src[i1[k] as usize]);
        let w1 = w[k] as u16; // alt yarı
        for c in 0..4 {
            dst[k][c] = ((a[c] as u16 * (256 - w1) + b[c] as u16 * w1 + 128) >> 8) as u8;
        }
    }
}

/// `src`'yi (premultiplied) `m/255` ile çarpıp `dst` üstüne bindirir. `force`: kaynak alfasını 255 say.
/// Tam opak ve tam saydam öbeklerde `dst` okunmaz.
pub fn blend_row(dst: &mut [Px], src: &[Px], m: u8, force: bool) {
    let n = dst.len().min(src.len());
    let (dst, src) = (&mut dst[..n], &src[..n]);
    #[allow(unused_mut)]
    let mut done = 0;
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") {
        // GÜVENLİK: AVX2 denetlendi.
        done = unsafe { x86::blend(dst, src, m, force) };
    }
    blend_scalar(&mut dst[done..], &src[done..], m, force);
}

fn blend_scalar(dst: &mut [Px], src: &[Px], m: u8, force: bool) {
    for (d, s) in dst.iter_mut().zip(src) {
        let mut s = *s;
        if force {
            s[3] = 255;
        }
        if m != 255 {
            s = s.map(|c| div255(c as u16 * m as u16) as u8);
        }
        match s {
            [_, _, _, 255] => *d = s,
            [0, 0, 0, 0] => {}
            _ => {
                let inv = 255 - s[3] as u16;
                for c in 0..4 {
                    // Doymalı: istemci renk > alfa gönderebilir.
                    d[c] = s[c].saturating_add(div255(d[c] as u16 * inv) as u8);
                }
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::Px;
    use crate::axis::Axis;
    use std::arch::x86_64::*;

    /// Örnekleri ikişer ikişer işler: kanallar aralanır, `madd` iki ağırlıklı çarpımı toplar.
    #[target_feature(enable = "avx2")]
    pub fn hscale_n(dst: &mut [Px], src: &[Px], ax: &Axis) {
        let weave = _mm_setr_epi8(0, -1, 4, -1, 1, -1, 5, -1, 2, -1, 6, -1, 3, -1, 7, -1);
        let term = |px: u64, w: u32| {
            _mm_madd_epi16(_mm_shuffle_epi8(_mm_cvtsi64_si128(px as i64), weave), _mm_set1_epi32(w as i32))
        };
        for (i, d) in dst.iter_mut().enumerate() {
            let (first, weights) = ax.entry(i);
            let run = &src[ax.sample(first) - ax.base..][..weights.len()];
            let (pairs, tail) = run.as_chunks::<2>();
            let (wpairs, wtail) = weights.as_chunks::<2>();
            let mut acc = _mm_set1_epi32(1 << 13);
            for ([a, b], [wa, wb]) in pairs.iter().zip(wpairs) {
                let px = u32::from_le_bytes(*a) as u64 | (u32::from_le_bytes(*b) as u64) << 32;
                acc = _mm_add_epi32(acc, term(px, *wa as u32 | (*wb as u32) << 16));
            }
            if let ([a], [w]) = (tail, wtail) {
                acc = _mm_add_epi32(acc, term(u32::from_le_bytes(*a) as u64, *w as u32));
            }
            let v = _mm_srli_epi32::<14>(acc);
            let v = _mm_packus_epi16(_mm_packs_epi32(v, v), v);
            *d = (_mm_cvtsi128_si32(v) as u32).to_le_bytes();
        }
    }

    /// İşlenen piksel sayısını döndürür (8'in katı).
    #[target_feature(enable = "avx2")]
    pub fn hscale2(dst: &mut [Px], src: &[Px], i0: &[i32], i1: &[i32], w: &[u32]) -> usize {
        let n = dst.len() & !7;
        assert!(i0.len() >= n && i1.len() >= n && w.len() >= n);
        // Dizin denetimi vektörleşir ve gather'ın yanında ölçülemeyecek kadar ucuzdur.
        let top = i0[..n].iter().zip(&i1[..n]).fold(0u32, |m, (a, b)| m.max(*a as u32).max(*b as u32));
        assert!(n == 0 || ((top as usize) < src.len() && top <= i32::MAX as u32));
        let lo = _mm256_set1_epi32(0x00ff_00ff);
        let half = _mm256_set1_epi16(128);
        let full = _mm256_set1_epi16(256);
        for k in (0..n).step_by(8) {
            // GÜVENLİK: k+8 <= n; dilim uzunlukları ve en büyük dizin yukarıda denetlendi.
            unsafe {
                let base = src.as_ptr() as *const i32;
                let a = _mm256_i32gather_epi32::<4>(base, _mm256_loadu_si256(i0.as_ptr().add(k) as *const _));
                let b = _mm256_i32gather_epi32::<4>(base, _mm256_loadu_si256(i1.as_ptr().add(k) as *const _));
                let w1 = _mm256_loadu_si256(w.as_ptr().add(k) as *const _);
                let w0 = _mm256_sub_epi16(full, w1);
                let mix = |a, b| {
                    let s = _mm256_add_epi16(_mm256_mullo_epi16(a, w0), _mm256_mullo_epi16(b, w1));
                    _mm256_add_epi16(s, half)
                };
                let rb = _mm256_srli_epi16::<8>(mix(_mm256_and_si256(a, lo), _mm256_and_si256(b, lo)));
                let ag = mix(_mm256_srli_epi16::<8>(a), _mm256_srli_epi16::<8>(b));
                let px = _mm256_or_si256(rb, _mm256_andnot_si256(lo, ag));
                _mm256_storeu_si256(dst.as_mut_ptr().add(k) as *mut _, px);
            }
        }
        n
    }

    /// Kanal * çarpan / 255 (yuvarlamalı); `mul` her 16 bitlik yarıda 0..=255.
    #[inline]
    #[target_feature(enable = "avx2")]
    fn mul255(v: __m256i, mul: __m256i) -> __m256i {
        let lo = _mm256_set1_epi16(0xff);
        let half = _mm256_set1_epi16(128);
        let rb = _mm256_add_epi16(_mm256_mullo_epi16(_mm256_and_si256(v, lo), mul), half);
        let ag = _mm256_add_epi16(_mm256_mullo_epi16(_mm256_srli_epi16::<8>(v), mul), half);
        let rb = _mm256_srli_epi16::<8>(_mm256_add_epi16(rb, _mm256_srli_epi16::<8>(rb)));
        let ag = _mm256_add_epi16(ag, _mm256_srli_epi16::<8>(ag));
        _mm256_or_si256(rb, _mm256_andnot_si256(lo, ag))
    }

    #[target_feature(enable = "avx2")]
    pub fn blend(dst: &mut [Px], src: &[Px], m: u8, force: bool) -> usize {
        let n = dst.len().min(src.len()) & !7;
        let amask = _mm256_set1_epi32(0xff00_0000u32 as i32);
        let ones = _mm256_set1_epi8(-1);
        let force_mask = if force { amask } else { _mm256_setzero_si256() };
        let mv = _mm256_set1_epi16(m as i16);
        #[rustfmt::skip]
        let spread = _mm256_setr_epi8(
            3, -1, 3, -1, 7, -1, 7, -1, 11, -1, 11, -1, 15, -1, 15, -1,
            3, -1, 3, -1, 7, -1, 7, -1, 11, -1, 11, -1, 15, -1, 15, -1);
        for k in (0..n).step_by(8) {
            // GÜVENLİK: k+8 <= n <= iki dilimin de uzunluğu.
            unsafe {
                let mut s = _mm256_loadu_si256(src.as_ptr().add(k) as *const __m256i);
                s = _mm256_or_si256(s, force_mask);
                if m != 255 {
                    s = mul255(s, mv);
                }
                let dp = dst.as_mut_ptr().add(k) as *mut __m256i;
                if _mm256_testc_si256(s, amask) != 0 {
                    _mm256_storeu_si256(dp, s);
                } else if _mm256_testz_si256(s, s) == 0 {
                    let inv = _mm256_shuffle_epi8(_mm256_xor_si256(s, ones), spread);
                    let d = mul255(_mm256_loadu_si256(dp), inv);
                    _mm256_storeu_si256(dp, _mm256_adds_epu8(s, d));
                }
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, mut s: u32) -> Vec<Px> {
        (0..n)
            .map(|i| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = s ^ (s >> 15);
                // Opak ve saydam öbekler de denensin.
                match i / 16 % 4 {
                    0 => (v | 0xff00_0000).to_le_bytes(),
                    1 => [0; 4],
                    _ => v.to_le_bytes(),
                }
            })
            .collect()
    }

    #[test]
    fn simd_blend_equals_scalar() {
        for (m, force) in [(255, false), (200, false), (1, false), (128, true), (255, true)] {
            let (src, mut a) = (noise(1003, 1), noise(1003, 2));
            let mut b = a.clone();
            blend_row(&mut a, &src, m, force);
            blend_scalar(&mut b, &src, m, force);
            assert_eq!(a, b);
        }
    }

    #[test]
    fn simd_hscale_equals_scalar() {
        let src = noise(2000, 3);
        for (dst, start, len) in [(701, 0.0, 2000.0), (300, 3.3, 1900.0), (77, 0.0, 1999.5), (1300, 0.7, 1800.0)] {
            let spec = crate::axis::Spec { start, len, size: 2000, dst, flip: dst == 300 };
            let ax = Axis::new(&spec, 0..dst).unwrap();
            let (mut a, mut b) = (vec![[0; 4]; dst as usize], vec![[1; 4]; dst as usize]);
            let part = &src[ax.base..][..ax.span];
            hscale_n(&mut a, part, &ax);
            hscale_n_scalar(&mut b, part, &ax);
            assert_eq!(a, b);
            if ax.max_taps <= 2 {
                hscale2(&mut a, part, &ax.i0, &ax.i1, &ax.w1);
                assert_eq!(a, b);
            }
        }
    }

    #[test]
    fn div255_is_exact() {
        for v in 0..=255u32 * 255 {
            assert_eq!(div255(v as u16) as u32, (v * 2 + 255) / 510);
        }
    }

    #[test]
    fn ten_bit_round_trip() {
        for x in 0..256u32 {
            let t = x << 2 | x >> 6;
            let mut out = [[0; 4]];
            unpack_10bit(&mut out, &[(3 << 30 | t << 20).to_le_bytes()], false);
            assert_eq!(out[0], [0, 0, x as u8, 255]);
            unpack_10bit(&mut out, &[(1 << 30 | t << 20).to_le_bytes()], true);
            assert_eq!(out[0], [x as u8, 0, 0, 85]);
        }
    }
}

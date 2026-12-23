mod common;
use common::Rng;
use jw_render::{Rect, Region};

const N: i32 = 32;

fn check(r: &Region, bits: &[bool]) {
    let mut seen = vec![0; bits.len()];
    for q in r.rects() {
        assert!(!q.is_empty());
        for y in q.y..q.y + q.h {
            for x in q.x..q.x + q.w {
                seen[(y * N + x) as usize] += 1;
            }
        }
    }
    for (s, b) in seen.iter().zip(bits) {
        assert_eq!(*s, *b as i32, "örtüşme ya da yanlış alan");
    }
}

fn random_rect(g: &mut Rng) -> Rect {
    let (x, y) = (g.int(0, N - 1), g.int(0, N - 1));
    Rect::new(x, y, g.int(0, (N - x).min(14)), g.int(0, (N - y).min(14)))
}

#[test]
fn random_ops_match_bitmap() {
    let mut g = Rng(7);
    for _ in 0..200 {
        let mut r = Region::new();
        let mut bits = vec![false; (N * N) as usize];
        for step in 0..60 {
            let q = random_rect(&mut g);
            let op = if step % 25 == 24 { 2 } else { g.int(0, 1) };
            match op {
                0 => r.add(q),
                1 => r.subtract(q),
                _ => r.intersect(q.union(&Rect::new(8, 8, 16, 16))),
            }
            let keep = q.union(&Rect::new(8, 8, 16, 16));
            for (i, b) in bits.iter_mut().enumerate() {
                let (x, y) = (i as i32 % N, i as i32 / N);
                match op {
                    0 => *b |= q.contains(x, y),
                    1 => *b &= !q.contains(x, y),
                    _ => *b &= keep.contains(x, y),
                }
            }
            check(&r, &bits);
        }
        // Biçim tektir: aynı alan farklı sırayla kurulunca aynı liste çıkar.
        let mut rev: Vec<Rect> = r.rects().to_vec();
        rev.reverse();
        assert_eq!(Region::from_rects(&rev), r);
    }
}

#[test]
fn region_region_ops() {
    let mut g = Rng(99);
    for _ in 0..300 {
        let mk = |g: &mut Rng| Region::from_rects(&(0..6).map(|_| random_rect(g)).collect::<Vec<_>>());
        let (a, b) = (mk(&mut g), mk(&mut g));
        let bits = |f: &dyn Fn(bool, bool) -> bool| {
            (0..N * N).map(|i| f(a.contains(i % N, i / N), b.contains(i % N, i / N))).collect::<Vec<_>>()
        };
        let (mut or, mut and, mut sub) = (a.clone(), a.clone(), a.clone());
        or.add_region(&b);
        and.intersect_region(&b);
        sub.subtract_region(&b);
        check(&or, &bits(&|x, y| x || y));
        check(&and, &bits(&|x, y| x && y));
        check(&sub, &bits(&|x, y| x && !y));
    }
}

#[test]
fn stays_small_and_simplifies() {
    let mut r = Region::new();
    for i in 0..1000 {
        r.add(Rect::new(i % 40 * 10, i / 40 * 10, 10, 10));
    }
    assert_eq!(r.rects(), &[Rect::new(0, 0, 400, 250)]);
    let mut d = Region::new();
    (0..50).for_each(|i| d.add(Rect::new(i * 3, i * 3, 2, 2)));
    assert_eq!(d.rects().len(), 50);
    d.simplify(50);
    assert_eq!(d.rects().len(), 50);
    d.simplify(16);
    assert_eq!(d.rects(), &[Rect::new(0, 0, 149, 149)]);
}

#[test]
fn extreme_values() {
    let (lo, hi) = (i32::MIN, i32::MAX);
    let v = [lo, lo + 1, -1, 0, 1, 100, hi - 1, hi];
    let mut r = Region::new();
    for (i, x) in v.iter().enumerate() {
        for w in v {
            let q = Rect::new(*x, v[(i + 3) % 8], w, v[(i + 5) % 8]);
            q.union(&Rect::new(lo, lo, hi, hi)).intersect(&q).translate(hi, lo).contains(lo, hi);
            r.add(q);
            r.subtract(Rect::new(w, *x, 1000, hi));
            r.translate(w, *x);
        }
    }
    // İstemcilerin "sonsuz" bölgesi.
    let r = Region::from_rects(&[Rect::new(0, 0, hi, hi)]);
    assert!(r.contains(100_000, 100_000) && !r.contains(-1, 0));
}

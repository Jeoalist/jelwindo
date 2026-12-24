use jw_layout::*;

const AREA: Rect = Rect { x: 100, y: 30, w: 1000, h: 700 };

fn strip(n: u64) -> Scroll {
    let mut s = Scroll::new(0.6);
    for i in 0..n {
        s.insert(i, i.checked_sub(1), AREA);
        s.reveal(Some(i));
        s.arrange(AREA, 0, 0);
    }
    s
}

/// (x, genişlik), alanın soluna göre.
fn xs(s: &Scroll) -> Vec<(i32, i32)> {
    s.arrange(AREA, 0, 0).iter().map(|(_, r)| (r.x - AREA.x, r.w)).collect()
}

#[test]
fn lone_window_fills_and_new_ones_open_right_of_focus() {
    let mut s = strip(1);
    assert_eq!(s.arrange(AREA, 5, 10), [(0, Rect::new(110, 40, 980, 680))]);
    s.insert(1, Some(0), AREA);
    s.insert(2, Some(0), AREA);
    s.insert(3, None, AREA);
    s.insert(2, None, AREA);
    assert_eq!(s.windows(), [0, 2, 1, 3]);
    // Boşluklar: kenarda 10, arada 2 x 5; sütun, daralmış alanın (990) %60'ı.
    let r = s.arrange(AREA, 5, 10);
    assert_eq!((r[0].1, r[1].1), (Rect::new(110, 40, 584, 680), Rect::new(704, 40, 584, 680)));
}

#[test]
fn view_moves_as_little_as_needed_and_stops_at_the_ends() {
    let mut s = strip(4);
    assert_eq!(xs(&s), [(-1400, 600), (-800, 600), (-200, 600), (400, 600)]);
    // 2'nin solu 200 taşıyordu: yalnızca o kadar kayar.
    assert!(s.reveal(Some(2)));
    assert_eq!(xs(&s)[2], (0, 600));
    // Zaten görünen sütun için kaymaz.
    assert!(!s.reveal(Some(2)));
    assert_eq!(xs(&s)[2], (0, 600));
    s.reveal(Some(1));
    assert_eq!(xs(&s)[1], (0, 600));
    s.reveal(Some(2));
    assert_eq!(xs(&s)[2], (400, 600), "sağa giderken sağa yaslanır");
    s.reveal(Some(0));
    assert_eq!(xs(&s)[0], (0, 600));
    // `None` görünümü dondurur.
    assert!(!s.reveal(None));
    assert_eq!(xs(&s)[0], (0, 600));
}

#[test]
fn removal_leaves_no_hole_and_clamps_the_view() {
    let mut s = strip(4);
    s.remove(1);
    // Kalan 1800: görünüm sonda, boşluk yok.
    assert_eq!(xs(&s), [(-800, 600), (-200, 600), (400, 600)]);
    s.remove(3);
    assert_eq!(xs(&s), [(-200, 600), (400, 600)]);
    s.remove(2);
    assert_eq!(xs(&s), [(0, 1000)]);
    assert!(!s.remove(2));
}

#[test]
fn widths_cycle_resize_and_travel_with_the_window() {
    let mut s = strip(3);
    let w = [0.5, 0.6, 1.0];
    assert_eq!(s.width(2), None);
    assert!(s.cycle_width(2, &w));
    assert_eq!(xs(&s), [(-1200, 600), (-600, 600), (0, 1000)]);
    s.cycle_width(2, &w);
    assert_eq!(xs(&s), [(-700, 600), (-100, 600), (500, 500)]);
    s.swap(0, 2);
    assert_eq!(s.windows(), [2, 1, 0]);
    assert_eq!(xs(&s), [(0, 500), (500, 600), (1100, 600)]);
    // Elle boyutlandırma ve listeye dönüş.
    assert!(s.resize(2, 37, 50, AREA));
    assert_eq!(xs(&s)[0], (0, 537));
    s.cycle_width(2, &w);
    assert_eq!(xs(&s)[0], (0, 600));
    // En küçük ve en büyük.
    s.resize(2, -5000, 0, AREA);
    assert_eq!(xs(&s)[0].1, MIN_SIZE);
    s.resize(2, i32::MAX, 0, AREA);
    assert_eq!(xs(&s)[0].1, AREA.w);
    assert!(!s.resize(2, 0, 50, AREA), "boy değişmez");
    s.set_width(2, Some(f64::NAN));
    assert_eq!((s.width(2), xs(&s)[0].1), (None, 600));
    // Tek pencerede genişlik işlemez.
    let mut one = strip(1);
    assert!(!one.cycle_width(0, &w) && !one.resize(0, 50, 0, AREA));
}

#[test]
fn left_edge_drag_keeps_the_right_edge() {
    let mut s = strip(4);
    s.reveal(Some(2));
    let before = xs(&s)[2];
    s.reveal(None);
    s.move_edge(2, Dir::Left, 80, AREA);
    let after = xs(&s)[2];
    assert_eq!((after.0 + 80, after.1 - 80), before);
}

#[test]
fn neighbours_follow_the_strip() {
    let s = strip(3);
    assert_eq!(s.neighbor(1, Dir::Left, AREA), Some(0));
    assert_eq!(s.neighbor(1, Dir::Right, AREA), Some(2));
    assert_eq!((s.neighbor(0, Dir::Left, AREA), s.neighbor(2, Dir::Right, AREA)), (None, None));
    assert_eq!((s.neighbor(1, Dir::Up, AREA), s.neighbor(1, Dir::Down, AREA)), (None, None));
}

#[test]
fn random_operations_keep_invariants() {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    let mut below = move |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    for _ in 0..300 {
        let mut s = Scroll::new(below(120) as f64 / 100.0);
        let area = Rect::new(below(4000) as i32 - 2000, below(500) as i32, below(3000) as i32, below(2000) as i32);
        let mut focus = None;
        for id in 0..80 {
            match below(8) {
                0..=2 => {
                    s.insert(id, focus, area);
                    focus = Some(id);
                }
                3 => drop(s.remove(below(id + 1))),
                4 => focus = Some(below(id + 1)),
                5 => drop(s.resize(below(id + 1), below(800) as i32 - 400, 3, area)),
                6 => drop(s.swap(below(id + 1), below(id + 1))),
                _ => drop(s.cycle_width(below(id + 1), &[0.3, 1.0])),
            }
            s.reveal(focus);
            let (gi, go) = (below(12) as i32, below(30) as i32);
            let r = s.arrange(area, gi, go);
            assert_eq!(r, s.arrange(area, gi, go), "yinelenen yerleşim oynadı");
            for p in r.windows(2) {
                assert!(p[0].1.x + p[0].1.w <= p[1].1.x, "çakışma {r:?}");
            }
            let c = s.cell_rects(area);
            assert!(c.windows(2).all(|p| p[0].1.x + p[0].1.w == p[1].1.x), "delik");
            let (Some(a), Some(b)) = (c.first(), c.last()) else { continue };
            let view = (a.1.w, area.x.max(a.1.x));
            assert!(a.1.x <= view.1 && b.1.x + b.1.w >= a.1.x);
            if let Some((_, f)) = c.iter().find(|c| Some(c.0) == focus) {
                assert!(f.w == 0 || f.x >= area.x - 12 && f.x + f.w <= area.x + area.w + 12, "odak görünmüyor {f:?} {area:?}");
            }
            // Deneme amaçlı ekle + çıkar görünümü bozmaz.
            let was = s.arrange(area, gi, go);
            s.insert(1000, focus, area);
            s.arrange(area, gi, go);
            s.remove(1000);
            assert_eq!(s.arrange(area, gi, go), was);
        }
    }
    for v in [i32::MIN, -1, 0, 1, i32::MAX] {
        let mut s = strip(3);
        let a = Rect::new(v, v, v, v);
        s.resize(1, v, v, a);
        s.arrange(a, v, v);
        s.arrange(a, 0, i32::MAX);
        s.neighbor(1, Dir::Left, a);
    }
}

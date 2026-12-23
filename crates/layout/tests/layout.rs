use jw_layout::*;

const SCREEN: Rect = Rect { x: 0, y: 30, w: 1280, h: 770 };
const DIRS: [Dir; 4] = [Dir::Left, Dir::Right, Dir::Up, Dir::Down];

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
    fn range(&mut self, a: i32, b: i32) -> i32 {
        a + self.below((b - a + 1) as usize) as i32
    }
}

fn layouts() -> [Box<dyn Layout>; 2] {
    [Box::new(Dwindle::new()), Box::new(Master::new())]
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn inside(r: Rect, area: Rect) -> bool {
    r.x >= area.x && r.y >= area.y && r.x + r.w <= area.x + area.w && r.y + r.h <= area.y + area.h && r.w >= 0 && r.h >= 0
}

fn check_disjoint(rects: &[(u64, Rect)], area: Rect) {
    for (i, (_, a)) in rects.iter().enumerate() {
        assert!(inside(*a, area), "{a:?} {area:?}");
        for (_, b) in &rects[i + 1..] {
            let empty = [a.w, a.h, b.w, b.h].contains(&0);
            assert!(empty || !overlaps(*a, *b), "{a:?} {b:?}");
        }
    }
}

fn pixels(rects: &[(u64, Rect)]) -> i64 {
    rects.iter().map(|(_, r)| i64::from(r.w) * i64::from(r.h)).sum()
}

fn far_edge(r: Rect, dir: Dir) -> i32 {
    match dir {
        Dir::Left => r.x,
        Dir::Right => r.x + r.w,
        Dir::Up => r.y,
        Dir::Down => r.y + r.h,
    }
}

fn rect_of(rects: &[(u64, Rect)], win: u64) -> Rect {
    rects.iter().find(|r| r.0 == win).unwrap().1
}

#[test]
fn random_operations_keep_invariants() {
    for seed in 1..=300u64 {
        let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        for mut l in layouts() {
            let mut wins: Vec<u64> = Vec::new();
            let area = if r.below(3) == 0 {
                Rect::new(r.range(-50, 50), r.range(-50, 50), r.range(0, 60), r.range(0, 60))
            } else {
                Rect::new(r.range(-2000, 2000), r.range(-500, 500), r.range(300, 3000), r.range(300, 2000))
            };
            for id in 0..60u64 {
                let pick = |r: &mut Rng, w: &[u64]| if w.is_empty() { 999 } else { w[r.below(w.len())] };
                match r.below(9) {
                    0..=3 if wins.len() < 14 => {
                        let f = pick(&mut r, &wins);
                        l.insert(id, (r.below(4) != 0).then_some(f), area);
                        wins.push(id);
                    }
                    4 => {
                        let w = pick(&mut r, &wins);
                        assert_eq!(l.remove(w), wins.contains(&w));
                        wins.retain(|x| *x != w);
                    }
                    5 => drop(l.toggle_split(pick(&mut r, &wins))),
                    6 => drop(l.swap(pick(&mut r, &wins), pick(&mut r, &wins))),
                    _ => drop(l.resize(pick(&mut r, &wins), r.range(-300, 300), r.range(-300, 300), area)),
                }
                let (gi, go) = (r.range(0, 12), r.range(0, 30));
                let gapped = l.arrange(area, gi, go);
                check_disjoint(&gapped, area);
                let tiled = l.arrange(area, 0, 0);
                check_disjoint(&tiled, area);
                let mut ids = l.windows();
                assert_eq!(ids, tiled.iter().map(|t| t.0).collect::<Vec<_>>());
                ids.sort();
                let mut want = wins.clone();
                want.sort();
                assert_eq!(ids, want);
                if !wins.is_empty() {
                    assert_eq!(pixels(&tiled), i64::from(area.w) * i64::from(area.h), "kayıp piksel");
                }
            }
        }
    }
}

#[test]
fn insert_then_remove_is_identity() {
    for seed in 1..=200u64 {
        let mut r = Rng(seed * 77_777_777_777);
        for mut l in layouts() {
            let n = 1 + r.below(8) as u64;
            for id in 0..n {
                l.insert(id, Some(r.below(8) as u64), SCREEN);
                l.resize(r.below(8) as u64, r.range(-200, 200), r.range(-200, 200), SCREEN);
            }
            let before = l.arrange(SCREEN, 1, 10);
            l.insert(100, Some(r.below(n as usize) as u64), SCREEN);
            assert_eq!(l.windows().len() as u64, n + 1);
            l.insert(100, None, SCREEN);
            assert_eq!(l.windows().len() as u64, n + 1);
            l.remove(100);
            assert_eq!(l.arrange(SCREEN, 1, 10), before);
            assert!(!l.remove(100));
        }
    }
}

#[test]
fn moved_edge_lands_exactly_and_respects_minimum() {
    let mut exact = 0;
    for seed in 1..=400u64 {
        let mut r = Rng(seed * 1_234_567_891);
        for mut l in layouts() {
            let n = 2 + r.below(5) as u64;
            for id in 0..n {
                l.insert(id, id.checked_sub(1), SCREEN);
            }
            for _ in 0..20 {
                let (win, dir) = (r.below(n as usize) as u64, DIRS[r.below(4)]);
                let before = l.arrange(SCREEN, 2, 10);
                let delta = r.range(-80, 80);
                let moved = l.move_edge(win, dir, delta, SCREEN);
                let after = l.arrange(SCREEN, 2, 10);
                if !moved {
                    assert_eq!(before, after);
                    continue;
                }
                assert!(after.iter().all(|(_, r)| r.w >= MIN_SIZE && r.h >= MIN_SIZE), "{after:?}");
                let sign = if matches!(dir, Dir::Left | Dir::Up) { -1 } else { 1 };
                let got = (far_edge(rect_of(&after, win), dir) - far_edge(rect_of(&before, win), dir)) * sign;
                // En küçük boyuta dayanınca kısalır, ama ters yöne gitmez ve aşmaz.
                assert!(got == delta || got.abs() < delta.abs() && got * delta >= 0, "{got} {delta}");
                exact += u32::from(got == delta);
            }
        }
    }
    assert!(exact > 4000, "{exact}");
}

#[test]
fn neighbours_touch_and_exist_unless_at_screen_edge() {
    for seed in 1..=300u64 {
        let mut r = Rng(seed * 987_654_321_123);
        for mut l in layouts() {
            for id in 0..2 + r.below(9) as u64 {
                l.insert(id, Some(r.below(9) as u64), SCREEN);
                l.resize(r.below(9) as u64, r.range(-90, 90), r.range(-90, 90), SCREEN);
            }
            let rects = l.arrange(SCREEN, 0, 0);
            for &(win, a) in &rects {
                for (dir, back) in DIRS.into_iter().zip([Dir::Right, Dir::Left, Dir::Down, Dir::Up]) {
                    let at_edge = far_edge(a, dir) == far_edge(SCREEN, dir);
                    match l.neighbor(win, dir, SCREEN) {
                        None => assert!(at_edge),
                        Some(n) => {
                            assert!(!at_edge && n != win);
                            assert_eq!(far_edge(rect_of(&rects, n), back), far_edge(a, dir));
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn dwindle_shape_and_gaps() {
    let mut d = Dwindle::new();
    let area = Rect::new(0, 0, 1000, 600);
    for id in 1..=3 {
        d.insert(id, Some(id - 1), area);
    }
    // 1 solda; 2 ve 3 sağ yarıda üst üste (500x600 dikey bölünür).
    assert_eq!(
        d.arrange(area, 0, 0),
        [(1, Rect::new(0, 0, 500, 600)), (2, Rect::new(500, 0, 500, 300)), (3, Rect::new(500, 300, 500, 300))]
    );
    // Kenarda gaps_out, arada 2 * gaps_in.
    assert_eq!(
        d.arrange(area, 1, 10),
        [(1, Rect::new(10, 10, 489, 580)), (2, Rect::new(501, 10, 489, 289)), (3, Rect::new(501, 301, 489, 289))]
    );
    // gaps_out < gaps_in de aynı kurala uyar.
    assert_eq!(d.arrange(area, 10, 0)[0].1, Rect::new(0, 0, 490, 600));
    assert_eq!(d.neighbor(1, Dir::Right, area), Some(2));
    assert_eq!(d.neighbor(3, Dir::Left, area), Some(1));
    assert_eq!(d.neighbor(1, Dir::Left, area), None);
    assert!(d.toggle_split(3));
    assert_eq!(d.arrange(area, 0, 0)[2].1, Rect::new(750, 0, 250, 600));
    assert!(d.swap(1, 3) && !d.swap(1, 42));
    assert_eq!(d.windows(), [3, 2, 1]);
    // Yön korunur: alan dikleşse de bölünme aynı kalır.
    assert_eq!(d.arrange(Rect::new(0, 0, 300, 900), 0, 0)[0].1, Rect::new(0, 0, 150, 900));
}

#[test]
fn master_shape() {
    let mut m = Master::new();
    let area = Rect::new(0, 0, 1000, 600);
    for id in 1..=3 {
        m.insert(id, None, area);
    }
    assert_eq!(
        m.arrange(area, 0, 0),
        [(3, Rect::new(0, 0, 550, 600)), (2, Rect::new(550, 0, 450, 300)), (1, Rect::new(550, 300, 450, 300))]
    );
    assert!(m.move_edge(2, Dir::Down, 50, area));
    assert!(!m.move_edge(2, Dir::Up, 50, area));
    assert!(m.move_edge(1, Dir::Left, 50, area));
    assert_eq!(m.arrange(area, 0, 0)[1].1, Rect::new(500, 0, 500, 350));
}

#[test]
fn extreme_inputs() {
    let ends = [i32::MIN, -1, 0, 1, 7, i32::MAX];
    for mut l in layouts() {
        for id in 0..40 {
            l.insert(id, None, Rect::new(i32::MAX, i32::MIN, i32::MAX, i32::MAX));
        }
        for a in ends {
            for b in ends {
                for c in ends {
                    let area = Rect::new(a, b, c, b);
                    l.arrange(area, a, b);
                    l.arrange(area, c, a);
                    l.move_edge(3, DIRS[(a as usize ^ b as usize) % 4], c, area);
                    l.resize(5, a, b, area);
                    l.neighbor(3, Dir::Left, area);
                    neighbor(&[(1, area), (2, Rect::new(c, c, c, c)), (3, Rect::new(b, a, c, a))], 1, Dir::Down);
                }
            }
        }
        assert_eq!(l.arrange(SCREEN, 0, 0).len(), 40);
    }
    // Derin ağaç yığını taşırmaz.
    let mut d = Dwindle::new();
    for id in 0..3000 {
        d.insert(id, None, SCREEN);
    }
    assert_eq!(pixels(&d.arrange(SCREEN, 0, 0)), 1280 * 770);
}

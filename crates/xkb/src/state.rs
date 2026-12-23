//! Klavye durumu: libxkbcommon'ın `xkb_state` filtre modelinin karşılığı.
//!
//! Her basılı değiştirici tuş bir "filtre" bırakır; tuş bırakıldığında yaptığını geri alan odur.
//! Böylece iki Shift'ten biri bırakılınca Shift düşmez, düzey değişse bile doğru eylem geri alınır.

use std::rc::Rc;

use crate::parse::{Action, Key, KeymapData, OutOfRange, Which};
use crate::{Keymap, Leds, ModMask, Mods, keysym};

const LOCK: u32 = 1 << 1;

#[derive(Clone, Copy, Debug, PartialEq)]
enum LatchState {
    /// Latch tuşu basılı, araya başka tuş girmedi.
    KeyDown,
    /// Bırakıldı; sıradaki tuşu bekliyor.
    Pending,
    /// Araya tuş girdi: sıradan bir değiştirici gibi davranır.
    Broken,
}

#[derive(Clone, Debug)]
struct Filter {
    key: usize,
    refs: u32,
    kind: Kind,
}

#[derive(Clone, Debug)]
enum Kind {
    Set { mask: u32, clear_locks: bool },
    Lock { mask: u32, already: u32, unlock: bool },
    Latch { mask: u32, clear_locks: bool, to_lock: bool, state: LatchState },
    SetGroup { previous: i32, clear_locks: bool },
    LockGroup,
    LatchGroup { group: i32, absolute: bool, delta: i32, clear_locks: bool, to_lock: bool, state: LatchState },
}

enum Flow {
    Consume,
    Continue,
}

pub struct State {
    map: Rc<KeymapData>,
    filters: Vec<Filter>,
    /// Her gerçek değiştirici için basılı tuş sayısı.
    counts: [u32; 32],
    base: u32,
    latched: u32,
    locked: u32,
    base_group: i32,
    latched_group: i32,
    locked_group: i32,
    set: u32,
    clear: u32,
    group: usize,
}

impl State {
    pub fn new(keymap: &Keymap) -> State {
        State {
            map: Rc::clone(&keymap.data),
            filters: Vec::new(),
            counts: [0; 32],
            base: 0,
            latched: 0,
            locked: 0,
            base_group: 0,
            latched_group: 0,
            locked_group: 0,
            set: 0,
            clear: 0,
            group: 0,
        }
    }

    /// Tuşu işler; `wl_keyboard.modifiers` göndermek gerekiyorsa `true`. Bu basışın keysym'i,
    /// `key` çağrılmadan önce sorulmalıdır.
    pub fn key(&mut self, code_evdev: u32, pressed: bool) -> bool {
        let before = self.mods();
        let code = xkb_code(code_evdev);
        self.set = 0;
        self.clear = 0;
        let actions = match self.map.keys.get(code) {
            Some(key) => self.level(key).map(|l| l.actions.clone()).unwrap_or_default(),
            None => return false,
        };
        let mut consumed = false;
        let mut i = 0;
        while i < self.filters.len() {
            let mut f = self.filters[i].clone();
            let (flow, keep) = self.run_filter(&mut f, code, pressed, &actions);
            consumed |= matches!(flow, Flow::Consume);
            if keep {
                self.filters[i] = f;
                i += 1;
            } else {
                self.filters.remove(i);
            }
        }
        if pressed && !consumed {
            for action in actions {
                self.start(code, action);
            }
        }
        for bit in 0..32 {
            let mask = 1 << bit;
            if self.set & mask != 0 {
                self.counts[bit] = self.counts[bit].saturating_add(1);
                self.base |= mask;
            }
            if self.clear & mask != 0 {
                self.counts[bit] = self.counts[bit].saturating_sub(1);
                if self.counts[bit] == 0 {
                    self.base &= !mask;
                }
            }
        }
        self.update_group();
        self.mods() != before
    }

    fn update_group(&mut self) {
        let n = self.map.num_groups.max(1) as i32;
        self.locked_group = self.locked_group.rem_euclid(n);
        // Toplam alanlar sınırlı kalsın diye ayrı ayrı sarılmaz; taşma yalnızca bozuk keymap'te olur.
        let sum = self.base_group.saturating_add(self.latched_group).saturating_add(self.locked_group);
        self.group = sum.rem_euclid(n) as usize;
    }

    fn start(&mut self, key: usize, action: Action) {
        let kind = match action {
            Action::SetMods { mask, clear_locks } => {
                self.set |= mask;
                Kind::Set { mask, clear_locks }
            }
            Action::LockMods { mask, lock, unlock } => {
                let already = self.locked & mask;
                self.set |= mask;
                if lock {
                    self.locked |= mask;
                }
                Kind::Lock { mask, already, unlock }
            }
            Action::LatchMods { mask, clear_locks, latch_to_lock } => {
                self.set |= mask;
                Kind::Latch { mask, clear_locks, to_lock: latch_to_lock, state: LatchState::KeyDown }
            }
            Action::SetGroup { group, absolute, clear_locks } => {
                let previous = self.base_group;
                self.base_group = if absolute { group } else { previous.saturating_add(group) };
                Kind::SetGroup { previous, clear_locks }
            }
            Action::LockGroup { group, absolute } => {
                self.locked_group = if absolute { group } else { self.locked_group.saturating_add(group) };
                Kind::LockGroup
            }
            Action::LatchGroup { group, absolute, clear_locks, latch_to_lock } => {
                let delta = if absolute { group.saturating_sub(self.base_group) } else { group };
                self.base_group = self.base_group.saturating_add(delta);
                Kind::LatchGroup { group, absolute, delta, clear_locks, to_lock: latch_to_lock, state: LatchState::KeyDown }
            }
            Action::Other(_) => return,
        };
        self.filters.push(Filter { key, refs: 1, kind });
    }

    /// Dönüş: olay tüketildi mi, filtre yaşamaya devam ediyor mu.
    fn run_filter(&mut self, f: &mut Filter, key: usize, down: bool, actions: &[Action]) -> (Flow, bool) {
        let latch = match &f.kind {
            Kind::Latch { state, .. } | Kind::LatchGroup { state, .. } => Some(*state),
            _ => None,
        };
        if let Some(state) = latch {
            return self.run_latch(f, state, key, down, actions);
        }
        if f.key != key {
            // Araya giren tuş: Shift+harf, kilitli Shift'i açmamalı.
            if let Kind::Set { clear_locks, .. } | Kind::SetGroup { clear_locks, .. } = &mut f.kind {
                *clear_locks = false;
            }
            return (Flow::Continue, true);
        }
        if down {
            f.refs = f.refs.saturating_add(1);
            return (Flow::Consume, true);
        }
        f.refs -= 1;
        if f.refs > 0 {
            return (Flow::Consume, true);
        }
        match f.kind {
            Kind::Set { mask, clear_locks } => {
                self.clear |= mask;
                if clear_locks {
                    self.locked &= !mask;
                }
            }
            Kind::Lock { mask, already, unlock } => {
                self.clear |= mask;
                if unlock {
                    self.locked &= !already;
                }
            }
            Kind::SetGroup { previous, clear_locks } => {
                self.base_group = previous;
                if clear_locks {
                    self.locked_group = 0;
                }
            }
            _ => {}
        }
        (Flow::Continue, false)
    }

    fn run_latch(&mut self, f: &mut Filter, state: LatchState, key: usize, down: bool, actions: &[Action]) -> (Flow, bool) {
        let mut next = state;
        if down && state == LatchState::Pending {
            // Aynı latch yeniden basıldı: kilide ya da düz basılıya yükselt. Grup latch'i latchToLock
            // yoksa yükseltilmez; altta yeni bir latch filtresi başlar (libxkbcommon da böyle).
            for a in actions {
                match (&f.kind, *a) {
                    (
                        &Kind::Latch { mask, clear_locks, to_lock, .. },
                        Action::LatchMods { mask: m, clear_locks: c, latch_to_lock: t },
                    ) if (mask, clear_locks, to_lock) == (m, c, t) => {
                        self.latched &= !mask;
                        self.set |= mask;
                        f.kind = if to_lock {
                            let already = self.locked & mask;
                            self.locked |= mask;
                            Kind::Lock { mask, already, unlock: true }
                        } else {
                            Kind::Set { mask, clear_locks }
                        };
                        (f.key, f.refs) = (key, 1);
                        return (Flow::Consume, true);
                    }
                    (
                        &Kind::LatchGroup { group, absolute, delta, clear_locks, to_lock, .. },
                        Action::LatchGroup { group: g, absolute: a, clear_locks: c, latch_to_lock: t },
                    ) if to_lock && group != 0 && (group, absolute, clear_locks, to_lock) == (g, a, c, t) => {
                        self.latched_group = self.latched_group.saturating_sub(delta);
                        self.locked_group = if absolute { group } else { self.locked_group.saturating_add(group) };
                        f.kind = Kind::LockGroup;
                        (f.key, f.refs) = (key, 1);
                        return (Flow::Consume, true);
                    }
                    _ => {}
                }
            }
            if actions.is_empty() || actions.iter().any(|a| matches!(a, Action::Other(true))) {
                match f.kind {
                    Kind::Latch { mask, .. } => self.latched &= !mask,
                    Kind::LatchGroup { delta, .. } => self.latched_group = self.latched_group.saturating_sub(delta),
                    _ => {}
                }
                return (Flow::Continue, false);
            }
        } else if !down && key == f.key && state != LatchState::Pending {
            match f.kind {
                Kind::Latch { mask, clear_locks, .. } => {
                    self.clear |= mask;
                    let locked = clear_locks && self.locked & mask == mask;
                    if state == LatchState::Broken || locked {
                        self.locked &= !if locked { mask } else { 0 };
                        return (Flow::Continue, false);
                    }
                    self.latched |= mask;
                }
                Kind::LatchGroup { delta, clear_locks, .. } => {
                    self.base_group = self.base_group.saturating_sub(delta);
                    let locked = clear_locks && self.locked_group != 0;
                    if state == LatchState::Broken || locked {
                        if locked {
                            self.locked_group = 0;
                        }
                        return (Flow::Continue, false);
                    }
                    self.latched_group = self.latched_group.saturating_add(delta);
                }
                _ => {}
            }
            next = LatchState::Pending;
        } else if down && state == LatchState::KeyDown {
            next = LatchState::Broken;
        }
        if let Kind::Latch { state, .. } | Kind::LatchGroup { state, .. } = &mut f.kind {
            *state = next;
        }
        (Flow::Continue, true)
    }

    /// `wl_keyboard.modifiers` değerleri; `group` etkin (sarılmış) düzendir.
    pub fn mods(&self) -> Mods {
        Mods { depressed: self.base, latched: self.latched, locked: self.locked, group: self.group as u32 }
    }

    fn effective(&self) -> u32 {
        self.base | self.latched | self.locked
    }

    fn group_of<'k>(&self, key: &'k Key) -> Option<&'k crate::parse::Group> {
        let n = key.groups.len();
        let last = n.checked_sub(1)?;
        let g = match key.out_of_range {
            _ if self.group < n => self.group,
            OutOfRange::Wrap => self.group % n,
            OutOfRange::Clamp => last,
            OutOfRange::Redirect(g) => if g < n { g } else { 0 },
        };
        key.groups.get(g)
    }

    fn level<'k>(&self, key: &'k Key) -> Option<&'k crate::parse::Level> {
        let group = self.group_of(key)?;
        let ty = self.map.types.get(group.ty)?;
        let active = self.effective() & ty.mask;
        let level = ty.entries.iter().find(|e| e.mask == active).map_or(0, |e| e.level);
        group.levels.get(level)
    }

    /// Etkin değiştiriciler ve düzenle tuşun keysym'i; yoksa 0 (NoSymbol).
    pub fn keysym(&self, code_evdev: u32) -> u32 {
        let Some(key) = self.map.keys.get(xkb_code(code_evdev)) else { return 0 };
        let Some([sym]) = self.level(key).map(|l| l.syms.as_slice()) else { return 0 };
        // Tuş tipinin tüketmediği Caps Lock, sonucu büyük harfe çevirir.
        let consumed = self.group_of(key).and_then(|g| self.map.types.get(g.ty)).map_or(0, |ty| {
            let active = self.effective() & ty.mask;
            let keep = ty.entries.iter().find(|e| e.mask == active).map_or(0, |e| e.preserve);
            ty.mask & !keep
        });
        if self.effective() & LOCK != 0 && consumed & LOCK == 0 { keysym::to_upper(*sym) } else { *sym }
    }

    /// Etkin düzende, hiçbir değiştirici yokmuş gibi (1. düzey). Kısayol eşleştirmesi bunu kullanır.
    pub fn base_keysym(&self, code_evdev: u32) -> u32 {
        let key = self.map.keys.get(xkb_code(code_evdev));
        match key.and_then(|k| self.group_of(k)).and_then(|g| g.levels.first()).map(|l| l.syms.as_slice()) {
            Some([sym]) => *sym,
            _ => 0,
        }
    }

    /// Verilen değiştiricilerin hepsi etkin mi (basılı, latched ya da locked).
    pub fn active(&self, mask: ModMask) -> bool {
        self.mod_mask().contains(mask)
    }

    /// Etkin SHIFT/CTRL/ALT/SUPER kümesi; Caps/Num Lock ve AltGr dahil değildir.
    pub fn mod_mask(&self) -> ModMask {
        let eff = self.effective();
        let mut m = eff & (ModMask::SHIFT.0 | ModMask::CTRL.0);
        for (real, flag) in [(self.map.alt, ModMask::ALT), (self.map.super_, ModMask::SUPER)] {
            if eff & real != 0 {
                m |= flag.0;
            }
        }
        ModMask(m)
    }

    pub fn leds(&self) -> Leds {
        let lit = |name: &str| {
            self.map.indicators.iter().filter(|i| i.name == name).any(|i| {
                let mods = match i.which {
                    Which::Effective => self.effective(),
                    Which::Depressed => self.base,
                    Which::Latched => self.latched,
                    Which::Locked => self.locked,
                };
                mods & i.mask != 0 || i.groups >> self.group.min(31) & 1 != 0
            })
        };
        Leds { caps: lit("Caps Lock"), num: lit("Num Lock"), scroll: lit("Scroll Lock") }
    }

    /// Kilitli değiştiricileri ayarlar: keymap değişince Caps/Num Lock'u taşımak
    /// (`new.set_locked(old.mods().locked)`) ya da açılışta Num Lock'u açmak için.
    pub fn set_locked(&mut self, mask: u32) {
        self.locked = mask & 0xff;
    }
}

fn xkb_code(evdev: u32) -> usize {
    evdev.saturating_add(8) as usize
}

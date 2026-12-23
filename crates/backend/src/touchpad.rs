//! Çoklu dokunma (protokol B) touchpad durum makinesi.
//!
//! Saf mantık: ham evdev olayları girer, [`BackendEvent`] çıkar; saat ve fd yoktur. Uzunluklar
//! milimetre, zamanlar mikrosaniyedir.

use crate::accel::{TOUCHPAD_PX_PER_MM, Velocity, touchpad_gain};
use crate::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, BackendEvent, InputConfig, ScrollSource};

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_ABS: u16 = 3;
pub const ABS_MT_SLOT: u16 = 0x2f;
pub const ABS_MT_POSITION_X: u16 = 0x35;
pub const ABS_MT_POSITION_Y: u16 = 0x36;
pub const ABS_MT_TOOL_TYPE: u16 = 0x37;
pub const ABS_MT_TRACKING_ID: u16 = 0x39;
const MT_TOOL_PALM: i32 = 2;

const MS: u64 = 1000;
const TAP_TIME: u64 = 180 * MS;
/// Çok parmak aynı anda inip kalkmaz.
const TAP_TIME_MULTI: u64 = 250 * MS;
const TAP_MOVE: f64 = 1.3;
/// Yeni dokunuşta işaretçinin titrememesi için tutma yarıçapı; TAP_TIME sonra kalkar.
const TOUCH_HOLD: f64 = 0.8;
/// Fiziksel tıklama parmağı kaydırır; bu kadar oynayana dek işaretçi sabit.
const CLICK_HOLD: f64 = 1.5;
/// Çok parmaklı hareketten sonra kalan son parmak.
const LIFT_HOLD: f64 = 2.0;
const GESTURE_MOVE: f64 = 1.2;
const PINCH_MOVE: f64 = 2.0;
const EDGE_MM: f64 = 8.0;
const THUMB_GAP: f64 = 20.0;
const JUMP_MM: f64 = 20.0;
const DWT_SHORT: u64 = 200 * MS;
const DWT_LONG: u64 = 500 * MS;
const MAX_SLOTS: usize = 16;

/// absinfo'dan çıkarılan geometri.
#[derive(Clone, Debug)]
pub struct Geometry {
    pub min_x: i32,
    pub max_x: i32,
    pub min_y: i32,
    pub max_y: i32,
    /// birim/mm; 0 = bilinmiyor
    pub res_x: i32,
    pub res_y: i32,
    pub slots: usize,
    /// INPUT_PROP_BUTTONPAD: tek fiziksel düğme, parmak sayısı düğmeyi belirler.
    pub clickpad: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Live,
    /// Yan kenarda başladı; içeri girene dek yok sayılır.
    Edge,
    /// Altta dinlenen başparmak; yalnızca sayılmaz.
    Thumb,
    /// Yazarken indi; yazma bitince canlanabilir.
    Typing,
    Palm,
}

#[derive(Clone, Copy, Debug)]
struct Touch {
    id: i32,
    raw_x: i32,
    raw_y: i32,
    palm_tool: bool,
    fresh: bool,
    kind: Kind,
    x: f64,
    y: f64,
    /// Bir önceki karedeki yer.
    px: f64,
    py: f64,
    /// Dokunuşun başladığı yer/zaman.
    sx: f64,
    sy: f64,
    t0: u64,
    /// Hareketin (jest) başladığı yer.
    gx: f64,
    gy: f64,
    /// İşaretçi tutma: merkez, yarıçap, bitiş.
    hold: Option<(f64, f64, f64, u64)>,
}

impl Touch {
    const NONE: Touch = Touch {
        id: -1,
        raw_x: 0,
        raw_y: 0,
        palm_tool: false,
        fresh: false,
        kind: Kind::Palm,
        x: 0.0,
        y: 0.0,
        px: 0.0,
        py: 0.0,
        sx: 0.0,
        sy: 0.0,
        t0: 0,
        gx: 0.0,
        gy: 0.0,
        hold: None,
    };
    fn live(&self) -> bool {
        self.id >= 0 && self.kind == Kind::Live
    }
    fn moved(&self) -> f64 {
        (self.x - self.sx).hypot(self.y - self.sy)
    }
    fn delta(&self) -> (f64, f64) {
        let d = (self.x - self.px, self.y - self.py);
        // Denetleyici parmakları karıştırdığında oluşan sıçramalar hareket değildir.
        if d.0.hypot(d.1) > JUMP_MM { (0.0, 0.0) } else { d }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tap {
    Idle,
    Touching { t0: u64, max: usize },
    /// Sol düğme basılı gönderildi; süre dolunca bırakılır, yeni dokunuş sürükleme başlatır.
    Tapped { deadline: u64 },
    DragOrDouble { t0: u64 },
    Dragging,
    /// Bu dokunuş dizisi artık tap olamaz.
    Dead,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lock {
    Free,
    X,
    Y,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    None,
    Pointer,
    Undecided,
    Scroll { lock: Lock, ax: f64, ay: f64 },
    Swipe,
    Pinch { spread0: f64, angle: f64 },
    /// Jest bitti, kalan parmakların kalkması bekleniyor.
    Drain,
}

pub struct Touchpad {
    geo: Geometry,
    res: (f64, f64),
    size: (f64, f64),
    cfg: InputConfig,
    touches: Vec<Touch>,
    slot: usize,
    /// Bu karede gelen düğme değişiklikleri.
    pending_buttons: Vec<(u32, bool)>,
    /// Basılı fiziksel düğmeler: (donanım kodu, gönderilen kod)
    pressed: Vec<(u32, u32)>,
    tap: Tap,
    gesture: Gesture,
    /// Son karedeki canlı yuvalar (bit maskesi).
    set: u32,
    forced: bool,
    vel: Velocity,
    last_key: u64,
    dwt_until: u64,
}

impl Touchpad {
    pub fn new(geo: Geometry, cfg: &InputConfig) -> Touchpad {
        let span = |min: i32, max: i32| (max as i64 - min as i64).max(1) as f64;
        let (w, h) = (span(geo.min_x, geo.max_x), span(geo.min_y, geo.max_y));
        // Çözünürlük yoksa tipik bir touchpad boyutu varsay.
        let rx = if geo.res_x > 0 { geo.res_x as f64 } else { w / 100.0 };
        let ry = if geo.res_y > 0 { geo.res_y as f64 } else { h / 60.0 };
        Touchpad {
            res: (rx, ry),
            size: (w / rx, h / ry),
            touches: vec![Touch::NONE; geo.slots.clamp(1, MAX_SLOTS)],
            geo,
            cfg: cfg.clone(),
            slot: 0,
            pending_buttons: Vec::new(),
            pressed: Vec::new(),
            tap: Tap::Idle,
            gesture: Gesture::None,
            set: 0,
            forced: false,
            vel: Velocity::default(),
            last_key: 0,
            dwt_until: 0,
        }
    }

    pub fn set_config(&mut self, cfg: &InputConfig) {
        self.cfg = cfg.clone();
    }

    pub fn set_current_slot(&mut self, slot: i32) {
        self.slot = usize::try_from(slot).unwrap_or(usize::MAX);
    }

    /// Bir ham olay. SYN_REPORT'ta [`Touchpad::frame`] çağrılmalıdır.
    pub fn event(&mut self, ty: u16, code: u16, value: i32) {
        match (ty, code) {
            (EV_ABS, ABS_MT_SLOT) => self.set_current_slot(value),
            (EV_ABS, _) => {
                let Some(t) = self.touches.get_mut(self.slot) else { return };
                match code {
                    ABS_MT_TRACKING_ID => {
                        if value >= 0 && value != t.id {
                            t.fresh = true;
                            t.palm_tool = false;
                        }
                        t.id = value.max(-1);
                    }
                    ABS_MT_POSITION_X => t.raw_x = value,
                    ABS_MT_POSITION_Y => t.raw_y = value,
                    ABS_MT_TOOL_TYPE => t.palm_tool = value == MT_TOOL_PALM,
                    _ => {}
                }
            }
            (EV_KEY, 0x110..=0x117) if value != 2 => {
                self.pending_buttons.push((code as u32, value != 0));
            }
            _ => {}
        }
    }

    /// SYN_DROPPED sonrası çekirdekten okunan yuva durumu.
    pub fn sync_slot(&mut self, slot: usize, id: i32, x: i32, y: i32, palm: bool) {
        if let Some(t) = self.touches.get_mut(slot) {
            if id >= 0 && id != t.id {
                t.fresh = true;
            }
            (t.id, t.raw_x, t.raw_y, t.palm_tool) = (id.max(-1), x, y, palm);
        }
    }

    /// Klavyede yazı tuşuna basıldı.
    pub fn typing(&mut self, time: u64) {
        if !self.cfg.disable_while_typing {
            return;
        }
        let repeated = self.last_key != 0 && time.saturating_sub(self.last_key) < DWT_LONG;
        self.last_key = time;
        self.dwt_until = time + if repeated { DWT_LONG } else { DWT_SHORT };
    }

    /// Zaman aşımı gerekiyorsa mutlak zamanı.
    pub fn deadline(&self) -> Option<u64> {
        match self.tap {
            Tap::Tapped { deadline } => Some(deadline),
            _ => None,
        }
    }

    pub fn timeout(&mut self, now: u64, out: &mut Vec<BackendEvent>) {
        if let Tap::Tapped { deadline } = self.tap {
            if now >= deadline {
                button(out, now, BTN_LEFT, false);
                self.tap = Tap::Idle;
            }
        }
    }

    /// Cihaz gitti ya da oturum duraklatıldı: süren her şeyi kapat.
    pub fn reset(&mut self, now: u64, out: &mut Vec<BackendEvent>) {
        self.end_gesture(now, true, out);
        if self.tap_holds_button() {
            button(out, now, BTN_LEFT, false);
        }
        for (_, code) in std::mem::take(&mut self.pressed) {
            button(out, now, code, false);
        }
        self.touches.fill(Touch::NONE);
        self.pending_buttons.clear();
        self.tap = Tap::Idle;
        self.gesture = Gesture::None;
        self.set = 0;
        self.forced = false;
        self.vel.reset();
    }

    fn tap_holds_button(&self) -> bool {
        matches!(self.tap, Tap::Tapped { .. } | Tap::DragOrDouble { .. } | Tap::Dragging)
    }

    /// Bir SYN_REPORT karesini işle.
    pub fn frame(&mut self, now: u64, out: &mut Vec<BackendEvent>) {
        self.timeout(now, out);
        self.update_touches(now);
        let live: Vec<usize> = (0..self.touches.len()).filter(|&i| self.touches[i].live()).collect();
        self.run_buttons(now, &live, out);
        self.run_tap(now, &live, out);
        self.run_gesture(now, &live, out);
        for t in &mut self.touches {
            (t.px, t.py) = (t.x, t.y);
            t.fresh = false;
        }
    }

    fn update_touches(&mut self, now: u64) {
        let (w, h) = self.size;
        let edge = EDGE_MM.min(w * 0.08);
        let typing = self.cfg.disable_while_typing && now < self.dwt_until;
        let busy = !self.pressed.is_empty() || self.tap == Tap::Dragging;
        let had_live = self.touches.iter().any(|t| t.live() && !t.fresh);
        let mut killed = false;
        for t in &mut self.touches {
            if t.id < 0 {
                continue;
            }
            t.x = (t.raw_x as f64 - self.geo.min_x as f64) / self.res.0;
            t.y = (t.raw_y as f64 - self.geo.min_y as f64) / self.res.1;
            let in_edge = t.x < edge || t.x > w - edge;
            if t.fresh {
                (t.px, t.py, t.sx, t.sy, t.gx, t.gy) = (t.x, t.y, t.x, t.y, t.x, t.y);
                t.t0 = now;
                t.kind = if typing {
                    Kind::Typing
                } else if in_edge && !had_live {
                    Kind::Edge
                } else {
                    Kind::Live
                };
                t.hold = (self.cfg.tap && t.kind == Kind::Live).then_some((t.x, t.y, TOUCH_HOLD, now + TAP_TIME));
            }
            let revive = match t.kind {
                Kind::Edge => !in_edge || had_live,
                // Son tuştan sonra inen parmak, yazma bitince işe yarar.
                Kind::Typing => !typing && t.t0 > self.last_key,
                _ => false,
            };
            if revive {
                t.kind = Kind::Live;
                (t.px, t.py, t.gx, t.gy) = (t.x, t.y, t.x, t.y);
            }
            if t.kind == Kind::Live && typing && !busy {
                t.kind = Kind::Typing;
                killed = true;
            }
            if t.palm_tool {
                killed |= t.kind == Kind::Live;
                t.kind = Kind::Palm;
            }
        }
        // Başparmak: alt bölgede neredeyse hareketsiz duruyor ve başka bir parmak epey yukarıda.
        let top = self.touches.iter().filter(|t| t.live()).map(|t| t.y).fold(f64::MAX, f64::min);
        for t in &mut self.touches {
            if t.live() && t.y > h * 0.8 && t.y - top > THUMB_GAP && t.moved() < TAP_MOVE {
                t.kind = Kind::Thumb;
            }
        }
        // Yok sayılan bir parmak "kalkmış" gibi görünüp tap üretmesin.
        if killed && !self.tap_holds_button() {
            self.tap = Tap::Dead;
        }
    }

    /// Tıklama anındaki parmak sayısından düğme.
    fn click_code(&self, live: &[usize]) -> u32 {
        let n = match live {
            [a, b] => {
                let (a, b) = (&self.touches[*a], &self.touches[*b]);
                // Çok uzak iki dokunuş: biri büyük olasılıkla tutan başparmaktır.
                if (a.x - b.x).abs() > 40.0 || (a.y - b.y).abs() > 30.0 { 1 } else { 2 }
            }
            l => l.len(),
        };
        finger_button(n)
    }

    fn run_buttons(&mut self, now: u64, live: &[usize], out: &mut Vec<BackendEvent>) {
        for (hw, down) in std::mem::take(&mut self.pending_buttons) {
            if down {
                if self.pressed.iter().any(|p| p.0 == hw) {
                    continue;
                }
                if self.tap_holds_button() {
                    button(out, now, BTN_LEFT, false);
                }
                self.tap = Tap::Dead;
                let code = if self.geo.clickpad && hw == BTN_LEFT { self.click_code(live) } else { hw };
                self.pressed.push((hw, code));
                if self.geo.clickpad {
                    for t in &mut self.touches {
                        t.hold = Some((t.x, t.y, CLICK_HOLD, u64::MAX));
                    }
                }
                button(out, now, code, true);
            } else if let Some(i) = self.pressed.iter().position(|p| p.0 == hw) {
                let (_, code) = self.pressed.remove(i);
                button(out, now, code, false);
            }
        }
    }

    fn run_tap(&mut self, now: u64, live: &[usize], out: &mut Vec<BackendEvent>) {
        let n = live.len();
        let moved = live.iter().any(|&i| self.touches[i].moved() > TAP_MOVE);
        let first = live.iter().map(|&i| self.touches[i].t0).min().unwrap_or(now);
        if !self.cfg.tap {
            if self.tap_holds_button() {
                button(out, now, BTN_LEFT, false);
            }
            self.tap = Tap::Idle;
            return;
        }
        // Fiziksel düğme basılıyken tap aynı düğmeyi ikinci kez basardı.
        if !self.pressed.is_empty() {
            self.tap = if n == 0 { Tap::Idle } else { Tap::Dead };
            return;
        }
        // Tapped/DragOrDouble'dan sıradan dokunuşa dönüş aynı karede sürebilsin.
        if let Tap::Tapped { .. } | Tap::DragOrDouble { .. } = self.tap {
            if n > 1 {
                button(out, now, BTN_LEFT, false);
                self.tap = Tap::Idle;
            }
        }
        self.tap = match self.tap {
            Tap::Idle if n == 0 => Tap::Idle,
            Tap::Idle if moved => Tap::Dead,
            Tap::Idle => Tap::Touching { t0: first, max: n },
            Tap::Touching { t0, max } => {
                let max = max.max(n);
                let limit = if max > 1 { TAP_TIME_MULTI } else { TAP_TIME };
                if moved || now - t0 > limit || max > 3 {
                    if n == 0 { Tap::Idle } else { Tap::Dead }
                } else if n > 0 {
                    Tap::Touching { t0, max }
                } else {
                    let code = finger_button(max);
                    button(out, now, code, true);
                    if code == BTN_LEFT {
                        Tap::Tapped { deadline: now + TAP_TIME }
                    } else {
                        button(out, now, code, false);
                        Tap::Idle
                    }
                }
            }
            Tap::Tapped { deadline } if n == 0 => Tap::Tapped { deadline },
            Tap::Tapped { .. } => Tap::DragOrDouble { t0: now },
            Tap::DragOrDouble { t0 } if n == 0 => {
                button(out, now, BTN_LEFT, false);
                if now - t0 > TAP_TIME {
                    Tap::Idle
                } else {
                    button(out, now, BTN_LEFT, true);
                    Tap::Tapped { deadline: now + TAP_TIME }
                }
            }
            Tap::DragOrDouble { t0 } if moved || now - t0 > TAP_TIME => Tap::Dragging,
            Tap::Dragging if n == 0 => {
                button(out, now, BTN_LEFT, false);
                Tap::Idle
            }
            Tap::Dead if n == 0 => Tap::Idle,
            s => s,
        };
    }

    fn end_gesture(&mut self, now: u64, cancelled: bool, out: &mut Vec<BackendEvent>) {
        let time = ms(now);
        match self.gesture {
            Gesture::Scroll { .. } => out.push(BackendEvent::Scroll {
                time,
                source: ScrollSource::Finger,
                dx: 0.0,
                dy: 0.0,
                v120: (0, 0),
                stop: true,
            }),
            Gesture::Swipe => out.push(BackendEvent::SwipeEnd { time, cancelled }),
            Gesture::Pinch { .. } => out.push(BackendEvent::PinchEnd { time, cancelled }),
            _ => {}
        }
    }

    /// Parmakların merkeze ortalama uzaklığı ve ilk iki parmağın açısı.
    fn spread(&self, live: &[usize], at: impl Fn(&Touch) -> (f64, f64)) -> (f64, f64) {
        let p: Vec<(f64, f64)> = live.iter().map(|&i| at(&self.touches[i])).collect();
        let n = p.len().max(1) as f64;
        let c = p.iter().fold((0.0, 0.0), |a, b| (a.0 + b.0 / n, a.1 + b.1 / n));
        let r = p.iter().map(|q| (q.0 - c.0).hypot(q.1 - c.1)).sum::<f64>() / n;
        let angle = if p.len() >= 2 { (p[1].1 - p[0].1).atan2(p[1].0 - p[0].0).to_degrees() } else { 0.0 };
        (r, angle)
    }

    fn run_gesture(&mut self, now: u64, live: &[usize], out: &mut Vec<BackendEvent>) {
        let n = live.len();
        let set = live.iter().fold(0u32, |m, &i| m | 1 << i);
        let forced = !self.pressed.is_empty() || matches!(self.tap, Tap::DragOrDouble { .. } | Tap::Dragging);
        let fresh = live.iter().any(|&i| self.touches[i].fresh);
        if set != self.set || forced != self.forced || fresh {
            let old_n = self.set.count_ones() as usize;
            self.end_gesture(now, n > old_n || (forced && !self.forced), out);
            let was_multi = matches!(self.gesture, Gesture::Swipe | Gesture::Pinch { .. } | Gesture::Drain);
            for &i in live {
                let t = &mut self.touches[i];
                (t.gx, t.gy) = (t.x, t.y);
                if n == 1 && old_n > 1 && !forced {
                    t.hold = Some((t.x, t.y, LIFT_HOLD, now + 300 * MS));
                }
            }
            self.vel.reset();
            self.gesture = match n {
                0 => Gesture::None,
                _ if forced => Gesture::Pointer,
                _ if was_multi && n < old_n => Gesture::Drain,
                1 => Gesture::Pointer,
                _ => Gesture::Undecided,
            };
            (self.set, self.forced) = (set, forced);
        }

        let time = ms(now);
        let nf = n.max(1) as f64;
        let mean = |f: &dyn Fn(&Touch) -> (f64, f64)| {
            live.iter().map(|&i| f(&self.touches[i])).fold((0.0, 0.0), |a, b| (a.0 + b.0 / nf, a.1 + b.1 / nf))
        };
        let (dx, dy) = mean(&Touch::delta);
        match self.gesture {
            Gesture::None | Gesture::Drain => {}
            Gesture::Pointer => self.pointer(now, live, out),
            Gesture::Undecided => {
                let (mx, my) = mean(&|t| (t.x - t.gx, t.y - t.gy));
                let (r0, _) = self.spread(live, |t| (t.gx, t.gy));
                let (r1, angle) = self.spread(live, |t| (t.x, t.y));
                let (m, ds) = (mx.hypot(my), (r1 - r0).abs());
                if ds > PINCH_MOVE && ds > m {
                    self.gesture = Gesture::Pinch { spread0: r1.max(1.0), angle };
                    out.push(BackendEvent::PinchBegin { time, fingers: n as u32 });
                } else if m > GESTURE_MOVE && m > ds {
                    self.gesture = if n == 2 {
                        let lock = if my.abs() > 1.7 * mx.abs() {
                            Lock::Y
                        } else if mx.abs() > 1.7 * my.abs() {
                            Lock::X
                        } else {
                            Lock::Free
                        };
                        Gesture::Scroll { lock, ax: 0.0, ay: 0.0 }
                    } else {
                        out.push(BackendEvent::SwipeBegin { time, fingers: n as u32 });
                        Gesture::Swipe
                    };
                }
            }
            Gesture::Scroll { mut lock, mut ax, mut ay } => {
                if dx == 0.0 && dy == 0.0 {
                    return;
                }
                // Yakın geçmişin eksen dağılımı: kilitli eksenin dışına bilinçli çıkış kilidi çevirir.
                ax = ax * 0.9 + dx.abs();
                ay = ay * 0.9 + dy.abs();
                lock = match lock {
                    Lock::Y if ax > 1.5 && ax > 1.5 * ay => Lock::X,
                    Lock::X if ay > 1.5 && ay > 1.5 * ax => Lock::Y,
                    l => l,
                };
                self.gesture = Gesture::Scroll { lock, ax, ay };
                let factor = if self.cfg.scroll_factor.is_finite() { self.cfg.scroll_factor } else { 1.0 };
                let k = TOUCHPAD_PX_PER_MM * factor * if self.cfg.touchpad_natural_scroll { -1.0 } else { 1.0 };
                let sx = if lock == Lock::Y { 0.0 } else { dx * k };
                let sy = if lock == Lock::X { 0.0 } else { dy * k };
                if sx != 0.0 || sy != 0.0 {
                    out.push(BackendEvent::Scroll {
                        time,
                        source: ScrollSource::Finger,
                        dx: sx,
                        dy: sy,
                        v120: (0, 0),
                        stop: false,
                    });
                }
            }
            Gesture::Swipe => {
                if dx != 0.0 || dy != 0.0 {
                    out.push(BackendEvent::SwipeUpdate {
                        time,
                        dx: dx * TOUCHPAD_PX_PER_MM,
                        dy: dy * TOUCHPAD_PX_PER_MM,
                    });
                }
            }
            Gesture::Pinch { spread0, angle } => {
                let (r, a) = self.spread(live, |t| (t.x, t.y));
                let moved = live.iter().any(|&i| self.touches[i].delta() != (0.0, 0.0));
                if moved {
                    self.gesture = Gesture::Pinch { spread0, angle: a };
                    let mut rotation = a - angle;
                    if rotation > 180.0 {
                        rotation -= 360.0;
                    } else if rotation < -180.0 {
                        rotation += 360.0;
                    }
                    out.push(BackendEvent::PinchUpdate {
                        time,
                        dx: dx * TOUCHPAD_PX_PER_MM,
                        dy: dy * TOUCHPAD_PX_PER_MM,
                        scale: r / spread0,
                        rotation,
                    });
                }
            }
        }
    }

    fn pointer(&mut self, now: u64, live: &[usize], out: &mut Vec<BackendEvent>) {
        // Düğmeyi bir parmak tutarken başka parmak sürükleyebilir: en çok hareket eden kazanır.
        let mut best = (0.0f64, 0.0f64);
        for &i in live {
            let t = &mut self.touches[i];
            if let Some((hx, hy, r, until)) = t.hold {
                if now < until && (t.x - hx).hypot(t.y - hy) <= r {
                    continue;
                }
                t.hold = None;
                // Tutulan mesafe topluca verilmez; bu kareden itibaren hareket başlar.
            }
            let d = t.delta();
            if d.0.hypot(d.1) > best.0.hypot(best.1) {
                best = d;
            }
        }
        let (dx, dy) = best;
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let g = touchpad_gain(self.vel.update(now, dx, dy), self.cfg.sensitivity);
        out.push(BackendEvent::Motion {
            time: ms(now),
            dx: dx * g,
            dy: dy * g,
            raw_dx: dx * TOUCHPAD_PX_PER_MM,
            raw_dy: dy * TOUCHPAD_PX_PER_MM,
        });
    }
}

fn finger_button(n: usize) -> u32 {
    match n {
        2 => BTN_RIGHT,
        3 => BTN_MIDDLE,
        _ => BTN_LEFT,
    }
}

fn ms(us: u64) -> u32 {
    (us / 1000) as u32
}

fn button(out: &mut Vec<BackendEvent>, now: u64, code: u32, pressed: bool) {
    out.push(BackendEvent::Button { time: ms(now), code, pressed });
}

#[cfg(test)]
mod tests {
    use super::*;
    use BackendEvent::*;

    /// 120x75 mm, 10 birim/mm; 8 ms'lik kareler.
    struct Sim {
        tp: Touchpad,
        now: u64,
        out: Vec<BackendEvent>,
        next_id: i32,
    }

    impl Sim {
        fn new(cfg: InputConfig) -> Sim {
            let geo = Geometry {
                min_x: 0,
                max_x: 1200,
                min_y: 0,
                max_y: 750,
                res_x: 10,
                res_y: 10,
                slots: 5,
                clickpad: true,
            };
            Sim { tp: Touchpad::new(geo, &cfg), now: 10_000_000, out: vec![], next_id: 1 }
        }
        fn at(&mut self, slot: i32, x: f64, y: f64) {
            self.tp.event(EV_ABS, ABS_MT_SLOT, slot);
            self.tp.event(EV_ABS, ABS_MT_POSITION_X, (x * 10.0).round() as i32);
            self.tp.event(EV_ABS, ABS_MT_POSITION_Y, (y * 10.0).round() as i32);
        }
        fn down(&mut self, slot: i32, x: f64, y: f64) {
            self.tp.event(EV_ABS, ABS_MT_SLOT, slot);
            self.tp.event(EV_ABS, ABS_MT_TRACKING_ID, self.next_id);
            self.next_id += 1;
            self.at(slot, x, y);
        }
        fn up(&mut self, slot: i32) {
            self.tp.event(EV_ABS, ABS_MT_SLOT, slot);
            self.tp.event(EV_ABS, ABS_MT_TRACKING_ID, -1);
        }
        fn btn(&mut self, down: bool) {
            self.tp.event(EV_KEY, BTN_LEFT as u16, down as i32);
        }
        fn syn(&mut self) {
            self.now += 8 * MS;
            self.tp.frame(self.now, &mut self.out);
        }
        fn wait(&mut self, msec: u64) {
            self.now += msec * MS;
            self.tp.timeout(self.now, &mut self.out);
        }
        fn take(&mut self) -> Vec<BackendEvent> {
            std::mem::take(&mut self.out)
        }
        fn buttons(&mut self) -> Vec<(u32, bool)> {
            self.take()
                .into_iter()
                .map(|e| match e {
                    Button { code, pressed, .. } => (code, pressed),
                    e => panic!("beklenmeyen {e:?}"),
                })
                .collect()
        }
        fn tap(&mut self, n: i32) {
            for i in 0..n {
                self.down(i, 40.0 + 15.0 * i as f64, 35.0);
                self.syn();
            }
            self.wait(40);
            for i in 0..n {
                self.up(i);
                self.syn();
            }
        }
        /// Verilen parmakları `steps` karede (dx,dy) mm/kare taşı.
        fn drag(&mut self, f: &mut [(i32, f64, f64, f64, f64)], steps: usize) {
            for _ in 0..steps {
                for p in f.iter_mut() {
                    p.1 += p.3;
                    p.2 += p.4;
                    let (s, x, y) = (p.0, p.1, p.2);
                    self.at(s, x, y);
                }
                self.syn();
            }
        }
    }

    fn sim() -> Sim {
        Sim::new(InputConfig::default())
    }

    #[test]
    fn taps_map_to_buttons() {
        for (n, code) in [(1, BTN_LEFT), (2, BTN_RIGHT), (3, BTN_MIDDLE)] {
            let mut s = sim();
            s.tap(n);
            s.wait(300);
            assert_eq!(s.buttons(), [(code, true), (code, false)], "{n} parmak");
            assert_eq!(s.tp.deadline(), None);
        }
        let mut s = sim();
        s.tap(4);
        s.wait(300);
        assert!(s.take().is_empty());
    }

    #[test]
    fn tap_disabled_long_or_moved_is_not_a_tap() {
        let mut s = Sim::new(InputConfig { tap: false, ..Default::default() });
        s.tap(1);
        assert!(s.take().is_empty());

        let mut s = sim();
        s.down(0, 50.0, 30.0);
        s.syn();
        s.wait(400);
        s.up(0);
        s.syn();
        assert!(s.take().is_empty());

        s.down(0, 50.0, 30.0);
        s.syn();
        s.drag(&mut [(0, 50.0, 30.0, 1.0, 0.0)], 5);
        s.up(0);
        s.syn();
        assert!(s.take().iter().all(|e| matches!(e, Motion { .. })));
    }

    #[test]
    fn double_tap_gives_two_clicks() {
        let mut s = sim();
        s.tap(1);
        s.wait(50);
        s.tap(1);
        s.wait(300);
        let l = BTN_LEFT;
        assert_eq!(s.buttons(), [(l, true), (l, false), (l, true), (l, false)]);
    }

    #[test]
    fn tap_drag_holds_button_until_lift() {
        let mut s = sim();
        s.tap(1);
        s.wait(50);
        s.down(0, 40.0, 35.0);
        s.syn();
        assert_eq!(s.buttons(), [(BTN_LEFT, true)]);
        s.drag(&mut [(0, 40.0, 35.0, 1.0, 0.0)], 20);
        let ev = s.take();
        assert!(ev.len() > 10 && ev.iter().all(|e| matches!(e, Motion { .. })), "{ev:?}");
        s.wait(500);
        s.up(0);
        s.syn();
        assert_eq!(s.buttons(), [(BTN_LEFT, false)]);
    }

    #[test]
    fn tap_then_two_finger_scroll_releases_button() {
        let mut s = sim();
        s.tap(1);
        s.wait(30);
        s.down(0, 40.0, 20.0);
        s.down(1, 55.0, 20.0);
        s.syn();
        assert_eq!(s.buttons(), [(BTN_LEFT, true), (BTN_LEFT, false)]);
        s.drag(&mut [(0, 40.0, 20.0, 0.0, 1.0), (1, 55.0, 20.0, 0.0, 1.0)], 5);
        assert!(s.take().iter().all(|e| matches!(e, Scroll { .. })));
    }

    #[test]
    fn clickfinger_counts_fingers_and_release_matches() {
        for (n, code) in [(1, BTN_LEFT), (2, BTN_RIGHT), (3, BTN_MIDDLE)] {
            let mut s = sim();
            for i in 0..n {
                s.down(i, 40.0 + 15.0 * i as f64, 35.0);
            }
            s.syn();
            s.wait(50);
            s.btn(true);
            s.syn();
            // Bırakmadan önce parmak sayısı değişse de aynı düğme bırakılır; tap üretilmez.
            s.up(0);
            s.syn();
            s.btn(false);
            s.syn();
            for i in 1..n {
                s.up(i);
            }
            s.syn();
            s.wait(300);
            assert_eq!(s.buttons(), [(code, true), (code, false)]);
        }
    }

    #[test]
    fn click_drag_with_second_finger() {
        let mut s = sim();
        s.down(0, 40.0, 60.0);
        s.syn();
        s.btn(true);
        s.syn();
        s.down(1, 60.0, 30.0);
        s.syn();
        s.take();
        s.drag(&mut [(1, 60.0, 30.0, 1.0, 0.0)], 40);
        let ev = s.take();
        assert!(!ev.is_empty() && ev.iter().all(|e| matches!(e, Motion { .. })), "{ev:?}");
        s.btn(false);
        s.syn();
        assert_eq!(s.buttons(), [(BTN_LEFT, false)]);
    }

    #[test]
    fn click_does_not_wiggle_pointer() {
        let mut s = sim();
        s.down(0, 50.0, 30.0);
        s.syn();
        s.wait(300);
        s.btn(true);
        s.syn();
        s.drag(&mut [(0, 50.0, 30.0, 0.2, 0.2)], 4);
        s.btn(false);
        s.syn();
        assert_eq!(s.buttons(), [(BTN_LEFT, true), (BTN_LEFT, false)]);
    }

    #[test]
    fn pointer_motion_scales_with_mm() {
        let mut s = sim();
        s.down(0, 20.0, 30.0);
        s.syn();
        s.wait(200);
        s.drag(&mut [(0, 20.0, 30.0, 0.4, 0.0)], 100); // 50 mm/s, 40 mm
        let (mut dx, mut raw) = (0.0, 0.0);
        for e in s.take() {
            let Motion { dx: x, dy, raw_dx, .. } = e else { panic!("{e:?}") };
            assert_eq!(dy, 0.0);
            assert!(x > 0.0);
            dx += x;
            raw += raw_dx;
        }
        assert!((raw - 40.0 * TOUCHPAD_PX_PER_MM).abs() < 1.0, "{raw}");
        assert!((dx - raw).abs() < raw * 0.1, "{dx} {raw}");
    }

    #[test]
    fn vertical_scroll_is_axis_locked_and_stops() {
        let mut s = sim();
        s.down(0, 40.0, 15.0);
        s.down(1, 55.0, 15.0);
        s.syn();
        s.drag(&mut [(0, 40.0, 15.0, 0.1, 1.0), (1, 55.0, 15.0, 0.1, 1.0)], 30);
        s.up(0);
        s.syn();
        s.up(1);
        s.syn();
        let ev = s.take();
        let (last, body) = ev.split_last().unwrap();
        assert!(matches!(last, Scroll { stop: true, dx: 0.0, dy: 0.0, .. }));
        assert!(body.len() > 20);
        let mut sum = 0.0;
        for e in body {
            let Scroll { dx, dy, source: ScrollSource::Finger, stop: false, .. } = e else { panic!("{e:?}") };
            assert_eq!(*dx, 0.0);
            sum += dy;
        }
        assert!(sum > 25.0 * TOUCHPAD_PX_PER_MM && sum < 30.0 * TOUCHPAD_PX_PER_MM, "{sum}");
    }

    #[test]
    fn scroll_lock_can_switch_axis_and_natural_inverts() {
        let mut s = Sim::new(InputConfig { touchpad_natural_scroll: true, scroll_factor: 0.5, ..Default::default() });
        s.down(0, 20.0, 15.0);
        s.down(1, 35.0, 15.0);
        s.syn();
        s.drag(&mut [(0, 20.0, 15.0, 0.0, 1.0), (1, 35.0, 15.0, 0.0, 1.0)], 10);
        for e in s.take() {
            assert!(matches!(e, Scroll { dy, .. } if (dy + 0.5 * TOUCHPAD_PX_PER_MM).abs() < 1e-6), "{e:?}");
        }
        s.drag(&mut [(0, 20.0, 25.0, 1.0, 0.0), (1, 35.0, 25.0, 1.0, 0.0)], 30);
        assert!(matches!(s.take().last(), Some(Scroll { dx, dy, .. }) if *dx < 0.0 && *dy == 0.0));
    }

    #[test]
    fn swipe_three_and_four() {
        for n in [3, 4] {
            let mut s = sim();
            let mut f: Vec<_> = (0..n).map(|i| (i, 20.0 + 15.0 * i as f64, 30.0, 1.0, 0.0)).collect();
            for p in &f {
                s.down(p.0, p.1, p.2);
                s.syn(); // parmaklar aynı anda inmez
            }
            s.drag(&mut f, 20);
            for i in 0..n {
                s.up(i);
                s.syn();
            }
            let ev = s.take();
            assert!(matches!(ev[0], SwipeBegin { fingers, .. } if fingers == n as u32), "{ev:?}");
            assert!(matches!(ev.last(), Some(SwipeEnd { cancelled: false, .. })));
            let dx: f64 = ev
                .iter()
                .map(|e| match e {
                    SwipeUpdate { dx, .. } => *dx,
                    _ => 0.0,
                })
                .sum();
            assert!(dx > 170.0, "{dx}");
            assert_eq!(ev.iter().filter(|e| !matches!(e, SwipeUpdate { .. })).count(), 2);
        }
    }

    #[test]
    fn leftover_fingers_after_swipe_do_nothing() {
        let mut s = sim();
        let mut f: Vec<_> = (0..3).map(|i| (i, 20.0 + 15.0 * i as f64, 20.0, 0.0, 1.0)).collect();
        for p in &f {
            s.down(p.0, p.1, p.2);
        }
        s.syn();
        s.drag(&mut f, 10);
        s.up(2);
        s.syn();
        assert!(matches!(s.take().last(), Some(SwipeEnd { .. })));
        s.drag(&mut f[..2], 10);
        s.up(1);
        s.syn();
        s.drag(&mut f[..1], 10);
        s.up(0);
        s.syn();
        s.wait(300);
        assert!(s.take().is_empty());
    }

    #[test]
    fn adding_finger_cancels_swipe() {
        let mut s = sim();
        let mut f: Vec<_> = (0..3).map(|i| (i, 20.0 + 15.0 * i as f64, 20.0, 0.0, 1.0)).collect();
        for p in &f {
            s.down(p.0, p.1, p.2);
        }
        s.syn();
        s.drag(&mut f, 10);
        s.down(3, 80.0, 30.0);
        s.syn();
        assert!(matches!(s.take().last(), Some(SwipeEnd { cancelled: true, .. })));
    }

    #[test]
    fn pinch_out_scales_up() {
        let mut s = sim();
        s.down(0, 50.0, 35.0);
        s.down(1, 60.0, 35.0);
        s.syn();
        s.drag(&mut [(0, 50.0, 35.0, -1.0, 0.0), (1, 60.0, 35.0, 1.0, 0.0)], 15);
        s.up(0);
        s.up(1);
        s.syn();
        let ev = s.take();
        assert!(matches!(ev[0], PinchBegin { fingers: 2, .. }), "{ev:?}");
        let PinchUpdate { scale, rotation, .. } = ev[ev.len() - 2] else { panic!("{ev:?}") };
        assert!(scale > 1.8, "{scale}");
        assert_eq!(rotation, 0.0);
        assert!(matches!(ev.last(), Some(PinchEnd { cancelled: false, .. })));
    }

    #[test]
    fn remaining_finger_after_scroll_does_not_jerk_pointer() {
        let mut s = sim();
        s.down(0, 40.0, 15.0);
        s.down(1, 55.0, 15.0);
        s.syn();
        s.drag(&mut [(0, 40.0, 15.0, 0.0, 1.0), (1, 55.0, 15.0, 0.0, 1.0)], 10);
        s.up(1);
        s.syn();
        s.take();
        s.drag(&mut [(0, 40.0, 25.0, 0.0, 0.5)], 3);
        assert!(s.take().is_empty());
    }

    #[test]
    fn edge_and_palm_are_rejected() {
        let mut s = sim();
        s.down(0, 2.0, 30.0);
        s.syn();
        s.drag(&mut [(0, 2.0, 30.0, 0.0, 1.0)], 20);
        s.up(0);
        s.syn();
        s.wait(300);
        assert!(s.take().is_empty());

        // Kenardan içeri sürükleme sonradan canlanır.
        s.down(0, 2.0, 30.0);
        s.syn();
        s.drag(&mut [(0, 2.0, 30.0, 1.0, 0.0)], 30);
        assert!(s.take().iter().any(|e| matches!(e, Motion { .. })));
        s.up(0);
        s.syn();

        // Donanımın avuç bildirmesi, sürmekte olan dokunuşu öldürür ve tap üretmez.
        s.down(0, 50.0, 30.0);
        s.syn();
        s.take();
        s.tp.event(EV_ABS, ABS_MT_TOOL_TYPE, MT_TOOL_PALM);
        s.syn();
        s.drag(&mut [(0, 50.0, 30.0, 1.0, 0.0)], 5);
        s.up(0);
        s.syn();
        s.wait(300);
        assert!(s.take().is_empty());
    }

    #[test]
    fn resting_thumb_does_not_turn_motion_into_scroll() {
        let mut s = sim();
        s.down(0, 50.0, 70.0);
        s.syn();
        s.wait(400);
        s.down(1, 60.0, 30.0);
        s.syn();
        s.drag(&mut [(1, 60.0, 30.0, 1.0, 0.0)], 20);
        let ev = s.take();
        assert!(ev.len() > 15 && ev.iter().all(|e| matches!(e, Motion { .. })), "{ev:?}");
        s.btn(true);
        s.syn();
        assert_eq!(s.buttons(), [(BTN_LEFT, true)]);
    }

    #[test]
    fn typing_disables_then_recovers() {
        let mut s = sim();
        s.tp.typing(s.now);
        s.tap(1);
        assert!(s.take().is_empty());
        s.wait(600);
        s.tap(1);
        s.wait(300);
        assert_eq!(s.buttons().len(), 2);
        // Yazarken inen ve süre dolunca hâlâ duran parmak işaretçiyi oynatabilir.
        s.tp.typing(s.now);
        s.down(0, 40.0, 30.0);
        s.syn();
        s.drag(&mut [(0, 40.0, 30.0, 0.5, 0.0)], 5);
        assert!(s.take().is_empty());
        s.wait(600);
        s.drag(&mut [(0, 43.0, 30.0, 0.5, 0.0)], 10);
        assert!(s.take().iter().any(|e| matches!(e, Motion { .. })));
        // Yazmadan önce inmiş parmak (avuç) kalkana dek ölü kalır.
        s.tp.typing(s.now);
        s.syn();
        s.wait(600);
        s.drag(&mut [(0, 50.0, 30.0, 0.5, 0.0)], 10);
        assert!(s.take().is_empty());
    }

    #[test]
    fn reset_releases_everything() {
        let mut s = sim();
        s.down(0, 40.0, 15.0);
        s.down(1, 55.0, 15.0);
        s.syn();
        s.drag(&mut [(0, 40.0, 15.0, 0.0, 1.0), (1, 55.0, 15.0, 0.0, 1.0)], 10);
        s.take();
        let now = s.now;
        s.tp.reset(now, &mut s.out);
        assert!(matches!(s.take()[..], [Scroll { stop: true, .. }]));
        s.down(0, 50.0, 30.0);
        s.syn();
        s.btn(true);
        s.syn();
        s.tp.reset(now, &mut s.out);
        assert_eq!(s.buttons(), [(BTN_LEFT, true), (BTN_LEFT, false)]);
    }

    /// Rastgele olaylar: panik yok, düğme ve jest olayları dengeli.
    #[test]
    fn fuzz_keeps_events_balanced() {
        let mut seed = 0x1234_5678_9abc_def1u64;
        let mut rnd = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut s = sim();
        for _ in 0..200_000 {
            let slot = rnd(6) as i32;
            match rnd(12) {
                0 => s.down(slot, rnd(120) as f64, rnd(75) as f64),
                1 | 2 => s.up(slot),
                3 => s.btn(rnd(2) == 0),
                4 => s.tp.typing(s.now),
                5 => s.wait(rnd(300)),
                6 => s.tp.event(EV_ABS, rnd(64) as u16, rnd(1 << 32) as u32 as i32),
                _ => s.at(slot, rnd(120) as f64, rnd(75) as f64),
            }
            s.syn();
        }
        let now = s.now;
        s.tp.reset(now, &mut s.out);
        let (mut held, mut swipe, mut pinch) = (std::collections::HashSet::new(), false, false);
        for e in s.take() {
            match e {
                Button { code, pressed: true, .. } => assert!(held.insert(code)),
                Button { code, pressed: false, .. } => assert!(held.remove(&code)),
                SwipeBegin { .. } => assert!(!std::mem::replace(&mut swipe, true) && !pinch),
                SwipeUpdate { .. } => assert!(swipe),
                SwipeEnd { .. } => assert!(std::mem::replace(&mut swipe, false)),
                PinchBegin { .. } => assert!(!std::mem::replace(&mut pinch, true) && !swipe),
                PinchUpdate { scale, .. } => assert!(pinch && scale.is_finite()),
                PinchEnd { .. } => assert!(std::mem::replace(&mut pinch, false)),
                Motion { dx, dy, .. } => assert!(dx.is_finite() && dy.is_finite()),
                _ => {}
            }
        }
        assert!(held.is_empty() && !swipe && !pinch);
    }
}

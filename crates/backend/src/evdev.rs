//! evdev aygıtları: yetenek sorguları, sınıflandırma ve ham olayların çözülmesi.

use crate::accel::{Velocity, mouse_gain};
use crate::touchpad::{ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_SLOT, ABS_MT_TOOL_TYPE, ABS_MT_TRACKING_ID, EV_ABS, EV_KEY, EV_SYN, Geometry, Touchpad};
use crate::{BTN_LEFT, BackendEvent, InputConfig, ScrollSource};
use jw_sys::{ioc, ioctl, ior, iow};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::path::Path;

const EV_REL: u16 = 2;
const EV_SW: u16 = 5;
const EV_LED: u16 = 0x11;
const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_HWHEEL: u16 = 6;
const REL_WHEEL: u16 = 8;
const REL_WHEEL_HI_RES: u16 = 0x0b;
const REL_HWHEEL_HI_RES: u16 = 0x0c;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const SW_LID: u16 = 0;
const PROP_POINTER: usize = 0;
const PROP_DIRECT: usize = 1;
const PROP_BUTTONPAD: usize = 2;
const PROP_PRESSUREPAD: usize = 7;
const BTN_TOOL_PEN: usize = 0x140;
const BTN_TOOL_FINGER: usize = 0x145;
/// Tekerlek tıkı (120 birim) başına piksel.
const WHEEL_PX: f64 = 15.0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct InputEvent {
    pub sec: i64,
    pub usec: i64,
    pub ty: u16,
    pub code: u16,
    pub value: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct AbsInfo {
    value: i32,
    min: i32,
    max: i32,
    fuzz: i32,
    flat: i32,
    res: i32,
}

/// Bit kümeleri (yerel bayt sırası; x86_64'te bayt dizisi olarak okunabilir).
#[derive(Clone, Default, Debug)]
pub struct Caps {
    pub ev: Vec<u8>,
    pub key: Vec<u8>,
    pub rel: Vec<u8>,
    pub abs: Vec<u8>,
    pub sw: Vec<u8>,
    pub led: Vec<u8>,
    pub props: Vec<u8>,
}

fn bit(b: &[u8], n: usize) -> bool {
    b.get(n / 8).is_some_and(|x| x >> (n % 8) & 1 != 0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Class {
    pub keyboard: bool,
    pub pointer: bool,
    pub touchpad: bool,
    /// Mutlak konumlu işaretçi (sanal makine tableti).
    pub absolute: bool,
    pub lid: bool,
}

impl Class {
    pub fn describe(&self) -> String {
        let all = [
            (self.keyboard, "klavye"),
            (self.pointer, "fare"),
            (self.touchpad, "touchpad"),
            (self.absolute, "mutlak işaretçi"),
            (self.lid, "kapak"),
        ];
        all.iter().filter(|x| x.0).map(|x| x.1).collect::<Vec<_>>().join(", ")
    }
}

impl Class {
    pub fn any(&self) -> bool {
        *self != Class::default()
    }
}

/// Klavye tuşu mu (BTN_* değil).
fn is_key(code: usize) -> bool {
    matches!(code, 1..=0xff | 0x160..=0x21f | 0x224..=0x2bf)
}

impl Caps {
    fn from_fd(fd: RawFd) -> io::Result<Caps> {
        let get = |nr: u8, len: usize| -> io::Result<Vec<u8>> {
            let mut b = vec![0u8; len];
            unsafe { ioctl(fd, ioc(2, b'E', nr, len), b.as_mut_ptr()) }?;
            Ok(b)
        };
        let bits = |ev: u16, len| get(0x20 + ev as u8, len).unwrap_or_default();
        Ok(Caps {
            ev: get(0x20, 4)?,
            key: bits(EV_KEY, 96),
            rel: bits(EV_REL, 2),
            abs: bits(EV_ABS, 8),
            sw: bits(EV_SW, 4),
            led: bits(EV_LED, 2),
            props: get(0x09, 4).unwrap_or_default(),
        })
    }

    /// `/sys/class/input/eventN/device` altından; aygıt düğümünü açmak gerekmez.
    pub fn from_sysfs(dev: &Path) -> io::Result<Caps> {
        let get = |f: &str| -> io::Result<Vec<u8>> {
            // Onaltılık 64 bitlik sözcükler, en anlamlısı önce.
            let s = std::fs::read_to_string(dev.join(f))?;
            Ok(s.split_whitespace().rev().flat_map(|w| u64::from_str_radix(w, 16).unwrap_or(0).to_le_bytes()).collect())
        };
        Ok(Caps {
            ev: get("capabilities/ev")?,
            key: get("capabilities/key")?,
            rel: get("capabilities/rel")?,
            abs: get("capabilities/abs")?,
            sw: get("capabilities/sw")?,
            led: get("capabilities/led")?,
            props: get("properties")?,
        })
    }

    pub fn classify(&self) -> Class {
        let key = |n| bit(&self.key, n);
        let abs = |n: u16| bit(&self.abs, n as usize);
        let direct = bit(&self.props, PROP_DIRECT);
        let mt = abs(ABS_MT_SLOT) && abs(ABS_MT_POSITION_X) && abs(ABS_MT_POSITION_Y);
        let touchpad = mt && !direct && (bit(&self.props, PROP_POINTER) || key(BTN_TOOL_FINGER));
        let left = key(BTN_LEFT as usize);
        Class {
            touchpad,
            keyboard: !touchpad && (1..0x300).any(|c| is_key(c) && key(c)),
            pointer: bit(&self.rel, REL_X as usize) && bit(&self.rel, REL_Y as usize) && left,
            absolute: !mt && !direct && !key(BTN_TOOL_PEN) && abs(ABS_X) && abs(ABS_Y) && left,
            lid: bit(&self.ev, EV_SW as usize) && bit(&self.sw, SW_LID as usize),
        }
    }
}

fn abs_info(fd: RawFd, code: u16) -> io::Result<AbsInfo> {
    let mut a = AbsInfo::default();
    unsafe { ioctl(fd, ior::<AbsInfo>(b'E', 0x40 + code as u8), &mut a) }?;
    Ok(a)
}

/// Birden çok aygıtın aynı tuşu basılı tutabildiği ortak durum: ilk basış ve son bırakış iletilir.
#[derive(Default)]
pub struct Held(HashMap<u32, u32>);

impl Held {
    fn press(&mut self, code: u32) -> bool {
        let n = self.0.entry(code).or_insert(0);
        *n += 1;
        *n == 1
    }
    fn release(&mut self, code: u32) -> bool {
        match self.0.get_mut(&code) {
            Some(n) if *n > 1 => {
                *n -= 1;
                false
            }
            Some(_) => self.0.remove(&code).is_some(),
            None => false,
        }
    }
    /// Shift dışındaki değiştiricilerden biri basılı mı.
    fn modifier(&self) -> bool {
        [29, 97, 56, 100, 125, 126].iter().any(|c| self.0.contains_key(c))
    }
}

/// Touchpad'i susturan tuşlar: harf, rakam, noktalama, boşluk, sil, enter.
fn is_typing_key(c: u32) -> bool {
    matches!(c, 2..=14 | 16..=28 | 30..=41 | 43..=53 | 57 | 86)
}

pub struct Device {
    file: File,
    pub class: Class,
    pub name: String,
    pub touchpad: Option<Touchpad>,
    has_leds: bool,
    hi_res: bool,
    pressed: Vec<u32>,
    vel: Velocity,
    rel: (f64, f64),
    wheel: (i32, i32),
    abs: [AbsInfo; 2],
    abs_moved: bool,
    lid: Option<bool>,
    dropped: bool,
}

fn emit(out: &mut Vec<BackendEvent>, time: u32, code: u32, pressed: bool) {
    out.push(if is_key(code as usize) {
        BackendEvent::Key { time, code, pressed }
    } else {
        BackendEvent::Button { time, code, pressed }
    });
}

impl Device {
    /// `Ok(None)`: ilgilenmediğimiz aygıt (hoparlör, ses jakı, oyun kolu...).
    pub fn open(fd: OwnedFd, cfg: &InputConfig) -> io::Result<Option<Device>> {
        let raw = fd.as_raw_fd();
        jw_sys::set_nonblocking(raw)?;
        let caps = Caps::from_fd(raw)?;
        let class = caps.classify();
        if !class.any() {
            return Ok(None);
        }
        let mut clock = 1i32; // CLOCK_MONOTONIC
        unsafe { ioctl(raw, iow::<i32>(b'E', 0xa0), &mut clock) }?;
        let mut name = [0u8; 256];
        let _ = unsafe { ioctl(raw, ioc(2, b'E', 0x06, name.len()), name.as_mut_ptr()) };
        let name = String::from_utf8_lossy(name.split(|&c| c == 0).next().unwrap_or(&[])).into_owned();
        let mut d = Device::with(fd, class, name);
        d.has_leds = bit(&caps.ev, EV_LED as usize) && caps.led.iter().any(|&b| b != 0);
        d.hi_res = bit(&caps.rel, REL_WHEEL_HI_RES as usize);
        if class.touchpad {
            let (x, y) = (abs_info(raw, ABS_MT_POSITION_X)?, abs_info(raw, ABS_MT_POSITION_Y)?);
            let slot = abs_info(raw, ABS_MT_SLOT)?;
            let geo = Geometry {
                min_x: x.min,
                max_x: x.max,
                min_y: y.min,
                max_y: y.max,
                res_x: x.res,
                res_y: y.res,
                slots: slot.max.clamp(0, 64) as usize + 1,
                clickpad: bit(&caps.props, PROP_BUTTONPAD) || bit(&caps.props, PROP_PRESSUREPAD),
            };
            d.touchpad = Some(Touchpad::new(geo, cfg));
        }
        if class.absolute {
            d.abs = [abs_info(raw, ABS_X)?, abs_info(raw, ABS_Y)?];
        }
        Ok(Some(d))
    }

    fn with(fd: OwnedFd, class: Class, name: String) -> Device {
        Device {
            file: fd.into(),
            class,
            name,
            touchpad: None,
            has_leds: false,
            hi_res: false,
            pressed: vec![],
            vel: Velocity::default(),
            rel: (0.0, 0.0),
            wheel: (0, 0),
            abs: Default::default(),
            abs_moved: false,
            lid: None,
            dropped: false,
        }
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    /// Kapağın şu anki durumu; başlangıçta ve oturum dönüşünde sorulur.
    pub fn query_lid(&mut self, out: &mut Vec<BackendEvent>) {
        let mut b = [0u8; 4];
        if self.class.lid && unsafe { ioctl(self.fd(), ioc(2, b'E', 0x1b, 4), b.as_mut_ptr()) }.is_ok() {
            self.set_lid(bit(&b, SW_LID as usize), out);
        }
    }

    fn set_lid(&mut self, closed: bool, out: &mut Vec<BackendEvent>) {
        // İlk durum yalnızca kapalıysa bildirilir; açık olması olağandır.
        if self.lid.unwrap_or(false) != closed {
            out.push(BackendEvent::Lid { closed });
        }
        self.lid = Some(closed);
    }

    pub fn set_leds(&mut self, caps: bool, num: bool, scroll: bool) {
        if !self.has_leds {
            return;
        }
        let mut b = Vec::new();
        for (ty, code, value) in [(EV_LED, 0, num as i32), (EV_LED, 1, caps as i32), (EV_LED, 2, scroll as i32), (EV_SYN, 0, 0)] {
            b.extend([0u8; 16]);
            b.extend(ty.to_ne_bytes());
            b.extend((code as u16).to_ne_bytes());
            b.extend(value.to_ne_bytes());
        }
        let _ = self.file.write_all(&b);
    }

    /// Bekleyen olayları okur. `Err` = aygıt gitti ya da iptal edildi. true dönerse yazı tuşuna basılmıştır.
    pub fn read(&mut self, cfg: &InputConfig, held: &mut Held, out: &mut Vec<BackendEvent>) -> io::Result<bool> {
        const SIZE: usize = size_of::<InputEvent>();
        let mut buf = [0u8; SIZE * 64];
        let mut typed = false;
        loop {
            let n = match self.file.read(&mut buf) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(typed),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            for c in buf[..n].chunks_exact(SIZE) {
                let i64_at = |o: usize| i64::from_ne_bytes(c[o..o + 8].try_into().unwrap());
                let ev = InputEvent {
                    sec: i64_at(0),
                    usec: i64_at(8),
                    ty: u16::from_ne_bytes([c[16], c[17]]),
                    code: u16::from_ne_bytes([c[18], c[19]]),
                    value: i32::from_ne_bytes([c[20], c[21], c[22], c[23]]),
                };
                typed |= self.process(ev, cfg, held, out);
            }
        }
    }

    pub fn process(&mut self, ev: InputEvent, cfg: &InputConfig, held: &mut Held, out: &mut Vec<BackendEvent>) -> bool {
        let us = (ev.sec as u64).wrapping_mul(1_000_000).wrapping_add(ev.usec as u64);
        let time = (us / 1000) as u32;
        if ev.ty == EV_SYN {
            match ev.code {
                SYN_DROPPED => self.dropped = true,
                SYN_REPORT if self.dropped => {
                    self.dropped = false;
                    self.resync(time, held, out);
                    self.flush(us, cfg, out);
                }
                SYN_REPORT => self.flush(us, cfg, out),
                _ => {}
            }
            return false;
        }
        // Kuyruk taştı: SYN_REPORT'a kadarki olaylar eksiktir, durum çekirdekten okunacak.
        if self.dropped {
            return false;
        }
        if let Some(tp) = &mut self.touchpad {
            tp.event(ev.ty, ev.code, ev.value);
            return false;
        }
        match (ev.ty, ev.code) {
            (EV_KEY, _) if ev.value != 2 => {
                // Düğmeden önceki hareket önce iletilsin.
                self.flush(us, cfg, out);
                return self.key(time, ev.code as u32, ev.value != 0, held, out);
            }
            (EV_REL, REL_X) => self.rel.0 += ev.value as f64,
            (EV_REL, REL_Y) => self.rel.1 += ev.value as f64,
            (EV_REL, REL_WHEEL_HI_RES) if self.hi_res => self.wheel.1 = self.wheel.1.saturating_sub(ev.value),
            (EV_REL, REL_HWHEEL_HI_RES) if self.hi_res => self.wheel.0 = self.wheel.0.saturating_add(ev.value),
            (EV_REL, REL_WHEEL) if !self.hi_res => self.wheel.1 = self.wheel.1.saturating_sub(ev.value.saturating_mul(120)),
            (EV_REL, REL_HWHEEL) if !self.hi_res => self.wheel.0 = self.wheel.0.saturating_add(ev.value.saturating_mul(120)),
            (EV_ABS, ABS_X | ABS_Y) if self.class.absolute => {
                self.abs[ev.code as usize].value = ev.value;
                self.abs_moved = true;
            }
            (EV_SW, SW_LID) if self.class.lid => self.set_lid(ev.value != 0, out),
            _ => {}
        }
        false
    }

    fn key(&mut self, time: u32, code: u32, down: bool, held: &mut Held, out: &mut Vec<BackendEvent>) -> bool {
        let wanted = if is_key(code as usize) {
            self.class.keyboard
        } else {
            (0x110..=0x117).contains(&code) && (self.class.pointer || self.class.absolute)
        };
        let at = self.pressed.iter().position(|&c| c == code);
        match (down, at) {
            (true, None) if wanted => {
                self.pressed.push(code);
                if held.press(code) {
                    emit(out, time, code, true);
                }
                is_typing_key(code) && !held.modifier()
            }
            (false, Some(i)) => {
                self.pressed.remove(i);
                if held.release(code) {
                    emit(out, time, code, false);
                }
                false
            }
            _ => false,
        }
    }

    /// Kare sonu: biriken hareket ve tekerleği ilet.
    fn flush(&mut self, us: u64, cfg: &InputConfig, out: &mut Vec<BackendEvent>) {
        let time = (us / 1000) as u32;
        if let Some(tp) = &mut self.touchpad {
            tp.frame(us, out);
            return;
        }
        let (dx, dy) = std::mem::take(&mut self.rel);
        if dx != 0.0 || dy != 0.0 {
            let g = mouse_gain(self.vel.update(us, dx, dy), cfg.sensitivity);
            out.push(BackendEvent::Motion { time, dx: dx * g, dy: dy * g, raw_dx: dx, raw_dy: dy });
        }
        if std::mem::take(&mut self.abs_moved) {
            let pos = |a: &AbsInfo| ((a.value as f64 - a.min as f64) / (a.max as f64 - a.min as f64).max(1.0)).clamp(0.0, 1.0);
            out.push(BackendEvent::MotionAbs { time, output: 0, x: pos(&self.abs[0]), y: pos(&self.abs[1]) });
        }
        let (mut wx, mut wy) = std::mem::take(&mut self.wheel);
        if wx != 0 || wy != 0 {
            if cfg.natural_scroll {
                (wx, wy) = (wx.saturating_neg(), wy.saturating_neg());
            }
            let px = |v: i32| v as f64 / 120.0 * WHEEL_PX;
            out.push(BackendEvent::Scroll {
                time,
                source: ScrollSource::Wheel,
                dx: px(wx),
                dy: px(wy),
                v120: (wx, wy),
                stop: false,
            });
        }
    }

    /// SYN_DROPPED sonrası gerçek durumu çekirdekten al.
    fn resync(&mut self, time: u32, held: &mut Held, out: &mut Vec<BackendEvent>) {
        let fd = self.fd();
        let mut keys = [0u8; 96];
        let have_keys = unsafe { ioctl(fd, ioc(2, b'E', 0x18, keys.len()), keys.as_mut_ptr()) }.is_ok();
        if let Some(tp) = &mut self.touchpad {
            let slots = |code: u16| {
                let mut b = [0i32; 65];
                b[0] = code as i32;
                unsafe { ioctl(fd, ioc(2, b'E', 0x0a, size_of_val(&b)), b.as_mut_ptr()) }.map(|_| b)
            };
            let q = [ABS_MT_TRACKING_ID, ABS_MT_POSITION_X, ABS_MT_POSITION_Y].map(slots);
            if let [Ok(id), Ok(x), Ok(y)] = q {
                let tool = slots(ABS_MT_TOOL_TYPE).unwrap_or([0; 65]);
                for i in 0..64 {
                    tp.sync_slot(i, id[i + 1], x[i + 1], y[i + 1], tool[i + 1] == 2);
                }
            }
            if let Ok(s) = abs_info(fd, ABS_MT_SLOT) {
                tp.set_current_slot(s.value);
            }
            if have_keys {
                for code in 0x110..=0x117u16 {
                    tp.event(EV_KEY, code, bit(&keys, code as usize) as i32);
                }
            }
            return;
        }
        if have_keys {
            for code in 1..0x300u32 {
                let down = bit(&keys, code as usize);
                if down != self.pressed.contains(&code) {
                    self.key(time, code, down, held, out);
                }
            }
        }
        if self.class.absolute {
            for (i, code) in [ABS_X, ABS_Y].into_iter().enumerate() {
                if let Ok(a) = abs_info(fd, code) {
                    self.abs[i] = a;
                    self.abs_moved = true;
                }
            }
        }
        self.query_lid(out);
    }

    /// Aygıt kapanmadan önce basılı her şeyi bırak.
    pub fn release_all(&mut self, held: &mut Held, out: &mut Vec<BackendEvent>) {
        let now = jw_sys::now_ns() / 1000;
        for code in std::mem::take(&mut self.pressed) {
            if held.release(code) {
                emit(out, (now / 1000) as u32, code, false);
            }
        }
        if let Some(tp) = &mut self.touchpad {
            tp.reset(now, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use BackendEvent::*;
    use std::os::unix::net::UnixStream;

    #[test]
    fn class_description() {
        let c = Class { keyboard: true, lid: true, ..Class::default() };
        assert_eq!(c.describe(), "klavye, kapak");
    }

    #[test]
    fn layouts_and_ioctls() {
        assert_eq!((size_of::<InputEvent>(), size_of::<AbsInfo>()), (24, 24));
        assert_eq!((std::mem::offset_of!(InputEvent, ty), std::mem::offset_of!(InputEvent, value)), (16, 20));
        assert_eq!(ioc(2, b'E', 0x06, 256), 0x81004506);
        assert_eq!(ioc(2, b'E', 0x09, 8), 0x80084509);
        assert_eq!(ioc(2, b'E', 0x0a, 68), 0x8044450a);
        assert_eq!(ioc(2, b'E', 0x18, 96), 0x80604518);
        assert_eq!(ioc(2, b'E', 0x1b, 8), 0x8008451b);
        assert_eq!(ioc(2, b'E', 0x21, 96), 0x80604521);
        assert_eq!(ior::<AbsInfo>(b'E', 0x75), 0x80184575);
        assert_eq!(iow::<i32>(b'E', 0xa0), 0x400445a0);
    }

    fn caps(ev: u64, key: &[(usize, u64)], rel: u64, abs: u64, sw: u64, props: u64) -> Caps {
        let mut k = vec![0u8; 96];
        for &(word, v) in key {
            k[word * 8..word * 8 + 8].copy_from_slice(&v.to_le_bytes());
        }
        let b = |v: u64| v.to_le_bytes().to_vec();
        Caps { ev: b(ev), key: k, rel: b(rel), abs: b(abs), sw: b(sw), led: vec![], props: b(props) }
    }

    /// Bu makinenin /sys/class/input değerleri.
    #[test]
    fn classifies_this_laptop() {
        let c = Class::default();
        let kbd = caps(0x120013, &[(0, 0xfffffffffffffffe)], 0, 0, 0, 0);
        assert_eq!(kbd.classify(), Class { keyboard: true, ..c });
        let tp = caps(0x1b, &[(5, 0xe520), (4, 0x10000)], 0, 0x2e0800000000003, 0, 5);
        assert_eq!(tp.classify(), Class { touchpad: true, ..c });
        let mouse = caps(0x17, &[(4, 0x30000)], 0x903, 0, 0, 0);
        assert_eq!(mouse.classify(), Class { pointer: true, ..c });
        assert_eq!(caps(0x21, &[], 0, 0, 1, 0).classify(), Class { lid: true, ..c });
        assert!(!caps(0x21, &[], 0, 0, 4, 0).classify().any(), "ses jakı");
        assert!(!caps(0x40001, &[], 0, 0, 0, 0).classify().any(), "PC hoparlörü");
        let touchscreen = caps(0xb, &[(5, 0x400)], 0, 0x260800000000003, 0, 2);
        assert!(!touchscreen.classify().any());
        let gamepad = caps(0xb, &[(4, 0x7fdb000000000000)], 0, 0x3003f, 0, 0);
        assert!(!gamepad.classify().any());
    }

    #[test]
    fn sysfs_devices_classify() {
        let Ok(dir) = std::fs::read_dir("/sys/class/input") else { return };
        for e in dir.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("event")) {
            let p = e.path().join("device");
            let name = std::fs::read_to_string(p.join("name")).unwrap_or_default();
            let c = Caps::from_sysfs(&p).unwrap().classify();
            println!("{:?} {:40} {c:?}", e.file_name(), name.trim());
            if name.contains("HDMI/DP") || name.contains("PC Speaker") {
                assert!(!c.any());
            }
        }
    }

    fn device(class: Class) -> (Device, UnixStream) {
        let (a, b) = UnixStream::pair().unwrap();
        a.set_nonblocking(true).unwrap();
        (Device::with(a.into(), class, "test".into()), b)
    }

    fn write(s: &mut UnixStream, evs: &[(u16, u16, i32)]) {
        for (i, &(ty, code, value)) in evs.iter().enumerate() {
            let mut b = Vec::new();
            b.extend(5i64.to_ne_bytes());
            b.extend((i as i64 * 1000).to_ne_bytes());
            b.extend(ty.to_ne_bytes());
            b.extend(code.to_ne_bytes());
            b.extend(value.to_ne_bytes());
            s.write_all(&b).unwrap();
        }
    }

    const SYN: (u16, u16, i32) = (0, 0, 0);

    #[test]
    fn mouse_frames_wheel_and_buttons() {
        let (mut d, mut s) = device(Class { pointer: true, ..Default::default() });
        d.hi_res = true;
        let (cfg, mut held, mut out) = (InputConfig::default(), Held::default(), vec![]);
        write(&mut s, &[(2, 0, 3), (2, 1, -2), SYN, (2, 8, -1), (2, 0xb, -120), SYN, (2, 0, 1), (1, 0x110, 1), SYN, (1, 0x110, 0), SYN]);
        d.read(&cfg, &mut held, &mut out).unwrap();
        assert_eq!(out.len(), 5, "{out:?}");
        assert!(matches!(out[0], Motion { raw_dx: 3.0, raw_dy: -2.0, time: 5002, .. }), "{:?}", out[0]);
        assert!(matches!(out[1], Scroll { dy: 15.0, dx: 0.0, v120: (0, 120), source: ScrollSource::Wheel, stop: false, .. }));
        assert!(matches!(out[2], Motion { raw_dx: 1.0, .. }));
        assert!(matches!(out[3], Button { code: BTN_LEFT, pressed: true, .. }));
        assert!(matches!(out[4], Button { code: BTN_LEFT, pressed: false, .. }));
        // hi-res bildirmeyen fare
        d.hi_res = false;
        out.clear();
        write(&mut s, &[(2, 8, 1), SYN]);
        d.read(&InputConfig { natural_scroll: true, ..cfg }, &mut held, &mut out).unwrap();
        assert!(matches!(out[..], [Scroll { v120: (0, 120), .. }]));
        drop(s);
        assert!(d.read(&InputConfig::default(), &mut held, &mut out).is_err());
    }

    #[test]
    fn keys_are_shared_between_keyboards() {
        let k = Class { keyboard: true, ..Default::default() };
        let ((mut a, mut sa), (mut b, mut sb)) = (device(k), device(k));
        let (cfg, mut held, mut out) = (InputConfig::default(), Held::default(), vec![]);
        write(&mut sa, &[(1, 30, 1), SYN, (1, 30, 2), SYN]);
        write(&mut sb, &[(1, 30, 1), SYN]);
        assert!(a.read(&cfg, &mut held, &mut out).unwrap(), "yazı tuşu");
        b.read(&cfg, &mut held, &mut out).unwrap();
        a.release_all(&mut held, &mut out);
        assert_eq!(out.len(), 1);
        write(&mut sb, &[(1, 30, 0), SYN, (1, 48, 0), SYN]);
        b.read(&cfg, &mut held, &mut out).unwrap();
        assert!(matches!(out[..], [Key { code: 30, pressed: true, .. }, Key { code: 30, pressed: false, .. }]), "{out:?}");
        // SUPER+harf touchpad'i susturmaz.
        write(&mut sa, &[(1, 125, 1), (1, 30, 1), SYN]);
        assert!(!a.read(&cfg, &mut held, &mut out).unwrap());
    }

    #[test]
    fn dropped_events_are_ignored_until_report() {
        let (mut d, mut s) = device(Class { pointer: true, ..Default::default() });
        let (cfg, mut held, mut out) = (InputConfig::default(), Held::default(), vec![]);
        write(&mut s, &[(0, 3, 0), (2, 0, 100), (1, 0x110, 1), SYN, (2, 0, 1), SYN]);
        d.read(&cfg, &mut held, &mut out).unwrap();
        assert!(matches!(out[..], [Motion { raw_dx: 1.0, .. }]), "{out:?}");
    }

    #[test]
    fn lid_reports_changes_only() {
        let (mut d, mut s) = device(Class { lid: true, ..Default::default() });
        let (cfg, mut held, mut out) = (InputConfig::default(), Held::default(), vec![]);
        write(&mut s, &[(5, 0, 0), SYN, (5, 0, 1), SYN, (5, 0, 1), SYN, (5, 0, 0), SYN]);
        d.read(&cfg, &mut held, &mut out).unwrap();
        assert_eq!(out, [Lid { closed: true }, Lid { closed: false }]);
    }

    #[test]
    fn typing_keys() {
        assert!(is_typing_key(30) && is_typing_key(57));
        assert!(!is_typing_key(29) && !is_typing_key(42) && !is_typing_key(103) && !is_typing_key(1) && !is_typing_key(15));
    }
}

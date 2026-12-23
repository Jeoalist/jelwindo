//! Ekransız arka uç: çıktılar bellektedir, girişler [`HeadlessHandle`] ile enjekte edilir.

use crate::shadow::Shadow;
use crate::{Backend, BackendEvent, CursorImage, Frame, InputConfig, OutputInfo, Rect};
use jw_sys::{Epoll, Timer};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// Testin gördüğü durum.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeadlessState {
    pub dpms: bool,
    pub leds: (bool, bool, bool),
    /// (çıktı, x, y)
    pub cursor_pos: (usize, i32, i32),
    /// (genişlik, yükseklik) ya da gizli
    pub cursor: Option<(i32, i32)>,
    pub input_config: Option<InputConfig>,
    pub vt: Option<u32>,
}

#[derive(Default)]
struct LastFrame {
    pixels: Vec<u8>,
    w: i32,
    h: i32,
    count: u64,
    damage: Vec<Rect>,
}

#[derive(Default)]
struct Shared {
    inject: Vec<BackendEvent>,
    resize: Option<Vec<(i32, i32)>>,
    frames: Vec<LastFrame>,
    state: HeadlessState,
}

/// Başka iş parçacığından da kullanılabilir.
#[derive(Clone)]
pub struct HeadlessHandle {
    shared: Arc<Mutex<Shared>>,
    wake: Arc<File>,
}

fn lock(m: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl HeadlessHandle {
    fn wake(&self) {
        let _ = (&*self.wake).write(&[1]);
    }
    /// Olayı kuyruğa koyar; sonraki `dispatch` iletir.
    pub fn inject(&self, ev: BackendEvent) {
        lock(&self.shared).inject.push(ev);
        self.wake();
    }
    /// Çıktı listesini değiştirir (OutputsChanged üretir).
    pub fn set_outputs(&self, outputs: &[(i32, i32)]) {
        lock(&self.shared).resize = Some(outputs.to_vec());
        self.wake();
    }
    /// Son gösterilen kare: (genişlik, yükseklik, sıkışık XRGB8888).
    pub fn last_frame(&self, output: usize) -> Option<(i32, i32, Vec<u8>)> {
        let s = lock(&self.shared);
        s.frames.get(output).filter(|f| f.count > 0).map(|f| (f.w, f.h, f.pixels.clone()))
    }
    pub fn frame_count(&self, output: usize) -> u64 {
        lock(&self.shared).frames.get(output).map_or(0, |f| f.count)
    }
    /// Son `end_frame`'in hasarı.
    pub fn last_damage(&self, output: usize) -> Vec<Rect> {
        lock(&self.shared).frames.get(output).map(|f| f.damage.clone()).unwrap_or_default()
    }
    pub fn state(&self) -> HeadlessState {
        lock(&self.shared).state.clone()
    }
}

struct Output {
    shadow: Shadow,
    pending: bool,
    seq: u32,
}

pub struct Headless {
    infos: Vec<OutputInfo>,
    outputs: Vec<Output>,
    shared: Arc<Mutex<Shared>>,
    pipe: File,
    /// Yazma ucu hep açık kalmalı: kol düşürülünce boru HUP verir, epoll sürekli uyanırdı.
    _wake: Arc<File>,
    timer: Timer,
    ep: Epoll,
}

const REFRESH: Duration = Duration::from_nanos(16_666_667);

impl Headless {
    pub fn new(outputs: &[(i32, i32)]) -> io::Result<(Headless, HeadlessHandle)> {
        let (r, w) = jw_sys::pipe()?;
        jw_sys::set_nonblocking(r.as_raw_fd())?;
        // Dolu borudaki yazma testi kilitlemesin; uyandırma zaten bekliyordur.
        jw_sys::set_nonblocking(w.as_raw_fd())?;
        let shared = Arc::new(Mutex::new(Shared::default()));
        lock(&shared).state.dpms = true;
        let (ep, timer) = (Epoll::new()?, Timer::new()?);
        ep.add(r.as_raw_fd(), 0, true, false)?;
        ep.add(timer.as_raw_fd(), 1, true, false)?;
        let handle = HeadlessHandle { shared: shared.clone(), wake: Arc::new(w.into()) };
        let _wake = handle.wake.clone();
        let mut h = Headless { infos: vec![], outputs: vec![], shared, pipe: r.into(), _wake, timer, ep };
        h.configure(outputs);
        Ok((h, handle))
    }

    fn configure(&mut self, outputs: &[(i32, i32)]) {
        let sizes: Vec<_> = outputs.iter().map(|&(w, h)| (w.clamp(1, 16384), h.clamp(1, 16384))).collect();
        self.infos = sizes
            .iter()
            .enumerate()
            .map(|(i, &(w, h))| OutputInfo {
                name: format!("HEADLESS-{}", i + 1),
                make: "jelwindo".into(),
                model: "headless".into(),
                w,
                h,
                refresh_mhz: 60_000,
                mm_w: 0,
                mm_h: 0,
                modes: vec![(w, h, 60_000)],
            })
            .collect();
        self.outputs = sizes.iter().map(|&(w, h)| Output { shadow: Shadow::new(w, h), pending: false, seq: 0 }).collect();
        lock(&self.shared).frames = sizes.iter().map(|_| LastFrame::default()).collect();
    }

    fn dpms(&self) -> bool {
        lock(&self.shared).state.dpms
    }
}

/// [`crate::open_headless`] ile aynı, artı test kolu.
pub fn open_headless_with_handle(outputs: &[(i32, i32)]) -> io::Result<(Box<dyn Backend>, HeadlessHandle)> {
    let (b, h) = Headless::new(outputs)?;
    Ok((Box::new(b), h))
}

impl Backend for Headless {
    fn fds(&self) -> Vec<RawFd> {
        vec![self.ep.as_raw_fd()]
    }

    fn dispatch(&mut self, out: &mut Vec<BackendEvent>) -> io::Result<()> {
        let mut evs = Vec::new();
        self.ep.wait(&mut evs, 0)?;
        for e in &evs {
            if e.token == 0 {
                let mut b = [0u8; 256];
                while matches!(self.pipe.read(&mut b), Ok(n) if n > 0) {}
            } else {
                self.timer.ack();
                for (i, o) in self.outputs.iter_mut().enumerate().filter(|(_, o)| o.pending) {
                    o.pending = false;
                    out.push(BackendEvent::Presented { output: i, time_ns: jw_sys::now_ns(), seq: o.seq });
                }
            }
        }
        let resize = lock(&self.shared).resize.take();
        if let Some(r) = resize {
            self.configure(&r);
            out.push(BackendEvent::OutputsChanged);
        }
        out.append(&mut lock(&self.shared).inject);
        Ok(())
    }

    fn outputs(&self) -> &[OutputInfo] {
        &self.infos
    }

    fn begin_frame(&mut self, output: usize) -> Option<Frame<'_>> {
        if !self.dpms() {
            return None;
        }
        let i = self.infos.get(output)?;
        let o = self.outputs.get_mut(output).filter(|o| !o.pending)?;
        let s = &mut o.shadow;
        Some(Frame { pixels: &mut s.pixels, stride: s.stride, w: i.w, h: i.h, age: s.valid as u32 })
    }

    fn end_frame(&mut self, output: usize, damage: &[Rect]) -> io::Result<()> {
        let o = self.outputs.get_mut(output).ok_or(io::ErrorKind::InvalidInput)?;
        if o.pending {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        o.shadow.valid = true;
        o.pending = true;
        o.seq += 1;
        let mut s = lock(&self.shared);
        let f = &mut s.frames[output];
        f.pixels.clone_from(&o.shadow.pixels);
        (f.w, f.h) = (self.infos[output].w, self.infos[output].h);
        f.count += 1;
        f.damage = damage.to_vec();
        self.timer.set(Some(REFRESH))
    }

    fn set_cursor(&mut self, img: Option<CursorImage<'_>>) {
        lock(&self.shared).state.cursor = img.map(|i| (i.w, i.h));
    }
    fn move_cursor(&mut self, output: usize, x: i32, y: i32) {
        lock(&self.shared).state.cursor_pos = (output, x, y);
    }
    /// false: imleç kareye çizilsin ki testler görebilsin.
    fn has_hw_cursor(&self) -> bool {
        false
    }
    fn switch_vt(&mut self, vt: u32) {
        lock(&self.shared).state.vt = Some(vt);
    }
    fn set_dpms(&mut self, on: bool) {
        let mut s = lock(&self.shared);
        let was = std::mem::replace(&mut s.state.dpms, on);
        if on && !was {
            for o in &mut self.outputs {
                o.pending = true; // DRM'deki gibi: açılınca Presented gelir
            }
            let _ = self.timer.set(Some(REFRESH));
        }
    }
    /// Sunucu ekran dışı GPU çizimi yapabilsin: açılış GPU'sununki, yoksa ilk render düğümü.
    fn render_node(&self) -> Option<PathBuf> {
        let mut nodes: Vec<PathBuf> = std::fs::read_dir("/dev/dri")
            .ok()?
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
            .map(|e| e.path())
            .collect();
        nodes.sort_by_key(|p| {
            let sys = Path::new("/sys/class/drm").join(p.file_name().unwrap_or_default()).join("device/boot_vga");
            (!std::fs::read_to_string(sys).is_ok_and(|s| s.trim() == "1"), p.clone())
        });
        nodes.into_iter().next()
    }
    fn set_input_config(&mut self, cfg: &InputConfig) {
        lock(&self.shared).state.input_config = Some(cfg.clone());
    }
    fn set_leds(&mut self, caps: bool, num: bool, scroll: bool) {
        lock(&self.shared).state.leds = (caps, num, scroll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_headless;

    fn wait(b: &mut dyn Backend) -> Vec<BackendEvent> {
        let ep = Epoll::new().unwrap();
        for fd in b.fds() {
            ep.add(fd, 0, true, false).unwrap();
        }
        let mut evs = vec![];
        ep.wait(&mut evs, 1000).unwrap();
        assert!(!evs.is_empty(), "uyanma yok");
        let mut out = vec![];
        b.dispatch(&mut out).unwrap();
        out
    }

    #[test]
    fn frame_cycle_injection_and_resize() {
        let (mut b, h) = open_headless_with_handle(&[(8, 4), (2, 2)]).unwrap();
        assert_eq!(b.outputs().len(), 2);
        let f = b.begin_frame(0).unwrap();
        assert_eq!((f.age, f.w, f.h, f.stride, f.pixels.len()), (0, 8, 4, 32, 128));
        f.pixels.fill(7);
        assert!(h.last_frame(0).is_none());
        b.end_frame(0, &[Rect { x: 0, y: 0, w: 8, h: 4 }]).unwrap();
        assert!(b.begin_frame(0).is_none());
        assert!(b.end_frame(0, &[]).is_err());
        assert!(matches!(wait(&mut *b)[..], [BackendEvent::Presented { output: 0, seq: 1, .. }]));
        assert_eq!(b.begin_frame(0).unwrap().age, 1);
        assert_eq!(h.last_frame(0).unwrap(), (8, 4, vec![7; 128]));
        assert_eq!((h.frame_count(0), h.frame_count(1)), (1, 0));

        let key = BackendEvent::Key { time: 1, code: 30, pressed: true };
        let (h2, k2) = (h.clone(), key.clone());
        std::thread::spawn(move || h2.inject(k2)).join().unwrap();
        assert_eq!(wait(&mut *b), [key]);

        h.set_outputs(&[(3, 3)]);
        assert_eq!(wait(&mut *b), [BackendEvent::OutputsChanged]);
        assert_eq!((b.outputs().len(), b.begin_frame(0).unwrap().age), (1, 0));
        assert!(b.begin_frame(5).is_none());
    }

    #[test]
    fn dpms_and_gpu_defaults() {
        let (mut b, h) = open_headless_with_handle(&[(2, 2)]).unwrap();
        b.set_dpms(false);
        assert!(b.begin_frame(0).is_none() && !h.state().dpms);
        b.set_dpms(true);
        assert!(matches!(wait(&mut *b)[..], [BackendEvent::Presented { .. }]));
        assert!(b.begin_frame(0).is_some());
        assert!(b.drm_fd().is_none() && b.scanout_formats(0).is_empty() && !b.test_fb(0, 1));
        let e = b.present_fb(0, 1, None, &[]).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Unsupported);
        println!("render düğümü: {:?}", b.render_node());
    }

    #[test]
    fn idle_without_handle_stays_asleep() {
        let b = open_headless(&[(64, 64)]).unwrap();
        let ep = Epoll::new().unwrap();
        ep.add(b.fds()[0], 0, true, false).unwrap();
        let mut evs = Vec::new();
        ep.wait(&mut evs, 20).unwrap();
        assert!(evs.is_empty(), "{evs:?}");
    }
}

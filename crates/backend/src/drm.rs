//! Gerçek donanım arka ucu: logind + KMS + evdev + udev birleşimi.

use crate::input::{Inputs, TOKEN_BASE};
use crate::kms::Card;
use crate::logind::{Logind, LogindEvent};
use crate::uevent::Uevents;
use crate::{Backend, BackendEvent, CursorImage, Dmabuf, Frame, InputConfig, OutputInfo, Rect, err};
use jw_sys::{Epoll, Timer};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::time::Duration;

const T_BUS: u64 = 1;
const T_UEVENT: u64 = 2;
const T_TIMER: u64 = 3;
const T_DRM: u64 = 4;

pub struct DrmBackend {
    // Drop sırası önemli: önce ekran ve girişler kapanır, en son logind denetimi bırakılır.
    card: Card,
    render: Option<File>,
    inputs: Inputs,
    uevents: Uevents,
    timer: Timer,
    ep: Epoll,
    logind: Logind,
    dev: (u32, u32),
    render_path: Option<PathBuf>,
    /// dispatch dışında oluşan olaylar.
    queue: Vec<BackendEvent>,
    dead: bool,
}

/// Bağlı ekranı olan kartın düğümü; birden çoksa dahili panelli, sonra açılış GPU'su olan yeğlenir.
pub fn pick_card() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("JW_DRM_DEVICE") {
        return Some(p.into());
    }
    let names: Vec<String> = std::fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let is_card = |n: &str| n.strip_prefix("card").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
    names
        .iter()
        .filter(|n| is_card(n))
        .map(|card| {
            let sys = Path::new("/sys/class/drm");
            let connected: Vec<&String> = names
                .iter()
                .filter(|n| n.strip_prefix(card.as_str()).is_some_and(|r| r.starts_with('-')))
                .filter(|n| std::fs::read_to_string(sys.join(n).join("status")).is_ok_and(|s| s.trim() == "connected"))
                .collect();
            let internal = connected.iter().any(|n| ["-eDP-", "-LVDS-", "-DSI-"].iter().any(|t| n.contains(t)));
            let boot = std::fs::read_to_string(sys.join(card).join("device/boot_vga")).is_ok_and(|s| s.trim() == "1");
            ((!connected.is_empty(), internal, boot), card)
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, card)| Path::new("/dev/dri").join(card))
}

/// Birincil düğümün (card*) bağlı olduğu GPU'nun render düğümü.
pub fn render_node_of(card: &Path) -> Option<PathBuf> {
    let dir = Path::new("/sys/class/drm").join(card.file_name()?).join("device/drm");
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        .map(|e| Path::new("/dev/dri").join(e.file_name()))
}

impl DrmBackend {
    pub fn open(cfg: &InputConfig, prefs: &[(String, i32, i32, i32)]) -> io::Result<DrmBackend> {
        let path = pick_card().ok_or_else(|| err("DRM kartı bulunamadı"))?;
        let dev = jw_sys::dev_numbers(&path)?;
        let mut logind = Logind::take_control()?;
        let (fd, active) = logind.take_device(dev.0, dev.1).map_err(|e| err(format!("{}: {e}", path.display())))?;
        jw_sys::set_nonblocking(fd.as_raw_fd())?;
        let mut card = Card::new(fd, prefs)?;
        // GBM ayrı bir dosya tanımı kullanmalı: aynı tanımda GEM tutamaçları ortaktır ve bizim
        // kapattığımız tutamaç Mesa'nınkini geçersiz kılardı.
        let render_path = render_node_of(&path);
        let render = render_path.as_ref().and_then(|p| File::options().read(true).write(true).open(p).ok());
        card.shared_handles = render.is_none();
        let ep = Epoll::new()?;
        let timer = Timer::new()?;
        let uevents = Uevents::new()?;
        ep.add(logind.fd(), T_BUS, true, false)?;
        ep.add(uevents.fd(), T_UEVENT, true, false)?;
        ep.add(timer.as_raw_fd(), T_TIMER, true, false)?;
        ep.add(card.fd(), T_DRM, true, false)?;
        if !active {
            card.pause();
        }
        card.scan(active)?;
        let mut b = DrmBackend {
            card,
            render,
            inputs: Inputs::new(cfg),
            uevents,
            timer,
            ep,
            logind,
            dev,
            render_path,
            queue: vec![],
            dead: false,
        };
        b.queue.push(BackendEvent::Note(format!("{}: {}", path.display(), b.card.describe())));
        b.inputs.scan(&mut b.logind, &b.ep, &mut b.queue);
        if !active {
            b.queue.push(BackendEvent::SessionPaused);
        }
        b.arm(None);
        Ok(b)
    }

    /// Zamanlayıcıyı kur: bekleyen olay varsa hemen, yoksa en yakın touchpad süresi (µs).
    fn arm(&mut self, deadline: Option<u64>) {
        let now = jw_sys::now_ns() / 1000;
        let after = if !self.queue.is_empty() || self.card.has_events() || self.logind.has_events() {
            Some(Duration::ZERO)
        } else {
            deadline.map(|d| Duration::from_micros(d.saturating_sub(now)))
        };
        let _ = self.timer.set(after);
    }

    /// `dispatch` dışından çağrılan işlevlerin ürettiği olaylar için uyandır. Yalnızca erkene
    /// çeker; kurulu touchpad süresini bozmaz.
    fn wake(&mut self) {
        if !self.queue.is_empty() || self.card.has_events() || self.logind.has_events() {
            let _ = self.timer.set(Some(Duration::ZERO));
        }
    }

    fn logind_events(&mut self, out: &mut Vec<BackendEvent>) {
        while let Some(ev) = self.logind.next_event() {
            match ev {
                LogindEvent::Pause { major, minor, kind } => {
                    if (major, minor) == self.dev {
                        if kind == "gone" {
                            eprintln!("jw-backend: ekran kartı kayboldu");
                            self.dead = true;
                            out.push(BackendEvent::Quit);
                        }
                        // "pause"a geç yanıt verirsek ardından bir de "force" gelebilir.
                        if self.card.pause() {
                            out.push(BackendEvent::SessionPaused);
                        }
                    } else {
                        self.inputs.pause(major, minor, &self.ep, out);
                    }
                    if kind == "pause" {
                        if let Err(e) = self.logind.pause_complete(major, minor) {
                            eprintln!("jw-backend: PauseDeviceComplete: {e}");
                        }
                    }
                }
                LogindEvent::Resume { major, minor, fd } => {
                    if (major, minor) == self.dev {
                        // DRM için gelen fd aynı dosya tanımıdır; eldeki kullanılmaya devam eder.
                        let changed = self.card.resume();
                        out.push(BackendEvent::SessionResumed);
                        if changed {
                            out.push(BackendEvent::OutputsChanged);
                        }
                    } else if let Some(fd) = fd {
                        self.inputs.resume(major, minor, fd, &self.ep, out);
                    }
                }
                LogindEvent::Removed => {
                    self.dead = true;
                    out.push(BackendEvent::Quit);
                }
            }
        }
    }
}

impl Backend for DrmBackend {
    fn fds(&self) -> Vec<RawFd> {
        // İç içe epoll: aygıt takılıp çıkarılsa da dışarıya hep tek fd görünür.
        vec![self.ep.as_raw_fd()]
    }

    fn dispatch(&mut self, out: &mut Vec<BackendEvent>) -> io::Result<()> {
        if self.dead {
            out.push(BackendEvent::Quit);
            let _ = self.timer.set(None);
            return Ok(());
        }
        out.append(&mut self.queue);
        let mut evs = Vec::new();
        self.ep.wait(&mut evs, 0)?;
        for e in evs {
            match e.token {
                T_BUS => {
                    if let Err(e) = self.logind.read() {
                        // Veri yolu gittiyse denetim de gitmiştir; aygıtlar artık bizim değil.
                        eprintln!("jw-backend: logind bağlantısı koptu: {e}");
                        self.dead = true;
                        let _ = self.ep.remove(self.logind.fd());
                        out.push(BackendEvent::Quit);
                        return Ok(());
                    }
                }
                T_UEVENT => {
                    let c = self.uevents.read();
                    if c.input {
                        self.inputs.scan(&mut self.logind, &self.ep, out);
                    }
                    if c.drm {
                        match self.card.scan(true) {
                            Ok(true) => out.push(BackendEvent::OutputsChanged),
                            Ok(false) => {}
                            Err(e) => eprintln!("jw-backend: ekranlar taranamadı: {e}"),
                        }
                    }
                }
                T_TIMER => self.timer.ack(),
                T_DRM => {
                    if let Err(e) = self.card.read_events() {
                        eprintln!("jw-backend: DRM olayları okunamadı: {e}");
                        let _ = self.ep.remove(self.card.fd());
                        self.dead = true;
                        out.push(BackendEvent::Quit);
                        return Ok(());
                    }
                }
                t if t > TOKEN_BASE => self.inputs.read(t, &self.ep, out),
                _ => {}
            }
        }
        self.logind_events(out);
        self.card.take_events(out);
        let next = self.inputs.timeouts(jw_sys::now_ns() / 1000, out);
        self.arm(next);
        Ok(())
    }

    fn outputs(&self) -> &[OutputInfo] {
        self.card.infos()
    }
    fn begin_frame(&mut self, output: usize) -> Option<Frame<'_>> {
        self.card.begin_frame(output)
    }
    fn end_frame(&mut self, output: usize, damage: &[Rect]) -> io::Result<()> {
        let r = self.card.end_frame(output, damage);
        self.wake();
        r
    }
    fn set_cursor(&mut self, img: Option<CursorImage<'_>>) {
        self.card.set_cursor(img);
    }
    fn move_cursor(&mut self, output: usize, x: i32, y: i32) {
        self.card.move_cursor(output, x, y);
    }
    fn has_hw_cursor(&self) -> bool {
        self.card.has_cursor()
    }
    fn switch_vt(&mut self, vt: u32) {
        if let Err(e) = self.logind.switch_to(vt) {
            eprintln!("jw-backend: VT {vt}: {e}");
        }
    }
    fn forget_frames(&mut self) {
        self.card.forget_frames();
    }
    fn set_dpms(&mut self, on: bool) {
        self.card.set_dpms(on);
        self.wake();
    }
    fn render_node(&self) -> Option<PathBuf> {
        self.render_path.clone()
    }
    fn drm_fd(&self) -> Option<RawFd> {
        Some(self.render.as_ref().map_or(self.card.fd(), |f| f.as_raw_fd()))
    }
    fn scanout_formats(&self, output: usize) -> Vec<(u32, Vec<u64>)> {
        self.card.scanout_formats(output)
    }
    fn import_fb(&mut self, buf: &Dmabuf) -> io::Result<u32> {
        self.card.import_fb(buf)
    }
    fn destroy_fb(&mut self, fb: u32) {
        self.card.destroy_fb(fb);
    }
    fn present_fb(&mut self, output: usize, fb: u32, fence: Option<OwnedFd>, damage: &[Rect]) -> io::Result<()> {
        let r = self.card.present_fb(output, fb, fence, damage);
        self.wake();
        r
    }
    fn test_fb(&mut self, output: usize, fb: u32) -> bool {
        self.card.test_fb(output, fb)
    }
    fn set_input_config(&mut self, cfg: &InputConfig) {
        self.inputs.set_config(cfg);
    }
    fn set_leds(&mut self, caps: bool, num: bool, scroll: bool) {
        self.inputs.set_leds((caps, num, scroll));
    }
    fn set_preferred_modes(&mut self, modes: &[(String, i32, i32, i32)]) {
        self.card.set_preferences(modes);
        match self.card.scan(false) {
            Ok(true) => self.queue.push(BackendEvent::OutputsChanged),
            Ok(false) => {}
            Err(e) => eprintln!("jw-backend: mod değiştirilemedi: {e}"),
        }
        self.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_connected_card() {
        let Some(card) = pick_card() else { return eprintln!("DRM yok, atlandı") };
        println!("{card:?} -> {:?}", render_node_of(&card));
        if let Some(r) = render_node_of(&card) {
            assert!(r.exists());
        }
    }
}

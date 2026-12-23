//! Giriş aygıtlarının yaşam döngüsü: tarama, logind ile açma, duraklatma/sürdürme.

use crate::evdev::{Caps, Device, Held};
use crate::logind::Logind;
use crate::{BackendEvent, InputConfig};
use jw_sys::Epoll;
use std::collections::HashSet;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

/// Epoll belirteçleri bu değerden başlar.
pub const TOKEN_BASE: u64 = 1 << 32;

struct Node {
    path: PathBuf,
    major: u32,
    minor: u32,
    token: u64,
    /// None: duraklatılmış ya da kopmuş.
    dev: Option<Device>,
}

pub struct Inputs {
    nodes: Vec<Node>,
    /// İlgilenmediğimiz düğümler; her taramada yeniden açılmasın.
    ignored: HashSet<PathBuf>,
    held: Held,
    cfg: InputConfig,
    leds: (bool, bool, bool),
    next: u64,
}

impl Inputs {
    pub fn new(cfg: &InputConfig) -> Inputs {
        Inputs {
            nodes: vec![],
            ignored: HashSet::new(),
            held: Held::default(),
            cfg: cfg.clone(),
            leds: (false, false, false),
            next: TOKEN_BASE,
        }
    }

    pub fn set_config(&mut self, cfg: &InputConfig) {
        self.cfg = cfg.clone();
        for tp in self.nodes.iter_mut().filter_map(|n| n.dev.as_mut()?.touchpad.as_mut()) {
            tp.set_config(cfg);
        }
    }

    pub fn set_leds(&mut self, leds: (bool, bool, bool)) {
        self.leds = leds;
        for d in self.nodes.iter_mut().filter_map(|n| n.dev.as_mut()) {
            d.set_leds(leds.0, leds.1, leds.2);
        }
    }

    /// /dev/input'u tarar; yeni aygıtları açar, gidenleri kapatır.
    pub fn scan(&mut self, logind: &mut Logind, ep: &Epoll, out: &mut Vec<BackendEvent>) {
        let mut found: Vec<PathBuf> = std::fs::read_dir("/dev/input")
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
            .map(|e| e.path())
            .collect();
        found.sort();
        self.ignored.retain(|p| found.contains(p));
        // Dosyası kapanmış (ENODEV) düğüm aynı adla yeniden gelmiş olabilir: bırakılıp yeniden alınır.
        for i in (0..self.nodes.len()).rev() {
            if !found.contains(&self.nodes[i].path) || self.nodes[i].dev.is_none() {
                let mut n = self.nodes.remove(i);
                self.close(&mut n, ep, out);
                logind.release_device(n.major, n.minor);
            }
        }
        for path in found {
            if self.nodes.iter().any(|n| n.path == path) || self.ignored.contains(&path) {
                continue;
            }
            let sys = Path::new("/sys/class/input").join(path.file_name().unwrap_or_default()).join("device");
            if Caps::from_sysfs(&sys).is_ok_and(|c| !c.classify().any()) {
                self.ignored.insert(path);
                continue;
            }
            let Ok((major, minor)) = jw_sys::dev_numbers(&path) else { continue };
            let (fd, active) = match logind.take_device(major, minor) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("jw-backend: {} açılamadı: {e}", path.display());
                    continue;
                }
            };
            self.next += 1;
            let mut n = Node { path, major, minor, token: self.next, dev: None };
            if active && !self.attach(&mut n, fd, ep, out) {
                logind.release_device(major, minor);
                self.ignored.insert(n.path);
                continue;
            }
            self.nodes.push(n);
        }
    }

    /// false = aygıt bizi ilgilendirmiyor.
    fn attach(&mut self, n: &mut Node, fd: OwnedFd, ep: &Epoll, out: &mut Vec<BackendEvent>) -> bool {
        match Device::open(fd, &self.cfg) {
            Ok(Some(mut d)) => {
                if let Err(e) = ep.add(d.fd(), n.token, true, false) {
                    eprintln!("jw-backend: {}: {e}", d.name);
                    return false;
                }
                // VT dönüşünde de yazılır: geri gelmeyen aygıt günlükten anlaşılır.
                out.push(BackendEvent::Note(format!("giriş aygıtı: {} ({})", d.name, d.class.describe())));
                d.query_lid(out);
                d.set_leds(self.leds.0, self.leds.1, self.leds.2);
                n.dev = Some(d);
                true
            }
            Ok(None) => false,
            Err(e) => {
                eprintln!("jw-backend: {} kullanılamıyor: {e}", n.path.display());
                false
            }
        }
    }

    fn close(&mut self, n: &mut Node, ep: &Epoll, out: &mut Vec<BackendEvent>) {
        if let Some(mut d) = n.dev.take() {
            let _ = ep.remove(d.fd());
            d.release_all(&mut self.held, out);
        }
    }

    fn with_node(&mut self, major: u32, minor: u32, f: impl FnOnce(&mut Inputs, &mut Node)) {
        if let Some(i) = self.nodes.iter().position(|n| (n.major, n.minor) == (major, minor)) {
            let mut n = self.nodes.remove(i);
            f(self, &mut n);
            self.nodes.insert(i, n);
        }
    }

    pub fn pause(&mut self, major: u32, minor: u32, ep: &Epoll, out: &mut Vec<BackendEvent>) {
        self.with_node(major, minor, |s, n| s.close(n, ep, out));
    }

    pub fn resume(&mut self, major: u32, minor: u32, fd: OwnedFd, ep: &Epoll, out: &mut Vec<BackendEvent>) {
        self.with_node(major, minor, |s, n| {
            s.close(n, ep, out);
            s.attach(n, fd, ep, out);
        });
    }

    pub fn read(&mut self, token: u64, ep: &Epoll, out: &mut Vec<BackendEvent>) {
        let Some(i) = self.nodes.iter().position(|n| n.token == token) else { return };
        let Some(d) = self.nodes[i].dev.as_mut() else { return };
        match d.read(&self.cfg, &mut self.held, out) {
            Ok(false) => {}
            Ok(true) => {
                let now = jw_sys::now_ns() / 1000;
                for tp in self.nodes.iter_mut().filter_map(|n| n.dev.as_mut()?.touchpad.as_mut()) {
                    tp.typing(now);
                }
            }
            Err(e) => {
                // ENODEV: söküldü ya da logind iptal etti; ayrıntı udev/logind olayıyla gelir.
                if e.kind() != io::ErrorKind::UnexpectedEof && e.raw_os_error() != Some(19) {
                    eprintln!("jw-backend: {}: {e}", self.nodes[i].path.display());
                }
                let mut n = self.nodes.remove(i);
                self.close(&mut n, ep, out);
                self.nodes.insert(i, n);
            }
        }
    }

    /// Touchpad zaman aşımları (µs). Dönüş: en yakın sonraki süre.
    pub fn timeouts(&mut self, now: u64, out: &mut Vec<BackendEvent>) -> Option<u64> {
        let tps = self.nodes.iter_mut().filter_map(|n| n.dev.as_mut()?.touchpad.as_mut());
        tps.filter_map(|tp| {
            tp.timeout(now, out);
            tp.deadline()
        })
        .min()
    }
}

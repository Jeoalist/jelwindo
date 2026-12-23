//! epoll, timerfd, signalfd, inotify sarmalayıcıları.

use crate::{cvt, cvt_retry, ffi};
use std::ffi::{CString, OsStr};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `SignalFd` ile kullanılan sinyal numaraları.
pub mod signal {
    pub const SIGHUP: i32 = 1;
    pub const SIGINT: i32 = 2;
    pub const SIGUSR1: i32 = 10;
    pub const SIGUSR2: i32 = 12;
    pub const SIGPIPE: i32 = 13;
    pub const SIGTERM: i32 = 15;
    pub const SIGCHLD: i32 = 17;
}

fn owned(fd: i32) -> io::Result<OwnedFd> {
    cvt(fd).map(|fd| unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Engellemeyen okuma; veri yoksa `Ok(0)`.
fn read_nb(fd: RawFd, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        let n = unsafe { ffi::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n >= 0 {
            return Ok(n as usize);
        }
        let e = io::Error::last_os_error();
        match e.kind() {
            io::ErrorKind::Interrupted => {}
            io::ErrorKind::WouldBlock => return Ok(0),
            _ => return Err(e),
        }
    }
}

// ---- epoll ----

/// Seviye tetiklemeli (level-triggered) epoll.
#[derive(Debug)]
pub struct Epoll {
    fd: OwnedFd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub token: u64,
    pub readable: bool,
    pub writable: bool,
    /// EPOLLHUP veya EPOLLERR. `readable` ile birlikte gelebilir: önce kalan veri okunmalı.
    pub hangup: bool,
}

impl Epoll {
    pub fn new() -> io::Result<Epoll> {
        Ok(Epoll { fd: owned(unsafe { ffi::epoll_create1(ffi::O_CLOEXEC) })? })
    }

    fn ctl(&self, op: i32, fd: RawFd, token: u64, read: bool, write: bool) -> io::Result<()> {
        let events = (if read { ffi::EPOLLIN } else { 0 }) | (if write { ffi::EPOLLOUT } else { 0 });
        let mut ev = ffi::EpollEvent { events, data: token };
        cvt(unsafe { ffi::epoll_ctl(self.fd.as_raw_fd(), op, fd, &mut ev) }).map(drop)
    }

    pub fn add(&self, fd: RawFd, token: u64, read: bool, write: bool) -> io::Result<()> {
        self.ctl(ffi::EPOLL_CTL_ADD, fd, token, read, write)
    }

    pub fn modify(&self, fd: RawFd, token: u64, read: bool, write: bool) -> io::Result<()> {
        self.ctl(ffi::EPOLL_CTL_MOD, fd, token, read, write)
    }

    /// fd kapatılmadan ÖNCE çağrılmalıdır; kopyası (dup) yaşayan bir fd kapatılsa da epoll'da kalır.
    pub fn remove(&self, fd: RawFd) -> io::Result<()> {
        self.ctl(ffi::EPOLL_CTL_DEL, fd, 0, false, false)
    }

    /// `out` önce boşaltılır. `timeout_ms < 0` süresiz bekler. EINTR'de liste boş döner.
    pub fn wait(&self, out: &mut Vec<Event>, timeout_ms: i32) -> io::Result<()> {
        out.clear();
        let mut evs = [ffi::EpollEvent { events: 0, data: 0 }; 64];
        let r = cvt(unsafe {
            ffi::epoll_wait(self.fd.as_raw_fd(), evs.as_mut_ptr(), evs.len() as i32, timeout_ms)
        });
        let n = match r {
            Ok(n) => n as usize,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => 0,
            Err(e) => return Err(e),
        };
        out.extend(evs[..n].iter().map(|e| {
            let events = e.events;
            Event {
                token: e.data,
                readable: events & ffi::EPOLLIN != 0,
                writable: events & ffi::EPOLLOUT != 0,
                hangup: events & (ffi::EPOLLHUP | ffi::EPOLLERR) != 0,
            }
        }));
        Ok(())
    }
}

impl AsRawFd for Epoll {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

// ---- timerfd ----

/// Tek atımlık CLOCK_MONOTONIC zamanlayıcı.
#[derive(Debug)]
pub struct Timer {
    fd: OwnedFd,
}

impl Timer {
    pub fn new() -> io::Result<Timer> {
        let flags = ffi::O_CLOEXEC | ffi::O_NONBLOCK;
        Ok(Timer { fd: owned(unsafe { ffi::timerfd_create(ffi::CLOCK_MONOTONIC, flags) })? })
    }

    /// Şimdiden `after` sonra bir kez çalar; `None` kapatır. Sıfır süre "hemen" demektir.
    pub fn set(&self, after: Option<Duration>) -> io::Result<()> {
        // timerfd'de 0 "kapat" anlamına gelir; bu yüzden sıfır süre 1 ns'ye yuvarlanır.
        let d = after.map_or(Duration::ZERO, |d| d.max(Duration::from_nanos(1)));
        let spec = ffi::Itimerspec {
            interval: ffi::Timespec { sec: 0, nsec: 0 },
            value: ffi::Timespec {
                sec: i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
                nsec: d.subsec_nanos() as i64,
            },
        };
        cvt(unsafe { ffi::timerfd_settime(self.fd.as_raw_fd(), 0, &spec, std::ptr::null_mut()) }).map(drop)
    }

    /// Çalmış zamanlayıcının okunabilirliğini temizler. Çalmadıysa etkisizdir.
    pub fn ack(&self) {
        let mut b = [0u8; 8];
        let _ = read_nb(self.fd.as_raw_fd(), &mut b);
    }
}

impl AsRawFd for Timer {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

// ---- signalfd ----

#[derive(Debug)]
pub struct SignalFd {
    fd: OwnedFd,
}

impl SignalFd {
    /// Sinyalleri çağıran iş parçacığında bloklar; başka iş parçacığı açılmadan önce çağrılmalıdır.
    pub fn new(signals: &[i32]) -> io::Result<SignalFd> {
        let mut set = ffi::SigSet { bits: [0; 16] };
        unsafe {
            cvt(ffi::sigemptyset(&mut set))?;
            for &s in signals {
                cvt(ffi::sigaddset(&mut set, s))?;
            }
            let fd = owned(ffi::signalfd(-1, &set, ffi::O_CLOEXEC | ffi::O_NONBLOCK))?;
            match ffi::pthread_sigmask(ffi::SIG_BLOCK, &set, std::ptr::null_mut()) {
                0 => Ok(SignalFd { fd }),
                e => Err(io::Error::from_raw_os_error(e)),
            }
        }
    }

    /// Bekleyen bir sonraki sinyal; `None` dönene dek çağrılmalıdır.
    pub fn read(&self) -> Option<i32> {
        let mut b = [0u8; 128]; // struct signalfd_siginfo; ilk alan ssi_signo
        match read_nb(self.fd.as_raw_fd(), &mut b) {
            Ok(128) => Some(i32::from_ne_bytes([b[0], b[1], b[2], b[3]])),
            _ => None,
        }
    }
}

impl AsRawFd for SignalFd {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

// ---- inotify ----

#[derive(Debug)]
pub struct Inotify {
    fd: OwnedFd,
    dirs: Vec<(i32, PathBuf)>,
}

impl Inotify {
    pub fn new() -> io::Result<Inotify> {
        let fd = owned(unsafe { ffi::inotify_init1(ffi::O_CLOEXEC | ffi::O_NONBLOCK) })?;
        Ok(Inotify { fd, dirs: Vec::new() })
    }

    /// Dizini izler (dosyayı değil: düzenleyiciler dosyayı rename ile değiştirir).
    pub fn watch_dir(&mut self, dir: &Path) -> io::Result<()> {
        let c = CString::new(dir.as_os_str().as_bytes())?;
        let mask = ffi::IN_ATTRIB
            | ffi::IN_CLOSE_WRITE
            | ffi::IN_MOVED_FROM
            | ffi::IN_MOVED_TO
            | ffi::IN_CREATE
            | ffi::IN_DELETE
            | ffi::IN_ONLYDIR;
        let wd = cvt_retry(|| unsafe { ffi::inotify_add_watch(self.fd.as_raw_fd(), c.as_ptr(), mask) })?;
        self.dirs.retain(|(w, _)| *w != wd);
        self.dirs.push((wd, dir.to_owned()));
        Ok(())
    }

    /// Değişen dosya adları, sıralı ve yinelemesiz. Boş ad (`""`): çekirdek kuyruğu taştı ya da
    /// izlenen dizin silindi; çağıran her şeyi yeniden okumalıdır.
    ///
    /// Yeni oluşturulan sıradan dosya, yazımı bitince (close) bildirilir; böylece yarım ayar
    /// dosyası okunmaz. Aygıt düğümü, sembolik bağ, dizin ise oluşturulunca bildirilir.
    pub fn read_names(&mut self) -> Vec<String> {
        let mut names = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let n = match read_nb(self.fd.as_raw_fd(), &mut buf) {
                Ok(n) if n > 0 => n,
                _ => break,
            };
            let mut rest = &buf[..n];
            // struct inotify_event { i32 wd; u32 mask, cookie, len; char name[len] }
            while rest.len() >= 16 {
                let word = |i: usize| u32::from_ne_bytes([rest[i], rest[i + 1], rest[i + 2], rest[i + 3]]);
                let (wd, mask, len) = (word(0) as i32, word(4), word(12) as usize);
                let Some(raw) = rest.get(16..16 + len) else { break };
                self.event(wd, mask, raw, &mut names);
                rest = &rest[16 + len..];
            }
        }
        names.sort();
        names.dedup();
        names
    }

    fn event(&mut self, wd: i32, mask: u32, raw: &[u8], names: &mut Vec<String>) {
        if mask & ffi::IN_IGNORED != 0 {
            self.dirs.retain(|(w, _)| *w != wd);
        }
        if mask & (ffi::IN_IGNORED | ffi::IN_Q_OVERFLOW) != 0 {
            names.push(String::new());
            return;
        }
        let name = OsStr::from_bytes(raw.split(|b| *b == 0).next().unwrap_or(&[]));
        if name.is_empty() {
            return; // dizinin kendisine ait IN_ATTRIB
        }
        if mask & (ffi::IN_CREATE | ffi::IN_ATTRIB) != 0 {
            let Some((_, dir)) = self.dirs.iter().find(|(w, _)| *w == wd) else { return };
            let Ok(m) = std::fs::symlink_metadata(dir.join(name)) else { return };
            // Sabit bağ (nlink > 1) close olayı üretmez; onu da oluşturulunca bildir.
            if m.is_file() && !(mask & ffi::IN_CREATE != 0 && m.nlink() > 1) {
                return;
            }
        }
        names.push(name.to_string_lossy().into_owned());
    }
}

impl AsRawFd for Inotify {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

//! X11 programları: ekran numarası, soketler ve isteğe bağlı `xwayland-satellite`.
//!
//! X sunucusu bizde değildir. `xwayland-satellite` ayrı bir programdır; Xwayland'i çalıştırır, X11 pencerelerini olağan
//! Wayland pencereleri olarak açar. Soketleri biz dinleriz, o ilk X11 bağlantısında başlar: X11 kullanılmayan oturum
//! bellek harcamaz. Bağlanan istemciyi biz kabul etmeyiz; bekleyen bağlantıyı Xwayland devralır.

use crate::state::{Cid, Server, Tm, tok};
use crate::{debug, error, info, warn};
use jw_config::Config;
use jw_sys::{AsRawFd, Process, RawFd, process_alive, signal};
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const TMP: &str = "/tmp";
const SOCKETS: &str = "/tmp/.X11-unix";
/// Bundan kısa yaşayan satellite açılamamış sayılır; yeniden deneme aralığı uzar.
const SHORT_LIFE: Duration = Duration::from_secs(10);
const MAX_DELAY_MS: u64 = 10_000;

#[derive(Default)]
pub struct X11 {
    display: Option<Display>,
    proc: Option<(Process, Instant)>,
    fails: u32,
}

/// Ayrılan ekran numarası; düşünce kilit ve soket dosyası silinir.
struct Display {
    num: u32,
    lock: PathBuf,
    path: PathBuf,
    /// Dosya sistemi ve soyut soket.
    socks: [UnixListener; 2],
}

impl Drop for Display {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_file(&self.lock);
    }
}

impl Drop for X11 {
    fn drop(&mut self) {
        if let Some((p, _)) = &self.proc {
            p.signal(signal::SIGTERM);
        }
    }
}

impl X11 {
    pub fn open(cfg: &Config) -> X11 {
        let none = X11::default();
        if !cfg.xwayland.enabled {
            debug!("X11 kapalı (xwayland.enabled)");
            return none;
        }
        let path = &cfg.xwayland.path;
        let Some(prog) = find_program(path) else {
            info!("X11 programları çalışmayacak: '{path}' bulunamadı (paket: xwayland-satellite)");
            return none;
        };
        if find_program("Xwayland").is_none() {
            info!("X11 programları çalışmayacak: 'Xwayland' bulunamadı (paket: xorg-xwayland)");
            return none;
        }
        if !supports_listenfd(&prog) {
            warn!("X11 programları çalışmayacak: {} '-listenfd' desteklemiyor, güncelleyin", prog.display());
            return none;
        }
        match reserve() {
            Ok(d) => {
                info!("X11: DISPLAY=:{} ({}, ilk X11 programıyla başlar)", d.num, prog.display());
                X11 { display: Some(d), proc: None, fails: 0 }
            }
            Err(e) => {
                warn!("X11 programları çalışmayacak: {e}");
                none
            }
        }
    }

    /// `:N`; X11 yoksa `None`.
    pub fn display(&self) -> Option<String> {
        self.display.as_ref().map(|d| format!(":{}", d.num))
    }

    pub fn fds(&self) -> Vec<RawFd> {
        self.display.iter().flat_map(|d| &d.socks).map(|s| s.as_raw_fd()).collect()
    }
}

/// PATH'te (ya da `/` içeriyorsa olduğu yerde) çalıştırılabilir dosya.
fn find_program(name: &str) -> Option<PathBuf> {
    let ok = |p: &PathBuf| fs::metadata(p).is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0);
    if name.contains('/') {
        return Some(PathBuf::from(name)).filter(ok);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).filter(|d| d.is_absolute()).map(|d| d.join(name)).find(ok)
}

/// Eski sürümler soket devralamaz ve bilinmeyen seçenekte çöker. Bir kez, açılışta sorulur; takılırsa desteklemiyor sayılır.
fn supports_listenfd(prog: &Path) -> bool {
    let p = match Process::spawn(prog, &[":0", "--test-listenfd-support"], std::env::vars_os().collect(), &[]) {
        Ok(p) => p,
        Err(e) => {
            warn!("{} çalıştırılamadı: {e}", prog.display());
            return false;
        }
    };
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(st) = p.try_wait() {
            return st.success();
        }
        if Instant::now() > end {
            p.signal(9);
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// `/tmp/.X11-unix` herkesin yazabildiği bir yerdedir: başkasının dizinine ya da bağına soket konmaz.
fn check_dir() -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o1777).create(SOCKETS) {
        // umask izinleri kısmış olabilir; dizin öteki kullanıcıların sunucularına da açık olmalı.
        Ok(()) => return fs::set_permissions(SOCKETS, fs::Permissions::from_mode(0o1777)),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let (d, tmp) = (fs::symlink_metadata(SOCKETS)?, fs::metadata(TMP)?);
    let me = fs::metadata("/proc/self")?.uid();
    if !d.is_dir() || (d.uid() != tmp.uid() && d.uid() != me) || (d.mode() & 0o022 != 0 && d.mode() & 0o1000 == 0) {
        return Err(io::Error::other(format!("{SOCKETS} güvenli değil (sahibi ya da izinleri yanlış)")));
    }
    Ok(())
}

fn reserve() -> io::Result<Display> {
    check_dir()?;
    let mut last = io::Error::other("boş ekran numarası yok");
    for num in 0..64 {
        match try_display(num) {
            Ok(Some(d)) => return Ok(d),
            Ok(None) => {}
            Err(e) => last = io::Error::new(e.kind(), format!(":{num}: {e}")),
        }
    }
    Err(last)
}

/// Numara başkasınınsa `None`.
fn try_display(num: u32) -> io::Result<Option<Display>> {
    let path = PathBuf::from(format!("{SOCKETS}/X{num}"));
    // Soyut ad önce: çekirdek tek sahibe verir ve sahibi ölünce kendiliğinden boşalır. Çalışan bir X sunucusunun
    // kilidine, numarası başka bir PID alanında anlamsız olsa bile, bundan sonra dokunulmaz.
    let name = path.as_os_str().as_encoded_bytes();
    let hidden = match UnixListener::bind_addr(&SocketAddr::from_abstract_name(name)?) {
        Err(e) if e.kind() == ErrorKind::AddrInUse => return Ok(None),
        l => l?,
    };
    // Yalnızca dosya soketini dinleyen sunucu da olabilir.
    if UnixStream::connect(&path).is_ok() {
        return Ok(None);
    }
    // Sınama ortamı kilidi kendi dizinine alır: oradaki süreç numaraları dışarıda başka süreçlerindir.
    let dir = std::env::var_os("JW_X11_LOCK_DIR").map_or_else(|| TMP.into(), PathBuf::from);
    let lock = dir.join(format!(".X{num}-lock"));
    if !take_lock(&lock)? {
        return Ok(None);
    }
    let bind = || {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        UnixListener::bind(&path)
    };
    match bind() {
        Ok(l) => Ok(Some(Display { num, lock, path, socks: [l, hidden] })),
        Err(e) => {
            let _ = fs::remove_file(&lock);
            Err(e)
        }
    }
}

/// X.Org anlaşması: dosyada 10 haneli pid. İçeriğiyle birlikte tek adımda (bağlayarak) ortaya çıkar; yarım yazılmış
/// kilit görülmez. Sahibi ölmüş kilit devralınır.
fn take_lock(lock: &Path) -> io::Result<bool> {
    let aside = |n: &str| lock.with_file_name(format!(".jelwindo-{n}-{}", std::process::id()));
    let (new, old) = (aside("x"), aside("eski"));
    let _ = fs::remove_file(&new);
    let mut f = fs::File::options().write(true).create_new(true).mode(0o444).open(&new)?;
    let r = writeln!(f, "{:>10}", std::process::id()).and_then(|()| {
        for _ in 0..3 {
            match fs::hard_link(&new, lock) {
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                r => return r.map(|()| true),
            }
            if !is_stale(lock) || fs::rename(lock, &old).is_err() {
                return Ok(false);
            }
            // Bakışla taşıma arasında başkası aynı bayat kilidi değiştirmiş olabilir: onunkini geri koy.
            let stale = is_stale(&old);
            if !stale {
                let _ = fs::hard_link(&old, lock);
            }
            let _ = fs::remove_file(&old);
            if !stale {
                return Ok(false);
            }
        }
        Ok(false)
    });
    let _ = fs::remove_file(&new);
    r
}

fn is_stale(lock: &Path) -> bool {
    // Bağ izlenmez, dev dosya okunmaz: /tmp'ye herkes yazar.
    if !fs::symlink_metadata(lock).is_ok_and(|m| m.is_file() && m.len() <= 64) {
        return false;
    }
    let pid = fs::read_to_string(lock).ok().and_then(|t| t.trim().parse::<i32>().ok());
    pid.is_some_and(|p| !process_alive(p))
}

/// Kimsenin kabul etmediği bağlantıları kapatır; soketler Xwayland için yeniden engelleyici olur.
fn drain(socks: &[UnixListener]) {
    for s in socks {
        if s.set_nonblocking(true).is_ok() {
            // Sınır: hiç durmadan bağlanan bir istemci bizi burada tutamaz.
            for _ in 0..4096 {
                if s.accept().is_err() {
                    break;
                }
            }
        }
        let _ = s.set_nonblocking(false);
    }
}

impl Server {
    /// X11 pencerelerini açan istemci mi?
    pub fn is_x11(&self, c: Cid) -> bool {
        let Some((p, _)) = &self.x11.proc else { return false };
        self.clients.get(&c).is_some_and(|c| c.pid == p.pid())
    }

    pub fn x11_listen(&mut self) {
        for (n, fd) in self.x11.fds().into_iter().enumerate() {
            if let Err(e) = self.ep.add(fd, tok::X11 + n as u64, true, false) {
                error!("X11 soketi izlenemedi: {e}");
            }
        }
    }

    /// İlk X11 bağlantısı: satellite'i başlat, soketleri ona bırak.
    pub fn x11_connect(&mut self) {
        if self.x11.proc.is_some() || self.armed(Tm::X11) {
            return;
        }
        for fd in self.x11.fds() {
            let _ = self.ep.remove(fd);
        }
        let mut env: std::collections::BTreeMap<_, _> = std::env::vars_os().collect();
        env.extend(self.child_env().into_iter().map(|(k, v)| (k.into(), v.into())));
        for k in ["DISPLAY", "WAYLAND_SOCKET"] {
            env.remove(std::ffi::OsStr::new(k));
        }
        let Some(name) = self.x11.display() else { return };
        let fds = self.x11.fds();
        let nums: Vec<String> = fds.iter().map(|f| f.to_string()).collect();
        let mut args = vec![name.as_str()];
        args.extend(nums.iter().flat_map(|n| ["-listenfd", n]));
        let prog = find_program(&self.cfg.xwayland.path).ok_or_else(|| io::Error::from(ErrorKind::NotFound));
        let started = prog.and_then(|p| Process::spawn(&p, &args, env, &fds)).and_then(|p| {
            self.ep.add(p.as_raw_fd(), tok::SATELLITE, true, false).inspect_err(|_| p.signal(9))?;
            Ok(p)
        });
        match started {
            Ok(p) => {
                info!("X11 bağlantısı: xwayland-satellite başladı (pid {})", p.pid());
                self.x11.proc = Some((p, Instant::now()));
            }
            Err(e) => {
                warn!("'{}' başlatılamadı: {e}", self.cfg.xwayland.path);
                self.x11_retry(Duration::ZERO);
            }
        }
    }

    pub fn x11_exited(&mut self) {
        let Some((p, since)) = &self.x11.proc else { return };
        let Some(st) = p.try_wait() else { return };
        let lived = since.elapsed();
        warn!("xwayland-satellite {:.1} sn sonra çıktı ({st}); X11 programları kapandı, yenisiyle yeniden başlar", lived.as_secs_f64());
        let _ = self.ep.remove(p.as_raw_fd());
        self.x11.proc = None;
        self.x11_retry(lived);
    }

    /// Yeniden dinler; art arda kısa yaşayan satellite'te arayı 10 sn'ye kadar açar.
    fn x11_retry(&mut self, lived: Duration) {
        // Çöküşe yol açan istemci hâlâ kuyruktaysa yeniden dinlemek onu hemen geri getirirdi.
        if let Some(d) = &self.x11.display {
            drain(&d.socks);
        }
        self.x11.fails = if lived < SHORT_LIFE { self.x11.fails + 1 } else { 0 };
        match self.x11.fails {
            0 => self.x11_listen(),
            n => self.arm(Tm::X11, (500 << n.min(6)).min(MAX_DELAY_MS)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_are_exclusive_and_stale_ones_are_taken_over() {
        let d = std::env::temp_dir().join(format!("jw-x11-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let l = d.join(".X7-lock");
        assert!(take_lock(&l).unwrap());
        assert_eq!(fs::read_to_string(&l).unwrap(), format!("{:>10}\n", std::process::id()));
        assert!(!take_lock(&l).unwrap(), "yaşayan sahibinden alındı");
        // Biten bir sürecin numarası.
        let p = Process::spawn("/bin/true".as_ref(), &[], Default::default(), &[]).unwrap();
        while p.try_wait().is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        fs::remove_file(&l).unwrap();
        fs::write(&l, format!("{:>10}\n", p.pid())).unwrap();
        assert!(take_lock(&l).unwrap(), "bayat kilit alınmadı");
        // Okunamayan içerik ve bağ kimin olduğu bilinmeyen kilittir.
        fs::remove_file(&l).unwrap();
        for bad in ["", "x", "-1", "0"] {
            fs::write(&l, bad).unwrap();
            assert!(!is_stale(&l) || bad == "-1" || bad == "0", "{bad:?}");
        }
        fs::remove_file(&l).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", &l).unwrap();
        assert!(!take_lock(&l).unwrap());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "geçici dosya kaldı");
        fs::remove_dir_all(&d).unwrap();
    }
}

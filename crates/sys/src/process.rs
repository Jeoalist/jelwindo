//! Çocuk süreç başlatma.

use crate::{cvt, cvt_retry, ffi, invalid, pipe};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, OsString, c_char};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// Yükseltmeden önceki yumuşak RLIMIT_NOFILE; 0 = yükseltilmedi.
static OLD_NOFILE: AtomicU64 = AtomicU64::new(0);

/// Açık fd sınırını sert sınıra çıkarır ve yeni sınırı döner. `spawn_shell` çocukta eski değeri geri
/// koyar: `select()` kullanan programlar 1024'ten büyük fd ile bozulur.
pub fn raise_nofile_limit() -> io::Result<u64> {
    let mut l = ffi::Rlimit { cur: 0, max: 0 };
    cvt_retry(|| unsafe { ffi::getrlimit(ffi::RLIMIT_NOFILE, &mut l) })?;
    let old = l.cur;
    if old < l.max {
        l.cur = l.max;
        cvt_retry(|| unsafe { ffi::setrlimit(ffi::RLIMIT_NOFILE, &l) })?;
        OLD_NOFILE.store(old, SeqCst);
    }
    Ok(l.max)
}

/// Süreci denetim uçbiriminden koparır. Süreç grubu lideri çağırırsa hata döner.
pub fn setsid() -> io::Result<()> {
    crate::cvt(unsafe { ffi::setsid() }).map(drop)
}

/// `cmd`'yi `sh -c` ile, compositor'dan kopuk çalıştırır. `env` mevcut ortama eklenir/üstüne yazar.
///
/// Çift fork: ara çocuk hemen toplanır, torunu init devralır; zombi kalmaz. `sh` başlatılamazsa
/// hata döner; komutun kendi çıkış kodu bilinmez.
pub fn spawn_shell(cmd: &str, env: &[(String, String)]) -> io::Result<()> {
    let mut vars: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    for (k, v) in env {
        if k.is_empty() || k.contains('=') {
            return Err(invalid("geçersiz ortam değişkeni adı"));
        }
        vars.insert(k.into(), v.into());
    }
    let pid = launch(c"/bin/sh", &[c"sh".into(), c"-c".into(), CString::new(cmd)?], vars, &[], true)?;
    // Ara çocuk; SIGCHLD yok sayılıyorsa ECHILD döner, önemsiz.
    let _ = cvt_retry(|| unsafe { ffi::waitpid(pid, std::ptr::null_mut(), 0) });
    Ok(())
}

/// Kendi çocuğumuz: bitişi epoll'dan izlenir (`as_raw_fd` bitince okunur olur), `try_wait` ile toplanır.
/// Düşürülmesi süreci öldürmez.
#[derive(Debug)]
pub struct Process {
    pid: i32,
    fd: OwnedFd,
}

impl Process {
    /// `path`'i kabuksuz çalıştırır. `env` çocuğun ortamının tamamıdır. Çocuğa 0-2 dışında yalnızca `keep` geçer,
    /// aynı numaralarla.
    pub fn spawn(path: &Path, args: &[&str], env: BTreeMap<OsString, OsString>, keep: &[RawFd]) -> io::Result<Process> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        let mut argv = vec![path.clone()];
        for a in args {
            argv.push(CString::new(*a)?);
        }
        let pid = launch(&path, &argv, env, keep, false)?;
        // Çocuk toplanmadığı için numara başka sürece geçmiş olamaz.
        match cvt(unsafe { ffi::pidfd_open(pid, 0) }) {
            Ok(fd) => Ok(Process { pid, fd: unsafe { OwnedFd::from_raw_fd(fd) } }),
            Err(e) => {
                unsafe { ffi::kill(pid, 9) };
                let _ = cvt_retry(|| unsafe { ffi::waitpid(pid, std::ptr::null_mut(), 0) });
                Err(e)
            }
        }
    }

    pub fn pid(&self) -> i32 {
        self.pid
    }

    /// Bittiyse durumu; süreç toplanır, yeniden çağrılmamalıdır. Beklemez.
    pub fn try_wait(&self) -> Option<ExitStatus> {
        let mut st = 0;
        match cvt_retry(|| unsafe { ffi::waitpid(self.pid, &mut st, 1 /* WNOHANG */) }) {
            Ok(0) => None,
            Ok(_) => Some(ExitStatus::from_raw(st)),
            // SIGCHLD yok sayılıyorsa çekirdek kendisi toplar.
            Err(_) => Some(ExitStatus::from_raw(0)),
        }
    }

    pub fn signal(&self, sig: i32) {
        // Toplanmamış çocuğun numarası yeniden kullanılmaz; pidfd yine de yanlış süreci vurmaz.
        unsafe { ffi::kill(self.pid, sig) };
    }
}

impl AsRawFd for Process {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

/// Bu numarada (sinyal gönderemesek de) bir süreç var mı?
pub fn process_alive(pid: i32) -> bool {
    const ESRCH: i32 = 3;
    pid > 0 && cvt(unsafe { ffi::kill(pid, 0) }).err().and_then(|e| e.raw_os_error()) != Some(ESRCH)
}

/// fork + exec. `detach`: çift fork; dönen ara çocuktur ve hemen biter.
fn launch(path: &CStr, args: &[CString], vars: BTreeMap<OsString, OsString>, keep: &[RawFd], detach: bool) -> io::Result<i32> {
    // fork ile exec arasında bellek ayrılamaz: her şey önceden hazırlanır.
    let envs = vars
        .into_iter()
        .map(|(k, v)| CString::new([k.as_bytes(), b"=", &v.into_vec()].concat()))
        .collect::<Result<Vec<_>, _>>()?;
    let list = |v: &[CString]| -> Vec<*const c_char> { v.iter().map(|c| c.as_ptr()).chain([std::ptr::null()]).collect() };
    let (argv, envp) = (list(args), list(&envs));

    // CLOEXEC boru: exec başarılıysa boş kapanır, değilse errno taşır.
    let (rd, wr) = pipe()?;
    let pid = cvt_retry(|| unsafe { ffi::fork() })?;
    if pid == 0 {
        unsafe { child(wr.as_raw_fd(), path.as_ptr(), argv.as_ptr(), envp.as_ptr(), keep, detach) }
    }
    drop(wr);
    let mut err = Vec::new();
    File::from(rd).read_to_end(&mut err)?;
    match <[u8; 4]>::try_from(err.as_slice()) {
        Ok(b) => {
            let _ = cvt_retry(|| unsafe { ffi::waitpid(pid, std::ptr::null_mut(), 0) });
            Err(io::Error::from_raw_os_error(i32::from_ne_bytes(b)))
        }
        Err(_) => Ok(pid),
    }
}

/// Yalnızca async-signal-safe çağrılar yapar; dönmez.
unsafe fn child(
    err_fd: i32,
    path: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
    keep: &[RawFd],
    detach: bool,
) -> ! {
    unsafe {
        let fail = || -> ! {
            let e = (*ffi::__errno_location()).to_ne_bytes();
            ffi::write(err_fd, e.as_ptr().cast(), 4);
            ffi::_exit(127)
        };
        // Yeni oturum; ikinci fork sayesinde torun oturum lideri olmaz, denetim uçbirimi edinemez.
        ffi::setsid();
        if detach {
            match ffi::fork() {
                -1 => fail(),
                0 => {}
                _ => ffi::_exit(0),
            }
        }
        // Yok sayılan sinyaller exec'ten sonra da öyle kalır (Rust SIGPIPE'ı yok sayar).
        for sig in 1..=64 {
            if ffi::signal(sig, ffi::SIG_DFL) == ffi::SIG_ERR {
                continue; // SIGKILL, SIGSTOP ve libc'nin ayırdıkları
            }
        }
        let empty = ffi::SigSet { bits: [0; 16] };
        ffi::pthread_sigmask(ffi::SIG_SETMASK, &empty, std::ptr::null_mut());
        let old = OLD_NOFILE.load(SeqCst);
        let mut l = ffi::Rlimit { cur: 0, max: 0 };
        if old != 0 && ffi::getrlimit(ffi::RLIMIT_NOFILE, &mut l) == 0 {
            l.cur = old;
            ffi::setrlimit(ffi::RLIMIT_NOFILE, &l);
        }
        let null = ffi::open(c"/dev/null".as_ptr(), ffi::O_RDWR | ffi::O_CLOEXEC);
        if null == -1 || ffi::dup2(null, 0) == -1 {
            fail();
        }
        // CLOEXEC'siz sızmış fd'lere karşı (eski çekirdekte hata verir, önemsiz).
        ffi::close_range(3, u32::MAX, ffi::CLOSE_RANGE_CLOEXEC);
        for fd in keep {
            if ffi::fcntl(*fd, ffi::F_SETFD, 0) == -1 {
                fail();
            }
        }
        ffi::execve(path, argv, envp);
        fail()
    }
}

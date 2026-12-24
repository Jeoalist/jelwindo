//! Çocuk süreç başlatma.

use crate::{cvt_retry, ffi, invalid, pipe};
use std::collections::BTreeMap;
use std::ffi::{CString, OsString, c_char};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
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
    // fork ile exec arasında bellek ayrılamaz: her şey önceden hazırlanır.
    let mut vars: BTreeMap<OsString, OsString> = std::env::vars_os().collect();
    for (k, v) in env {
        if k.is_empty() || k.contains('=') {
            return Err(invalid("geçersiz ortam değişkeni adı"));
        }
        vars.insert(k.into(), v.into());
    }
    let envs = vars
        .into_iter()
        .map(|(k, v)| CString::new([k.as_bytes(), b"=", &v.into_vec()].concat()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut envp: Vec<*const c_char> = envs.iter().map(|c| c.as_ptr()).collect();
    envp.push(std::ptr::null());
    let cmd = CString::new(cmd)?;
    let argv = [c"sh".as_ptr(), c"-c".as_ptr(), cmd.as_ptr(), std::ptr::null()];

    // CLOEXEC boru: exec başarılıysa boş kapanır, değilse errno taşır.
    let (rd, wr) = pipe()?;
    let pid = cvt_retry(|| unsafe { ffi::fork() })?;
    if pid == 0 {
        unsafe { child(wr.as_raw_fd(), argv.as_ptr(), envp.as_ptr()) }
    }
    drop(wr);
    // SIGCHLD yok sayılıyorsa ECHILD döner; önemsiz.
    let _ = cvt_retry(|| unsafe { ffi::waitpid(pid, std::ptr::null_mut(), 0) });
    let mut err = Vec::new();
    File::from(rd).read_to_end(&mut err)?;
    match <[u8; 4]>::try_from(err.as_slice()) {
        Ok(b) => Err(io::Error::from_raw_os_error(i32::from_ne_bytes(b))),
        Err(_) => Ok(()),
    }
}

/// Yalnızca async-signal-safe çağrılar yapar; dönmez.
unsafe fn child(err_fd: i32, argv: *const *const c_char, envp: *const *const c_char) -> ! {
    unsafe {
        let fail = || -> ! {
            let e = (*ffi::__errno_location()).to_ne_bytes();
            ffi::write(err_fd, e.as_ptr().cast(), 4);
            ffi::_exit(127)
        };
        // Yeni oturum; ikinci fork sayesinde torun oturum lideri olmaz, denetim uçbirimi edinemez.
        ffi::setsid();
        match ffi::fork() {
            -1 => fail(),
            0 => {}
            _ => ffi::_exit(0),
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
        ffi::execve(c"/bin/sh".as_ptr(), argv, envp);
        fail()
    }
}

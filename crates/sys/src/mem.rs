//! Bellek eşlemeleri, memfd ve SIGBUS koruması.

use crate::{cvt, ffi, invalid};
use std::ffi::{CString, c_void};
use std::fs::File;
use std::io::{self, Seek, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::SeqCst};

/// `data`'yı içeren, okuma konumu başta olan bellek dosyası. `seal`: boyut ve içerik değiştirilemez.
pub fn memfd(name: &str, data: &[u8], seal: bool) -> io::Result<OwnedFd> {
    let name = CString::new(name)?;
    let flags = ffi::MFD_CLOEXEC | ffi::MFD_ALLOW_SEALING;
    let fd = cvt(unsafe { ffi::memfd_create(name.as_ptr(), flags) })?;
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(data)?;
    file.rewind()?;
    if seal {
        cvt(unsafe { ffi::fcntl(file.as_raw_fd(), ffi::F_ADD_SEALS, ffi::F_SEAL_ALL) })?;
    }
    Ok(file.into())
}

fn map(fd: RawFd, len: usize, offset: u64, prot: i32, flags: i32) -> io::Result<*mut u8> {
    if len == 0 || len > isize::MAX as usize {
        return Err(invalid("geçersiz eşleme boyu"));
    }
    let off = i64::try_from(offset).map_err(|_| invalid("geçersiz eşleme konumu"))?;
    let p = unsafe { ffi::mmap(std::ptr::null_mut(), len, prot, flags, fd, off) };
    if p == ffi::MAP_FAILED { Err(io::Error::last_os_error()) } else { Ok(p.cast()) }
}

/// Güvenilir kaynaklar (DRM tamponu, kendi memfd'miz) için eşleme. Boyutu karşı tarafın
/// değiştirebildiği dosyalarda `ShmMap` kullanılmalıdır.
#[derive(Debug)]
pub struct Mmap {
    ptr: *mut u8,
    len: usize,
    writable: bool,
}

// Eşleme sürece aittir, iş parçacığına bağlı değildir.
unsafe impl Send for Mmap {}
// `&Mmap` yalnızca okur; yazmak `&mut` ister.
unsafe impl Sync for Mmap {}

impl Mmap {
    /// Salt okunur, MAP_PRIVATE (wl_keyboard.keymap v7+ bunu şart koşar).
    pub fn map_ro(fd: RawFd, len: usize, offset: u64) -> io::Result<Mmap> {
        let ptr = map(fd, len, offset, ffi::PROT_READ, ffi::MAP_PRIVATE)?;
        Ok(Mmap { ptr, len, writable: false })
    }

    /// Okuma/yazma, MAP_SHARED.
    pub fn map_rw(fd: RawFd, len: usize, offset: u64) -> io::Result<Mmap> {
        let ptr = map(fd, len, offset, ffi::PROT_READ | ffi::PROT_WRITE, ffi::MAP_SHARED)?;
        Ok(Mmap { ptr, len, writable: true })
    }

    pub fn as_slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }

    /// `map_ro` ile açılmış eşlemede panikler (programcı hatası; istemci verisine bağlı değildir).
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        assert!(self.writable, "salt okunur eşlemeye yazma isteği");
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    /// Sıfır boylu eşleme kurulamadığı için her zaman `false`.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Drop for Mmap {
    fn drop(&mut self) {
        unsafe { ffi::munmap(self.ptr.cast(), self.len) };
    }
}

// ---- SIGBUS koruması ----
//
// Sinyal işleyicisi kilit alamaz ve bellek ayıramaz. Bu yüzden canlı havuzlar, yalnızca büyüyen
// ve hiç serbest bırakılmayan bir öbek listesinde atomiklerle tutulur; boşalan yuvalar yeniden kullanılır.

const FREE: usize = 0;
const RESERVED: usize = 1;

struct Slot {
    base: AtomicUsize, // FREE, RESERVED ya da eşleme adresi
    len: AtomicUsize,
    faulted: AtomicBool,
}

struct Chunk {
    slots: [Slot; 64],
    next: AtomicPtr<Chunk>,
}

impl Chunk {
    const fn new() -> Chunk {
        const {
            Chunk {
                slots: [const {
                    Slot { base: AtomicUsize::new(FREE), len: AtomicUsize::new(0), faulted: AtomicBool::new(false) }
                }; 64],
                next: AtomicPtr::new(std::ptr::null_mut()),
            }
        }
    }

    fn next(&self) -> Option<&'static Chunk> {
        // Öbekler sızdırılır; gösterilen adres hep geçerlidir.
        unsafe { self.next.load(SeqCst).as_ref() }
    }
}

static CHUNKS: Chunk = Chunk::new();

impl Slot {
    fn acquire() -> &'static Slot {
        let mut chunk = &CHUNKS;
        loop {
            for s in &chunk.slots {
                if s.base.compare_exchange(FREE, RESERVED, SeqCst, SeqCst).is_ok() {
                    s.faulted.store(false, SeqCst);
                    return s;
                }
            }
            chunk = match chunk.next() {
                Some(c) => c,
                None => {
                    let new = Box::into_raw(Box::new(Chunk::new()));
                    match chunk.next.compare_exchange(std::ptr::null_mut(), new, SeqCst, SeqCst) {
                        Ok(_) => unsafe { &*new },
                        Err(other) => unsafe {
                            drop(Box::from_raw(new));
                            &*other
                        },
                    }
                }
            };
        }
    }

    fn publish(&self, base: usize, len: usize) {
        self.base.store(RESERVED, SeqCst);
        self.len.store(len, SeqCst);
        self.base.store(base, SeqCst);
    }

    fn release(&self) {
        self.len.store(0, SeqCst);
        self.base.store(FREE, SeqCst);
    }
}

extern "C" fn on_sigbus(sig: i32, info: *const ffi::SigInfo, _ctx: *mut c_void) {
    unsafe {
        let errno = ffi::__errno_location();
        let saved = *errno;
        let (code, addr) = ((*info).code, (*info).addr);
        // code <= 0: kill/raise ile gönderilmiş; adres taşımaz.
        if code > 0 {
            let mut chunk = Some(&CHUNKS);
            while let Some(c) = chunk {
                for s in &c.slots {
                    let base = s.base.load(SeqCst);
                    // Uzunluk sayfaya yuvarlanır: son sayfanın kuyruğu da eşlemeye aittir.
                    let len = s.len.load(SeqCst).next_multiple_of(4096);
                    if base <= RESERVED || addr < base || addr - base >= len {
                        continue;
                    }
                    let p = ffi::mmap(
                        base as *mut c_void,
                        len,
                        ffi::PROT_READ | ffi::PROT_WRITE,
                        ffi::MAP_PRIVATE | ffi::MAP_FIXED | ffi::MAP_ANONYMOUS,
                        -1,
                        0,
                    );
                    if p != ffi::MAP_FAILED {
                        s.faulted.store(true, SeqCst);
                        *errno = saved;
                        return;
                    }
                }
                chunk = c.next();
            }
        }
        // Bizim değil: varsayılan eyleme dön. Gerçek hatada komut yeniden çalışıp süreci öldürür;
        // dışarıdan gönderilmişse sinyali yeniden üretmek gerekir.
        ffi::signal(sig, ffi::SIG_DFL);
        if code <= 0 {
            ffi::raise(sig);
        }
        *errno = saved;
    }
}

/// SIGBUS işleyicisini kurar; yinelenen çağrılar etkisizdir. `ShmMap::map` bunu kendisi çağırır.
pub fn install_sigbus_handler() -> io::Result<()> {
    static DONE: OnceLock<Result<(), i32>> = OnceLock::new();
    let r = DONE.get_or_init(|| {
        let act = ffi::SigAction {
            handler: on_sigbus as extern "C" fn(i32, *const ffi::SigInfo, *mut c_void) as usize,
            mask: ffi::SigSet { bits: [0; 16] },
            flags: ffi::SA_SIGINFO | ffi::SA_ONSTACK,
            restorer: 0,
        };
        cvt(unsafe { ffi::sigaction(ffi::SIGBUS, &act, std::ptr::null_mut()) })
            .map(drop)
            .map_err(|e| e.raw_os_error().unwrap_or(0))
    });
    r.map_err(io::Error::from_raw_os_error)
}

/// İstemcinin paylaştığı bellek havuzu (wl_shm_pool).
///
/// İstemci dosyayı kısaltırsa erişim SIGBUS üretir; işleyici tüm eşlemenin yerine sıfır sayfalar
/// koyar, erişim sıfır okuyarak sürer ve `faulted()` `true` olur.
///
/// İçerik istemciyle paylaşıldığından okunurken değişebilir: iki okumanın aynı değeri vereceği
/// varsayılmamalı, buradan okunan değerle bellek sınırı hesaplanmamalıdır.
pub struct ShmMap {
    ptr: *mut u8,
    len: usize,
    writable: bool,
    slot: &'static Slot,
}

unsafe impl Send for ShmMap {}

impl ShmMap {
    /// Mümkünse yazılabilir eşler (screencopy istemci tamponuna yazar), yoksa salt okunur.
    /// Eşleme dosyadan uzun olabilir; taşan kısma erişim de SIGBUS korumasına düşer.
    pub fn map(fd: RawFd, len: usize) -> io::Result<ShmMap> {
        install_sigbus_handler()?;
        let rw = ffi::PROT_READ | ffi::PROT_WRITE;
        let (ptr, writable) = match map(fd, len, 0, rw, ffi::MAP_SHARED) {
            Ok(p) => (p, true),
            // Salt okunur açılmış (EACCES) ya da yazmaya mühürlü (EPERM) dosya.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                (map(fd, len, 0, ffi::PROT_READ, ffi::MAP_SHARED)?, false)
            }
            Err(e) => return Err(e),
        };
        let slot = Slot::acquire();
        slot.publish(ptr as usize, len);
        Ok(ShmMap { ptr, len, writable, slot })
    }

    /// Havuzu büyütür; küçültme protokolde yasaktır ve `InvalidInput` döner. Hatada eski eşleme geçerli kalır.
    pub fn resize(&mut self, len: usize) -> io::Result<()> {
        if len < self.len || len > isize::MAX as usize {
            return Err(invalid("havuz yalnızca büyüyebilir"));
        }
        let p = unsafe { ffi::mremap(self.ptr.cast(), self.len, len, ffi::MREMAP_MAYMOVE) };
        if p == ffi::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        self.ptr = p.cast();
        self.len = len;
        self.slot.publish(self.ptr as usize, len);
        Ok(())
    }

    pub fn as_slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }

    /// İstemci havuzu salt okunur verdiyse `None`.
    pub fn as_mut_slice(&mut self) -> Option<&mut [u8]> {
        self.writable.then(|| unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    /// Sıfır boylu havuz kurulamadığı için her zaman `false`.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Erişim sırasında SIGBUS oluştu mu? Olduysa içerik artık istemciden kopuktur ve sıfırdır;
    /// sunucu istemciye `wl_shm.error.invalid_fd` gönderebilir.
    pub fn faulted(&self) -> bool {
        self.slot.faulted.load(SeqCst)
    }
}

impl Drop for ShmMap {
    fn drop(&mut self) {
        // Önce yuva: munmap'ten sonra aynı adres başka bir eşlemeye verilebilir.
        self.slot.release();
        unsafe { ffi::munmap(self.ptr.cast(), self.len) };
    }
}

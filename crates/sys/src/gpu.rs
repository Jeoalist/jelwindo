//! dma-buf tanımlayıcısı ve çalışma anında kitaplık yükleme (yalnızca `jw-gpu` için).

use crate::ffi;
use std::ffi::{CString, c_void};
use std::io;
use std::os::fd::OwnedFd;
use std::ptr::NonNull;

/// GPU tamponu. `planes` en çok 4 öğe taşır; istemciden kurulurken sınırı kuran taraf denetler.
#[derive(Debug)]
pub struct Dmabuf {
    pub w: i32,
    pub h: i32,
    /// DRM_FORMAT_*
    pub fourcc: u32,
    /// DRM_FORMAT_MOD_*
    pub modifier: u64,
    pub planes: Vec<DmabufPlane>,
}

#[derive(Debug)]
pub struct DmabufPlane {
    pub fd: OwnedFd,
    pub offset: u32,
    pub stride: u32,
}

impl Dmabuf {
    /// Aynı belleği gösteren, fd'leri çoğaltılmış (CLOEXEC) kopya.
    pub fn try_clone(&self) -> io::Result<Dmabuf> {
        let planes = self
            .planes
            .iter()
            .map(|p| Ok(DmabufPlane { fd: p.fd.try_clone()?, offset: p.offset, stride: p.stride }))
            .collect::<io::Result<_>>()?;
        Ok(Dmabuf { planes, ..*self })
    }
}

/// Yüklü paylaşımlı kitaplık. Süreç bitene dek kapatılmaz (dlclose yok): sürücüler iş parçacığı
/// ve atexit kancası bırakır, bu yüzden semboller her zaman geçerli kalır.
#[derive(Clone, Copy, Debug)]
pub struct Lib(NonNull<c_void>);

/// Kitaplığı RTLD_NOW | RTLD_LOCAL ile yükler; bulunamazsa ya da ad NUL içeriyorsa `None`.
pub fn dlopen(name: &str) -> Option<Lib> {
    let name = CString::new(name).ok()?;
    NonNull::new(unsafe { ffi::dlopen(name.as_ptr(), ffi::RTLD_NOW) }).map(Lib)
}

impl Lib {
    pub fn sym(&self, name: &str) -> Option<*mut c_void> {
        let name = CString::new(name).ok()?;
        let p = unsafe { ffi::dlsym(self.0.as_ptr(), name.as_ptr()) };
        (!p.is_null()).then_some(p)
    }
}

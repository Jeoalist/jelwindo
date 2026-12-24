//! jw-sys: jelwindo'nun libc ile konuştuğu tek yer.
//!
//! Dış crate yoktur; semboller `extern "C"` ile bildirilir (std zaten libc'ye bağlanır).
//! Yapı yerleşimleri x86_64 Linux içindir.

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
compile_error!("jw-sys yalnızca x86_64 Linux yapı yerleşimlerini tanımlar");

mod event;
mod ffi;
mod gpu;
mod mem;
mod process;
mod socket;

pub use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};

pub use event::{Epoll, Event, Inotify, SignalFd, Timer, signal};
pub use gpu::{Dmabuf, DmabufPlane, Lib, dlopen};
pub use mem::{Mmap, ShmMap, install_sigbus_handler, memfd};
pub use process::{Process, process_alive, raise_nofile_limit, setsid, spawn_shell};
pub use socket::{MAX_FDS_PER_MSG, peer_cred, recv_fds, send_fds};

use std::io;
use std::os::fd::FromRawFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;

/// -1 dönen libc çağrılarını `io::Error`'a çevirir.
fn cvt(r: i32) -> io::Result<i32> {
    if r == -1 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

/// `cvt` gibi, ama EINTR'de yineler.
fn cvt_retry(mut f: impl FnMut() -> i32) -> io::Result<i32> {
    loop {
        match cvt(f()) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            r => return r,
        }
    }
}

fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

// ---- ioctl ----

/// Ham `_IOC(dir, ty, nr, size)`; `dir`: 0 yok, 1 yaz, 2 oku, 3 ikisi. Değişken boylu
/// ioctl'ler (ör. `EVIOCGNAME(len)`) için gereklidir.
pub const fn ioc(dir: u8, ty: u8, nr: u8, size: usize) -> u64 {
    // Boyut alanı 14 bittir.
    assert!(size < (1 << 14));
    ((dir as u64) << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | nr as u64
}
pub const fn io(ty: u8, nr: u8) -> u64 {
    ioc(0, ty, nr, 0)
}
pub const fn iow<T>(ty: u8, nr: u8) -> u64 {
    ioc(1, ty, nr, size_of::<T>())
}
pub const fn ior<T>(ty: u8, nr: u8) -> u64 {
    ioc(2, ty, nr, size_of::<T>())
}
pub const fn iowr<T>(ty: u8, nr: u8) -> u64 {
    ioc(3, ty, nr, size_of::<T>())
}

/// EINTR/EAGAIN'de yineleyen ioctl (drmIoctl ile aynı davranış).
///
/// # Safety
/// `arg`, `req`'in beklediği yapıyı göstermeli (ya da argüman tamsayıysa işaretçiye çevrilmiş
/// tamsayı olmalı) ve çekirdeğin yazacağı her bellek geçerli olmalıdır.
pub unsafe fn ioctl<T>(fd: RawFd, req: u64, arg: *mut T) -> io::Result<i32> {
    loop {
        let r = unsafe { ffi::ioctl(fd, req, arg) };
        if r != -1 {
            return Ok(r);
        }
        let e = io::Error::last_os_error();
        match e.kind() {
            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock => {}
            _ => return Err(e),
        }
    }
}

/// CPU'nun dma-buf'a erişimini başlatır/bitirir (önbellek tutarlılığı).
pub fn dmabuf_sync(fd: RawFd, start: bool, write: bool) -> io::Result<()> {
    const READ: u64 = 1;
    const RW: u64 = 3;
    const END: u64 = 4;
    let mut flags: u64 = (if write { RW } else { READ }) | (if start { 0 } else { END });
    unsafe { ioctl(fd, iow::<u64>(b'b', 0), &mut flags) }.map(drop)
}

/// dma-buf'a yazanların (istemci GPU'su) bitişini gösteren sync_file.
pub fn dmabuf_fence(fd: RawFd) -> io::Result<OwnedFd> {
    #[repr(C)]
    struct Export {
        flags: u32,
        fd: i32,
    }
    let mut a = Export { flags: 1 /* DMA_BUF_SYNC_READ */, fd: -1 };
    unsafe { ioctl(fd, iowr::<Export>(b'b', 2), &mut a) }?;
    Ok(unsafe { std::os::fd::FromRawFd::from_raw_fd(a.fd) })
}

/// sync_file'ın işaretlendiği an (CLOCK_MONOTONIC, ns). None: henüz bitmedi ya da sync_file değil.
pub fn fence_time(fd: RawFd) -> Option<u64> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Fence {
        names: [u8; 64],
        status: i32,
        flags: u32,
        time: u64,
    }
    #[repr(C)]
    struct Info {
        name: [u8; 32],
        status: i32,
        flags: u32,
        count: u32,
        pad: u32,
        fences: u64,
    }
    const { assert!(size_of::<Fence>() == 80 && size_of::<Info>() == 56) };
    let mut v = [Fence { names: [0; 64], status: 0, flags: 0, time: 0 }; 16];
    let mut a = Info { name: [0; 32], status: 0, flags: 0, count: v.len() as u32, pad: 0, fences: v.as_mut_ptr() as u64 };
    unsafe { ioctl(fd, iowr::<Info>(b'>', 4), &mut a) }.ok()?;
    if a.status != 1 {
        return None;
    }
    v.iter().take(a.count as usize).map(|f| f.time).max()
}

// ---- zaman ----

/// CLOCK_MONOTONIC, nanosaniye.
pub fn now_ns() -> u64 {
    clock(ffi::CLOCK_MONOTONIC)
}

/// Çağıran iş parçacığının işlemcide geçirdiği süre, nanosaniye; beklemeler ve sırasını kaybettiği zaman sayılmaz.
pub fn cpu_ns() -> u64 {
    clock(ffi::CLOCK_THREAD_CPUTIME_ID)
}

fn clock(id: i32) -> u64 {
    let mut ts = ffi::Timespec { sec: 0, nsec: 0 };
    unsafe { ffi::clock_gettime(id, &mut ts) };
    ts.sec as u64 * 1_000_000_000 + ts.nsec as u64
}

/// CLOCK_MONOTONIC, milisaniye; Wayland olay zamanları gibi 32 bitte sarar.
pub fn now_ms() -> u32 {
    (now_ns() / 1_000_000) as u32
}

/// Unix zamanının (saniye) yerel saat dilimindeki karşılığı: yıl, ay, gün, saat, dakika, saniye.
pub fn local_time(unix: i64) -> io::Result<[i32; 6]> {
    const { assert!(size_of::<ffi::Tm>() == 56) };
    let mut t = ffi::Tm::default();
    if unsafe { ffi::localtime_r(&unix, &mut t) }.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok([t.year + 1900, t.mon + 1, t.mday, t.hour, t.min, t.sec])
}

// ---- fd yardımcıları ----

pub fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    let flags = cvt(unsafe { ffi::fcntl(fd, ffi::F_GETFL) })?;
    if flags & ffi::O_NONBLOCK == 0 {
        cvt(unsafe { ffi::fcntl(fd, ffi::F_SETFL, flags | ffi::O_NONBLOCK) })?;
    }
    Ok(())
}

/// (okuma ucu, yazma ucu). İkisi de CLOEXEC ve engelleyici (blocking).
pub fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [-1i32; 2];
    cvt(unsafe { ffi::pipe2(fds.as_mut_ptr(), ffi::O_CLOEXEC) })?;
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

/// Aygıt düğümünün `st_rdev` değeri (linux-dmabuf `main_device` için). Aygıt değilse hata.
pub fn dev_id(path: &Path) -> io::Result<u64> {
    let m = std::fs::metadata(path)?;
    if !(m.file_type().is_char_device() || m.file_type().is_block_device()) {
        return Err(invalid("aygıt düğümü değil"));
    }
    Ok(m.rdev())
}

/// Aygıt düğümünün (major, minor) numaraları.
pub fn dev_numbers(path: &Path) -> io::Result<(u32, u32)> {
    let d = dev_id(path)?;
    let major = ((d >> 8) & 0xfff) | ((d >> 32) & 0xffff_f000);
    let minor = (d & 0xff) | ((d >> 12) & 0xffff_ff00);
    Ok((major as u32, minor as u32))
}

#[cfg(test)]
mod tests;

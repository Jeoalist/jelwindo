//! Unix soketi üstünden veri + fd aktarımı.

use crate::{cvt, ffi, invalid};
use std::io;
use std::os::fd::{FromRawFd, OwnedFd, RawFd};

/// Çekirdeğin tek mesajda izin verdiği fd sayısı (SCM_MAX_FD).
pub const MAX_FDS_PER_MSG: usize = 253;

const HDR: usize = size_of::<ffi::CmsgHdr>();
// u64 dizisi cmsghdr hizalamasını sağlar.
type Control = [u64; (HDR + MAX_FDS_PER_MSG * 4).div_ceil(8)];

/// Gönderilen bayt sayısı. En az bir bayt gittiyse `fds`'in tümü gitmiştir. fd'ler çağıranda açık kalır.
pub fn send_fds(sock: RawFd, data: &[u8], fds: &[RawFd]) -> io::Result<usize> {
    if fds.len() > MAX_FDS_PER_MSG {
        return Err(invalid("tek mesajda çok fazla fd"));
    }
    if data.is_empty() {
        // Akış soketinde veri olmadan fd gönderilemez.
        return if fds.is_empty() { Ok(0) } else { Err(invalid("fd için en az bir bayt veri gerekir")) };
    }
    let mut control: Control = [0; _];
    let mut iov = ffi::IoVec { base: data.as_ptr().cast_mut().cast(), len: data.len() };
    let mut msg = ffi::MsgHdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        iov: &mut iov,
        iovlen: 1,
        control: std::ptr::null_mut(),
        controllen: 0,
        flags: 0,
    };
    if !fds.is_empty() {
        let len = HDR + fds.len() * 4;
        let p: *mut u8 = control.as_mut_ptr().cast();
        unsafe {
            p.cast::<ffi::CmsgHdr>().write(ffi::CmsgHdr { len, level: ffi::SOL_SOCKET, ty: ffi::SCM_RIGHTS });
            std::ptr::copy_nonoverlapping(fds.as_ptr(), p.add(HDR).cast::<i32>(), fds.len());
        }
        msg.control = p.cast();
        msg.controllen = len.next_multiple_of(8);
    }
    loop {
        let n = unsafe { ffi::sendmsg(sock, &msg, ffi::MSG_NOSIGNAL | ffi::MSG_DONTWAIT) };
        if n >= 0 {
            return Ok(n as usize);
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

/// Okunan bayt sayısı; 0 = karşı taraf kapattı. Gelen fd'ler `fds`'in sonuna eklenir (CLOEXEC).
/// Kontrol verisi kırpıldıysa (ör. fd sınırımız doldu) fd'ler mesajlarla eşleşemeyeceği için
/// `InvalidData` döner; bağlantı kapatılmalıdır.
pub fn recv_fds(sock: RawFd, buf: &mut [u8], fds: &mut Vec<OwnedFd>) -> io::Result<usize> {
    if buf.is_empty() {
        return Err(invalid("boş okuma tamponu"));
    }
    let mut control: Control = [0; _];
    let mut iov = ffi::IoVec { base: buf.as_mut_ptr().cast(), len: buf.len() };
    let mut msg = ffi::MsgHdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        iov: &mut iov,
        iovlen: 1,
        control: control.as_mut_ptr().cast(),
        controllen: size_of::<Control>(),
        flags: 0,
    };
    let n = loop {
        let n = unsafe { ffi::recvmsg(sock, &mut msg, ffi::MSG_CMSG_CLOEXEC | ffi::MSG_DONTWAIT) };
        if n >= 0 {
            break n as usize;
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::Interrupted {
            return Err(e);
        }
    };
    let total = msg.controllen.min(size_of::<Control>());
    let base: *const u8 = control.as_ptr().cast();
    let mut off = 0;
    while off + HDR <= total {
        let h = unsafe { base.add(off).cast::<ffi::CmsgHdr>().read() };
        if h.len < HDR || h.len > total - off {
            break;
        }
        if h.level == ffi::SOL_SOCKET && h.ty == ffi::SCM_RIGHTS {
            for i in 0..(h.len - HDR) / 4 {
                let fd = unsafe { base.add(off + HDR + i * 4).cast::<i32>().read() };
                fds.push(unsafe { OwnedFd::from_raw_fd(fd) });
            }
        }
        off += h.len.next_multiple_of(8);
    }
    if msg.flags & ffi::MSG_CTRUNC != 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "fd aktarımı kırpıldı"));
    }
    Ok(n)
}

/// Karşı tarafın (pid, uid, gid) değerleri.
pub fn peer_cred(sock: RawFd) -> io::Result<(i32, u32, u32)> {
    let mut c = ffi::Ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = size_of::<ffi::Ucred>() as u32;
    cvt(unsafe {
        ffi::getsockopt(sock, ffi::SOL_SOCKET, ffi::SO_PEERCRED, (&raw mut c).cast(), &mut len)
    })?;
    Ok((c.pid, c.uid, c.gid))
}

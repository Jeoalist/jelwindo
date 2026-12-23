//! jw-sys'te bulunmayan tek libc parçası: netlink soketi.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

#[repr(C)]
struct SockaddrNl {
    family: u16,
    pad: u16,
    pid: u32,
    groups: u32,
}

unsafe extern "C" {
    fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
    fn bind(fd: i32, addr: *const SockaddrNl, len: u32) -> i32;
}

const AF_NETLINK: i32 = 16;
const SOCK_RAW_CLOEXEC_NONBLOCK: i32 = 0x80803;
const NETLINK_KOBJECT_UEVENT: i32 = 15;

/// Verilen çok noktaya yayın grubunu dinleyen, engellemeyen uevent soketi.
pub fn uevent_socket(groups: u32) -> io::Result<OwnedFd> {
    let fd = unsafe { socket(AF_NETLINK, SOCK_RAW_CLOEXEC_NONBLOCK, NETLINK_KOBJECT_UEVENT) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let addr = SockaddrNl { family: AF_NETLINK as u16, pad: 0, pid: 0, groups };
    if unsafe { bind(fd.as_raw_fd(), &addr, size_of::<SockaddrNl>() as u32) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

//! libc bildirimleri (glibc, x86_64 Linux).

use std::ffi::{c_char, c_void};

pub const O_NONBLOCK: i32 = 0o4000;
pub const O_CLOEXEC: i32 = 0o2000000;
pub const O_RDWR: i32 = 2;
pub const F_SETFD: i32 = 2;
pub const F_GETFL: i32 = 3;
pub const F_SETFL: i32 = 4;
pub const F_ADD_SEALS: i32 = 1033;
pub const F_SEAL_ALL: i32 = 0xf; // SEAL | SHRINK | GROW | WRITE
pub const CLOCK_MONOTONIC: i32 = 1;
pub const CLOCK_THREAD_CPUTIME_ID: i32 = 3;

pub const EPOLLIN: u32 = 1;
pub const EPOLLOUT: u32 = 4;
pub const EPOLLERR: u32 = 8;
pub const EPOLLHUP: u32 = 0x10;
pub const EPOLL_CTL_ADD: i32 = 1;
pub const EPOLL_CTL_DEL: i32 = 2;
pub const EPOLL_CTL_MOD: i32 = 3;

pub const IN_ATTRIB: u32 = 0x4;
pub const IN_CLOSE_WRITE: u32 = 0x8;
pub const IN_MOVED_FROM: u32 = 0x40;
pub const IN_MOVED_TO: u32 = 0x80;
pub const IN_CREATE: u32 = 0x100;
pub const IN_DELETE: u32 = 0x200;
pub const IN_Q_OVERFLOW: u32 = 0x4000;
pub const IN_IGNORED: u32 = 0x8000;
pub const IN_ONLYDIR: u32 = 0x0100_0000;

pub const PROT_READ: i32 = 1;
pub const PROT_WRITE: i32 = 2;
pub const MAP_SHARED: i32 = 1;
pub const MAP_PRIVATE: i32 = 2;
pub const MAP_FIXED: i32 = 0x10;
pub const MAP_ANONYMOUS: i32 = 0x20;
pub const MAP_FAILED: *mut c_void = usize::MAX as *mut c_void;
pub const MREMAP_MAYMOVE: i32 = 1;
pub const MFD_CLOEXEC: u32 = 1;
pub const MFD_ALLOW_SEALING: u32 = 2;

pub const SIGBUS: i32 = 7;
pub const SIG_DFL: usize = 0;
pub const SIG_ERR: usize = usize::MAX;
pub const SA_SIGINFO: i32 = 4;
pub const SA_ONSTACK: i32 = 0x0800_0000;
pub const SIG_BLOCK: i32 = 0;
pub const SIG_SETMASK: i32 = 2;

pub const SOL_SOCKET: i32 = 1;
pub const SCM_RIGHTS: i32 = 1;
pub const SO_PEERCRED: i32 = 17;
pub const MSG_CTRUNC: i32 = 0x8;
pub const MSG_DONTWAIT: i32 = 0x40;
pub const MSG_NOSIGNAL: i32 = 0x4000;
pub const MSG_CMSG_CLOEXEC: i32 = 0x4000_0000;

pub const RTLD_NOW: i32 = 2; // RTLD_LOCAL = 0

pub const CLOSE_RANGE_CLOEXEC: i32 = 4;
pub const RLIMIT_NOFILE: i32 = 7;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rlimit {
    pub cur: u64,
    pub max: u64,
}

/// x86_64'te çekirdek bu yapıyı sıkıştırılmış (12 bayt) bekler.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct EpollEvent {
    pub events: u32,
    pub data: u64,
}

#[repr(C)]
#[derive(Default)]
pub struct Tm {
    pub sec: i32,
    pub min: i32,
    pub hour: i32,
    pub mday: i32,
    pub mon: i32,
    pub year: i32,
    pub wday: i32,
    pub yday: i32,
    pub isdst: i32,
    pub gmtoff: i64,
    pub zone: usize,
}

#[repr(C)]
pub struct Timespec {
    pub sec: i64,
    pub nsec: i64,
}

#[repr(C)]
pub struct Itimerspec {
    pub interval: Timespec,
    pub value: Timespec,
}

#[repr(C)]
pub struct SigSet {
    pub bits: [u64; 16],
}

#[repr(C)]
pub struct SigAction {
    pub handler: usize,
    pub mask: SigSet,
    pub flags: i32,
    pub restorer: usize,
}

/// siginfo_t'nin bize gereken başı; toplam 128 bayt.
#[repr(C)]
pub struct SigInfo {
    pub signo: i32,
    pub errno: i32,
    pub code: i32,
    pub pad: i32,
    pub addr: usize,
    pub rest: [u64; 13],
}

#[repr(C)]
pub struct IoVec {
    pub base: *mut c_void,
    pub len: usize,
}

#[repr(C)]
pub struct MsgHdr {
    pub name: *mut c_void,
    pub namelen: u32,
    pub iov: *mut IoVec,
    pub iovlen: usize,
    pub control: *mut c_void,
    pub controllen: usize,
    pub flags: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CmsgHdr {
    pub len: usize,
    pub level: i32,
    pub ty: i32,
}

#[repr(C)]
pub struct Ucred {
    pub pid: i32,
    pub uid: u32,
    pub gid: u32,
}

const _: () = {
    assert!(size_of::<EpollEvent>() == 12);
    assert!(size_of::<SigSet>() == 128);
    assert!(size_of::<SigAction>() == 152);
    assert!(size_of::<SigInfo>() == 128);
    assert!(size_of::<MsgHdr>() == 56);
    assert!(size_of::<CmsgHdr>() == 16);
};

unsafe extern "C" {
    pub fn __errno_location() -> *mut i32;
    pub fn ioctl(fd: i32, req: u64, ...) -> i32;
    pub fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    pub fn open(path: *const c_char, flags: i32, ...) -> i32;
    pub fn pipe2(fds: *mut i32, flags: i32) -> i32;
    pub fn dup2(old: i32, new: i32) -> i32;
    pub fn read(fd: i32, buf: *mut c_void, n: usize) -> isize;
    pub fn write(fd: i32, buf: *const c_void, n: usize) -> isize;
    pub fn clock_gettime(clock: i32, ts: *mut Timespec) -> i32;

    pub fn epoll_create1(flags: i32) -> i32;
    pub fn epoll_ctl(ep: i32, op: i32, fd: i32, ev: *mut EpollEvent) -> i32;
    pub fn epoll_wait(ep: i32, evs: *mut EpollEvent, max: i32, timeout: i32) -> i32;
    pub fn timerfd_create(clock: i32, flags: i32) -> i32;
    pub fn timerfd_settime(fd: i32, flags: i32, new: *const Itimerspec, old: *mut Itimerspec) -> i32;
    pub fn inotify_init1(flags: i32) -> i32;
    pub fn inotify_add_watch(fd: i32, path: *const c_char, mask: u32) -> i32;

    pub fn sigemptyset(set: *mut SigSet) -> i32;
    pub fn sigaddset(set: *mut SigSet, sig: i32) -> i32;
    pub fn pthread_sigmask(how: i32, set: *const SigSet, old: *mut SigSet) -> i32;
    pub fn signalfd(fd: i32, mask: *const SigSet, flags: i32) -> i32;
    pub fn sigaction(sig: i32, act: *const SigAction, old: *mut SigAction) -> i32;
    pub fn signal(sig: i32, handler: usize) -> usize;
    pub fn raise(sig: i32) -> i32;

    pub fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut c_void;
    pub fn munmap(addr: *mut c_void, len: usize) -> i32;
    pub fn mremap(addr: *mut c_void, old: usize, new: usize, flags: i32, ...) -> *mut c_void;
    pub fn memfd_create(name: *const c_char, flags: u32) -> i32;

    pub fn sendmsg(fd: i32, msg: *const MsgHdr, flags: i32) -> isize;
    pub fn recvmsg(fd: i32, msg: *mut MsgHdr, flags: i32) -> isize;
    pub fn getsockopt(fd: i32, level: i32, name: i32, val: *mut c_void, len: *mut u32) -> i32;

    pub fn dlopen(name: *const c_char, flags: i32) -> *mut c_void;
    pub fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;

    pub fn fork() -> i32;
    pub fn setsid() -> i32;
    pub fn kill(pid: i32, sig: i32) -> i32;
    pub fn pidfd_open(pid: i32, flags: u32) -> i32;
    pub fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
    pub fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    pub fn execve(path: *const c_char, argv: *const *const c_char, envp: *const *const c_char) -> i32;
    pub fn _exit(code: i32) -> !;
    pub fn getrlimit(resource: i32, lim: *mut Rlimit) -> i32;
    pub fn setrlimit(resource: i32, lim: *const Rlimit) -> i32;
    pub fn close_range(first: u32, last: u32, flags: i32) -> i32;
}

use super::*;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("jw-sys-{tag}-{}-{}", std::process::id(), now_ns()));
        fs::create_dir(&p).unwrap();
        TempDir(p)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn ioctl_numbers() {
    // Çekirdek başlıklarındaki bilinen değerler.
    assert_eq!(iow::<u64>(b'b', 0), 0x4008_6200); // DMA_BUF_IOCTL_SYNC
    assert_eq!(ior::<i32>(b'E', 0x01), 0x8004_4501); // EVIOCGVERSION
    assert_eq!(io(b'd', 0x1e), 0x641e); // DRM_IOCTL_SET_MASTER
    assert_eq!(iowr::<[u64; 2]>(b'd', 0x0c), 0xc010_640c); // DRM_IOCTL_GET_CAP
}

#[test]
fn ioctl_call() {
    let (r, w) = pipe().unwrap();
    File::from(w).write_all(b"abcde").unwrap();
    let mut n = 0i32;
    unsafe { ioctl(r.as_raw_fd(), 0x541b /* FIONREAD */, &mut n) }.unwrap();
    assert_eq!(n, 5);
    assert!(unsafe { ioctl(-1, 0x541b, &mut n) }.is_err());
    assert!(dmabuf_sync(r.as_raw_fd(), true, false).is_err());
}

#[test]
fn epoll_basic() {
    let ep = Epoll::new().unwrap();
    let (mut a, b) = UnixStream::pair().unwrap();
    let token = u64::MAX - 3;
    ep.add(b.as_raw_fd(), token, true, false).unwrap();
    let mut evs = vec![Event { token: 0, readable: true, writable: true, hangup: true }];
    ep.wait(&mut evs, 0).unwrap();
    assert!(evs.is_empty());
    a.write_all(b"x").unwrap();
    ep.wait(&mut evs, 1000).unwrap();
    assert_eq!(evs, [Event { token, readable: true, writable: false, hangup: false }]);
    ep.modify(b.as_raw_fd(), 7, false, true).unwrap();
    ep.wait(&mut evs, 1000).unwrap();
    assert_eq!(evs, [Event { token: 7, readable: false, writable: true, hangup: false }]);
    drop(a);
    ep.wait(&mut evs, 1000).unwrap();
    assert!(evs[0].hangup);
    ep.remove(b.as_raw_fd()).unwrap();
    ep.wait(&mut evs, 0).unwrap();
    assert!(evs.is_empty());
    assert!(ep.remove(b.as_raw_fd()).is_err());
}

#[test]
fn epoll_many() {
    let ep = Epoll::new().unwrap();
    let ends: Vec<_> = (0..20).map(|_| UnixStream::pair().unwrap()).collect();
    for (i, (a, _)) in ends.iter().enumerate() {
        ep.add(a.as_raw_fd(), i as u64 | 1 << 40, false, true).unwrap();
    }
    let mut evs = Vec::new();
    ep.wait(&mut evs, 0).unwrap();
    let mut t: Vec<u64> = evs.iter().map(|e| e.token).collect();
    t.sort();
    assert_eq!(t, (0..20).map(|i| i | 1 << 40).collect::<Vec<_>>());
}

#[test]
fn timer() {
    let ep = Epoll::new().unwrap();
    let t = Timer::new().unwrap();
    ep.add(t.as_raw_fd(), 1, true, false).unwrap();
    let mut evs = Vec::new();
    let start = Instant::now();
    t.set(Some(Duration::from_millis(30))).unwrap();
    ep.wait(&mut evs, 5000).unwrap();
    assert_eq!(evs.len(), 1);
    assert!(start.elapsed() >= Duration::from_millis(29));
    t.ack();
    t.ack();
    ep.wait(&mut evs, 0).unwrap();
    assert!(evs.is_empty());
    t.set(Some(Duration::ZERO)).unwrap();
    ep.wait(&mut evs, 5000).unwrap();
    assert_eq!(evs.len(), 1);
    t.set(None).unwrap();
    ep.wait(&mut evs, 20).unwrap();
    assert!(evs.is_empty());
}

#[test]
fn signalfd() {
    let s = SignalFd::new(&[signal::SIGUSR1]).unwrap();
    assert_eq!(s.read(), None);
    unsafe { ffi::raise(signal::SIGUSR1) };
    assert_eq!(s.read(), Some(signal::SIGUSR1));
    assert_eq!(s.read(), None);
    assert!(SignalFd::new(&[-5]).is_err());
}

/// fork, başka testin açık dosyasını exec'e dek çocukta da açık tutar ve kapanış olayını geciktirir.
static FORK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn inotify() {
    let _g = FORK.lock().unwrap_or_else(|e| e.into_inner());
    let d = TempDir::new("inotify");
    let mut ino = Inotify::new().unwrap();
    ino.watch_dir(&d.0).unwrap();
    assert!(ino.read_names().is_empty());
    let path = d.0.join("a.toml");
    let mut f = File::create(&path).unwrap();
    f.write_all(b"yarim").unwrap();
    assert!(ino.read_names().is_empty(), "yarım yazılmış dosya bildirilmemeli");
    drop(f);
    assert_eq!(ino.read_names(), ["a.toml"]);
    fs::rename(&path, d.0.join("b.toml")).unwrap();
    assert_eq!(ino.read_names(), ["a.toml", "b.toml"]);
    std::os::unix::fs::symlink("b.toml", d.0.join("link")).unwrap();
    assert_eq!(ino.read_names(), ["link"]);
    fs::hard_link(d.0.join("b.toml"), d.0.join("hard")).unwrap();
    assert!(ino.read_names().contains(&"hard".to_string()));
    assert!(ino.watch_dir(&d.0.join("yok")).is_err());
    fs::remove_dir_all(&d.0).unwrap();
    assert!(ino.read_names().contains(&String::new()));
}

#[test]
fn memfd_and_mmap() {
    let fd = memfd("deneme", b"merhaba", true).unwrap();
    let m = Mmap::map_ro(fd.as_raw_fd(), 7, 0).unwrap();
    assert_eq!(m.as_slice(), b"merhaba");
    let mut f = File::from(fd);
    let mut s = String::new();
    f.read_to_string(&mut s).unwrap();
    assert_eq!(s, "merhaba");
    assert!(f.set_len(3).is_err());
    assert!(f.write_all(b"x").is_err());
    assert!(Mmap::map_rw(f.as_raw_fd(), 7, 0).is_err());
    assert!(Mmap::map_ro(f.as_raw_fd(), 0, 0).is_err());
    assert!(memfd("a\0b", b"", false).is_err());

    let fd = memfd("yaz", &[0; 8192], false).unwrap();
    let mut m = Mmap::map_rw(fd.as_raw_fd(), 4096, 4096).unwrap();
    assert_eq!(m.len(), 4096);
    m.as_mut_slice()[0] = 9;
    let all = Mmap::map_ro(fd.as_raw_fd(), 8192, 0).unwrap();
    assert_eq!(all.as_slice()[4096], 9);
}

#[test]
fn shm_survives_truncate() {
    let f = File::from(memfd("havuz", &[0xab; 16384], false).unwrap());
    let other = File::from(memfd("saglam", &[0xcd; 8192], false).unwrap());
    let mut m = ShmMap::map(f.as_raw_fd(), 16384).unwrap();
    let healthy = ShmMap::map(other.as_raw_fd(), 8192).unwrap();
    assert!(m.as_slice().iter().all(|b| *b == 0xab));
    f.set_len(4096).unwrap();
    assert!(!m.faulted());
    // 2. sayfaya erişim gerçek SIGBUS üretir.
    assert_eq!(unsafe { m.as_slice().as_ptr().add(5000).read_volatile() }, 0);
    assert!(m.faulted());
    assert!(m.as_slice().iter().all(|b| *b == 0));
    m.as_mut_slice().unwrap()[16383] = 1;
    // Kopmuş havuz da büyüyebilmeli.
    m.resize(1 << 20).unwrap();
    assert_eq!(m.as_slice()[16383], 1);
    assert_eq!(m.as_slice()[(1 << 20) - 1], 0);
    assert!(!healthy.faulted());
    assert!(healthy.as_slice().iter().all(|b| *b == 0xcd));
}

#[test]
fn shm_write_fault_and_oversized() {
    let f = File::from(memfd("havuz", &[1; 100], false).unwrap());
    let mut m = ShmMap::map(f.as_raw_fd(), 3 * 4096 + 10).unwrap();
    m.as_mut_slice().unwrap()[3 * 4096 + 9] = 5; // dosyanın ötesine yazma
    assert!(m.faulted());
}

#[test]
fn shm_resize_and_readonly() {
    let f = File::from(memfd("havuz", &[7; 4096], false).unwrap());
    let mut m = ShmMap::map(f.as_raw_fd(), 4096).unwrap();
    f.set_len(1 << 20).unwrap();
    m.resize(1 << 20).unwrap();
    assert_eq!((m.len(), m.as_slice()[4095], m.as_slice()[4096]), (1 << 20, 7, 0));
    assert!(m.resize(4096).is_err());
    assert!(!m.faulted());
    // Taşınmış eşlemede de koruma sürmeli.
    f.set_len(0).unwrap();
    assert_eq!(unsafe { m.as_slice().as_ptr().add(900_000).read_volatile() }, 0);
    assert!(m.faulted());

    let sealed = memfd("muhurlu", &[3; 4096], true).unwrap();
    let mut m = ShmMap::map(sealed.as_raw_fd(), 4096).unwrap();
    assert_eq!(m.as_slice()[0], 3);
    assert!(m.as_mut_slice().is_none());
    assert!(ShmMap::map(sealed.as_raw_fd(), 0).is_err());
    assert!(ShmMap::map(-1, 4096).is_err());
}

#[test]
fn shm_many_pools() {
    // Tek öbekten (64) fazla havuz; hepsi korunmalı, yuvalar yeniden kullanılmalı.
    for _ in 0..3 {
        let f = File::from(memfd("cok", &[1; 4096], false).unwrap());
        let maps: Vec<_> = (0..200).map(|_| ShmMap::map(f.as_raw_fd(), 4096).unwrap()).collect();
        f.set_len(0).unwrap();
        for m in &maps {
            assert!(!m.faulted());
            assert_eq!(unsafe { m.as_slice().as_ptr().read_volatile() }, 0);
            assert!(m.faulted());
        }
    }
}

/// Aşağıdaki testlerce ayrı süreçte çalıştırılır; tek başına bir şey yapmaz.
#[test]
fn child_foreign_sigbus() {
    match std::env::var("JW_SYS_CHILD").as_deref() {
        Ok("fault") => {
            install_sigbus_handler().unwrap();
            let f = File::from(memfd("x", &[1; 4096], false).unwrap());
            let m = Mmap::map_rw(f.as_raw_fd(), 4096, 0).unwrap();
            f.set_len(0).unwrap();
            unsafe { m.as_slice().as_ptr().read_volatile() };
        }
        Ok("raise") => {
            install_sigbus_handler().unwrap();
            unsafe { ffi::raise(ffi::SIGBUS) };
        }
        _ => {}
    }
}

#[test]
fn foreign_sigbus_still_kills() {
    for mode in ["fault", "raise"] {
        let _g = FORK.lock().unwrap_or_else(|e| e.into_inner());
        let st = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::child_foreign_sigbus"])
            .env("JW_SYS_CHILD", mode)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert_eq!(st.signal(), Some(ffi::SIGBUS), "{mode}");
    }
}

#[test]
fn fd_passing() {
    let (a, b) = UnixStream::pair().unwrap();
    let mut buf = [0u8; 64];
    let mut fds = Vec::new();
    let e = recv_fds(b.as_raw_fd(), &mut buf, &mut fds).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock);
    let x = memfd("x", b"bir", false).unwrap();
    let y = memfd("y", b"iki", false).unwrap();
    assert_eq!(send_fds(a.as_raw_fd(), b"veri", &[x.as_raw_fd(), y.as_raw_fd()]).unwrap(), 4);
    assert_eq!(recv_fds(b.as_raw_fd(), &mut buf, &mut fds).unwrap(), 4);
    assert_eq!(&buf[..4], b"veri");
    let got: Vec<String> = fds
        .drain(..)
        .map(|fd| {
            // CLOEXEC işaretli gelmeli (F_GETFD = 1).
            assert_eq!(unsafe { ffi::fcntl(fd.as_raw_fd(), 1) }, 1);
            let m = Mmap::map_ro(fd.as_raw_fd(), 3, 0).unwrap();
            String::from_utf8(m.as_slice().to_vec()).unwrap()
        })
        .collect();
    assert_eq!(got, ["bir", "iki"]);

    // Çekirdek sınırı kadar fd kırpılmadan geçmeli.
    let many = vec![x.as_raw_fd(); MAX_FDS_PER_MSG];
    assert_eq!(send_fds(a.as_raw_fd(), b"z", &many).unwrap(), 1);
    assert_eq!(recv_fds(b.as_raw_fd(), &mut buf, &mut fds).unwrap(), 1);
    assert_eq!(fds.len(), MAX_FDS_PER_MSG);
    assert!(send_fds(a.as_raw_fd(), b"z", &vec![0; MAX_FDS_PER_MSG + 1]).is_err());
    assert!(send_fds(a.as_raw_fd(), b"", &[0]).is_err());

    drop(a);
    assert_eq!(recv_fds(b.as_raw_fd(), &mut buf, &mut fds).unwrap(), 0);
    // SIGPIPE değil, EPIPE.
    assert_eq!(send_fds(b.as_raw_fd(), b"z", &[]).unwrap_err().kind(), std::io::ErrorKind::BrokenPipe);
}

#[test]
fn cred_time_dev() {
    let (a, _b) = UnixStream::pair().unwrap();
    let (pid, uid, _) = peer_cred(a.as_raw_fd()).unwrap();
    assert_eq!(pid, std::process::id() as i32);
    assert_eq!(uid, fs::metadata("/proc/self").unwrap().uid());
    let t = now_ns();
    std::thread::sleep(Duration::from_millis(2));
    assert!(now_ns() - t >= 2_000_000);
    assert!(now_ms().wrapping_sub((t / 1_000_000) as u32) < 60_000);
    assert_eq!(dev_numbers(Path::new("/dev/null")).unwrap(), (1, 3));
    assert_eq!(dev_id(Path::new("/dev/null")).unwrap(), 0x103);
    assert!(dev_id(Path::new("/")).is_err());
    set_nonblocking(a.as_raw_fd()).unwrap();
    assert_eq!((&a).read(&mut [0; 1]).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

#[test]
fn spawn() {
    let _g = FORK.lock().unwrap_or_else(|e| e.into_inner());
    let d = TempDir::new("spawn");
    let out = d.0.join("out");
    // Bloklanmış sinyal çocuğa geçmemeli.
    let _s = SignalFd::new(&[signal::SIGUSR2]).unwrap();
    let cmd = format!(
        "{{ echo \"$JW_X\"; readlink /proc/self/fd/0; grep -E '^Sig(Blk|Ign)' /proc/self/status; ps -o ppid=,sid= -p $$; echo $$; }} > {0}.tmp; mv {0}.tmp {0}",
        out.display()
    );
    spawn_shell(&cmd, &[("JW_X".into(), "değer 1".into())]).unwrap();
    let start = Instant::now();
    while !out.exists() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    let text = fs::read_to_string(&out).unwrap();
    let l: Vec<&str> = text.lines().collect();
    assert_eq!(&l[..2], ["değer 1", "/dev/null"], "{text}");
    assert_eq!(l[2], "SigBlk:\t0000000000000000");
    assert_eq!(l[3], "SigIgn:\t0000000000000000");
    let ids: Vec<u32> = l[4].split_whitespace().map(|x| x.parse().unwrap()).collect();
    assert_ne!(ids[0], std::process::id(), "çocuk bize bağlı kalmamalı");
    assert_ne!(ids[1], l[5].parse().unwrap(), "oturum lideri olmamalı");
    assert!(spawn_shell("a\0b", &[]).is_err());
    assert!(spawn_shell("true", &[("A=B".into(), "".into())]).is_err());
}

/// İzlenen çocuk: yalnızca verilen fd geçer, ortam tam olarak verilendir, bitişi epoll'dan görülür.
#[test]
fn watched_process() {
    let _g = FORK.lock().unwrap_or_else(|e| e.into_inner());
    let (rd, wr) = pipe().unwrap();
    let (secret, _w) = pipe().unwrap();
    let env = [("JW_Y".into(), "z".into())].into();
    let cmd = format!("echo \"$JW_Y$HOME\" >&{0}; [ -e /proc/self/fd/{1} ] && echo sızdı >&{0}; exit 3", wr.as_raw_fd(), secret.as_raw_fd());
    let p = Process::spawn("/bin/sh".as_ref(), &["-c", &cmd], env, &[wr.as_raw_fd()]).unwrap();
    assert!(process_alive(p.pid()));
    drop(wr);
    let mut out = String::new();
    std::io::Read::read_to_string(&mut fs::File::from(rd), &mut out).unwrap();
    assert_eq!(out, "z\n");
    let ep = Epoll::new().unwrap();
    ep.add(p.as_raw_fd(), 7, true, false).unwrap();
    let mut evs = Vec::new();
    ep.wait(&mut evs, 5000).unwrap();
    assert_eq!((evs.len(), p.try_wait().unwrap().code()), (1, Some(3)));
    assert!(!process_alive(p.pid()));
    ep.remove(p.as_raw_fd()).unwrap();

    let p = Process::spawn("/bin/sleep".as_ref(), &["60"], Default::default(), &[]).unwrap();
    assert!(p.try_wait().is_none());
    p.signal(signal::SIGTERM);
    ep.add(p.as_raw_fd(), 8, true, false).unwrap();
    ep.wait(&mut evs, 5000).unwrap();
    assert_eq!(std::os::unix::process::ExitStatusExt::signal(&p.try_wait().unwrap()), Some(signal::SIGTERM));
    assert!(Process::spawn("/yok/program".as_ref(), &[], Default::default(), &[]).is_err());
    assert!(process_alive(1), "başkasının süreci de yaşıyor sayılır");
}

#[test]
fn nofile_limit_is_restored_in_children() {
    let _g = FORK.lock().unwrap_or_else(|e| e.into_inner());
    let soft = || {
        let t = fs::read_to_string("/proc/self/limits").unwrap();
        let l = t.lines().find(|l| l.starts_with("Max open files")).unwrap().to_string();
        l.split_whitespace().nth(3).unwrap().to_string()
    };
    let before = soft();
    let max = raise_nofile_limit().unwrap();
    assert_eq!(soft(), max.to_string());
    let out = std::env::temp_dir().join(format!("jw-sys-nofile-{}", std::process::id()));
    let _ = fs::remove_file(&out);
    spawn_shell(&format!("ulimit -Sn > {0}.tmp; mv {0}.tmp {0}", out.display()), &[]).unwrap();
    let start = Instant::now();
    while !out.exists() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fs::read_to_string(&out).unwrap().trim(), before);
    let _ = fs::remove_file(&out);
}

#[test]
fn dmabuf_clone() {
    let fd = memfd("d", b"abc", false).unwrap();
    let raw = fd.as_raw_fd();
    let d = Dmabuf { w: 1, h: 2, fourcc: 3, modifier: 4, planes: vec![DmabufPlane { fd, offset: 5, stride: 6 }] };
    let c = d.try_clone().unwrap();
    assert_ne!(c.planes[0].fd.as_raw_fd(), raw);
    drop(d);
    assert_eq!((c.w, c.h, c.fourcc, c.modifier, c.planes[0].offset, c.planes[0].stride), (1, 2, 3, 4, 5, 6));
    assert_eq!(Mmap::map_ro(c.planes[0].fd.as_raw_fd(), 3, 0).unwrap().as_slice(), b"abc");
}

#[test]
fn dynamic_library() {
    let lib = dlopen("libm.so.6").unwrap();
    let cos: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(lib.sym("cos").unwrap()) };
    assert_eq!(cos(0.0), 1.0);
    assert!(lib.sym("boyle_bir_sembol_yok").is_none());
    assert!(lib.sym("a\0b").is_none());
    assert!(dlopen("libboyle-bir-kitaplik-yok.so").is_none());
}

#[test]
fn fence_queries_fail_softly() {
    let (r, _w) = pipe().unwrap();
    assert_eq!(fence_time(r.as_raw_fd()), None);
    assert!(dmabuf_fence(r.as_raw_fd()).is_err());
}

#[test]
fn local_time_fields() {
    // Dilimden bağımsız: gün farkı en çok bir, saniye aynı (2026-03-07 12:00:05 UTC).
    let t = local_time(1_772_884_805).unwrap();
    assert_eq!((t[0], t[1], t[5]), (2026, 3, 5));
    assert!((6..=8).contains(&t[2]) && (0..24).contains(&t[3]) && (0..60).contains(&t[4]), "{t:?}");
}

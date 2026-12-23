//! Nested arka ucu gerçek bir Wayland sunucusuna karşı: ayrı XDG_RUNTIME_DIR'de ekransız weston.
//! Kullanıcının oturumuna dokunmaz. weston kurulu değilse atlanır.

use jw_backend::{BackendEvent, Rect, open_nested};
use jw_sys::Epoll;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Weston(Child, std::path::PathBuf);

impl Drop for Weston {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

fn start() -> Option<Weston> {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("jw-weston-{}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).ok()?;
    let child = Command::new("weston")
        .args(["--backend=headless", "--renderer=pixman", "--shell=kiosk", "--socket=jw-test", "--no-config"])
        .args(["--width=640", "--height=480", "--idle-time=0"])
        .env("XDG_RUNTIME_DIR", &dir)
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let w = Weston(child, dir);
    let end = Instant::now() + Duration::from_secs(5);
    while !w.1.join("jw-test").exists() {
        if Instant::now() > end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Some(w)
}

#[test]
fn nested_on_headless_weston() {
    let Some(w) = start() else { return eprintln!("weston yok ya da başlamadı, atlandı") };
    // SAFETY: bu ikilide tek test var; ortamı okuyan başka iş parçacığı yok.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &w.1);
        std::env::set_var("WAYLAND_DISPLAY", "jw-test");
    }
    let mut b = open_nested(320, 200).unwrap();
    println!("{:?} render={:?} biçim={}", b.outputs(), b.render_node(), b.scanout_formats(0).len());
    let ep = Epoll::new().unwrap();
    for fd in b.fds() {
        ep.add(fd, 0, true, false).unwrap();
    }
    let (mut frames, mut ages, mut evs, mut out) = (0, vec![], vec![], vec![]);
    let end = Instant::now() + Duration::from_secs(10);
    while frames < 30 {
        assert!(Instant::now() < end, "yalnızca {frames} kare gösterildi: {ages:?}");
        if let Some(f) = b.begin_frame(0) {
            ages.push(f.age);
            f.pixels.fill(ages.len() as u8);
            let (w, h) = (f.w, f.h);
            b.end_frame(0, &[Rect { x: 0, y: 0, w, h }]).unwrap();
        }
        ep.wait(&mut evs, 100).unwrap();
        out.clear();
        b.dispatch(&mut out).unwrap();
        frames += out.iter().filter(|e| matches!(e, BackendEvent::Presented { .. })).count();
        assert!(!out.contains(&BackendEvent::Quit));
    }
    println!("yaşlar: {ages:?}");
    assert!(ages.len() <= 31 && ages[5..].iter().all(|a| (1..=3).contains(a)));
    drop(w);
    // Sunucu ölünce panik değil Quit.
    let end = Instant::now() + Duration::from_secs(5);
    while !out.contains(&BackendEvent::Quit) {
        assert!(Instant::now() < end);
        ep.wait(&mut evs, 100).unwrap();
        b.dispatch(&mut out).unwrap();
    }
}

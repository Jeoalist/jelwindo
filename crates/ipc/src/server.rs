//! Soketler: istek (`.socket.sock`) ve olay (`.socket2.sock`) istemcileri.
//!
//! Hiçbir işlem beklemez. İçeride ayrı bir epoll vardır; sunucu yalnızca onun fd'sini izler.
//! Böylece sık açılıp kapanan istemci fd'leri (ve yeniden kullanılan numaraları) dışarı sızmaz.

use crate::types::{IpcEvent, WsRef};
use crate::{Host, request};
use jw_sys::{AsRawFd, Epoll, RawFd, Timer};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_REQUEST: usize = 64 << 10;
/// Okumayan bir olay dinleyicisi için biriktirilen en çok veri.
const MAX_EVENT_QUEUE: usize = 256 << 10;
const MAX_CLIENTS: usize = 64;
/// Bağlantının toplam ömrü: istek + yanıtın okunması.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_millis(if cfg!(test) { 500 } else { 5000 });
/// Hyprland olay satırını 1024 bayta keser.
const MAX_EVENT: usize = 1024;

const T_REQ: u64 = 0;
const T_EV: u64 = 1;
const T_TIMER: u64 = 2;
const T_FIRST: u64 = 16;

struct Peer {
    sock: UnixStream,
    /// Olay dinleyicilerinde None.
    deadline: Option<Instant>,
    input: Vec<u8>,
    out: Vec<u8>,
    sent: usize,
    replied: bool,
}

pub struct Ipc {
    epoll: Epoll,
    timer: Timer,
    req: UnixListener,
    ev: UnixListener,
    peers: BTreeMap<u64, Peer>,
    next: u64,
    dir: PathBuf,
    signature: String,
    uid: u32,
    test: bool,
}

/// `jelwindo_<unix zamanı>_<rastgele>`; `hyprctl instances` zamanı iki alt çizginin arasından okur.
pub fn make_signature() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let mut r = [0u8; 4];
    let rnd = match fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut r)) {
        Ok(()) => u32::from_ne_bytes(r),
        Err(_) => t.subsec_nanos() ^ std::process::id(),
    };
    format!("jelwindo_{}_{rnd}", t.as_secs())
}

impl Ipc {
    /// `<runtime_dir>/hypr/<signature>/` altında soketleri ve `hyprland.lock`'u kurar.
    /// Aynı imzayla çalışan bir örnek varsa `AddrInUse` döner.
    pub fn new(runtime_dir: &Path, signature: &str) -> io::Result<Ipc> {
        let ok = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        if signature.is_empty() || !signature.chars().all(ok) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "geçersiz imza"));
        }
        let hypr = runtime_dir.join("hypr");
        let dir = hypr.join(signature);
        let mut mk = fs::DirBuilder::new();
        mk.mode(0o700);
        for d in [&hypr, &dir] {
            match mk.create(d) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && d.is_dir() => {}
                r => r?,
            }
        }
        let (rp, ep) = (dir.join(".socket.sock"), dir.join(".socket2.sock"));
        if UnixStream::connect(&rp).is_ok() {
            return Err(io::Error::new(io::ErrorKind::AddrInUse, "bu imzayla çalışan bir örnek var"));
        }
        for p in [&rp, &ep] {
            match fs::remove_file(p) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        let bind = |p: &Path| -> io::Result<UnixListener> {
            let l = UnixListener::bind(p)?;
            l.set_nonblocking(true)?;
            Ok(l)
        };
        let (req, ev) = (bind(&rp)?, bind(&ep)?);
        let (epoll, timer) = (Epoll::new()?, Timer::new()?);
        epoll.add(req.as_raw_fd(), T_REQ, true, false)?;
        epoll.add(ev.as_raw_fd(), T_EV, true, false)?;
        epoll.add(timer.as_raw_fd(), T_TIMER, true, false)?;
        let ipc = Ipc {
            epoll,
            timer,
            req,
            ev,
            peers: BTreeMap::new(),
            next: T_FIRST,
            uid: fs::metadata(&dir)?.uid(),
            dir,
            signature: signature.into(),
            test: false,
        };
        ipc.set_wayland_display("")?;
        Ok(ipc)
    }

    pub fn signature(&self) -> &str {
        &self.signature
    }

    /// `hyprland.lock`'a Wayland soketinin adını yazar (ör. `wayland-1`). Soket açılınca çağrılmalı.
    pub fn set_wayland_display(&self, name: &str) -> io::Result<()> {
        fs::write(self.dir.join("hyprland.lock"), format!("{}\n{name}\n", std::process::id()))
    }

    /// X11 ekranının adını (`:0`) `x11-display` dosyasına yazar; `jelwindo-session` okur. `hyprland.lock` hazır olunca
    /// beklenen her şey hazır sayıldığından `set_wayland_display`'den önce çağrılmalı.
    pub fn set_x11_display(&self, name: &str) -> io::Result<()> {
        fs::write(self.dir.join("x11-display"), format!("{name}\n"))
    }

    /// `test ...` isteklerini açar (`--test-ipc`). Varsayılan kapalı.
    pub fn set_test_enabled(&mut self, on: bool) {
        self.test = on;
    }

    /// Tek ve ömür boyu değişmeyen bir fd: yalnızca okuma beklenir.
    pub fn fds(&self) -> Vec<(RawFd, bool)> {
        vec![(self.epoll.as_raw_fd(), false)]
    }

    /// `fds()` hazır olduğunda çağrılır. `fd` değeri önemsizdir; hazır olan her şey işlenir.
    pub fn dispatch(&mut self, _fd: RawFd, host: &mut dyn Host) {
        let mut events = Vec::new();
        if self.epoll.wait(&mut events, 0).is_err() {
            return;
        }
        for e in events {
            match e.token {
                T_REQ => self.accept(false),
                T_EV => self.accept(true),
                T_TIMER => self.timer.ack(),
                id => self.serve(id, e.readable || e.hangup, host),
            }
        }
        self.expire();
    }

    pub fn emit(&mut self, ev: &IpcEvent) {
        let data = format_event(ev);
        let ids: Vec<u64> = self.peers.iter().filter(|(_, p)| p.deadline.is_none()).map(|(i, _)| *i).collect();
        for id in ids {
            if let Some(p) = self.peers.get_mut(&id) {
                p.out.extend_from_slice(data.as_bytes());
            }
            self.flush(id);
        }
    }

    fn accept(&mut self, events: bool) {
        // Seviye tetiklemeli: kalan bağlantılar bir sonraki turda alınır.
        for _ in 0..16 {
            let l = if events { &self.ev } else { &self.req };
            let Ok((sock, _)) = l.accept() else { return };
            let same_user = matches!(jw_sys::peer_cred(sock.as_raw_fd()), Ok((_, u, _)) if u == self.uid || u == 0);
            let count = self.peers.values().filter(|p| p.deadline.is_none() == events).count();
            if !same_user || sock.set_nonblocking(true).is_err() {
                continue;
            }
            if count >= MAX_CLIENTS {
                if events {
                    continue;
                }
                // Asılı kalmış istemciler yenileri engellemesin: en eskisi gider.
                let old = self.peers.iter().find(|(_, p)| p.deadline.is_some()).map(|(i, _)| *i);
                if let Some(id) = old {
                    self.close(id);
                }
            }
            let id = self.next;
            if self.epoll.add(sock.as_raw_fd(), id, true, false).is_err() {
                continue;
            }
            self.next += 1;
            let deadline = (!events).then(|| Instant::now() + REQUEST_TIMEOUT);
            self.peers.insert(id, Peer { sock, deadline, input: Vec::new(), out: Vec::new(), sent: 0, replied: false });
        }
    }

    fn close(&mut self, id: u64) {
        if let Some(p) = self.peers.remove(&id) {
            let _ = self.epoll.remove(p.sock.as_raw_fd());
        }
    }

    fn serve(&mut self, id: u64, readable: bool, host: &mut dyn Host) {
        let Some(p) = self.peers.get_mut(&id) else { return };
        if readable && !p.replied {
            let mut buf = [0u8; 4096];
            let mut eof = false;
            // Olay istemcisinin yazdığı atılır; tur başına okuma sınırlıdır.
            for _ in 0..=MAX_REQUEST / buf.len() {
                match p.sock.read(&mut buf) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) if p.deadline.is_some() => p.input.extend_from_slice(&buf[..n]),
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => return self.close(id),
                }
                if p.input.len() > MAX_REQUEST {
                    return self.close(id);
                }
            }
            if p.deadline.is_none() {
                if eof {
                    return self.close(id);
                }
            } else if p.input.is_empty() {
                if eof {
                    self.close(id);
                }
                return;
            } else {
                // Protokolde uzunluk ya da bitiş işareti yok: soketteki her şey tek istektir.
                let text = String::from_utf8_lossy(&std::mem::take(&mut p.input)).into_owned();
                p.replied = true;
                p.out = request::handle(&text, host, self.test).into_bytes();
            }
        }
        self.flush(id);
    }

    /// Yazılabildiği kadar yazar; yanıtı biten istek istemcisini kapatır.
    fn flush(&mut self, id: u64) {
        let Some(p) = self.peers.get_mut(&id) else { return };
        while p.sent < p.out.len() {
            match p.sock.write(&p.out[p.sent..]) {
                Ok(0) => return self.close(id),
                Ok(n) => p.sent += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => return self.close(id),
            }
        }
        let pending = p.sent < p.out.len();
        if pending {
            p.out.drain(..p.sent);
        } else {
            p.out.clear();
        }
        p.sent = 0;
        if (!pending && p.replied) || (p.deadline.is_none() && p.out.len() > MAX_EVENT_QUEUE) {
            return self.close(id);
        }
        // Yanıt beklerken okuma izlenmez: istemcinin fazladan yazması bizi döndürmesin.
        let _ = self.epoll.modify(p.sock.as_raw_fd(), id, !p.replied, pending);
    }

    /// Süresi dolanları kapatır, zamanlayıcıyı en yakın bitişe kurar (istemci yoksa kapalı).
    fn expire(&mut self) {
        let now = Instant::now();
        let dead: Vec<u64> =
            self.peers.iter().filter(|(_, p)| p.deadline.is_some_and(|d| d <= now)).map(|(i, _)| *i).collect();
        for id in dead {
            self.close(id);
        }
        let next = self.peers.values().filter_map(|p| p.deadline).min();
        let _ = self.timer.set(next.map(|d| d.saturating_duration_since(now).max(Duration::from_millis(1))));
    }

    #[cfg(test)]
    pub(crate) fn peer_count(&self) -> usize {
        self.peers.len()
    }
}

impl Drop for Ipc {
    fn drop(&mut self) {
        // Yalnızca bilinen dosyalar silinir; dizinde başka bir şey varsa dizin kalır.
        for f in [".socket.sock", ".socket2.sock", "hyprland.lock", "x11-display", ".hyprpaper.sock"] {
            let _ = fs::remove_file(self.dir.join(f));
        }
        let _ = fs::remove_dir(&self.dir);
    }
}

fn format_event(ev: &IpcEvent) -> String {
    let mut o = String::new();
    let mut add = |name: &str, data: &str| {
        let mut l = format!("{name}>>{data}").replace(['\n', '\r'], " ");
        if l.len() > MAX_EVENT {
            // Dinleyiciler geçerli UTF-8 bekler (GIO read_line_utf8).
            let mut n = MAX_EVENT;
            while !l.is_char_boundary(n) {
                n -= 1;
            }
            l.truncate(n);
        }
        o.push_str(&l);
        o.push('\n');
    };
    use IpcEvent as E;
    match ev {
        E::Workspace { id, name } => {
            add("workspace", name);
            add("workspacev2", &format!("{id},{name}"));
        }
        E::FocusedMon { mon, ws } => {
            add("focusedmon", &format!("{mon},{}", ws.name));
            add("focusedmonv2", &format!("{mon},{}", ws.id));
        }
        E::ActiveWindow { class, title, addr } => {
            add("activewindow", &format!("{class},{title}"));
            add("activewindowv2", &addr.map(|a| format!("{a:x}")).unwrap_or_default());
        }
        E::OpenWindow { addr, workspace, class, title } => {
            add("openwindow", &format!("{addr:x},{workspace},{class},{title}"));
        }
        E::CloseWindow { addr } => add("closewindow", &format!("{addr:x}")),
        E::MoveWindow { addr, ws } => {
            add("movewindow", &format!("{addr:x},{}", ws.name));
            add("movewindowv2", &format!("{addr:x},{},{}", ws.id, ws.name));
        }
        E::WindowTitle { addr, title } => {
            add("windowtitle", &format!("{addr:x}"));
            add("windowtitlev2", &format!("{addr:x},{title}"));
        }
        E::CreateWorkspace { id, name } => {
            add("createworkspace", name);
            add("createworkspacev2", &format!("{id},{name}"));
        }
        E::DestroyWorkspace { id, name } => {
            add("destroyworkspace", name);
            add("destroyworkspacev2", &format!("{id},{name}"));
        }
        E::MoveWorkspace { id, name, mon } => {
            add("moveworkspace", &format!("{name},{mon}"));
            add("moveworkspacev2", &format!("{id},{name},{mon}"));
        }
        E::ActiveSpecial { ws, mon } => {
            let (id, name) = match ws {
                Some(WsRef { id, name }) => (id.to_string(), name.as_str()),
                None => (String::new(), ""),
            };
            add("activespecial", &format!("{name},{mon}"));
            add("activespecialv2", &format!("{id},{name},{mon}"));
        }
        E::Fullscreen(on) => add("fullscreen", if *on { "1" } else { "0" }),
        E::ChangeFloating { addr, floating } => add("changefloatingmode", &format!("{addr:x},{}", *floating as u8)),
        E::Pin { addr, pinned } => add("pin", &format!("{addr:x},{}", *pinned as u8)),
        E::Urgent { addr } => add("urgent", &format!("{addr:x}")),
        E::OpenLayer(ns) => add("openlayer", ns),
        E::CloseLayer(ns) => add("closelayer", ns),
        E::MonitorAdded { id, name, description } => {
            add("monitoradded", name);
            add("monitoraddedv2", &format!("{id},{name},{}", description.replace(',', "")));
        }
        E::MonitorRemoved { id, name, description } => {
            add("monitorremoved", name);
            add("monitorremovedv2", &format!("{id},{name},{}", description.replace(',', "")));
        }
        E::ActiveLayout { keyboard, layout } => add("activelayout", &format!("{keyboard},{layout}")),
        E::Screencast { active, owner } => add("screencast", &format!("{},{owner}", *active as u8)),
        E::ConfigReloaded => add("configreloaded", ""),
    }
    o
}

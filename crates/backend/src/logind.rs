//! logind oturum denetimi: aygıtları root olmadan açar, VT geçişini yönetir.
//!
//! `TakeControl` VT'yi grafik kipine alır ve klavyesini susturur; `ReleaseControl` ya da D-Bus
//! bağlantısının kopması (çökme dahil) geri alır.

use crate::dbus::{Bus, Message, Val};
use crate::err;
use std::io;
use std::os::fd::{OwnedFd, RawFd};
use std::os::unix::fs::MetadataExt;

const DEST: &str = "org.freedesktop.login1";
const ROOT: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";
const SEAT: &str = "org.freedesktop.login1.Seat";
const USER: &str = "org.freedesktop.login1.User";
const PROPS: &str = "org.freedesktop.DBus.Properties";

#[derive(Debug)]
pub enum LogindEvent {
    /// `kind`: "pause" (onay bekler, [`Logind::pause_complete`]), "force" (fd zaten iptal), "gone".
    Pause { major: u32, minor: u32, kind: String },
    Resume { major: u32, minor: u32, fd: Option<OwnedFd> },
    /// Oturum kapandı.
    Removed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionInfo {
    pub path: String,
    pub id: String,
    pub seat: String,
    pub active: bool,
}

pub struct Logind {
    bus: Bus,
    pub session: SessionInfo,
    controlled: bool,
}

fn get(bus: &mut Bus, path: &str, iface: &str, prop: &str) -> io::Result<Val> {
    let m = Message::call(DEST, path, PROPS, "Get").args("ss", vec![Val::Str(iface.into()), Val::Str(prop.into())]);
    bus.call(m)?.body.into_iter().next().ok_or_else(|| err("boş özellik yanıtı"))
}

/// Bir yolun kullanılabilir (bize ait, koltuğu olan) bir oturum olup olmadığını denetler.
fn inspect(bus: &mut Bus, path: &str, uid: u32) -> io::Result<SessionInfo> {
    let user = get(bus, path, SESSION, "User")?;
    if user.items().first().and_then(Val::u32) != Some(uid) {
        return Err(err(format!("{path} başka kullanıcının")));
    }
    let seat = get(bus, path, SESSION, "Seat")?;
    let seat = seat.items().get(1).and_then(Val::str).filter(|s| *s != "/").unwrap_or("").to_string();
    if seat.is_empty() {
        return Err(err(format!("{path} oturumunun koltuğu (seat) yok")));
    }
    let id = get(bus, path, SESSION, "Id")?.str().unwrap_or("").to_string();
    let active = get(bus, path, SESSION, "Active")?.bool().unwrap_or(false);
    Ok(SessionInfo { path: path.into(), id, seat, active })
}

/// Salt okunur: oturumu bulur, hiçbir şeyi değiştirmez.
pub fn find_session(bus: &mut Bus) -> io::Result<SessionInfo> {
    let uid = std::fs::metadata("/proc/self")?.uid();
    let path_of = |r: Message| r.body.first().and_then(Val::str).map(str::to_string).ok_or_else(|| err("boş yanıt"));
    let mut errors = Vec::new();
    for step in 0..3 {
        let path = match step {
            0 => {
                let Ok(id) = std::env::var("XDG_SESSION_ID") else { continue };
                let m = Message::call(DEST, ROOT, MANAGER, "GetSession").args("s", vec![Val::Str(id)]);
                bus.call(m).and_then(path_of)
            }
            1 => {
                let pid = vec![Val::U32(std::process::id())];
                bus.call(Message::call(DEST, ROOT, MANAGER, "GetSessionByPID").args("u", pid)).and_then(path_of)
            }
            // systemd kullanıcı hizmeti (uwsm): süreç oturum kapsamında değildir.
            _ => bus
                .call(Message::call(DEST, ROOT, MANAGER, "GetUser").args("u", vec![Val::U32(uid)]))
                .and_then(path_of)
                .and_then(|u| get(bus, &u, USER, "Display"))
                .and_then(|d| match d.items().get(1).and_then(Val::str) {
                    Some(p) if p != "/" => Ok(p.to_string()),
                    _ => Err(err("kullanıcının görüntü oturumu yok")),
                }),
        };
        match path.and_then(|p| inspect(bus, &p, uid)) {
            Ok(s) => return Ok(s),
            Err(e) => errors.push(e.to_string()),
        }
    }
    Err(err(format!("logind oturumu bulunamadı: {}", errors.join("; "))))
}

impl Logind {
    /// Oturumu bulur ve denetimini ALIR.
    pub fn take_control() -> io::Result<Logind> {
        let mut bus = Bus::system()?;
        let session = find_session(&mut bus)?;
        let rule = format!("type='signal',sender='{DEST}',path='{ROOT}',member='SessionRemoved'");
        let d = "org.freedesktop.DBus";
        bus.call(Message::call(d, "/org/freedesktop/DBus", d, "AddMatch").args("s", vec![Val::Str(rule)]))?;
        // PauseDevice/ResumeDevice doğrudan denetleyiciye gönderilir; eşleşme kuralı gerekmez.
        let mut l = Logind { bus, session, controlled: false };
        l.session_call("TakeControl", "b", vec![Val::Bool(false)])?;
        l.controlled = true;
        if let Err(e) = l.session_call("SetType", "s", vec![Val::Str("wayland".into())]) {
            eprintln!("jw-backend: SetType: {e}");
        }
        if !l.session.active {
            if let Err(e) = l.session_call("Activate", "", vec![]) {
                eprintln!("jw-backend: Activate: {e}");
            }
        }
        Ok(l)
    }

    fn session_call(&mut self, member: &str, sig: &str, args: Vec<Val>) -> io::Result<Message> {
        self.bus.call(Message::call(DEST, &self.session.path, SESSION, member).args(sig, args))
    }

    pub fn fd(&self) -> RawFd {
        self.bus.fd()
    }

    /// (fd, etkin mi). Etkin değilse aygıt `Resume` gelene dek kullanılamaz.
    pub fn take_device(&mut self, major: u32, minor: u32) -> io::Result<(OwnedFd, bool)> {
        let mut r = self.session_call("TakeDevice", "uu", vec![Val::U32(major), Val::U32(minor)])?;
        let inactive = r.body.get(1).and_then(Val::bool).unwrap_or(false);
        Ok((r.take_fd(0).ok_or_else(|| err("TakeDevice fd döndürmedi"))?, !inactive))
    }

    pub fn release_device(&mut self, major: u32, minor: u32) {
        // Aygıt "gone" ise logind zaten bırakmıştır; hata önemsizdir.
        let _ = self.session_call("ReleaseDevice", "uu", vec![Val::U32(major), Val::U32(minor)]);
    }

    pub fn pause_complete(&mut self, major: u32, minor: u32) -> io::Result<()> {
        let m = Message::call(DEST, &self.session.path, SESSION, "PauseDeviceComplete");
        self.bus.send_no_reply(m.args("uu", vec![Val::U32(major), Val::U32(minor)]))
    }

    pub fn switch_to(&mut self, vt: u32) -> io::Result<()> {
        let seat = self.session.seat.clone();
        self.bus.send_no_reply(Message::call(DEST, &seat, SEAT, "SwitchTo").args("u", vec![Val::U32(vt)]))
    }

    pub fn read(&mut self) -> io::Result<()> {
        self.bus.read()
    }

    /// Eşzamanlı çağrılar sırasında biriken sinyal var mı (fd okunabilir olmayabilir).
    pub fn has_events(&self) -> bool {
        self.bus.has_signals()
    }

    pub fn next_event(&mut self) -> Option<LogindEvent> {
        while let Some(m) = self.bus.next_signal() {
            if let Some(e) = translate(m, &self.session) {
                return Some(e);
            }
        }
        None
    }
}

fn translate(mut m: Message, session: &SessionInfo) -> Option<LogindEvent> {
    let num = |m: &Message, i: usize| m.body.get(i).and_then(Val::u32);
    match (m.iface.as_str(), m.member.as_str()) {
        (SESSION, "PauseDevice") if m.path == session.path => Some(LogindEvent::Pause {
            major: num(&m, 0)?,
            minor: num(&m, 1)?,
            kind: m.body.get(2)?.str()?.to_string(),
        }),
        (SESSION, "ResumeDevice") if m.path == session.path => {
            let (major, minor) = (num(&m, 0)?, num(&m, 1)?);
            Some(LogindEvent::Resume { major, minor, fd: m.take_fd(2) })
        }
        (MANAGER, "SessionRemoved") if m.body.get(1)?.str()? == session.path => Some(LogindEvent::Removed),
        _ => None,
    }
}

impl Drop for Logind {
    fn drop(&mut self) {
        if self.controlled {
            // Kalan aygıtları da bırakır, VT'yi metin kipine döndürür.
            let _ = self.session_call("ReleaseControl", "", vec![]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Canlı logind'e yalnızca okuma sorguları; veri yolu yoksa atlanır.
    #[test]
    fn finds_session_read_only() {
        let Ok(mut bus) = Bus::system() else {
            return eprintln!("sistem veri yolu yok, atlandı");
        };
        match find_session(&mut bus) {
            Ok(s) => {
                println!("{s:?}");
                assert!(s.path.starts_with("/org/freedesktop/login1/session/") && !s.id.is_empty());
            }
            Err(e) => eprintln!("oturum yok, atlandı: {e}"),
        }
    }

    #[test]
    fn translates_signals() {
        let s = SessionInfo { path: "/s".into(), id: "1".into(), seat: "/seat".into(), active: true };
        let sig = |member: &str, sg: &str, body| {
            let mut m = Message::call("", "/s", SESSION, member).args(sg, body);
            m.kind = crate::dbus::SIGNAL;
            m
        };
        let m = sig("PauseDevice", "uus", vec![Val::U32(226), Val::U32(1), Val::Str("pause".into())]);
        assert!(matches!(translate(m, &s), Some(LogindEvent::Pause { major: 226, minor: 1, kind }) if kind == "pause"));
        let mut m = sig("ResumeDevice", "uuh", vec![Val::U32(13), Val::U32(64), Val::Fd(0)]);
        m.fds = vec![Some(jw_sys::memfd("x", b"", false).unwrap())];
        assert!(matches!(translate(m, &s), Some(LogindEvent::Resume { major: 13, minor: 64, fd: Some(_) })));
        assert!(translate(sig("PauseDevice", "", vec![]), &s).is_none());
        let mut m = sig("PauseDevice", "", vec![]);
        m.path = "/baska".into();
        assert!(translate(m, &s).is_none());
    }
}

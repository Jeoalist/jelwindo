//! Aygıt takma/çıkarma bildirimleri.
//!
//! Çekirdeğin (grup 1) değil udev'in (grup 2) yayını dinlenir: logind, udev aygıtı işlemeden
//! TakeDevice'ı reddedebilir. Bu gruplara yalnızca root yazabilir; yine de içerik yalnızca
//! "yeniden tara" işareti olarak kullanılır.

use crate::ffi;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, RawFd};

pub struct Uevents {
    sock: File,
}

#[derive(Default, Debug, PartialEq, Clone, Copy)]
pub struct Changes {
    pub input: bool,
    pub drm: bool,
}

impl Uevents {
    pub fn new() -> io::Result<Uevents> {
        Ok(Uevents { sock: ffi::uevent_socket(2)?.into() })
    }

    pub fn fd(&self) -> RawFd {
        self.sock.as_raw_fd()
    }

    pub fn read(&mut self) -> Changes {
        let mut c = Changes::default();
        let mut buf = [0u8; 8192];
        loop {
            match self.sock.read(&mut buf) {
                Ok(0) => return c,
                Ok(n) => parse(&buf[..n], &mut c),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return c,
                // ENOBUFS: olay kaçırdık, her şeyi tara.
                Err(_) => return Changes { input: true, drm: true },
            }
        }
    }
}

fn parse(msg: &[u8], c: &mut Changes) {
    // udev biçimi: "libudev\0", magic, başlık boyu, özellik konumu ve boyu (yerel bayt sırası).
    let props = if msg.starts_with(b"libudev\0") {
        let word = |o: usize| Some(u32::from_ne_bytes(msg.get(o..o + 4)?.try_into().ok()?) as usize);
        let (Some(off), Some(len)) = (word(16), word(20)) else { return };
        match msg.get(off..off.saturating_add(len)) {
            Some(p) => p,
            None => return,
        }
    } else {
        msg
    };
    let (mut subsystem, mut action) = (&b""[..], &b""[..]);
    for kv in props.split(|&b| b == 0) {
        if let Some(v) = kv.strip_prefix(b"SUBSYSTEM=") {
            subsystem = v;
        } else if let Some(v) = kv.strip_prefix(b"ACTION=") {
            action = v;
        }
    }
    match subsystem {
        b"input" if action != b"change" => c.input = true,
        b"drm" => c.drm = true,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_both_formats() {
        let props = b"ACTION=add\0SUBSYSTEM=input\0DEVNAME=input/event9\0";
        let mut c = Changes::default();
        parse(props, &mut c);
        assert_eq!(c, Changes { input: true, drm: false });
        let mut m = b"libudev\0\xfe\xed\xca\xfe".to_vec();
        for v in [40u32, 40, 34, 0, 0, 0, 0] {
            m.extend(v.to_ne_bytes());
        }
        assert_eq!(m.len(), 40);
        m.extend(b"ACTION=change\0SUBSYSTEM=drm\0HOTPLUG=1\0");
        let mut c = Changes::default();
        parse(&m, &mut c);
        assert_eq!(c, Changes { input: false, drm: true });
        for n in 0..m.len() {
            parse(&m[..n], &mut c);
        }
    }

    #[test]
    fn socket_opens_unprivileged() {
        let mut u = Uevents::new().unwrap();
        u.read();
    }
}

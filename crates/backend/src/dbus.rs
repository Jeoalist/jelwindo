//! logind için yeten küçük D-Bus istemcisi: EXTERNAL kimlik doğrulama, fd aktarımı, eşzamanlı çağrı.
//!
//! Yalnızca little-endian mesajlar desteklenir (aynı makinedeki veri yolu).

use crate::err;
use jw_sys::{Epoll, recv_fds, send_fds};
use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;

const MAX_MESSAGE: usize = 16 << 20;
const TIMEOUT_NS: u64 = 10_000_000_000;

pub const CALL: u8 = 1;
pub const REPLY: u8 = 2;
pub const ERROR: u8 = 3;
pub const SIGNAL: u8 = 4;
const NO_REPLY_EXPECTED: u8 = 1;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Byte(u8),
    Bool(bool),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    Path(String),
    Sig(String),
    /// Mesajdaki fd dizisinin sırası.
    Fd(u32),
    Array(Vec<Val>),
    /// Yapı ya da sözlük girdisi.
    Struct(Vec<Val>),
    Variant(Box<Val>),
}

impl Val {
    pub fn str(&self) -> Option<&str> {
        match self {
            Val::Str(s) | Val::Path(s) | Val::Sig(s) => Some(s),
            Val::Variant(v) => v.str(),
            _ => None,
        }
    }
    pub fn u32(&self) -> Option<u32> {
        match self {
            Val::U32(v) => Some(*v),
            Val::Variant(v) => v.u32(),
            _ => None,
        }
    }
    pub fn bool(&self) -> Option<bool> {
        match self {
            Val::Bool(v) => Some(*v),
            Val::Variant(v) => v.bool(),
            _ => None,
        }
    }
    pub fn items(&self) -> &[Val] {
        match self {
            Val::Array(v) | Val::Struct(v) => v,
            Val::Variant(v) => v.items(),
            _ => &[],
        }
    }
}

#[derive(Debug, Default)]
pub struct Message {
    pub kind: u8,
    pub flags: u8,
    pub serial: u32,
    pub reply_serial: u32,
    pub path: String,
    pub iface: String,
    pub member: String,
    pub error: String,
    pub dest: String,
    pub sender: String,
    pub sig: String,
    pub body: Vec<Val>,
    pub fds: Vec<Option<OwnedFd>>,
}

impl Message {
    pub fn call(dest: &str, path: &str, iface: &str, member: &str) -> Message {
        Message {
            kind: CALL,
            dest: dest.into(),
            path: path.into(),
            iface: iface.into(),
            member: member.into(),
            ..Default::default()
        }
    }
    pub fn args(mut self, sig: &str, body: Vec<Val>) -> Message {
        self.sig = sig.into();
        self.body = body;
        self
    }
    /// Gövdedeki `i`. argümanın gösterdiği fd'yi al.
    pub fn take_fd(&mut self, i: usize) -> Option<OwnedFd> {
        match self.body.get(i) {
            Some(Val::Fd(n)) => self.fds.get_mut(*n as usize)?.take(),
            _ => None,
        }
    }
}

// ---- kodlama ----

fn align(out: &mut Vec<u8>, n: usize) {
    out.resize(out.len().next_multiple_of(n), 0);
}

fn alignment(c: u8) -> usize {
    match c {
        b'n' | b'q' => 2,
        b'b' | b'i' | b'u' | b'h' | b's' | b'o' | b'a' => 4,
        b'x' | b't' | b'd' | b'(' | b'{' => 8,
        _ => 1,
    }
}

/// `sig`'in başındaki tek tam türün boyu.
fn type_len(sig: &[u8], depth: usize) -> Option<usize> {
    if depth > 32 {
        return None;
    }
    match *sig.first()? {
        b'a' => Some(1 + type_len(&sig[1..], depth + 1)?),
        open @ (b'(' | b'{') => {
            let close = if open == b'(' { b')' } else { b'}' };
            let mut i = 1;
            while *sig.get(i)? != close {
                i += type_len(&sig[i..], depth + 1)?;
            }
            (i > 1).then_some(i + 1)
        }
        b'y' | b'b' | b'n' | b'q' | b'i' | b'u' | b'x' | b't' | b'd' | b's' | b'o' | b'g' | b'h' | b'v' => Some(1),
        _ => None,
    }
}

fn val_sig(v: &Val) -> String {
    match v {
        Val::Byte(_) => "y".into(),
        Val::Bool(_) => "b".into(),
        Val::I16(_) => "n".into(),
        Val::U16(_) => "q".into(),
        Val::I32(_) => "i".into(),
        Val::U32(_) => "u".into(),
        Val::I64(_) => "x".into(),
        Val::U64(_) => "t".into(),
        Val::F64(_) => "d".into(),
        Val::Str(_) => "s".into(),
        Val::Path(_) => "o".into(),
        Val::Sig(_) => "g".into(),
        Val::Fd(_) => "h".into(),
        Val::Variant(_) => "v".into(),
        Val::Array(a) => format!("a{}", a.first().map_or("s".into(), val_sig)),
        Val::Struct(s) => format!("({})", s.iter().map(val_sig).collect::<String>()),
    }
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    align(out, 4);
    out.extend((s.len() as u32).to_le_bytes());
    out.extend(s.as_bytes());
    out.push(0);
}

fn put(out: &mut Vec<u8>, sig: &[u8], v: &Val) -> io::Result<()> {
    let bad = || err(format!("D-Bus imzası uyuşmuyor: {} / {v:?}", String::from_utf8_lossy(sig)));
    align(out, alignment(*sig.first().ok_or_else(bad)?));
    match (sig[0], v) {
        (b'y', Val::Byte(x)) => out.push(*x),
        (b'b', Val::Bool(x)) => out.extend((*x as u32).to_le_bytes()),
        (b'n', Val::I16(x)) => out.extend(x.to_le_bytes()),
        (b'q', Val::U16(x)) => out.extend(x.to_le_bytes()),
        (b'i', Val::I32(x)) => out.extend(x.to_le_bytes()),
        (b'u', Val::U32(x)) | (b'h', Val::Fd(x)) => out.extend(x.to_le_bytes()),
        (b'x', Val::I64(x)) => out.extend(x.to_le_bytes()),
        (b't', Val::U64(x)) => out.extend(x.to_le_bytes()),
        (b'd', Val::F64(x)) => out.extend(x.to_le_bytes()),
        (b's', Val::Str(s)) | (b'o', Val::Path(s)) => put_str(out, s),
        (b'g', Val::Sig(s)) => {
            out.push(s.len() as u8);
            out.extend(s.as_bytes());
            out.push(0);
        }
        (b'v', Val::Variant(inner)) => {
            let s = val_sig(inner);
            put(out, b"g", &Val::Sig(s.clone()))?;
            put(out, s.as_bytes(), inner)?;
        }
        (b'a', Val::Array(items)) => {
            let at = out.len();
            out.extend([0; 4]);
            align(out, alignment(*sig.get(1).ok_or_else(bad)?));
            let start = out.len(); // hizalama dolgusu boya katılmaz
            for i in items {
                put(out, &sig[1..], i)?;
            }
            let len = (out.len() - start) as u32;
            out[at..at + 4].copy_from_slice(&len.to_le_bytes());
        }
        (b'(' | b'{', Val::Struct(items)) => put_all(out, &sig[1..sig.len() - 1], items)?,
        _ => return Err(bad()),
    }
    Ok(())
}

fn put_all(out: &mut Vec<u8>, mut sig: &[u8], vals: &[Val]) -> io::Result<()> {
    for v in vals {
        let n = type_len(sig, 0).ok_or_else(|| err("D-Bus imzası kısa"))?;
        put(out, &sig[..n], v)?;
        sig = &sig[n..];
    }
    if sig.is_empty() { Ok(()) } else { Err(err("eksik D-Bus argümanı")) }
}

pub fn encode(m: &Message) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    put_all(&mut body, m.sig.as_bytes(), &m.body)?;
    let mut fields = Vec::new();
    let mut field = |code: u8, v: Val| fields.push(Val::Struct(vec![Val::Byte(code), Val::Variant(Box::new(v))]));
    let s = |s: &String| Val::Str(s.clone());
    if !m.path.is_empty() {
        field(1, Val::Path(m.path.clone()));
    }
    for (code, v) in [(2, &m.iface), (3, &m.member), (4, &m.error), (6, &m.dest), (7, &m.sender)] {
        if !v.is_empty() {
            field(code, s(v));
        }
    }
    if m.reply_serial != 0 {
        field(5, Val::U32(m.reply_serial));
    }
    if !m.sig.is_empty() {
        field(8, Val::Sig(m.sig.clone()));
    }
    if !m.fds.is_empty() {
        field(9, Val::U32(m.fds.len() as u32));
    }
    let mut out = vec![b'l', m.kind, m.flags, 1];
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(m.serial.to_le_bytes());
    put(&mut out, b"a(yv)", &Val::Array(fields))?;
    align(&mut out, 8);
    out.extend(body);
    Ok(out)
}

// ---- çözme ----

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.buf.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        Some(s)
    }
    fn align(&mut self, n: usize) -> Option<()> {
        self.pos = self.pos.next_multiple_of(n);
        (self.pos <= self.buf.len()).then_some(())
    }
    fn num<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.num()?))
    }
    fn text(&mut self, n: usize) -> Option<String> {
        let s = std::str::from_utf8(self.bytes(n)?).ok()?.to_string();
        (self.num::<1>()? == [0]).then_some(s)
    }
    fn val(&mut self, sig: &[u8], depth: usize) -> Option<Val> {
        if depth > 64 {
            return None;
        }
        self.align(alignment(*sig.first()?))?;
        Some(match sig[0] {
            b'y' => Val::Byte(self.num::<1>()?[0]),
            b'b' => Val::Bool(self.u32()? != 0),
            b'n' => Val::I16(i16::from_le_bytes(self.num()?)),
            b'q' => Val::U16(u16::from_le_bytes(self.num()?)),
            b'i' => Val::I32(i32::from_le_bytes(self.num()?)),
            b'u' => Val::U32(self.u32()?),
            b'h' => Val::Fd(self.u32()?),
            b'x' => Val::I64(i64::from_le_bytes(self.num()?)),
            b't' => Val::U64(u64::from_le_bytes(self.num()?)),
            b'd' => Val::F64(f64::from_le_bytes(self.num()?)),
            b's' | b'o' => {
                let n = self.u32()? as usize;
                let s = self.text(n)?;
                if sig[0] == b's' { Val::Str(s) } else { Val::Path(s) }
            }
            b'g' => {
                let n = self.num::<1>()?[0] as usize;
                Val::Sig(self.text(n)?)
            }
            b'v' => {
                let n = self.num::<1>()?[0] as usize;
                let s = self.text(n)?;
                if type_len(s.as_bytes(), 0)? != s.len() {
                    return None;
                }
                Val::Variant(Box::new(self.val(s.as_bytes(), depth + 1)?))
            }
            b'a' => {
                let n = self.u32()? as usize;
                self.align(alignment(*sig.get(1)?))?;
                let end = self.pos.checked_add(n).filter(|&e| e <= self.buf.len())?;
                let mut items = Vec::new();
                while self.pos < end {
                    items.push(self.val(&sig[1..], depth + 1)?);
                }
                if self.pos != end {
                    return None;
                }
                Val::Array(items)
            }
            b'(' | b'{' => Val::Struct(self.all(&sig[1..sig.len() - 1], depth + 1)?),
            _ => return None,
        })
    }
    fn all(&mut self, mut sig: &[u8], depth: usize) -> Option<Vec<Val>> {
        let mut v = Vec::new();
        while !sig.is_empty() {
            let n = type_len(sig, 0)?;
            v.push(self.val(&sig[..n], depth)?);
            sig = &sig[n..];
        }
        Some(v)
    }
}

/// `buf`'ın başındaki mesajın toplam boyu; başlık henüz tam değilse `None`.
fn message_len(buf: &[u8]) -> io::Result<Option<usize>> {
    let Some(h) = buf.first_chunk::<16>() else { return Ok(None) };
    if h[0] != b'l' || h[3] != 1 {
        return Err(err("desteklenmeyen D-Bus mesajı"));
    }
    let word = |i: usize| u32::from_le_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]) as usize;
    let (body, fields) = (word(4), word(12));
    if body > MAX_MESSAGE || fields > MAX_MESSAGE {
        return Err(err("D-Bus mesajı çok büyük"));
    }
    Ok(Some((16 + fields).next_multiple_of(8) + body))
}

/// Tam bir mesajı çözer. İkinci değer mesajla gelen fd sayısıdır.
pub fn decode(buf: &[u8]) -> Option<(Message, usize)> {
    let len = message_len(buf).ok()??;
    let mut r = Reader { buf: buf.get(..len)?, pos: 8 };
    let mut m = Message { kind: buf[1], flags: buf[2], serial: r.u32()?, ..Default::default() };
    let mut nfds = 0;
    let Val::Array(fields) = r.val(b"a(yv)", 0)? else { return None };
    for f in &fields {
        let [Val::Byte(code), Val::Variant(v)] = f.items() else { return None };
        let s = || v.str().map(str::to_string);
        match code {
            1 => m.path = s()?,
            2 => m.iface = s()?,
            3 => m.member = s()?,
            4 => m.error = s()?,
            5 => m.reply_serial = v.u32()?,
            6 => m.dest = s()?,
            7 => m.sender = s()?,
            8 => m.sig = s()?,
            9 => nfds = v.u32()? as usize,
            _ => {}
        }
    }
    r.align(8)?;
    m.body = r.all(m.sig.as_bytes(), 0)?;
    (r.pos == len).then_some((m, nfds))
}

// ---- bağlantı ----

pub struct Bus {
    sock: UnixStream,
    inbuf: Vec<u8>,
    in_fds: VecDeque<OwnedFd>,
    signals: VecDeque<Message>,
    serial: u32,
    poll: Epoll,
}

impl Bus {
    pub fn system() -> io::Result<Bus> {
        let addr = std::env::var("DBUS_SYSTEM_BUS_ADDRESS").unwrap_or_default();
        let path = addr
            .split(';')
            .find_map(|a| a.strip_prefix("unix:")?.split(',').find_map(|kv| kv.strip_prefix("path=")))
            .unwrap_or("/run/dbus/system_bus_socket");
        Bus::connect(UnixStream::connect(path)?)
    }

    /// Kimlik doğrulama ve Hello.
    pub fn connect(sock: UnixStream) -> io::Result<Bus> {
        let poll = Epoll::new()?;
        poll.add(sock.as_raw_fd(), 0, true, false)?;
        let mut bus = Bus { sock, inbuf: Vec::new(), in_fds: VecDeque::new(), signals: VecDeque::new(), serial: 0, poll };
        let uid = std::fs::metadata("/proc/self")?.uid();
        let hex: String = uid.to_string().bytes().map(|b| format!("{b:02x}")).collect();
        bus.write(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes(), &[])?;
        let l = bus.auth_line()?;
        if !l.starts_with("OK") {
            return Err(err(format!("D-Bus kimlik doğrulaması reddedildi: {l}")));
        }
        bus.write(b"NEGOTIATE_UNIX_FD\r\n", &[])?;
        let l = bus.auth_line()?;
        if !l.starts_with("AGREE_UNIX_FD") {
            return Err(err(format!("D-Bus fd aktarımını desteklemiyor: {l}")));
        }
        bus.write(b"BEGIN\r\n", &[])?;
        let d = "org.freedesktop.DBus";
        bus.call(Message::call(d, "/org/freedesktop/DBus", d, "Hello"))?;
        Ok(bus)
    }

    pub fn fd(&self) -> RawFd {
        self.sock.as_raw_fd()
    }

    fn wait(&mut self, end: u64, write: bool) -> io::Result<()> {
        let now = jw_sys::now_ns();
        if now >= end {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "D-Bus yanıt vermedi"));
        }
        self.poll.modify(self.sock.as_raw_fd(), 0, !write, write)?;
        self.poll.wait(&mut Vec::new(), (end - now).div_ceil(1_000_000) as i32)
    }

    fn write(&mut self, mut data: &[u8], fds: &[RawFd]) -> io::Result<()> {
        let end = jw_sys::now_ns() + TIMEOUT_NS;
        let mut fds = fds;
        while !data.is_empty() {
            match send_fds(self.sock.as_raw_fd(), data, fds) {
                Ok(n) => {
                    data = &data[n..];
                    fds = &[];
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => self.wait(end, true)?,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Soketi boşalt. false = yeni veri yoktu.
    fn fill(&mut self) -> io::Result<bool> {
        let mut got = false;
        let mut buf = [0u8; 16384];
        loop {
            let mut fds = Vec::new();
            match recv_fds(self.sock.as_raw_fd(), &mut buf, &mut fds) {
                // Kapanmadan önce gelen veri önce işlensin; hata bir sonraki çağrıda döner.
                Ok(0) if got => return Ok(true),
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => {
                    self.inbuf.extend(&buf[..n]);
                    self.in_fds.extend(fds);
                    got = true;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(got),
                Err(e) => return Err(e),
            }
        }
    }

    fn auth_line(&mut self) -> io::Result<String> {
        let end = jw_sys::now_ns() + TIMEOUT_NS;
        loop {
            if let Some(i) = self.inbuf.windows(2).position(|w| w == b"\r\n") {
                let line = String::from_utf8_lossy(&self.inbuf[..i]).into_owned();
                self.inbuf.drain(..i + 2);
                return Ok(line);
            }
            if self.inbuf.len() > 4096 {
                return Err(err("D-Bus el sıkışması bozuk"));
            }
            if !self.fill()? {
                self.wait(end, false)?;
            }
        }
    }

    fn pop(&mut self) -> io::Result<Option<Message>> {
        let Some(len) = message_len(&self.inbuf)? else { return Ok(None) };
        if self.inbuf.len() < len {
            return Ok(None);
        }
        let (mut m, nfds) = decode(&self.inbuf[..len]).ok_or_else(|| err("bozuk D-Bus mesajı"))?;
        self.inbuf.drain(..len);
        if nfds > self.in_fds.len() {
            return Err(err("D-Bus mesajının fd'leri eksik"));
        }
        m.fds = self.in_fds.drain(..nfds).map(Some).collect();
        Ok(Some(m))
    }

    pub fn send(&mut self, mut m: Message) -> io::Result<u32> {
        self.serial = self.serial.wrapping_add(1).max(1);
        m.serial = self.serial;
        let fds: Vec<RawFd> = m.fds.iter().flatten().map(|f| f.as_raw_fd()).collect();
        self.write(&encode(&m)?, &fds)?;
        Ok(m.serial)
    }

    pub fn send_no_reply(&mut self, mut m: Message) -> io::Result<()> {
        m.flags |= NO_REPLY_EXPECTED;
        self.send(m).map(drop)
    }

    /// Yanıtı bekler; bu sırada gelen sinyaller `next_signal` için saklanır.
    pub fn call(&mut self, m: Message) -> io::Result<Message> {
        let what = format!("{}.{}", m.iface, m.member);
        let serial = self.send(m)?;
        let end = jw_sys::now_ns() + TIMEOUT_NS;
        loop {
            while let Some(m) = self.pop()? {
                match m.kind {
                    REPLY if m.reply_serial == serial => return Ok(m),
                    ERROR if m.reply_serial == serial => {
                        let text = m.body.first().and_then(Val::str).unwrap_or("");
                        return Err(err(format!("{what}: {} {text}", m.error)));
                    }
                    SIGNAL => self.signals.push_back(m),
                    _ => {}
                }
            }
            if !self.fill()? {
                self.wait(end, false)?;
            }
        }
    }

    /// fd okunabilir olduğunda çağrılır.
    pub fn read(&mut self) -> io::Result<()> {
        self.fill()?;
        while let Some(m) = self.pop()? {
            if m.kind == SIGNAL {
                self.signals.push_back(m);
            }
        }
        Ok(())
    }

    pub fn next_signal(&mut self) -> Option<Message> {
        self.signals.pop_front()
    }

    pub fn has_signals(&self) -> bool {
        !self.signals.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_all_types() {
        use Val::*;
        let body = vec![
            Byte(7),
            Bool(true),
            I16(-3),
            U16(9),
            I32(-1),
            U32(5),
            I64(-9),
            U64(1 << 40),
            F64(1.5),
            Str("çöğ".into()),
            Path("/a/b".into()),
            Sig("a{sv}".into()),
            Array(vec![
                Struct(vec![Str("k".into()), Variant(Box::new(U32(3)))]),
                Struct(vec![Str("uzun".into()), Variant(Box::new(Array(vec![Str("x".into())])))]),
            ]),
            Array(vec![]),
            Struct(vec![Str("s".into()), Path("/".into())]),
        ];
        let mut m = Message::call("a.b", "/x", "i.f", "M").args("ybnqiuxtdsoga{sv}at(so)", body);
        m.serial = 77;
        let b = encode(&m).unwrap();
        assert_eq!(message_len(&b).unwrap(), Some(b.len()));
        let (d, n) = decode(&b).unwrap();
        assert_eq!((d.body, d.serial, n), (m.body, 77, 0));
        assert_eq!((d.path.as_str(), d.iface.as_str(), d.member.as_str(), d.dest.as_str()), ("/x", "i.f", "M", "a.b"));
        // Bozulmuş ve kırpılmış mesajlar panik üretmez.
        for i in 0..b.len() {
            assert!(decode(&b[..i]).is_none());
            for x in [0, 0xff, b[i] ^ 1] {
                let mut c = b.clone();
                c[i] = x;
                let _ = decode(&c);
            }
        }
    }

    /// Belirtimdeki kurala göre elle hesaplanmış baytlar.
    #[test]
    fn known_bytes() {
        let mut m = Message::call("", "/a", "", "B").args("s", vec![Val::Str("hi".into())]);
        m.serial = 1;
        #[rustfmt::skip]
        let want = [
            b'l', 1, 0, 1, 7, 0, 0, 0, 1, 0, 0, 0, 0x27, 0, 0, 0,
            1, 1, b'o', 0, 2, 0, 0, 0, b'/', b'a', 0, 0, 0, 0, 0, 0,
            3, 1, b's', 0, 1, 0, 0, 0, b'B', 0, 0, 0, 0, 0, 0, 0,
        ];
        let b = encode(&m).unwrap();
        assert_eq!(b[..48], want);
        assert_eq!(b[48..56], [8, 1, b'g', 0, 1, b's', 0, 0]);
        assert_eq!(b[56..], [2, 0, 0, 0, b'h', b'i', 0]);
    }

    #[test]
    fn rejects_signature_mismatch() {
        let m = Message::call("", "/a", "", "B").args("u", vec![Val::Str("x".into())]);
        assert!(encode(&m).is_err());
        assert_eq!(type_len(b"a(", 0), None);
        assert_eq!(type_len(&[b'a'; 100], 0), None);
    }

    /// Sahte sunucu: el sıkışma, araya giren sinyal, fd'li yanıt.
    #[test]
    fn handshake_call_and_fd() {
        use std::io::{Read, Write};
        let (a, b) = UnixStream::pair().unwrap();
        let t = std::thread::spawn(move || {
            let mut b = b;
            let line = |b: &mut UnixStream| {
                let mut s = Vec::new();
                let mut c = [0u8];
                while !s.ends_with(b"\r\n") {
                    b.read_exact(&mut c).unwrap();
                    s.push(c[0]);
                }
                String::from_utf8(s).unwrap()
            };
            assert!(line(&mut b).starts_with("\0AUTH EXTERNAL "));
            b.write_all(b"OK 1234\r\n").unwrap();
            assert_eq!(line(&mut b), "NEGOTIATE_UNIX_FD\r\n");
            b.write_all(b"AGREE_UNIX_FD\r\n").unwrap();
            assert_eq!(line(&mut b), "BEGIN\r\n");
            let next = |b: &mut UnixStream| {
                let mut buf = vec![0u8; 16];
                b.read_exact(&mut buf).unwrap();
                let len = message_len(&buf).unwrap().unwrap();
                buf.resize(len, 0);
                b.read_exact(&mut buf[16..]).unwrap();
                decode(&buf).unwrap().0
            };
            let hello = next(&mut b);
            assert_eq!(hello.member, "Hello");
            let r = Message { kind: REPLY, serial: 1, reply_serial: hello.serial, ..Default::default() };
            b.write_all(&encode(&r).unwrap()).unwrap();
            let c = next(&mut b);
            let s = Message { kind: SIGNAL, serial: 2, path: "/s".into(), iface: "i".into(), member: "Sig".into(), ..Default::default() };
            b.write_all(&encode(&s).unwrap()).unwrap();
            let fd = jw_sys::memfd("t", b"selam", false).unwrap();
            let raw = fd.as_raw_fd();
            let mut r = Message { kind: REPLY, serial: 3, reply_serial: c.serial, ..Default::default() };
            r = r.args("hb", vec![Val::Fd(0), Val::Bool(false)]);
            r.fds = vec![Some(fd)];
            send_fds(b.as_raw_fd(), &encode(&r).unwrap(), &[raw]).unwrap();
            let c = next(&mut b);
            let mut e = Message { kind: ERROR, serial: 4, reply_serial: c.serial, error: "x.Y".into(), ..Default::default() };
            e = e.args("s", vec![Val::Str("olmadı".into())]);
            b.write_all(&encode(&e).unwrap()).unwrap();
        });
        let mut bus = Bus::connect(a).unwrap();
        let mut r = bus.call(Message::call("d", "/", "i", "Take")).unwrap();
        let mut f = std::fs::File::from(r.take_fd(0).unwrap());
        let mut s = String::new();
        f.read_to_string(&mut s).unwrap();
        assert_eq!(s, "selam");
        assert_eq!(r.body[1].bool(), Some(false));
        assert_eq!(bus.next_signal().unwrap().member, "Sig");
        let e = bus.call(Message::call("d", "/", "i", "Fail")).unwrap_err();
        assert!(e.to_string().contains("x.Y olmadı"), "{e}");
        t.join().unwrap();
    }
}

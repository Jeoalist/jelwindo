//! Soket üstünde tamponlu, engellemeyen mesaj alışverişi.

use crate::{Arg, ArgKind, Interface, Message, WireError};
use std::collections::VecDeque;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;

/// Tek mesajın en büyük boyu: 16 bitlik alana sığan en büyük 4'ün katı.
pub const MAX_MESSAGE: usize = 0xfffc;

const READ_CHUNK: usize = 16 * 1024;
/// `read`, işlenmemiş veri bu boyu aşınca durur (en az bir tam mesaj kesin vardır).
const IN_SOFT: usize = 128 * 1024;
/// `read` tek çağrıda bu kadar fd birikince durur ki çağıran mesajları işlesin.
const FDS_SOFT: usize = 64;
/// Hiçbir mesajın sahiplenmediği fd'ler bu sayıyı aşarsa bağlantı hatalıdır.
const IN_FDS_MAX: usize = 256;
/// libwayland tek recvmsg'de en çok 28 fd alır (MAX_FDS_OUT); fazlası kırpılırdı.
const FDS_PER_SEND: usize = 28;
/// Gönderilmeyi bekleyen fd sınırı; karşı taraf okumuyorsa fd'lerimizi tüketemesin.
const OUT_FDS_MAX: usize = 256;

#[derive(Debug)]
pub struct Conn {
    sock: UnixStream,
    /// Geçerli veri `inbuf[in_start..in_end]`.
    inbuf: Vec<u8>,
    in_start: usize,
    in_end: usize,
    in_fds: VecDeque<OwnedFd>,
    eof: bool,
    out: Vec<u8>,
    out_start: usize,
    /// (mesajın `out` içindeki başlangıcı, fd)
    out_fds: VecDeque<(usize, OwnedFd)>,
    /// `send` hata döndüremediği için burada saklanır, `flush` bildirir.
    broken: Option<io::ErrorKind>,
}

impl Conn {
    /// Soketi engellemeyen kipe alır.
    pub fn new(sock: UnixStream) -> io::Result<Conn> {
        sock.set_nonblocking(true)?;
        Ok(Conn {
            sock,
            inbuf: Vec::new(),
            in_start: 0,
            in_end: 0,
            in_fds: VecDeque::new(),
            eof: false,
            out: Vec::new(),
            out_start: 0,
            out_fds: VecDeque::new(),
            broken: None,
        })
    }

    pub fn socket(&self) -> &UnixStream {
        &self.sock
    }

    /// Soketteki veriyi tampona alır; `false` = karşı taraf kapattı.
    ///
    /// Kapanmadan önce veri geldiyse önce `true` döner, `false` sonraki çağrıya kalır. Tek çağrıda
    /// okunan miktar sınırlıdır; seviye tetiklemeli epoll kalan için yeniden uyandırır. Her
    /// `read`'den sonra tam mesajların hepsi `take` ile alınmalıdır.
    pub fn read(&mut self) -> io::Result<bool> {
        if self.eof {
            return Ok(false);
        }
        if self.in_start > 0 {
            self.inbuf.copy_within(self.in_start..self.in_end, 0);
            self.in_end -= self.in_start;
            self.in_start = 0;
        }
        let mut got = false;
        while self.in_end < IN_SOFT && !(got && self.in_fds.len() >= FDS_SOFT) {
            if self.inbuf.len() < self.in_end + READ_CHUNK {
                self.inbuf.resize(self.in_end + READ_CHUNK, 0);
            }
            let mut fds = Vec::new();
            let n = match jw_sys::recv_fds(self.sock.as_raw_fd(), &mut self.inbuf[self.in_end..], &mut fds) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(true),
                // Karşı taraf okumadığı veri varken kapattıysa ECONNRESET gelir; bu da kapanıştır.
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => 0,
                Err(e) => return Err(e),
            };
            if n == 0 {
                self.eof = true;
                return Ok(got);
            }
            got = true;
            self.in_end += n;
            self.in_fds.extend(fds);
            if self.in_fds.len() > IN_FDS_MAX {
                self.in_fds.clear();
                return Err(io::Error::new(io::ErrorKind::InvalidData, "sahipsiz fd sayısı sınırı aştı"));
            }
        }
        Ok(true)
    }

    fn header(&self) -> Result<Option<(u32, u16, usize)>, WireError> {
        let buf = &self.inbuf[self.in_start..self.in_end];
        let Some(h) = buf.first_chunk::<8>() else { return Ok(None) };
        let object = u32::from_ne_bytes([h[0], h[1], h[2], h[3]]);
        let word = u32::from_ne_bytes([h[4], h[5], h[6], h[7]]);
        let (size, opcode) = ((word >> 16) as u16, word as u16);
        if size < 8 || size % 4 != 0 {
            return Err(WireError::BadSize(size));
        }
        Ok((buf.len() >= size as usize).then_some((object, opcode, size as usize)))
    }

    /// Sıradaki mesajın (nesne, opcode) başlığı; mesajın tamamı gelmediyse `None`.
    pub fn next_header(&self) -> Result<Option<(u32, u16)>, WireError> {
        Ok(self.header()?.map(|(object, opcode, _)| (object, opcode)))
    }

    /// Sıradaki mesajı `msg` imzasına göre çözer ve tüketir. Dönen argümanlar imzayla birebir
    /// eşleşir (sayı, tür, null olabilirlik). Hatadan sonra bağlantı kapatılmalıdır.
    pub fn take(&mut self, msg: &Message) -> Result<Vec<Arg>, WireError> {
        let (_, _, size) = self.header()?.ok_or(WireError::Incomplete)?;
        let body = &self.inbuf[self.in_start + 8..self.in_start + size];
        let args = decode(body, msg, &mut self.in_fds)?;
        self.in_start += size;
        Ok(args)
    }

    /// Mesajı tamponlar; `flush` gönderir. fd'ler çoğaltılır, `args` çağıranda kalır.
    ///
    /// İmza uyuşmazlığı debug derlemede panikler, release'de mesaj yok sayılır. `MAX_MESSAGE`'ı aşan
    /// mesaj her zaman yok sayılır (içerik istemciden gelmiş olabilir, panik olmaz).
    pub fn send(&mut self, object: u32, opcode: u16, msg: &Message, args: &[Arg]) {
        if self.broken.is_some() {
            return;
        }
        let start = self.out.len();
        self.out.extend_from_slice(&object.to_ne_bytes());
        self.out.extend_from_slice(&[0; 4]);
        let mut fds = Vec::new();
        let ok = encode(&mut self.out, msg, args, &mut fds);
        let size = self.out.len() - start;
        if !ok || size > MAX_MESSAGE {
            self.out.truncate(start);
            debug_assert!(ok, "{} imzası uyuşmuyor: {:?} / {args:?}", msg.name, msg.args);
            // eprintln! stderr kapalıyken panikler.
            let _ = writeln!(io::stderr(), "jw-wire: {} gönderilmedi ({size} bayt)", msg.name);
            return;
        }
        let word = (size as u32) << 16 | opcode as u32;
        self.out[start + 4..start + 8].copy_from_slice(&word.to_ne_bytes());
        for fd in fds {
            match fd.try_clone() {
                Ok(fd) => self.out_fds.push_back((start, fd)),
                Err(e) => return self.fail(e.kind()),
            }
        }
        if self.out_fds.len() > OUT_FDS_MAX {
            match self.flush() {
                Ok(_) if self.out_fds.len() <= OUT_FDS_MAX => {}
                Ok(_) => self.fail(io::ErrorKind::QuotaExceeded),
                Err(e) => self.fail(e.kind()),
            }
        }
    }

    fn fail(&mut self, kind: io::ErrorKind) {
        self.broken = Some(kind);
        self.out.clear();
        self.out_start = 0;
        self.out_fds.clear();
    }

    /// `iface.events[opcode]` ile `send`.
    pub fn send_event(&mut self, object: u32, iface: &Interface, opcode: u16, args: &[Arg]) {
        self.send(object, opcode, &iface.events[opcode as usize], args);
    }

    /// `iface.requests[opcode]` ile `send`.
    pub fn send_request(&mut self, object: u32, iface: &Interface, opcode: u16, args: &[Arg]) {
        self.send(object, opcode, &iface.requests[opcode as usize], args);
    }

    /// Tamponu gönderir. `true` = hepsi gitti, `false` = soket dolu (EPOLLOUT iste).
    /// `Err` kalıcıdır: bağlantı koptu ya da önceki bir `send` başarısız oldu.
    pub fn flush(&mut self) -> io::Result<bool> {
        if let Some(kind) = self.broken {
            return Err(kind.into());
        }
        while self.out_start < self.out.len() {
            let count = self.out_fds.len().min(FDS_PER_SEND);
            // fd, mesajının son baytından geç kalmamalı: gönderilemeyen ilk fd'nin mesajından önce dur.
            // Aynı mesajda 28'den çok fd varsa birer bayt ilerlenir.
            let end = match self.out_fds.get(count) {
                Some((start, _)) => (*start).max(self.out_start + 1),
                None => self.out.len(),
            };
            let raw: Vec<RawFd> = self.out_fds.iter().take(count).map(|(_, fd)| fd.as_raw_fd()).collect();
            match jw_sys::send_fds(self.sock.as_raw_fd(), &self.out[self.out_start..end], &raw) {
                Ok(n) => {
                    self.out_start += n;
                    self.out_fds.drain(..count);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    self.compact();
                    return Ok(false);
                }
                Err(e) => {
                    self.fail(e.kind());
                    return Err(e);
                }
            }
        }
        self.out.clear();
        self.out_start = 0;
        self.out.shrink_to(64 * 1024);
        Ok(true)
    }

    /// Gönderilmiş baş kısmı atar; amortize O(1) olsun diye yalnızca yarıyı geçince.
    fn compact(&mut self) {
        if self.out_start * 2 >= self.out.len() {
            self.out.drain(..self.out_start);
            for (start, _) in &mut self.out_fds {
                // Kısmen gönderilmiş mesajın başlangıcı tampondan önce kalabilir.
                *start = start.saturating_sub(self.out_start);
            }
            self.out_start = 0;
        }
    }

    /// Henüz gönderilmemiş bayt sayısı.
    pub fn pending_out(&self) -> usize {
        self.out.len() - self.out_start
    }
}

impl AsRawFd for Conn {
    fn as_raw_fd(&self) -> RawFd {
        self.sock.as_raw_fd()
    }
}

// ---- çözme ----

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn u32(&mut self) -> Result<u32, WireError> {
        let (head, rest) = self.0.split_first_chunk::<4>().ok_or(WireError::Truncated)?;
        self.0 = rest;
        Ok(u32::from_ne_bytes(*head))
    }

    /// 4 bayta dolgulu blok; dolgu içeriği denetlenmez (libwayland sıfırlamayabilir).
    fn block(&mut self, len: u32) -> Result<&'a [u8], WireError> {
        let len = len as usize;
        let padded = len.next_multiple_of(4);
        if padded > self.0.len() {
            return Err(WireError::Truncated);
        }
        let (head, rest) = self.0.split_at(padded);
        self.0 = rest;
        Ok(&head[..len])
    }

    fn string(&mut self) -> Result<Option<String>, WireError> {
        let len = self.u32()?;
        if len == 0 {
            return Ok(None);
        }
        match self.block(len)? {
            [s @ .., 0] if !s.contains(&0) => Ok(Some(String::from_utf8_lossy(s).into_owned())),
            _ => Err(WireError::BadString),
        }
    }

    fn id(&mut self) -> Result<u32, WireError> {
        match self.u32()? {
            0 => Err(WireError::UnexpectedNull),
            id => Ok(id),
        }
    }
}

fn decode(body: &[u8], msg: &Message, fds: &mut VecDeque<OwnedFd>) -> Result<Vec<Arg>, WireError> {
    let mut r = Reader(body);
    let mut args = Vec::with_capacity(msg.args.len());
    for kind in msg.args {
        args.push(match *kind {
            ArgKind::Int => Arg::Int(r.u32()? as i32),
            ArgKind::Uint => Arg::Uint(r.u32()?),
            ArgKind::Fixed => Arg::Fixed(r.u32()? as i32),
            ArgKind::Str { nullable } => match r.string()? {
                None if !nullable => return Err(WireError::UnexpectedNull),
                s => Arg::Str(s),
            },
            ArgKind::Object { nullable: true, .. } => Arg::Object(r.u32()?),
            ArgKind::Object { nullable: false, .. } => Arg::Object(r.id()?),
            ArgKind::NewId { iface: Some(_) } => Arg::NewId(r.id()?),
            ArgKind::NewId { iface: None } => Arg::NewIdDyn {
                name: r.string()?.ok_or(WireError::UnexpectedNull)?,
                version: r.u32()?,
                id: r.id()?,
            },
            ArgKind::Array => {
                let len = r.u32()?;
                Arg::Array(r.block(len)?.to_vec())
            }
            ArgKind::Fd => Arg::Fd(fds.pop_front().ok_or(WireError::MissingFd)?),
        });
    }
    if r.0.is_empty() { Ok(args) } else { Err(WireError::TrailingData) }
}

// ---- kodlama ----

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_ne_bytes());
}

fn put_block(out: &mut Vec<u8>, len: usize, data: &[u8]) {
    put_u32(out, len as u32);
    let start = out.len();
    out.extend_from_slice(data);
    out.resize(start + len.next_multiple_of(4), 0);
}

/// Telde string içinde NUL olamaz; varsa oradan kesilir.
fn put_str(out: &mut Vec<u8>, s: &str) {
    let s = s.split('\0').next().unwrap_or("").as_bytes();
    put_block(out, s.len() + 1, s);
}

/// `false` = argümanlar imzaya uymuyor; `out` yarım kalmış olabilir.
fn encode<'a>(out: &mut Vec<u8>, msg: &Message, args: &'a [Arg], fds: &mut Vec<&'a OwnedFd>) -> bool {
    if msg.args.len() != args.len() {
        return false;
    }
    for pair in msg.args.iter().zip(args) {
        match pair {
            (ArgKind::Int, Arg::Int(v)) | (ArgKind::Fixed, Arg::Fixed(v)) => put_u32(out, *v as u32),
            (ArgKind::Uint, Arg::Uint(v)) => put_u32(out, *v),
            (ArgKind::Str { .. }, Arg::Str(Some(s))) => put_str(out, s),
            (ArgKind::Str { nullable: true }, Arg::Str(None)) => put_u32(out, 0),
            (ArgKind::Object { nullable, .. }, Arg::Object(id)) if *nullable || *id != 0 => put_u32(out, *id),
            (ArgKind::NewId { iface: Some(_) }, Arg::NewId(id)) if *id != 0 => put_u32(out, *id),
            (ArgKind::NewId { iface: None }, Arg::NewIdDyn { name, version, id }) if *id != 0 => {
                put_str(out, name);
                put_u32(out, *version);
                put_u32(out, *id);
            }
            (ArgKind::Array, Arg::Array(a)) => put_block(out, a.len(), a),
            (ArgKind::Fd, Arg::Fd(fd)) => fds.push(fd),
            _ => return false,
        }
    }
    true
}

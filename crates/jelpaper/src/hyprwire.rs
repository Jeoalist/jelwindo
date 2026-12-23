//! `hyprctl hyprpaper ...` uyumluluğu: hyprwire tel biçiminin ve `hyprpaper_core` v2 protokolünün sunucu ucu.
//! Biçim: hyprwire 0.3.1 docs/WIRE.md ve hyprpaper 0.8.5 hw-protocols/hyprpaper_core.xml.

use crate::conf::Fit;
use std::collections::HashMap;

const END: u8 = 0;
const T_UINT: u8 = 0x10;
const T_INT: u8 = 0x11;
const T_SEQ: u8 = 0x13;
const T_STR: u8 = 0x20;
const T_ARRAY: u8 = 0x21;
const T_OBJECT: u8 = 0x22;

const M_SUP: u8 = 1;
const M_BEGIN: u8 = 2;
const M_ACK: u8 = 3;
const M_PROTOCOLS: u8 = 4;
const M_BIND: u8 = 10;
const M_NEW_OBJECT: u8 = 11;
const M_FATAL: u8 = 12;
const M_ROUNDTRIP: u8 = 13;
const M_ROUNDTRIP_DONE: u8 = 14;
const M_GENERIC: u8 = 100;

const PROTOCOL: &str = "hyprpaper_core";
const VERSION: u32 = 2;
/// Tamamlanmamış tek mesaj için sınır.
const MAX_IN: usize = 64 * 1024;
const MAX_OBJECTS: usize = 256;

pub const ERR_PATH: u32 = 0;
pub const ERR_MONITOR: u32 = 1;

#[derive(Debug)]
enum Obj {
    Manager,
    Wallpaper { path: String, monitor: String, fit: Fit, applied: bool },
    Status,
}

#[derive(Debug, PartialEq)]
pub enum Req {
    Apply { obj: u32, path: String, monitor: String, fit: Fit },
    /// Yeni durum nesnesi: etkin duvar kağıtları hemen gönderilmeli.
    Status { obj: u32 },
    /// Yeni yönetici: ekran adları gönderilmeli.
    Manager { obj: u32 },
    /// Gelen sırayla yanıtlanmalı: önceki isteklerin çıktısından sonra.
    Roundtrip { seq: u32 },
}

#[derive(Default)]
pub struct Client {
    buf: Vec<u8>,
    pub out: Vec<u8>,
    ready: bool,
    objects: HashMap<u32, Obj>,
    last_id: u32,
}

enum Val {
    U(u32),
    S(String),
}

/// Eksik veri `Ok(None)`, bozuk veri `Err`.
struct Reader<'a>(&'a [u8], usize);
type R<T> = Result<Option<T>, &'static str>;

macro_rules! need {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => return Ok(None),
        }
    };
}

impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        self.1 += 1;
        self.0.get(self.1 - 1).copied()
    }
    fn u32(&mut self) -> Option<u32> {
        let b = self.0.get(self.1..self.1 + 4)?;
        self.1 += 4;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn varint(&mut self) -> R<usize> {
        let mut v = 0usize;
        for i in 0..4 {
            let b = need!(self.u8());
            v |= ((b & 0x7f) as usize) << (i * 7);
            if b & 0x80 == 0 {
                return if v <= MAX_IN { Ok(Some(v)) } else { Err("dizge çok uzun") };
            }
        }
        Err("bozuk uzunluk")
    }
    /// END'e kadar tüm değerler.
    fn values(&mut self) -> R<Vec<Val>> {
        let mut out = Vec::new();
        loop {
            match need!(self.u8()) {
                END => return Ok(Some(out)),
                T_UINT | T_INT | T_SEQ | T_OBJECT => out.push(Val::U(need!(self.u32()))),
                T_STR => {
                    let n = need!(self.varint()?);
                    let s = need!(self.0.get(self.1..self.1 + n));
                    self.1 += n;
                    out.push(Val::S(String::from_utf8(s.to_vec()).map_err(|_| "UTF-8 değil")?));
                }
                _ => return Err("bilinmeyen değer türü"),
            }
        }
    }
}

fn varint(mut n: usize, out: &mut Vec<u8>) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}
fn uint(kind: u8, v: u32, out: &mut Vec<u8>) {
    out.push(kind);
    out.extend(v.to_le_bytes());
}
fn text(s: &str, out: &mut Vec<u8>) {
    varint(s.len(), out);
    out.extend(s.as_bytes());
}

impl Client {
    /// Gelen baytları işler. `Err`: istemci koparılmalı (ölümcül hata `out`'a yazılmıştır).
    pub fn feed(&mut self, data: &[u8]) -> Result<Vec<Req>, &'static str> {
        self.buf.extend_from_slice(data);
        let buf = std::mem::take(&mut self.buf);
        let (mut at, mut reqs) = (0, Vec::new());
        let r = loop {
            if at == buf.len() {
                break Ok(());
            }
            let mut rd = Reader(&buf[at..], 1);
            match rd.values() {
                Ok(Some(v)) => {
                    if let Err(e) = self.message(buf[at], v, &mut reqs) {
                        break Err(e);
                    }
                    at += rd.1;
                }
                Ok(None) if buf.len() - at <= MAX_IN => break Ok(()),
                Ok(None) => break Err("mesaj çok uzun"),
                Err(e) => break Err(e),
            }
        };
        self.buf = buf[at..].to_vec();
        if let Err(e) = r {
            self.out.push(M_FATAL);
            uint(T_UINT, 0, &mut self.out);
            uint(T_UINT, u32::MAX, &mut self.out);
            self.out.push(T_STR);
            text(e, &mut self.out);
            self.out.push(END);
            return Err(e);
        }
        Ok(reqs)
    }

    fn create(&mut self, obj: Obj, seq: u32) -> Result<u32, &'static str> {
        if self.objects.len() >= MAX_OBJECTS {
            return Err("çok fazla nesne");
        }
        self.last_id += 1;
        self.objects.insert(self.last_id, obj);
        self.out.push(M_NEW_OBJECT);
        uint(T_UINT, self.last_id, &mut self.out);
        uint(T_UINT, seq, &mut self.out);
        self.out.push(END);
        Ok(self.last_id)
    }

    fn message(&mut self, code: u8, v: Vec<Val>, reqs: &mut Vec<Req>) -> Result<(), &'static str> {
        use Val::*;
        match (code, &v[..]) {
            (M_SUP, [S(s)]) if s == "VAX" => {
                self.out.extend([M_BEGIN, T_ARRAY, T_UINT, 1, 1, 0, 0, 0, END]);
            }
            (M_ACK, [U(1)]) => {
                self.ready = true;
                self.out.extend([M_PROTOCOLS, T_ARRAY, T_STR, 1]);
                text(&format!("{PROTOCOL}@{VERSION}"), &mut self.out);
                self.out.push(END);
            }
            _ if !self.ready => return Err("el sıkışma bekleniyor"),
            (M_BIND, [U(seq), S(name), U(ver)]) => {
                if name != PROTOCOL || !(1..=VERSION).contains(ver) {
                    return Err("protokol desteklenmiyor");
                }
                let obj = self.create(Obj::Manager, *seq)?;
                reqs.push(Req::Manager { obj });
            }
            (M_ROUNDTRIP, [U(seq)]) => reqs.push(Req::Roundtrip { seq: *seq }),
            (M_GENERIC, [U(id), U(method), args @ ..]) => return self.call(*id, *method, args, reqs),
            _ => return Err("beklenmeyen mesaj"),
        }
        Ok(())
    }

    fn call(&mut self, id: u32, method: u32, args: &[Val], reqs: &mut Vec<Req>) -> Result<(), &'static str> {
        use Val::*;
        let obj = self.objects.get_mut(&id).ok_or("bilinmeyen nesne")?;
        match (obj, method, args) {
            (Obj::Manager, 0, [U(seq)]) => {
                let new = Obj::Wallpaper { path: String::new(), monitor: String::new(), fit: Fit::Cover, applied: false };
                self.create(new, *seq)?;
            }
            (Obj::Manager, 2, [U(seq)]) => {
                let obj = self.create(Obj::Status, *seq)?;
                reqs.push(Req::Status { obj });
            }
            (Obj::Manager, 1, []) | (Obj::Wallpaper { .. }, 4, []) | (Obj::Status, 0, []) => {
                self.objects.remove(&id);
            }
            (Obj::Wallpaper { applied: true, .. }, ..) => return Err("nesne artık kullanılamaz"),
            (Obj::Wallpaper { path, .. }, 0, [S(s)]) => *path = s.clone(),
            (Obj::Wallpaper { fit, .. }, 1, [U(n)]) => {
                *fit = match n {
                    0 => Fit::Fill,
                    1 => Fit::Cover,
                    2 => Fit::Contain,
                    3 => Fit::Tile,
                    _ => return Err("bilinmeyen sığdırma kipi"),
                }
            }
            (Obj::Wallpaper { monitor, .. }, 2, [S(s)]) => *monitor = s.clone(),
            (Obj::Wallpaper { path, monitor, fit, applied }, 3, []) => {
                *applied = true;
                reqs.push(Req::Apply { obj: id, path: path.clone(), monitor: monitor.clone(), fit: *fit });
            }
            _ => return Err("geçersiz çağrı"),
        }
        Ok(())
    }

    fn event(&mut self, obj: u32, method: u32, strings: &[&str], code: Option<u32>) {
        if !self.objects.contains_key(&obj) {
            return;
        }
        self.out.push(M_GENERIC);
        uint(T_OBJECT, obj, &mut self.out);
        uint(T_UINT, method, &mut self.out);
        for s in strings {
            self.out.push(T_STR);
            text(s, &mut self.out);
        }
        if let Some(c) = code {
            uint(T_UINT, c, &mut self.out);
        }
        self.out.push(END);
    }

    pub fn done(&mut self, obj: u32, result: Result<(), u32>) {
        match result {
            Ok(()) => self.event(obj, 0, &[], None),
            Err(c) => self.event(obj, 1, &[], Some(c)),
        }
    }

    pub fn roundtrip_done(&mut self, seq: u32) {
        self.out.push(M_ROUNDTRIP_DONE);
        uint(T_UINT, seq, &mut self.out);
        self.out.push(END);
    }

    pub fn active(&mut self, obj: u32, monitor: &str, path: &str) {
        self.event(obj, 0, &[monitor, path], None);
    }

    /// Tüm yöneticilere ekran eklendi/çıkarıldı.
    pub fn monitor(&mut self, only: Option<u32>, name: &str, added: bool) {
        let ids: Vec<u32> =
            self.objects.iter().filter(|o| matches!(o.1, Obj::Manager)).map(|o| *o.0).filter(|i| only.is_none_or(|x| x == *i)).collect();
        for id in ids {
            self.event(id, !added as u32, &[name], None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generic(id: u32, method: u32, seq: Option<u32>, s: &[&str]) -> Vec<u8> {
        let mut o = vec![M_GENERIC];
        uint(T_OBJECT, id, &mut o);
        uint(T_UINT, method, &mut o);
        if let Some(q) = seq {
            uint(T_SEQ, q, &mut o);
        }
        for s in s {
            o.push(T_STR);
            text(s, &mut o);
        }
        o.push(END);
        o
    }

    fn session() -> Vec<u8> {
        let mut m = vec![1, 0x20, 3, b'V', b'A', b'X', 0, M_ACK, T_UINT, 1, 0, 0, 0, END, M_BIND];
        uint(T_UINT, 7, &mut m);
        m.push(T_STR);
        text(PROTOCOL, &mut m);
        uint(T_UINT, 2, &mut m);
        m.push(END);
        m.extend(generic(1, 0, Some(8), &[]));
        let long = format!("/{}", "x".repeat(300));
        m.extend(generic(2, 0, None, &[&long]));
        m.extend(generic(2, 2, None, &["eDP-2"]));
        m.extend(generic(2, 3, None, &[]));
        m
    }

    #[test]
    fn apply_flow_in_any_chunking() {
        let all = session();
        for step in [1, 3, 7, all.len()] {
            let mut c = Client::default();
            let mut got = Vec::new();
            for part in all.chunks(step) {
                got.extend(c.feed(part).unwrap());
            }
            let path = format!("/{}", "x".repeat(300));
            let apply = Req::Apply { obj: 2, path, monitor: "eDP-2".into(), fit: Fit::Cover };
            assert_eq!(got, [Req::Manager { obj: 1 }, apply]);
            c.out.clear();
            c.done(2, Err(ERR_MONITOR));
            assert_eq!(c.out, [100, 0x22, 2, 0, 0, 0, 0x10, 1, 0, 0, 0, 0x10, 1, 0, 0, 0, 0]);
            assert!(c.feed(&generic(2, 3, None, &[])).is_err());
        }
    }

    #[test]
    fn garbage_never_panics() {
        let base = session();
        let mut x = 0x1234_5678_9abc_def1u64;
        for _ in 0..20_000 {
            let mut m = base.clone();
            for _ in 0..3 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let i = x as usize % m.len();
                m[i] = (x >> 40) as u8;
            }
            let _ = Client::default().feed(&m);
        }
    }
}

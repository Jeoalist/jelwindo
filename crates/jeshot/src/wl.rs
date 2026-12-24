//! Wayland bağlantısı: kimlikler, global'ler, çıktılar ve ekran yakalama (wlr-screencopy).

use crate::image::{Image, Raw, bytes_per_pixel};
use jw_sys::{Epoll, Mmap};
use jw_wire::{Arg, Conn, Interface, proto as p};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

/// Compositor'ın bir isteğe yanıt vermesi için tanınan süre.
const TIMEOUT: Duration = Duration::from_secs(5);

pub struct Msg {
    pub id: u32,
    pub iface: &'static str,
    pub op: u16,
    args: Vec<Arg>,
}

impl Msg {
    /// İşaretsiz, nesne ya da yeni kimlik.
    pub fn uint(&self, i: usize) -> u32 {
        match self.args.get(i) {
            Some(Arg::Uint(v) | Arg::Object(v) | Arg::NewId(v)) => *v,
            Some(Arg::Int(v)) => *v as u32,
            _ => 0,
        }
    }
    pub fn int(&self, i: usize) -> i32 {
        self.uint(i) as i32
    }
    pub fn fixed(&self, i: usize) -> f64 {
        if let Some(Arg::Fixed(v)) = self.args.get(i) { jw_wire::fixed_to_f64(*v) } else { 0.0 }
    }
    pub fn str(&self, i: usize) -> &str {
        if let Some(Arg::Str(Some(s))) = self.args.get(i) { s } else { "" }
    }
    pub fn take_fd(&mut self) -> Option<OwnedFd> {
        let i = self.args.iter().position(|a| matches!(a, Arg::Fd(_)))?;
        if let Arg::Fd(fd) = self.args.swap_remove(i) { Some(fd) } else { None }
    }
}

pub struct Output {
    pub id: u32,
    pub name: String,
    pub transform: u32,
}

pub struct Wl {
    conn: Conn,
    epoll: Epoll,
    objects: HashMap<u32, &'static Interface>,
    next_id: u32,
    globals: Vec<(u32, String, u32)>,
    registry: u32,
    /// Başka bir yanıt beklenirken gelen mesajlar.
    queue: VecDeque<Msg>,
    pub outputs: Vec<Output>,
    shm: u32,
}

fn io_err(e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset => "compositor bağlantıyı kapattı".into(),
        _ => format!("Wayland bağlantısı: {e}"),
    }
}

fn connect() -> Result<UnixStream, String> {
    let name = std::env::var_os("WAYLAND_DISPLAY")
        .filter(|n| !n.is_empty())
        .ok_or("WAYLAND_DISPLAY tanımlı değil; bir Wayland oturumunda çalıştırın")?;
    let path = Path::new(&std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default()).join(name);
    UnixStream::connect(&path).map_err(|e| format!("compositor'a bağlanılamadı ({}): {e}", path.display()))
}

impl Wl {
    pub fn open() -> Result<Wl, String> {
        let conn = Conn::new(connect()?).map_err(io_err)?;
        let epoll = Epoll::new().map_err(io_err)?;
        epoll.add(conn.as_raw_fd(), 0, true, false).map_err(io_err)?;
        let mut w = Wl {
            conn,
            epoll,
            objects: HashMap::from([(1, &p::wl_display::INTERFACE)]),
            next_id: 2,
            globals: vec![],
            registry: 0,
            queue: VecDeque::new(),
            outputs: vec![],
            shm: 0,
        };
        w.registry = w.new_id(&p::wl_registry::INTERFACE);
        w.req(1, p::wl_display::req::GET_REGISTRY, &[Arg::NewId(w.registry)]);
        w.roundtrip()?;
        Ok(w)
    }

    /// Çıktılara bağlanır; adları ve dönüşümleri okunmuş olarak döner.
    pub fn load_outputs(&mut self) -> Result<(), String> {
        let all: Vec<_> = self.globals.iter().filter(|g| g.1 == "wl_output").map(|g| (g.0, g.2)).collect();
        for (name, version) in all {
            let id = self.bind_name(name, &p::wl_output::INTERFACE, version.min(4));
            self.outputs.push(Output { id, name: String::new(), transform: 0 });
        }
        self.roundtrip()?;
        if self.outputs.is_empty() { Err("ekran yok".into()) } else { Ok(()) }
    }

    pub fn new_id(&mut self, iface: &'static Interface) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.objects.insert(id, iface);
        id
    }

    pub fn req(&mut self, object: u32, opcode: u16, args: &[Arg]) {
        if let Some(i) = self.objects.get(&object) {
            self.conn.send_request(object, i, opcode, args);
        }
    }

    /// Compositor sunmuyorsa `None`.
    pub fn bind(&mut self, iface: &'static Interface, max: u32) -> Option<u32> {
        let (name, version) = self.globals.iter().find(|g| g.1 == iface.name).map(|g| (g.0, g.2))?;
        Some(self.bind_name(name, iface, version.min(max)))
    }

    /// Zorunlu arayüz.
    pub fn need(&mut self, iface: &'static Interface, max: u32) -> Result<u32, String> {
        self.bind(iface, max).ok_or_else(|| format!("compositor {} sunmuyor", iface.name))
    }

    fn bind_name(&mut self, name: u32, iface: &'static Interface, version: u32) -> u32 {
        let id = self.new_id(iface);
        let version = version.min(iface.version);
        let args = [Arg::Uint(name), Arg::NewIdDyn { name: iface.name.into(), version, id }];
        self.req(self.registry, p::wl_registry::req::BIND, &args);
        id
    }

    pub fn flush(&mut self) -> Result<bool, String> {
        self.conn.flush().map_err(io_err)
    }

    pub fn roundtrip(&mut self) -> Result<(), String> {
        let cb = self.new_id(&p::wl_callback::INTERFACE);
        self.req(1, p::wl_display::req::SYNC, &[Arg::NewId(cb)]);
        self.wait_for("sync", |m| m.id == cb).map(drop)
    }

    /// Koşula uyan ilk mesaj; ötekiler sırada kalır.
    fn wait_for(&mut self, what: &str, want: impl Fn(&Msg) -> bool) -> Result<Msg, String> {
        let end = Instant::now() + TIMEOUT;
        let mut skipped = VecDeque::new();
        let r = loop {
            match self.recv(Some(end)) {
                Ok(Some(m)) if want(&m) => break Ok(m),
                Ok(Some(m)) => skipped.push_back(m),
                Ok(None) => break Err(format!("compositor yanıt vermedi ({what})")),
                Err(e) => break Err(e),
            }
        };
        skipped.append(&mut self.queue);
        self.queue = skipped;
        r
    }

    /// Sıradaki mesaj. Süre dolarsa `None`; `end` verilmezse sınırsız bekler.
    pub fn recv(&mut self, end: Option<Instant>) -> Result<Option<Msg>, String> {
        let mut events = Vec::new();
        loop {
            if let Some(m) = self.queue.pop_front() {
                return Ok(Some(m));
            }
            // Sunucu bağlantıyı bir protokol hatasıyla kapattıysa hata iletisi okunabilir durumdadır.
            let flushed = self.conn.flush();
            let open = self.conn.read().map_err(io_err)?;
            self.parse()?;
            if !self.queue.is_empty() {
                continue;
            }
            if !open {
                return Err("compositor bağlantıyı kapattı".into());
            }
            let flushed = flushed.map_err(io_err)?;
            let left = match end {
                None => -1,
                Some(e) => match e.checked_duration_since(Instant::now()) {
                    Some(d) if !d.is_zero() => d.as_millis() as i32 + 1,
                    _ => return Ok(None),
                },
            };
            self.epoll.modify(self.conn.as_raw_fd(), 0, true, !flushed).map_err(io_err)?;
            self.epoll.wait(&mut events, left).map_err(io_err)?;
        }
    }

    fn parse(&mut self) -> Result<(), String> {
        let bad = |e: jw_wire::WireError| format!("compositor bozuk veri gönderdi: {e}");
        while let Some((id, op)) = self.conn.next_header().map_err(bad)? {
            let iface = *self.objects.get(&id).ok_or_else(|| format!("bilinmeyen nesneye olay: {id}"))?;
            let sig = iface.events.get(op as usize).ok_or_else(|| format!("{}: bilinmeyen olay {op}", iface.name))?;
            let args = self.conn.take(sig).map_err(bad)?;
            for (k, a) in sig.args.iter().zip(&args) {
                if let (jw_wire::ArgKind::NewId { iface: Some(i) }, Arg::NewId(id)) = (k, a) {
                    self.objects.insert(*id, i);
                }
            }
            let m = Msg { id, iface: iface.name, op, args };
            match (m.iface, op) {
                ("wl_display", p::wl_display::ev::ERROR) => {
                    let name = self.objects.get(&m.uint(0)).map_or("?", |i| i.name);
                    return Err(format!("protokol hatası: {name}, kod {}: {}", m.uint(1), m.str(2)));
                }
                ("wl_display", p::wl_display::ev::DELETE_ID) => {
                    self.objects.remove(&m.uint(0));
                }
                ("wl_registry", p::wl_registry::ev::GLOBAL) => {
                    self.globals.push((m.uint(0), m.str(1).to_string(), m.uint(2)));
                }
                ("wl_output", _) => {
                    let Some(o) = self.outputs.iter_mut().find(|o| o.id == id) else { continue };
                    match op {
                        p::wl_output::ev::GEOMETRY => o.transform = m.uint(7),
                        p::wl_output::ev::NAME => o.name = m.str(0).to_string(),
                        _ => {}
                    }
                }
                _ => self.queue.push_back(m),
            }
        }
        Ok(())
    }

    /// Boş (sıfırlı) paylaşılan bellek tamponu.
    pub fn shm_buffer(&mut self, w: i32, h: i32, stride: i32, format: u32) -> Result<(u32, Mmap), String> {
        if self.shm == 0 {
            self.shm = self.need(&p::wl_shm::INTERFACE, 1)?;
        }
        let len = h.checked_mul(stride).filter(|n| *n > 0).ok_or("ekran boyutu geçersiz")?;
        let e = |e: io::Error| format!("paylaşılan bellek ayrılamadı: {e}");
        let file = std::fs::File::from(jw_sys::memfd("jeshot", &[], false).map_err(e)?);
        file.set_len(len as u64).map_err(e)?;
        let map = Mmap::map_rw(file.as_raw_fd(), len as usize, 0).map_err(e)?;
        let pool = self.new_id(&p::wl_shm_pool::INTERFACE);
        self.req(self.shm, p::wl_shm::req::CREATE_POOL, &[Arg::NewId(pool), Arg::Fd(file.into()), Arg::Int(len)]);
        let id = self.new_id(&p::wl_buffer::INTERFACE);
        let args = [Arg::NewId(id), Arg::Int(0), Arg::Int(w), Arg::Int(h), Arg::Int(stride), Arg::Uint(format)];
        self.req(pool, p::wl_shm_pool::req::CREATE_BUFFER, &args);
        self.req(pool, p::wl_shm_pool::req::DESTROY, &[]);
        Ok((id, map))
    }

    /// Verilen çıktıların (`outputs` sıraları) imleçsiz görüntüleri, aynı sırayla.
    pub fn capture(&mut self, which: &[usize]) -> Result<Vec<Image>, String> {
        use p::zwlr_screencopy_frame_v1::{INTERFACE as FRAME, ev, req};
        use p::zwlr_screencopy_manager_v1::{INTERFACE as MANAGER, req::CAPTURE_OUTPUT};
        let manager = self.need(&MANAGER, 3)?;
        let frames: Vec<u32> = which
            .iter()
            .map(|i| {
                let (f, out) = (self.new_id(&FRAME), self.outputs[*i].id);
                self.req(manager, CAPTURE_OUTPUT, &[Arg::NewId(f), Arg::Int(0), Arg::Object(out)]);
                f
            })
            .collect();
        let mut raws: Vec<Option<(u32, Raw)>> = which.iter().map(|_| None).collect();
        let mut images: Vec<Option<Image>> = which.iter().map(|_| None).collect();
        while images.iter().any(Option::is_none) {
            let m = self.wait_for("ekran görüntüsü", |m| m.iface == FRAME.name)?;
            let Some(i) = frames.iter().position(|f| *f == m.id) else { continue };
            let name = self.outputs[which[i]].name.clone();
            match m.op {
                // Sürüm 3'te birden çok tür sunulabilir; tanıdığımız ilk shm biçimi yeter.
                ev::BUFFER if raws[i].is_none() && bytes_per_pixel(m.uint(0)).is_some() => {
                    let (format, w, h, stride) = (m.uint(0), m.int(1), m.int(2), m.int(3));
                    let (buf, map) = self.shm_buffer(w, h, stride, format)?;
                    raws[i] = Some((buf, Raw { map, format, w, h, stride: stride as usize, y_invert: false }));
                    self.req(m.id, req::COPY, &[Arg::Object(buf)]);
                }
                ev::BUFFER_DONE if raws[i].is_none() => {
                    return Err(format!("{name}: compositor'ın görüntü biçimi desteklenmiyor"));
                }
                ev::FLAGS => {
                    if let Some((_, r)) = &mut raws[i] {
                        r.y_invert = m.uint(0) & 1 != 0;
                    }
                }
                ev::READY => {
                    let Some((buf, raw)) = raws[i].take() else { continue };
                    self.req(buf, p::wl_buffer::req::DESTROY, &[]);
                    self.req(m.id, req::DESTROY, &[]);
                    let t = self.outputs[which[i]].transform;
                    let img = Image::from_raw(raw, t).ok_or_else(|| format!("{name}: bozuk görüntü tamponu"))?;
                    images[i] = Some(img);
                }
                ev::FAILED => return Err(format!("{name}: compositor ekran görüntüsünü reddetti")),
                _ => {}
            }
        }
        Ok(images.into_iter().flatten().collect())
    }
}

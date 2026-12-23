//! Wayland istemcisinin tel katmanı: kimlikler, global'ler, tampon ve yüzey nesneleri.

use jw_sys::{Epoll, Mmap};
use jw_wire::{Arg, Conn, Interface, proto as p};
use std::collections::HashMap;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

const TIMEOUT_NS: u64 = 5_000_000_000;

pub struct Msg {
    pub id: u32,
    pub iface: &'static str,
    pub op: u16,
    pub args: Args,
}

pub struct Args(std::vec::IntoIter<Arg>);

impl Args {
    pub fn uint(&mut self) -> u32 {
        match self.0.next() {
            Some(Arg::Uint(v) | Arg::Object(v) | Arg::NewId(v)) => v,
            _ => 0,
        }
    }
    pub fn int(&mut self) -> i32 {
        match self.0.next() {
            Some(Arg::Int(v) | Arg::Fixed(v)) => v,
            _ => 0,
        }
    }
    pub fn str(&mut self) -> String {
        match self.0.next() {
            Some(Arg::Str(Some(s))) => s,
            _ => String::new(),
        }
    }
    fn array(&mut self) -> Vec<u8> {
        match self.0.next() {
            Some(Arg::Array(v)) => v,
            _ => vec![],
        }
    }
}

/// linux-dmabuf'un varsayılan geri bildirimi.
#[derive(Default)]
struct Feedback {
    table: Vec<(u32, u64)>,
    main_device: Option<u64>,
    formats: Vec<(u32, Vec<u64>)>,
    done: bool,
}

pub struct Wl {
    conn: Conn,
    objects: HashMap<u32, &'static Interface>,
    next_id: u32,
    free_ids: Vec<u32>,
    globals: HashMap<String, (u32, u32)>,
    registry: u32,
    feedback: Feedback,
    /// `open` sırasında gelip daemon'a bırakılan mesajlar.
    early: Vec<Msg>,
    synced: u32,
    compositor: u32,
    shm: u32,
    layer_shell: u32,
    viewporter: u32,
    fractional: u32,
    dmabuf: u32,
}

fn err(s: impl Into<String>) -> io::Error {
    io::Error::other(s.into())
}

/// $WAYLAND_DISPLAY'in mutlak yolu.
pub fn display_path() -> io::Result<PathBuf> {
    let name = std::env::var_os("WAYLAND_DISPLAY")
        .filter(|n| !n.is_empty())
        .ok_or_else(|| err("WAYLAND_DISPLAY tanımlı değil"))?;
    Ok(Path::new(&std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default()).join(name))
}

/// Yüzeyin yardımcı nesneleri.
#[derive(Clone, Copy, Default)]
pub struct Surface {
    pub surface: u32,
    pub layer: u32,
    pub viewport: u32,
    pub fractional: u32,
}

impl Wl {
    pub fn open() -> io::Result<Wl> {
        let mut w = Wl {
            conn: Conn::new(UnixStream::connect(display_path()?)?)?,
            objects: HashMap::from([(1, &p::wl_display::INTERFACE)]),
            next_id: 2,
            free_ids: vec![],
            globals: HashMap::new(),
            registry: 0,
            feedback: Feedback::default(),
            early: vec![],
            synced: 0,
            compositor: 0,
            shm: 0,
            layer_shell: 0,
            viewporter: 0,
            fractional: 0,
            dmabuf: 0,
        };
        w.registry = w.new_id(&p::wl_registry::INTERFACE);
        w.req(1, p::wl_display::req::GET_REGISTRY, &[Arg::NewId(w.registry)]);
        w.roundtrip()?;
        if w.globals.get("wl_compositor").is_none_or(|g| g.1 < 4) || !w.globals.contains_key("wl_shm") {
            return Err(err("compositor wl_compositor v4 / wl_shm sunmuyor"));
        }
        if !w.globals.contains_key("zwlr_layer_shell_v1") {
            return Err(err("compositor zwlr_layer_shell_v1 sunmuyor"));
        }
        w.compositor = w.bind(&p::wl_compositor::INTERFACE, 4);
        w.shm = w.bind(&p::wl_shm::INTERFACE, 1);
        w.layer_shell = w.bind(&p::zwlr_layer_shell_v1::INTERFACE, 4);
        w.viewporter = w.bind(&p::wp_viewporter::INTERFACE, 1);
        // Kesirli ölçek viewport olmadan uygulanamaz.
        if w.viewporter != 0 {
            w.fractional = w.bind(&p::wp_fractional_scale_manager_v1::INTERFACE, 1);
        }
        if w.globals.get("zwp_linux_dmabuf_v1").is_some_and(|g| g.1 >= 4) {
            w.dmabuf = w.bind(&p::zwp_linux_dmabuf_v1::INTERFACE, 4);
            let f = w.new_id(&p::zwp_linux_dmabuf_feedback_v1::INTERFACE);
            w.req(w.dmabuf, p::zwp_linux_dmabuf_v1::req::GET_DEFAULT_FEEDBACK, &[Arg::NewId(f)]);
            w.wait_until("dmabuf feedback", |w| w.feedback.done)?;
            w.req(f, p::zwp_linux_dmabuf_feedback_v1::req::DESTROY, &[]);
        }
        Ok(w)
    }

    pub fn fd(&self) -> RawFd {
        self.conn.as_raw_fd()
    }

    /// Çizim için: compositor'ın render düğümü ve kabul ettiği biçimler. dmabuf yoksa `None`.
    pub fn gpu_info(&self) -> Option<(PathBuf, Vec<(u32, Vec<u64>)>)> {
        let dev = self.feedback.main_device.filter(|_| self.dmabuf != 0)?;
        Some((render_node(dev)?, self.feedback.formats.clone()))
    }

    fn new_id(&mut self, iface: &'static Interface) -> u32 {
        // Sunucular kimliklerin bitişik olmasını ister; önce delete_id ile dönenler kullanılır.
        let id = self.free_ids.pop().unwrap_or_else(|| {
            self.next_id += 1;
            self.next_id - 1
        });
        self.objects.insert(id, iface);
        id
    }

    pub fn req(&mut self, object: u32, opcode: u16, args: &[Arg]) {
        if let Some(i) = self.objects.get(&object) {
            self.conn.send_request(object, i, opcode, args);
        }
    }

    fn bind(&mut self, iface: &'static Interface, max: u32) -> u32 {
        let Some(&(name, version)) = self.globals.get(iface.name) else { return 0 };
        self.bind_name(name, iface, version.min(max))
    }

    fn bind_name(&mut self, name: u32, iface: &'static Interface, version: u32) -> u32 {
        let id = self.new_id(iface);
        let version = version.min(iface.version);
        let args = [Arg::Uint(name), Arg::NewIdDyn { name: iface.name.into(), version, id }];
        self.req(self.registry, p::wl_registry::req::BIND, &args);
        id
    }

    pub fn bind_output(&mut self, name: u32, version: u32) -> u32 {
        self.bind_name(name, &p::wl_output::INTERFACE, version.min(4))
    }

    fn roundtrip(&mut self) -> io::Result<()> {
        let cb = self.new_id(&p::wl_callback::INTERFACE);
        self.req(1, p::wl_display::req::SYNC, &[Arg::NewId(cb)]);
        self.wait_until("wl_display.sync", |w| w.synced == cb)
    }

    fn wait_until(&mut self, what: &str, done: impl Fn(&Wl) -> bool) -> io::Result<()> {
        let end = jw_sys::now_ns() + TIMEOUT_NS;
        let ep = Epoll::new()?;
        ep.add(self.fd(), 0, true, false)?;
        let mut evs = Vec::new();
        loop {
            let mut got = Vec::new();
            let open = self.pump(&mut got)?;
            for m in got {
                if m.iface == "wl_callback" {
                    self.synced = m.id;
                } else {
                    self.early.push(m);
                }
            }
            if done(self) {
                return Ok(());
            }
            if !open {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            let left = end.saturating_sub(jw_sys::now_ns()).div_ceil(1_000_000);
            if left == 0 {
                return Err(err(format!("compositor yanıt vermedi: {what}")));
            }
            let flushed = self.conn.flush()?;
            ep.modify(self.fd(), 0, true, !flushed)?;
            ep.wait(&mut evs, left as i32)?;
        }
    }

    /// Gelen mesajlar `out`'a. `false`: bağlantı kapandı.
    pub fn pump(&mut self, out: &mut Vec<Msg>) -> io::Result<bool> {
        out.append(&mut self.early);
        let open = self.conn.read()?;
        let wire = |e: jw_wire::WireError| err(format!("compositor bozuk veri gönderdi: {e}"));
        while let Some((id, op)) = self.conn.next_header().map_err(wire)? {
            let iface = *self.objects.get(&id).ok_or_else(|| err(format!("bilinmeyen nesne {id}")))?;
            let msg =
                iface.events.get(op as usize).ok_or_else(|| err(format!("{}: bilinmeyen olay {op}", iface.name)))?;
            let args = Args(self.conn.take(msg).map_err(wire)?.into_iter());
            let m = Msg { id, iface: iface.name, op, args };
            if let Some(m) = self.internal(m)? {
                out.push(m);
            }
        }
        Ok(open)
    }

    fn internal(&mut self, mut m: Msg) -> io::Result<Option<Msg>> {
        let a = &mut m.args;
        match (m.iface, m.op) {
            ("wl_display", p::wl_display::ev::ERROR) => {
                let (obj, code, msg) = (a.uint(), a.uint(), a.str());
                let name = self.objects.get(&obj).map_or("?", |i| i.name);
                return Err(err(format!("protokol hatası: {name}@{obj} kod {code}: {msg}")));
            }
            ("wl_display", p::wl_display::ev::DELETE_ID) => {
                let id = a.uint();
                if self.objects.remove(&id).is_some() && id < 0xff00_0000 {
                    self.free_ids.push(id);
                }
            }
            ("wl_registry", p::wl_registry::ev::GLOBAL) => {
                let (name, iface, version) = (a.uint(), a.str(), a.uint());
                if iface == "wl_output" {
                    let args = Args(vec![Arg::Uint(name), Arg::Uint(version)].into_iter());
                    return Ok(Some(Msg { args, ..m }));
                }
                self.globals.entry(iface).or_insert((name, version));
            }
            ("zwp_linux_dmabuf_feedback_v1", _) => self.feedback_event(m.op, a)?,
            _ => return Ok(Some(m)),
        }
        Ok(None)
    }

    fn feedback_event(&mut self, op: u16, a: &mut Args) -> io::Result<()> {
        use p::zwp_linux_dmabuf_feedback_v1::ev;
        let f = &mut self.feedback;
        match op {
            ev::FORMAT_TABLE => {
                let Some(Arg::Fd(fd)) = a.0.next() else { return Ok(()) };
                let map = Mmap::map_ro(fd.as_raw_fd(), a.uint() as usize, 0)?;
                // { u32 biçim, u32 dolgu, u64 modifier }
                let u = |b: &[u8]| b.try_into().map_or(0, u64::from_ne_bytes);
                f.table = map.as_slice().chunks_exact(16).map(|e| (u(&e[..8]) as u32, u(&e[8..]))).collect();
            }
            ev::MAIN_DEVICE => f.main_device = a.array().try_into().ok().map(u64::from_ne_bytes),
            ev::TRANCHE_FORMATS => {
                for i in a.array().chunks_exact(2) {
                    let Some(&(fourcc, m)) = f.table.get(u16::from_ne_bytes([i[0], i[1]]) as usize) else { continue };
                    match f.formats.iter_mut().find(|x| x.0 == fourcc) {
                        Some(x) if x.1.contains(&m) => {}
                        Some(x) => x.1.push(m),
                        None => f.formats.push((fourcc, vec![m])),
                    }
                }
            }
            ev::DONE => f.done = true,
            _ => {}
        }
        Ok(())
    }

    /// `true`: her şey gönderildi.
    pub fn flush(&mut self) -> io::Result<bool> {
        self.conn.flush()
    }

    // ---- nesneler ----

    pub fn create_surface(&mut self, output: u32) -> Surface {
        use p::zwlr_layer_surface_v1::{anchor, req};
        let surface = self.new_id(&p::wl_surface::INTERFACE);
        self.req(self.compositor, p::wl_compositor::req::CREATE_SURFACE, &[Arg::NewId(surface)]);
        let layer = self.new_id(&p::zwlr_layer_surface_v1::INTERFACE);
        let args = [
            Arg::NewId(layer),
            Arg::Object(surface),
            Arg::Object(output),
            Arg::Uint(p::zwlr_layer_shell_v1::layer::BACKGROUND),
            Arg::Str(Some("jelpaper".into())),
        ];
        self.req(self.layer_shell, p::zwlr_layer_shell_v1::req::GET_LAYER_SURFACE, &args);
        self.req(layer, req::SET_SIZE, &[Arg::Uint(0), Arg::Uint(0)]);
        let all = anchor::TOP | anchor::BOTTOM | anchor::LEFT | anchor::RIGHT;
        self.req(layer, req::SET_ANCHOR, &[Arg::Uint(all)]);
        self.req(layer, req::SET_EXCLUSIVE_ZONE, &[Arg::Int(-1)]);
        self.region(surface, p::wl_surface::req::SET_INPUT_REGION, 0, 0);
        let mut s = Surface { surface, layer, viewport: 0, fractional: 0 };
        if self.viewporter != 0 {
            s.viewport = self.new_id(&p::wp_viewport::INTERFACE);
            let args = [Arg::NewId(s.viewport), Arg::Object(surface)];
            self.req(self.viewporter, p::wp_viewporter::req::GET_VIEWPORT, &args);
        }
        if self.fractional != 0 {
            s.fractional = self.new_id(&p::wp_fractional_scale_v1::INTERFACE);
            let args = [Arg::NewId(s.fractional), Arg::Object(surface)];
            self.req(self.fractional, p::wp_fractional_scale_manager_v1::req::GET_FRACTIONAL_SCALE, &args);
        }
        self.req(surface, p::wl_surface::req::COMMIT, &[]);
        s
    }

    fn region(&mut self, surface: u32, request: u16, w: i32, h: i32) {
        let r = self.new_id(&p::wl_region::INTERFACE);
        self.req(self.compositor, p::wl_compositor::req::CREATE_REGION, &[Arg::NewId(r)]);
        if w > 0 {
            self.req(r, p::wl_region::req::ADD, &[Arg::Int(0), Arg::Int(0), Arg::Int(w), Arg::Int(h)]);
        }
        self.req(surface, request, &[Arg::Object(r)]);
        self.req(r, p::wl_region::req::DESTROY, &[]);
    }

    /// Yüzeyin mantıksal boyutu; tampon boyutundan bağımsızdır (viewport varsa).
    pub fn set_size(&mut self, s: &Surface, w: i32, h: i32, int_scale: i32) {
        self.region(s.surface, p::wl_surface::req::SET_OPAQUE_REGION, w, h);
        if s.viewport != 0 {
            self.req(s.viewport, p::wp_viewport::req::SET_DESTINATION, &[Arg::Int(w), Arg::Int(h)]);
        } else {
            self.req(s.surface, p::wl_surface::req::SET_BUFFER_SCALE, &[Arg::Int(int_scale)]);
        }
    }

    pub fn commit(&mut self, surface: u32) {
        self.req(surface, p::wl_surface::req::COMMIT, &[]);
    }

    /// Tamponu gösterir. `callback`: yeni kare geri çağrısı istensin mi; kimliği döner.
    pub fn present(&mut self, surface: u32, buffer: u32, callback: bool) -> u32 {
        use p::wl_surface::req;
        self.req(surface, req::ATTACH, &[Arg::Object(buffer), Arg::Int(0), Arg::Int(0)]);
        let all = [Arg::Int(0), Arg::Int(0), Arg::Int(i32::MAX), Arg::Int(i32::MAX)];
        self.req(surface, req::DAMAGE_BUFFER, &all);
        let mut cb = 0;
        if callback {
            cb = self.new_id(&p::wl_callback::INTERFACE);
            self.req(surface, req::FRAME, &[Arg::NewId(cb)]);
        }
        self.commit(surface);
        cb
    }

    pub fn destroy_surface(&mut self, s: Surface) {
        self.req(s.fractional, p::wp_fractional_scale_v1::req::DESTROY, &[]);
        self.req(s.viewport, p::wp_viewport::req::DESTROY, &[]);
        self.req(s.layer, p::zwlr_layer_surface_v1::req::DESTROY, &[]);
        self.req(s.surface, p::wl_surface::req::DESTROY, &[]);
    }

    pub fn destroy_buffer(&mut self, id: u32) {
        self.req(id, p::wl_buffer::req::DESTROY, &[]);
    }

    pub fn shm_buffer(&mut self, w: i32, h: i32, stride: usize) -> io::Result<(u32, Mmap)> {
        let size = stride * h as usize;
        let len = i32::try_from(size).map_err(|_| err("ekran çok büyük"))?;
        // Boş memfd: sayfalar ilk yazışta sıfırlanmış gelir.
        let file = std::fs::File::from(jw_sys::memfd("jelpaper", &[], false)?);
        file.set_len(size as u64)?;
        let map = Mmap::map_rw(file.as_raw_fd(), size, 0)?;
        let pool = self.new_id(&p::wl_shm_pool::INTERFACE);
        self.req(self.shm, p::wl_shm::req::CREATE_POOL, &[Arg::NewId(pool), Arg::Fd(file.into()), Arg::Int(len)]);
        let id = self.new_id(&p::wl_buffer::INTERFACE);
        let format = Arg::Uint(p::wl_shm::format::XRGB8888);
        let args = [Arg::NewId(id), Arg::Int(0), Arg::Int(w), Arg::Int(h), Arg::Int(stride as i32), format];
        self.req(pool, p::wl_shm_pool::req::CREATE_BUFFER, &args);
        self.req(pool, p::wl_shm_pool::req::DESTROY, &[]);
        Ok((id, map))
    }

    pub fn dmabuf_buffer(&mut self, b: &jw_sys::Dmabuf) -> io::Result<u32> {
        use p::zwp_linux_buffer_params_v1::req;
        let b = b.try_clone()?;
        let params = self.new_id(&p::zwp_linux_buffer_params_v1::INTERFACE);
        self.req(self.dmabuf, p::zwp_linux_dmabuf_v1::req::CREATE_PARAMS, &[Arg::NewId(params)]);
        let (hi, lo) = ((b.modifier >> 32) as u32, b.modifier as u32);
        for (i, pl) in b.planes.into_iter().enumerate() {
            let args = [
                Arg::Fd(pl.fd),
                Arg::Uint(i as u32),
                Arg::Uint(pl.offset),
                Arg::Uint(pl.stride),
                Arg::Uint(hi),
                Arg::Uint(lo),
            ];
            self.req(params, req::ADD, &args);
        }
        let id = self.new_id(&p::wl_buffer::INTERFACE);
        let args = [Arg::NewId(id), Arg::Int(b.w), Arg::Int(b.h), Arg::Uint(b.fourcc), Arg::Uint(0)];
        self.req(params, req::CREATE_IMMED, &args);
        self.req(params, req::DESTROY, &[]);
        Ok(id)
    }
}

fn render_node(dev: u64) -> Option<PathBuf> {
    let nodes = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default()
    };
    let is_render = |p: &Path| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("renderD"));
    let node = nodes(Path::new("/dev/dri")).into_iter().find(|p| jw_sys::dev_id(p).ok() == Some(dev))?;
    if is_render(&node) {
        return Some(node);
    }
    // Ana düğüm bildirilmiş: aynı aygıtın render düğümünü sysfs'ten bul.
    let dir = Path::new("/sys/class/drm").join(node.file_name()?).join("device/drm");
    let r = nodes(&dir).into_iter().find(|p| is_render(p))?;
    Some(Path::new("/dev/dri").join(r.file_name()?))
}

//! Gerçek libwayland istemcileriyle uyumluluk için küçük deneme sunucusu.
//! `tools/interop/run.sh` tarafından özel bir XDG_RUNTIME_DIR içinde çalıştırılır; compositor değildir.
//!
//! Desteklediği akışlar: wl_shm havuzu, screencopy (grim), data-control (wl-copy/wl-paste),
//! toplu fd gönderimi (tools/interop/client.c).

use jw_sys::{AsRawFd, Epoll, ShmMap, memfd};
use jw_wire::{Arg, Conn, Interface, proto::*};
use std::collections::HashMap;
use std::io;
use std::os::unix::net::{UnixListener, UnixStream};

const W: i32 = 64;
const H: i32 = 32;
/// client.c bu kadar keymap olayı bekler (libwayland'ın 28 fd sınırının epey üstünde).
const KEYMAPS: usize = 100;

static GLOBALS: &[(&Interface, u32)] = &[
    (&wl_compositor::INTERFACE, 4),
    (&wl_shm::INTERFACE, 1),
    (&wl_seat::INTERFACE, 7),
    (&wl_output::INTERFACE, 4),
    (&zxdg_output_manager_v1::INTERFACE, 3),
    (&zwlr_screencopy_manager_v1::INTERFACE, 3),
    (&zwlr_data_control_manager_v1::INTERFACE, 2),
    (&ext_data_control_manager_v1::INTERFACE, 1),
];

struct Buffer {
    pool: u32,
    offset: usize,
    stride: usize,
}

struct Client {
    conn: Conn,
    objects: HashMap<u32, (&'static Interface, u32)>,
    pools: HashMap<u32, ShmMap>,
    buffers: HashMap<u32, Buffer>,
    mimes: HashMap<u32, Vec<String>>,
    next_id: u32,
}

impl Client {
    fn new(sock: UnixStream) -> io::Result<Client> {
        Ok(Client {
            conn: Conn::new(sock)?,
            objects: HashMap::from([(1, (&wl_display::INTERFACE, 1))]),
            pools: HashMap::new(),
            buffers: HashMap::new(),
            mimes: HashMap::new(),
            next_id: 0xff00_0000,
        })
    }

    fn event(&mut self, id: u32, opcode: u16, args: &[Arg]) {
        let (iface, _) = self.objects[&id];
        self.conn.send_event(id, iface, opcode, args);
    }

    fn delete(&mut self, id: u32) {
        self.objects.remove(&id);
        if id < 0xff00_0000 {
            self.event(1, wl_display::ev::DELETE_ID, &[Arg::Uint(id)]);
        }
    }
}

#[derive(Default)]
struct Server {
    clients: HashMap<u64, Client>,
    /// (istemci, kaynak)
    selection: Option<(u64, u32)>,
}

fn main() -> io::Result<()> {
    let path = std::env::args().nth(1).expect("kullanım: interop_server <soket yolu>");
    let listener = UnixListener::bind(path)?;
    let ep = Epoll::new()?;
    ep.add(listener.as_raw_fd(), 0, true, false)?;
    let mut server = Server::default();
    let mut next = 1u64;
    let mut events = Vec::new();
    loop {
        ep.wait(&mut events, -1)?;
        for ev in &events {
            if ev.token == 0 {
                let c = Client::new(listener.accept()?.0)?;
                ep.add(c.conn.as_raw_fd(), next, true, false)?;
                server.clients.insert(next, c);
                next += 1;
                continue;
            }
            if let Err(e) = server.serve(ev.token) {
                eprintln!("istemci {}: {e}", ev.token);
                if let Some(c) = server.clients.remove(&ev.token) {
                    ep.remove(c.conn.as_raw_fd())?;
                }
                if server.selection.is_some_and(|(c, _)| c == ev.token) {
                    server.selection = None;
                }
            }
        }
        for (token, c) in &mut server.clients {
            let done = c.conn.flush().unwrap_or(true);
            ep.modify(c.conn.as_raw_fd(), *token, true, !done)?;
        }
    }
}

type Res<T> = Result<T, Box<dyn std::error::Error>>;

impl Server {
    fn serve(&mut self, token: u64) -> Res<()> {
        let c = self.clients.get_mut(&token).ok_or("yok")?;
        if !c.conn.read()? {
            return Err("kapandı".into());
        }
        loop {
            let c = self.clients.get_mut(&token).ok_or("yok")?;
            let Some((id, op)) = c.conn.next_header()? else { return Ok(()) };
            let (iface, version) = *c.objects.get(&id).ok_or("bilinmeyen nesne")?;
            let msg = iface.requests.get(op as usize).ok_or("bilinmeyen istek")?;
            let args = c.conn.take(msg)?;
            println!("{token}: {}#{id}.{} {args:?}", iface.name, msg.name);
            // İmzadaki new_id'leri kaydet.
            for (kind, arg) in msg.args.iter().zip(&args) {
                match (kind, arg) {
                    (jw_wire::ArgKind::NewId { iface: Some(i) }, Arg::NewId(n)) => {
                        c.objects.insert(*n, (i, version));
                    }
                    (_, Arg::NewIdDyn { name, version, id }) => {
                        let (i, max) = GLOBALS.iter().find(|(i, _)| i.name == name).ok_or("bilinmeyen global")?;
                        if version > max {
                            return Err("sürüm".into());
                        }
                        c.objects.insert(*id, (i, *version));
                    }
                    _ => {}
                }
            }
            self.request(token, id, iface.name, msg.name, args)?;
            if msg.destructor && let Some(c) = self.clients.get_mut(&token) {
                c.delete(id);
            }
        }
    }

    fn request(&mut self, token: u64, id: u32, iface: &str, name: &str, args: Vec<Arg>) -> Res<()> {
        let selection = self.selection;
        let offered = selection.and_then(|(c, s)| self.clients.get(&c)?.mimes.get(&s).cloned());
        let c = self.clients.get_mut(&token).ok_or("yok")?;
        match (iface, name, &args[..]) {
            ("wl_display", "sync", [Arg::NewId(cb)]) => {
                c.event(*cb, wl_callback::ev::DONE, &[Arg::Uint(1)]);
                c.delete(*cb);
            }
            ("wl_display", "get_registry", [Arg::NewId(reg)]) => {
                for (i, (iface, version)) in GLOBALS.iter().enumerate() {
                    let args = [Arg::Uint(i as u32), Arg::Str(Some(iface.name.into())), Arg::Uint(*version)];
                    c.event(*reg, wl_registry::ev::GLOBAL, &args);
                }
            }
            ("wl_registry", "bind", [_, Arg::NewIdDyn { name, version, id }]) => match name.as_str() {
                "wl_shm" => c.event(*id, wl_shm::ev::FORMAT, &[Arg::Uint(wl_shm::format::XRGB8888)]),
                "wl_seat" => {
                    c.event(*id, wl_seat::ev::CAPABILITIES, &[Arg::Uint(wl_seat::capability::KEYBOARD)]);
                    if *version >= 2 {
                        c.event(*id, wl_seat::ev::NAME, &[Arg::Str(Some("seat0".into()))]);
                    }
                }
                "wl_output" => {
                    let s = |s: &str| Arg::Str(Some(s.into()));
                    let geometry =
                        [Arg::Int(0), Arg::Int(0), Arg::Int(1), Arg::Int(1), Arg::Int(0), s("jw"), s("deneme"), Arg::Int(0)];
                    c.event(*id, wl_output::ev::GEOMETRY, &geometry);
                    c.event(*id, wl_output::ev::MODE, &[Arg::Uint(1), Arg::Int(W), Arg::Int(H), Arg::Int(60000)]);
                    if *version >= 4 {
                        c.event(*id, wl_output::ev::NAME, &[s("JW-1")]);
                    }
                    if *version >= 2 {
                        c.event(*id, wl_output::ev::SCALE, &[Arg::Int(1)]);
                        c.event(*id, wl_output::ev::DONE, &[]);
                    }
                }
                _ => {}
            },
            ("zxdg_output_manager_v1", "get_xdg_output", [Arg::NewId(x), Arg::Object(output)]) => {
                c.event(*x, zxdg_output_v1::ev::LOGICAL_POSITION, &[Arg::Int(0), Arg::Int(0)]);
                c.event(*x, zxdg_output_v1::ev::LOGICAL_SIZE, &[Arg::Int(W), Arg::Int(H)]);
                c.event(*x, zxdg_output_v1::ev::NAME, &[Arg::Str(Some("JW-1".into()))]);
                c.event(*output, wl_output::ev::DONE, &[]);
            }
            ("wl_seat", "get_keyboard", [Arg::NewId(kb)]) => {
                for i in 0..KEYMAPS {
                    let text = format!("keymap {i:03}");
                    let fd = Arg::Fd(memfd("keymap", text.as_bytes(), true)?);
                    c.event(*kb, wl_keyboard::ev::KEYMAP, &[Arg::Uint(1), fd, Arg::Uint(text.len() as u32)]);
                }
                c.event(*kb, wl_keyboard::ev::REPEAT_INFO, &[Arg::Int(25), Arg::Int(-600)]);
            }
            ("wl_shm", "create_pool", [Arg::NewId(pool), Arg::Fd(fd), Arg::Int(size)]) => {
                c.pools.insert(*pool, ShmMap::map(fd.as_raw_fd(), usize::try_from(*size)?)?);
            }
            ("wl_shm_pool", "resize", [Arg::Int(size)]) => {
                c.pools.get_mut(&id).ok_or("havuz")?.resize(usize::try_from(*size)?)?;
            }
            ("wl_shm_pool", "create_buffer", [Arg::NewId(b), Arg::Int(offset), _, _, Arg::Int(stride), _]) => {
                let buf = Buffer { pool: id, offset: usize::try_from(*offset)?, stride: usize::try_from(*stride)? };
                c.buffers.insert(*b, buf);
            }
            ("zwlr_screencopy_manager_v1", "capture_output", [Arg::NewId(f), ..]) => {
                let args = [wl_shm::format::XRGB8888, W as u32, H as u32, W as u32 * 4].map(Arg::Uint);
                c.event(*f, zwlr_screencopy_frame_v1::ev::BUFFER, &args);
                if c.objects[f].1 >= 3 {
                    c.event(*f, zwlr_screencopy_frame_v1::ev::BUFFER_DONE, &[]);
                }
            }
            ("zwlr_screencopy_frame_v1", "copy", [Arg::Object(b)]) => {
                let buf = c.buffers.get(b).ok_or("tampon")?;
                let mem = c.pools.get_mut(&buf.pool).ok_or("havuz")?.as_mut_slice().ok_or("salt okunur")?;
                for y in 0..H as usize {
                    for x in 0..W as usize {
                        let at = buf.offset + y * buf.stride + x * 4;
                        let px = mem.get_mut(at..at + 4).ok_or("sınır")?;
                        px.copy_from_slice(&[x as u8, y as u8, 0x7f, 0xff]);
                    }
                }
                c.event(id, zwlr_screencopy_frame_v1::ev::FLAGS, &[Arg::Uint(0)]);
                c.event(id, zwlr_screencopy_frame_v1::ev::READY, &[0, 1, 2].map(Arg::Uint));
            }
            // wlr ve ext data-control'ün opcode'ları aynıdır.
            (_, "create_data_source", [Arg::NewId(s)]) => {
                c.mimes.insert(*s, Vec::new());
            }
            ("zwlr_data_control_source_v1" | "ext_data_control_source_v1", "offer", [Arg::Str(Some(m))]) => {
                c.mimes.get_mut(&id).ok_or("kaynak")?.push(m.clone());
            }
            (_, "set_selection", [Arg::Object(s)]) => self.selection = (*s != 0).then_some((token, *s)),
            (_, "get_data_device", [Arg::NewId(dev), _]) => {
                let Some(mimes) = offered else {
                    c.event(*dev, ext_data_control_device_v1::ev::SELECTION, &[Arg::Object(0)]);
                    return Ok(());
                };
                let (offer, wlr) = (c.next_id, iface.starts_with("zwlr"));
                c.next_id += 1;
                let offer_iface =
                    if wlr { &zwlr_data_control_offer_v1::INTERFACE } else { &ext_data_control_offer_v1::INTERFACE };
                c.objects.insert(offer, (offer_iface, 1));
                c.event(*dev, ext_data_control_device_v1::ev::DATA_OFFER, &[Arg::NewId(offer)]);
                for m in mimes {
                    c.event(offer, ext_data_control_offer_v1::ev::OFFER, &[Arg::Str(Some(m))]);
                }
                c.event(*dev, ext_data_control_device_v1::ev::SELECTION, &[Arg::Object(offer)]);
            }
            (_, "receive", [Arg::Str(_), Arg::Fd(_)]) => {
                let (owner, source) = selection.ok_or("seçim yok")?;
                let owner = self.clients.get_mut(&owner).ok_or("sahip yok")?;
                owner.event(source, ext_data_control_source_v1::ev::SEND, &args);
            }
            _ => {}
        }
        Ok(())
    }
}

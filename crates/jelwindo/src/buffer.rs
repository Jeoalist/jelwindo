//! wl_shm, linux-dmabuf ve tek piksel tamponlar; kullanım sayacı ve bırakma (release).

use crate::state::*;
use crate::warn;
use jw_backend::{Dmabuf, DmabufPlane};
use jw_gpu::Texture;
use jw_render::{Format, Image};
use jw_sys::{AsRawFd, Mmap, OwnedFd, ShmMap};
use jw_wire::{Arg, proto};
use std::cell::RefCell;
use std::rc::Rc;

pub type Pool = Rc<RefCell<ShmMap>>;
const MOD_LINEAR: u64 = 0;
const MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;

pub enum BufKind {
    Shm { pool: Pool, off: usize, stride: usize, fmt: Format },
    Dma(Dmabuf),
    /// Premultiplied ARGB.
    Pixel(u32),
}

pub struct Buffer {
    pub client: Cid,
    /// 0 = istemci wl_buffer'ı yok etti; içerik kullanımda olduğu sürece yaşar.
    pub obj: u32,
    pub w: i32,
    pub h: i32,
    pub kind: BufKind,
    /// Yüzeylerin ve uçuştaki karelerin tuttuğu sayı. Sıfıra inince istemciye bırakılır.
    pub locks: u32,
    pub tex: Option<Texture>,
    pub tex_failed: bool,
    /// Doğrudan tarama için framebuffer.
    pub fb: Option<u32>,
    pub no_scanout: bool,
    /// CPU yolunda doğrusal dmabuf'ın eşlemesi.
    pub map: Option<Mmap>,
}

impl Buffer {
    pub fn has_alpha(&self) -> bool {
        match &self.kind {
            BufKind::Shm { fmt, .. } => fmt.has_alpha(),
            BufKind::Dma(d) => dma_alpha(d.fourcc),
            BufKind::Pixel(c) => c >> 24 != 255,
        }
    }
}

pub fn shm_image<'a>(pool: &'a [u8], off: usize, stride: usize, w: i32, h: i32, format: Format) -> Image<'a> {
    // `off` oluşturulurken denetlendi; havuz yalnızca büyür.
    Image { data: pool.get(off..).unwrap_or(&[]), stride, w, h, format }
}

const fn cc(s: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*s)
}
pub const XR24: u32 = cc(b"XR24");
pub const AR24: u32 = cc(b"AR24");

fn dma_alpha(f: u32) -> bool {
    [b"AR24", b"AB24", b"RA24", b"BA24", b"AR30", b"AB30", b"AB4H", b"AB48"].iter().any(|n| cc(n) == f)
}

fn shm_format(f: u32) -> Option<Format> {
    const LIST: &[(u32, Format)] = &[
        (0, Format::Argb8888),
        (1, Format::Xrgb8888),
        (cc(b"AB24"), Format::Abgr8888),
        (cc(b"XB24"), Format::Xbgr8888),
        (cc(b"AR30"), Format::Argb2101010),
        (cc(b"XR30"), Format::Xrgb2101010),
        (cc(b"AB30"), Format::Abgr2101010),
        (cc(b"XB30"), Format::Xbgr2101010),
    ];
    LIST.iter().find(|x| x.0 == f).map(|x| x.1)
}
const SHM_FORMATS: [u32; 8] =
    [0, 1, cc(b"AB24"), cc(b"XB24"), cc(b"AR30"), cc(b"XR30"), cc(b"AB30"), cc(b"XB30")];

/// CPU yolunda okunabilen dmabuf biçimleri.
pub fn dma_cpu_format(f: u32) -> Option<Format> {
    Some(match f {
        AR24 => Format::Argb8888,
        XR24 => Format::Xrgb8888,
        f => return shm_format(f).filter(|_| f > 1),
    })
}

#[derive(Default)]
pub struct Params {
    planes: [Option<DmabufPlane>; 4],
    modifier: u64,
    used: bool,
}

impl Server {
    fn add_buffer(&mut self, client: Cid, obj: u32, w: i32, h: i32, kind: BufKind) -> Bid {
        let id = self.new_id();
        let b = Buffer {
            client,
            obj,
            w,
            h,
            kind,
            locks: 0,
            tex: None,
            tex_failed: false,
            fb: None,
            no_scanout: false,
            map: None,
        };
        self.bufs.insert(id, b);
        id
    }

    pub fn lock_buf(&mut self, b: Bid) {
        if let Some(b) = self.bufs.get_mut(&b) {
            b.locks += 1;
        }
    }

    pub fn unlock_buf(&mut self, id: Bid) {
        let Some(b) = self.bufs.get_mut(&id) else { return };
        b.locks = b.locks.saturating_sub(1);
        if b.locks > 0 {
            return;
        }
        if b.obj == 0 {
            self.free_buf(id);
        } else {
            let (c, o) = (b.client, b.obj);
            self.ev(c, o, proto::wl_buffer::ev::RELEASE, &[]);
        }
    }

    fn free_buf(&mut self, id: Bid) {
        if let Some(b) = self.bufs.remove(&id)
            && let Some(fb) = b.fb
        {
            self.backend.destroy_fb(fb);
        }
    }

    pub fn buffer_gone(&mut self, id: Bid) {
        let Some(b) = self.bufs.get_mut(&id) else { return };
        b.obj = 0;
        if b.locks == 0 {
            self.free_buf(id);
        }
    }

    // ---- wl_shm ----

    pub fn send_shm_formats(&mut self, c: Cid, id: u32) {
        for f in SHM_FORMATS {
            self.ev(c, id, proto::wl_shm::ev::FORMAT, &[Arg::Uint(f)]);
        }
    }

    pub fn shm_req(&mut self, c: Cid, id: u32, op: u16, ver: u32, a: &mut Args) {
        if op != proto::wl_shm::req::CREATE_POOL {
            return;
        }
        let (n, fd, size) = (a.uint(), a.fd(), a.int());
        let Some(fd) = fd else { return };
        if size <= 0 {
            return self.perr(c, id, proto::wl_shm::error::INVALID_STRIDE, "havuz boyu geçersiz");
        }
        match ShmMap::map(fd.as_raw_fd(), size as usize) {
            Ok(m) => {
                let p = Obj::Pool(Rc::new(RefCell::new(m)));
                self.new_obj(c, n, &proto::wl_shm_pool::INTERFACE, ver.min(2), p);
            }
            Err(e) => self.perr(c, id, proto::wl_shm::error::INVALID_FD, &format!("havuz eşlenemedi: {e}")),
        }
    }

    pub fn pool_req(&mut self, c: Cid, id: u32, op: u16, p: &Pool, a: &mut Args) {
        use proto::wl_shm::error;
        match op {
            proto::wl_shm_pool::req::CREATE_BUFFER => {
                let n = a.uint();
                let (off, w, h, stride, f) = (a.int(), a.int(), a.int(), a.int(), a.uint());
                let Some(fmt) = shm_format(f) else {
                    return self.perr(c, id, error::INVALID_FORMAT, &format!("desteklenmeyen biçim {f:#x}"));
                };
                let ok = off >= 0
                    && w > 0
                    && h > 0
                    && w <= 1 << 15
                    && h <= 1 << 15
                    && stride % 4 == 0
                    && stride / 4 >= w
                    && off as u64 + stride as u64 * h as u64 <= p.borrow().len() as u64;
                if !ok {
                    let m = format!("geçersiz tampon: konum {off}, {w}x{h}, adım {stride}");
                    return self.perr(c, id, error::INVALID_STRIDE, &m);
                }
                let kind = BufKind::Shm { pool: p.clone(), off: off as usize, stride: stride as usize, fmt };
                let b = self.add_buffer(c, n, w, h, kind);
                self.new_obj(c, n, &proto::wl_buffer::INTERFACE, 1, Obj::Buffer(b));
            }
            proto::wl_shm_pool::req::RESIZE => {
                let r = p.borrow_mut().resize(a.int().max(0) as usize);
                if let Err(e) = r {
                    self.perr(c, id, error::INVALID_FD, &format!("havuz büyütülemedi: {e}"));
                }
            }
            _ => {}
        }
    }

    // ---- tek piksel ----

    pub fn single_pixel_req(&mut self, c: Cid, op: u16, a: &mut Args) {
        if op != proto::wp_single_pixel_buffer_manager_v1::req::CREATE_U32_RGBA_BUFFER {
            return;
        }
        let n = a.uint();
        let [r, g, b, al] = [0; 4].map(|_: u32| a.uint() >> 24);
        // Premultiplied olmayan değer karışımı taşırırdı.
        let color = al << 24 | r.min(al) << 16 | g.min(al) << 8 | b.min(al);
        let id = self.add_buffer(c, n, 1, 1, BufKind::Pixel(color));
        self.new_obj(c, n, &proto::wl_buffer::INTERFACE, 1, Obj::Buffer(id));
    }

    // ---- linux-dmabuf ----

    /// GPU açıldıktan sonra çağrılır. v4 geri bildirimi (biçim tablosu + ana aygıt) hazırlar.
    pub fn enable_dmabuf(&mut self) {
        let Some(g) = &self.r.gpu else { return };
        let mut table = Vec::new();
        let mut n = 0u32;
        for (f, mods) in g.texture_formats() {
            for m in mods {
                table.extend_from_slice(&f.to_ne_bytes());
                table.extend_from_slice(&[0; 4]);
                table.extend_from_slice(&m.to_ne_bytes());
                n += 1;
            }
        }
        let dev = g.device_id();
        // İndisler 16 bittir.
        n = n.min(u16::MAX as u32);
        table.truncate(n as usize * 16);
        match jw_sys::memfd("jelwindo-dmabuf", &table, true) {
            Ok(fd) if dev != 0 && n > 0 => self.r.feedback = Some((fd, n, dev)),
            Ok(_) => {}
            Err(e) => warn!("dmabuf biçim tablosu açılamadı: {e}"),
        }
        // Ana aygıt bilinmiyorsa v4 yanıltıcı olur; v3 biçim olaylarıyla yetinilir.
        let ver = if self.r.feedback.is_some() { 5 } else { 3 };
        self.add_global(G::Dmabuf, &proto::zwp_linux_dmabuf_v1::INTERFACE, ver);
    }

    pub fn send_dmabuf_formats(&mut self, c: Cid, id: u32, ver: u32) {
        use proto::zwp_linux_dmabuf_v1::ev;
        if ver >= 4 {
            return;
        }
        let list = self.r.gpu.as_ref().map(|g| g.texture_formats().to_vec()).unwrap_or_default();
        for (f, mods) in list {
            if ver < 3 {
                if mods.contains(&MOD_INVALID) || mods.contains(&MOD_LINEAR) {
                    self.ev(c, id, ev::FORMAT, &[Arg::Uint(f)]);
                }
                continue;
            }
            for m in mods {
                self.ev(c, id, ev::MODIFIER, &[Arg::Uint(f), Arg::Uint((m >> 32) as u32), Arg::Uint(m as u32)]);
            }
        }
    }

    pub fn dmabuf_req(&mut self, c: Cid, op: u16, ver: u32, a: &mut Args) {
        use proto::zwp_linux_dmabuf_v1::req;
        match op {
            req::CREATE_PARAMS => {
                let p = Obj::DmaParams(Rc::new(RefCell::new(Params { modifier: MOD_INVALID, ..Params::default() })));
                self.new_obj(c, a.uint(), &proto::zwp_linux_buffer_params_v1::INTERFACE, ver, p);
            }
            req::GET_DEFAULT_FEEDBACK | req::GET_SURFACE_FEEDBACK => {
                use proto::zwp_linux_dmabuf_feedback_v1 as fb;
                let n = a.uint();
                self.new_obj(c, n, &fb::INTERFACE, ver, Obj::Inert);
                let Some((fd, count, dev)) =
                    self.r.feedback.as_ref().and_then(|(f, n, d)| Some((f.try_clone().ok()?, *n, *d)))
                else {
                    return;
                };
                let dev = dev.to_ne_bytes().to_vec();
                let idx: Vec<u8> = (0..count as u16).flat_map(|i| i.to_ne_bytes()).collect();
                self.ev(c, n, fb::ev::FORMAT_TABLE, &[Arg::Fd(fd), Arg::Uint(count * 16)]);
                self.ev(c, n, fb::ev::MAIN_DEVICE, &[Arg::Array(dev.clone())]);
                self.ev(c, n, fb::ev::TRANCHE_TARGET_DEVICE, &[Arg::Array(dev)]);
                self.ev(c, n, fb::ev::TRANCHE_FORMATS, &[Arg::Array(idx)]);
                self.ev(c, n, fb::ev::TRANCHE_FLAGS, &[Arg::Uint(0)]);
                self.ev(c, n, fb::ev::TRANCHE_DONE, &[]);
                self.ev(c, n, fb::ev::DONE, &[]);
            }
            _ => {}
        }
    }

    pub fn params_req(&mut self, c: Cid, id: u32, op: u16, p: &Rc<RefCell<Params>>, a: &mut Args) {
        use proto::zwp_linux_buffer_params_v1::{error, ev, req};
        if op == req::DESTROY {
            return;
        }
        if p.borrow().used {
            return self.perr(c, id, error::ALREADY_USED, "parametreler zaten kullanıldı");
        }
        if op == req::ADD {
            let (fd, plane, offset, stride, hi, lo) = (a.fd(), a.uint(), a.uint(), a.uint(), a.uint(), a.uint());
            if plane >= 4 {
                return self.perr(c, id, error::PLANE_IDX, "düzlem sırası 4'ten küçük olmalı");
            }
            let mut p = p.borrow_mut();
            if p.planes[plane as usize].is_some() {
                drop(p);
                return self.perr(c, id, error::PLANE_SET, "düzlem iki kez verildi");
            }
            p.modifier = (hi as u64) << 32 | lo as u64;
            p.planes[plane as usize] = fd.map(|fd| DmabufPlane { fd, offset, stride });
            return;
        }
        let immed = op == req::CREATE_IMMED;
        let n = if immed { a.uint() } else { 0 };
        let (w, h, fourcc, flags) = (a.int(), a.int(), a.uint(), a.uint());
        let (planes, modifier) = {
            let mut p = p.borrow_mut();
            p.used = true;
            (std::mem::take(&mut p.planes), p.modifier)
        };
        let count = planes.iter().filter(|p| p.is_some()).count();
        if count == 0 || planes[..count].iter().any(|p| p.is_none()) {
            return self.perr(c, id, error::INCOMPLETE, "eksik düzlem");
        }
        if w <= 0 || h <= 0 {
            return self.perr(c, id, error::INVALID_DIMENSIONS, "geçersiz boyut");
        }
        let dma = Dmabuf { w, h, fourcc, modifier, planes: planes.into_iter().flatten().collect() };
        // Y_INVERT gibi bayraklar desteklenmiyor: yanlış çizmektense reddet.
        let tex = match &mut self.r.gpu {
            Some(g) if flags == 0 => g.import_dmabuf(&dma),
            Some(_) => Err(format!("desteklenmeyen bayraklar {flags:#x}")),
            None => Err("GPU yok".into()),
        };
        match tex {
            Ok(t) => {
                let obj = if immed {
                    n
                } else {
                    self.server_obj(c, &proto::wl_buffer::INTERFACE, 1, Obj::Inert)
                };
                let b = self.add_buffer(c, obj, w, h, BufKind::Dma(dma));
                if let Some(b) = self.bufs.get_mut(&b) {
                    b.tex = Some(t);
                }
                self.new_obj(c, obj, &proto::wl_buffer::INTERFACE, 1, Obj::Buffer(b));
                if !immed {
                    self.ev(c, id, ev::CREATED, &[Arg::NewId(obj)]);
                }
            }
            Err(e) => {
                warn!("dmabuf alınamadı (istemci {c}, {w}x{h}): {e}");
                if immed && self.r.gpu.is_none() {
                    // Çalışırken CPU'ya düşüldü: istemciyi öldürme, içeriksiz tampon ver.
                    let b = self.add_buffer(c, n, w, h, BufKind::Pixel(0xff00_0000));
                    self.new_obj(c, n, &proto::wl_buffer::INTERFACE, 1, Obj::Buffer(b));
                } else if immed {
                    self.perr(c, id, error::INVALID_WL_BUFFER, &e);
                } else {
                    self.ev(c, id, ev::FAILED, &[]);
                }
            }
        }
    }
}

/// CPU'dan okunabilen (doğrusal, tek düzlem) dmabuf'ı eşler.
pub fn map_linear(d: &Dmabuf) -> Option<Mmap> {
    let p = d.planes.first().filter(|_| d.modifier == MOD_LINEAR && d.planes.len() == 1)?;
    dma_cpu_format(d.fourcc)?;
    let len = p.offset as usize + p.stride as usize * d.h as usize;
    Mmap::map_ro(p.fd.as_raw_fd(), len, 0).ok()
}

pub type Feedback = (OwnedFd, u32, u64);

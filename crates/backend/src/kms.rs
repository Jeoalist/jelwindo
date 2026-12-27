//! KMS: çekirdek yapıları, bağlayıcı/CRTC keşfi, dumb tamponlar, atomic ve eski (legacy) kip ayarı.
//!
//! Yerleşimler ve ioctl numaraları `/usr/include/drm` ile karşılaştırılmıştır (bkz. testler).

use crate::shadow::{self, Shadow};
use crate::{BackendEvent, CursorImage, Frame, OutputInfo, Rect, edid, err, wait_fence};
use jw_sys::{Dmabuf, Mmap, ioctl, iow, iowr};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};

// ---- çekirdek arayüzü ----

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModeInfo {
    pub clock: u32,
    pub hdisplay: u16,
    pub hsync_start: u16,
    pub hsync_end: u16,
    pub htotal: u16,
    pub hskew: u16,
    pub vdisplay: u16,
    pub vsync_start: u16,
    pub vsync_end: u16,
    pub vtotal: u16,
    pub vscan: u16,
    pub vrefresh: u32,
    pub flags: u32,
    pub ty: u32,
    pub name: [u8; 32],
}

#[repr(C)]
#[derive(Default)]
struct CardRes {
    fbs: u64,
    crtcs: u64,
    connectors: u64,
    encoders: u64,
    count_fbs: u32,
    count_crtcs: u32,
    count_connectors: u32,
    count_encoders: u32,
    min_w: u32,
    max_w: u32,
    min_h: u32,
    max_h: u32,
}

#[repr(C)]
#[derive(Default)]
struct CrtcCmd {
    connectors: u64,
    count_connectors: u32,
    crtc_id: u32,
    fb_id: u32,
    x: u32,
    y: u32,
    gamma_size: u32,
    mode_valid: u32,
    mode: ModeInfo,
}

#[repr(C)]
#[derive(Default)]
struct GetPlane {
    plane_id: u32,
    crtc_id: u32,
    fb_id: u32,
    possible_crtcs: u32,
    gamma_size: u32,
    count_formats: u32,
    formats: u64,
}

#[repr(C)]
#[derive(Default)]
struct GetPlaneRes {
    planes: u64,
    count: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct GetEncoder {
    encoder_id: u32,
    encoder_type: u32,
    crtc_id: u32,
    possible_crtcs: u32,
    possible_clones: u32,
}

#[repr(C)]
#[derive(Default)]
struct GetConnector {
    encoders: u64,
    modes: u64,
    props: u64,
    prop_values: u64,
    count_modes: u32,
    count_props: u32,
    count_encoders: u32,
    encoder_id: u32,
    connector_id: u32,
    connector_type: u32,
    connector_type_id: u32,
    connection: u32,
    mm_w: u32,
    mm_h: u32,
    subpixel: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct GetProperty {
    values: u64,
    enum_blobs: u64,
    prop_id: u32,
    flags: u32,
    name: [u8; 32],
    count_values: u32,
    count_enum_blobs: u32,
}

#[repr(C)]
#[derive(Default)]
struct SetProperty {
    value: u64,
    prop_id: u32,
    connector_id: u32,
}

#[repr(C)]
#[derive(Default)]
struct ObjGetProps {
    props: u64,
    values: u64,
    count: u32,
    obj_id: u32,
    obj_type: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct GetBlob {
    blob_id: u32,
    length: u32,
    data: u64,
}

#[repr(C)]
#[derive(Default)]
struct CreateBlob {
    data: u64,
    length: u32,
    blob_id: u32,
}

#[repr(C)]
#[derive(Default)]
struct FbCmd2 {
    fb_id: u32,
    width: u32,
    height: u32,
    pixel_format: u32,
    flags: u32,
    handles: [u32; 4],
    pitches: [u32; 4],
    offsets: [u32; 4],
    modifier: [u64; 4],
}

#[repr(C)]
#[derive(Default)]
struct Cursor2 {
    flags: u32,
    crtc_id: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    handle: u32,
    hot_x: i32,
    hot_y: i32,
}

#[repr(C)]
#[derive(Default)]
struct PageFlip {
    crtc_id: u32,
    fb_id: u32,
    flags: u32,
    reserved: u32,
    user_data: u64,
}

#[repr(C)]
#[derive(Default)]
struct CreateDumb {
    height: u32,
    width: u32,
    bpp: u32,
    flags: u32,
    handle: u32,
    pitch: u32,
    size: u64,
}

#[repr(C)]
#[derive(Default)]
struct MapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}

#[repr(C)]
#[derive(Default)]
struct Atomic {
    flags: u32,
    count_objs: u32,
    objs: u64,
    count_props: u64,
    props: u64,
    values: u64,
    reserved: u64,
    user_data: u64,
}

#[repr(C)]
#[derive(Default)]
struct Cap {
    capability: u64,
    value: u64,
}

#[repr(C)]
#[derive(Default)]
struct PrimeHandle {
    handle: u32,
    flags: u32,
    fd: i32,
}

#[repr(C)]
#[derive(Default)]
struct GemClose {
    handle: u32,
    pad: u32,
}

const D: u8 = b'd';
const GEM_CLOSE: u64 = iow::<GemClose>(D, 0x09);
const GET_CAP: u64 = iowr::<Cap>(D, 0x0c);
const SET_CLIENT_CAP: u64 = iow::<Cap>(D, 0x0d);
const PRIME_FD_TO_HANDLE: u64 = iowr::<PrimeHandle>(D, 0x2e);
const GETRESOURCES: u64 = iowr::<CardRes>(D, 0xa0);
const SETCRTC: u64 = iowr::<CrtcCmd>(D, 0xa2);
const GETENCODER: u64 = iowr::<GetEncoder>(D, 0xa6);
const GETCONNECTOR: u64 = iowr::<GetConnector>(D, 0xa7);
const GETPROPERTY: u64 = iowr::<GetProperty>(D, 0xaa);
const SETPROPERTY: u64 = iowr::<SetProperty>(D, 0xab);
const GETPROPBLOB: u64 = iowr::<GetBlob>(D, 0xac);
const RMFB: u64 = iowr::<u32>(D, 0xaf);
const PAGE_FLIP: u64 = iowr::<PageFlip>(D, 0xb0);
const CREATE_DUMB: u64 = iowr::<CreateDumb>(D, 0xb2);
const MAP_DUMB: u64 = iowr::<MapDumb>(D, 0xb3);
const DESTROY_DUMB: u64 = iowr::<u32>(D, 0xb4);
const GETPLANERESOURCES: u64 = iowr::<GetPlaneRes>(D, 0xb5);
const GETPLANE: u64 = iowr::<GetPlane>(D, 0xb6);
const ADDFB2: u64 = iowr::<FbCmd2>(D, 0xb8);
const OBJ_GETPROPERTIES: u64 = iowr::<ObjGetProps>(D, 0xb9);
const CURSOR2: u64 = iowr::<Cursor2>(D, 0xbb);
const ATOMIC: u64 = iowr::<Atomic>(D, 0xbc);
const CREATEPROPBLOB: u64 = iowr::<CreateBlob>(D, 0xbd);
const DESTROYPROPBLOB: u64 = iowr::<u32>(D, 0xbe);

const CAP_DUMB_BUFFER: u64 = 1;
const CAP_TIMESTAMP_MONOTONIC: u64 = 6;
const CAP_CURSOR_WIDTH: u64 = 8;
const CAP_CURSOR_HEIGHT: u64 = 9;
const CAP_ADDFB2_MODIFIERS: u64 = 0x10;
const CLIENT_CAP_UNIVERSAL_PLANES: u64 = 2;
const CLIENT_CAP_ATOMIC: u64 = 3;

const OBJ_CRTC: u32 = 0xcccc_cccc;
const OBJ_CONNECTOR: u32 = 0xc0c0_c0c0;
const OBJ_PLANE: u32 = 0xeeee_eeee;

const FLIP_EVENT: u32 = 0x01;
const ATOMIC_TEST_ONLY: u32 = 0x0100;
const ATOMIC_NONBLOCK: u32 = 0x0200;
const ATOMIC_ALLOW_MODESET: u32 = 0x0400;
const FB_MODIFIERS: u32 = 2;
const CURSOR_BO: u32 = 1;
const CURSOR_MOVE: u32 = 2;
const MODE_TYPE_PREFERRED: u32 = 1 << 3;
const MODE_FLAG_INTERLACE: u32 = 1 << 4;
const MODE_FLAG_DBLSCAN: u32 = 1 << 5;
const EVENT_FLIP_COMPLETE: u32 = 2;
const DPMS_OFF: u64 = 3;

const FOURCC_XR24: u32 = u32::from_le_bytes(*b"XR24");
const MOD_LINEAR: u64 = 0;
pub const MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;

const FENCE_TIMEOUT_MS: i32 = 1000;

/// Güvenli sarmalayıcı: tüm işaretçi alanları çağıranın yaşayan tamponlarını gösterir.
fn io<T>(fd: &File, req: u64, arg: &mut T) -> io::Result<i32> {
    unsafe { ioctl(fd.as_raw_fd(), req, arg) }
}

fn ptr<T>(v: &mut [T]) -> u64 {
    if v.is_empty() { 0 } else { v.as_mut_ptr() as u64 }
}

fn cstr(b: &[u8]) -> String {
    String::from_utf8_lossy(b.split(|&c| c == 0).next().unwrap_or(&[])).into_owned()
}

type Props = HashMap<String, (u32, u64)>;

impl ModeInfo {
    pub fn refresh_mhz(&self) -> i32 {
        let total = self.htotal as u64 * self.vtotal as u64;
        if total == 0 {
            return 0;
        }
        let mut r = (self.clock as u64 * 1_000_000 + total / 2) / total;
        if self.flags & MODE_FLAG_INTERLACE != 0 {
            r *= 2;
        }
        if self.flags & MODE_FLAG_DBLSCAN != 0 {
            r /= 2;
        }
        if self.vscan > 1 {
            r /= self.vscan as u64;
        }
        r as i32
    }
}

/// Tercihe uyan modu seçer: önce ada özel kural, sonra "*"; uyan yoksa ekranın yeğlediği mod.
pub fn pick_mode(modes: &[ModeInfo], name: &str, prefs: &[(String, i32, i32, i32)]) -> Option<ModeInfo> {
    let pref = prefs.iter().find(|p| p.0 == name).or_else(|| prefs.iter().find(|p| p.0 == "*"));
    if let Some(&(_, w, h, mhz)) = pref {
        // Hz olarak verilmiş değerleri de kabul et.
        let mhz = if (1..1000).contains(&mhz) { mhz * 1000 } else { mhz };
        let same = modes.iter().filter(|m| (m.hdisplay as i32, m.vdisplay as i32) == (w, h));
        let best = if mhz <= 0 {
            same.max_by_key(|m| m.refresh_mhz())
        } else {
            same.min_by_key(|m| (m.refresh_mhz() - mhz).abs())
        };
        if best.is_some() {
            return best.copied();
        }
        if w > 0 {
            eprintln!("jw-backend: {name}: {w}x{h} modu yok, yeğlenen mod kullanılıyor");
        }
    }
    modes.iter().find(|m| m.ty & MODE_TYPE_PREFERRED != 0).or(modes.first()).copied()
}

/// Bağlayıcı → CRTC eşlemesi (iki parçalı eşleme). Girdi: (şu anki CRTC sırası, olası CRTC maskesi).
pub fn assign_crtcs(conns: &[(Option<usize>, u32)], n_crtcs: usize) -> Vec<Option<usize>> {
    fn place(i: usize, conns: &[(Option<usize>, u32)], owner: &mut [Option<usize>], seen: &mut u32) -> bool {
        let (cur, mask) = conns[i];
        // Şu anki CRTC önce denenir: gereksiz mod değişimi ve titreme olmaz.
        for c in cur.into_iter().chain(0..owner.len()) {
            if c >= owner.len() || mask & (1 << c) == 0 || *seen & (1 << c) != 0 {
                continue;
            }
            *seen |= 1 << c;
            if owner[c].is_none_or(|o| place(o, conns, owner, seen)) {
                owner[c] = Some(i);
                return true;
            }
        }
        false
    }
    let mut owner = vec![None; n_crtcs.min(32)];
    for i in 0..conns.len() {
        place(i, conns, &mut owner, &mut 0);
    }
    (0..conns.len()).map(|i| owner.iter().position(|o| *o == Some(i))).collect()
}

/// IN_FORMATS blob'u → (fourcc, modifier'lar).
pub fn parse_in_formats(b: &[u8]) -> Option<Vec<(u32, Vec<u64>)>> {
    let u32_at = |o: usize| Some(u32::from_ne_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?));
    let u64_at = |o: usize| Some(u64::from_ne_bytes(b.get(o..o.checked_add(8)?)?.try_into().ok()?));
    let (nf, of, nm, om) = (u32_at(8)? as usize, u32_at(12)? as usize, u32_at(16)? as usize, u32_at(20)? as usize);
    if nf > b.len() / 4 || nm > b.len() / 24 {
        return None;
    }
    let mut out: Vec<(u32, Vec<u64>)> = (0..nf).map(|i| Some((u32_at(of + i * 4)?, vec![]))).collect::<Option<_>>()?;
    for i in 0..nm {
        let o = om + i * 24;
        let (mask, offset, modifier) = (u64_at(o)?, u32_at(o + 8)? as usize, u64_at(o + 16)?);
        for bit in (0..64).filter(|b| mask >> b & 1 != 0) {
            if let Some(f) = out.get_mut(offset + bit) {
                f.1.push(modifier);
            }
        }
    }
    out.retain(|f| !f.1.is_empty());
    Some(out)
}

fn connector_name(ty: u32, id: u32) -> String {
    const NAMES: [&str; 21] = [
        "Unknown", "VGA", "DVI-I", "DVI-D", "DVI-A", "Composite", "SVIDEO", "LVDS", "Component", "DIN", "DP",
        "HDMI-A", "HDMI-B", "TV", "eDP", "Virtual", "DSI", "DPI", "Writeback", "SPI", "USB",
    ];
    format!("{}-{id}", NAMES.get(ty as usize).unwrap_or(&"Unknown"))
}

// ---- aygıt ----

struct Dumb {
    handle: u32,
    fb: u32,
    pitch: usize,
    map: Mmap,
    /// Gölgeden henüz kopyalanmamış alanlar.
    dirty: Vec<Rect>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Src {
    Dumb(usize),
    Fb(u32),
}

struct Plane {
    id: u32,
    /// 0 overlay, 1 birincil, 2 imleç
    ty: u64,
    possible_crtcs: u32,
    props: Props,
    formats: Vec<(u32, Vec<u64>)>,
}

struct Connector {
    id: u32,
    name: String,
    connected: bool,
    mm: (u32, u32),
    crtc_mask: u32,
    /// Şu anki CRTC kimliği (0 = yok).
    crtc: u32,
    modes: Vec<ModeInfo>,
    props: Props,
}

struct Output {
    uid: u32,
    conn: u32,
    conn_props: Props,
    crtc: u32,
    crtc_props: Props,
    /// `Card::planes` sırası.
    plane: usize,
    mode: ModeInfo,
    needs_modeset: bool,
    /// Ekrandaki son içerik yeniden gösterilmemeli; sunucunun ilk karesiyle kalkar.
    stale: bool,
    dumbs: Vec<Dumb>,
    shadow: Option<Shadow>,
    front: Option<Src>,
    pending: Option<Src>,
    /// Beklenen flip olayının user_data değeri.
    token: u64,
    seq: u32,
}

impl Output {
    fn size(&self) -> (i32, i32) {
        (self.mode.hdisplay as i32, self.mode.vdisplay as i32)
    }
    fn last(&self) -> Option<Src> {
        self.pending.or(self.front)
    }
    /// Sunucudan yeni kare beklemeden yeniden yakılabilecek içerik.
    fn reusable(&self) -> Option<Src> {
        self.last().filter(|_| !self.stale)
    }
    fn uses(&self, s: Src) -> bool {
        self.front == Some(s) || self.pending == Some(s)
    }
}

struct Fb {
    w: i32,
    h: i32,
    /// Silinmesi istendi ama hâlâ ekranda.
    doomed: bool,
}

struct Cursor {
    size: (u32, u32),
    bos: Vec<(u32, usize, Mmap)>,
    cur: usize,
    visible: bool,
    hot: (i32, i32),
    /// (çıktı, x, y)
    pos: (usize, i32, i32),
    /// İmlecin şu an gösterildiği CRTC.
    on: Option<u32>,
    ok: bool,
}

pub struct Card {
    file: File,
    atomic: bool,
    modifiers: bool,
    monotonic: bool,
    /// GBM bizimle aynı dosya tanımını kullanıyorsa GEM tutamaçları ortaktır; kapatmak onu bozar.
    pub shared_handles: bool,
    crtcs: Vec<u32>,
    connector_ids: Vec<u32>,
    planes: Vec<Plane>,
    prop_names: HashMap<u32, String>,
    prefs: Vec<(String, i32, i32, i32)>,
    outputs: Vec<Output>,
    infos: Vec<OutputInfo>,
    fbs: HashMap<u32, Fb>,
    cursor: Cursor,
    active: bool,
    dpms: bool,
    next_uid: u32,
    events: Vec<BackendEvent>,
}

impl Card {
    /// Kaynakları keşfeder; ekranda hiçbir şeyi değiştirmez.
    pub fn new(fd: OwnedFd, prefs: &[(String, i32, i32, i32)]) -> io::Result<Card> {
        let file = File::from(fd);
        let cap = |c: u64| {
            let mut a = Cap { capability: c, value: 0 };
            io(&file, GET_CAP, &mut a).map(|_| a.value).unwrap_or(0)
        };
        let client = |c: u64| io(&file, SET_CLIENT_CAP, &mut Cap { capability: c, value: 1 }).is_ok();
        client(CLIENT_CAP_UNIVERSAL_PLANES);
        let atomic = std::env::var_os("JW_NO_ATOMIC").is_none() && client(CLIENT_CAP_ATOMIC);
        let or64 = |v: u64| if (1..=1024).contains(&v) { v as u32 } else { 64 };
        let size = (or64(cap(CAP_CURSOR_WIDTH)), or64(cap(CAP_CURSOR_HEIGHT)));
        if cap(CAP_DUMB_BUFFER) == 0 {
            eprintln!("jw-backend: sürücü dumb tampon desteklemiyor; CPU yolu çalışmaz");
        }
        let mut card = Card {
            atomic,
            modifiers: cap(CAP_ADDFB2_MODIFIERS) == 1,
            monotonic: cap(CAP_TIMESTAMP_MONOTONIC) == 1,
            shared_handles: false,
            crtcs: vec![],
            connector_ids: vec![],
            planes: vec![],
            prop_names: HashMap::new(),
            prefs: prefs.to_vec(),
            outputs: vec![],
            infos: vec![],
            fbs: HashMap::new(),
            cursor: Cursor { size, bos: vec![], cur: 0, visible: false, hot: (0, 0), pos: (0, 0, 0), on: None, ok: true },
            active: true,
            dpms: true,
            next_uid: 1,
            events: vec![],
            file,
        };
        card.load_resources()?;
        card.load_planes()?;
        Ok(card)
    }

    /// Günlük için tek satır.
    pub fn describe(&self) -> String {
        format!(
            "{} KMS, modifier {}, donanım imleci {}x{}, {} CRTC",
            if self.atomic { "atomic" } else { "legacy" },
            if self.modifiers { "var" } else { "yok" },
            self.cursor.size.0,
            self.cursor.size.1,
            self.crtcs.len()
        )
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }
    pub fn infos(&self) -> &[OutputInfo] {
        &self.infos
    }

    fn load_resources(&mut self) -> io::Result<()> {
        loop {
            let mut r = CardRes::default();
            io(&self.file, GETRESOURCES, &mut r)?;
            let mut crtcs = vec![0u32; r.count_crtcs as usize];
            let mut conns = vec![0u32; r.count_connectors as usize];
            let mut q = CardRes {
                crtcs: ptr(&mut crtcs),
                connectors: ptr(&mut conns),
                count_crtcs: r.count_crtcs,
                count_connectors: r.count_connectors,
                ..Default::default()
            };
            io(&self.file, GETRESOURCES, &mut q)?;
            // İki sorgu arasında MST bağlayıcısı eklenmiş olabilir.
            if q.count_crtcs as usize > crtcs.len() || q.count_connectors as usize > conns.len() {
                continue;
            }
            crtcs.truncate(q.count_crtcs as usize);
            conns.truncate(q.count_connectors as usize);
            (self.crtcs, self.connector_ids) = (crtcs, conns);
            return Ok(());
        }
    }

    fn load_planes(&mut self) -> io::Result<()> {
        let mut r = GetPlaneRes::default();
        io(&self.file, GETPLANERESOURCES, &mut r)?;
        let mut ids = vec![0u32; r.count as usize];
        r.planes = ptr(&mut ids);
        io(&self.file, GETPLANERESOURCES, &mut r)?;
        ids.truncate(r.count as usize);
        for id in ids {
            let mut p = GetPlane { plane_id: id, ..Default::default() };
            io(&self.file, GETPLANE, &mut p)?;
            let mut formats = vec![0u32; p.count_formats as usize];
            p.formats = ptr(&mut formats);
            io(&self.file, GETPLANE, &mut p)?;
            formats.truncate(p.count_formats as usize);
            let props = self.props(id, OBJ_PLANE)?;
            let with_mods = match props.get("IN_FORMATS") {
                Some(&(_, blob)) if blob != 0 && self.modifiers => self.blob(blob as u32).ok().and_then(|b| parse_in_formats(&b)),
                _ => None,
            };
            self.planes.push(Plane {
                id,
                ty: props.get("type").map_or(0, |p| p.1),
                possible_crtcs: p.possible_crtcs,
                formats: with_mods.unwrap_or_else(|| formats.into_iter().map(|f| (f, vec![MOD_INVALID])).collect()),
                props,
            });
        }
        Ok(())
    }

    fn props(&mut self, obj_id: u32, obj_type: u32) -> io::Result<Props> {
        let (mut ids, mut vals);
        loop {
            let mut a = ObjGetProps { obj_id, obj_type, ..Default::default() };
            io(&self.file, OBJ_GETPROPERTIES, &mut a)?;
            let n = a.count as usize;
            (ids, vals) = (vec![0u32; n], vec![0u64; n]);
            (a.props, a.values) = (ptr(&mut ids), ptr(&mut vals));
            io(&self.file, OBJ_GETPROPERTIES, &mut a)?;
            if a.count as usize <= n {
                ids.truncate(a.count as usize);
                break;
            }
        }
        let mut out = Props::new();
        for (id, v) in ids.into_iter().zip(vals) {
            let name = match self.prop_names.get(&id) {
                Some(n) => n.clone(),
                None => {
                    let mut p = GetProperty { prop_id: id, ..Default::default() };
                    io(&self.file, GETPROPERTY, &mut p)?;
                    let n = cstr(&p.name);
                    self.prop_names.insert(id, n.clone());
                    n
                }
            };
            out.insert(name, (id, v));
        }
        Ok(out)
    }

    fn blob(&self, id: u32) -> io::Result<Vec<u8>> {
        let mut b = GetBlob { blob_id: id, ..Default::default() };
        io(&self.file, GETPROPBLOB, &mut b)?;
        let mut data = vec![0u8; b.length as usize];
        b.data = ptr(&mut data);
        io(&self.file, GETPROPBLOB, &mut b)?;
        data.truncate(b.length as usize);
        Ok(data)
    }

    fn create_blob(&self, data: &[u8]) -> io::Result<u32> {
        let mut b = CreateBlob { data: data.as_ptr() as u64, length: data.len() as u32, blob_id: 0 };
        io(&self.file, CREATEPROPBLOB, &mut b)?;
        Ok(b.blob_id)
    }

    fn destroy_blob(&self, mut id: u32) {
        if id != 0 {
            let _ = io(&self.file, DESTROYPROPBLOB, &mut id);
        }
    }

    /// `probe`: çekirdeğe bağlantıyı yeniden yoklat (yavaş olabilir; yalnızca DRM master iken etkili).
    fn connector(&mut self, id: u32, probe: bool) -> io::Result<Connector> {
        let mut dummy = [ModeInfo::default()];
        let mut c = GetConnector { connector_id: id, ..Default::default() };
        if !probe {
            // Sıfırdan farklı sayaç, yoklamayı engeller (libdrm: drmModeGetConnectorCurrent).
            (c.count_modes, c.modes) = (1, ptr(&mut dummy));
        }
        io(&self.file, GETCONNECTOR, &mut c)?;
        let (mut modes, mut encoders);
        loop {
            modes = vec![ModeInfo::default(); c.count_modes.max(1) as usize];
            encoders = vec![0u32; c.count_encoders as usize];
            let mut q = GetConnector {
                connector_id: id,
                modes: ptr(&mut modes),
                encoders: ptr(&mut encoders),
                count_modes: modes.len() as u32,
                count_encoders: encoders.len() as u32,
                ..Default::default()
            };
            io(&self.file, GETCONNECTOR, &mut q)?;
            c = q;
            if c.count_modes as usize <= modes.len() && c.count_encoders as usize <= encoders.len() {
                modes.truncate(c.count_modes as usize);
                encoders.truncate(c.count_encoders as usize);
                break;
            }
        }
        let (mut mask, mut crtc) = (0, 0);
        for e in encoders {
            let mut g = GetEncoder { encoder_id: e, ..Default::default() };
            if io(&self.file, GETENCODER, &mut g).is_ok() {
                mask |= g.possible_crtcs;
                if e == c.encoder_id {
                    crtc = g.crtc_id;
                }
            }
        }
        let props = self.props(id, OBJ_CONNECTOR)?;
        if let Some(p) = props.get("CRTC_ID") {
            crtc = p.1 as u32;
        }
        Ok(Connector {
            id,
            name: connector_name(c.connector_type, c.connector_type_id),
            // 1 = bağlı. "Bilinmiyor" (3) bağlı sayılmaz.
            connected: c.connection == 1 && props.get("non-desktop").is_none_or(|p| p.1 == 0),
            mm: (c.mm_w, c.mm_h),
            crtc_mask: mask,
            crtc,
            modes,
            props,
        })
    }

    pub fn set_preferences(&mut self, prefs: &[(String, i32, i32, i32)]) {
        self.prefs = prefs.to_vec();
    }

    /// Bağlayıcıları tarar ve çıktı listesini yeniler. true = liste değişti.
    pub fn scan(&mut self, probe: bool) -> io::Result<bool> {
        self.load_resources()?;
        let mut conns = Vec::new();
        for id in self.connector_ids.clone() {
            // MST bağlayıcısı arada yok olabilir.
            if let Ok(c) = self.connector(id, probe) {
                if c.connected && !c.modes.is_empty() {
                    conns.push(c);
                }
            }
        }
        let want: Vec<_> = conns
            .iter()
            .map(|c| {
                let cur = self.outputs.iter().find(|o| o.conn == c.id).map_or(c.crtc, |o| o.crtc);
                (self.crtcs.iter().position(|&x| x == cur), c.crtc_mask)
            })
            .collect();
        let map = assign_crtcs(&want, self.crtcs.len());
        let mut old = std::mem::take(&mut self.outputs);
        let old_infos = std::mem::take(&mut self.infos);
        let mut used_planes = HashSet::new();
        for (c, slot) in conns.into_iter().zip(map) {
            let Some(slot) = slot else {
                eprintln!("jw-backend: {} için boş CRTC yok", c.name);
                continue;
            };
            let crtc = self.crtcs[slot];
            let Some(plane) = (0..self.planes.len()).find(|&i| {
                let p = &self.planes[i];
                p.ty == 1 && p.possible_crtcs & (1 << slot) != 0 && !used_planes.contains(&i)
            }) else {
                eprintln!("jw-backend: {} için birincil düzlem yok", c.name);
                continue;
            };
            let Some(mode) = pick_mode(&c.modes, &c.name, &self.prefs) else { continue };
            used_planes.insert(plane);
            let id = match c.props.get("EDID") {
                Some(&(_, b)) if b != 0 => self.blob(b as u32).ok().and_then(|b| edid::parse(&b)).unwrap_or_default(),
                _ => Default::default(),
            };
            let mm = if c.mm.0 > 0 { (c.mm.0 as i32, c.mm.1 as i32) } else { (id.mm_w, id.mm_h) };
            self.infos.push(OutputInfo {
                name: c.name,
                make: id.make,
                model: id.model,
                w: mode.hdisplay as i32,
                h: mode.vdisplay as i32,
                refresh_mhz: mode.refresh_mhz(),
                mm_w: mm.0,
                mm_h: mm.1,
                modes: c.modes.iter().map(|m| (m.hdisplay as i32, m.vdisplay as i32, m.refresh_mhz())).collect(),
            });
            // DP bağlantısı bozulduysa (link-status = BAD) mod aynı kalsa da yeniden kurulmalıdır.
            let bad_link = c.props.get("link-status").is_some_and(|p| p.1 == 1);
            let crtc_props = self.props(crtc, OBJ_CRTC)?;
            let kept = old.iter().position(|o| o.conn == c.id && o.crtc == crtc && o.mode == mode && o.plane == plane);
            self.outputs.push(match kept {
                Some(i) => {
                    let mut o = old.remove(i);
                    o.conn_props = c.props;
                    o.needs_modeset |= bad_link;
                    o
                }
                None => {
                    self.next_uid += 1;
                    Output {
                        uid: self.next_uid,
                        conn: c.id,
                        conn_props: c.props,
                        crtc,
                        crtc_props,
                        plane,
                        mode,
                        needs_modeset: true,
                        stale: false,
                        dumbs: vec![],
                        shadow: None,
                        front: None,
                        pending: None,
                        token: 0,
                        seq: 0,
                    }
                }
            });
        }
        // Eski çıktıların tamponları ancak CRTC'leri kapandıktan sonra silinebilir.
        if self.active && (!old.is_empty() || self.outputs.iter().any(|o| o.needs_modeset)) {
            self.reconcile();
        }
        for o in old {
            self.free_dumbs(o.dumbs);
        }
        self.reap();
        self.cursor.on = None;
        self.show_cursor();
        self.relight();
        Ok(self.infos != old_infos)
    }

    /// Önceki oturumdan ya da düzenden kalan, artık istemediğimiz her şeyi kapatır.
    fn reconcile(&mut self) {
        let wanted: HashSet<u32> = self.outputs.iter().map(|o| o.crtc).collect();
        if !self.atomic {
            for &id in self.crtcs.iter().filter(|c| !wanted.contains(c)) {
                let _ = io(&self.file, SETCRTC, &mut CrtcCmd { crtc_id: id, ..Default::default() });
            }
            return;
        }
        let mut req = Vec::new();
        let mut off: HashSet<u32> = HashSet::new();
        let mut attached = Vec::new();
        for id in self.connector_ids.clone() {
            let Ok(p) = self.props(id, OBJ_CONNECTOR) else { continue };
            let Some(&(prop, cur)) = p.get("CRTC_ID") else { continue };
            if cur != 0 {
                attached.push((id, prop, cur as u32));
                if !self.outputs.iter().any(|o| o.conn == id && o.crtc == cur as u32) {
                    off.insert(cur as u32);
                }
            }
        }
        for id in self.crtcs.clone() {
            let Ok(p) = self.props(id, OBJ_CRTC) else { continue };
            let on = p.get("MODE_ID").is_some_and(|m| m.1 != 0);
            if on && !wanted.contains(&id) {
                off.insert(id);
            }
            if off.contains(&id) {
                set(&mut req, id, &p, "ACTIVE", 0);
                set(&mut req, id, &p, "MODE_ID", 0);
            }
        }
        req.extend(attached.iter().filter(|a| off.contains(&a.2)).map(|a| (a.0, a.1, 0)));
        for (i, id) in self.planes.iter().map(|p| p.id).enumerate().collect::<Vec<_>>() {
            let Ok(p) = self.props(id, OBJ_PLANE) else { continue };
            let cur = p.get("CRTC_ID").map_or(0, |c| c.1 as u32);
            let ours = self.outputs.iter().any(|o| o.plane == i && o.crtc == cur);
            if cur != 0 && (!ours || off.contains(&cur)) {
                set(&mut req, id, &p, "FB_ID", 0);
                set(&mut req, id, &p, "CRTC_ID", 0);
            }
        }
        for o in self.outputs.iter_mut().filter(|o| off.contains(&o.crtc)) {
            o.needs_modeset = true;
        }
        if !req.is_empty() {
            if let Err(e) = self.atomic(req, ATOMIC_ALLOW_MODESET, 0) {
                eprintln!("jw-backend: eski ekran düzeni kapatılamadı: {e}");
            }
        }
    }

    /// Mod kurulması gereken ve içeriği bilinen çıktıları hemen yakar.
    fn relight(&mut self) {
        if !self.active || !self.dpms {
            return;
        }
        for i in 0..self.outputs.len() {
            let o = &self.outputs[i];
            if let (true, Some(src)) = (o.needs_modeset, o.reusable()) {
                if let Err(e) = self.show(i, src, None, &[]) {
                    eprintln!("jw-backend: {} yeniden kurulamadı: {e}", self.infos[i].name);
                    // Flip olayı gelmeyecek; sunucu beklemede kalmasın, sonraki kare yeniden dener.
                    self.events.push(BackendEvent::Presented { output: i, time_ns: jw_sys::now_ns(), seq: 0 });
                }
            }
        }
    }

    // ---- oturum ve güç ----

    /// DRM master kaybedildi/kaybedilmek üzere. false = zaten duraklatılmıştı.
    pub fn pause(&mut self) -> bool {
        std::mem::replace(&mut self.active, false)
    }

    pub fn resume(&mut self) -> bool {
        self.active = true;
        for o in &mut self.outputs {
            o.needs_modeset = true;
            // Duraklama sırasında flip olayı kaybolmuş olabilir.
            o.front = o.last();
            o.pending = None;
        }
        let changed = self.scan(true).unwrap_or_else(|e| {
            eprintln!("jw-backend: ekranlar taranamadı: {e}");
            false
        });
        // İçeriği olmayan çıktılar için sunucuyu uyandır.
        self.wake_blank();
        changed
    }

    fn wake_blank(&mut self) {
        for i in 0..self.outputs.len() {
            if self.outputs[i].reusable().is_none() {
                self.events.push(BackendEvent::Presented { output: i, time_ns: jw_sys::now_ns(), seq: 0 });
            }
        }
    }

    pub fn forget_frames(&mut self) {
        self.outputs.iter_mut().for_each(|o| o.stale = true);
    }

    pub fn set_dpms(&mut self, on: bool) {
        if self.dpms == on {
            return;
        }
        self.dpms = on;
        if !self.active {
            return; // resume() uygular
        }
        if on {
            self.outputs.iter_mut().for_each(|o| o.needs_modeset = true);
            self.relight();
            self.wake_blank();
            return;
        }
        for i in 0..self.outputs.len() {
            let o = &mut self.outputs[i];
            let r = if self.atomic {
                // Engelleyen commit, bekleyen flip'in bitmesini de bekler.
                let mut req = Vec::new();
                set(&mut req, o.crtc, &o.crtc_props, "ACTIVE", 0);
                self.atomic(req, ATOMIC_ALLOW_MODESET, 0)
            } else {
                self.set_connector_dpms(i, DPMS_OFF)
            };
            if let Err(e) = r {
                eprintln!("jw-backend: ekran kapatılamadı: {e}");
            }
        }
    }

    fn set_connector_dpms(&self, i: usize, value: u64) -> io::Result<()> {
        let o = &self.outputs[i];
        let Some(&(prop_id, _)) = o.conn_props.get("DPMS") else { return Ok(()) };
        io(&self.file, SETPROPERTY, &mut SetProperty { value, prop_id, connector_id: o.conn }).map(drop)
    }

    // ---- gösterme ----

    fn atomic(&self, mut req: Vec<(u32, u32, u64)>, flags: u32, user_data: u64) -> io::Result<()> {
        req.sort_by_key(|r| (r.0, r.1));
        let (mut objs, mut counts): (Vec<u32>, Vec<u32>) = (vec![], vec![]);
        for r in &req {
            if objs.last() == Some(&r.0) {
                *counts.last_mut().unwrap() += 1;
            } else {
                objs.push(r.0);
                counts.push(1);
            }
        }
        let mut props: Vec<u32> = req.iter().map(|r| r.1).collect();
        let mut values: Vec<u64> = req.iter().map(|r| r.2).collect();
        let mut a = Atomic {
            flags,
            count_objs: objs.len() as u32,
            objs: ptr(&mut objs),
            count_props: ptr(&mut counts),
            props: ptr(&mut props),
            values: ptr(&mut values),
            reserved: 0,
            user_data,
        };
        io(&self.file, ATOMIC, &mut a).map(drop)
    }

    fn fb_id(&self, i: usize, src: Src) -> u32 {
        match src {
            Src::Fb(f) => f,
            Src::Dumb(d) => self.outputs[i].dumbs[d].fb,
        }
    }

    /// Birincil düzlemin tam ekran durumu.
    fn plane_state(&self, i: usize, fb: u32) -> Vec<(u32, u32, u64)> {
        let o = &self.outputs[i];
        let p = &self.planes[o.plane];
        let (w, h) = (o.mode.hdisplay as u64, o.mode.vdisplay as u64);
        let mut req = Vec::new();
        for (name, v) in [
            ("FB_ID", fb as u64),
            ("CRTC_ID", o.crtc as u64),
            ("SRC_X", 0),
            ("SRC_Y", 0),
            ("SRC_W", w << 16),
            ("SRC_H", h << 16),
            ("CRTC_X", 0),
            ("CRTC_Y", 0),
            ("CRTC_W", w),
            ("CRTC_H", h),
        ] {
            set(&mut req, p.id, &p.props, name, v);
        }
        req
    }

    fn atomic_show(&self, i: usize, fb: u32, fence: Option<&OwnedFd>, damage: &[Rect], modeset: bool, token: u64) -> io::Result<()> {
        let o = &self.outputs[i];
        let p = &self.planes[o.plane];
        let mut req = self.plane_state(i, fb);
        if let Some(f) = fence {
            // Özellik yoksa çit show() içinde beklenmiştir.
            set(&mut req, p.id, &p.props, "IN_FENCE_FD", f.as_raw_fd() as i64 as u64);
        }
        if !modeset {
            let mut clips = 0;
            if !damage.is_empty() && p.props.contains_key("FB_DAMAGE_CLIPS") {
                // struct drm_mode_rect { s32 x1, y1, x2, y2 }
                let b: Vec<u8> =
                    damage.iter().flat_map(|r| [r.x, r.y, r.x + r.w, r.y + r.h]).flat_map(i32::to_ne_bytes).collect();
                clips = self.create_blob(&b).unwrap_or(0);
                set(&mut req, p.id, &p.props, "FB_DAMAGE_CLIPS", clips as u64);
            }
            let r = self.atomic(req.clone(), FLIP_EVENT | ATOMIC_NONBLOCK, token).or_else(|e| {
                // Araya giren bir imleç güncellemesi CRTC'yi meşgul tutabilir; o zaman bekleyerek uygula.
                if e.raw_os_error() == Some(16) { self.atomic(req, FLIP_EVENT, token) } else { Err(e) }
            });
            self.destroy_blob(clips);
            return r;
        }
        let m = o.mode;
        // ModeInfo dolgusuz 68 baytlık düz veridir (boyut testte doğrulanır).
        let bytes = unsafe { std::slice::from_raw_parts((&raw const m).cast::<u8>(), size_of::<ModeInfo>()) };
        let blob = self.create_blob(bytes)?;
        set(&mut req, o.conn, &o.conn_props, "CRTC_ID", o.crtc as u64);
        set(&mut req, o.crtc, &o.crtc_props, "MODE_ID", blob as u64);
        set(&mut req, o.crtc, &o.crtc_props, "ACTIVE", 1);
        let mut full = req.clone();
        // Önceki compositor'ın renk/HDR/VRR ayarlarını temizle.
        for name in ["GAMMA_LUT", "DEGAMMA_LUT", "CTM", "VRR_ENABLED"] {
            set(&mut full, o.crtc, &o.crtc_props, name, 0);
        }
        for name in ["HDR_OUTPUT_METADATA", "Colorspace", "link-status"] {
            set(&mut full, o.conn, &o.conn_props, name, 0);
        }
        let flags = ATOMIC_ALLOW_MODESET | FLIP_EVENT;
        let r = self.atomic(full, flags, token).or_else(|_| self.atomic(req, flags, token));
        self.destroy_blob(blob);
        r
    }

    /// true = flip olayı gelecek, false = olay üretilmeyecek (SETCRTC).
    fn legacy_show(&self, i: usize, fb: u32, modeset: bool, token: u64) -> io::Result<bool> {
        let o = &self.outputs[i];
        if !modeset {
            let mut f = PageFlip { crtc_id: o.crtc, fb_id: fb, flags: FLIP_EVENT, reserved: 0, user_data: token };
            return io(&self.file, PAGE_FLIP, &mut f).map(|_| true);
        }
        let mut conn = [o.conn];
        let mut c = CrtcCmd {
            connectors: ptr(&mut conn),
            count_connectors: 1,
            crtc_id: o.crtc,
            fb_id: fb,
            mode_valid: 1,
            mode: o.mode,
            ..Default::default()
        };
        io(&self.file, SETCRTC, &mut c)?;
        let _ = self.set_connector_dpms(i, 0);
        Ok(false)
    }

    fn show(&mut self, i: usize, src: Src, fence: Option<OwnedFd>, damage: &[Rect]) -> io::Result<()> {
        let fb = self.fb_id(i, src);
        let o = &mut self.outputs[i];
        o.seq = o.seq.wrapping_add(1);
        let token = (o.uid as u64) << 32 | o.seq as u64;
        let mut modeset = o.needs_modeset;
        let kernel_fence = self.atomic && self.planes[o.plane].props.contains_key("IN_FENCE_FD");
        if let Some(f) = fence.as_ref().filter(|_| !kernel_fence) {
            wait_fence(f, FENCE_TIMEOUT_MS)?;
        }
        let try_show = |modeset: bool| {
            if self.atomic {
                self.atomic_show(i, fb, fence.as_ref(), damage, modeset, token).map(|_| true)
            } else {
                self.legacy_show(i, fb, modeset, token)
            }
        };
        let mut r = try_show(modeset);
        // Biçim/modifier değişimi (CPU ↔ GPU yolu) sıradan flip'le reddedilebilir.
        if r.is_err() && !modeset {
            modeset = true;
            r = try_show(true);
        }
        let has_event = r?;
        let o = &mut self.outputs[i];
        o.needs_modeset = false;
        o.stale = false;
        if o.pending.is_some() {
            o.front = o.pending; // yalnızca DPMS/oturum dönüşünde
        }
        if has_event {
            o.pending = Some(src);
            o.token = token;
        } else {
            (o.front, o.pending, o.token) = (Some(src), None, 0);
            let seq = o.seq;
            self.events.push(BackendEvent::Presented { output: i, time_ns: jw_sys::now_ns(), seq });
            self.reap();
        }
        if modeset {
            self.cursor.on = None;
            self.show_cursor();
        }
        Ok(())
    }

    fn ready(&self, i: usize) -> bool {
        self.active && self.dpms && self.outputs.get(i).is_some_and(|o| o.pending.is_none())
    }

    /// DRM fd'si okunabilir.
    pub fn read_events(&mut self) -> io::Result<()> {
        let mut buf = [0u8; 4096];
        loop {
            let n = match self.file.read(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            for (token, sec, usec, seq) in parse_events(&buf[..n]) {
                self.flip_done(token, sec, usec, seq);
            }
        }
    }

    fn flip_done(&mut self, token: u64, sec: u32, usec: u32, seq: u32) {
        let Some(i) = self.outputs.iter().position(|o| o.pending.is_some() && o.token == token) else { return };
        let o = &mut self.outputs[i];
        o.front = o.pending.take();
        let ts = sec as u64 * 1_000_000_000 + usec as u64 * 1000;
        let time_ns = if self.monotonic && ts != 0 { ts } else { jw_sys::now_ns() };
        self.events.push(BackendEvent::Presented { output: i, time_ns, seq });
        self.reap();
    }

    pub fn has_events(&self) -> bool {
        !self.events.is_empty()
    }
    pub fn take_events(&mut self, out: &mut Vec<BackendEvent>) {
        // Liste değiştiyse eski sıraları gösteren olaylar elenir.
        let n = self.outputs.len();
        out.extend(self.events.drain(..).filter(|e| !matches!(e, BackendEvent::Presented { output, .. } if *output >= n)));
    }

    // ---- CPU yolu ----

    fn create_dumb(&self, w: u32, h: u32) -> io::Result<(u32, u32, Mmap)> {
        let mut c = CreateDumb { width: w, height: h, bpp: 32, ..Default::default() };
        io(&self.file, CREATE_DUMB, &mut c)?;
        let mut m = MapDumb { handle: c.handle, ..Default::default() };
        let map = io(&self.file, MAP_DUMB, &mut m)
            .and_then(|_| Mmap::map_rw(self.file.as_raw_fd(), c.size as usize, m.offset));
        match map {
            Ok(map) => Ok((c.handle, c.pitch, map)),
            Err(e) => {
                let _ = io(&self.file, DESTROY_DUMB, &mut c.handle);
                Err(e)
            }
        }
    }

    fn alloc_dumbs(&mut self, i: usize) -> io::Result<()> {
        let (w, h) = self.outputs[i].size();
        while self.outputs[i].dumbs.len() < 2 {
            let (mut handle, pitch, map) = self.create_dumb(w as u32, h as u32)?;
            let mut f = FbCmd2 {
                width: w as u32,
                height: h as u32,
                pixel_format: FOURCC_XR24,
                handles: [handle, 0, 0, 0],
                pitches: [pitch, 0, 0, 0],
                ..Default::default()
            };
            if let Err(e) = io(&self.file, ADDFB2, &mut f) {
                drop(map);
                let _ = io(&self.file, DESTROY_DUMB, &mut handle);
                return Err(e);
            }
            let dirty = vec![Rect { x: 0, y: 0, w, h }];
            self.outputs[i].dumbs.push(Dumb { handle, fb: f.fb_id, pitch: pitch as usize, map, dirty });
        }
        self.outputs[i].shadow.get_or_insert_with(|| Shadow::new(w, h));
        Ok(())
    }

    fn free_dumbs(&self, dumbs: Vec<Dumb>) {
        for mut d in dumbs {
            let _ = io(&self.file, RMFB, &mut d.fb);
            drop(d.map);
            let _ = io(&self.file, DESTROY_DUMB, &mut d.handle);
        }
    }

    pub fn begin_frame(&mut self, i: usize) -> Option<Frame<'_>> {
        if !self.ready(i) {
            return None;
        }
        if let Err(e) = self.alloc_dumbs(i) {
            eprintln!("jw-backend: ekran tamponu ayrılamadı: {e}");
            return None;
        }
        let o = &mut self.outputs[i];
        let (w, h) = o.size();
        let s = o.shadow.as_mut()?;
        Some(Frame { pixels: &mut s.pixels, stride: s.stride, w, h, age: s.valid as u32 })
    }

    pub fn end_frame(&mut self, i: usize, damage: &[Rect]) -> io::Result<()> {
        if !self.ready(i) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let o = &mut self.outputs[i];
        let (w, h) = o.size();
        let Some(s) = &mut o.shadow else { return Err(err("begin_frame çağrılmadı")) };
        // Gölge bayatken (ilk kare ya da GPU yolundan dönüş) tüm kare yenidir.
        let damage = if s.valid { shadow::clip(damage, w, h) } else { vec![Rect { x: 0, y: 0, w, h }] };
        s.valid = true;
        for d in &mut o.dumbs {
            d.dirty.extend(&damage);
            shadow::simplify(&mut d.dirty);
        }
        let n = (0..o.dumbs.len()).find(|&n| o.front != Some(Src::Dumb(n))).ok_or_else(|| err("boş tampon yok"))?;
        let d = &mut o.dumbs[n];
        shadow::copy(&s.pixels, s.stride, d.map.as_mut_slice(), d.pitch, &d.dirty);
        d.dirty.clear();
        self.show(i, Src::Dumb(n), None, &damage)
    }

    // ---- GPU yolu ----

    pub fn scanout_formats(&self, i: usize) -> Vec<(u32, Vec<u64>)> {
        self.outputs.get(i).map(|o| self.planes[o.plane].formats.clone()).unwrap_or_default()
    }

    pub fn import_fb(&mut self, b: &Dmabuf) -> io::Result<u32> {
        if b.w <= 0 || b.h <= 0 || b.planes.is_empty() || b.planes.len() > 4 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let explicit = b.modifier != MOD_INVALID;
        if explicit && !self.modifiers && b.modifier != MOD_LINEAR {
            return Err(io::ErrorKind::Unsupported.into());
        }
        let mut f = FbCmd2 { width: b.w as u32, height: b.h as u32, pixel_format: b.fourcc, ..Default::default() };
        // Aynı bellek her zaman aynı tutamacı verir: her biri bir kez kapatılmalıdır.
        let mut handles = Vec::new();
        let mut r = Ok(0);
        for (n, p) in b.planes.iter().enumerate() {
            let mut h = PrimeHandle { fd: p.fd.as_raw_fd(), ..Default::default() };
            r = io(&self.file, PRIME_FD_TO_HANDLE, &mut h);
            if r.is_err() {
                break;
            }
            if !handles.contains(&h.handle) {
                handles.push(h.handle);
            }
            (f.handles[n], f.pitches[n], f.offsets[n]) = (h.handle, p.stride, p.offset);
            if explicit && self.modifiers {
                f.modifier[n] = b.modifier;
                f.flags = FB_MODIFIERS;
            }
        }
        let r = r.and_then(|_| io(&self.file, ADDFB2, &mut f));
        // Framebuffer belleğe kendi başvurusunu tutar; tutamaç hemen kapatılabilir. Böylece iki
        // içe aktarma hiçbir zaman aynı anda aynı tutamaca sahip olmaz ve sayaç gerekmez.
        if !self.shared_handles {
            for handle in handles {
                let _ = io(&self.file, GEM_CLOSE, &mut GemClose { handle, pad: 0 });
            }
        }
        r?;
        self.fbs.insert(f.fb_id, Fb { w: b.w, h: b.h, doomed: false });
        Ok(f.fb_id)
    }

    pub fn destroy_fb(&mut self, fb: u32) {
        if let Some(f) = self.fbs.get_mut(&fb) {
            f.doomed = true;
            self.reap();
        }
    }

    /// Ekrandaki fb'yi RMFB ile silmek CRTC'yi kapatır; bu yüzden yalnızca boştakiler silinir.
    fn reap(&mut self) {
        let dead: Vec<u32> = self
            .fbs
            .iter()
            .filter(|(id, f)| f.doomed && !self.outputs.iter().any(|o| o.uses(Src::Fb(**id))))
            .map(|(id, _)| *id)
            .collect();
        for mut id in dead {
            self.fbs.remove(&id);
            let _ = io(&self.file, RMFB, &mut id);
        }
    }

    fn check_fb(&self, i: usize, fb: u32) -> io::Result<()> {
        let o = self.outputs.get(i).ok_or(io::ErrorKind::InvalidInput)?;
        match self.fbs.get(&fb) {
            Some(f) if !f.doomed && (f.w, f.h) == o.size() => Ok(()),
            _ => Err(io::Error::new(io::ErrorKind::InvalidInput, "fb yok ya da boyutu çıktıyla aynı değil")),
        }
    }

    pub fn present_fb(&mut self, i: usize, fb: u32, fence: Option<OwnedFd>, damage: &[Rect]) -> io::Result<()> {
        self.check_fb(i, fb)?;
        if !self.ready(i) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let (w, h) = self.outputs[i].size();
        self.show(i, Src::Fb(fb), fence, &shadow::clip(damage, w, h))?;
        if let Some(s) = &mut self.outputs[i].shadow {
            s.valid = false;
        }
        Ok(())
    }

    pub fn test_fb(&self, i: usize, fb: u32) -> bool {
        self.atomic
            && self.active
            && self.dpms
            && self.check_fb(i, fb).is_ok()
            && !self.outputs[i].needs_modeset
            && self.atomic(self.plane_state(i, fb), ATOMIC_TEST_ONLY, 0).is_ok()
    }

    // ---- imleç ----
    //
    // Atomic kipte de eski imleç ioctl'leri kullanılır: çekirdek bunları vblank ve bekleyen flip'ten
    // bağımsız hızlı yoldan işler; atomic commit ile her hareket kareye bağlanır ya da EBUSY alırdı.

    pub fn has_cursor(&self) -> bool {
        self.cursor.ok
    }

    pub fn set_cursor(&mut self, img: Option<CursorImage<'_>>) {
        let Some(img) = img else {
            self.cursor.visible = false;
            self.show_cursor();
            return;
        };
        self.cursor.ok = match self.upload_cursor(&img) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("jw-backend: donanım imleci kullanılamıyor: {e}");
                false
            }
        };
        self.cursor.visible = self.cursor.ok;
        self.cursor.hot = (img.hot_x, img.hot_y);
        self.cursor.on = None;
        self.show_cursor();
    }

    fn upload_cursor(&mut self, img: &CursorImage<'_>) -> io::Result<()> {
        let (cw, ch) = self.cursor.size;
        if img.w <= 0 || img.h <= 0 || img.w as u32 > cw || img.h as u32 > ch {
            return Err(err(format!("{}x{} görüntü sığmıyor (en çok {cw}x{ch})", img.w, img.h)));
        }
        let row = img.w as usize * 4;
        if img.stride < row || img.pixels.len() < img.stride * (img.h as usize - 1) + row {
            return Err(err("imleç verisi kısa"));
        }
        while self.cursor.bos.len() < 2 {
            let (handle, pitch, map) = self.create_dumb(cw, ch)?;
            self.cursor.bos.push((handle, pitch as usize, map));
        }
        // Ekrandaki imleç yazılırken yırtılmasın diye iki tampon dönüşümlü kullanılır.
        self.cursor.cur ^= 1;
        let (_, pitch, map) = &mut self.cursor.bos[self.cursor.cur];
        let dst = map.as_mut_slice();
        dst.fill(0);
        for y in 0..img.h as usize {
            dst[y * *pitch..][..row].copy_from_slice(&img.pixels[y * img.stride..][..row]);
        }
        Ok(())
    }

    pub fn move_cursor(&mut self, output: usize, x: i32, y: i32) {
        self.cursor.pos = (output, x, y);
        let target = self.outputs.get(output).map(|o| o.crtc);
        if target != self.cursor.on || !self.cursor.visible {
            self.show_cursor();
        } else if let (Some(crtc_id), true) = (target, self.active && self.dpms) {
            let (x, y) = (x - self.cursor.hot.0, y - self.cursor.hot.1);
            let _ = io(&self.file, CURSOR2, &mut Cursor2 { flags: CURSOR_MOVE, crtc_id, x, y, ..Default::default() });
        }
    }

    /// İmleci doğru CRTC'ye tam durumuyla yerleştirir, diğerlerinden kaldırır.
    fn show_cursor(&mut self) {
        if !self.active || !self.dpms || self.cursor.bos.is_empty() {
            return;
        }
        let (output, x, y) = self.cursor.pos;
        let target = self.outputs.get(output).filter(|_| self.cursor.visible).map(|o| o.crtc);
        for o in &self.outputs {
            if Some(o.crtc) != target {
                let _ = io(&self.file, CURSOR2, &mut Cursor2 { flags: CURSOR_BO, crtc_id: o.crtc, ..Default::default() });
            }
        }
        self.cursor.on = target;
        let Some(crtc_id) = target else { return };
        let mut c = Cursor2 {
            flags: CURSOR_BO | CURSOR_MOVE,
            crtc_id,
            x: x - self.cursor.hot.0,
            y: y - self.cursor.hot.1,
            width: self.cursor.size.0,
            height: self.cursor.size.1,
            handle: self.cursor.bos[self.cursor.cur].0,
            hot_x: self.cursor.hot.0,
            hot_y: self.cursor.hot.1,
        };
        if let Err(e) = io(&self.file, CURSOR2, &mut c) {
            self.cursor.on = None;
            // ENXIO/EINVAL: sürücüde imleç düzlemi yok. Diğer hatalar (EACCES) geçicidir.
            if matches!(e.raw_os_error(), Some(6 | 22)) {
                eprintln!("jw-backend: donanım imleci reddedildi: {e}");
                (self.cursor.ok, self.cursor.visible) = (false, false);
            }
        }
    }
}

fn set(req: &mut Vec<(u32, u32, u64)>, obj: u32, props: &Props, name: &str, value: u64) {
    if let Some(&(id, _)) = props.get(name) {
        req.push((obj, id, value));
    }
}

/// drm_event akışındaki flip olayları: (user_data, sn, µsn, sıra).
fn parse_events(mut b: &[u8]) -> Vec<(u64, u32, u32, u32)> {
    let mut out = Vec::new();
    while b.len() >= 8 {
        let word = |o: usize| u32::from_ne_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let (ty, len) = (word(0), word(4) as usize);
        if len < 8 || len > b.len() {
            break;
        }
        if ty == EVENT_FLIP_COMPLETE && len >= 32 {
            let data = u64::from_ne_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]);
            out.push((data, word(16), word(20), word(24)));
        }
        b = &b[len..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    /// Değerler /usr/include/drm başlıklarını derleyen küçük bir C programından alındı.
    #[test]
    fn layouts_match_kernel_headers() {
        assert_eq!(size_of::<ModeInfo>(), 68);
        assert_eq!((offset_of!(ModeInfo, vrefresh), offset_of!(ModeInfo, name)), (24, 36));
        assert_eq!((offset_of!(CardRes, count_fbs), offset_of!(CardRes, max_h)), (32, 60));
        assert_eq!((offset_of!(CrtcCmd, crtc_id), offset_of!(CrtcCmd, mode_valid), offset_of!(CrtcCmd, mode)), (12, 32, 36));
        assert_eq!(offset_of!(GetPlane, formats), 24);
        assert_eq!(
            (offset_of!(GetConnector, count_modes), offset_of!(GetConnector, connection), offset_of!(GetConnector, subpixel)),
            (32, 60, 72)
        );
        assert_eq!((offset_of!(GetProperty, name), offset_of!(GetProperty, count_enum_blobs)), (24, 60));
        assert_eq!((offset_of!(ObjGetProps, obj_type), offset_of!(GetBlob, data)), (24, 8));
        assert_eq!((offset_of!(FbCmd2, handles), offset_of!(FbCmd2, modifier)), (20, 72));
        assert_eq!((offset_of!(Cursor2, hot_x), offset_of!(PageFlip, user_data)), (28, 16));
        assert_eq!((offset_of!(CreateDumb, handle), offset_of!(CreateDumb, size), offset_of!(MapDumb, offset)), (16, 24, 8));
        assert_eq!((offset_of!(Atomic, objs), offset_of!(Atomic, user_data)), (8, 48));
        assert_eq!((offset_of!(CreateBlob, blob_id), offset_of!(SetProperty, prop_id)), (12, 8));
        for (ours, kernel) in [
            (GEM_CLOSE, 0x40086409),
            (GET_CAP, 0xc010640c),
            (SET_CLIENT_CAP, 0x4010640d),
            (PRIME_FD_TO_HANDLE, 0xc00c642e),
            (GETRESOURCES, 0xc04064a0),
            (SETCRTC, 0xc06864a2),
            (GETENCODER, 0xc01464a6),
            (GETCONNECTOR, 0xc05064a7),
            (GETPROPERTY, 0xc04064aa),
            (SETPROPERTY, 0xc01064ab),
            (GETPROPBLOB, 0xc01064ac),
            (RMFB, 0xc00464af),
            (PAGE_FLIP, 0xc01864b0),
            (CREATE_DUMB, 0xc02064b2),
            (MAP_DUMB, 0xc01064b3),
            (DESTROY_DUMB, 0xc00464b4),
            (GETPLANERESOURCES, 0xc01064b5),
            (GETPLANE, 0xc02064b6),
            (ADDFB2, 0xc06864b8),
            (OBJ_GETPROPERTIES, 0xc02064b9),
            (CURSOR2, 0xc02464bb),
            (ATOMIC, 0xc03864bc),
            (CREATEPROPBLOB, 0xc01064bd),
            (DESTROYPROPBLOB, 0xc00464be),
        ] {
            assert_eq!(ours, kernel, "{ours:#x} != {kernel:#x}");
        }
    }

    fn mode(w: u16, h: u16, hz: u32, ty: u32) -> ModeInfo {
        ModeInfo { hdisplay: w, vdisplay: h, htotal: 1000, vtotal: 1000, clock: hz * 1000, ty, ..Default::default() }
    }

    #[test]
    fn picks_modes() {
        let m = [mode(1920, 1200, 144, MODE_TYPE_PREFERRED), mode(1920, 1200, 60, 0), mode(1280, 800, 60, 0)];
        let hz = |p: &[(&str, i32, i32, i32)]| {
            let p: Vec<_> = p.iter().map(|p| (p.0.to_string(), p.1, p.2, p.3)).collect();
            let m = pick_mode(&m, "eDP-2", &p).unwrap();
            (m.hdisplay, m.refresh_mhz())
        };
        assert_eq!(hz(&[]), (1920, 144_000));
        assert_eq!(hz(&[("*", 1920, 1200, 59_950)]), (1920, 60_000));
        assert_eq!(hz(&[("*", 1920, 1200, 60)]), (1920, 60_000));
        assert_eq!(hz(&[("*", 1920, 1200, 0), ("eDP-2", 1280, 800, 0)]), (1280, 60_000));
        assert_eq!(hz(&[("*", 5, 5, 0)]), (1920, 144_000));
        assert!(pick_mode(&[], "x", &[]).is_none());
        assert_eq!(ModeInfo::default().refresh_mhz(), 0);
    }

    #[test]
    fn assigns_crtcs() {
        assert_eq!(assign_crtcs(&[(Some(2), 0b111)], 3), [Some(2)]);
        // İkincisi yalnızca 0'ı kullanabilir: birincisi yer değiştirir.
        assert_eq!(assign_crtcs(&[(Some(0), 0b11), (None, 0b01)], 2), [Some(1), Some(0)]);
        assert_eq!(assign_crtcs(&[(None, 1), (None, 1)], 1), [Some(0), None]);
        assert_eq!(assign_crtcs(&[(Some(9), 0)], 2), [None]);
    }

    #[test]
    fn parses_in_formats_blob() {
        let mut b = Vec::new();
        for v in [1u32, 0, 3, 24, 2, 40] {
            b.extend(v.to_ne_bytes());
        }
        for f in [10u32, 20, 30, 0] {
            b.extend(f.to_ne_bytes());
        }
        for (mask, off, m) in [(0b101u64, 0u32, 7u64), (0b1, 1, 9)] {
            b.extend(mask.to_ne_bytes());
            b.extend(off.to_ne_bytes());
            b.extend(0u32.to_ne_bytes());
            b.extend(m.to_ne_bytes());
        }
        assert_eq!(parse_in_formats(&b).unwrap(), [(10, vec![7]), (20, vec![9]), (30, vec![7])]);
        for n in 0..b.len() {
            assert!(parse_in_formats(&b[..n]).is_none());
        }
        b[8..12].fill(0xff);
        assert!(parse_in_formats(&b).is_none());
    }

    /// Kilit ekran kapalıyken geldiyse dönüşte eski (kilitsiz) kare yeniden yakılmamalı.
    #[test]
    fn forgotten_frame_is_not_relit() {
        let mut o = Output {
            uid: 1,
            conn: 1,
            conn_props: Props::new(),
            crtc: 1,
            crtc_props: Props::new(),
            plane: 0,
            mode: mode(8, 4, 60, 0),
            needs_modeset: true,
            stale: false,
            dumbs: vec![],
            shadow: None,
            front: Some(Src::Fb(7)),
            pending: None,
            token: 0,
            seq: 0,
        };
        assert!(o.reusable() == Some(Src::Fb(7)));
        o.stale = true;
        assert!(o.reusable().is_none());
        assert!(o.uses(Src::Fb(7)), "ekrandaki fb hâlâ korunur");
    }

    #[test]
    fn parses_flip_events() {
        let mut b = Vec::new();
        for v in [1u32, 8, 2, 32, 0xaa, 0xbb, 5, 6, 7, 8] {
            b.extend(v.to_ne_bytes());
        }
        assert_eq!(parse_events(&b), [(0xbb_0000_00aa, 5, 6, 7)]);
        assert!(parse_events(&b[..30]).is_empty());
        assert!(parse_events(&[0; 64]).is_empty());
    }

    /// Bağlı ekranı olan karta YALNIZCA okuma sorguları. Canlı oturumda bile güvenlidir: master
    /// alınmaz, tampon oluşturulmaz, commit yapılmaz. Kart açılamıyorsa atlanır.
    #[test]
    fn read_only_card_query() {
        let Some(path) = crate::drm::pick_card() else { return eprintln!("bağlı ekran yok, atlandı") };
        // Başka bir master yokken birincil düğümü açmak bizi master yapar; yalnızca bir compositor
        // etkin oturumda çalışırken (yani master zaten varken) dene.
        let active = crate::dbus::Bus::system().and_then(|mut b| crate::logind::find_session(&mut b)).is_ok_and(|s| s.active);
        if std::env::var_os("WAYLAND_DISPLAY").is_none() || !active {
            return eprintln!("etkin grafik oturumu yok, atlandı");
        }
        let Ok(f) = File::options().read(true).write(true).open(&path) else { return eprintln!("{path:?} açılamadı, atlandı") };
        let mut card = Card::new(f.into(), &[]).unwrap();
        println!("{path:?} atomic={} modifiers={} crtc={} plane={} imleç={:?}", card.atomic, card.modifiers, card.crtcs.len(), card.planes.len(), card.cursor.size);
        assert!(!card.crtcs.is_empty() && card.planes.iter().any(|p| p.ty == 1));
        for p in card.planes.iter().filter(|p| p.ty == 1).take(1) {
            let mut names: Vec<_> = p.props.keys().collect();
            names.sort();
            println!("birincil düzlem: {} biçim, özellikler {names:?}", p.formats.len());
            println!("{:?}", p.formats.iter().find(|f| f.0 == FOURCC_XR24));
        }
        // scan() mod kurabilir; burada yalnızca okuyan parçası çağrılır.
        card.active = false;
        for id in card.connector_ids.clone() {
            let c = card.connector(id, false).unwrap();
            println!("{} bağlı={} crtc={} mask={:#b} mod={}", c.name, c.connected, c.crtc, c.crtc_mask, c.modes.len());
        }
        card.scan(false).unwrap();
        println!("{:#?}", card.infos.iter().map(|i| (&i.name, &i.make, &i.model, i.w, i.h, i.refresh_mhz, i.mm_w, i.mm_h, &i.modes)).collect::<Vec<_>>());
        assert!(!card.infos.is_empty());
    }
}

//! Çıktılar: wl_output, xdg-output, ölçek, konum, takma/çıkarma.

use crate::render::{Inflight, Prev, Slot};
use crate::state::*;
use crate::{info, wm};
use jw_backend::OutputInfo;
use jw_ipc::IpcEvent;
use jw_sys::{AsRawFd, OwnedFd};
use jw_wire::{Arg, proto};
use std::collections::VecDeque;

pub struct Output {
    pub id: u32,
    /// Arka uçtaki sıra.
    pub idx: usize,
    pub info: OutputInfo,
    pub scale: f64,
    /// Mantıksal, küresel konum.
    pub x: i32,
    pub y: i32,
    /// Fiziksel piksel.
    pub w: i32,
    pub h: i32,
    /// Mantıksal boyut.
    pub lw: i32,
    pub lh: i32,
    /// Çubuklar çıkarılmış alan (küresel mantıksal).
    pub usable: Rect,
    pub ws: i32,
    pub prev_ws: i32,
    pub special: Option<i32>,
    /// Yeni boyutla commit etmesi beklenen pencereler ve seri numaraları.
    pub hold: Vec<(Wid, u32)>,
    // çizim
    pub dirty: bool,
    pub pending: bool,
    pub full: bool,
    pub prev: Vec<Prev>,
    pub history: VecDeque<Region>,
    pub frame_no: u64,
    pub targets: Vec<Slot>,
    pub inflight: Inflight,
    /// Şu an doğrudan taranan istemci tamponu.
    pub on_screen: Option<Bid>,
    pub last_present: u64,
    pub stalls: u32,
    pub stats: FrameStats,
    pub scanout: bool,
}

/// Bir karenin anları (CLOCK_MONOTONIC, ns). 0 = bilinmiyor.
#[derive(Clone, Copy, Default)]
pub struct Timing {
    /// Çizim gerektiren ilk değişiklik (commit).
    pub queued: u64,
    pub started: u64,
    /// Çizim komutları GPU'ya verildi.
    pub submitted: u64,
    /// Kareyi arka uca veren çağrı döndü (EBUSY'de bekleyebilir).
    pub handed: u64,
    /// İstemcilerin kendi GPU işi bitti.
    pub client: u64,
    /// Bizim GPU işimiz bitti.
    pub ready: u64,
    /// Çizimin işlemcide geçen kısmı.
    pub busy: u64,
    /// `busy`'nin payları: hazırlık (çitler, doğrudan tarama denemesi, hedefler), shm yükleme; gerisi çizim komutları.
    pub steps: [u64; 2],
    /// Yüklenen shm, bayt.
    pub uploaded: u64,
}

/// Bir grup karenin süre toplamları: bekleme, çizim (CPU), istemci GPU'su, bizim GPU, hazırdan ekrana.
#[derive(Clone, Copy, Default)]
struct Sums {
    n: u64,
    t: [u64; 5],
}

impl Sums {
    fn add(&mut self, t: [u64; 5]) {
        self.n += 1;
        self.t.iter_mut().zip(t).for_each(|(a, b)| *a += b);
    }
    fn text(&self) -> String {
        let v: Vec<String> = self.t.iter().map(|t| format!("{:.1}", *t as f64 / 1e6 / self.n.max(1) as f64)).collect();
        v.join("/")
    }
}

/// Kare zamanlaması. Yalnızca bir kare ekrana çıkarken yazılır: boştayken uyandırmaz.
#[derive(Default)]
pub struct FrameStats {
    pub now: Timing,
    /// Çizim başlarken ve son adımda iş parçacığının işlemci süresi.
    cpu0: u64,
    cpu1: u64,
    /// Sıradaki kareyi gerektiren ilk değişiklik; önceki kare beklenirken de işler.
    pub queued: u64,
    /// Çizimin ve istemcilerin sync_file'ları; zamanları kare ekrana çıkınca okunur, beklenmez.
    pub fence: Option<OwnedFd>,
    pub clients: Vec<OwnedFd>,
    frames: u64,
    late: u64,
    missed: u64,
    worst: u64,
    scanout: u64,
    ever: Sums,
    // son rapordan beri
    since: u64,
    all: Sums,
    slow: Sums,
    new_missed: u64,
    idle_miss: u64,
    /// Hazırken kaçanlardan, önceki kareden en az `REST_NS` sonra gelenler: ekran dinlenmeden uyanıyordu.
    rested: u64,
    /// Hazır oluşla kaçırılan vblank arasındaki en uzun süre.
    margin: u64,
    shown: u64,
    new_worst: u64,
    /// En uzun çizim ve arka uca verme.
    cpu: u64,
    /// En uzun çizimin işlemcide geçen kısmı: çok kısaysa süreyi biz değil sırada bekleme ya da sürücü harcadı.
    busy: u64,
    steps: [u64; 2],
    uploaded: u64,
    hand: u64,
}

const REPORT_NS: u64 = 60_000_000_000;
/// Kare bundan önce hazırsa vblank'e yetişmeliydi (vblank süresi + çekirdeğin payı).
const LATCH_NS: u64 = 1_000_000;
const REST_NS: u64 = 100_000_000;

impl FrameStats {
    pub fn queue(&mut self) {
        if self.queued == 0 {
            self.queued = jw_sys::now_ns();
        }
    }

    pub fn begin(&mut self) {
        let now = jw_sys::now_ns();
        let queued = match std::mem::take(&mut self.queued) {
            0 => now,
            q => q,
        };
        self.now = Timing { queued, started: now, ..Timing::default() };
        self.cpu0 = jw_sys::cpu_ns();
        self.cpu1 = self.cpu0;
        self.fence = None;
        self.clients.clear();
    }

    /// Çizimin `n`. adımı bitti; önceki adımdan beri geçen işlemci süresi ona yazılır.
    pub fn step(&mut self, n: usize) {
        let now = jw_sys::cpu_ns();
        self.now.steps[n] = now.saturating_sub(std::mem::replace(&mut self.cpu1, now));
    }

    /// Çizim komutları verildi. Doğrudan tarama reddedilirse ikinci kez çağrılır; son çağrı geçerlidir.
    pub fn drawn(&mut self) {
        self.now.submitted = jw_sys::now_ns();
        self.now.busy = jw_sys::cpu_ns().saturating_sub(self.cpu0);
    }

    pub fn handed(&mut self) {
        if self.now.submitted == 0 {
            self.drawn();
        }
        self.now.handed = jw_sys::now_ns();
    }

    /// Kare ekrana çıktı: çitlerin zamanlarını topla.
    pub fn take(&mut self) -> Timing {
        let mut t = self.now;
        let at = |f: &OwnedFd| jw_sys::fence_time(f.as_raw_fd()).unwrap_or(0);
        t.client = self.clients.drain(..).map(|f| at(&f)).max().unwrap_or(0);
        // Doğrudan taramada bizim çitimiz yoktur: çekirdek istemcinin çizimini bekler, kare o bitince hazırdır.
        t.ready = self.fence.take().map_or(t.client, |f| at(&f)).max(t.submitted);
        t
    }

    /// Kare `time`'da ekrana çıktı. "Geç": en az yarım dönem önce başlamış ama ilk vblank'e yetişmemiş. Bu, istemci
    /// dönemin ortasında commit edince de olur ve takılma demek değildir. "Kaçan": neredeyse tam bir dönemi olduğu
    /// hâlde yetişmemiş; gerçek kayıp budur. Geç kare varsa en çok dakikada bir rapor döner.
    pub fn shown(&mut self, time: u64, period: u64, scanout: bool, t: Timing) -> Option<String> {
        let took = time.saturating_sub(t.started);
        let gpu = t.ready.saturating_sub(t.submitted);
        let client = t.client.saturating_sub(t.submitted).min(gpu);
        let cpu = t.submitted.saturating_sub(t.started);
        let parts = [t.started.saturating_sub(t.queued), cpu, client, gpu - client, time.saturating_sub(t.ready)];
        self.frames += 1;
        self.scanout += scanout as u64;
        self.worst = self.worst.max(took);
        if cpu >= self.cpu {
            (self.cpu, self.busy, self.steps, self.uploaded) = (cpu, t.busy, t.steps, t.uploaded);
        }
        self.hand = self.hand.max(t.handed.saturating_sub(t.submitted));
        self.all.add(parts);
        self.ever.add(parts);
        let rested = time.saturating_sub(std::mem::replace(&mut self.shown, time)) >= REST_NS;
        if took > period * 3 / 2 {
            self.late += 1;
            self.slow.add(parts);
            self.new_worst = self.new_worst.max(took);
            let full = (took > period * 19 / 10) as u64;
            self.missed += full;
            self.new_missed += full;
            let margin = (time - period).saturating_sub(t.ready);
            if margin > LATCH_NS {
                self.idle_miss += 1;
                self.rested += rested as u64;
                self.margin = self.margin.max(margin);
            }
        }
        if self.slow.n == 0 || time < self.since + REPORT_NS {
            return None;
        }
        let s = format!(
            "{} karenin {} tanesi geç ({} kaçan, {} hazırken kaçan; {} dinlenmeden sonra, en çok {:.1} ms önce hazır), \
             en uzunu {:.1} ms; ort. ms \
             bekleme/çizim/istemci GPU/GPU/ekran: geç {}, tümü {}; en uzun çizim {:.1} (işlemcide {:.1}: hazırlık {:.1}, yükleme {:.1} / {:.1} MB), gönderim {:.1} ms",
            self.all.n,
            self.slow.n,
            self.new_missed,
            self.idle_miss,
            self.rested,
            self.margin as f64 / 1e6,
            self.new_worst as f64 / 1e6,
            self.slow.text(),
            self.all.text(),
            self.cpu as f64 / 1e6,
            self.busy as f64 / 1e6,
            self.steps[0] as f64 / 1e6,
            self.steps[1] as f64 / 1e6,
            self.uploaded as f64 / 1e6,
            self.hand as f64 / 1e6
        );
        self.since = time;
        (self.all, self.slow) = Default::default();
        (self.rested, self.margin) = (0, 0);
        (self.new_missed, self.idle_miss, self.new_worst, self.cpu, self.busy, self.hand) = (0, 0, 0, 0, 0, 0);
        Some(s)
    }

    pub fn total(&self) -> String {
        let (f, l, m, w) = (self.frames, self.late, self.missed, self.worst as f64 / 1e6);
        format!("{f} kare, {l} geç, {m} kaçan, en uzunu {w:.1} ms, {} doğrudan tarama; ort. {} ms", self.scanout, self.ever.text())
    }
}

impl Output {
    pub fn logical(&self) -> Rect {
        Rect::new(self.x, self.y, self.lw, self.lh)
    }
    /// Kare süresi, ns.
    pub fn period(&self) -> u64 {
        1_000_000_000_000 / (self.info.refresh_mhz.max(1000) as u64)
    }
}

/// Ölçek 0 (otomatik) ise panel yoğunluğundan; çeyrek adımlarla.
fn auto_scale(i: &OutputInfo) -> f64 {
    if i.mm_w <= 0 {
        return 1.0;
    }
    let dpi = i.w as f64 * 25.4 / i.mm_w as f64;
    ((dpi / 96.0 * 4.0).round() / 4.0).clamp(1.0, 3.0)
}

impl Server {
    pub fn out(&self, id: u32) -> Option<&Output> {
        self.outs.iter().find(|o| o.id == id)
    }
    pub fn out_mut(&mut self, id: u32) -> Option<&mut Output> {
        self.outs.iter_mut().find(|o| o.id == id)
    }

    /// Arka ucun çıktı listesiyle eşitler: açılış, takma/çıkarma, mod ve ölçek değişimi.
    pub fn sync_outputs(&mut self) {
        let infos = self.backend.outputs().to_vec();
        let gone: Vec<u32> =
            self.outs.iter().filter(|o| !infos.iter().any(|i| i.name == o.info.name)).map(|o| o.id).collect();
        for id in gone {
            self.remove_output(id);
        }
        let mut next_x = 0;
        for (idx, info) in infos.into_iter().enumerate() {
            let conf = self.cfg.output_for(&info.name).cloned();
            let mut scale = conf.as_ref().map_or(0.0, |c| c.scale);
            if scale <= 0.0 {
                scale = auto_scale(&info);
            }
            // wp_fractional_scale 1/120 adımlıdır; istemciyle aynı sayı kullanılmalı.
            let scale = (scale * 120.0).round() / 120.0;
            let (lw, lh) = ((info.w as f64 / scale).round() as i32, (info.h as f64 / scale).round() as i32);
            let (x, y) = match conf.map(|c| c.position) {
                Some(jw_config::Position::At { x, y }) => (x, y),
                _ => (next_x, 0),
            };
            next_x = next_x.max(x + lw);
            let id = match self.outs.iter().find(|o| o.info.name == info.name) {
                Some(o) => o.id,
                None => self.add_output(&info),
            };
            let Some(o) = self.out_mut(id) else { continue };
            let changed = (o.scale, o.x, o.y, o.lw, o.lh) != (scale, x, y, lw, lh) || o.info != info;
            o.idx = idx;
            o.info = info;
            (o.scale, o.x, o.y, o.w, o.h, o.lw, o.lh) = (scale, x, y, o.info.w, o.info.h, lw, lh);
            o.usable = o.logical();
            o.full = true;
            o.dirty = true;
            if changed {
                info!("çıktı {}: {}x{}@{} mHz, ölçek {scale}, konum {x},{y}", o.info.name, o.w, o.h, o.info.refresh_mhz);
                o.history.clear();
                if let Some(i) = self.outs.iter().position(|o| o.id == id) {
                    self.drop_targets(i);
                }
                self.output_changed(id);
            }
        }
        if self.out(self.focused_out).is_none() {
            self.focused_out = self.outs.first().map_or(0, |o| o.id);
            self.focus_best();
        }
        self.clamp_pointer();
        self.ptr.image_dirty = true;
        self.dirty_layout = true;
    }

    fn add_output(&mut self, info: &OutputInfo) -> u32 {
        let id = self.new_id();
        // Önce bu ekrandan ayrılmış alanlar geri döner, yoksa görünmeyen en küçük numara açılır.
        let back: Vec<i32> = self
            .wss
            .values()
            .filter(|w| w.home == info.name || self.out(w.out).is_none())
            .filter(|w| !self.ws_visible(w.id))
            .map(|w| w.id)
            .collect();
        let ws = back.iter().copied().find(|w| *w > 0).unwrap_or_else(|| {
            (1..).find(|i| !self.outs.iter().any(|o| o.ws == *i) && !self.wss.contains_key(i)).unwrap_or(1)
        });
        self.outs.push(Output {
            id,
            idx: 0,
            info: info.clone(),
            scale: 0.0,
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            lw: 0,
            lh: 0,
            usable: Rect::default(),
            ws,
            prev_ws: ws,
            special: None,
            hold: Vec::new(),
            dirty: true,
            pending: false,
            full: true,
            prev: Vec::new(),
            history: VecDeque::new(),
            frame_no: 0,
            targets: Vec::new(),
            inflight: Inflight::default(),
            on_screen: None,
            last_present: 0,
            stats: FrameStats::default(),
            stalls: 0,
            scanout: false,
        });
        for w in back {
            if let Some(w) = self.wss.get_mut(&w) {
                w.out = id;
            }
        }
        let focused = std::mem::replace(&mut self.focused_out, id);
        self.ensure_ws(ws, None);
        if let Some(w) = self.wss.get_mut(&ws) {
            w.out = id;
            w.home = info.name.clone();
        }
        if self.out(focused).is_some() {
            self.focused_out = focused;
        }
        self.add_global(G::Output(id), &proto::wl_output::INTERFACE, 4);
        let description = format!("{} {}", info.make, info.model);
        self.ipc_events.push(IpcEvent::MonitorAdded { id: id as i32, name: info.name.clone(), description });
        id
    }

    fn remove_output(&mut self, id: u32) {
        let Some(i) = self.outs.iter().position(|o| o.id == id) else { return };
        self.drop_inflight(id);
        let o = self.outs.remove(i);
        info!("çıktı çıkarıldı: {}, {}", o.info.name, o.stats.total());
        for t in [Tm::Hold(id), Tm::Vblank(id), Tm::Watchdog(id)] {
            self.disarm(t);
        }
        if let Some(b) = o.on_screen {
            self.unlock_buf(b);
        }
        for t in &o.targets {
            if let Some(fb) = t.fb {
                self.backend.destroy_fb(fb);
            }
        }
        self.close_output_layers(id);
        if let Some(to) = self.outs.first().map(|o| o.id) {
            for w in self.wss.values_mut().filter(|w| w.out == id) {
                w.out = to;
            }
        }
        // Pencereler yeni çıktılarına `arrange` içinde geçer; ötekiler (popup, imleç) burada bırakılır.
        let left: Vec<Sid> = self.surfs.iter().filter(|(_, s)| s.out == Some(id)).map(|(i, _)| *i).collect();
        for s in left {
            self.set_tree_output(s, None);
        }
        self.remove_global(G::Output(id));
        self.ipc_events.push(IpcEvent::MonitorRemoved { id: id as i32, name: o.info.name, description: String::new() });
    }

    /// Bağlı istemcilere yeni mod/ölçek/konum bildirilir.
    fn output_changed(&mut self, id: u32) {
        for (c, o) in self.objects(|o| matches!(o, Obj::Output(x) if *x == id)) {
            self.send_output(c, o, id);
        }
        for (c, x) in self.objects(|o| matches!(o, Obj::XdgOutput(x) if *x == id)) {
            self.send_xdg_output(c, x, id);
        }
        let Some(scale) = self.out(id).map(|o| o.scale) else { return };
        let list: Vec<_> =
            self.surfs.values().filter(|s| s.out == Some(id)).map(|s| (s.client, s.obj, s.frac_obj)).collect();
        for (c, s, f) in list {
            self.send_scale(c, s, f, scale);
        }
        self.lock_output_changed(id);
    }

    pub fn send_output(&mut self, c: Cid, id: u32, out: u32) {
        use proto::wl_output::{ev, mode};
        let Some(o) = self.out(out) else { return };
        let (i, x, y, scale) = (o.info.clone(), o.x, o.y, o.scale);
        let geo = [
            Arg::Int(x),
            Arg::Int(y),
            Arg::Int(i.mm_w),
            Arg::Int(i.mm_h),
            Arg::Int(0),
            Arg::Str(Some(i.make.clone())),
            Arg::Str(Some(i.model.clone())),
            Arg::Int(0),
        ];
        self.ev(c, id, ev::GEOMETRY, &geo);
        let flags = mode::CURRENT | mode::PREFERRED;
        self.ev(c, id, ev::MODE, &[Arg::Uint(flags), Arg::Int(i.w), Arg::Int(i.h), Arg::Int(i.refresh_mhz)]);
        // Kesirli ölçeği bilmeyen istemci bir üst tamsayıda çizer, küçültülür.
        self.ev(c, id, ev::SCALE, &[Arg::Int(scale.ceil() as i32)]);
        self.ev(c, id, ev::NAME, &[Arg::Str(Some(i.name.clone()))]);
        let d = format!("{} {} ({})", i.make, i.model, i.name);
        self.ev(c, id, ev::DESCRIPTION, &[Arg::Str(Some(d))]);
        self.ev(c, id, ev::DONE, &[]);
    }

    pub fn xdg_output_req(&mut self, c: Cid, op: u16, ver: u32, a: &mut Args) {
        if op != proto::zxdg_output_manager_v1::req::GET_XDG_OUTPUT {
            return;
        }
        let (n, o) = (a.uint(), a.uint());
        let (data, out) = match self.obj(c, o).map(|o| &o.data) {
            Some(Obj::Output(i)) => (Obj::XdgOutput(*i), *i),
            _ => (Obj::Inert, 0),
        };
        self.new_obj(c, n, &proto::zxdg_output_v1::INTERFACE, ver, data);
        let Some((name, desc)) =
            self.out(out).map(|o| (o.info.name.clone(), format!("{} {} ({})", o.info.make, o.info.model, o.info.name)))
        else {
            return;
        };
        use proto::zxdg_output_v1::ev;
        self.ev(c, n, ev::NAME, &[Arg::Str(Some(name))]);
        self.ev(c, n, ev::DESCRIPTION, &[Arg::Str(Some(desc))]);
        self.send_xdg_output(c, n, out);
    }

    fn send_xdg_output(&mut self, c: Cid, id: u32, out: u32) {
        use proto::zxdg_output_v1::ev;
        let Some(r) = self.out(out).map(|o| o.logical()) else { return };
        self.ev(c, id, ev::LOGICAL_POSITION, &[Arg::Int(r.x), Arg::Int(r.y)]);
        self.ev(c, id, ev::LOGICAL_SIZE, &[Arg::Int(r.w), Arg::Int(r.h)]);
        // v3'ten beri bitiş işareti wl_output.done'dır.
        if self.obj(c, id).is_some_and(|o| o.ver < 3) {
            return self.ev(c, id, ev::DONE, &[]);
        }
        let list = self.clients.get(&c).map(|c| c.outputs.clone()).unwrap_or_default();
        for (o, _) in list.into_iter().filter(|x| x.1 == out) {
            self.ev(c, o, proto::wl_output::ev::DONE, &[]);
        }
    }

    /// Küresel mantıksal noktanın çıktısı.
    pub fn output_at(&self, x: f64, y: f64) -> Option<&Output> {
        self.outs.iter().find(|o| {
            x >= o.x as f64 && y >= o.y as f64 && x < (o.x + o.lw) as f64 && y < (o.y + o.lh) as f64
        })
    }

    /// Yüzeyin (pencere geometrisi köşesinin) küresel mantıksal konumu; popup yerleşimi için.
    pub fn surface_origin(&self, sid: Sid) -> Option<(i32, i32)> {
        match self.surfs.get(&sid)?.role {
            Role::Toplevel(w) => {
                let w = self.wins.get(&w)?;
                let o = self.win_out(w)?;
                let b = self.win_box(w, o);
                let l = |v: i32| (v as f64 / o.scale).round() as i32;
                Some((o.x + l(b.content.x), o.y + l(b.content.y)))
            }
            Role::Popup(p) => {
                let p = self.popups.get(&p)?;
                let (x, y) = self.surface_origin(p.parent?)?;
                Some((x + p.rect.x, y + p.rect.y))
            }
            Role::Layer(l) => self.layers.get(&l).map(|l| (l.rect.x, l.rect.y)),
            _ => None,
        }
    }

    pub fn on_fullscreen(&self, sid: Sid) -> bool {
        matches!(self.surfs.get(&sid).map(|s| s.role), Some(Role::Toplevel(w)) if self.wins.get(&w).is_some_and(|w| w.fs == 2))
    }

    pub fn px(&self, out: u32, v: i32) -> i32 {
        wm::px(v, self.out(out).map_or(1.0, |o| o.scale))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_frames_are_split_by_cause() {
        const MS: u64 = 1_000_000;
        let mut s = FrameStats::default();
        // Ekrana çıkıştan geriye: başlangıç, gönderim, istemci, hazır.
        let mut show = |at: u64, b: [u64; 4]| {
            let [started, submitted, client, ready] = b.map(|x| (at - x) * MS);
            s.shown(at * MS, 10 * MS, false, Timing { queued: started, started, submitted, handed: submitted, client, ready, busy: MS / 5, steps: [0, MS / 10], uploaded: 9_200_000 })
        };
        assert_eq!(show(100_000, [9, 8, 7, 5]), None, "yetişti");
        let line = show(200_000, [16, 15, 12, 8]).unwrap();
        assert!(line.starts_with("2 karenin 1 tanesi geç (0 kaçan, 0 hazırken kaçan; 0 dinlenmeden sonra, en çok 0.0 ms önce hazır), en uzunu 16.0 ms"), "{line}");
        assert!(line.contains("geç 0.0/1.0/3.0/4.0/8.0, tümü 0.0/1.0/2.0/3.0/6.5"), "{line}");
        assert!(line.ends_with("en uzun çizim 1.0 (işlemcide 0.2: hazırlık 0.0, yükleme 0.1 / 9.2 MB), gönderim 0.0 ms"), "{line}");
        // Tam dönemi vardı ve vblank'ten 7 ms önce hazırdı: kusur ekran tarafında.
        assert_eq!(show(200_100, [20, 19, 0, 17]), None, "dakika dolmadı");
        assert_eq!(show(200_110, [20, 19, 0, 15]), None, "arka arkaya");
        let line = show(300_000, [5, 4, 0, 3]).unwrap();
        assert!(line.starts_with("3 karenin 2 tanesi geç (2 kaçan, 2 hazırken kaçan; 1 dinlenmeden sonra, en çok 7.0 ms önce hazır)"), "{line}");
        assert_eq!(show(400_000, [5, 4, 0, 3]), None, "geç kare yok");
        assert_eq!(s.total(), "6 kare, 3 geç, 2 kaçan, en uzunu 20.0 ms, 0 doğrudan tarama; ort. 0.0/1.0/2.0/1.0/8.5 ms");
    }

    #[test]
    fn automatic_scale() {
        let i = |w, mm_w| OutputInfo { w, mm_w, ..OutputInfo::default() };
        assert_eq!(auto_scale(&i(1920, 340)), 1.5);
        assert_eq!(auto_scale(&i(1920, 0)), 1.0);
        assert_eq!(auto_scale(&i(1920, 600)), 1.0);
        assert_eq!(auto_scale(&i(3840, 340)), 3.0);
    }
}

//! Pencere yönetimi: çalışma alanları, döşeme, odak, yüzen/tam ekran pencereler, kurallar.

use crate::state::*;
use crate::{debug, info};
use jw_config::{Action, Config, Direction, LayoutKind, WorkspaceTarget};
use jw_ipc::{IpcEvent, WsRef};
use jw_layout::{Dir, Dwindle, Layout, Master, Scroll};

/// İstemciye en son bildirilen durum; aynısı ikinci kez gönderilmez.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conf {
    pub w: i32,
    pub h: i32,
    pub active: bool,
    pub fullscreen: bool,
    pub maximized: bool,
    pub tiled: bool,
    pub resizing: bool,
    pub suspended: bool,
    pub bounds: (i32, i32),
}

pub struct Win {
    pub id: Wid,
    pub client: Cid,
    pub surf: Sid,
    pub obj: u32,
    pub deco: u32,
    pub title: String,
    pub app_id: String,
    pub initial_title: String,
    pub initial_app_id: String,
    pub parent: Option<Wid>,
    pub min: (i32, i32),
    pub max: (i32, i32),
    pub pend_min: (i32, i32),
    pub pend_max: (i32, i32),
    pub mapped: bool,
    /// İlk configure gönderildi.
    pub initial: bool,
    pub want_fullscreen: bool,
    pub ws: i32,
    pub floating: bool,
    pub pinned: bool,
    /// 0 yok, 1 büyütülmüş (çubuk görünür), 2 tam ekran.
    pub fs: u8,
    /// Tam ekran pencerenin üstünde gösterilir (sonradan açılan/odaklanan yüzenler).
    pub above_fs: bool,
    pub pseudo: bool,
    pub urgent: bool,
    /// Kenarlık dahil, küresel mantıksal.
    pub rect: Rect,
    /// Yüzen pencerede istemcinin son geometrisi.
    pub size: (i32, i32),
    /// Yüzen pencerede istenen boyut.
    pub want: (i32, i32),
    pub float_rect: Option<Rect>,
    pub opacity: f32,
    pub border: bool,
    pub sent: Option<Conf>,
    pub sent_serial: u32,
    pub committed: u32,
    /// Fareyle boyutlandırmada sabit kalan kenarlar: sol/üst tutuluyorsa -1.
    pub resizing: Option<(i32, i32)>,
    pub foreign: Vec<(Cid, u32)>,
    pub focus_at: u64,
    pub raised: u64,
    /// Kaydırmalı düzende elle seçilen genişlik; pencere düzenden çıksa da korunur.
    pub column: Option<f64>,
}

impl Win {
    /// Alan içindeki çizim sırası: döşenenler, tam ekran, yüzenler, sabitlenenler; aynı türde son öne getirilen üstte.
    pub fn stack_key(&self) -> (u8, u64) {
        (if self.fs != 0 { 1 } else { 2 * self.floating as u8 + self.pinned as u8 }, self.raised)
    }

    pub fn new(id: Wid, client: Cid, surf: Sid, obj: u32, _xdg: u32) -> Win {
        Win {
            id,
            client,
            surf,
            obj,
            deco: 0,
            title: String::new(),
            app_id: String::new(),
            initial_title: String::new(),
            initial_app_id: String::new(),
            parent: None,
            min: (0, 0),
            max: (0, 0),
            pend_min: (0, 0),
            pend_max: (0, 0),
            mapped: false,
            initial: false,
            want_fullscreen: false,
            ws: 0,
            floating: false,
            pinned: false,
            fs: 0,
            above_fs: false,
            pseudo: false,
            urgent: false,
            rect: Rect::default(),
            size: (0, 0),
            want: (0, 0),
            float_rect: None,
            opacity: 1.0,
            border: true,
            sent: None,
            sent_serial: 0,
            committed: 0,
            resizing: None,
            foreign: Vec::new(),
            focus_at: 0,
            raised: 0,
            column: None,
        }
    }
}

pub struct Workspace {
    pub id: i32,
    pub name: String,
    pub out: u32,
    /// Çıkarılan ekran geri gelince alanın döneceği çıktı.
    pub home: String,
    pub layout: Box<dyn Layout>,
    pub fullscreen: Option<Wid>,
}

/// Pencerenin fiziksel yeri (çıktıya göre) ve istemciye bildirilen mantıksal boyutu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WinBox {
    pub content: Rect,
    pub border: i32,
    pub size: (i32, i32),
}

pub fn lrect(r: Rect) -> jw_layout::Rect {
    jw_layout::Rect::new(r.x, r.y, r.w, r.h)
}
fn from_l(r: jw_layout::Rect) -> Rect {
    Rect::new(r.x, r.y, r.w, r.h)
}
fn ldir(d: Direction) -> Dir {
    match d {
        Direction::Left => Dir::Left,
        Direction::Right => Dir::Right,
        Direction::Up => Dir::Up,
        Direction::Down => Dir::Down,
    }
}

fn new_layout(c: &Config) -> Box<dyn Layout> {
    match c.general.layout {
        LayoutKind::Dwindle => Box::new(Dwindle::new()),
        LayoutKind::Master => Box::new(Master::new()),
        LayoutKind::Scroll => Box::new(Scroll::new(c.scroll.column_width)),
    }
}

/// Mantıksal uzunluğun istemcinin üreteceği piksel sayısı (fractional-scale: yarımlar sıfırdan uzağa).
pub fn px(v: i32, scale: f64) -> i32 {
    (v as f64 * scale).round() as i32
}

/// `n` piksele sığan en büyük mantıksal uzunluk. 1.5 ölçekte her piksel sayısı elde edilemez; artan en
/// çok 1 piksel kenarlığın dışında boşluğa kalır, pencere yeniden örneklenmez.
pub fn fit(n: i32, scale: f64) -> i32 {
    let mut w = ((n as f64 + 0.5) / scale).floor() as i32;
    while w > 1 && px(w, scale) > n {
        w -= 1;
    }
    w.max(1)
}

/// `fit`, ama X11 pencereleri için: xwayland-satellite pikseli yuvarlamaz, aşağı keser. Yarım piksele düşen boyda
/// (1.5 ölçekte tek sayılar) pencere 1 piksel eksik çizer ve gerilip bulanıklaşırdı; öyle boylar atlanır.
pub fn fit_x11(n: i32, scale: f64) -> i32 {
    let w = fit(n, scale);
    (1..=w).rev().take(4).find(|w| (*w as f64 * scale) as i32 == px(*w, scale)).unwrap_or(w)
}

/// Mantıksal dikdörtgenin kenarları ayrı ayrı yuvarlanır: komşular aynı pikselde buluşur.
pub fn px_rect(r: Rect, scale: f64) -> Rect {
    let (x0, y0) = (px(r.x, scale), px(r.y, scale));
    Rect::new(x0, y0, px(r.x + r.w, scale) - x0, px(r.y + r.h, scale) - y0)
}

impl Server {
    pub fn win_box(&self, w: &Win, o: &Output) -> WinBox {
        if w.fs == 2 {
            return WinBox { content: Rect::new(0, 0, o.w, o.h), border: 0, size: (o.lw, o.lh) };
        }
        let b = if w.border && w.fs == 0 && self.cfg.general.border_size > 0 {
            px(self.cfg.general.border_size, o.scale).max(1)
        } else {
            0
        };
        let local = |r: Rect| px_rect(r.translate(-o.x, -o.y), o.scale);
        let fit = if self.is_x11(w.client) { fit_x11 } else { fit };
        if w.fs == 1 {
            let r = local(o.usable);
            let size = (fit(r.w, o.scale), fit(r.h, o.scale));
            return WinBox { content: Rect::new(r.x, r.y, px(size.0, o.scale), px(size.1, o.scale)), border: 0, size };
        }
        let mut outer = local(w.rect);
        if self.scrolls(w) {
            // Kenarları yuvarlamak boyu konuma bağlardı: şerit her kaydığında istemci 1 piksel yeniden boyutlanırdı.
            outer.w = (w.rect.w as f64 * o.scale).floor() as i32;
        }
        // Döşemeye sığmayan kenarlık incelir: komşuya ya da ekran dışına taşmaz.
        let room = (outer.w.min(outer.h) - px(1, o.scale)).max(0) / 2;
        let b = if w.floating { b } else { b.min(room) };
        let (x, y) = (outer.x + b, outer.y + b);
        if w.floating {
            let content = Rect::new(x, y, px(w.size.0, o.scale), px(w.size.1, o.scale));
            return WinBox { content, border: b, size: w.want };
        }
        let mut size = (fit(outer.w - 2 * b, o.scale), fit(outer.h - 2 * b, o.scale));
        let cell = Rect::new(x, y, px(size.0, o.scale), px(size.1, o.scale));
        let mut content = cell;
        if w.pseudo && w.want.0 > 0 && w.want.1 > 0 {
            size = (size.0.min(w.want.0), size.1.min(w.want.1));
            let (cw, ch) = (px(size.0, o.scale), px(size.1, o.scale));
            content = Rect::new(cell.x + (cell.w - cw) / 2, cell.y + (cell.h - ch) / 2, cw, ch);
        }
        WinBox { content, border: b, size }
    }

    pub fn win_out(&self, w: &Win) -> Option<&Output> {
        self.out(self.wss.get(&w.ws)?.out)
    }

    pub fn ws_visible(&self, id: i32) -> bool {
        self.outs.iter().any(|o| o.ws == id || o.special == Some(id))
    }

    /// Yeri kaydırmalı şeritte olan pencere mi (yüzen ve tam ekran olanlar değil).
    pub fn scrolls(&self, w: &Win) -> bool {
        self.cfg.general.layout == LayoutKind::Scroll && !w.floating && w.fs == 0
    }

    /// Pencerenin bir parçası şu an ekranda mı.
    pub fn win_visible(&self, w: &Win) -> bool {
        self.win_shown(w)
            && (!self.scrolls(w) || self.win_out(w).is_none_or(|o| !w.rect.intersect(&o.usable).is_empty()))
    }

    /// Alanı açık ve tam ekranın arkasında değil; şeritte görünümün dışına kaymış olabilir.
    pub fn win_shown(&self, w: &Win) -> bool {
        w.mapped
            && self.ws_visible(w.ws)
            && self.wss.get(&w.ws).and_then(|s| s.fullscreen).is_none_or(|f| {
                f == w.id || w.above_fs || w.pinned || self.wins.get(&f).is_some_and(|f| f.fs == 1 && w.floating)
            })
    }

    /// Yeni pencerelerin açılacağı alan: açık özel alan, yoksa etkin alan.
    pub fn current_ws(&self) -> i32 {
        self.out(self.focused_out).map_or(1, |o| o.special.unwrap_or(o.ws))
    }

    pub fn ensure_ws(&mut self, id: i32, name: Option<String>) {
        if self.wss.contains_key(&id) {
            return;
        }
        let out = self.focused_out;
        let home = self.out(out).map(|o| o.info.name.clone()).unwrap_or_default();
        let layout = new_layout(&self.cfg);
        let name = name.unwrap_or_else(|| id.to_string());
        self.wss.insert(id, Workspace { id, name, out, home, layout, fullscreen: None });
    }

    pub fn rebuild_layouts(&mut self) {
        let kind = self.cfg.general.layout;
        let areas: Vec<(i32, Rect)> =
            self.wss.values().map(|w| (w.id, self.out(w.out).map_or(Rect::default(), |o| o.usable))).collect();
        for (id, area) in areas {
            let fresh = new_layout(&self.cfg);
            let Some(w) = self.wss.get_mut(&id) else { continue };
            let before = std::mem::replace(&mut w.layout, fresh);
            let old = before.windows();
            let mut last = None;
            // Master'da yeni pencere ana olur; sıra korunsun diye tersten eklenir.
            let order: Vec<u64> = if kind == LayoutKind::Master { old.into_iter().rev().collect() } else { old };
            for win in order {
                w.layout.insert(win, last, lrect(area));
                last = Some(win);
                if let Some(k) = self.wins.get_mut(&win) {
                    k.column = before.width(win).or(k.column);
                    w.layout.set_width(win, k.column);
                }
            }
            let recent = self.split_target(id);
            if let Some(w) = self.wss.get_mut(&id) {
                w.layout.reveal(recent);
            }
        }
        self.dirty_layout = true;
    }

    fn tile(&mut self, ws: i32, wid: Wid, target: Option<Wid>, area: Rect) {
        if let Some(s) = self.wss.get_mut(&ws) {
            s.layout.insert(wid, target, lrect(area));
            s.layout.set_width(wid, self.wins.get(&wid).and_then(|w| w.column));
        }
    }

    fn untile(&mut self, ws: i32, wid: Wid) {
        let Some(s) = self.wss.get_mut(&ws) else { return };
        if let (Some(k), Some(w)) = (s.layout.width(wid), self.wins.get_mut(&wid)) {
            w.column = Some(k);
        }
        s.layout.remove(wid);
    }

    /// Şeridi, pencere bütünüyle görünecek kadar kaydırır.
    pub fn reveal(&mut self, wid: Wid) {
        let Some(w) = self.wins.get(&wid).filter(|w| w.mapped && !w.floating) else { return };
        if let Some(s) = self.wss.get_mut(&w.ws) {
            self.dirty_layout |= s.layout.reveal(Some(wid));
        }
    }

    /// Kapanan ya da taşınan sütunun yerine odaklanacak komşusu: son kullanılanı.
    fn strip_neighbor(&self, wid: Wid) -> Option<Wid> {
        let w = self.wins.get(&wid).filter(|w| !w.floating && self.cfg.general.layout == LayoutKind::Scroll)?;
        let (l, area) = (&self.wss.get(&w.ws)?.layout, lrect(self.win_out(w)?.usable));
        let near = [Dir::Left, Dir::Right].into_iter().filter_map(|d| self.wins.get(&l.neighbor(wid, d, area)?));
        near.max_by_key(|w| w.focus_at).map(|w| w.id)
    }

    /// `next` görünür bir alandaysa odağı ona, değilse son kullanılana verir.
    fn focus_after(&mut self, next: Option<Wid>) {
        match next.filter(|n| self.wins.get(n).is_some_and(|w| self.win_shown(w) && w.ws == self.current_ws())) {
            Some(n) => self.focus_window(Some(n)),
            None => self.focus_best(),
        }
    }

    pub fn cycle_width(&mut self, wid: Wid) {
        let Some(w) = self.wins.get(&wid).filter(|w| self.scrolls(w)) else { return };
        if self.wss.get_mut(&w.ws).is_some_and(|s| s.layout.cycle_width(wid, &self.cfg.scroll.widths)) {
            self.reveal(wid);
            self.dirty_layout = true;
        }
    }

    /// `SUPER+alan+n`'deki sıra: döşenenler soldan sağa (sonra yukarıdan aşağı), ardından yüzenler aynı kuralla.
    pub fn windows_in_order(&self, ws: i32) -> Vec<Wid> {
        let Some(s) = self.wss.get(&ws) else { return Vec::new() };
        let area = self.out(s.out).map_or(Rect::default(), |o| o.usable);
        let g = &self.cfg.general;
        // Bekleyen yerleşim olabilir; sıra pencerelerin eski yerine değil düzene göredir.
        let mut v: Vec<(bool, i32, i32, Wid)> =
            s.layout.arrange(lrect(area), g.gaps_in, g.gaps_out).into_iter().map(|(w, r)| (false, r.x, r.y, w)).collect();
        v.extend(self.wins.values().filter(|w| w.mapped && w.ws == ws && w.floating).map(|w| (true, w.rect.x, w.rect.y, w.id)));
        v.sort_unstable();
        v.into_iter().map(|w| w.3).collect()
    }

    // ---- yerleşim ----

    pub fn arrange(&mut self) {
        self.arrange_layers();
        let g = (self.cfg.general.gaps_in, self.cfg.general.gaps_out);
        let mut rects = Vec::new();
        for ws in self.wss.values() {
            if let Some(o) = self.out(ws.out) {
                rects.extend(ws.layout.arrange(lrect(o.usable), g.0, g.1));
            }
        }
        let mut slid = Vec::new();
        for (id, r) in rects {
            if let Some(w) = self.wins.get_mut(&id) {
                if w.rect.x != r.x {
                    slid.push(w.surf);
                }
                w.rect = from_l(r);
            }
        }
        if self.cfg.general.layout == LayoutKind::Scroll {
            // Açık menü ve ipuçları, sütunla birlikte ekran dışına taşınmasın.
            slid.into_iter().for_each(|s| self.dismiss_children(s));
        }
        let ids: Vec<Wid> = self.wins.values().filter(|w| w.mapped).map(|w| w.id).collect();
        for id in ids {
            self.update_conf(id, false);
            let Some(w) = self.wins.get(&id) else { continue };
            let (sid, out) = (w.surf, self.wss.get(&w.ws).map(|s| s.out));
            if self.surfs.get(&sid).is_some_and(|s| s.out != out) {
                self.set_tree_output(sid, out);
                self.foreign_output(id);
            }
        }
        self.schedule_all();
    }

    /// Pencerenin olması gereken durumunu bildirir; görünen pencerenin boyutu değiştiyse çıktı,
    /// istemci yetişene dek eski kareyi tutar.
    pub fn update_conf(&mut self, wid: Wid, force: bool) {
        let Some(w) = self.wins.get(&wid) else { return };
        let Some(o) = self.win_out(w) else { return };
        let (b, visible, oid) = (self.win_box(w, o), self.win_visible(w), o.id);
        let conf = Conf {
            w: b.size.0,
            h: b.size.1,
            active: self.active == Some(wid),
            fullscreen: w.fs == 2,
            maximized: w.fs == 1,
            tiled: w.fs == 0,
            resizing: w.resizing.is_some(),
            // Odaktaki sütun şu an dışarıda olsa bile birazdan görünecek.
            suspended: !visible && self.active != Some(wid),
            bounds: (o.usable.w, o.usable.h),
        };
        let (old, fixed) = (w.sent.as_ref().map(|c| (c.w, c.h)), w.floating && w.fs == 0);
        let resized = old.is_some_and(|s| s != (conf.w, conf.h));
        if let Some(serial) = self.send_conf(wid, conf, force) {
            if let Some(w) = self.wins.get_mut(&wid) {
                w.sent_serial = serial;
            }
            if resized && visible && !fixed {
                self.begin_hold(oid, wid, serial);
            }
        }
    }

    pub fn reconfigure(&mut self, wid: Wid) {
        match self.wins.get(&wid) {
            Some(w) if w.mapped => self.update_conf(wid, true),
            Some(w) if w.initial => self.initial_configure(wid),
            _ => {}
        }
    }

    fn should_float(&self, w: &Win) -> bool {
        let fixed = |a: i32, b: i32| a > 0 && a == b;
        w.parent.is_some()
            || (fixed(w.pend_min.0, w.pend_max.0) && fixed(w.pend_min.1, w.pend_max.1))
            || self.cfg.rules_for(&w.app_id, &w.title).float
    }

    fn target_ws(&self, w: &Win) -> i32 {
        match self.cfg.rules_for(&w.app_id, &w.title).workspace {
            0 => w.parent.and_then(|p| self.wins.get(&p)).filter(|p| p.mapped).map_or(self.current_ws(), |p| p.ws),
            n => n as i32,
        }
    }

    /// Yeni pencerenin bölünecek komşusu.
    fn split_target(&self, ws: i32) -> Option<Wid> {
        self.wins
            .values()
            .filter(|w| w.mapped && w.ws == ws && !w.floating)
            .max_by_key(|w| w.focus_at)
            .map(|w| w.id)
    }

    /// Pencere açılmadan önce alacağı boyutu bildirir: ilk kare doğru boyutta gelir.
    pub fn initial_configure(&mut self, wid: Wid) {
        let Some(w) = self.wins.get(&wid) else { return };
        let rules = self.cfg.rules_for(&w.app_id, &w.title);
        let (float, full, ws) = (self.should_float(w), w.want_fullscreen || rules.fullscreen, self.target_ws(w));
        let (border, sid) = (rules.border, w.surf);
        self.ensure_ws(ws, None);
        let target = self.split_target(ws);
        let Some(oid) = self.wss.get(&ws).map(|w| w.out) else { return };
        let Some(area) = self.out(oid).map(|o| o.usable) else {
            // Hiç ekran yok: boyutu istemci seçsin.
            self.send_conf(wid, Conf { tiled: true, ..Conf::default() }, true);
            return;
        };
        let g = (self.cfg.general.gaps_in, self.cfg.general.gaps_out);
        let mut rect = Rect::default();
        if !float && !full
            && let Some(l) = self.wss.get_mut(&ws).map(|w| &mut w.layout)
        {
            // Ekle + çıkar düzeni aynen geri verir (jw-layout sözleşmesi).
            l.insert(wid, target, lrect(area));
            l.set_width(wid, self.wins.get(&wid).and_then(|w| w.column));
            rect = l.arrange(lrect(area), g.0, g.1).iter().find(|r| r.0 == wid).map_or(area, |r| from_l(r.1));
            l.remove(wid);
        }
        if let Some(w) = self.wins.get_mut(&wid) {
            w.ws = ws;
            w.border = border;
            w.rect = rect;
            w.floating = float;
            w.fs = if full { 2 } else { 0 };
        }
        let (Some(w), Some(o)) = (self.wins.get(&wid), self.out(oid)) else { return };
        let size = self.win_box(w, o).size;
        let conf = Conf {
            w: size.0,
            h: size.1,
            active: true,
            fullscreen: full,
            tiled: !full,
            bounds: (area.w, area.h),
            ..Conf::default()
        };
        if let Some(w) = self.wins.get_mut(&wid) {
            w.fs = 0;
        }
        self.set_tree_output(sid, Some(oid));
        self.send_conf(wid, conf, true);
    }

    pub fn map_window(&mut self, wid: Wid) {
        let Some(w) = self.wins.get(&wid) else { return };
        let rules = self.cfg.rules_for(&w.app_id, &w.title);
        let (float, ws) = (self.should_float(w), self.target_ws(w));
        let (sid, parent, full) = (w.surf, w.parent, w.want_fullscreen || rules.fullscreen);
        self.ensure_ws(ws, None);
        self.focus_seq += 1;
        let (seq, target) = (self.focus_seq, self.split_target(ws));
        let geo = self.geometry(sid);
        let oid = self.wss.get(&ws).map_or(0, |w| w.out);
        let area = self.out(oid).map_or(Rect::new(0, 0, 1280, 800), |o| o.usable);
        let anchor = parent.and_then(|p| self.wins.get(&p)).filter(|p| p.mapped && p.ws == ws).map_or(area, |p| p.rect);
        let bs = if rules.border { self.cfg.general.border_size } else { 0 };
        let Some(w) = self.wins.get_mut(&wid) else { return };
        w.mapped = true;
        w.ws = ws;
        w.floating = float || rules.pin;
        w.pinned = rules.pin;
        w.opacity = rules.opacity as f32;
        w.border = rules.border;
        w.initial_app_id = w.app_id.clone();
        w.initial_title = w.title.clone();
        w.size = (geo.w, geo.h);
        w.want = w.size;
        w.raised = seq;
        w.above_fs = w.floating;
        if w.floating {
            w.rect = center(anchor, (geo.w + 2 * bs, geo.h + 2 * bs), area);
            w.float_rect = Some(w.rect);
        }
        let (class, title, floating) = (w.app_id.clone(), w.title.clone(), w.floating);
        if !floating {
            self.tile(ws, wid, target, area);
        }
        info!("pencere açıldı: {wid:#x} '{class}' alan {ws}{}", if floating { ", yüzen" } else { "" });
        self.set_tree_output(sid, Some(oid));
        let wname = self.wss.get(&ws).map(|w| w.name.clone()).unwrap_or_default();
        self.ipc_events.push(IpcEvent::OpenWindow { addr: wid, workspace: wname, class, title });
        self.foreign_new(wid);
        self.dirty_layout = true;
        if self.ws_visible(ws) {
            // Döşenen yeni pencere tam ekranın arkasında görünmeden kalmasın.
            if !floating && let Some(f) = self.wss.get(&ws).and_then(|w| w.fullscreen) {
                self.set_fullscreen(f, 0);
            }
            self.focus_window(Some(wid));
        }
        if full {
            self.set_fullscreen(wid, 2);
        }
    }

    pub fn unmap_window(&mut self, wid: Wid) {
        let next = self.strip_neighbor(wid);
        let Some(w) = self.wins.get_mut(&wid) else { return };
        w.mapped = false;
        w.fs = 0;
        w.want_fullscreen = false;
        let (ws, sid) = (w.ws, w.surf);
        info!("pencere kapandı: {wid:#x} '{}'", w.app_id);
        self.dismiss_children(sid);
        self.untile(ws, wid);
        if let Some(s) = self.wss.get_mut(&ws) {
            if s.fullscreen == Some(wid) {
                s.fullscreen = None;
                self.ipc_events.push(IpcEvent::Fullscreen(false));
            }
        }
        for o in &mut self.outs {
            o.hold.retain(|h| h.0 != wid);
        }
        self.ptr_grab_window_gone(wid);
        self.ipc_events.push(IpcEvent::CloseWindow { addr: wid });
        self.foreign_closed(wid);
        self.dirty_layout = true;
        if self.active == Some(wid) {
            self.active = None;
            self.focus_after(next);
        }
    }

    /// Eşlenmiş pencere commit'i: beklenen boyut geldi mi, yüzen boyut değişti mi.
    pub fn window_committed(&mut self, wid: Wid) {
        let Some(w) = self.wins.get(&wid) else { return };
        let geo = self.geometry(w.surf);
        let bs = if w.border { self.cfg.general.border_size } else { 0 };
        let committed = w.committed;
        let Some(w) = self.wins.get_mut(&wid) else { return };
        if w.floating && w.fs == 0 && (geo.w, geo.h) != w.size {
            // Sol/üst kenardan tutulduysa karşı kenar sabit kalır.
            if let Some((ex, ey)) = w.resizing {
                w.rect.x += if ex < 0 { w.size.0 - geo.w } else { 0 };
                w.rect.y += if ey < 0 { w.size.1 - geo.h } else { 0 };
            }
            w.size = (geo.w, geo.h);
            if committed >= w.sent_serial {
                w.want = w.size;
            }
            (w.rect.w, w.rect.h) = (geo.w + 2 * bs, geo.h + 2 * bs);
            w.float_rect = Some(w.rect);
            self.dirty_pointer = true;
        }
        let mut done = Vec::new();
        for o in &mut self.outs {
            if !o.hold.is_empty() {
                o.hold.retain(|h| h.0 != wid || h.1 > committed);
                if o.hold.is_empty() {
                    done.push(o.id);
                }
            }
        }
        for o in done {
            self.release_hold(o, "istemciler hazır");
        }
    }

    // ---- odak ----

    pub fn focus_window(&mut self, wid: Option<Wid>) {
        self.focus_only(wid);
        if let Some(w) = wid {
            self.reveal(w);
        }
    }

    /// Fareyle odak: şerit yerinde kalır, yoksa sütunlar işaretçinin altından kayardı.
    pub fn focus_still(&mut self, wid: Wid) {
        self.focus_only(Some(wid));
        // Bekleyen bir kaydırma varsa ona dokunulmaz.
        if !self.dirty_layout && let Some(s) = self.wins.get(&wid).and_then(|w| self.wss.get_mut(&w.ws)) {
            s.layout.reveal(None);
        }
    }

    fn focus_only(&mut self, wid: Option<Wid>) {
        let wid = wid.filter(|w| self.wins.get(w).is_some_and(|w| w.mapped));
        if let Some(w) = wid {
            self.focus_seq += 1;
            let seq = self.focus_seq;
            if let Some(o) = self.wins.get(&w).and_then(|w| self.wss.get(&w.ws)).map(|w| w.out) {
                self.focus_output(o);
            }
            if let Some(w) = self.wins.get_mut(&w) {
                w.focus_at = seq;
                w.urgent = false;
                w.above_fs |= w.floating;
            }
        }
        if self.kb_layer.take().is_some() {
            self.dirty_focus = true;
        }
        let old = std::mem::replace(&mut self.active, wid);
        if old == wid {
            return;
        }
        for w in [old, wid].into_iter().flatten() {
            if self.wins.get(&w).is_some_and(|w| w.mapped) {
                self.update_conf(w, false);
                self.foreign_state(w);
            }
        }
        self.dirty_focus = true;
        self.schedule_all();
        self.active_event();
        if let Some(c) = wid.and_then(|w| self.wins.get(&w)).map(|w| w.client) {
            self.ping(c);
        }
    }

    pub fn active_event(&mut self) {
        let e = match self.active.and_then(|w| self.wins.get(&w)) {
            Some(w) => IpcEvent::ActiveWindow { class: w.app_id.clone(), title: w.title.clone(), addr: Some(w.id) },
            None => IpcEvent::ActiveWindow { class: String::new(), title: String::new(), addr: None },
        };
        self.ipc_events.push(e);
    }

    /// Görünen alanda en son odaklanan pencereye döner.
    pub fn focus_best(&mut self) {
        let best = self.best_window();
        self.focus_window(best);
    }

    pub fn best_window(&self) -> Option<Wid> {
        let ws = self.current_ws();
        let best = self.wins.values().filter(|w| w.ws == ws && self.win_shown(w)).max_by_key(|w| w.focus_at);
        best.map(|w| w.id)
    }

    pub fn focus_output(&mut self, id: u32) {
        if self.focused_out == id {
            return;
        }
        self.focused_out = id;
        let Some(o) = self.out(id) else { return };
        let mon = o.info.name.clone();
        let ws = self.ws_ref(o.ws);
        self.ipc_events.push(IpcEvent::FocusedMon { mon, ws });
    }

    pub fn ws_ref(&self, id: i32) -> WsRef {
        WsRef { id, name: self.wss.get(&id).map_or_else(|| id.to_string(), |w| w.name.clone()) }
    }

    pub fn raise(&mut self, wid: Wid) {
        self.focus_seq += 1;
        let seq = self.focus_seq;
        if let Some(w) = self.wins.get_mut(&wid).filter(|w| w.floating) {
            w.raised = seq;
            self.dirty_pointer = true;
            self.schedule_all();
        }
    }

    /// Pencereyi görünür yapıp odaklar (IPC, etkinleştirme, görev çubuğu).
    pub fn show_window(&mut self, wid: Wid) {
        let Some(w) = self.wins.get(&wid).filter(|w| w.mapped) else { return };
        let ws = w.ws;
        if !self.ws_visible(ws) {
            self.show_ws(ws);
        }
        self.uncover(wid);
        self.focus_window(Some(wid));
        self.raise(wid);
    }

    /// Döşenen pencere tam ekranın arkasında kalacaksa tam ekran kapanır; yüzen onun üstünde görünür.
    fn uncover(&mut self, wid: Wid) {
        let Some(w) = self.wins.get(&wid).filter(|w| !w.floating) else { return };
        if let Some(f) = self.wss.get(&w.ws).and_then(|s| s.fullscreen).filter(|f| *f != wid) {
            self.set_fullscreen(f, 0);
        }
    }

    pub fn focus_dir(&mut self, d: Direction) {
        let strip = self.active.and_then(|a| self.wins.get(&a)).filter(|w| self.scrolls(w));
        if let Some(w) = strip.filter(|_| matches!(d, Direction::Left | Direction::Right)) {
            // Görünümün dışındaki komşu, yandaki ekranın penceresiyle karışmasın diye şeride bakılır.
            let area = self.win_out(w).map_or(Rect::default(), |o| o.usable);
            let next = self.wss.get(&w.ws).and_then(|s| s.layout.neighbor(w.id, ldir(d), lrect(area)));
            if next.is_some() {
                self.focus_window(next);
            } else if let Some(o) = self.output_in(d) {
                self.focus_output(o);
                self.active_none_then_best();
            }
            return;
        }
        let list: Vec<(u64, jw_layout::Rect)> = self
            .wins
            .values()
            .filter(|w| self.win_visible(w))
            .filter(|w| self.win_out(w).is_none_or(|o| o.special.is_none_or(|s| w.ws == s)))
            .map(|w| match self.win_out(w).filter(|_| self.scrolls(w)) {
                Some(o) => (w.id, lrect(w.rect.intersect(&o.usable))),
                None => (w.id, lrect(w.rect)),
            })
            .collect();
        if let Some(n) = self.active.and_then(|a| jw_layout::neighbor(&list, a, ldir(d))) {
            self.focus_window(Some(n));
            self.raise(n);
        } else if let Some(o) = self.output_in(d) {
            self.focus_output(o);
            self.active_none_then_best();
        }
    }

    fn active_none_then_best(&mut self) {
        self.focus_best();
        if self.active.is_none() {
            self.dirty_focus = true;
        }
    }

    /// Odaktaki çıktının o yöndeki komşusu.
    fn output_in(&self, d: Direction) -> Option<u32> {
        let list: Vec<(u64, jw_layout::Rect)> = self.outs.iter().map(|o| (o.id as u64, lrect(o.logical()))).collect();
        jw_layout::neighbor(&list, self.focused_out as u64, ldir(d)).map(|o| o as u32)
    }

    pub fn move_dir(&mut self, d: Direction) {
        let Some(wid) = self.active else { return };
        let Some(w) = self.wins.get(&wid) else { return };
        let (ws, floating) = (w.ws, w.floating);
        let Some(area) = self.win_out(w).map(|o| o.usable) else { return };
        if floating {
            let g = self.cfg.general.gaps_out;
            let Some(w) = self.wins.get_mut(&wid) else { return };
            match d {
                Direction::Left => w.rect.x = area.x + g,
                Direction::Right => w.rect.x = area.x + area.w - g - w.rect.w,
                Direction::Up => w.rect.y = area.y + g,
                Direction::Down => w.rect.y = area.y + area.h - g - w.rect.h,
            }
            w.float_rect = Some(w.rect);
            self.dirty_pointer = true;
            return self.schedule_all();
        }
        let Some(s) = self.wss.get_mut(&ws) else { return };
        if let Some(n) = s.layout.neighbor(wid, ldir(d), lrect(area)) {
            s.layout.swap(wid, n);
            self.dirty_layout = true;
            self.reveal(wid);
        } else if let Some(o) = self.output_in(d).and_then(|o| self.out(o)).map(|o| o.ws) {
            self.move_to_ws(wid, o, true);
        }
    }

    // ---- çalışma alanları ----

    pub fn resolve_ws(&self, t: WorkspaceTarget) -> i32 {
        let cur = self.out(self.focused_out).map_or(1, |o| o.ws);
        match t {
            WorkspaceTarget::Id(n) => n as i32,
            WorkspaceTarget::Relative(d) => (cur + d).clamp(1, self.cfg.general.workspaces as i32),
            WorkspaceTarget::Existing(d) => {
                let ids: Vec<i32> = self
                    .wss
                    .keys()
                    .copied()
                    .filter(|i| *i > 0 && (self.ws_visible(*i) || self.wins.values().any(|w| w.mapped && w.ws == *i)))
                    .collect();
                match ids.iter().position(|i| *i == cur) {
                    Some(at) => ids[(at as i32 + d).rem_euclid(ids.len() as i32) as usize],
                    None => cur,
                }
            }
        }
    }

    /// Alanı bulunduğu çıktıda gösterir. Özel alan (negatif kimlik) üstte açılır.
    pub fn show_ws(&mut self, id: i32) {
        self.ensure_ws(id, None);
        let Some(oid) = self.wss.get(&id).map(|w| w.out) else { return };
        let Some(o) = self.outs.iter_mut().find(|o| o.id == oid) else { return };
        let mon = o.info.name.clone();
        if id < 0 {
            if o.special != Some(id) {
                o.special = Some(id);
                let ws = Some(self.ws_ref(id));
                self.ipc_events.push(IpcEvent::ActiveSpecial { ws, mon });
            }
        } else {
            // Özel alan açık kalsaydı istenen alanı örter, yeni pencereler de oraya giderdi.
            if o.special.take().is_some() {
                self.ipc_events.push(IpcEvent::ActiveSpecial { ws: None, mon });
            }
            if o.ws != id {
                let old = std::mem::replace(&mut o.ws, id);
                o.prev_ws = old;
                for w in self.wins.values_mut().filter(|w| w.pinned && w.ws == old) {
                    w.ws = id;
                }
                let name = self.ws_ref(id).name;
                self.ipc_events.push(IpcEvent::Workspace { id, name });
            }
        }
        debug!("çalışma alanı {id}");
        self.focus_output(oid);
        self.dismiss_popups();
        self.focus_best();
        self.dirty_layout = true;
        self.dirty_focus = true;
    }

    pub fn switch_ws(&mut self, id: i32) {
        let covered = id > 0 && self.out(self.focused_out).is_some_and(|o| o.special.is_some());
        if !covered && self.ws_visible(id) && self.wss.get(&id).map(|w| w.out) == Some(self.focused_out) {
            return;
        }
        // Boş alan nerede kalmış olursa olsun odaktaki ekranda açılır.
        if !self.ws_visible(id) && !self.wins.values().any(|w| w.mapped && w.ws == id) {
            self.wss.remove(&id);
        }
        self.show_ws(id);
    }

    pub fn special_id(&mut self, name: &str) -> i32 {
        let full = format!("special:{}", if name.is_empty() { "special" } else { name });
        if let Some(w) = self.wss.values().find(|w| w.name == full) {
            return w.id;
        }
        let id = if full == "special:special" { -99 } else { -98 };
        // Olağan aralık dolunca aşağı doğru sürer: iki ad bir kimliği paylaşmaz.
        let id = (id..-1).chain((i32::MIN..-99).rev()).find(|i| !self.wss.contains_key(i)).unwrap_or(-1);
        self.ensure_ws(id, Some(full));
        id
    }

    pub fn toggle_special(&mut self, name: &str) {
        let id = self.special_id(name);
        let out = self.focused_out;
        if let Some(o) = self.outs.iter_mut().find(|o| o.special == Some(id)) {
            o.special = None;
            let mon = o.info.name.clone();
            let same = o.id == out;
            self.ipc_events.push(IpcEvent::ActiveSpecial { ws: None, mon });
            self.dirty_layout = true;
            if same {
                self.focus_best();
                self.dirty_focus = true;
                return;
            }
        }
        if let Some(w) = self.wss.get_mut(&id) {
            w.out = out;
        }
        self.show_ws(id);
    }

    /// `follow`: hedef alan görünür olur ve pencere odakta kalır. Değilse odak bulunduğu alanda kalır; hedef başka ekranda
    /// açık olsa bile oradaki görünüm ve odak değişmez.
    pub fn move_to_ws(&mut self, wid: Wid, id: i32, follow: bool) {
        let Some(old) = self.wins.get(&wid).filter(|w| w.mapped && w.ws != id).map(|w| w.ws) else { return };
        self.ensure_ws(id, None);
        let target = self.split_target(id);
        let next = self.strip_neighbor(wid);
        let was_fs = self.wins.get(&wid).map_or(0, |w| w.fs);
        self.set_fullscreen(wid, 0);
        let area = |s: &Server, ws: i32| s.wss.get(&ws).and_then(|w| s.out(w.out)).map_or(Rect::default(), |o| o.usable);
        let (from, to) = (area(self, old), area(self, id));
        self.untile(old, wid);
        let Some(w) = self.wins.get_mut(&wid) else { return };
        w.ws = id;
        if w.floating {
            w.rect = w.rect.translate(to.x - from.x, to.y - from.y);
            w.float_rect = Some(w.rect);
        } else {
            self.tile(id, wid, target, to);
        }
        let ws = self.ws_ref(id);
        self.ipc_events.push(IpcEvent::MoveWindow { addr: wid, ws });
        self.dirty_layout = true;
        if was_fs != 0 {
            self.set_fullscreen(wid, was_fs);
        }
        if follow {
            if !self.ws_visible(id) {
                self.show_ws(id);
            }
            self.uncover(wid);
            self.focus_window(Some(wid));
        } else if self.active == Some(wid) {
            self.focus_after(next);
        }
    }

    // ---- pencere durumları ----

    pub fn set_fullscreen(&mut self, wid: Wid, mode: u8) {
        let Some(w) = self.wins.get_mut(&wid).filter(|w| w.mapped && w.fs != mode) else { return };
        w.fs = mode;
        let ws = w.ws;
        let mut other = None;
        if let Some(s) = self.wss.get_mut(&ws) {
            if mode != 0 {
                other = s.fullscreen.replace(wid).filter(|f| *f != wid);
            } else if s.fullscreen == Some(wid) {
                s.fullscreen = None;
            }
        }
        if let Some(o) = other.and_then(|o| self.wins.get_mut(&o)) {
            o.fs = 0;
        }
        for k in self.wins.values_mut().filter(|k| k.ws == ws) {
            k.above_fs = mode != 0 && k.parent == Some(wid);
        }
        self.ipc_events.push(IpcEvent::Fullscreen(mode != 0));
        self.foreign_state(wid);
        self.dirty_layout = true;
        if self.active == Some(wid) {
            self.reveal(wid);
        }
    }

    pub fn toggle_float(&mut self, wid: Wid) {
        let Some(w) = self.wins.get(&wid).filter(|w| w.mapped) else { return };
        let (ws, floating) = (w.ws, w.floating);
        self.set_fullscreen(wid, 0);
        let Some(area) = self.wins.get(&wid).and_then(|w| self.win_out(w)).map(|o| o.usable) else { return };
        let target = self.split_target(ws);
        let bs = self.cfg.general.border_size;
        let geo = self.wins.get(&wid).map(|w| self.geometry(w.surf)).unwrap_or_default();
        let Some(w) = self.wins.get_mut(&wid) else { return };
        w.size = (geo.w, geo.h);
        w.floating = !floating;
        if floating {
            w.pinned = false;
            self.tile(ws, wid, target, area);
            if self.active == Some(wid) {
                self.reveal(wid);
            }
        } else {
            let r = w.float_rect.unwrap_or_else(|| center(area, (area.w * 2 / 3, area.h * 2 / 3), area));
            let b = if w.border { bs } else { 0 };
            w.rect = r;
            w.want = ((r.w - 2 * b).max(1), (r.h - 2 * b).max(1));
            // İstemci yeni boyutla commit edene dek eski içerik yeni köşede görünür.
            self.untile(ws, wid);
        }
        self.raise(wid);
        self.ipc_events.push(IpcEvent::ChangeFloating { addr: wid, floating: !floating });
        self.dirty_layout = true;
    }

    pub fn set_pinned(&mut self, wid: Wid) {
        let Some(w) = self.wins.get_mut(&wid).filter(|w| w.mapped && w.floating) else { return };
        w.pinned = !w.pinned;
        let pinned = w.pinned;
        self.ipc_events.push(IpcEvent::Pin { addr: wid, pinned });
        self.schedule_all();
    }

    pub fn resize_by(&mut self, wid: Wid, dx: i32, dy: i32) {
        let Some(w) = self.wins.get(&wid).filter(|w| w.mapped && w.fs == 0) else { return };
        let (ws, floating) = (w.ws, w.floating);
        let Some(area) = self.win_out(w).map(|o| o.usable) else { return };
        if floating {
            let Some(w) = self.wins.get_mut(&wid) else { return };
            w.want = clamp_size(w, (w.want.0.saturating_add(dx), w.want.1.saturating_add(dy)));
            self.update_conf(wid, false);
        } else if self.wss.get_mut(&ws).is_some_and(|s| s.layout.resize(wid, dx, dy, lrect(area))) {
            self.dirty_layout = true;
            if self.active == Some(wid) {
                self.reveal(wid);
            }
        }
    }

    pub fn move_by(&mut self, wid: Wid, dx: i32, dy: i32) {
        if let Some(w) = self.wins.get_mut(&wid).filter(|w| w.mapped && w.floating) {
            let k = |v: i32, d: i32| v.saturating_add(d).clamp(-(1 << 20), 1 << 20);
            (w.rect.x, w.rect.y) = (k(w.rect.x, dx), k(w.rect.y, dy));
            w.float_rect = Some(w.rect);
            self.dirty_pointer = true;
            self.schedule_all();
        }
    }

    pub fn close_window(&mut self, wid: Wid) {
        if let Some(w) = self.wins.get(&wid) {
            let (c, o) = (w.client, w.obj);
            self.ev(c, o, jw_wire::proto::xdg_toplevel::ev::CLOSE, &[]);
        }
    }

    pub fn title_changed(&mut self, wid: Wid) {
        let Some(w) = self.wins.get(&wid).filter(|w| w.mapped) else { return };
        let title = w.title.clone();
        self.ipc_events.push(IpcEvent::WindowTitle { addr: wid, title });
        if self.active == Some(wid) {
            self.active_event();
        }
        self.foreign_title(wid);
        self.reapply_rules();
    }

    /// Yalnızca görünüm kuralları sonradan uygulanır; yüzme/alan kuralları açılışta bir kez işler.
    pub fn reapply_rules(&mut self) {
        self.reapply_rules_from(self.cfg.general.border_size);
    }

    /// `old_bs`: pencerelerin şu anki dikdörtgenlerinin içerdiği kenarlık kalınlığı.
    pub fn reapply_rules_from(&mut self, old_bs: i32) {
        let bs = self.cfg.general.border_size;
        let mut changed = false;
        for w in self.wins.values_mut().filter(|w| w.mapped) {
            let r = self.cfg.rules_for(&w.app_id, &w.title);
            let before = if w.border { old_bs } else { 0 };
            if (w.opacity, w.border) != (r.opacity as f32, r.border) {
                (w.opacity, w.border) = (r.opacity as f32, r.border);
                changed = true;
            }
            // Yüzen dikdörtgen kenarlığı içerir; içerik boyutu değişmediğinden commit gelip düzeltmez.
            let d = 2 * (if w.border { bs } else { 0 } - before);
            if d != 0 {
                if w.floating {
                    (w.rect.w, w.rect.h) = (w.rect.w + d, w.rect.h + d);
                }
                if let Some(f) = &mut w.float_rect {
                    (f.w, f.h) = (f.w + d, f.h + d);
                }
                changed = true;
            }
        }
        if changed {
            self.dirty_layout = true;
        }
    }

    // ---- eylemler ----

    pub fn action(&mut self, a: &Action) {
        match a {
            Action::Exec(c) => {
                let _ = self.exec(c);
            }
            Action::Quit => {
                info!("çıkış kısayolu");
                self.running = false;
            }
            Action::Reload => self.reload_config(),
            Action::Focus(d) => self.focus_dir(*d),
            Action::MoveWindow(d) => self.move_dir(*d),
            Action::Workspace(t) => {
                let id = self.resolve_ws(*t);
                self.switch_ws(id);
            }
            Action::ToggleSpecial(n) => self.toggle_special(n),
            Action::MoveMouse | Action::ResizeMouse => {}
            Action::Close
            | Action::Float
            | Action::Fullscreen
            | Action::ToggleSplit
            | Action::CycleWidth
            | Action::Pseudo
            | Action::MoveToWorkspace(_)
            | Action::MoveToSpecial(_) => {
                if let Some(w) = self.active {
                    self.window_action(w, a);
                }
            }
        }
    }

    fn window_action(&mut self, wid: Wid, a: &Action) {
        match a {
            Action::Close => self.close_window(wid),
            Action::Float => self.toggle_float(wid),
            Action::Fullscreen => {
                let on = self.wins.get(&wid).is_some_and(|w| w.fs != 0);
                self.set_fullscreen(wid, if on { 0 } else { 2 });
            }
            Action::ToggleSplit => self.toggle_split(wid),
            Action::CycleWidth => self.cycle_width(wid),
            Action::Pseudo => self.toggle_pseudo(wid),
            Action::MoveToWorkspace(t) => {
                let id = self.resolve_ws(*t);
                self.move_to_ws(wid, id, true);
            }
            Action::MoveToSpecial(n) => {
                let id = self.special_id(n);
                self.move_to_ws(wid, id, true);
            }
            _ => {}
        }
    }

    pub fn toggle_split(&mut self, wid: Wid) {
        if let Some(s) = self.wins.get(&wid).map(|w| w.ws).and_then(|w| self.wss.get_mut(&w)) {
            self.dirty_layout |= s.layout.toggle_split(wid);
        }
    }

    pub fn toggle_pseudo(&mut self, wid: Wid) {
        if let Some(w) = self.wins.get_mut(&wid) {
            w.pseudo = !w.pseudo;
            if w.pseudo && w.float_rect.is_none() && !w.floating {
                // İstemcinin kendi istediği boyut bilinmiyor; hücrenin dörtte üçü makul bir başlangıç.
                w.want = (w.rect.w * 3 / 4, w.rect.h * 3 / 4);
            }
            self.dirty_layout = true;
        }
    }

    /// Alan listesindeki değişimi IPC'ye bildirir, boş ve görünmeyen alanları siler.
    pub fn workspace_events(&mut self) {
        let live: std::collections::HashSet<i32> = self
            .wss
            .keys()
            .copied()
            .filter(|i| self.ws_visible(*i) || self.wins.values().any(|w| w.ws == *i && w.mapped))
            .collect();
        let mut evs = Vec::new();
        for id in live.difference(&self.ipc_ws) {
            evs.push(IpcEvent::CreateWorkspace { id: *id, name: self.ws_ref(*id).name });
        }
        for id in self.ipc_ws.difference(&live) {
            evs.push(IpcEvent::DestroyWorkspace { id: *id, name: self.ws_ref(*id).name });
        }
        if !evs.is_empty() {
            // Yeni alan, ona geçiş olayından önce duyurulmalı.
            evs.append(&mut self.ipc_events);
            self.ipc_events = evs;
        }
        let waiting: Vec<i32> = self.wins.values().filter(|w| !w.mapped).map(|w| w.ws).collect();
        self.wss.retain(|i, _| live.contains(i) || waiting.contains(i));
        self.ipc_ws = live;
    }
}

/// `size`'ı `at`'in ortasına koyar, `area`'nın dışına taşırmaz (sığmıyorsa sol üst köşe görünür).
fn center(at: Rect, size: (i32, i32), area: Rect) -> Rect {
    let k = |p: i32, l: i32, s: i32, ap: i32, al: i32| (p + (l - s) / 2).min(ap + al - s).max(ap);
    Rect::new(k(at.x, at.w, size.0, area.x, area.w), k(at.y, at.h, size.1, area.y, area.h), size.0, size.1)
}

/// İstemcinin en küçük/en büyük boyut isteğine uydurur.
pub fn clamp_size(w: &Win, s: (i32, i32)) -> (i32, i32) {
    let k = |v: i32, lo: i32, hi: i32| {
        let v = v.clamp(20, 1 << 15).max(lo);
        if hi > 0 { v.min(hi.max(lo)) } else { v }
    };
    (k(s.0, w.min.0, w.max.0), k(s.1, w.min.1, w.max.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_never_exceeds_and_is_crisp() {
        for s in [1.0, 1.25, 1.5, 1.75, 2.0, 1.333] {
            for n in 2..3000 {
                let w = fit(n, s);
                assert!(px(w, s) <= n, "{n} @ {s}");
                assert!(px(w + 1, s) > n, "{n} @ {s}: daha büyüğü sığardı");
            }
        }
        assert_eq!((fit(1920, 1.5), px(1280, 1.5)), (1280, 1920));
    }

    #[test]
    fn x11_sizes_survive_truncation() {
        for s in [1.0, 1.25, 1.5, 1.75, 2.0, 160.0 / 120.0] {
            for n in 10..3000 {
                let w = fit_x11(n, s);
                let drawn = (w as f64 * s) as i32;
                assert_eq!((drawn, (drawn as f64 / s).ceil() as i32), (px(w, s), w), "{n} @ {s}");
                assert!(fit(n, s) - w <= 2, "{n} @ {s}");
            }
        }
        assert_eq!((fit_x11(1166, 1.5), fit_x11(1200, 1.5), fit_x11(1, 1.5)), (776, 800, 1));
    }

    #[test]
    fn neighbours_share_an_edge() {
        let (a, b) = (px_rect(Rect::new(0, 0, 333, 10), 1.5), px_rect(Rect::new(333, 0, 100, 10), 1.5));
        assert_eq!(a.x + a.w, b.x);
    }

    #[test]
    fn centering_stays_inside() {
        let area = Rect::new(0, 30, 100, 70);
        assert_eq!(center(area, (50, 20), area), Rect::new(25, 55, 50, 20));
        assert_eq!(center(area, (200, 200), area), Rect::new(0, 30, 200, 200));
        assert_eq!(center(Rect::new(80, 80, 20, 20), (50, 50), area), Rect::new(50, 50, 50, 50));
    }
}

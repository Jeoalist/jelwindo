//! Bölge seçimi: dondurulmuş görüntüyü her ekranda karartılmış gösterir, sürükleneni aydınlık bırakır.

use crate::image::{Image, Rect};
use crate::wl::{Msg, Wl};
use jw_sys::Mmap;
use jw_wire::{Arg, proto as p};

const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;
/// evdev KEY_ESC: tuş kodu olduğu için klavye düzeninden bağımsızdır.
const KEY_ESC: u32 = 1;
/// Bundan az oynayan basış tıklamadır (mantıksal piksel).
const CLICK_SLOP: f64 = 4.0;
/// Seçim çerçevesi ve rakamlar (B G R X).
const ACCENT: [u8; 4] = [0xe6, 0xe6, 0xe6, 0xff];
const LABEL_BG: [u8; 4] = [0x1c, 0x1c, 0x1c, 0xff];

// ---- çizim ----

/// 5x7 rakamlar ve `×`; her satırın en anlamlı biti soldadır.
const GLYPHS: [[u8; 7]; 11] = [
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
    [0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
    [0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b00000],
];

/// Görüntüyle aynı boyda, sıkışık B G R X tuval.
struct Target<'a> {
    px: &'a mut [u8],
    bounds: Rect,
}

impl Target<'_> {
    fn rows(&mut self, r: Rect, mut f: impl FnMut(usize, std::ops::Range<usize>, &mut [u8])) {
        let r = r.intersect(&self.bounds);
        let (x, n, line) = (r.x as usize * 4, r.w as usize * 4, self.bounds.w as usize * 4);
        for y in r.y as usize..(r.y + r.h) as usize {
            f(y, x..x + n, &mut self.px[y * line + x..y * line + x + n]);
        }
    }
    fn fill(&mut self, r: Rect, c: [u8; 4]) {
        self.rows(r, |_, _, d| d.as_chunks_mut::<4>().0.fill(c));
    }
    /// Görüntünün yarı parlaklıktaki hali.
    fn dim(&mut self, r: Rect, img: &Image) {
        self.rows(r, |y, x, d| {
            for (d, s) in d.as_chunks_mut::<4>().0.iter_mut().zip(img.row(y)[x].as_chunks::<4>().0) {
                *d = (u32::from_ne_bytes(*s) >> 1 & 0x7f7f_7f7f).to_ne_bytes();
            }
        });
    }
    fn copy(&mut self, r: Rect, img: &Image) {
        self.rows(r, |y, x, d| d.copy_from_slice(&img.row(y)[x]));
    }
}

/// Boyut yazısının kutusu: seçimin sağ altında, yer yoksa seçimin içinde.
fn label_box(sel: Rect, chars: usize, k: i32, bounds: Rect) -> Rect {
    let (w, h) = ((chars as i32 * 6 - 1 + 6) * k, 13 * k);
    let below = sel.y + sel.h + 3 * k;
    let y = if below + h <= bounds.h { below } else { sel.y + sel.h - h - 3 * k };
    Rect::new((sel.x + sel.w - w).clamp(0, (bounds.w - w).max(0)), y.max(0), w, h)
}

/// `erase`'i karartılmış görüntüye döndürür, sonra seçimi çizer. Seçimin kapladığı alanı döner.
fn paint(px: &mut [u8], img: &Image, erase: Rect, sel: Option<Rect>, scale: f64) -> Rect {
    let bounds = img.bounds();
    let mut t = Target { px, bounds };
    t.dim(erase, img);
    let Some(sel) = sel else { return Rect::default() };
    let line = (scale.round() as i32).clamp(1, 8);
    let frame = sel.grow(line);
    t.fill(Rect::new(frame.x, frame.y, frame.w, line), ACCENT);
    t.fill(Rect::new(frame.x, sel.y + sel.h, frame.w, line), ACCENT);
    t.fill(Rect::new(frame.x, sel.y, line, sel.h), ACCENT);
    t.fill(Rect::new(sel.x + sel.w, sel.y, line, sel.h), ACCENT);
    t.copy(sel, img);

    let text = format!("{}×{}", sel.w, sel.h);
    let k = ((scale * 2.0).round() as i32).clamp(1, 16);
    let b = label_box(sel, text.chars().count(), k, bounds);
    t.fill(b, LABEL_BG);
    for (i, c) in text.chars().enumerate() {
        let glyph = GLYPHS[c.to_digit(10).unwrap_or(10) as usize];
        let x = b.x + (3 + 6 * i as i32) * k;
        for (row, bits) in glyph.iter().enumerate() {
            for col in (0..5).filter(|c| bits >> (4 - c) & 1 == 1) {
                t.fill(Rect::new(x + col * k, b.y + (3 + row as i32) * k, k, k), ACCENT);
            }
        }
    }
    frame.union(&b).intersect(&bounds)
}

// ---- yüzeyler ----

struct Buffer {
    id: u32,
    map: Mmap,
    free: bool,
    /// Karartılmış görüntüden farklı olan alan.
    drawn: Rect,
}

struct Panel<'a> {
    img: &'a Image,
    surface: u32,
    layer: u32,
    viewport: u32,
    /// Mantıksal boyut; (0, 0) = henüz yapılandırılmadı.
    size: (i32, i32),
    buffers: Vec<Buffer>,
    /// Ekrandaki tamponun `drawn`'ı.
    shown: Rect,
    /// Beklenen kare geri çağrısı.
    frame: u32,
    dirty: bool,
}

impl<'a> Panel<'a> {
    fn new(wl: &mut Wl, g: &Globals, output: u32, img: &'a Image) -> Panel<'a> {
        use p::zwlr_layer_surface_v1::{anchor, keyboard_interactivity, req};
        let surface = wl.new_id(&p::wl_surface::INTERFACE);
        wl.req(g.compositor, p::wl_compositor::req::CREATE_SURFACE, &[Arg::NewId(surface)]);
        let layer = wl.new_id(&p::zwlr_layer_surface_v1::INTERFACE);
        let args = [
            Arg::NewId(layer),
            Arg::Object(surface),
            Arg::Object(output),
            Arg::Uint(p::zwlr_layer_shell_v1::layer::OVERLAY),
            Arg::Str(Some("jeshot".into())),
        ];
        wl.req(g.shell, p::zwlr_layer_shell_v1::req::GET_LAYER_SURFACE, &args);
        let all = anchor::TOP | anchor::BOTTOM | anchor::LEFT | anchor::RIGHT;
        wl.req(layer, req::SET_ANCHOR, &[Arg::Uint(all)]);
        wl.req(layer, req::SET_EXCLUSIVE_ZONE, &[Arg::Int(-1)]);
        wl.req(layer, req::SET_KEYBOARD_INTERACTIVITY, &[Arg::Uint(keyboard_interactivity::EXCLUSIVE)]);
        // Tampon fiziksel boyuttadır; viewport onu mantıksal boyuta oturtur, yeniden örnekleme olmaz.
        let viewport = wl.new_id(&p::wp_viewport::INTERFACE);
        wl.req(g.viewporter, p::wp_viewporter::req::GET_VIEWPORT, &[Arg::NewId(viewport), Arg::Object(surface)]);
        wl.req(surface, p::wl_surface::req::COMMIT, &[]);
        let (size, shown) = ((0, 0), img.bounds());
        Panel { img, surface, layer, viewport, size, buffers: vec![], shown, frame: 0, dirty: true }
    }

    /// Fiziksel / mantıksal.
    fn scale(&self) -> f64 {
        self.img.w as f64 / self.size.0.max(1) as f64
    }

    /// Yüzey koordinatının görüntüdeki pikseli; ekran dışına sürüklenince kenarda kalır.
    fn pixel(&self, at: (f64, f64)) -> (i32, i32) {
        let f = |v: f64, n: i32, size: i32| ((v * n as f64 / size.max(1) as f64).floor() as i32).clamp(0, n - 1);
        (f(at.0, self.img.w, self.size.0), f(at.1, self.img.h, self.size.1))
    }

    /// Değişiklik varsa çizer. Kare beklenirken ya da tampon yokken ertelenir; olayları gelince yeniden denenir.
    fn update(&mut self, wl: &mut Wl, sel: Option<Rect>) -> Result<(), String> {
        use p::wl_surface::req;
        if !self.dirty || self.size.0 == 0 || self.frame != 0 {
            return Ok(());
        }
        let i = match self.buffers.iter().position(|b| b.free) {
            Some(i) => i,
            None if self.buffers.len() < 2 => {
                let (w, h) = (self.img.w, self.img.h);
                let (id, map) = wl.shm_buffer(w, h, w * 4, p::wl_shm::format::XRGB8888)?;
                self.buffers.push(Buffer { id, map, free: true, drawn: self.img.bounds() });
                self.buffers.len() - 1
            }
            None => return Ok(()),
        };
        let scale = self.scale();
        let b = &mut self.buffers[i];
        b.drawn = paint(b.map.as_mut_slice(), self.img, b.drawn, sel, scale);
        b.free = false;
        let d = b.drawn.union(&self.shown);
        self.shown = b.drawn;
        wl.req(self.surface, req::ATTACH, &[Arg::Object(b.id), Arg::Int(0), Arg::Int(0)]);
        wl.req(self.surface, req::DAMAGE_BUFFER, &[d.x, d.y, d.w, d.h].map(Arg::Int));
        self.frame = wl.new_id(&p::wl_callback::INTERFACE);
        wl.req(self.surface, req::FRAME, &[Arg::NewId(self.frame)]);
        wl.req(self.surface, req::COMMIT, &[]);
        self.dirty = false;
        Ok(())
    }
}

struct Globals {
    compositor: u32,
    shell: u32,
    viewporter: u32,
    seat: u32,
    shapes: Option<u32>,
}

/// Süren sürükleme.
struct Drag {
    panel: usize,
    from: (f64, f64),
    /// Tıklama payını aştı; artık bölge seçimidir.
    moved: bool,
}

struct Select<'a> {
    g: Globals,
    panels: Vec<Panel<'a>>,
    pointer: u32,
    keyboard: u32,
    /// İmlecin olduğu ekran ve yüzeydeki yeri.
    over: Option<usize>,
    at: (f64, f64),
    drag: Option<Drag>,
}

enum Outcome {
    Cancel,
    /// (ekran sırası, görüntüdeki dikdörtgen)
    Region(usize, Rect),
    /// (ekran sırası, yüzeydeki mantıksal nokta)
    Click(usize, (f64, f64)),
}

/// Kullanıcıya seçtirir; `None` = vazgeçildi. `images`, `wl.outputs` ile aynı sıradadır.
/// `pick`: ekran ve içindeki mantıksal noktadan pencerenin görüntüdeki yeri. Pencere yoksa seçim sürer.
pub fn select(
    wl: &mut Wl,
    images: &[Image],
    pick: impl Fn(usize, (f64, f64)) -> Option<Rect>,
) -> Result<Option<(usize, Rect)>, String> {
    let g = Globals {
        compositor: wl.need(&p::wl_compositor::INTERFACE, 4)?,
        shell: wl.need(&p::zwlr_layer_shell_v1::INTERFACE, 4)?,
        viewporter: wl.need(&p::wp_viewporter::INTERFACE, 1)?,
        seat: wl.need(&p::wl_seat::INTERFACE, 5)?,
        shapes: wl.bind(&p::wp_cursor_shape_manager_v1::INTERFACE, 1),
    };
    let outputs: Vec<u32> = wl.outputs.iter().map(|o| o.id).collect();
    let panels = outputs.iter().zip(images).map(|(o, img)| Panel::new(wl, &g, *o, img)).collect();
    let mut s = Select { g, panels, pointer: 0, keyboard: 0, over: None, at: (0.0, 0.0), drag: None };
    let chosen = loop {
        for i in 0..s.panels.len() {
            let sel = s.selection(i);
            s.panels[i].update(wl, sel)?;
        }
        let Some(m) = wl.recv(None)? else { continue };
        match s.event(wl, &m)? {
            None => {}
            Some(Outcome::Cancel) => break None,
            Some(Outcome::Region(i, r)) => break Some((i, r)),
            Some(Outcome::Click(i, at)) => {
                if let Some(r) = pick(i, at) {
                    break Some((i, r));
                }
            }
        }
    };
    for p in &s.panels {
        wl.req(p.layer, p::zwlr_layer_surface_v1::req::DESTROY, &[]);
        wl.req(p.surface, p::wl_surface::req::DESTROY, &[]);
    }
    // Görüntü işlenirken kaplama ekranda kalmasın.
    wl.flush()?;
    Ok(chosen)
}

impl Select<'_> {
    fn selection(&self, panel: usize) -> Option<Rect> {
        let d = self.drag.as_ref().filter(|d| d.panel == panel && d.moved)?;
        let p = &self.panels[panel];
        Some(Rect::span(p.pixel(d.from), p.pixel(self.at)))
    }

    fn event(&mut self, wl: &mut Wl, m: &Msg) -> Result<Option<Outcome>, String> {
        match m.iface {
            "zwlr_layer_surface_v1" => {
                let Some(p) = self.panels.iter_mut().find(|p| p.layer == m.id) else { return Ok(None) };
                if m.op == p::zwlr_layer_surface_v1::ev::CLOSED {
                    return Err("ekran düzeni değişti, seçim kapatıldı".into());
                }
                wl.req(p.layer, p::zwlr_layer_surface_v1::req::ACK_CONFIGURE, &[Arg::Uint(m.uint(0))]);
                p.size = (m.int(1).max(1), m.int(2).max(1));
                wl.req(p.viewport, p::wp_viewport::req::SET_DESTINATION, &[Arg::Int(p.size.0), Arg::Int(p.size.1)]);
                p.dirty = true;
            }
            "wl_callback" => {
                if let Some(p) = self.panels.iter_mut().find(|p| p.frame == m.id) {
                    p.frame = 0;
                }
            }
            "wl_buffer" => {
                let b = self.panels.iter_mut().flat_map(|p| &mut p.buffers).find(|b| b.id == m.id);
                if let Some(b) = b {
                    b.free = true;
                }
            }
            "wl_seat" if m.op == p::wl_seat::ev::CAPABILITIES => self.devices(wl, m.uint(0)),
            "wl_keyboard" if m.op == p::wl_keyboard::ev::KEY => {
                if m.uint(2) == KEY_ESC && m.uint(3) == 1 {
                    return Ok(Some(Outcome::Cancel));
                }
            }
            "wl_pointer" => return Ok(self.pointer_event(wl, m)),
            _ => {}
        }
        Ok(None)
    }

    fn devices(&mut self, wl: &mut Wl, caps: u32) {
        use p::wl_seat::{capability, req};
        if caps & capability::POINTER != 0 && self.pointer == 0 {
            self.pointer = wl.new_id(&p::wl_pointer::INTERFACE);
            wl.req(self.g.seat, req::GET_POINTER, &[Arg::NewId(self.pointer)]);
        }
        if caps & capability::KEYBOARD != 0 && self.keyboard == 0 {
            self.keyboard = wl.new_id(&p::wl_keyboard::INTERFACE);
            wl.req(self.g.seat, req::GET_KEYBOARD, &[Arg::NewId(self.keyboard)]);
        }
    }

    fn pointer_event(&mut self, wl: &mut Wl, m: &Msg) -> Option<Outcome> {
        use p::wl_pointer::ev;
        match m.op {
            ev::ENTER => {
                self.over = self.panels.iter().position(|p| p.surface == m.uint(1));
                self.move_to((m.fixed(2), m.fixed(3)));
                if let Some(shapes) = self.g.shapes {
                    use p::wp_cursor_shape_device_v1::{INTERFACE, req, shape};
                    let dev = wl.new_id(&INTERFACE);
                    let args = [Arg::NewId(dev), Arg::Object(self.pointer)];
                    wl.req(shapes, p::wp_cursor_shape_manager_v1::req::GET_POINTER, &args);
                    wl.req(dev, req::SET_SHAPE, &[Arg::Uint(m.uint(0)), Arg::Uint(shape::CROSSHAIR)]);
                    wl.req(dev, req::DESTROY, &[]);
                }
            }
            ev::LEAVE => self.over = None,
            ev::MOTION => self.move_to((m.fixed(1), m.fixed(2))),
            ev::BUTTON => match (m.uint(2), m.uint(3) == 1) {
                (RIGHT, true) => return Some(Outcome::Cancel),
                (LEFT, true) => self.drag = self.over.map(|panel| Drag { panel, from: self.at, moved: false }),
                (LEFT, false) => {
                    let panel = self.drag.as_ref()?.panel;
                    let sel = self.selection(panel);
                    self.drag = None;
                    return Some(match sel {
                        Some(r) => Outcome::Region(panel, r),
                        None => Outcome::Click(panel, self.at),
                    });
                }
                _ => {}
            },
            _ => {}
        }
        None
    }

    fn move_to(&mut self, at: (f64, f64)) {
        self.at = at;
        if let Some(d) = &mut self.drag {
            d.moved |= (at.0 - d.from.0).abs().max((at.1 - d.from.1).abs()) >= CLICK_SLOP;
            self.panels[d.panel].dirty |= d.moved;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(px: &[u8], x: i32, y: i32, w: i32) -> [u8; 3] {
        let i = (y * w + x) as usize * 4;
        [px[i], px[i + 1], px[i + 2]]
    }

    #[test]
    fn selection_is_bright_rest_is_dim_and_erasable() {
        let (w, h) = (400, 300);
        let img = Image::new(w, h, [200, 100, 50, 255].repeat((w * h) as usize));
        let mut px = vec![0; (w * h * 4) as usize];
        assert!(paint(&mut px, &img, img.bounds(), None, 1.0).is_empty());
        let clean = px.clone();
        assert_eq!(at(&px, 0, 0, w), [100, 50, 25]);

        let sel = Rect::new(50, 60, 200, 100);
        let drawn = paint(&mut px, &img, Rect::default(), Some(sel), 1.0);
        assert_eq!(at(&px, 50, 60, w), [200, 100, 50]);
        assert_eq!(at(&px, 249, 159, w), [200, 100, 50]);
        assert_eq!(at(&px, 49, 60, w), ACCENT[..3]);
        assert_eq!(at(&px, 250, 159, w), ACCENT[..3]);
        assert_eq!(at(&px, 48, 60, w), [100, 50, 25]);
        // Bildirilen alanın dışına hiçbir şey çizilmemiş, silince eskisi gibi.
        paint(&mut px, &img, drawn, None, 1.0);
        assert!(px == clean);
    }

    #[test]
    fn label_stays_on_screen() {
        let b = Rect::new(0, 0, 1920, 1200);
        for sel in [b, Rect::new(0, 0, 1, 1), Rect::new(1919, 1199, 1, 1), Rect::new(0, 1190, 5, 10), Rect::new(900, 5, 9, 9)] {
            let l = label_box(sel, 9, 3, b);
            assert_eq!(l.intersect(&b), l, "{sel:?}");
        }
        assert_eq!(label_box(Rect::new(100, 100, 500, 100), 7, 2, b).y, 206);
        // Ekrandan büyük yazı paniklemez.
        let img = Image::new(4, 4, vec![0; 64]);
        paint(&mut [0; 64], &img, img.bounds(), Some(img.bounds()), 3.0);
    }
}

//! Xcursor tema ve dosya okuyucu.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::{Format, Image};

/// Tek imleç karesi. `pixels`: premultiplied ARGB8888 (bellekte B, G, R, A), stride = w*4.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorFrame {
    pub w: i32,
    pub h: i32,
    pub hot_x: i32,
    pub hot_y: i32,
    pub delay_ms: u32,
    pub pixels: Vec<u8>,
}

impl CursorFrame {
    pub fn image(&self) -> Image<'_> {
        Image { data: &self.pixels, stride: self.w as usize * 4, w: self.w, h: self.h, format: Format::Argb8888 }
    }
}

/// Bir şeklin seçilen boyuttaki kareleri; en az bir kare içerir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorFrames {
    pub frames: Vec<CursorFrame>,
}

impl CursorFrames {
    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1 && self.total_ms() > 0
    }

    fn total_ms(&self) -> u64 {
        self.frames.iter().map(|f| f.delay_ms as u64).sum()
    }

    /// Animasyonun `ms` anındaki kare ve bir sonraki kareye kalan süre (durağansa None).
    pub fn frame_at(&self, ms: u64) -> (&CursorFrame, Option<u32>) {
        if self.is_animated() {
            let mut t = ms % self.total_ms();
            for f in &self.frames {
                if t < f.delay_ms as u64 {
                    return (f, Some(f.delay_ms - t as u32));
                }
                t -= f.delay_ms as u64;
            }
        }
        (&self.frames[0], None)
    }
}

/// Aynı imlecin adları; ilk ad CSS (cursor-shape) adıdır, sonrakiler tercih sırasıyla eski X11/KDE adları.
const ALIASES: &[&[&str]] = &[
    &["default", "left_ptr", "arrow", "top_left_arrow"],
    &["context-menu", "left_ptr"],
    &["help", "question_arrow", "whats_this", "left_ptr_help"],
    &["pointer", "hand2", "pointing_hand", "hand1", "hand"],
    &["progress", "left_ptr_watch", "half-busy"],
    &["wait", "watch"],
    &["cell", "plus", "cross"],
    &["crosshair", "cross", "tcross"],
    &["text", "xterm", "ibeam"],
    &["vertical-text", "text", "xterm"],
    &["alias", "link", "dnd-link"],
    &["copy", "dnd-copy"],
    &["move", "dnd-move", "fleur", "size_all"],
    &["no-drop", "dnd-no-drop", "circle", "not-allowed", "crossed_circle"],
    &["not-allowed", "crossed_circle", "forbidden", "circle"],
    &["grab", "openhand", "hand1"],
    &["grabbing", "closedhand", "dnd-none", "fleur"],
    &["e-resize", "right_side", "ew-resize", "size_hor"],
    &["w-resize", "left_side", "ew-resize", "size_hor"],
    &["n-resize", "top_side", "ns-resize", "size_ver"],
    &["s-resize", "bottom_side", "ns-resize", "size_ver"],
    &["ne-resize", "top_right_corner", "nesw-resize", "size_bdiag"],
    &["sw-resize", "bottom_left_corner", "nesw-resize", "size_bdiag"],
    &["nw-resize", "top_left_corner", "nwse-resize", "size_fdiag"],
    &["se-resize", "bottom_right_corner", "nwse-resize", "size_fdiag"],
    &["ew-resize", "sb_h_double_arrow", "h_double_arrow", "size_hor"],
    &["ns-resize", "sb_v_double_arrow", "v_double_arrow", "double_arrow", "size_ver"],
    &["nesw-resize", "fd_double_arrow", "size_bdiag"],
    &["nwse-resize", "bd_double_arrow", "size_fdiag"],
    &["col-resize", "split_h", "sb_h_double_arrow", "ew-resize"],
    &["row-resize", "split_v", "sb_v_double_arrow", "ns-resize"],
    &["all-scroll", "fleur", "size_all", "move"],
    &["all-resize", "fleur", "size_all", "move"],
    &["zoom-in", "zoom_in"],
    &["zoom-out", "zoom_out"],
    &["dnd-ask", "dnd-copy", "copy"],
];

/// Denenecek adlar: önce istenen, sonra ilk eşleşen gruptakiler.
fn candidates(shape: &str) -> Vec<&str> {
    let mut out = vec![shape];
    let group = ALIASES.iter().find(|g| g[0] == shape).or_else(|| ALIASES.iter().find(|g| g.contains(&shape)));
    out.extend(group.into_iter().flat_map(|g| g.iter()).filter(|n| **n != shape));
    out
}

pub struct Theme {
    size: u32,
    /// Öncelik sırasıyla `.../<tema>/cursors` dizinleri (miras alınanlar dahil).
    dirs: Vec<PathBuf>,
    cache: HashMap<String, CursorFrames>,
}

impl Theme {
    /// Temayı ve miras zincirini çözer. Başarısız olmaz: tema yoksa gömülü ok kullanılır.
    /// `size` fiziksel piksel (ör. 24 mantıksal x 1.5 ölçek = 36).
    pub fn load(name: &str, size: u32) -> Theme {
        Theme::load_from(&search_paths(), name, size)
    }

    /// Belirli arama dizinleriyle.
    pub fn load_from(paths: &[PathBuf], name: &str, size: u32) -> Theme {
        let (mut dirs, mut seen) = (Vec::new(), Vec::new());
        // Yığın: derinlik öncelikli, ilk miras önce. "default" libXcursor'daki gibi son çaredir.
        let mut stack = vec!["default".to_string(), name.to_string()];
        while let Some(theme) = stack.pop() {
            if !plain_name(&theme) || seen.contains(&theme) || seen.len() >= 32 {
                continue;
            }
            let mut inherits = None;
            for root in paths.iter().map(|p| p.join(&theme)) {
                let cursors = root.join("cursors");
                if cursors.is_dir() {
                    dirs.push(cursors);
                }
                inherits = inherits.or_else(|| read_inherits(&root.join("index.theme")));
            }
            stack.extend(inherits.into_iter().flatten().rev());
            seen.push(theme);
        }
        Theme { size: size.clamp(1, 512), dirs, cache: HashMap::new() }
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    /// CSS ya da X11 adıyla imleç. Bulunamayan şekilde temanın oku, o da yoksa gömülü ok döner;
    /// None yalnızca "none" ve boş ad için (imleç gizli).
    pub fn get(&mut self, shape: &str) -> Option<&CursorFrames> {
        if shape.is_empty() || shape == "none" {
            return None;
        }
        if !self.cache.contains_key(shape) {
            if self.cache.len() >= 256 {
                self.cache.clear();
            }
            let found = self.find(shape).or_else(|| self.find("default"));
            self.cache.insert(shape.to_string(), found.unwrap_or_else(|| builtin(self.size)));
        }
        self.cache.get(shape)
    }

    fn find(&self, shape: &str) -> Option<CursorFrames> {
        let names = candidates(shape);
        let files = self.dirs.iter().flat_map(|d| names.iter().filter(|n| plain_name(n)).map(move |n| d.join(n)));
        files.into_iter().find_map(|f| parse(&read_limited(&f)?, self.size))
    }
}

/// Yol bileşeni olarak güvenli mi (dizin dışına çıkamaz).
fn plain_name(n: &str) -> bool {
    !n.is_empty() && n != "." && n != ".." && !n.contains(['/', '\0'])
}

fn search_paths() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    let list = std::env::var("XCURSOR_PATH").ok().filter(|p| !p.is_empty());
    let list = list.unwrap_or_else(|| "~/.local/share/icons:~/.icons:/usr/share/icons:/usr/share/pixmaps".into());
    list.split(':')
        .filter(|p| !p.is_empty())
        .filter_map(|p| match p.strip_prefix('~') {
            Some(_) if home.is_empty() => None,
            Some(rest) => Some(PathBuf::from(format!("{home}{rest}"))),
            None => Some(PathBuf::from(p)),
        })
        .collect()
}

fn read_limited(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 64 << 20 {
        return None;
    }
    std::fs::read(path).ok()
}

fn read_inherits(path: &Path) -> Option<Vec<String>> {
    let text = String::from_utf8_lossy(&read_limited(path)?).into_owned();
    let value = text.lines().find_map(|l| l.trim().strip_prefix("Inherits")?.trim_start().strip_prefix('='))?;
    let sep = |c: char| c == ',' || c == ';' || c.is_whitespace();
    Some(value.split(sep).filter(|s| !s.is_empty()).map(String::from).collect())
}

/// Xcursor dosyasını çözer; `size`'a en yakın boyuttaki tüm kareleri verir (eşitlikte büyük olan).
pub fn parse(d: &[u8], size: u32) -> Option<CursorFrames> {
    const IMAGE: u32 = 0xfffd_0002;
    let u32_at = |at: usize| Some(u32::from_le_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?));
    if d.get(..4)? != b"Xcur" {
        return None;
    }
    let (header, count) = (u32_at(4)? as usize, u32_at(12)?.min(4096) as usize);
    let mut images = Vec::new();
    for i in 0..count {
        let at = header.checked_add(i * 12)?;
        let Some(kind) = u32_at(at) else { break };
        if kind == IMAGE {
            images.push((u32_at(at + 4)?, u32_at(at + 8)? as usize));
        }
    }
    let best = images.iter().map(|i| i.0).min_by_key(|s| (s.abs_diff(size), std::cmp::Reverse(*s)))?;
    let image = |at: usize| {
        let field = |i: usize| u32_at(at.checked_add(i * 4)?);
        if field(1)? != IMAGE {
            return None;
        }
        let (w, h) = (field(4)?, field(5)?);
        if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) {
            return None;
        }
        let from = at.checked_add(field(0)? as usize)?;
        let pixels = d.get(from..from.checked_add(w as usize * h as usize * 4)?)?.to_vec();
        Some(CursorFrame {
            w: w as i32,
            h: h as i32,
            hot_x: field(6)?.min(w - 1) as i32,
            hot_y: field(7)?.min(h - 1) as i32,
            delay_ms: field(8)?,
            pixels,
        })
    };
    let frames: Vec<_> = images.iter().filter(|i| i.0 == best).take(256).filter_map(|i| image(i.1)).collect();
    (!frames.is_empty()).then_some(CursorFrames { frames })
}

/// Gömülü ok: `#` siyah kenar, `.` beyaz iç.
const ARROW: [&str; 17] = [
    "#           ",
    "##          ",
    "#.#         ",
    "#..#        ",
    "#...#       ",
    "#....#      ",
    "#.....#     ",
    "#......#    ",
    "#.......#   ",
    "#........#  ",
    "#.....##### ",
    "#..#..#     ",
    "#.# #..#    ",
    "##  #..#    ",
    "#    #..#   ",
    "     #..#   ",
    "      ##    ",
];

fn builtin(size: u32) -> CursorFrames {
    let k = ((size + 12) / 24).max(1) as usize; // 24'ün tam katı kadar büyüt
    let (w, h) = (ARROW[0].len() * k, ARROW.len() * k);
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            pixels.extend(match ARROW[y / k].as_bytes()[x / k] {
                b'#' => [0, 0, 0, 255],
                b'.' => [255; 4],
                _ => [0; 4],
            });
        }
    }
    let frame = CursorFrame { w: w as i32, h: h as i32, hot_x: 0, hot_y: 0, delay_ms: 0, pixels };
    CursorFrames { frames: vec![frame] }
}

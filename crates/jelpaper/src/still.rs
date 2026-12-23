//! Dosyadan tek kare: önizleme ve palet üretimi için. Ekran ya da GPU gerektirmez.

use crate::conf::Fit;
use crate::mpv::{Api, Ev, Options, Player};
use jw_sys::Epoll;
use std::os::fd::AsRawFd;
use std::path::Path;

/// XRGB8888 (bayt sırası B G R X) satırlarından opak RGBA.
pub fn to_png(px: &[u8], stride: usize, w: i32, h: i32) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for row in px.chunks(stride).take(h as usize) {
        rgba.extend(row[..w as usize * 4].as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]));
    }
    jw_render::png::encode(&rgba, w as u32, h as u32)
}

pub fn extract(path: &Path, max_width: i32) -> Result<Vec<u8>, String> {
    if !path.is_file() {
        return Err(format!("dosya yok: {}", path.display()));
    }
    let api = Box::leak(Box::new(Api::load()?));
    let (rd, wr) = jw_sys::pipe().map_err(|e| e.to_string())?;
    // Videonun ilk karesi çoğunlukla siyahtır.
    let o = Options { fit: Fit::Fill, background: 0xff00_0000, hwdec: "no", start: Some("10%"), wake_fd: wr.as_raw_fd() };
    let mut p = Player::open(api, path, &o, None)?;
    let r = wait_frame(&mut p, rd.as_raw_fd(), max_width);
    p.close(None);
    r
}

fn wait_frame(p: &mut Player, wake: i32, max_width: i32) -> Result<Vec<u8>, String> {
    let io = |e: std::io::Error| e.to_string();
    let ep = Epoll::new().map_err(io)?;
    ep.add(wake, 0, true, false).map_err(io)?;
    let end = jw_sys::now_ms() + 15_000;
    let mut evs = Vec::new();
    loop {
        for e in p.events() {
            if let Ev::Failed(m) = e {
                return Err(m);
            }
        }
        if p.new_frame()
            && let Some((w, h)) = p.size()
        {
            let nw = w.min(max_width);
            let nh = ((h as i64 * nw as i64 + w as i64 / 2) / w as i64).clamp(1, 16384) as i32;
            let stride = (nw as usize * 4).next_multiple_of(64);
            let mut px = vec![0u8; stride * nh as usize];
            p.draw_sw(&mut px, stride, nw, nh)?;
            return Ok(to_png(&px, stride, nw, nh));
        }
        let left = end.saturating_sub(jw_sys::now_ms());
        if left == 0 {
            return Err("dosyadan görüntü alınamadı".into());
        }
        ep.wait(&mut evs, left.min(200) as i32).map_err(io)?;
        if !evs.is_empty() {
            crate::daemon::drain(wake);
        }
    }
}

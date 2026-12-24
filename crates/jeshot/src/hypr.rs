//! Hyprland uyumlu IPC'den ekranlar ve pencereler.

use crate::image::Rect;
use crate::json::Json;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Default, PartialEq)]
pub struct Monitor {
    pub id: i32,
    pub name: String,
    /// Küresel mantıksal konum.
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    pub focused: bool,
    pub workspace: i32,
    /// Açık özel alan.
    pub special: Option<i32>,
}

/// Küresel mantıksal konumuyla görünen pencere (kenarlık hariç).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub monitor: i32,
    pub rect: Rect,
    /// Ekran görüntüsündeki tam yeri; yalnızca jelwindo bildirir (`pixelRect`).
    pub pixels: Option<Rect>,
}

fn request(what: &str) -> Result<Json, String> {
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")
        .filter(|s| !s.is_empty())
        .ok_or("HYPRLAND_INSTANCE_SIGNATURE tanımlı değil")?;
    let run = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default());
    let path = run.join("hypr").join(sig).join(".socket.sock");
    let talk = || {
        let mut s = UnixStream::connect(&path)?;
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        s.write_all(format!("j/{what}").as_bytes())?;
        let mut t = Vec::new();
        s.read_to_end(&mut t)?;
        Ok(t)
    };
    let t = talk().map_err(|e: std::io::Error| format!("compositor IPC'si ({}): {e}", path.display()))?;
    Json::parse(&String::from_utf8_lossy(&t)).ok_or_else(|| format!("compositor IPC'si '{what}' için geçersiz yanıt verdi"))
}

pub fn monitors() -> Result<Vec<Monitor>, String> {
    Ok(read_monitors(&request("monitors")?))
}

fn read_monitors(j: &Json) -> Vec<Monitor> {
    let read = |m: &Json| {
        Some(Monitor {
            id: m.get("id").int()?,
            name: m.get("name").str().to_string(),
            x: m.get("x").int()?,
            y: m.get("y").int()?,
            scale: m.get("scale").num().filter(|s| *s > 0.0)?,
            focused: m.get("focused").truthy(),
            workspace: m.get("activeWorkspace").get("id").int()?,
            special: m.get("specialWorkspace").get("id").int().filter(|i| *i != 0),
        })
    };
    j.items().iter().filter_map(read).collect()
}

fn read_window(c: &Json) -> Option<Window> {
    let pair = |k: &str| Some((c.get(k).items().first()?.int()?, c.get(k).items().get(1)?.int()?));
    let ((x, y), (w, h)) = (pair("at")?, pair("size")?);
    let p: Vec<i32> = c.get("pixelRect").items().iter().filter_map(|n| n.int()).collect();
    let pixels = if let [x, y, w, h] = p[..] { Some(Rect::new(x, y, w, h)) } else { None };
    Some(Window { monitor: c.get("monitor").int()?, rect: Rect::new(x, y, w, h), pixels })
}

/// Klavye odağındaki pencere.
pub fn active_window() -> Result<Window, String> {
    read_window(&request("activewindow")?).ok_or_else(|| "etkin pencere yok".into())
}

/// Görünen pencereler, en üstteki önce.
pub fn windows(monitors: &[Monitor]) -> Result<Vec<Window>, String> {
    Ok(stack(&request("clients")?, monitors))
}

fn stack(clients: &Json, monitors: &[Monitor]) -> Vec<Window> {
    let ws = |c: &Json| c.get("workspace").get("id").int();
    let full: Vec<Option<i32>> = clients.items().iter().filter(|c| c.get("fullscreen").truthy()).map(ws).collect();
    // jelwindo gerçek çizim sırasını bildirir (`stackOrder`). Hyprland bildirmez: orada özel alan, tür ve en son
    // odaklanan üstte sayılır.
    let known = clients.items().iter().all(|c| c.get("stackOrder").int().is_some());
    let mut v: Vec<((i32, bool, u8), i32, Window)> = clients
        .items()
        .iter()
        .filter_map(|c| {
            let (win, id) = (read_window(c)?, ws(c)?);
            let mon = monitors.iter().find(|m| m.id == win.monitor)?;
            let special = mon.special == Some(id);
            let shown = special || mon.workspace == id || c.get("pinned").truthy();
            if !shown || c.get("hidden").truthy() || *c.get("mapped") == Json::Bool(false) || win.rect.is_empty() {
                return None;
            }
            let floating = c.get("floating").truthy();
            let rank = if c.get("fullscreen").truthy() {
                2
            } else if full.contains(&Some(id)) {
                // Tam ekranın üstünde yalnızca buna izin verilen yüzen pencereler görünür.
                let over = c.get("allowedOverFullscreen").truthy() && *c.get("visible") != Json::Bool(false);
                if !(floating && over) {
                    return None;
                }
                3
            } else {
                floating as u8
            };
            let order = if known { c.get("stackOrder").int()? } else { 0 };
            Some(((order, special, rank), c.get("focusHistoryID").int().unwrap_or(i32::MAX), win))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    v.into_iter().map(|w| w.2).collect()
}

/// Küresel mantıksal noktadaki en üst pencere; yalnızca o ekranda görünenler sayılır.
pub fn window_at(windows: &[Window], monitor: i32, x: f64, y: f64) -> Option<Window> {
    windows.iter().find(|w| w.monitor == monitor && w.rect.contains(x, y)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mons() -> Vec<Monitor> {
        let j = r#"[{"id":0,"name":"eDP-1","x":0,"y":0,"scale":1.50,"focused":true,"activeWorkspace":{"id":1},
                    "specialWorkspace":{"address":"","name":""}},
                   {"id":1,"name":"DP-1","x":1280,"y":0,"scale":1,"focused":false,"activeWorkspace":{"id":2},
                    "specialWorkspace":{"id":-99,"name":"special:x"}},{"id":7,"name":"bozuk"}]"#;
        read_monitors(&Json::parse(j).unwrap())
    }
    fn win(x: i32, ws: i32, mon: i32, focus: i32, extra: &str) -> String {
        format!(
            r#"{{"mapped":true,"at":[{x},0],"size":[100,100],"workspace":{{"id":{ws}}},
               "monitor":{mon},"focusHistoryID":{focus}{extra}}}"#
        )
    }
    /// Pencereler x koordinatlarıyla tanınır.
    fn order(w: &[String]) -> Vec<i32> {
        let j = Json::parse(&format!("[{}]", w.join(","))).unwrap();
        stack(&j, &mons()).iter().map(|w| w.rect.x).collect()
    }

    #[test]
    fn monitors_are_read() {
        let m = mons();
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].scale, m[0].focused, m[0].special), (1.5, true, None));
        assert_eq!((m[1].x, m[1].special), (1280, Some(-99)));
    }

    #[test]
    fn stacking_and_visibility() {
        let f = r#","floating":true"#;
        let full = r#","fullscreen":2"#;
        let over = r#","floating":true,"allowedOverFullscreen":true"#;
        let hidden = r#","floating":true,"allowedOverFullscreen":true,"visible":false"#;
        // Yüzen döşelinin, son odaklanan öncekinin üstünde; görünmeyen alan ve eşlenmemiş pencere yok.
        let w = [win(1, 1, 0, 0, ""), win(2, 1, 0, 2, f), win(3, 1, 0, 1, f), win(4, 5, 0, 3, "")];
        assert_eq!(order(&w), [3, 2, 1]);
        assert_eq!(order(&[win(1, 5, 0, 0, r#","pinned":true"#), win(2, 1, 0, 1, r#","hidden":true"#)]), [1]);
        // Tam ekran döşeliyi ve arkasında kalan yüzeni örter; özel alan hepsinin üstündedir.
        let w = [win(1, 1, 0, 0, ""), win(2, 1, 0, 1, full), win(3, 1, 0, 2, over), win(4, 1, 0, 3, hidden)];
        assert_eq!(order(&w), [3, 2]);
        assert_eq!(order(&[win(1, 2, 1, 0, full), win(2, -99, 1, 5, "")]), [2, 1]);
        // Bildirilen çizim sırası tahminden önce gelir; biri bile bildirmiyorsa kullanılmaz.
        let w = |a, b| [win(1, 1, 0, 0, &format!("{f}{a}")), win(2, 1, 0, 1, &format!("{f}{b}"))];
        assert_eq!(order(&w(r#","stackOrder":3"#, r#","stackOrder":7"#)), [2, 1]);
        assert_eq!(order(&w("", r#","stackOrder":7"#)), [1, 2]);
        // Tam ekran yalnızca kendi alanını etkiler.
        assert_eq!(order(&[win(1, 2, 1, 0, ""), win(2, -99, 1, 5, full)]), [2, 1]);
    }

    #[test]
    fn picking_is_per_monitor() {
        let j = Json::parse(&format!("[{},{}]", win(1250, 1, 0, 0, ""), win(1300, 2, 1, 1, ""))).unwrap();
        let w = stack(&j, &mons());
        // İlk pencere ikinci ekrana taşıyor ama orada görünmez.
        assert_eq!(window_at(&w, 1, 1290.0, 5.0), None);
        assert_eq!(window_at(&w, 1, 1310.0, 5.0).unwrap().rect.x, 1300);
        assert_eq!(window_at(&w, 0, 1260.0, 5.0).unwrap().rect.x, 1250);
    }
}

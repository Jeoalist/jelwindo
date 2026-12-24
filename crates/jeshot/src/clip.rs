//! Pano kaynağı. Seçimi, ayrı oturuma geçmiş bir arka plan süreci tutar: `jeshot` kendini yeniden
//! çalıştırır, PNG'yi stdin'den verir, seçim kurulunca döner. Süreç, seçim değişince ya da compositor
//! kapanınca biter.

use crate::wl::Wl;
use jw_wire::{Arg, Interface, proto as p};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Arka plan sürecini başlatan iç komut.
pub const COMMAND: &str = "__pano";
const MIME: &str = "image/png";
/// Seçim gittikten sonra süren yapıştırmalara tanınan süre.
const DRAIN: Duration = Duration::from_secs(10);

/// Panoya koyar; seçim compositor'a ulaşınca döner.
pub fn copy(png: &[u8]) -> Result<(), String> {
    let e = |e: std::io::Error| format!("pano süreci: {e}");
    let mut c = Command::new(std::env::current_exe().map_err(e)?)
        .arg0("jeshot")
        .arg(COMMAND)
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(e)?;
    // Süreç okumadan ölürse nedeni aşağıdaki yanıttadır.
    let sent = c.stdin.take().map_or(Ok(()), |mut i| i.write_all(png));
    let mut reply = Vec::new();
    if let Some(mut o) = c.stdout.take() {
        // Tek baytlık onay ya da hata metni; süreç yaşadıkça boru kapanmaz, sona kadar okunmaz.
        let mut b = [0; 512];
        let n = o.read(&mut b).map_err(e)?;
        reply.extend(&b[..n]);
    }
    match reply.as_slice() {
        b"+" => sent.map_err(e),
        [] => Err("pano süreci yanıt vermeden kapandı".into()),
        m => Err(String::from_utf8_lossy(m).into_owned()),
    }
}

/// `__pano`: arka plan sürecinin gövdesi.
pub fn serve() -> Result<(), String> {
    let _ = jw_sys::setsid();
    let say = |b: &[u8]| {
        let mut o = std::io::stdout();
        let _ = o.write_all(b).and_then(|_| o.flush());
    };
    match own_selection() {
        Ok((mut wl, source)) => {
            say(b"+");
            answer(&mut wl, source)
        }
        Err(e) => {
            say(e.as_bytes());
            Err(e)
        }
    }
}

struct Source {
    id: u32,
    data: Arc<[u8]>,
}

/// ext ve wlr veri denetiminin istek ve olay numaraları aynıdır (`opcodes_agree` testi).
type Protocol = (&'static Interface, &'static Interface, &'static Interface);
const EXT: Protocol = (
    &p::ext_data_control_manager_v1::INTERFACE,
    &p::ext_data_control_device_v1::INTERFACE,
    &p::ext_data_control_source_v1::INTERFACE,
);
const WLR: Protocol = (
    &p::zwlr_data_control_manager_v1::INTERFACE,
    &p::zwlr_data_control_device_v1::INTERFACE,
    &p::zwlr_data_control_source_v1::INTERFACE,
);

fn own_selection() -> Result<(Wl, Source), String> {
    use p::ext_data_control_manager_v1::req as mgr;
    let mut data = Vec::new();
    std::io::stdin().read_to_end(&mut data).map_err(|e| format!("pano verisi okunamadı: {e}"))?;
    let mut wl = Wl::open()?;
    let (manager, proto) = match wl.bind(EXT.0, 1) {
        Some(m) => (m, EXT),
        None => (wl.bind(WLR.0, 1).ok_or("compositor pano denetimi (data-control) sunmuyor")?, WLR),
    };
    let seat = wl.need(&p::wl_seat::INTERFACE, 1)?;
    let source = wl.new_id(proto.2);
    wl.req(manager, mgr::CREATE_DATA_SOURCE, &[Arg::NewId(source)]);
    wl.req(source, p::ext_data_control_source_v1::req::OFFER, &[Arg::Str(Some(MIME.into()))]);
    let device = wl.new_id(proto.1);
    wl.req(manager, mgr::GET_DATA_DEVICE, &[Arg::NewId(device), Arg::Object(seat)]);
    wl.req(device, p::ext_data_control_device_v1::req::SET_SELECTION, &[Arg::Object(source)]);
    wl.roundtrip()?;
    Ok((wl, Source { id: source, data: data.into() }))
}

fn answer(wl: &mut Wl, s: Source) -> Result<(), String> {
    use p::ext_data_control_device_v1::ev as dev;
    use p::ext_data_control_source_v1::ev as src;
    let mut writers = Vec::new();
    loop {
        let Some(mut m) = wl.recv(None)? else { continue };
        if m.id == s.id {
            if m.op == src::CANCELLED {
                break;
            }
            if let Some(fd) = m.take_fd().filter(|_| m.op == src::SEND && m.str(0) == MIME) {
                // Okumayan alıcı yalnızca kendi iş parçacığını bekletir.
                let data = s.data.clone();
                writers.retain(|t: &std::thread::JoinHandle<()>| !t.is_finished());
                writers.extend(std::thread::Builder::new().spawn(move || send(fd, &data)));
            }
        } else if m.iface.ends_with("data_control_device_v1") {
            match m.op {
                // Başkalarının (ve kendimizin) teklifleri kullanılmaz.
                dev::SELECTION | dev::PRIMARY_SELECTION if m.uint(0) != 0 => {
                    wl.req(m.uint(0), p::ext_data_control_offer_v1::req::DESTROY, &[]);
                }
                dev::FINISHED => break,
                _ => {}
            }
        }
    }
    let end = Instant::now() + DRAIN;
    while writers.iter().any(|t| !t.is_finished()) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn send(fd: OwnedFd, data: &[u8]) {
    let _ = File::from(fd).write_all(data);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opcodes_agree() {
        for (a, b) in [(EXT.0, WLR.0), (EXT.1, WLR.1), (EXT.2, WLR.2)] {
            // wlr sürüm 2'de sona eklenenler dışında sıra aynı olmalı.
            assert!(a.requests.iter().zip(b.requests).all(|(x, y)| x.name == y.name));
            assert!(a.events.iter().zip(b.events).all(|(x, y)| x.name == y.name));
        }
        let destroy = p::ext_data_control_offer_v1::req::DESTROY as usize;
        assert_eq!(p::zwlr_data_control_offer_v1::INTERFACE.requests[destroy].name, "destroy");
    }
}

//! EDID'den üretici, model ve fiziksel boyut.

#[derive(Debug, Default, PartialEq)]
pub struct Edid {
    pub make: String,
    pub model: String,
    pub mm_w: i32,
    pub mm_h: i32,
}

pub fn parse(d: &[u8]) -> Option<Edid> {
    if d.len() < 128 || d[..8] != [0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0] {
        return None;
    }
    let id = u16::from_be_bytes([d[8], d[9]]);
    let make = [10, 5, 0]
        .iter()
        .map(|s| match (id >> s) & 0x1f {
            c @ 1..=26 => (b'A' + c as u8 - 1) as char,
            _ => '?',
        })
        .collect();
    let mut model = String::new();
    let mut text = String::new();
    for desc in d[54..126].chunks_exact(18) {
        if desc[0] != 0 || desc[1] != 0 {
            continue; // ayrıntılı zamanlama
        }
        let s: String = desc[5..18]
            .iter()
            .take_while(|&&c| c != b'\n' && c != 0)
            .map(|&c| if (0x20..0x7f).contains(&c) { c as char } else { '?' })
            .collect();
        match desc[3] {
            0xfc => model = s.trim().to_string(),
            // Panellerde ad yerine serbest metin olur; sonuncusu genelde model numarasıdır.
            0xfe => text = s.trim().to_string(),
            _ => {}
        }
    }
    if model.is_empty() {
        model = text;
    }
    if model.is_empty() {
        model = format!("0x{:04X}", u16::from_le_bytes([d[10], d[11]]));
    }
    Some(Edid { make, model, mm_w: d[21] as i32 * 10, mm_h: d[22] as i32 * 10 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_garbage_and_parses_minimal() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[0; 128]), None);
        let mut d = vec![0u8; 128];
        d[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        // "BOE" = 2,15,5
        d[8..10].copy_from_slice(&((2u16 << 10) | (15 << 5) | 5).to_be_bytes());
        d[10..12].copy_from_slice(&0x0a1cu16.to_le_bytes());
        (d[21], d[22]) = (34, 21);
        let e = parse(&d).unwrap();
        assert_eq!((e.make.as_str(), e.model.as_str(), e.mm_w, e.mm_h), ("BOE", "0x0A1C", 340, 210));
        d[54..72].copy_from_slice(b"\0\0\0\xfc\0Panel X\n     ");
        assert_eq!(parse(&d).unwrap().model, "Panel X");
    }

    /// Bu makinedeki gerçek EDID'ler (varsa) panik üretmemeli.
    #[test]
    fn parses_sysfs_edids() {
        let Ok(dir) = std::fs::read_dir("/sys/class/drm") else { return };
        for e in dir.flatten() {
            if let Ok(d) = std::fs::read(e.path().join("edid")) {
                if !d.is_empty() {
                    println!("{:?}: {:?}", e.file_name(), parse(&d));
                }
            }
        }
    }
}

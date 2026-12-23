//! Hata ayıklama ekran görüntüleri için küçük PNG yazıcı: satır süzgeci + LZ77 + sabit Huffman.

/// Sıkı paketlenmiş, düz (premultiplied olmayan) RGBA'yı PNG'ye çevirir.
/// Boyut sıfırsa ya da `rgba` `w*h*4` bayttan kısaysa boş vektör döner.
pub fn encode(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let need = (w as usize).checked_mul(h as usize).and_then(|n| n.checked_mul(4));
    let limit = i32::MAX as u32;
    let Some(rgba) = need.and_then(|n| rgba.get(..n)).filter(|r| !r.is_empty() && w <= limit && h <= limit) else {
        return Vec::new();
    };
    let mut head = Vec::from(w.to_be_bytes());
    head.extend(h.to_be_bytes());
    head.extend([8, 6, 0, 0, 0]); // 8 bit, RGBA

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &head);
    chunk(&mut out, b"IDAT", &zlib(&filter(rgba, w as usize * 4)));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Her satır için None/Sub/Up süzgeçlerinden mutlak toplamı en küçük olanı seçer.
fn filter(rgba: &[u8], line: usize) -> Vec<u8> {
    let zero = vec![0; line];
    let mut prev = &zero[..];
    let mut out = Vec::with_capacity(rgba.len() + rgba.len() / line);
    for row in rgba.chunks_exact(line) {
        let cost = |f: &dyn Fn(usize) -> u8| (0..line).map(|i| (f(i) as i8).unsigned_abs() as u64).sum::<u64>();
        let sub = |i: usize| row[i].wrapping_sub(if i >= 4 { row[i - 4] } else { 0 });
        let up = |i: usize| row[i].wrapping_sub(prev[i]);
        let (n, s, u) = (cost(&|i| row[i]), cost(&sub), cost(&up));
        if u <= s && u <= n {
            out.push(2);
            out.extend((0..line).map(up));
        } else if s <= n {
            out.push(1);
            out.extend((0..line).map(sub));
        } else {
            out.push(0);
            out.extend(row);
        }
        prev = row;
    }
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let from = out.len();
    out.extend(kind);
    out.extend(data);
    let crc = crc32(&out[from..]);
    out.extend(crc.to_be_bytes());
}

const CRC: [u32; 256] = {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        let (mut c, mut k) = (i as u32, 0);
        while k < 8 {
            c = if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

fn crc32(d: &[u8]) -> u32 {
    !d.iter().fold(!0, |c, b| CRC[((c ^ *b as u32) & 0xff) as usize] ^ (c >> 8))
}

fn adler32(d: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for part in d.chunks(5552) {
        for v in part {
            a += *v as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, v: u32, n: u32) {
        self.acc |= (v as u64) << self.n;
        self.n += n;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// Huffman kodları yüksek bitten başlayarak yazılır.
    fn code(&mut self, v: u32, n: u32) {
        self.put(v.reverse_bits() >> (32 - n), n);
    }

    /// Sabit Huffman tablosundaki literal/uzunluk simgesi (RFC 1951 3.2.6).
    fn symbol(&mut self, s: u32) {
        match s {
            0..=143 => self.code(0x30 + s, 8),
            144..=255 => self.code(0x190 + s - 144, 9),
            256..=279 => self.code(s - 256, 7),
            _ => self.code(0xc0 + s - 280, 8),
        }
    }

    fn copy(&mut self, len: usize, dist: usize) {
        if len == 258 {
            self.symbol(285);
        } else {
            let (code, extra, bits) = bucket(len as u32 - 3, 4);
            self.symbol(257 + code);
            self.put(bits, extra);
        }
        let (code, extra, bits) = bucket(dist as u32 - 1, 2);
        self.code(code, 5);
        self.put(bits, extra);
    }
}

/// Deflate kovaları: `per` girdide bir ek bit artar. (kod, ek bit sayısı, ek bitler)
fn bucket(v: u32, per: u32) -> (u32, u32, u32) {
    if v < per * 2 {
        return (v, 0, 0);
    }
    let extra = v.ilog2() - per.ilog2();
    (extra * per + (v >> extra), extra, v & ((1 << extra) - 1))
}

fn zlib(d: &[u8]) -> Vec<u8> {
    const WINDOW: usize = 32768;
    let mut b = Bits { out: vec![0x78, 0x01], acc: 0, n: 0 };
    b.put(0b011, 3); // son blok, sabit Huffman
    let mut table = vec![usize::MAX; 1 << 15];
    let mut i = 0;
    while i < d.len() {
        let mut len = 0;
        let mut dist = 0;
        if let Some(key) = d.get(i..i + 4) {
            let key = u32::from_le_bytes([key[0], key[1], key[2], key[3]]);
            let slot = &mut table[(key.wrapping_mul(0x9e37_79b1) >> 17) as usize];
            let at = std::mem::replace(slot, i);
            if at != usize::MAX && i - at <= WINDOW {
                len = d[i..].iter().zip(&d[at..]).take(258).take_while(|(x, y)| x == y).count();
                dist = i - at;
            }
        }
        if len >= 4 {
            b.copy(len, dist);
            i += len;
        } else {
            b.symbol(d[i] as u32);
            i += 1;
        }
    }
    b.symbol(256);
    b.put(0, 7); // bayta tamamla
    b.out.extend(adler32(d).to_be_bytes());
    b.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn buckets_match_rfc() {
        // uzunluk 3..: kod 257; 11-12 -> 265 (1 ek bit); 257 -> 284 (5 ek bit, 30)
        assert_eq!(bucket(0, 4), (0, 0, 0));
        assert_eq!(bucket(12 - 3, 4), (8, 1, 1));
        assert_eq!(bucket(257 - 3, 4), (27, 5, 30));
        // uzaklık 5-6 -> 4; 32768 -> 29 (13 ek bit)
        assert_eq!(bucket(5 - 1, 2), (4, 1, 0));
        assert_eq!(bucket(32768 - 1, 2), (29, 13, 8191));
    }

    #[test]
    fn bad_input_is_empty() {
        assert!(encode(&[0; 15], 2, 2).is_empty());
        assert!(encode(&[], 0, 0).is_empty());
        assert!(encode(&[0; 4], u32::MAX, u32::MAX).is_empty());
    }
}

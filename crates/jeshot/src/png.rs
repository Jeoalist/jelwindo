//! Hızlı PNG yazıcı: RGB, satır başına Sub/Up/Paeth süzgeci, LZ77 ve bloğa özgü (dinamik) Huffman.
//!
//! Görüntü yatay şeritlere bölünür; her şerit ayrı iş parçacığında sıkıştırılıp kendi IDAT parçası olur.
//! Şeritler bayta hizalı bittiği için arka arkaya tek bir deflate akışı oluştururlar.

use crate::image::{Image, Rect};

/// Bundan kısa şerit açılmaz: her şerit boş pencereyle başlar, oran düşer.
const MIN_ROWS: usize = 96;
const MAX_THREADS: usize = 8;

/// Sıkıştırılmış şerit. Sağlama toplamlarını da işçi hesaplar.
struct Strip {
    /// Parça türü (`IDAT`) ve verisi.
    body: Vec<u8>,
    crc: u32,
    /// Sıkıştırılmamış verinin toplamı ve boyu.
    adler: u32,
    len: usize,
}

/// `r`, görüntünün içinde ve boş olmayan bir dikdörtgen olmalıdır; değilse `None`.
pub fn encode(img: &Image, r: Rect) -> Option<Vec<u8>> {
    if r.w <= 0 || r.h <= 0 || r != r.intersect(&img.bounds()) {
        return None;
    }
    let rows = r.h as usize;
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
    let n = (rows / MIN_ROWS).clamp(1, cpus.min(MAX_THREADS));
    let bounds: Vec<(usize, usize)> = (0..n).map(|i| (rows * i / n, rows * (i + 1) / n)).collect();
    let strip = |(from, to): (usize, usize)| {
        let raw = filter(img, r, from, to);
        let mut body = Vec::with_capacity(raw.len() / 4 + 64);
        body.extend(b"IDAT");
        if from == 0 {
            body.extend([0x78, 0x01]);
        }
        deflate(&raw, to == rows, &mut body);
        Strip { crc: crc32(&body), body, adler: adler32(&raw), len: raw.len() }
    };
    let strips: Vec<Strip> = std::thread::scope(|s| {
        let others: Vec<_> = bounds[1..].iter().map(|b| s.spawn(|| strip(*b))).collect();
        let mut v = vec![strip(bounds[0])];
        v.extend(others.into_iter().map_while(|t| t.join().ok()));
        v
    });
    if strips.len() != n {
        return None;
    }

    let mut out = Vec::with_capacity(strips.iter().map(|p| p.body.len() + 8).sum::<usize>() + 128);
    out.extend(b"\x89PNG\r\n\x1a\n");
    let mut head = b"IHDR".to_vec();
    head.extend((r.w as u32).to_be_bytes());
    head.extend((r.h as u32).to_be_bytes());
    head.extend([8, 2, 0, 0, 0]); // 8 bit, RGB
    chunk(&mut out, &head, crc32(&head));
    let mut sum = 1;
    for p in &strips {
        chunk(&mut out, &p.body, p.crc);
        sum = adler_join(sum, p.adler, p.len);
    }
    // zlib kuyruğu kendi parçasında: şeritlerin toplamı ancak hepsi bitince bilinir.
    let mut tail = b"IDAT".to_vec();
    tail.extend(sum.to_be_bytes());
    chunk(&mut out, &tail, crc32(&tail));
    chunk(&mut out, b"IEND", crc32(b"IEND"));
    Some(out)
}

/// `body`: parça türü ve verisi.
fn chunk(out: &mut Vec<u8>, body: &[u8], crc: u32) {
    out.extend((body.len() as u32 - 4).to_be_bytes());
    out.extend(body);
    out.extend(crc.to_be_bytes());
}

// ---- süzgeç ----

fn rgb_row(img: &Image, r: Rect, y: usize, out: &mut [u8]) {
    let x = r.x as usize * 4;
    let src = &img.row(r.y as usize + y)[x..x + r.w as usize * 4];
    for (d, s) in out.as_chunks_mut::<3>().0.iter_mut().zip(src.as_chunks::<4>().0) {
        *d = [s[2], s[1], s[0]];
    }
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (a16, b16, c16) = (a as i16, b as i16, c as i16);
    let (pa, pb, pc) = ((b16 - c16).abs(), (a16 - c16).abs(), (a16 + b16 - 2 * c16).abs());
    let bc = if pb <= pc { b } else { c };
    if pa <= pb && pa <= pc { a } else { bc }
}

fn cost(v: &[u8]) -> u32 {
    v.iter().map(|b| (*b as i8).unsigned_abs() as u32).sum()
}

/// Satır başına süzgeç baytı + süzülmüş RGB. Mutlak toplamı en küçük süzgeç seçilir.
fn filter(img: &Image, r: Rect, from: usize, to: usize) -> Vec<u8> {
    let line = r.w as usize * 3;
    let mut out = Vec::with_capacity((line + 1) * (to - from));
    // Başta 3 sıfır bayt: soldaki piksel her zaman `[i]`, kendisi `[i + 3]`.
    let mut prev = vec![0u8; line + 3];
    let mut cur = vec![0u8; line + 3];
    if from > 0 {
        rgb_row(img, r, from - 1, &mut prev[3..]);
    }
    let (mut sub, mut up, mut pae) = (vec![0u8; line], vec![0u8; line], vec![0u8; line]);
    for y in from..to {
        rgb_row(img, r, y, &mut cur[3..]);
        let (x, a) = (&cur[3..], &cur[..line]);
        let (b, c) = (&prev[3..], &prev[..line]);
        for i in 0..line {
            up[i] = x[i].wrapping_sub(b[i]);
        }
        let u = cost(&up);
        if u == 0 {
            out.push(2);
            out.extend(&up);
        } else {
            for i in 0..line {
                sub[i] = x[i].wrapping_sub(a[i]);
            }
            for i in 0..line {
                pae[i] = x[i].wrapping_sub(paeth(a[i], b[i], c[i]));
            }
            let (s, p) = (cost(&sub), cost(&pae));
            let (id, v) = if u <= s && u <= p { (2, &up) } else if s <= p { (1, &sub) } else { (4, &pae) };
            out.push(id);
            out.extend(v);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    out
}

// ---- sağlama toplamları ----

const CRC: [[u32; 256]; 8] = {
    let mut t = [[0; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let (mut c, mut k) = (i as u32, 0);
        while k < 8 {
            c = if c & 1 == 1 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[0][i] = c;
        i += 1;
    }
    let mut n = 1;
    while n < 8 {
        let mut i = 0;
        while i < 256 {
            t[n][i] = t[0][(t[n - 1][i] & 0xff) as usize] ^ (t[n - 1][i] >> 8);
            i += 1;
        }
        n += 1;
    }
    t
};

fn crc32(d: &[u8]) -> u32 {
    let (blocks, rest) = d.as_chunks::<8>();
    let mut c = !0u32;
    for b in blocks {
        let v = u64::from_le_bytes(*b) ^ c as u64;
        c = (0..8).fold(0, |x, i| x ^ CRC[7 - i][(v >> (8 * i)) as usize & 0xff]);
    }
    !rest.iter().fold(c, |c, b| CRC[0][((c ^ *b as u32) & 0xff) as usize] ^ (c >> 8))
}

const ADLER: u32 = 65521;

fn adler32(d: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for part in d.chunks(5552) {
        for v in part {
            a += *v as u32;
            b += a;
        }
        a %= ADLER;
        b %= ADLER;
    }
    b << 16 | a
}

/// `x`'in ardından `len` baytlık, toplamı `y` olan veri gelince oluşan toplam.
fn adler_join(x: u32, y: u32, len: usize) -> u32 {
    let m = ADLER as u64;
    let (a, b, c, d) = ((x & 0xffff) as u64, (x >> 16) as u64, (y & 0xffff) as u64, (y >> 16) as u64);
    let lo = (a + c + m - 1) % m;
    let hi = (b + d + (len as u64 % m) * (a + m - 1)) % m;
    (hi << 16 | lo) as u32
}

// ---- deflate ----

const WINDOW: usize = 32768;
const HASH_BITS: u32 = 15;
const MAX_LEN: usize = 258;
/// Blok başına simge: tablo maliyeti ile değişen içeriğe uyum arasında denge.
const BLOCK: usize = 48 * 1024;
const MATCH: u32 = 1 << 31;

struct Bits<'a> {
    out: &'a mut Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits<'_> {
    /// En çok 32 bit.
    fn put(&mut self, v: u32, n: u32) {
        self.acc |= (v as u64) << self.n;
        self.n += n;
        if self.n >= 32 {
            self.out.extend((self.acc as u32).to_le_bytes());
            self.acc >>= 32;
            self.n -= 32;
        }
    }
    fn align(&mut self) {
        let bytes = self.n.div_ceil(8) as usize;
        self.out.extend(&self.acc.to_le_bytes()[..bytes]);
        (self.acc, self.n) = (0, 0);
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

/// Uzunluğun (simge, ek bit sayısı, ek bitler) karşılığı.
fn len_code(len: u32) -> (u32, u32, u32) {
    if len == MAX_LEN as u32 {
        return (285, 0, 0);
    }
    let (c, n, x) = bucket(len - 3, 4);
    (257 + c, n, x)
}

fn load4(d: &[u8], i: usize) -> Option<u32> {
    d.get(i..i + 4)?.first_chunk().map(|b| u32::from_le_bytes(*b))
}

fn match_len(d: &[u8], at: usize, i: usize) -> usize {
    let max = (d.len() - i).min(MAX_LEN);
    let (a, b) = (&d[at..at + max], &d[i..i + max]);
    let mut n = 0;
    for (x, y) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        let diff = u64::from_le_bytes(*x) ^ u64::from_le_bytes(*y);
        if diff != 0 {
            return n + diff.trailing_zeros() as usize / 8;
        }
        n += 8;
    }
    n + a[n..].iter().zip(&b[n..]).take_while(|(x, y)| x == y).count()
}

/// Simge: düz bayt ya da `MATCH | (uzunluk - 3) << 15 | (uzaklık - 1)`.
struct Block {
    tokens: Vec<u32>,
    lit: [u32; 286],
    dist: [u32; 30],
}

fn deflate(d: &[u8], last: bool, out: &mut Vec<u8>) {
    let mut bits = Bits { out, acc: 0, n: 0 };
    let mut b = Block { tokens: Vec::with_capacity(BLOCK + 64), lit: [0; 286], dist: [0; 30] };
    // Konum + 1; 0 = boş. Kova başına iki aday: en yeni ve bir önceki.
    let mut table = vec![[0u32; 2]; 1 << HASH_BITS];
    let (mut i, mut misses) = (0, 0usize);
    while i < d.len() {
        let mut best = (0, 0);
        if let Some(key) = load4(d, i) {
            let slot = &mut table[(key.wrapping_mul(0x9e37_79b1) >> (32 - HASH_BITS)) as usize];
            for at in *slot {
                let at = at as usize;
                if at != 0 && i + 1 - at <= WINDOW && load4(d, at - 1) == Some(key) {
                    let len = match_len(d, at - 1, i);
                    if len > best.0 {
                        best = (len, i + 1 - at);
                    }
                }
            }
            *slot = [i as u32 + 1, slot[0]];
        }
        let (len, dist) = best;
        if len >= 4 {
            b.tokens.push(MATCH | (len as u32 - 3) << 15 | (dist as u32 - 1));
            b.lit[len_code(len as u32).0 as usize] += 1;
            b.dist[bucket(dist as u32 - 1, 2).0 as usize] += 1;
            // Eşleşmenin içinden seyrek örnek: sonraki aramalar yakın adayları bulsun.
            for k in (i + 1..i + len.min(16)).step_by(3) {
                if let Some(key) = load4(d, k) {
                    let slot = &mut table[(key.wrapping_mul(0x9e37_79b1) >> (32 - HASH_BITS)) as usize];
                    *slot = [k as u32 + 1, slot[0]];
                }
            }
            i += len;
            misses = 0;
        } else {
            // Gürültülü (fotoğraf) bölgede arama seyrekleşir.
            misses += 1;
            let n = (1 + misses / 64).min(16).min(d.len() - i);
            for v in &d[i..i + n] {
                b.tokens.push(*v as u32);
                b.lit[*v as usize] += 1;
            }
            i += n;
        }
        if b.tokens.len() >= BLOCK {
            write_block(&mut bits, &mut b, last && i == d.len());
        }
    }
    if !b.tokens.is_empty() {
        write_block(&mut bits, &mut b, last);
    }
    if !last {
        // Boş saklı blok: akışı bayta hizalar.
        bits.put(0, 3);
        bits.align();
        bits.out.extend([0, 0, 0xff, 0xff]);
    }
    bits.align();
}

/// Uzunluğu `limit`'i aşmayan Huffman kod uzunlukları. Kullanılan simge tekse uzunluğu 1'dir.
fn lengths(freq: &[u32], limit: usize) -> Vec<u8> {
    let mut out = vec![0u8; freq.len()];
    let mut syms: Vec<usize> = (0..freq.len()).filter(|i| freq[*i] > 0).collect();
    syms.sort_unstable_by_key(|i| freq[*i]);
    let n = syms.len();
    if n < 2 {
        syms.iter().for_each(|s| out[*s] = 1);
        return out;
    }
    // İki kuyruk yöntemi: yapraklar sıralı, iç düğümler zaten artan sırada doğar.
    let mut weight: Vec<u64> = syms.iter().map(|s| freq[*s] as u64).collect();
    let mut parent = vec![0usize; 2 * n - 1];
    let (mut leaf, mut node) = (0, n);
    for new in n..2 * n - 1 {
        let mut sum = 0;
        for _ in 0..2 {
            let take_leaf = leaf < n && (node >= new || weight[leaf] <= weight[node]);
            let k = if take_leaf { &mut leaf } else { &mut node };
            sum += weight[*k];
            parent[*k] = new;
            *k += 1;
        }
        weight.push(sum);
    }
    let mut depth = vec![0usize; 2 * n - 1];
    let mut count = vec![0u32; limit + 1];
    for k in (0..2 * n - 2).rev() {
        depth[k] = depth[parent[k]] + 1;
        if k < n {
            count[depth[k].min(limit)] += 1;
        }
    }
    // Sınıra kırpılanlar Kraft eşitsizliğini bozar: kısa kodlar uzatılarak düzeltilir.
    let mut total: u64 = (1..=limit).map(|l| (count[l] as u64) << (limit - l)).sum();
    while total > 1 << limit {
        count[limit] -= 1;
        if let Some(l) = (1..limit).rev().find(|l| count[*l] > 0) {
            count[l] -= 1;
            count[l + 1] += 2;
        }
        total -= 1;
    }
    // En seyrek simge en uzun kodu alır.
    let mut order = syms.iter();
    for l in (1..=limit).rev() {
        for s in order.by_ref().take(count[l] as usize) {
            out[*s] = l as u8;
        }
    }
    out
}

/// Kanonik kodlar; Huffman kodu yüksek bitinden yazıldığı için ters çevrilmiş. (kod, uzunluk)
fn codes(len: &[u8]) -> Vec<(u32, u32)> {
    let mut next = [0u32; 17];
    for l in 1..16 {
        next[l + 1] = (next[l] + len.iter().filter(|x| **x as usize == l).count() as u32) << 1;
    }
    len.iter()
        .map(|&l| {
            if l == 0 {
                return (0, 0);
            }
            let c = next[l as usize];
            next[l as usize] += 1;
            (c.reverse_bits() >> (32 - l as u32), l as u32)
        })
        .collect()
}

/// Kod uzunluklarının yinelemeli gösterimi: (simge, ek bit sayısı, ek bitler). RFC 1951 3.2.7
fn run_lengths(len: &[u8]) -> Vec<(u8, u32, u32)> {
    let mut out = Vec::new();
    for run in len.chunk_by(|a, b| a == b) {
        let (v, mut n) = (run[0], run.len());
        if v != 0 {
            out.push((v, 0, 0));
            n -= 1;
        }
        while n >= 3 {
            let k = match v {
                0 if n > 10 => (18, 7, n.min(138), 11),
                0 => (17, 3, n, 3),
                _ => (16, 2, n.min(6), 3),
            };
            out.push((k.0, k.1, (k.2 - k.3) as u32));
            n -= k.2;
        }
        out.extend((0..n).map(|_| (v, 0, 0)));
    }
    out
}

fn write_block(o: &mut Bits, b: &mut Block, last: bool) {
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    b.lit[256] = 1;
    let mut ll = lengths(&b.lit, 15);
    let mut dl = lengths(&b.dist, 15);
    ll.truncate(ll.iter().rposition(|l| *l > 0).map_or(257, |p| p + 1).max(257));
    dl.truncate(dl.iter().rposition(|l| *l > 0).map_or(1, |p| p + 1));
    let (lc, dc) = (codes(&ll), codes(&dl));
    let runs = run_lengths(&[&ll[..], &dl[..]].concat());
    let mut f = [0u32; 19];
    runs.iter().for_each(|r| f[r.0 as usize] += 1);
    let cl = lengths(&f, 7);
    let cc = codes(&cl);
    let used = ORDER.iter().rposition(|s| cl[*s] > 0).map_or(4, |p| p + 1).max(4);

    o.put(last as u32 | 2 << 1, 3);
    o.put((ll.len() as u32 - 257) | ((dl.len() as u32 - 1) << 5) | ((used as u32 - 4) << 10), 14);
    ORDER[..used].iter().for_each(|s| o.put(cl[*s] as u32, 3));
    for (s, n, x) in runs {
        let (c, l) = cc[s as usize];
        o.put(c | x << l, l + n);
    }
    for t in &b.tokens {
        if t & MATCH == 0 {
            let (c, l) = lc[*t as usize];
            o.put(c, l);
        } else {
            let (s, n, x) = len_code((t >> 15 & 0xff) + 3);
            let (c, l) = lc[s as usize];
            o.put(c | x << l, l + n);
            let (s, n, x) = bucket(t & 0x7fff, 2);
            let (c, l) = dc[s as usize];
            o.put(c | x << l, l + n);
        }
    }
    let (c, l) = lc[256];
    o.put(c, l);
    b.tokens.clear();
    b.lit.fill(0);
    b.dist.fill(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    #[test]
    fn checksums() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        let d: Vec<u8> = (0..200_000u32).map(|i| (i.wrapping_mul(i) >> 7) as u8).collect();
        for cut in [0, 1, 5552, 131_072, 199_999] {
            assert_eq!(adler_join(adler32(&d[..cut]), adler32(&d[cut..]), d.len() - cut), adler32(&d));
        }
    }

    #[test]
    fn huffman_lengths_are_limited_and_complete() {
        // Fibonacci sıklıkları en derin ağacı üretir.
        let mut f = vec![1u32, 1];
        while f.len() < 30 {
            f.push(f[f.len() - 1] + f[f.len() - 2]);
        }
        for limit in [7, 15] {
            let l = lengths(&f[..if limit == 7 { 19 } else { 30 }], limit);
            assert!(l.iter().all(|l| (1..=limit as u8).contains(l)));
            assert_eq!(l.iter().map(|l| 1u32 << (limit as u8 - l)).sum::<u32>(), 1 << limit);
        }
        assert_eq!(lengths(&[0, 5, 0], 15), [0, 1, 0]);
        assert_eq!(lengths(&[0, 0], 15), [0, 0]);
    }

    fn noise(seed: &mut u32) -> u32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        *seed
    }

    /// Bağımsız çözücü (Python PIL) ile gidiş dönüş: düz, gürültülü, geçişli ve çok küçük görüntüler.
    #[test]
    fn round_trip_through_pil() {
        let mut seed = 0x1234_5678;
        let mut check = |w: i32, h: i32, r: Rect, kind: u32| {
            let mut px = Vec::new();
            for y in 0..h as u32 {
                for x in 0..w as u32 {
                    let v = match kind {
                        0 => 0x0020_2428,
                        1 => noise(&mut seed),
                        2 => x * 255 / w as u32 | (y * 255 / h as u32) << 8 | ((x + y) & 0xff) << 16,
                        _ if (x / 40 + y / 30) % 2 == 0 => 0x00f0_f0f0,
                        _ => noise(&mut seed) & 0x0303_0303,
                    };
                    px.extend(v.to_le_bytes());
                }
            }
            let img = Image::new(w, h, px);
            let png = encode(&img, r).unwrap();
            let code = "import sys,io\nfrom PIL import Image\ni=Image.open(io.BytesIO(sys.stdin.buffer.read()))\n\
                        i.load()\nassert i.mode=='RGB',i.mode\nsys.stdout.buffer.write(b'%d %d\\n'%i.size+i.tobytes())";
            let mut c = Command::new("python3")
                .args(["-I", "-c", code])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .expect("python3 gerekli");
            c.stdin.take().unwrap().write_all(&png).unwrap();
            let out = c.wait_with_output().unwrap();
            assert!(out.status.success(), "PIL çözemedi (python-pillow kurulu mu?)");
            let mut want = format!("{} {}\n", r.w, r.h).into_bytes();
            for y in r.y..r.y + r.h {
                for p in img.row(y as usize)[r.x as usize * 4..(r.x + r.w) as usize * 4].chunks(4) {
                    want.extend([p[2], p[1], p[0]]);
                }
            }
            assert!(out.stdout == want, "{w}x{h} {r:?} tür {kind}");
        };
        for kind in 0..4 {
            check(701, 503, Rect::new(0, 0, 701, 503), kind);
            check(701, 503, Rect::new(13, 7, 333, 401), kind);
            check(3, 2, Rect::new(0, 0, 3, 2), kind);
        }
        check(1, 1, Rect::new(0, 0, 1, 1), 1);
        check(5, 900, Rect::new(4, 0, 1, 900), 1);
        check(1920, 1200, Rect::new(0, 0, 1920, 1200), 3);
    }

    #[test]
    fn bad_rects_are_refused() {
        let img = Image::new(4, 4, vec![0; 64]);
        for r in [Rect::new(0, 0, 0, 4), Rect::new(-1, 0, 2, 2), Rect::new(3, 3, 2, 1)] {
            assert!(encode(&img, r).is_none());
        }
    }
}

//! Ham baytlar ve düşmanca girdilerle Conn testleri.

use jw_sys::{AsRawFd, Mmap, OwnedFd, memfd};
use jw_wire::{Arg, ArgKind, Conn, Interface, MAX_MESSAGE, Message, WireError, fixed_to_f64, proto};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;

static OTHER: Interface = Interface { name: "x", version: 1, requests: &[], events: &[] };

const fn msg(args: &'static [ArgKind]) -> Message {
    Message { name: "test", since: 1, args, destructor: false }
}

static MIXED: Message = msg(&[
    ArgKind::Int,
    ArgKind::Uint,
    ArgKind::Fixed,
    ArgKind::Str { nullable: false },
    ArgKind::Str { nullable: true },
    ArgKind::Object { nullable: true, iface: None },
    ArgKind::Object { nullable: false, iface: Some(&OTHER) },
    ArgKind::NewId { iface: Some(&OTHER) },
    ArgKind::NewId { iface: None },
    ArgKind::Array,
    ArgKind::Fd,
]);
static STR: Message = msg(&[ArgKind::Str { nullable: false }]);
static OPT_STR: Message = msg(&[ArgKind::Str { nullable: true }]);
static UINT: Message = msg(&[ArgKind::Uint]);
static ARRAY: Message = msg(&[ArgKind::Array]);
static FD: Message = msg(&[ArgKind::Fd]);
static FD40: Message = msg(&[ArgKind::Fd; 40]);
static EMPTY: Message = msg(&[]);

fn pair() -> (Conn, Conn) {
    let (a, b) = UnixStream::pair().unwrap();
    (Conn::new(a).unwrap(), Conn::new(b).unwrap())
}

fn raw() -> (UnixStream, Conn) {
    let (a, b) = UnixStream::pair().unwrap();
    (a, Conn::new(b).unwrap())
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|w| w.to_ne_bytes()).collect()
}

/// Gövdeyi doğru başlıkla sarıp çözer.
fn decode(body: &[u8], m: &Message) -> Result<Vec<Arg>, WireError> {
    let (mut a, mut c) = raw();
    a.write_all(&words(&[1, ((body.len() as u32 + 8) << 16)])).unwrap();
    a.write_all(body).unwrap();
    c.read().unwrap();
    c.take(m)
}

fn file(text: &str) -> Arg {
    Arg::Fd(memfd("t", text.as_bytes(), false).unwrap())
}

fn content(fd: &OwnedFd, len: usize) -> String {
    let m = Mmap::map_ro(fd.as_raw_fd(), len, 0).unwrap();
    String::from_utf8(m.as_slice().to_vec()).unwrap()
}

#[test]
fn round_trip_all_kinds() {
    let (mut a, mut b) = pair();
    a.send(
        7,
        3,
        &MIXED,
        &[
            Arg::Int(-5),
            Arg::Uint(u32::MAX),
            Arg::fixed(-1.5),
            Arg::Str(Some("ığüş".into())),
            Arg::Str(None),
            Arg::Object(0),
            Arg::Object(9),
            Arg::NewId(10),
            Arg::NewIdDyn { name: "wl_seat".into(), version: 5, id: 11 },
            Arg::Array(vec![1, 2, 3, 4, 5]),
            file("dosya"),
        ],
    );
    let n = a.pending_out();
    assert_eq!(n % 4, 0);
    assert!(a.flush().unwrap());
    assert_eq!(a.pending_out(), 0);
    assert!(b.read().unwrap());
    assert_eq!(b.next_header().unwrap(), Some((7, 3)));
    let args = b.take(&MIXED).unwrap();
    assert!(matches!(
        &args[..],
        [
            Arg::Int(-5),
            Arg::Uint(u32::MAX),
            Arg::Fixed(-384),
            Arg::Str(Some(s)),
            Arg::Str(None),
            Arg::Object(0),
            Arg::Object(9),
            Arg::NewId(10),
            Arg::NewIdDyn { name, version: 5, id: 11 },
            Arg::Array(arr),
            Arg::Fd(fd),
        ] if s == "ığüş" && name == "wl_seat" && arr == &[1, 2, 3, 4, 5] && content(fd, 5) == "dosya"
    ), "{args:?}");
    assert_eq!(b.next_header().unwrap(), None);
    assert_eq!(fixed_to_f64(-384), -1.5);
}

#[test]
fn exact_bytes() {
    // Belgedeki tel biçimi: wl_registry.bind = uint, string, uint, new_id
    let (mut a, mut c) = raw();
    c.send_request(
        2,
        &proto::wl_registry::INTERFACE,
        proto::wl_registry::req::BIND,
        &[Arg::Uint(4), Arg::NewIdDyn { name: "wl_shm".into(), version: 1, id: 3 }],
    );
    assert!(c.flush().unwrap());
    let mut want = words(&[2, 32 << 16, 4, 7]);
    want.extend(b"wl_shm\0\0");
    want.extend(words(&[1, 3]));
    let mut got = vec![0; want.len()];
    a.read_exact(&mut got).unwrap();
    assert_eq!(got, want);
}

#[test]
fn byte_by_byte() {
    let (mut a, mut c) = raw();
    let mut bytes = words(&[5, 20 << 16 | 1, 5]);
    bytes.extend(b"abcd\0\0\0\0");
    for (i, b) in bytes.iter().enumerate() {
        assert_eq!(c.next_header().unwrap(), None, "{i}");
        assert_eq!(c.take(&STR).unwrap_err(), WireError::Incomplete);
        a.write_all(&[*b]).unwrap();
        assert!(c.read().unwrap());
    }
    assert_eq!(c.next_header().unwrap(), Some((5, 1)));
    assert!(matches!(&c.take(&STR).unwrap()[..], [Arg::Str(Some(s))] if s == "abcd"));
}

#[test]
fn bad_sizes() {
    for size in [0u32, 4, 7, 9, 10, 11, 13, 0xffff] {
        let (mut a, mut c) = raw();
        a.write_all(&words(&[1, size << 16, 0, 0])).unwrap();
        c.read().unwrap();
        assert_eq!(c.next_header(), Err(WireError::BadSize(size as u16)));
        assert_eq!(c.take(&EMPTY).unwrap_err(), WireError::BadSize(size as u16));
    }
}

#[test]
fn malformed_bodies() {
    use WireError::*;
    let err = |body: &[u8], m| decode(body, m).unwrap_err();
    let bytes = |len: u32, b: &[u8]| [&words(&[len])[..], b].concat();
    assert_eq!(err(&[], &UINT), Truncated);
    assert_eq!(err(&words(&[1, 2]), &UINT), TrailingData);
    assert_eq!(err(&words(&[1]), &EMPTY), TrailingData);
    // string
    assert_eq!(err(&words(&[0]), &STR), UnexpectedNull);
    assert!(matches!(decode(&words(&[0]), &OPT_STR).unwrap()[..], [Arg::Str(None)]));
    assert!(matches!(&decode(&bytes(1, &[0; 4]), &STR).unwrap()[..], [Arg::Str(Some(s))] if s.is_empty()));
    assert_eq!(err(&bytes(4, b"abcd"), &STR), BadString);
    assert_eq!(err(&bytes(4, b"a\0c\0"), &STR), BadString);
    assert_eq!(err(&bytes(5, b"abcd"), &STR), Truncated);
    for len in [u32::MAX, u32::MAX - 3, 1 << 31, 9] {
        assert_eq!(err(&bytes(len, b"abc\0"), &STR), Truncated);
        assert_eq!(err(&bytes(len, b"abc\0"), &ARRAY), Truncated);
    }
    // Geçersiz UTF-8 istemciyi düşürmez.
    assert!(matches!(&decode(&bytes(3, b"\xff\xfe\0\0"), &STR).unwrap()[..], [Arg::Str(Some(s))] if s == "\u{fffd}\u{fffd}"));
    // null nesne / id
    static OBJ: Message = msg(&[ArgKind::Object { nullable: false, iface: None }]);
    static NEW: Message = msg(&[ArgKind::NewId { iface: Some(&OTHER) }]);
    static DYN: Message = msg(&[ArgKind::NewId { iface: None }]);
    assert_eq!(err(&words(&[0]), &OBJ), UnexpectedNull);
    assert_eq!(err(&words(&[0]), &NEW), UnexpectedNull);
    assert_eq!(err(&words(&[0, 1, 5]), &DYN), UnexpectedNull);
    assert_eq!(err(&words(&[1, 0, 1, 0]), &DYN), UnexpectedNull);
    assert_eq!(err(&words(&[1, 0, 1]), &DYN), Truncated);
    assert_eq!(err(&[], &FD), MissingFd);
}

/// Rastgele baytlar hiçbir arayüzde panik üretmemeli.
#[test]
fn fuzz_all_interfaces() {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let (mut a, b) = UnixStream::pair().unwrap();
    let mut c = Conn::new(b.try_clone().unwrap()).unwrap();
    let (mut good, mut bad) = (0, 0);
    for _ in 0..20 {
        for m in proto::ALL.iter().flat_map(|i| i.requests.iter().chain(i.events)) {
            let n = (rnd() % 12) as usize;
            // Küçük değerler geçerli uzunluk/id olasılığını artırır.
            let body: Vec<u32> = (0..n).map(|_| if rnd() % 3 == 0 { rnd() as u32 } else { rnd() as u32 % 9 }).collect();
            a.write_all(&words(&[1, (n as u32 * 4 + 8) << 16])).unwrap();
            a.write_all(&words(&body)).unwrap();
            c.read().unwrap();
            match c.take(m) {
                Ok(args) => {
                    assert_eq!(args.len(), m.args.len());
                    good += 1;
                }
                Err(_) => {
                    bad += 1;
                    c = Conn::new(b.try_clone().unwrap()).unwrap();
                }
            }
        }
    }
    assert!(good > 100 && bad > 100, "{good} {bad}");
}

#[test]
fn fds_arrive_before_their_message() {
    let (mut a, mut c) = raw();
    let (x, y) = (memfd("x", b"1", false).unwrap(), memfd("y", b"2", false).unwrap());
    // İki fd de ilk mesajın ilk yarısıyla gelir.
    let m = words(&[1, 8 << 16]);
    jw_sys::send_fds(a.as_raw_fd(), &m[..3], &[x.as_raw_fd(), y.as_raw_fd()]).unwrap();
    c.read().unwrap();
    assert_eq!(c.next_header().unwrap(), None);
    a.write_all(&m[3..]).unwrap();
    a.write_all(&m).unwrap();
    c.read().unwrap();
    for want in ["1", "2"] {
        let args = c.take(&FD).unwrap();
        assert!(matches!(&args[..], [Arg::Fd(fd)] if content(fd, 1) == want));
    }
    assert_eq!(c.next_header().unwrap(), None);
}

#[test]
fn many_fds_keep_order() {
    let (mut a, mut b) = pair();
    for i in 0..200 {
        a.send(i, 0, &UINT, &[Arg::Uint(i)]);
        a.send(i, 1, &FD, &[file(&format!("{i:03}"))]);
    }
    // Tek mesajda sendmsg sınırından çok fd.
    let forty: Vec<Arg> = (0..40).map(|i| file(&format!("{i:03}"))).collect();
    a.send(1000, 2, &FD40, &forty);
    assert!(a.flush().unwrap());
    let (mut next, mut reads) = (0, 0);
    loop {
        assert!(b.read().unwrap());
        reads += 1;
        while let Some((obj, op)) = b.next_header().unwrap() {
            match op {
                0 => assert!(matches!(b.take(&UINT).unwrap()[..], [Arg::Uint(v)] if v == obj)),
                1 => {
                    assert!(matches!(&b.take(&FD).unwrap()[..], [Arg::Fd(fd)] if content(fd, 3) == format!("{obj:03}")));
                    assert_eq!(obj, next);
                    next += 1;
                }
                _ => {
                    for (i, arg) in b.take(&FD40).unwrap().iter().enumerate() {
                        assert!(matches!(arg, Arg::Fd(fd) if content(fd, 3) == format!("{i:03}")));
                    }
                    assert_eq!(next, 200);
                    assert!(reads > 1, "read fd eşiğinde durmalıydı");
                    return;
                }
            }
        }
    }
}

#[test]
fn unclaimed_fds_are_capped() {
    let (a, mut c) = raw();
    let x = memfd("x", b"", false).unwrap();
    let mut result = Ok(true);
    for _ in 0..3 {
        // Tam mesaj oluşturmayan baytlarla fd yağdır.
        jw_sys::send_fds(a.as_raw_fd(), &[0], &[x.as_raw_fd(); 100]).unwrap();
        result = c.read();
    }
    assert_eq!(result.unwrap_err().kind(), ErrorKind::InvalidData);
}

#[test]
fn outgoing_fds_are_capped() {
    let (mut a, _b) = pair();
    // Karşı taraf okumuyor: soket dolar, sonra fd sınırı aşılır.
    a.send(1, 0, &ARRAY, &[Arg::Array(vec![0; 60000])]);
    while a.flush().unwrap() {
        a.send(1, 0, &ARRAY, &[Arg::Array(vec![0; 60000])]);
    }
    let fd = [file("x")];
    for _ in 0..300 {
        a.send(1, 0, &FD, &fd);
    }
    assert_eq!(a.flush().unwrap_err().kind(), ErrorKind::QuotaExceeded);
    assert_eq!(a.pending_out(), 0);
}

#[test]
fn backpressure() {
    let (mut a, mut b) = pair();
    let total = 200u32;
    for i in 0..total {
        a.send(i + 1, 0, &ARRAY, &[Arg::Array(vec![i as u8; 20_001])]);
    }
    assert!(!a.flush().unwrap());
    assert!(a.pending_out() > 0);
    let mut seen = 0;
    while seen < total {
        a.flush().unwrap();
        assert!(b.read().unwrap());
        while let Some((obj, _)) = b.next_header().unwrap() {
            assert_eq!(obj, seen + 1);
            assert!(matches!(&b.take(&ARRAY).unwrap()[..], [Arg::Array(v)] if v.len() == 20_001 && v.iter().all(|x| *x == seen as u8)));
            seen += 1;
        }
    }
    assert!(a.flush().unwrap());
    assert_eq!(a.pending_out(), 0);
}

#[test]
fn max_message_size() {
    let (mut a, mut b) = pair();
    let len = MAX_MESSAGE - 12;
    a.send(1, 0, &ARRAY, &[Arg::Array(vec![7; len + 1])]); // sığmaz: yok sayılır
    assert_eq!(a.pending_out(), 0);
    a.send(1, 0, &ARRAY, &[Arg::Array(vec![7; len])]);
    assert_eq!(a.pending_out(), MAX_MESSAGE);
    a.flush().unwrap();
    b.read().unwrap();
    assert!(matches!(&b.take(&ARRAY).unwrap()[..], [Arg::Array(v)] if v.len() == len));
}

#[test]
fn eof_after_data() {
    let (mut a, mut c) = raw();
    a.write_all(&words(&[1, 8 << 16])).unwrap();
    drop(a);
    assert!(c.read().unwrap(), "kapanmadan önceki veri kaybolmamalı");
    c.take(&EMPTY).unwrap();
    assert!(!c.read().unwrap());
    assert!(!c.read().unwrap());
    c.send(1, 0, &EMPTY, &[]);
    assert!(c.flush().is_err());
    assert!(c.flush().is_err());
}

#[test]
fn reset_is_close() {
    let (mut a, b) = pair();
    a.send(1, 0, &EMPTY, &[]);
    a.flush().unwrap();
    drop(b); // okunmamış veriyle kapanış ECONNRESET üretir
    assert!(!a.read().unwrap());
}

#[test]
fn string_with_nul_is_cut() {
    let (mut a, mut b) = pair();
    a.send(1, 0, &STR, &[Arg::Str(Some("ab\0cd".into()))]);
    a.flush().unwrap();
    b.read().unwrap();
    assert!(matches!(&b.take(&STR).unwrap()[..], [Arg::Str(Some(s))] if s == "ab"));
}

#[test]
#[cfg(debug_assertions)]
fn signature_mismatch_asserts() {
    for args in [vec![], vec![Arg::Int(1)], vec![Arg::Uint(1), Arg::Uint(2)]] {
        let r = std::panic::catch_unwind(|| pair().0.send(1, 0, &UINT, &args));
        assert!(r.is_err());
    }
}

#[test]
fn proto_tables() {
    use proto::*;
    assert_eq!(ALL.len(), 95);
    assert_eq!(org_kde_kwin_server_decoration_manager::mode::SERVER, 2);
    assert!(org_kde_kwin_server_decoration::INTERFACE.requests[org_kde_kwin_server_decoration::req::RELEASE as usize].destructor);
    assert_eq!((wl_surface::req::ATTACH, wl_surface::ev::ENTER), (1, 0));
    assert_eq!(wl_output::transform::_90, 1);
    assert_eq!(wl_shm::format::XRGB2101010, 0x3033_5258);
    let bind = &wl_registry::INTERFACE.requests[wl_registry::req::BIND as usize];
    assert_eq!(bind.args, [ArgKind::Uint, ArgKind::NewId { iface: None }]);
    // Protokoller arası başvuru
    let tool = &wp_cursor_shape_manager_v1::INTERFACE.requests[wp_cursor_shape_manager_v1::req::GET_TABLET_TOOL_V2 as usize];
    assert!(matches!(tool.args[1], ArgKind::Object { iface: Some(i), .. } if std::ptr::eq(i, &zwp_tablet_tool_v2::INTERFACE)));
    // Döngüsel başvurulara rağmen Debug sonlanır.
    assert!(format!("{:?}", wl_surface::INTERFACE.requests).contains("wl_buffer"));
}

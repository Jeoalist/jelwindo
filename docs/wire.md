# jw-wire

Wayland tel protokolü: çerçeveleme, argüman kodlama/çözme, fd kuyruğu ve üretilmiş protokol tabloları.
Yön bağımsızdır; sunucu da nested arka uç (istemci) da aynı `Conn`'u kullanır.

## Genel API

Sözleşmedeki imzalar aynen vardır. Eklemeler:

- `Conn::send_event(object, &INTERFACE, opcode, args)` ve `send_request(..)`: mesajı tablodan bulur.
  Tabloda olmayan opcode panikler (programcı hatası).
- `Conn::socket()`, `AsRawFd`; `Arg::fixed(f64)`, `fixed_to_f64(i32)`; `MAX_MESSAGE` (65532).
- `WireError`: `BadSize, Incomplete, Truncated, TrailingData, BadString, UnexpectedNull, MissingFd`.
- `proto::ALL`: tüm arayüzler.

Kullanım: `read()` → `next_header()` `Some` verdikçe nesneyi bul, `take(&iface.requests[opcode])` → sonda `flush()`.
`next_header`'ın verdiği opcode istemciden gelir: tabloya `.get(opcode)` ile bakılmalı.

## Protokoller ve üretici

`crates/wire/protocols/` 26 XML içerir (lisans başlıkları korunmuş). 22'si sistemdeki wayland 1.26.0 ve
wayland-protocols 1.50 paketlerinden, 4 wlr dosyası `gitlab.freedesktop.org/wlroots/wlr-protocols` master dalından.
Wlr dosyaları arşivlenmiş GitHub aynasıyla karşılaştırıldı: farklar yalnızca sonraki güncellemeler
(layer-shell v5, `finished` yıkıcı işareti, metin düzeltmeleri).

`python3 tools/protogen.py` `src/proto.rs`'i üretir, `--check` güncelliğini denetler. Bilinmeyen arayüz başvurusu ve
ad çakışması üretimi durdurur. Adlar: rakamla başlayan girdi `_` öneki alır (`wl_output::transform::_90`), Rust anahtar
sözcüğü olan modül adı `_` soneki alır.

## Tasarım kararları

- **Hatalı veri** her zaman `WireError` olur; sonrasında bağlantı kapatılmalıdır. Fazladan veri de hatadır. Geçersiz UTF-8
  hata değildir, `U+FFFD` ile değiştirilir: bozuk pencere başlığı istemciyi düşürmesin.
- **`read` sınırlıdır:** 128 KiB işlenmemiş veri ya da 64 bekleyen fd'de durur; kalan için epoll yeniden uyandırır.
  Kapanıştan önce gelen veri kaybolmaz: önce `true`, sonraki çağrıda `false`. `hangup` görünce hemen koparmayın.
- **fd sınırları:** Gelen kuyrukta 256'yı aşan sahipsiz fd `InvalidData`. Giden kuyrukta 256'yı aşarsa bağlantı bozulur
  ve `flush` hata verir (okumayan istemci fd'lerimizi tüketemesin).
- **Gönderimde** sendmsg başına en çok 28 fd (libwayland'ın alım sınırı); fd hiçbir zaman mesajından geç gitmez.
- `send` fd'leri çoğaltır. Hata döndüremediğinden çoğaltma hatasını sonraki `flush` bildirir.

## Sunucu yazarken dikkat

- `send` nesnenin **sürümünü denetlemez**. İstemcinin bağladığından yeni olay göndermek libwayland istemcisini düşürür
  (denemede grim: "has no event 6"). `Message::since` ile karşılaştırılmalı.
- Null olamayan nesne argümanına 0 vermek debug'da panikler, release'de mesajı düşürür. Yok edilmiş yüzey için
  `leave` gibi olaylar gönderilmemeli.
- `MAX_MESSAGE`'ı aşan mesaj stderr'e not düşülüp atılır. 4096 bayttan büyük mesajı eski libwayland istemcileri alamayabilir;
  istemciden gelip başkasına aktarılan metinler (başlık vb.) kısaltılmalı.

## Bilinen eksikler

- Enum'ların `bitfield` ve `since` bilgisi, argümanların enum bağı üretilmez.
- Fazla fd gönderen ama mesaj sayısı tutarlı görünen istemcide fazlalık ancak 256 sınırında yakalanır.

## Sözleşmeden sapmalar

İmza sapması yok. Davranış: `read` "sokette ne varsa" değil, yukarıdaki sınıra kadar okur.

## Nasıl test edildi

- `cargo test -p jw-wire`: 17 test geçti, uyarı yok. Ham bayt biçimi, bayt bayt gelen mesaj, bozuk boylar ve gövdeler,
  tüm arayüzlerde rastgele girdi, erken gelen fd, 200+40 fd sırası, fd sınırları, geri basınç, EOF.
- `tools/interop/run.sh` (özel geçici `XDG_RUNTIME_DIR`; cc, wayland-scanner, grim, wl-clipboard ister), hepsi geçti:
  - `proto.rs`, `wayland-scanner`'ın C tablolarıyla karşılaştırıldı: 93 arayüzün 565 satırı (ad, sürüm, imza, tip) aynı.
    Sonradan eklenen KDE `server-decoration.xml` (2 arayüz, LGPL-2.1-or-later, plasma-wayland-protocols) bu karşılaştırmada yoktu.
    Yıkıcı işareti ve enum değerleri C tablolarında olmadığından bu karşılaştırmanın dışındadır.
  - libwayland-client ile C istemcisi: toplu 100 `create_pool` ve 100 keymap fd'si, içerik ve sıra doğru.
  - `grim`: screencopy görüntüsü piksel piksel aynı.
  - `wl-copy` → `wl-paste`: 405264 bayt aynı (istemciler ext-data-control seçti; wlr sürümü gerçek istemciyle denenmedi).
- `examples/interop_server.rs` yalnızca bu deneme içindir. xdg-shell gibi pencere akışları gerçek istemciyle sınanmadı;
  bu akışlar için yalnızca tablolar doğrulandı.

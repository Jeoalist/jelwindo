# jw-render

CPU ile bileştirme: dikdörtgen/bölge aritmetiği, XRGB8888 tuvale dolgu/çerçeve/görüntü çizimi, Xcursor tema
okuyucu ve hata ayıklama için PNG yazıcı. Bağımlılığı yok, iş parçacığı açmaz, küresel durumu yok.

## API

```rust
Rect::{new, is_empty, intersect -> Rect (yoksa boş), union (sınırlayıcı kutu), contains(x, y), contains_rect, translate}
Region::{new, from_rects, add, subtract, intersect /* Rect alır */, add_region, subtract_region, intersect_region,
         translate, rects, bounds, contains(x, y), is_empty, clear, simplify(max)}
Canvas { pixels, stride, w, h }::{fill, border, image, to_rgba -> Option<Vec<u8>>}
Format::has_alpha;  Transform::{from_wl(u32), swaps_axes, to_buffer(rect, boyut)}
cursor::Theme::{load(ad, boyut) -> Theme, load_from(&[PathBuf], ad, boyut), get(şekil) -> Option<&CursorFrames>, size}
cursor::CursorFrames { frames }::{is_animated, frame_at(ms) -> (&CursorFrame, Option<kalan_ms>)}
cursor::CursorFrame { w, h, hot_x, hot_y, delay_ms, pixels }::image();  cursor::parse(&[u8], boyut)
png::encode(rgba, w, h) -> Vec<u8>   // geçersiz girdide boş vektör
```

### Çağıranın bilmesi gerekenler

- `dst`, `opaque` ve `clip` aynı (tuval, fiziksel piksel) koordinatlarındadır; `opaque` `dst`'ye göreli **değildir**.
- `src` ham tampon pikselidir, yani dönüşümden **önceki** koordinat. Viewporter kaynağı yüzey yönündedir:
  buffer_scale ile çarpılıp `Transform::to_buffer(r, (dönüşüm sonrası w, h))` ile çevrilmelidir.
- `Transform`, `set_buffer_transform` değeridir (içerik saat yönünün tersine döndürülmüş gelir, çizerken tersi alınır).
- `fill` ve `border` rengi premultiplied ister. `border` çerçeveyi `outer`'ın **içine** çizer.
- Tuvaldeki X baytı tanımsızdır (opak satırlar memcpy). Screencopy ARGB verecekse alfayı kendisi 255 yapmalıdır;
  `to_rgba` bunu yapar.
- Birebir kopya için `src` ve `dst` boyutları eşit olmalı. Sunucu yuvarlamada 1 piksel kaydırırsa pencerenin tamamı
  yeniden örneklenir ve bulanıklaşır.
- Yarı saydam karışım hedefi okur. Hedef write-combined DRM dumb buffer ise okuma çok yavaştır; bu durumda normal
  bellekteki gölge tampona çizilip hasar kopyalanmalı. Kopya yolu ve tam opak/tam saydam 8'li öbekler hedefi okumaz.
- İmleç boyutu fiziksel pikseldir (24 x 1.5 = 36).

## Tasarım kararları

- **Tek yol, ayrılabilir süzgeç.** Her eksen için hedef piksel -> (kaynak, ağırlık) tablosu kurulur (`axis.rs`).
  Önce yatay, sonra dikey; yatay işlenmiş satırlar halka tamponda yeniden kullanılır. 1:1 eksen "identity" olarak
  algılanır ve kaynak satırı doğrudan kopyalanır/karıştırılır. Çevirme tabloda, eksen takası satır okumada çözülür.
- **Süzgeç seçimi.** Oran <= 1.25: bilinear. Üstü: alan (kutu) filtresi. 2 -> 1.5 (oran 1.333) alan filtresine düşer:
  yine iki örnekli, yani bilinear kadar hızlı, ama her kaynak piksel eşit katkı verir (bilinear'da katkı
  0.67-0.83 arasında dalgalanır, ince yazı çizgileri düzensizleşir).
- **Dikiş yok.** Bir pikselin sonucu yalnızca mutlak konumuna bağlıdır; kırpma aralığına, SIMD kuyruğuna veya hangi
  çekirdeğin seçildiğine bağlı değildir. Bir-iki örnekli girdiler bu yüzden genel yolda da 8 bit ağırlık kullanır.
- **Birebir payı.** Boyut farkı ve kesirli başlangıç 1/128 pikselden küçükse tam piksele oturtulur.
- **Kenarlar** `src`'nin değdiği piksellere kenetlenir: kırpılan komşu sızmaz, premultiplied kenarda saçak oluşmaz.
- **SIMD.** Karışım ve yatay örnekleme AVX2 intrinsics, diğer döngüler AVX2 ile yeniden derlenen güvenli Rust; çalışma
  anında seçilir, yoksa aynı sonucu veren skaler yol. `unsafe` yalnızca `simd.rs`'te.
- **Region** y-bantlı tekil biçimdedir: aynı alan hep aynı listeyi verir, parçalanma birikmez; işlem başına O(n+m).
  Koordinatlar ±2^30'a kırpılır (istemcilerin INT32_MAX "sonsuz" bölgeleri çalışır). Hasar için `simplify(16)` gibi.
- **Kötü niyetli girdi.** Kısa `data`, hatalı stride, NaN/sonsuz ve |değer| > 1e7 olan `src` çizilmez. 32 kattan büyük
  küçültmede kaynak seyreltilir (maliyet tampon boyutuyla sınırsız artmaz). `opaque`'ın ilk 64 dikdörtgeni kullanılır,
  kalanı karışım yoluna düşer. Örtüşen `clip` ayrıklaştırılır (iki kez karışım olmaz).
- **İmleç.** `$XCURSOR_PATH`, yoksa `~/.local/share/icons:~/.icons:/usr/share/icons:/usr/share/pixmaps`; `Inherits`
  derinlik öncelikli, döngü korumalı, sonda `default` teması. Her temada önce istenen ad, sonra eş adlar aranır.
  Bulunamayan şekil temanın okuna, o da yoksa gömülü oka düşer. `None` yalnızca `"none"` ve boş ad içindir.
  Boyut eşit uzaklıktaysa büyük olan seçilir.
- **PNG.** Satır başına None/Sub/Up süzgeci, basit LZ77, sabit Huffman.

## Sözleşmeden sapmalar

İmzalar sözleşmedeki gibidir; eklemeler yukarıda. Davranış farkı: sözleşme "1'den fazla küçültmede kutu filtresi" der,
burada 1 ile 1.25 arası küçültme bilinear'dır (görev tanımındaki "hafif küçültmede bilinear" isteği).

## Bilinen eksikler

- 2'den büyük, tamsayı olmayan küçültmeler (ikiden çok örnek) yavaş: tam ekran 4 -> 1.5 yaklaşık 16 ms, 144 Hz'e yetmez.
  Maliyet kaynak piksel sayısıyla orantılıdır; küçük pencereye sığdırılan 4K video da etkilenir.
- 90/270 derece dönük tamponlar sütun sütun okunur; 1:1'de opak kopyanın yaklaşık 4 katı.
- Karışım ve örnekleme sRGB (gamma) uzayında yapılır, doğrusal ışıkta değil.
- 10 bitlik biçimler 8 bite dither'sız indirilir.
- Tek iş parçacıklı. Kırpma dikişsiz olduğundan ileride kare yatay şeritlere bölünüp paralel çizilebilir; denenmedi.
- AVX2'siz makinede hız ölçülmedi; skaler ve AVX2 karışım/yatay çekirdeklerin eşitliği testlidir.
- İmleç yalnızca Adwaita temasıyla (gerçek dosya) ve üretilmiş dosyalarla denendi.

## Testler ve ölçümler

Makine: Intel Core 5 210H, governor `powersave`, rustc/cargo 1.100.0. Çalıştırılan komutlar:

| Komut | Sonuç |
|---|---|
| `cargo test -p jw-render` | 25 geçti, 1 ignored, uyarı yok |
| `cargo test --release -p jw-render` | 25 geçti, 1 ignored |
| `cargo clippy -p jw-render --all-targets` | uyarı yok |
| `cargo test -p jw-render -- --ignored --nocapture system_theme` | `default` (-> Adwaita), 36 px: 36 şeklin hepsi 36x36 çözüldü; `wait`/`progress` 60 kare |
| Geçici demo -> PNG, `file` ve PIL 13.0.0 | geçerli 900x420 RGBA; imleçler, ölçekleme ve R90 gözle denetlendi |

Kapsam: bölge işlemleri bit haritasıyla; 600 rastgele görüntü (8 dönüşüm, kesirli `src`) bağımsız kayan noktalı başvuruyla
(en çok 3/255 fark); 600 rastgele sahne bölünmüş kırpmayla bayt bayt; 60 000 rastgele düşman girdi; bozuk Xcursor dosyaları;
PNG python zlib ile piksel piksel. Dikiş testinin gerçekten yakaladığı, ağırlık nicemlemesi bilerek bozularak doğrulandı.

`cargo run --release -p jw-render --example bench` (1920x1200 tam kare, tek iş parçacığı, 101 yinelemenin medyanı):

| İşlem | ms/kare |
|---|---|
| Opak kopya, XRGB 1:1 | 0.69 |
| ARGB 1:1, opak bölgesi tam | 0.72 |
| ARGB 1:1, pikseller opak ama bölge yok | 0.79 |
| Alfa karışımı, yarı saydam ARGB 1:1 | 1.01 |
| Alfa karışımı + alpha=0.8 | 1.33 |
| 2 -> 1.5 küçültme, opak | 1.88 |
| 2 -> 1.5 küçültme + karışım | 2.43 |
| 1 -> 1.5 büyütme, opak | 1.02 |
| 1 -> 1.5 büyütme + karışım | 1.62 |
| 3 -> 1.5 küçültme, opak | 3.00 |
| 4 -> 1.5 küçültme (genel yol), opak | 16.02 |
| 5 -> 1.5 küçültme (genel yol), opak | 21.05 |
| XBGR 1:1 | 0.80 |
| XRGB2101010 1:1 | 1.02 |
| 90 derece dönük 1:1 | 2.77 |
| Düz dolgu | 0.23 |
| `to_rgba` + PNG | 16.69 |

144 Hz kare bütçesi 6.94 ms. Tablo tek bir çalıştırmadandır. Hemen ardından yapılan ikinci çalıştırmada (makine boş değildi, yük ~3.5)
ana satırlar (kopya, karışım, 2 -> 1.5, 1 -> 1.5) benzer kaldı, bazı alt satırlar 2-3 kat yavaş çıktı (ör. 4 -> 1.5: 37 ms).
Ölçüm normal (önbellekli) belleğe yapıldı; gerçek DRM tamponunda ölçülmedi.

# jeshot

`hyprshot` betiğinin (grim + slurp + wl-copy) yerine geçen ekran görüntüsü aracı. Kod: `crates/jeshot`. Yalnızca `jw-sys` ve `jw-wire`
kullanır; dışarıdan çalıştırdığı tek program, varsa `notify-send`'dir.

## Kullanım

```
jeshot [screen [EKRAN]]   odaktaki ya da adı verilen ekran
jeshot region             ekranı dondurur: sürükleyince bölge, tıklayınca pencere; Esc ya da sağ tık vazgeçer
jeshot window             etkin pencere
```

| Seçenek | Anlam |
|---|---|
| `-o`, `--dir DİZİN` | kayıt dizini; yoksa açılır |
| `--no-save` | yalnızca pano |
| `--no-copy`, `--no-notify` | panoya kopyalama / bildirim yok |
| `--stdout` | PNG'yi standart çıktıya yazar; dosya, pano ve bildirim yok |
| `--delay SANİYE` | çekmeden (bölgede: dondurmadan) önce bekler; kesirli olabilir |

Kayıt dizini sırayla `-o`, `$JESHOT_DIR`, `$HYPRSHOT_DIR`, `$XDG_PICTURES_DIR`, `~/Pictures`. Dosya adı `YYYY-AA-GG-SSDDss_jeshot.png`
(yerel saat); aynı ad varsa `-2`, `-3`... eklenir. Kaydedilen yol standart çıktıya yazılır.

Çıkış kodu: 0 başarılı, 1 kullanıcı vazgeçti, 2 hata (iletisi stderr'de).

### Kısayollar

`~/.config/jelwindo/config.toml` içinde, var olan `SUPER+S` bloğunun yerine:

```toml
[[bind]]
key = "SUPER+S"
action = "exec"
arg = "jeshot"

[[bind]]
key = "SUPER+SHIFT+S"
action = "exec"
arg = "jeshot region"
```

`jeshot`, oturumun `PATH`'inde olmalıdır; değilse tam yolu yazılır.

## Nasıl çalışır

- **Yakalama:** `wlr-screencopy`, imleçsiz. Tampon compositor'ın verdiği fiziksel pikseldir ve hiçbir aşamada ölçeklenmez; bölge ve pencere bu
  tampondan kırpılır. Döndürülmüş ekranda görüntü önce dikleştirilir. 8 ve 10 bitlik RGB biçimleri tanınır (10 bit 8'e iner).
- **Bölge:** önce bütün ekranlar yakalanır, sonra görüntüleri `overlay` katmanında yarı parlaklıkta gösterilir. Kaplama sonradan açıldığı için
  görüntüye giremez. Sürüklenen dikdörtgen iki uç pikseli de içerir ve başladığı ekranda kalır. 4 mantıksal pikselden az oynama tıklamadır;
  pencere olmayan yere tıklanırsa seçim açık kalır.
- **Pencereler ve odak:** Hyprland uyumlu IPC (`monitors`, `clients`, `activewindow`). Üstten alta: özel alan, tam ekran (üstünde görünmesine izin
  verilen yüzenler onun da önünde), yüzen, döşeli. Pencere kenarlıksız alınır.
- **PNG:** RGB, satır başına Sub/Up/Paeth, LZ77 ve dinamik Huffman. Görüntü en çok 8 yatay şeride bölünüp ayrı iş parçacıklarında sıkıştırılır;
  her şerit kendi `IDAT` parçasıdır.
- **Pano:** `jeshot` kendini iç komutla (`__pano`) yeniden çalıştırır, PNG'yi stdin'den verir ve seçim kurulunca döner. Arka plan süreci ayrı
  oturumdadır (`setsid`), uçbirimi ve devraldığı çıktı yoktur; seçim değişince ya da compositor kapanınca biter. `ext-data-control`, yoksa
  `wlr-data-control`.
- **Bildirim:** `notify-send` başlatılır, beklenmez. Yoksa ya da başarısızsa sonuç değişmez. `--no-save` ile dosya olmadığından küçük resim de yoktur.

## Kararlar

- **Esc tuş koduyla** (evdev 1) tanınır, klavye düzeninden etkilenmez. Bedeli: `caps:escape` gibi bir ayarla Escape yapılmış başka tuş vazgeçirmez.
- **Seçim açıkken ikinci `jeshot` reddedilir** (`$XDG_RUNTIME_DIR/jeshot-EKRAN.lock`): yoksa kaplama ikinci görüntüye girerdi.
- **Kaydetme başarısız olsa da panoya kopyalanır**, sonra hata verilir; görüntü bir daha alınamayabilir.
- **IPC yoksa** tek ekranda `screen`, adı verilen ekran ve sürükleyerek seçim yine çalışır.
- **PNG yazıcı `jw-render`'dakinden ayrıdır:** o tek iş parçacıklı, sabit Huffman'lı bir hata ayıklama aracıdır.
- `jw-sys`'e `local_time`, `setsid` ve `Mmap` için `Sync` eklendi.

## Bilinen eksikler

- jelwindo dışında (Hyprland) IPC çizim sırasını ve fiziksel konumu vermez: üst üste binen iki yüzen pencerede son odaklanan üstte sayılır,
  kesirli ölçekte pencere görüntüsünün kenarı 1 piksel şaşabilir. jelwindo'da ikisi de kesindir (`stackOrder`, `pixelRect`; `docs/ipc.md`).
- `region`, `wp_viewporter` ve `layer-shell` ister. `cursor-shape` yoksa imleç artı biçimini almaz.
- Panodaki PNG, pano süreci yaşadıkça bellekte durur (tipik 0,5-3 MB).
- Başka araçların (ör. `slurp`) kaplaması ekrandaysa görüntüye girer.

## Test

24 Aralık 2026, `scripts/test-env.sh` içinde, headless jelwindo ile (`scripts/test.sh` bunu da CPU ve GPU çizimiyle çalıştırır):

```sh
scripts/test-env.sh -- cargo test -p jeshot
```

`jelwindo`'yu testler derler; hazır bir ikili `JW_TEST_SERVER=YOL` ile verilir. `grim`, `wl-clipboard`, `python3` ve Pillow gerekir.

| Ne | Sonuç |
|---|---|
| 21 birim testi: geometri, kırpma, 8 dönüşüm (`jw-render` ile karşılaştırarak), biçimler, adlandırma, JSON, pencere sırası, PNG'nin PIL ile gidiş dönüşü | geçti |
| 12 uçtan uca test, CPU ve GPU çizimiyle | geçti |
| etkin pencere, ölçek 1.25 / 1.5: görüntüde yalnızca pencerenin rengi, bir piksel dışında başka renk | doğru |
| üst üste iki yüzen pencere, odak fareyle alttakinde | tıklama üsttekini seçti |
| ekran, ölçek 1 / 1.25 / 1.5: `grim` ile | piksel piksel aynı, 1920x1200 |
| etkin pencere, ekrandan taşan pencere; bölge sürükleyerek (ters yönde, ekran dışına), tıklayarak | `grim` görüntüsünün kırpılmışıyla aynı |
| iki ekran (ölçek 1.5 ve 1.0): odak, ad, pencere, iki ekranda kaplama | doğru |
| Esc (Rus düzeniyle, sürüklerken de), sağ tık | kod 1; dosya, pano, bildirim yok |
| pano: `wl-paste` | dosyayla bayt bayt aynı, komut bittikten sonra da; `wl-copy` çalışınca süreç bitti |
| ad çakışması, olmayan ve yazılamayan dizin, `notify-send` yok/başarısız, kapalı çıktı | beklendiği gibi |
| gerçek dunst | bildirim küçük resim ve yolla göründü |

Süreler (release, 1920x1200, ölçek 1.5, 15 çalıştırmanın ortancası; `jeshot --no-notify` dosya ve pano dahil):

| Ekran | grim | jeshot | grim boyutu | jeshot boyutu |
|---|---|---|---|---|
| terminal + sade duvar kağıdı, CPU çizimi | 69 ms | 14 ms | 470 KB | 517 KB |
| aynısı, GPU çizimi | 78 ms | 17 ms | 481 KB | 539 KB |
| ayrıntılı duvar kağıtları (3 ayrı resim), GPU | 734-911 ms | 32-37 ms | 2,4-3,1 MB | 2,8-3,4 MB |

`hyprshot -m active -m output`: 1010 ms. Bölge kaplamasının açılması (12 çalıştırma, süreç başlangıcından `openlayer` olayına): CPU 11 ms, GPU 22 ms; ekrana çıkması buna en
çok bir kare ekler.

**Denenmeyen:** gerçek ekran ve canlı oturum, Hyprland, döndürülmüş ekran (yalnızca birim testi; jelwindo dönüşüm desteklemiyor), 10 bitlik ekran,
`wlr-data-control` yolu (jelwindo'da ext seçilir; yalnızca istek numaraları denetlendi).

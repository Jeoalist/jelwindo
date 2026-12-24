# Testler

Hiçbiri canlı oturuma dokunmaz: sunucu her zaman `--backend headless` ile, özel `XDG_*` dizinleri ve temiz ortamla başlar.
DRM, logind, evdev/touchpad ve VT geçişi burada **denenmez**.

## Çalıştırma

```sh
scripts/test.sh          # hepsi: denetimler, birim testleri, CPU ve GPU çizimiyle uçtan uca testler
scripts/test.sh -n 10    # kararsız test aramak için art arda 10 kez
```

Betik sırayla betik sözdizimini, dış bağımlılık olmadığını, uyarısız derlemeyi (`--all-targets`) ve `config.example.toml`'u denetler; sonra
testleri `test-env.sh` içinde koşut çalıştırır (toplam en çok 6 iş). Yalnızca düşenlerin çıktısını basar, tam çıktı `target/test/`
altındadır. Hepsi geçerse çıkış kodu 0, yoksa 1. Derlenmiş hâlde 20 sn'den kısa sürer. `rustfmt` ve `clippy` ölçüt değildir: kod elle,
geniş satırlarla biçimlenir.

`grim`, `wl-clipboard`, `python3` ve Pillow gerekir; `weston`, GPU ya da `xwayland-satellite` yoksa ilgili testler atlanır; X11 ve GPU için son satırda "ATLANDI" yazar.

Tek tek (`cargo` komutları `scripts/test-env.sh --` ile de çalışır):

```sh
cargo test -p jelwindo                              # CPU çizimi
JW_TEST_RENDERER=gpu cargo test -p jelwindo         # aynı testler GPU ile
scripts/test-env.sh -- cargo test -p jeshot         # jeshot
scripts/dene-uygulamalar.sh -r gpu                  # gerçek uygulamalar, ekran görüntüsüyle (target/deneme/TARİH)
scripts/dene-uygulamalar.sh -r gpu ghostty jestart  # yalnızca bunlar
```

**Ev dizini:** `test-env.sh` içinde `HOME` geçicidir, gerçek ev dizini salt okunurdur. Yalnızca bu depo, çalışma dizini, `CARGO_HOME`,
`RUSTUP_HOME` ve `CARGO_TARGET_DIR` yazılabilir. Gerçekten gerekiyorsa `--real-home`.

Bir test düşerse sunucu günlüğünün son 40 satırı basılır.

## Dosyalar

| Dosya | İçerik |
|---|---|
| `tests/common/mod.rs` | `Srv`: sunucuyu başlatır, IPC ile girdi gönderir, screencopy ile piksel okur; yalnızca kendi sürecini öldürür |
| `tests/common/client.rs` | `Client`: jw-wire üstünde istemci. Pencere, popup, katman, kilit; configure'ları kendisi onaylar, tüm olayları kaydeder. `auto = false` yanıtsız istemci yapar |
| `tests/arac_denetimi.rs` | Test istemcisinin weston'a karşı denetimi (weston yoksa atlanır) ve JSON okuyucu |
| `tests/pencereler.rs` | 23 uçtan uca test |
| `tests/serit.rs` | 17 test: kaydırmalı düzen (kısmen görünen sütunun pikselleri, iki ekran, fare, ölçek 1.5, canlı geçiş) ve rakam dizisi; öteki ekrana sessiz taşıma; tohumlu 5 x 400 rastgele işlem (delik, çakışma, görünmeyen odak, çizim sırası) |
| `tests/x11.rs` | 4 test: gerçek `xwayland-satellite` ile pencere, tuş, menü, kural, temizlik; çökünce yeniden başlama; sahte satellite ile çökme döngüsü ve devredilen fd'ler; program yokken `DISPLAY`. Yalnızca `test-env.sh` içinde; başka ikili için `JW_TEST_SATELLITE=YOL` |
| `tests/kotu_istemciler.rs` | 10 kötü istemci testi; her birinin sonunda yeni bir istemci pencere açıp kapatabilmelidir |
| `crates/jeshot/tests/uctan_uca.rs` | 12 test: gerçek `jeshot`; `grim`, PIL ve `wl-paste` ile karşılaştırma |
| `scripts/dene-uygulamalar.sh` | Gerçek uygulamalar `test-env.sh` içinde, 1920x1200, ölçek 1.5; HOME da geçicidir |

**pencereler:** tek pencere ve kenarlık pikselleri, 2-4 pencerede döşeme ve kapanınca yeniden yerleşme, odak (fare, tıklama, IPC), tuşların
yalnızca odaktakine gitmesi, kısayolun sızmaması, workspace, yer ayıran çubuk, klavyeyi alan katman (jestart durumu), popup yeri/dönmesi/kapanması,
tam ekran, `killactive`, ayar yenileme ve bozuk ayar, PNG, `--exit-after`, Ctrl+Alt+Backspace, oturum kilidi (kilit programı ölse de kilitli),
sığmayan kenarlık, 101 özel alan, gizlenen boşta kalma engeli.

**kotu_istemciler:** bozuk iletiler, rastgele veri, olmayan/yanlış türde nesne, geçersiz ya da yok edilmiş tampon, kısaltılmış shm havuzu, hiç okumayan
istemci, her aşamada kopma, yanıtsız istemci, 20.000 yüzey + 100 pencere, kesirli viewport kaynağı, protokol hatası ve başkasının kilidini açma denemesi.

## Sonuçlar (24 Aralık 2026)

- `scripts/test.sh`: 432 test geçti (birim 205, sunucu 91 CPU + 91 GPU, jeshot 33 CPU + 12 GPU), 2 yok sayıldı; derlenmiş hâlde 13-20 sn.
- Rastgele işlemler ayrıca 80 tohumla (32.000 işlem) denendi: hata yok.
- `dene-uygulamalar.sh -r gpu` (23 Aralık): ghostty, nemo, jestart, ags-rs, hyprpaper, zen açıldı; grim çalıştı; wl-copy/wl-paste 400 KB'yi birebir aktardı.

## Bilinmesi gerekenler

- **hyprpaper `--renderer cpu` ile açılmaz** ("Missing protocols"). GPU yolunda çalışır.
- Headless'ta sunucu kendiliğinden CPU'yu seçer; GPU için `-r gpu` gerekir.
- jestart, boş shader önbelleğiyle ilk aramada GPU yolunda 2-3 sn durur (istemci tarafında derleme). Sonraki açılışlarda görülmedi.
- zen'in ilk açılış penceresi kendini 1201x721'e kilitler ve karoyu doldurmaz; betik bu ekranı atlar.
- `hyprctl`, içinde "hyprpaper" geçen her isteği hyprpaper'a yönlendirir; ekran görüntüsü yolu bu adı içermemelidir.
- Yalıtılmış ortamda ses, ağ yöneticisi, bluetooth ve takvim yoktur; ags-rs'in bu parçaları denenmiş sayılmaz.

## Kapsam dışı

Pointer constraints, foreign-toplevel, fareyle taşıma (boyutlandırma yalnızca şeritte), üç parmak kaydırma, `code:N` ve tekerlek
kısayolları, pencere kuralları, doğrudan tarama ve kare zamanlaması için test yazılmadı.

# Testler

Hiçbiri canlı oturuma dokunmaz: sunucu her zaman `--backend headless` ile, özel `XDG_*` dizinleri ve temiz ortamla başlar.
DRM, logind, evdev/touchpad ve VT geçişi burada **denenmez**.

## Çalıştırma

```sh
cargo test -p jelwindo                              # CPU çizimi
JW_TEST_RENDERER=gpu cargo test -p jelwindo         # aynı testler GPU ile
scripts/dene-uygulamalar.sh -r gpu                  # gerçek uygulamalar, ekran görüntüsüyle (target/deneme/TARİH)
scripts/dene-uygulamalar.sh -r gpu ghostty jestart  # yalnızca bunlar
```

Bir test düşerse sunucu günlüğünün son 40 satırı basılır.

## Dosyalar

| Dosya | İçerik |
|---|---|
| `tests/common/mod.rs` | `Srv`: sunucuyu başlatır, IPC ile girdi gönderir, screencopy ile piksel okur; yalnızca kendi sürecini öldürür |
| `tests/common/client.rs` | `Client`: jw-wire üstünde istemci. Pencere, popup, katman, kilit; configure'ları kendisi onaylar, tüm olayları kaydeder. `auto = false` yanıtsız istemci yapar |
| `tests/arac_denetimi.rs` | Test istemcisinin weston'a karşı denetimi (weston yoksa atlanır) ve JSON okuyucu |
| `tests/pencereler.rs` | 22 uçtan uca test |
| `tests/kotu_istemciler.rs` | 10 kötü istemci testi; her birinin sonunda yeni bir istemci pencere açıp kapatabilmelidir |
| `scripts/dene-uygulamalar.sh` | Gerçek uygulamalar `test-env.sh` içinde, 1920x1200, ölçek 1.5; HOME da geçicidir |

**pencereler:** tek pencere ve kenarlık pikselleri, 2-4 pencerede döşeme ve kapanınca yeniden yerleşme, odak (fare, tıklama, IPC), tuşların
yalnızca odaktakine gitmesi, kısayolun sızmaması, workspace, yer ayıran çubuk, klavyeyi alan katman (jestart durumu), popup yeri/dönmesi/kapanması,
tam ekran, `killactive`, ayar yenileme ve bozuk ayar, PNG, `--exit-after`, Ctrl+Alt+Backspace, oturum kilidi (kilit programı ölse de kilitli),
sığmayan kenarlık, 101 özel alan, gizlenen boşta kalma engeli.

**kotu_istemciler:** bozuk iletiler, rastgele veri, olmayan/yanlış türde nesne, geçersiz ya da yok edilmiş tampon, kısaltılmış shm havuzu, hiç okumayan
istemci, her aşamada kopma, yanıtsız istemci, 20.000 yüzey + 100 pencere, kesirli viewport kaynağı, protokol hatası ve başkasının kilidini açma denemesi.

## Sonuçlar (23 Aralık 2026)

- `cargo test -p jelwindo`: tümü geçti; `pencereler` ve `kotu_istemciler` arka arkaya 5 kez ve GPU çizimiyle de geçti.
- İlk çalıştırmada düşen tek test (`tiles_without_overlap_and_reflows`) test istemcisinin hatasıydı: yok edilmiş `xdg_surface`'i onaylıyordu.
- `dene-uygulamalar.sh -r gpu`: ghostty, nemo, jestart, ags-rs, hyprpaper, zen açıldı; grim çalıştı; wl-copy/wl-paste 400 KB'yi birebir aktardı.

## Bilinmesi gerekenler

- **hyprpaper `--renderer cpu` ile açılmaz** ("Missing protocols"). GPU yolunda çalışır.
- Headless'ta sunucu kendiliğinden CPU'yu seçer; GPU için `-r gpu` gerekir.
- jestart, boş shader önbelleğiyle ilk aramada GPU yolunda 2-3 sn durur (istemci tarafında derleme). Sonraki açılışlarda görülmedi.
- zen'in ilk açılış penceresi kendini 1201x721'e kilitler ve karoyu doldurmaz; betik bu ekranı atlar.
- `hyprctl`, içinde "hyprpaper" geçen her isteği hyprpaper'a yönlendirir; ekran görüntüsü yolu bu adı içermemelidir.
- Yalıtılmış ortamda ses, ağ yöneticisi, bluetooth ve takvim yoktur; ags-rs'in bu parçaları denenmiş sayılmaz.

## Kapsam dışı

DnD, birincil seçim, pointer constraints, idle, foreign-toplevel, çoklu ekran, fareyle taşıma/boyutlandırma, üç parmak kaydırma, `code:N` ve tekerlek
kısayolları, pencere kuralları, kesirli ölçekte piksel denetimi, doğrudan tarama ve kare zamanlaması için test yazılmadı.

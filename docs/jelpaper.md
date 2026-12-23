# jelpaper

hyprpaper'ın yerine geçen duvar kağıdı sunucusu: resim **ve döngüde video** gösterir. Kod: `crates/jelpaper`. crates.io bağımlılığı yok;
görüntüyü sistemdeki `libmpv.so.2` çözer (`dlopen`). libmpv yoksa ne kurulacağını söyleyip çıkar.

## Kullanım

```
jelpaper                                      sunucuyu başlatır (oturum başına bir tane)
jelpaper set YOL [--output AD] [--fit KİP]    resim ya da video; KİP: cover contain fill tile
jelpaper pause | resume                       videoları durdurur / sürdürür
jelpaper status                               ekranlar, çizim yolu, kullanılan çözücü
jelpaper current [--output AD]                görünen dosyanın yolu
jelpaper frame ÇIKTI.png [--output AD]        ekrandaki kare
jelpaper frame ÇIKTI.png --file YOL [--width N]   dosyadan durağan kare (sunucu gerekmez)
jelpaper stop
```

`set`, görüntü ekrana konunca döner; dosya açılamazsa hata verir ve eski duvar kağıdı kalır.

Derleme: `cargo build --release -p jelpaper`. Açılışta başlatmak için jelwindo'da `[startup] commands` listesindeki `"hyprpaper"` yerine `"jelpaper"` yazılır; Hyprland'de `hyprland.lua` içindeki `hl.exec_cmd("hyprpaper")` satırı değişir.
hyprpaper ile aynı anda çalıştırılmamalı: ikisi de arka plan katmanına çizer.

## Ayar: `~/.config/jelpaper/config.toml`

Kaydedince uygulanır; bozuk dosyada eski ayar sürer. Örnek: `crates/jelpaper/config.example.toml`.

| Anahtar | Varsayılan | Anlam |
|---|---|---|
| `pause_on_battery` | `true` | pildeyken video durur, son kare kalır (10 sn'de bir bakılır, yalnızca video varken) |
| `max_fps` | `0` | video üst sınırı; 0 = yok. Çizimi azaltır, çözmeyi azaltmaz |
| `renderer` | `"auto"` | `auto`, `gpu`, `cpu` |
| `hwdec` | `"vaapi"` | mpv'nin `hwdec` değeri; `"no"` = hep işlemci |
| `background` | `"#000000"` | `contain` kenarları, saydam resimlerin zemini |
| `hyprpaper_compat` | `true` | `hyprctl hyprpaper` ve `pgrep -x hyprpaper` uyumu (açılışta okunur) |
| `[[wallpaper]]` | – | `output` (`"*"` = hepsi), `path`, `fit` |

Açılışta `config.toml`, son `set` seçimi (`~/.local/state/jelpaper/son.toml`) ve `~/.config/hypr/hyprpaper.conf` (yalnızca okunur) içinden
**en son değişmiş olanı** geçerlidir. `hyprpaper.conf` değişince de, `config.toml`'da duvar kağıdı yoksa, anında uygulanır.

## Nasıl çalışır

- Her ekrana `jelpaper` ad alanlı bir layer-shell arka plan yüzeyi; tampon tam fiziksel boyutta (viewporter + fractional-scale).
- **GPU yolu:** mpv'nin OpenGL çizicisi `jw-gpu` hedefine çizer, dmabuf olarak gösterilir. **CPU yolu:** mpv'nin yazılım çizicisi `wl_shm`'e
  çizer; compositor dmabuf sunmuyorsa (`jelwindo --renderer cpu`) kendiliğinden seçilir. `tile` her zaman CPU ile çizilir.
- **Resim:** bir kez çizilir, mpv kapatılır; sonra hiçbir iş yapılmaz.
- **Video:** ses izi açılmaz. Compositor 300 ms kare istemezse (örneğin tam ekran pencere kapatınca) mpv duraklar, istek gelince sürer.
  Aynı dosyayı aynı kiple gösteren ekranlar tek çözücü paylaşır.
- **Geçiş:** yeni dosyanın ilk karesi hazır olana dek eskisi ekranda kalır.
- `hyprctl hyprpaper` için hyprwire telinin ve `hyprpaper_core` v2'nin sunucu ucu yazıldı (`hyprwire.rs`).

## Kararlar

- **`hwdec` varsayılanı `auto-safe` değil `vaapi`.** Bu makinede `auto-safe` denendi: `nvdec-copy` seçti, yani harici NVIDIA kartını duvar kağıdı için
  uyandırdı. `vaapi` yalnızca Intel'i dener, olmazsa işlemciye düşer.
- **EGL'de yalnızca Mesa yüklenir** (compositor'ın kartı NVIDIA değilse). Yoksa libglvnd NVIDIA sürücüsünü de açıyor; düzeltmeden sonra süreçte
  `/dev/nvidia*` tanıtıcısı kalmadı (7 → 0).
- **Geciken kare atlanmaz** (`framedrop=no`): duvar kağıdı bir saate bağlı değil.
- **Uyum açıkken sürecin adı `hyprpaper` olur** ki `pgrep -x hyprpaper` ile bakan betikler ikincisini başlatmasın. Yan etkisi:
  `pkill -x hyprpaper` jelpaper'ı da kapatır, `pgrep -x jelpaper` onu bulmaz (`jelpaper status` kullanın).
- `jw-gpu`'ya iki işlev eklendi: `with_context`, `draw_external` (yabancı GL kodu çizsin, sonra durum geri kurulsun).

## Var olan betikler

| Ne | Durum |
|---|---|
| `~/wallpapers/wallpaperscript.sh` | değişmeden çalışıyor (yalıtılmış ortamda kopyasıyla denendi) |
| `theme-generator.py` | değişmeden çalışıyor; videoda `hyprpaper.conf`'taki kareyi okur (tema yazar) |
| `hyprctl hyprpaper wallpaper / listactive` | değişmeden çalışıyor |
| ags-rs `random_wallpaper()` (`src/services/system.rs`) | **değişmeli:** `pkill -x hyprpaper; hyprpaper &` jelpaper'ı kapatıp hyprpaper'ı açar |

ags-rs için öneri (uygulanmadı): `&& pkill -x hyprpaper; hyprpaper &` yerine

```sh
&& { jelpaper set "$PIC" || { pkill -x hyprpaper; hyprpaper & }; }
```

Rastgele seçime video katmak istenirse `find` süzgecine `-o -iname "*.mp4" -o -iname "*.webm"` eklenir; o durumda video yolu `hyprpaper.conf`'a
yazılmamalıdır (AGS onu açamaz).

## tema

`~/Projeler/tema` (yalnızca ekleme): jelpaper kuruluysa duvar kağıdı sayfası `mp4 webm mkv mov m4v gif` dosyalarını da listeler; küçük resim, önizleme,
açılış görüntüsü ve palet `~/.cache/tema/kare` altındaki durağan kareden gelir. jelpaper çalışıyorsa seçim `jelpaper set` ile yapılır; çalışmıyorken
video seçilirse hyprpaper kapatılıp jelpaper başlatılır. `hyprpaper.conf`'a video yerine karesi yazılır. jelpaper yoksa davranış eskisi gibidir.

## Ölçümler

i7/Intel RPL-P, 1920x1200, headless jelwindo, H.264, 10 sn ortalama; yüzde tek çekirdeğindir. Çözücü her satırda **işlemci**: Intel VA-API sürücüsü
kurulu değil (`va_openDriver() returns -1`). `intel-media-driver` ile `hwdec` devreye girmeli; denenmedi.

| Kaynak | GPU yolu | CPU yolu | Kare/s |
|---|---|---|---|
| 1080p30 | %12 | %47 | 30 |
| 4K30 | %35 | %95 | 29–30 |
| resim | %0 (3 sn'de 0 uyanma) | %0 | – |
| örtülü ya da duraklatılmış video | %0 | %0 | – |

`jelwindo`'nun kendisi 1080p30'da ek olarak yaklaşık %4–6 harcar. Bellek (RSS, GPU yolu): resimde ~110–135 MB (çoğu sürücü kitaplığı), 4K videoda ~320 MB.

## Denenenler

Hepsi `scripts/test-env.sh` içinde, headless jelwindo ile; aksi yazmıyorsa hem `--renderer gpu` hem `cpu`.

| Deneme | Sonuç |
|---|---|
| `cargo test -p jelpaper -p jw-gpu` | 11 + 20 geçti (biri yok sayıldı) |
| dört sığdırma kipi | ekran görüntüsünde renk ve yer doğru |
| 5504x3072 PNG | 0,27–0,36 sn; Lanczos başvurusundan ortalama fark ~1/255 |
| video ilerlemesi | 0,7 sn arayla iki görüntü farklı |
| 6 geçiş sırasında 30/43 ardışık görüntü | siyah kare yok |
| tam ekran pencere | kare sayacı durdu, 0 tik; kapanınca sürdü |
| bozuk PNG, metin.mp4, yarım mp4, olmayan dosya | hata, eski duvar kağıdı kaldı |
| gif, tek kareli gif, webm, mkv, mov | çalışıyor; tek kareli gif durağan sayılıyor |
| iki ekran, ayrı dosyalar, boyut değişimi, ekran çıkarıp takma | doğru (sunucunun iki çıkışlı, yamalı bir kopyasıyla) |
| canlı ayar, `kill -9` sonrası açılış, SIGTERM, compositor'ın ölmesi | doğru, çıkış kodu 0 |
| tema: `set_wallpaper` resim ve video, palet, sayfa görüntüsü | doğru (yalnızca GPU yolu); Uygula düğmesine basılmadı |

## Eksikler

- Gerçek ekranda (DRM) ve Hyprland'de denenmedi. Hyprland örtülü katmana kare göndermeyi sürdürürse video orada tam ekranda duraklamaz.
- Pilde duraklama yalnızca birim testiyle sınandı; makine deneme sırasında prizdeydi.
- GPU sıfırlanınca yeniden açma yolu yazıldı, denenmedi.
- CPU yolunda saydam resimlerin zemini `background` değil siyahtır.
- CPU yolunda 4K video neredeyse bir çekirdeği doldurur; 1080p kopya önerilir.
- Geçiş canlandırması yok.

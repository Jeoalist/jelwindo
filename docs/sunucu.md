# Sunucu (`crates/jelwindo`)

Bütün crate'leri birleştiren compositor. Ayrıntılar: pano ve sürükle-bırak `sunucu-pano.md`, IPC bağlantısı ve ekran
görüntüsü `sunucu-ipc-ekran.md`, testler `testler.md`.

> Gerçek ekranda iki kez çalıştırıldı (aşağıda "Donanım denemesi"). Öteki sonuçların hepsi headless ya da özel bir
> weston içindedir.

## Modüller

| Dosya | İş |
|---|---|
| `main.rs` | komut satırı, panik kancası, arka uç seçimi, GPU açma |
| `state.rs` | `Server`, epoll döngüsü, `settle()`, zamanlayıcılar, ortam aktarımı |
| `client.rs` | istemciler, nesne tablosu, global'ler, istek dağıtımı, hata ve kopma |
| `compositor.rs`, `buffer.rs` | yüzey durumu, subsurface; shm, dmabuf, tek piksel tampon, bırakma zamanı |
| `xdg.rs`, `layer.rs`, `lock.rs`, `foreign.rs` | pencere/popup, katmanlar, oturum kilidi, pencere listesi |
| `wm.rs` | döşeme, çalışma alanları, odak geçmişi, kurallar, fareyle taşıma |
| `output.rs` | çıktılar, ölçek, takma/çıkarma |
| `seat.rs`, `input.rs` | odak, imleç kısıtları, boşta kalma; tuşlar, kısayollar, fare, kaydırma |
| `scene.rs`, `render.rs`, `cursor.rs` | çizim listesi, GPU/CPU çizimi ve kare zamanlaması, imleç |
| `data.rs`, `screencopy.rs`, `ipcglue.rs` | pano/DnD, ekran görüntüsü, `jw_ipc::Host` |
| `xwayland.rs` | X11 ekran numarası, kilit ve soketler; `xwayland-satellite`'i başlatma ve izleme |
| `log.rs` | stderr + `$XDG_STATE_HOME/jelwindo/jelwindo.log` (önceki: `.log.old`) |

## Nasıl çalışır

- İstekler yalnızca durumu değiştirip "kirli" işareti koyar. Döngü sonunda `settle()` sırayla: yerleşim → klavye odağı →
  imleç altı → çizim → ekran kopyaları → IPC → soketleri boşalt → zamanlayıcı. İş yoksa uyanma da yoktur.
- `scene.rs` tek bir liste üretir; çizim de fare isabeti de ondan gelir, görünen ile tıklanan ayrışmaz. Hasar, önceki
  listeyle fark alınarak bulunur. Kilitliyken listede yalnızca siyah zemin, kilit yüzeyleri ve imleç vardır.
- Çizim sırası: doğrudan tarama → GPU → CPU. GPU hedefi önce `import_fb` ile denenir, olmazsa LINEAR, o da olmazsa CPU.
  GPU kaybında en çok 3 kez yeniden açılır, sonra CPU'ya geçilir.
- Tampon, onu kullanan kare `Presented` olunca bırakılır; kare geri çağrıları da o anda, yalnızca görünen yüzeylere gider.
- 1 sn içinde `Presented` gelmezse bekçi günlüğe yazıp tümünü yeniden çizer; tekrarlarsa GPU bırakılır.
- Döşeme değişince eski kare, istemciler yeni boyutu verene ya da 150 ms dolana kadar tutulur.
- Ölçek 1.5'te kenarlar tek işlevle (`wm::px`) yuvarlanır; istemci tam boyutu verdiyse ölçekleme yapılmaz.

## Her zaman çalışan tuşlar

| Tuş | Etki |
|---|---|
| Ctrl+Alt+F1..F12 | VT geçişi; kilitliyken, bozuk ayarda, kısayol durdurucu varken de |
| Ctrl+Alt+Backspace | acil çıkış; **kilitliyken çalışmaz**, yoksa oturum parolasız kalırdı |
| SUPER+SHIFT+Esc | kısayol durdurucuyu (ör. tema'nın tuş yakalaması) kapatır |

## Protokoller

| Arayüz | Sürüm | Durum |
|---|---|---|
| `wl_compositor`, `wl_subcompositor`, `wl_shm` | 6, 1, 2 | tamam |
| `zwp_linux_dmabuf_v1` | 5 (aygıt bilinmiyorsa 3) | yalnızca GPU çiziminde duyurulur |
| `wl_seat`, `wl_output`, `zxdg_output_manager_v1` | 9, 4, 3 | dokunmatik ekran yok |
| `wl_data_device_manager`, birincil seçim, ext/wlr veri denetimi | 3, 1, 1, 2 | tamam |
| `xdg_wm_base`, `zxdg_decoration_manager_v1` | 6, 1 | sunucu tarafı süsleme: yalnızca kenarlık |
| `org_kde_kwin_server_decoration_manager` | 1 | GTK (ghostty, nemo) bunu kullanır; kip oluştururken "sunucu" bildirilir, `request_mode` yanıtsız kalır |
| `wp_viewporter`, `wp_fractional_scale_manager_v1`, tek piksel tampon | 1 | tamam |
| `wp_presentation`, `wp_cursor_shape_manager_v1` | 2, 2 | tamam |
| `zwlr_layer_shell_v1` | 5 | tamam |
| `zwlr_screencopy_manager_v1` | 3 | yalnızca shm |
| `ext_session_lock_manager_v1` | 1 | kilit programı ölse de kilitli kalır |
| `xdg_activation_v1`, `zwp_idle_inhibit_manager_v1`, `ext_idle_notifier_v1` | 1, 1, 2 | etkinleştirmenin otomatik testi yok |
| imleç kısıtları, göreli imleç, imleç hareketleri | 1, 1, 3 | otomatik testi yok |
| `zwlr_foreign_toplevel_manager_v1`, `zwp_keyboard_shortcuts_inhibit_manager_v1`, `wl_fixes` | 3, 1, 1 | otomatik testi yok |

Yok: `xdg_toplevel_icon`, ekran paylaşımı. X11 ayrı programladır: aşağıda.

## X11 programları

X sunucusu jelwindo'da değildir. `xwayland-satellite` (ayrı program) Xwayland'i çalıştırır ve X11 pencerelerini olağan Wayland pencereleri
olarak açar; döşeme, kurallar ve pano ek kod olmadan çalışır.

1. Açılışta program aranır, `--test-listenfd-support` ile sorulur, ilk boş numara (`:0`, `:1`...) ayrılır. Önce soyut soket bağlanır:
   çekirdek onu tek sahibe verdiğinden çalışan bir sunucunun kilidine hiç dokunulmaz. Sonra `/tmp/.X{N}-lock` (sahibi ölmüşse devralınır) ve
   `/tmp/.X11-unix/X{N}`. O dizin başkasınınsa ya da yapışkan biti yoksa X11 kapalı kalır.
2. `DISPLAY` çocuklara ve systemd/D-Bus ortamına verilir (`jelwindo-session` onu `hypr/IMZA/x11-display`'den okur).
3. İlk X11 bağlantısında satellite iki soketi devralarak başlar; bağlantıyı jelwindo kabul etmez. Son X11 programı kapansa da çalışır kalır.
4. Çıkarsa bekleyen bağlantılar kapatılır ve yeniden dinlenir. 10 sn'den kısa yaşadıysa ara 1 sn'den 10 sn'ye doğru uzar.
5. Çıkışta kilit ve soket silinir, satellite SIGTERM alır. jelwindo öldürülürse (`kill -9`) kalan kilit bir sonraki açılışta devralınır.

satellite'in kendi iletileri günlük dosyamızda değil, `journalctl _COMM=xwayland-satell` çıktısındadır. jelwindo kapanırken yazdığı "Failed flushing"
paniği olağandır: bağlantısı kopmuştur.

**Kesirli ölçek:** X11 penceresi fiziksel pikselde çizer, bulanık olmaz. satellite boyları aşağı keser; 1.5 ölçekte tek sayılı boyda pencere
1 piksel eksik çizilip gerilirdi. Bu yüzden döşenen X11 penceresine yalnızca tam piksele denk gelen boy verilir (`fit_x11`), menü ise kendi
boyunda çizilir. Yazı boyu `Xft.dpi` ile bildirilir: ilk pencere açılana dek 192 (tam sayılı ölçek 2), sonra 144 (1.5).

**Maliyet** (ölçüm, 1920x1200 headless): ilk X11 programına kadar yalnızca iki soket; sonra satellite 7 MB + Xwayland 103 MB RSS (PSS 4 + 46). Tek X11
penceresi boştayken 5 sn'de 0 CPU tick, 0 uyanma.

**Bilinen eksikler (satellite'ten):**

- Kesirli ölçekte bazı GTK3 menüleri 1-2 piksel küçük açılır; GTK bunu yer darlığı sayıp menüyü kaydırma oklarıyla gösterir, son öğe için
  kaydırmak gerekir. Ölçek 1'de olmaz.
- Yüzen X11 penceresinin kendi seçtiği boy mantıksala bölünmüyorsa görüntü 1 piksel gerilir.
- X11 penceresi kendi konumunu (0, 0) sanır; menüler pencereye göre doğru açılır ama ekran konumuna göre pencere taşıyan programlar çalışmaz.

## Tasarım kararları

- Kimlikler yeniden kullanılmaz; ölmüş nesneye bakan kod yalnızca `None` görür.
- `auto`, `WAYLAND_DISPLAY` ya da `WAYLAND_SOCKET` varken asla DRM açmaz.
- systemd/D-Bus ortamına yalnızca DRM'de dokunulur. `jelwindo-session` ile açıldıysa (`JELWINDO_SESSION=1`) aktarma ve temizlik
  betiğin işidir. Doğrudan açıldıysa, başka grafik oturum varsa ya da yöneticide `WAYLAND_DISPLAY`/`DISPLAY` duruyorsa aktarılmaz.
- Döşemeye sığmayan kenarlık o pencerede incelir; içerik en az bir mantıksal piksel kalır.
- `zxdg_toplevel_decoration_v1` her `set_mode`'a configure ile yanıt verir: protokol böyle ister, döngüyü önlemek istemcinin işidir.
- Yalnızca `RESIZE` isteyen popup tümüyle dışarıdaysa yerinde kalır: küçültmek boyutu sıfırlardı, kaydırmayı istemci istemedi.
- Boşta kalma engeli, yüzeyi görünmez olduğu an kalkar ve süre o andan sayılır.
- "Görünür" iki ayrı sorudur: `win_shown` (alanı açık, tam ekranın arkasında değil) odak seçiminde, `win_visible` (üstelik bir parçası ekranda)
  çizim, girdi, boşta kalma ve IPC'de kullanılır. Yalnızca kaydırmalı düzende ayrışırlar (`docs/layout.md`).
- Rakam dizisi (`workspace_then_window`) kısayol durdurucudan önce gelir: dizi sürerken seçilen uzak masaüstü penceresi rakam almaz.
- Bozuk ayar açılışı engellemez, yerleşik ayar kullanılır. Yenilemede başlangıç komutları yeniden çalışmaz.
- `RLIMIT_NOFILE` yalnızca sunucuda yükseltilir, çocuklarda geri alınır.

## Günlükte ne var (info düzeyi)

- Açılışta: KMS yolu (atomic/legacy), donanım imleci boyutu, bulunan her giriş aygıtı ve türü, imlecin donanım mı yazılım mı olduğu.
- `VT n'e geçiliyor`, `oturum duraklatıldı`, `oturum sürüyor`; dönüşte geri gelen aygıtlar yeniden listelenir.
- Geç kareler, en çok dakikada bir satır; çıkışta her çıktı için toplam. Ayrıntı: "Geç kareler".
  Ekrana hiç çıkmayan kare ayrıca bekçi uyarısı verir.
- Arka ucun hata iletileri (`jw-backend: ...`) yalnızca stderr'e gider; `ilk-deneme.sh` ve `jelwindo-session` onu da kaydeder.

## Geç kareler

```
eDP-2: 6000 karenin 40 tanesi geç (0 kaçan, 0 hazırken kaçan; 0 dinlenmeden sonra, en çok 0.0 ms önce hazır), en uzunu 10.7 ms; ort. ms
bekleme/çizim/istemci GPU/GPU/ekran: geç 0.1/0.2/1.5/1.8/7.1, tümü ...; en uzun çizim 0.5 (işlemcide 0.4: hazırlık 0.0, yükleme 0.3 / 1.2 MB), gönderim 0.2 ms
```
(Sayılar örnektir.)

- **geç**: vblank'ten en az yarım dönem önce başlamış ama yetişmemiş. İstemci dönemin ortasında commit ettiğinde olağandır.
- **kaçan**: neredeyse tam bir dönemi varken yetişmemiş. Gerçek takılma budur.
- **hazırken kaçan**: GPU, vblank'ten 1 ms'den fazla önce bitirmiş, kare yine de çıkmamış. "dinlenmeden sonra": bunlardan,
  önceki kareden en az 100 ms sonra gelenler. "en çok … önce hazır": en büyük pay. Tek başına kusur kanıtı değildir (aşağıda).
- Süreler: commit → çizim başı / bizim CPU / istemcinin kendi GPU işi / bizim GPU / hazır → ekran. GPU anları çekirdeğin
  sync_file kayıtlarından, kare çıktıktan sonra okunur; beklenmez ve uyandırmaz. "gönderim" büyükse flip çağrısı bekletiyordur.
  "işlemcide", en uzun çizimin gerçekten hesapla geçen kısmıdır; çizim uzun ama bu kısaysa süre sırada beklemeye ya da sürücüye gitmiştir.
  "hazırlık" çitler, doğrudan tarama denemesi ve hedeflerdir; "yükleme" shm dokularıdır (yüklenen miktarla); gerisi çizim komutlarıdır.
- Doğrudan taramada "hazır", istemcinin kendi GPU işinin bitişidir. 27 Aralık 2026'ya dek bu sayılmıyordu: o dakikaların
  `hazırken kaçan` sayıları yanlıştır.

**İnceleme (23 Aralık 2026).** Canlı oturum 10 sn'de 30-80 geç kare, en uzunu çoğunlukla 10.6-10.8 ms gösteriyordu.

- Eski satır yalnızca sayı veriyordu ve sınırı 1,5 dönem, yani 10.42 ms'ydi. 10.7 ms = bir dönem (6.94) + 3.8 ms: vblank'e
  3.8 ms'den az kala başlayan kare yetişmiyor. Panelin vblank'i EDID'ye göre 0.53 ms; geriye yaklaşık 3.2 ms iş kalıyor.
- Aynı Intel GPU'da, 144 Hz'lik özel weston içinde, ghostty + duvar kâğıdı ile ölçüldü: seyrek güncellenen TUI'de ortalama
  istemci GPU 1.2 + bizim GPU 2.1 = 3.3 ms, CPU 0.1 ms. Örnek tek tek geç karelerde istemci 3.6-5.8, bizim GPU 3.1-5.5 ms. Hızlı güncellemede bizim
  payımız 1.3 ms'ye iniyor (GPU saatinin yükselmesiyle uyumlu, saat ayrıca ölçülmedi).
- Sonuç: satırların çoğu, dönemin ortasında gelen commit'in GPU işi bitmeden vblank'in geçmesidir; kare bir sonraki yenilemede
  çıkar. Bu açıklama donanımda yeni günlük satırıyla doğrulanmadı. İmleç ioctl'i, EBUSY ve pencere açılırken
  görülen 14-27 ms'lik kareler için de kanıt yok; yeni satır bunları ayırır.
- KDE süsleme döngüsü: sunucu her `request_mode`'a `mode` ile, zen de her `mode`'a `request_mode` ile yanıt veriyordu. zen
  açıkken jelwindo sürekli bir çekirdeğin yaklaşık %25'ini harcıyordu. Artık `request_mode` yanıtsız kalır (denemede %24-25 → %0).
  Canlı günlükte geç kare medyanı zen açıkken 54, kapalıyken 17; ama denemede döngü geç kare sayısını değiştirmedi (iki sürümde de
  1-2) ve en uzun süre iki durumda da 10.8 ms. Yani ana neden değil, payı belirsiz.

**`hazırken kaçan` incelemesi (23 Aralık 2026, canlı günlük, 19:57 oturumu).** Dakikada 58-386 kare; `kaçan` ise 0-1.

- Geç kareler ortalama 7.9-8.2 ms önce, yani kaçırdıkları vblank'ten 1.0-1.3 ms önce hazır. Bunun 0.53 ms'si vblank'in kendisi
  (damga vblank sonudur, kilitlenme başındadır). 1 ms'lik sınır bu yüzden dar: sayının çoğu sınırın hemen ötesinde.
- Boştaki dakikalar farklı: 60.01 sn'de 100 kare (600 ms arayla), 100'ü de geç; başlangıçtan ekrana ortalama 10.6, en çok 10.8 ms.
  600 ms, 144.002 Hz'de 86.4 dönemdir; serbest işleyen bir vblank'e göre faz her karede kayar ve hepsi geç kalamazdı. Demek ki ekran
  saati dinlenmeden sonra kareye göre yeniden başlıyor. Panelin kendini yenilemesi (PSR) ya da benzer bir güç tasarrufu buna uyar,
  ama **doğrulanmadı**: i915'in PSR durumu root ister.
- Sonuç: sunucuda gösterilebilen bir hata yok, davranış değiştirilmedi. Gönderim (en çok 1.4-2.5 ms) GPU işiyle aynı anda sürer.
  Bedeli, dinlenmeden sonraki ilk karede en çok bir dönem gecikmedir. Yeni satırdaki iki sayı iki durumu ayırır. Doğrulamak için
  `/sys/kernel/debug/dri/*/i915_edp_psr_status` (root) okunabilir ya da `i915.enable_psr=0` ile bir oturum karşılaştırılabilir.

**Pencere açılırken uzun kareler (24 Aralık 2026, canlı günlük, 11:01 oturumu).** 20 dakikada dakikada 0-5 `kaçan`.

- Açılışta tek bir 342 ms'lik kare var; 339 ms'si `gönderim`, yani ilk mod ayarı. Yinelenmez.
- Sonra en uzun kareler 18.4 ve 20.2 ms; aynı dakikalarda en uzun çizim 10.4 ve 9.6 ms (öteki dakikalarda 0.3-4). İkisi de Rider'ın
  açıldığı dakikalar. Art arda açılan ghostty pencereleri tek başına çizimi uzatmıyor.
- shm dokusu yüklemek nedeni açıklamıyor: aynı Intel GPU'da 2560x1520'lik yeni tampon ve yeni doku ortanca 1.4, en çok 3.7 ms (hazır dokuda
  tek bir 6.9 ms).
- Derleme ve test yükü altında canlı sunucunun işlemci sırası beklediği anlar `schedstat` ile ölçüldü: 115 sn'de toplam 84 ms, tek seferde
  57, 9 ve 9 ms. Rider açılırken de makine doludur; bu en olası açıklama, ama o iki kare için **kanıtlanmadı**.
- Çizim değiştirilmedi. Satıra "işlemcide" eklendi; bir sonraki böyle dakika ikisini ayırır. Sıra beklemek çıkarsa çare sunucunun
  önceliğini yükseltmektir (kullanıcı sınırları izin vermiyor: `RLIMIT_RTPRIO` ve `RLIMIT_NICE` 0; rtkit ya da servis ayarı gerekir).

**Uzun çizimler (27 Aralık 2026, canlı günlük, 01:58 oturumu ve öncesi).**

- Yukarıdaki "sıra bekliyor" açıklaması **çoğu kare için yanlış**: en uzun 10 çizimin 9'unda sürenin tamamı işlemcide (8.5-12.6 ms). Tersi
  yalnızca bir kez görüldü (15.1 ms'nin 0.2'si işlemcide).
- Aynı Intel GPU'da 1920x1200 ile ölçüldü: çizim komutları 0.03-0.25 ms (tüm gölgelendiriciler, dinlenmeden sonra da), tam ekran shm yüklemesi
  0.7-4.3 ms. Yani gölgelendirici derlemesi neden değil; tek bir yükleme de 8 ms'yi açıklamıyor. Kalan adaylar birkaç yüklemenin aynı kareye
  denk gelmesi ve doğrudan tarama denemesi. **Neden henüz bulunmadı**; satırdaki yeni paylar bunu ayırır.
- Dakikada 100'den çok `kaçan` olan beş dakikanın hepsinde doğrudan tarama ağırlıktaydı (bizim GPU ~0). İstemcinin GPU işi sayılmadığı için
  suçlu ayırt edilemiyordu.

## Donanım denemesi (23 Aralık 2026, 15:41, `yedek/deneme-154143.log`)

`scripts/ilk-deneme.sh`, 120 sn, logind + DRM. Kullanıcı düzgün çalıştığını bildirdi. Günlüğe göre:

- eDP-2 1920x1200@144 Hz, ölçek 1.5; Intel (RPL-P) GPU ile çizim. Bekçi, GPU ya da başka bir jelwindo uyarısı yok.
- Kısayollar çalıştı: ghostty (8 kez), jestart, zen, firefox ve tema açıldı, ghostty ve zen pencereleri kapandı.
  hyprpaper ve ags-rs başladı.
- `--exit-after` süresinde ve düzenli kapandı. Sondaki "Lost connection" iletileri bu kapanıştandır.
- GTK iki kez "Duplicate call to gdk_frame_timings_presented" uyarısı verdi (7 ve 14 ms, yani 1 ve 2 kare fark).
  Nedeni araştırılmadı, görünür etkisi bildirilmedi.
- **Günlükten anlaşılmayanlar:** giriş aygıtları, touchpad, donanım imleci, atomic/legacy ve geç kareler o sürümde
  yazılmıyordu. VT geçişi satırı yok.
- Sorun: ghostty kendi başlık çubuğunu çiziyordu. KDE süsleme protokolüyle giderildi (headless'ta görüldü, donanımda değil).

İkinci deneme (15:50, `yedek/deneme-155031.log`) **hâlâ eski sürümleydi** (KDE süslemesi ve yeni günlük satırları yok): art arda
en çok 11 ghostty açılıp kapatıldı, uyarı yok. Ctrl+Alt+F2 ile VT 2'ye geçildi; jelwindo arka plandayken süresi dolunca düzenli
kapandı. jelwindo'ya geri dönüş denenmedi.

## Bilinen eksikler

- Yazılım imleci çizilirken `overlay_cursor=0` ile `copy_with_damage` imleç hasarında da uyanır: fazladan kopya, görüntü doğrudur.
  Donanım imlecinde olmaz. Ayırmak her çizim yolunda ikinci bir hasar bölgesi isterdi.
- **`--renderer cpu` ile hyprpaper açılmaz** ("Missing protocols"). GPU ile aradaki tek global farkı dmabuf'tur; neden büyük
  olasılıkla odur. GPU kaybedilip CPU'ya düşülürse de duvar kâğıdı gidebilir. `jelpaper` iki yolda da çalışır.
- dmabuf ile verilen imleç görüntüsü yerine ok gösterilir.
- Ekran kapalıyken ya da başka VT'deyken kilitlenen oturuma dönüşte arka uç son (kilitsiz) kareyi yeniden yakıyordu; artık ilk kilitli
  kareyi bekler (`forget_frames`). Donanımda denenmedi.
- zen'in ilk açılış (karşılama) penceresi boyutunu kendisi sabitler, karoda kırpılır. Normal penceresi doğru yerleşir.

## Çalıştırılan denetimler (23 Aralık 2026)

| Ne | Sonuç |
|---|---|
| `cargo test --workspace` | tümü geçti |
| `scripts/dene-uygulamalar.sh -r gpu` | ghostty, nemo, jestart, ags-rs, hyprpaper, zen açıldı; grim ve pano doğru; görüntülere bakıldı |
| `scripts/dene-uygulamalar.sh -r cpu` | hyprpaper dışında aynı |
| nemo sağ tık menüsü, SUPER+fare ile boyutlandırma/taşıma, özel alan, üç parmak kaydırma, tam ekran | doğru (headless, IPC girdisiyle) |
| ghostty (`background-opacity = 0.2`) duvar kâğıdı üstünde | başlık çubuğu yok, arka plan saydam |
| nemo, zen, jestart, zenity, pavucontrol, tema | doğru; nemo ve pavucontrol başlıksız, tema kendi araç çubuğunu ve düğmelerini korur |
| hyprlock | kilitledi, tuşları aldı; `kill -9` sonrası siyah ve kilitli; ikinci hyprlock devraldı, `SIGUSR1` ile açıldı |
| Ctrl+Alt+F3/F4/F12: bozuk ayar, kilitli, kilit programı ölmüş | üçünde de geçiş istendi (headless; gerçek VT değil) |
| Ctrl+Alt+Backspace | kilitliyken etkisiz, açıkken temiz çıkış |
| `--exit-after`: istemcisiz ve kilitliyken | süresinde, kod 0 |
| Özel weston içinde `jelwindo` (seçeneksiz) | iç içe açıldı; GPU (NVIDIA) görüntüsü doğru |
| Aynı yerde `weston-simple-egl -f -o` | doğrudan taramaya geçti (günlükten; pikseline bakılmadı) |
| Üst compositor kapanınca | düzgün çıkış |
| Boşta, istemcisiz, 5 sn | 0 CPU tick, 0 uyanma |
| Boşta, çubuk + duvar kâğıdı + 3 pencere, 5 sn | yaklaşık 7 tick, 29 uyanma (ara sürümde ölçüldü) |

**Denenmeyen:** donanımda jelwindo'ya VT dönüşü, uyku/kapak, `jelwindo-session`'ın kendisi, çoklu ekran ve
takma/çıkarma, GPU kaybı, bekçinin tetiklenmesi, parola ile kilit açma.

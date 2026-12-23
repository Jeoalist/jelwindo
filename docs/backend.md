# jw-backend

Ekran, giriş ve oturum katmanı. Sunucu yalnızca `Backend` özelliğini görür; üç uygulaması vardır:

| | Ekran | Giriş | Ne için |
|---|---|---|---|
| `open_drm` | KMS (atomic, yoksa legacy) | evdev | gerçek oturum |
| `open_nested` | üst compositor'da pencere | wl_seat | geliştirme, GPU yolunun denenmesi |
| `open_headless` | bellek | enjekte edilir | otomatik testler |

> **UYARI: DRM/logind yolu donanımda HİÇ ÇALIŞTIRILMADI.** Geliştirme sırasında kullanıcının canlı Hyprland
> oturumu açıktı; `open_drm`, `TakeControl`, mod kurma, flip, donanım imleci, DPMS, VT geçişi ve gerçek evdev okuma
> denenmedi. Kod çekirdek başlıkları ve logind belgesiyle karşılaştırılarak gözden geçirildi. İlk deneme boş bir
> VT'den, başka bir makineden SSH erişimi hazırken yapılmalı.

## Dosyalar

`lib.rs` özellik ve türler · `drm.rs` DRM arka ucu, kart seçimi · `kms.rs` KMS · `logind.rs`, `dbus.rs` oturum ·
`input.rs` aygıt yaşam döngüsü · `evdev.rs` aygıt çözme · `touchpad.rs` saf durum makinesi · `accel.rs` hızlandırma ·
`uevent.rs` takma/çıkarma · `nested.rs`, `headless.rs` · `shadow.rs` gölge tampon · `edid.rs` · `ffi.rs` netlink.

## API notları (sunucu yazarı için)

- `fds()` her zaman **tek** fd döndürür (iç epoll). `FdsChanged` hiç üretilmez.
- Kare döngüsü: `begin_frame` → çiz → `end_frame`, ya da `present_fb`; ardından `Presented` beklenir. Beklerken, ekran
  kapalıyken veya oturum duraklatılmışken `begin_frame` `None`, `end_frame`/`present_fb` `WouldBlock` verir.
- `OutputsChanged`, `SessionResumed` ve `set_dpms(true)` sonrası tüm çıktılar yeniden çizilmelidir. DRM'de son içerik
  kendiliğinden geri gelir ve `Presented` üretilir. Beklenmedik `Presented` olayları zararsız sayılmalıdır.
- `age` geçmiş hasar listenizden büyükse tümünü çizin (GPU karelerinden sonra nested'de 16 gibi değerler görülür).
- `move_cursor` imlecin **sıcak noktasını** alır; arka uç hotspot'u düşer.
- `has_hw_cursor()` her `set_cursor`'dan sonra sorulmalı: görüntü sığmazsa `false` olur. Nested ve headless'ta hep `false`.
- `Scroll.dy > 0` = aşağı. Tekerlekte bir tık 15 px ve `v120 = 120`. `scroll_factor` yalnızca touchpad'e uygulanır.
- `PinchUpdate.scale` başlangıca göre mutlak, `rotation` son olaydan beri derecedir. Swipe/pinch 3-4, pinch 2 parmakla da.
- `preferred_modes`: `(ad | "*", w, h, mHz)`; `0` = o çözünürlükte en yüksek; 1000'den küçük değer Hz sayılır.
- VT tuşlarını (Ctrl+Alt+Fn) sunucu yakalayıp `switch_vt` çağırmalıdır; logind klavyeyi VT'den ayırır.
- `Lid` başlangıçta yalnızca kapak kapalıysa gelir. Tuş tekrarı üretilmez (sunucunun işi).
- `present_fb` için fb boyutu çıktıyla **aynı** olmalı. `destroy_fb` her an güvenlidir; ekrandaki fb'nin silinmesi ertelenir.
- Ortam: `JW_DRM_DEVICE=/dev/dri/cardN` kartı zorlar, `JW_NO_ATOMIC=1` legacy yolu dener.

Headless testleri: `open_headless_with_handle(&[(w,h)]) -> (Box<dyn Backend>, HeadlessHandle)`; kol `Clone + Send`:
`inject`, `set_outputs`, `last_frame`, `last_damage`, `frame_count`, `state`. Kareler 60 Hz ile onaylanır.

## Tasarım kararları

**Oturum.** `XDG_SESSION_ID` → `GetSessionByPID` → kullanıcının `Display` oturumu sırasıyla denenir; her aday bize ait
ve koltuklu (seat) olmalıdır. Sonuncu, uwsm gibi systemd kullanıcı hizmetleri içindir. Denetim `Drop`'ta bırakılır;
süreç ölürse D-Bus bağlantısı kapandığı için logind aynısını yapar ve VT'yi geri verir.

**CPU yolu.** Dumb tampon write-combined olabilir, okuması yavaştır. Sunucu önbellekli tek bir gölgeye çizer (`age` hep 1);
`end_frame` her dumb tamponun birikmiş hasarını kopyalar. Tamponlar ilk `begin_frame`'de ayrılır, GPU kipinde bellek harcanmaz.

**GPU yolu.** `import_fb`: PRIME → GEM tutamacı → `ADDFB2` (modifier'lı). Framebuffer belleğe kendi başvurusunu tuttuğu için
tutamaçlar hemen, her biri bir kez kapatılır; iki içe aktarma hiç aynı anda aynı tutamaca sahip olmaz, sayaç gerekmez.
Bu yalnızca GBM **başka bir dosya tanımı** kullanıyorsa güvenlidir (aksi halde Mesa'nın tutamacını kapatırdık); bu yüzden
`drm_fd()` ayrı açılmış render düğümünü verir. Render düğümü yoksa KMS fd'si verilir ve tutamaçlar kapatılmaz (küçük sızıntı).
Atomic'te `IN_FENCE_FD` ve `FB_DAMAGE_CLIPS` varsa kullanılır; yoksa çit en çok 1 sn beklenir. `test_fb` = `TEST_ONLY`;
legacy'de hep `false`. CPU↔GPU geçişinde sıradan flip reddedilirse mod kurarak yeniden denenir, gölge geçersiz sayılır.

**Mod kurma** ilk kareyle yapılır (siyah kare yok). Öncesinde önceki compositor'dan kalan düzlem/CRTC'ler kapatılır, gamma,
CTM, HDR ve VRR sıfırlanır.

**İmleç** atomic kipte de legacy ioctl ile sürülür: çekirdek bunu flip'ten bağımsız hızlı yoldan işler.

**Hotplug** udev'in netlink yayınından (grup 2) dinlenir: çekirdeğinki, udev aygıtı işlemeden gelir ve logind reddedebilir.

**Touchpad.** Birim mm, saat olaydan gelir. Tap (1/2/3), tap-sürükle, clickfinger, eksen kilitli kaydırma + stop, swipe,
pinch; kenarda başlayan, donanımın avuç dediği ve yazarken inen dokunuşlar yok sayılır; altta dinlenen başparmak sayılmaz.
Tap'ten sonra sol düğme 180 ms geç bırakılır (sürükleme için; libinput da böyle).

**Nested.** `Presented`, hem kare geri çağrısı gelince hem de eski tampon bırakılınca verilir; böylece "önceki fb serbest"
sözü tutulur. İçe aktarmada `create` kullanılır (`create_immed` hatası bağlantıyı öldürebilir) ve yanıt beklenir.

## Sözleşmeden sapmalar

Mevcut imzalar değişmedi. Anlam farkları ve eklemeler:

- `set_cursor` sözleşmedeki gibi değer döndürmez ("desteklenmiyorsa false" yorumuna karşın); sonuç `has_hw_cursor()`'dadır.
- `drm_fd()` "KMS düğümü" değil, aynı GPU'nun ayrı açılmış **render düğümüdür** (yukarıdaki gerekçe).
- Sözleşmede tanımsız olan `CursorImage { pixels, stride, w, h, hot_x, hot_y }` ve `ScrollSource` tanımlandı.
- `PinchBegin{time,fingers}`, `PinchUpdate{time,dx,dy,scale,rotation}`, `PinchEnd{time,cancelled}`.
- Ekler: `Backend::set_preferred_modes` (varsayılanı boş), `open_headless_with_handle`, `HeadlessHandle`, `Dmabuf` yeniden dışa açımı.
- `extern "C"` yalnızca jw-sys'te olmalıydı; jw-sys'te netlink olmadığı için `socket` ve `bind` `src/ffi.rs`'te bildirildi.

## Bilinen eksikler

- Donanımda denenmedi (en üstteki uyarı). Touchpad eşikleri ve hız eğrileri elle ayar isteyebilir.
- Tek kart: başka GPU'ya bağlı ekranlar (bu makinede NVIDIA'nın HDMI/DP çıkışları) kullanılmaz.
- Çıktı başına kapatma yok (`set_dpms` hepsine uygulanır); kapak kapanınca yalnızca paneli kapatmak için gerekir.
- Kaybolan flip olayı için zaman aşımı yok: sürücü olayı göndermezse o çıktı donar.
- VRR, HDR, 10 bit, döndürme, overlay düzlemi yok. Dokunmatik ekran, kalem ve oyun kolu yok sayılır.
- Avuç algılama temel düzeyde: bu touchpad basınç/temas boyutu bildirmiyor. Touchpad'in gerçek absinfo değerleri
  okunamadı (`/dev/input` izni yok); çözünürlük 0 ise 100x60 mm varsayılır.
- Titreme süzgeci (hysteresis) yok. Legacy yolda ve nested'de çit beklemesi olay döngüsünü kısa süre durdurur.
- Mod değişiminde ilk yeni kareye dek ekran kararabilir.
- Nested: ölçek 1; üst compositor'ın kısayolları önce onda işlenir; dmabuf için sürüm ≥ 3 gerekir.
- D-Bus çağrıları eşzamanlıdır (en çok 10 sn bekler).

## Test

Çalıştırılanlar (2026-12-23):

- `cargo test -p jw-backend` → 56 birim + 1 bütünleştirme testi geçti, derleyici uyarısı yok.
- `cargo build -p jw-backend --release` → uyarısız. `cargo clippy -p jw-backend --all-targets` → yalnızca biçem önerileri
  (iç içe `if`, `chunks_exact`), değiştirilmedi.
- `gcc` ile derlenen küçük bir C programı: DRM/evdev yapı boyutları, alan konumları ve ioctl numaraları. Çıktısı
  `layouts_match_kernel_headers` ve `layouts_and_ioctls` testlerine sabit olarak yazıldı.
- `tests/weston.rs`: geçici `XDG_RUNTIME_DIR`'de `weston --backend=headless --renderer=pixman`; nested 30 kare gösterdi,
  weston öldürülünce `Quit` geldi. weston yoksa atlanır.
- GPU yolu, depo dışı geçici bir programla (`jw-gpu` + nested, `weston --backend=headless --renderer=gl`, GPU: RTX 4050):
  3 hedef `import_fb` edildi, 60 kare gösterildi (45'i gerçek sync_file çitli `present_fb`, 15'i CPU yolu, dönüşümlü).
  Karelerin görüntüsü ayrıca doğrulanmadı.

Canlı sisteme karşı yalnızca **okuma** sorguları (testlerin içinde; ortam uygun değilse atlanırlar):

- logind: oturum bulundu (`XDG_SESSION_ID` yolu). Diğer iki yol bu makinede ayrıca sınanmadı.
- `/dev/dri/card2`: atomic ve modifier var, eDP-2 1920x1200@144.002, 340x220 mm, imleç 256x256, `IN_FENCE_FD` ve
  `FB_DAMAGE_CLIPS` mevcut. Master alınmadı, tampon oluşturulmadı, commit yapılmadı.
- `/sys/class/input`: tüm aygıtlar doğru sınıflandı (touchpad, klavyeler, kapak; ses jakları ve hoparlör elendi).

D-Bus sahte sunucuyla, nested sahte üst compositor'la, touchpad yapay olay dizileri ve 200 000 adımlık rastgele diziyle sınandı.

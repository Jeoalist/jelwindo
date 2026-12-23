# Sunucu: IPC bağlantısı ve ekran görüntüsü

`crates/jelwindo/src/ipcglue.rs` ve `screencopy.rs`. IPC protokolünün kendisi için: `docs/ipc.md`.

## ipcglue.rs

`jw_ipc::Host`'u `Server` için gerçekler.

- **Görüntü (`snapshot`)**: çıktılar, çalışma alanları, eşlenmiş pencereler, eşlenmiş katmanlar, odak, imleç.
  Pencere adresi `Wid`, monitör kimliği `Output.id`'dir (olaylarla aynı; 0'dan başlamaz). Pencere konumu ve boyutu
  kenarlıksız içeriğe aittir.
- **Aygıtlar**: arka uç aygıtları tek tek bildirmediğinden tek klavye ve tek fare görünür.
- **Komutlar**: `wm.rs` işlevlerine çevrilir; hedef pencere yoksa hata metni döner.

| Komut | Davranış |
|---|---|
| `workspace N`, `±N`, `e±N`, `previous`, `empty` | `±N` ayardaki `workspaces` sınırında durur; 1'den küçük kimlik reddedilir |
| `workspace name:X` | yalnızca var olan alan; adla yeni alan açılmaz |
| `workspace special[:X]` | özel alanı aç/kapa |
| `movewindowpixel`, `moveactive` | yalnızca yüzen pencere; döşeli pencerede hata |
| `pin` | yalnızca yüzen pencere |
| `fullscreen 0/1` | tam ekran / büyütme, aç-kapa |
| `setcursor` | geçici; ayar dosyası imleci değiştirirse onunki geçerli olur |
| `kill` | `kill_pick` bayrağını kaldırır; tıklanan pencereyi `input.rs` kapatır |
| `notify` | yalnızca günlüğe yazılır |
| `screenshot YOL` | odaktaki çıktı, imleç dahil, PNG |
| `test ...` | gerçek girişle aynı yoldan (`input_event`) geçer |

`getoption`: boşluklar, kenarlık, düzen, renkler ve giriş ayarları. `binds`: ayardaki kısayollar, jelwindo eylem adlarıyla.
Olaylar burada üretilmez; oluştukları yerde `Server::ipc_events`'e konur.

## screencopy.rs

`zwlr_screencopy_manager_v1` sürüm 3.

- Yalnızca `wl_shm`, `xrgb8888` duyurulur (`argb8888` tampon da kabul edilir); `linux_dmabuf` olayı gönderilmez.
  Alfa her zaman 255 yazılır, satırlar üstten alta gider, `Y_INVERT` yoktur.
- Kopya istek anında değil, döngü sonunda `run_copies` içinde yapılır: bekleyen yerleşim ve kare önce biter.
- Bölge mantıksaldır; fiziksel karşılığı pencerelerle aynı `px_rect` yuvarlamasıyla bulunur, ekrana kırpılır.
- `copy_with_damage`, istemcinin o çıktıda son hasarlı kopyasından beri biriken hasarı bekler. İlki hemen tamamlanır.
  Bekleyen kopya çizim başlatmaz, boştayken CPU harcanmaz.
- Çıktı gider ya da küçülürse, tampon yok edilirse veya havuz salt okunursa `failed`. Boyutu, biçimi veya satır
  adımı uymayan tampon protokol hatasıdır (`invalid_buffer`), ikinci kopya isteği `already_used`.
- Kilitliyken ne görüneceğine `read_output` karar verir: sahne normal kareyle aynı işlevden kurulur, yalnızca kilit ekranı çıkar.

## Eksikler

- Dmabuf'a kopya yok; ekran kaydı her karede CPU belleğinden geçer.
- Birden çok çıktıyı tek görüntüde birleştiren `screenshot` yok (grim bunu kendisi yapar).

## Test

Hepsi `scripts/test-env.sh` içinde, headless 1920x1200, ölçek 1.5; aksi yazmıyorsa hem `--renderer gpu` hem `cpu` ile.

| Ne | Sonuç |
|---|---|
| Birim testleri | 5 test geçti |
| `grim` tam ekran, bölge, imleçli (`-c`) | doğru görüntü; durağan pencerede iki bölge (biri tek sayılı koordinatlı) tam görüntünün kırpılmışıyla piksel piksel aynı |
| Ham istemci: `copy_with_damage` | ilki hemen bitti; GPU ile boştayken bekledi, ekran değişince yalnızca değişen dikdörtgenle bitti. CPU denemesinde "boşta" anına pencerenin kendi çizimi denk geldi, bekleme orada görülmedi |
| Ham istemci: ekran dışı bölge, ikinci `copy`, yanlış boyut | `failed`, `already_used`, `invalid_buffer`; sunucu çalışmayı sürdürdü |
| Yüzeysiz kilit açıkken `grim` ve `screenshot` | tamamen siyah; `screenshot`'ta yalnızca imleç görünüyor |
| Gerçek `hyprctl` 0.57.2 (GPU): 10 JSON sorgusu, metin çıktıları, `instances` | geçerli JSON, beklenen değerler |
| `dispatch`: workspace, togglefloating, resizeactive, moveactive, movetoworkspace(silent), focuswindow, pin, fullscreen 0/1, togglespecialworkspace, dpms, exit | `clients` çıktısıyla doğrulandı (dpms: günlükten; togglespecialworkspace: yalnızca `ok` yanıtı) |
| `dispatch exec` ile açılan süreç | `HYPRLAND_INSTANCE_SIGNATURE` doğru |
| `hyprctl kill` + tıklama | tıklanan pencere kapandı |

Denenmedi: kilit yüzeyi çizen gerçek bir kilit istemcisi (hyprlock), birden çok çıktı, kopya sürerken çıktının çıkarılması, ekran kaydedici.

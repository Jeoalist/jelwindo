# jw-ipc

Hyprland 0.57.2'nin IPC protokolünü konuşan, sunucudan bağımsız katman. Değiştirilmemiş `hyprctl`, ags-rs, Gemini paneli,
hyprshot ve duvar kağıdı betiği bununla konuşur. Durumu ve eylemleri sunucunun gerçeklediği `Host` verir.

## Sunucuya bağlama

```rust
let mut ipc = Ipc::new(&runtime_dir, &make_signature())?;
ipc.set_x11_display(":0")?;                // X11 varsa, ötekinden ÖNCE: `x11-display` dosyasını jelwindo-session okur
ipc.set_wayland_display("wayland-1")?;     // Wayland soketi açılınca ŞART: hyprland.lock'un 2. satırı
ipc.set_test_enabled(test_ipc);            // --test-ipc
for (fd, write) in ipc.fds() { epoll.add(fd, TOKEN, true, write)?; }   // tek fd, hiç değişmez
// fd hazır olunca:            ipc.dispatch(fd, &mut host);
// dispatch döndükten sonra:   ipc.emit(&IpcEvent::Workspace { .. });
// çocuk süreçlere:            HYPRLAND_INSTANCE_SIGNATURE = ipc.signature()
```

`set_wayland_display` çağrılmazsa `hyprctl instances` boş soket adı gösterir ve `jelwindo-session`, compositor'ın hazır
olduğunu anlayamadığı için systemd oturumunu başlatmaz.

`Host`: `snapshot()` ve `run(Command)` zorunlu; `option(ad)`, `binds()`, `config_errors()`, `locked()` isteğe bağlıdır.
`Sel::resolve(&Snapshot)` pencereyi, `WsSel::resolve(&Snapshot)` alanı bulur (`Previous`, `Special` ve var olmayan ad için `None`).
Özel alanların kimliği negatif, adı `special:<ad>` olmalıdır. Tüm yapılarda `Default` vardır.

## İstekler

Metin ve JSON (`-j`, `j/`), `[[BATCH]]` desteklenir.

| İstek | Durum |
|---|---|
| `monitors [all]`, `workspaces`, `activeworkspace`, `clients`, `activewindow`, `layers`, `devices`, `cursorpos` | tam |
| `clients`, `activewindow` JSON'unda ek alanlar | `stackOrder`: çizim sırası, büyük olan üstte. `pixelRect`: `[x, y, en, boy]`, içeriğin kendi ekranındaki fiziksel yeri; `at`/`size` kesirli ölçekte yuvarlanır. Hyprland'de yoktur, metin çıktısına eklenmez |
| `version` | ilk satır `jelwindo X`; JSON'da `version` = `0.57.2` (uyum), gerçek sürüm `compositorVersion`. Kitaplık alanları yok |
| `binds`, `configerrors`, `locked`, `getoption` | `Host`'tan. `getoption` yalnızca sunucunun bildirdikleri ve aşağıdaki sabitler |
| `submap`, `workspacerules`, `globalshortcuts`, `status`, `splash` | sabit yanıt |
| `dispatch`, `reload`, `setcursor`, `kill`, `notify` | `Host::run` |
| `dismissnotify` | `ok`, etkisiz |
| `keyword` | açık ret: ayar dosyasını düzenleyin |
| `eval` | yalnızca tek `hl.dispatch(hl.dsp...)`; başka Lua açıkça reddedilir |
| `screenshot /mutlak/yol.png` | jelwindo'ya özgü |
| `test ...` | jelwindo'ya özgü; `--test-ipc` yoksa `unknown request` |
| diğerleri (`animations`, `decorations`, `setprop`, `output`, `plugin`, `rollinglog`, `systeminfo`...) | `unknown request` |

`getoption` sabitleri: animations, blur, shadow, tearing = `false`; `xwayland:enabled` = X11 ekranı ayrıldıysa `true`; `misc:vfr` = `true`; `decoration:rounding` = 0.

`test`: `key KOD 1|0`, `motion DX DY`, `motionabs X Y`, `button KOD 1|0`, `scroll DX DY`, `swipe begin N`,
`swipe update DX DY`, `swipe end [cancel]`.

### dispatch

| Klasik | Lua (`hl.dsp.`) |
|---|---|
| `exec`, `execr` | `exec_cmd("..")`, `exec_raw("..")` |
| `workspace N\|±N\|r±N\|e±N\|m±N\|name:X\|previous\|empty\|special[:X]` | `focus({ workspace = .. })` |
| `movetoworkspace[silent] WS[,SEÇİCİ]` | `window.move({ workspace, window, follow \| silent })` |
| ↳ `silent` | odak ve klavye taşınan pencerenin eski alanında kalır; hedef başka ekranda açıksa oradaki görünüm kaymaz |
| `togglespecialworkspace [X]` | `workspace.toggle_special("X")` |
| `movefocus`, `movewindow` `l\|r\|u\|d` | `focus({ direction })`, `window.move({ direction })` |
| `focuswindow SEÇİCİ` | `focus({ window })` |
| `killactive`, `closewindow SEÇİCİ` | `window.close({ window })` |
| `togglefloating`, `setfloating`, `settiled`, `pin` | `window.float`, `window.pin` `({ action, window })` |
| `fullscreen [0\|1] [toggle\|set\|unset]` | `window.fullscreen({ mode, action, window })` |
| `resizeactive`, `moveactive` `[exact] X Y` | `window.resize`, `window.move` `({ x, y, relative })` |
| `resizewindowpixel`, `movewindowpixel` `[exact] X Y,SEÇİCİ` | aynısı, `window` ile |
| `togglesplit`, `layoutmsg togglesplit`, `pseudo` | `layout("togglesplit")`, `window.pseudo()` |
| `layoutmsg cyclewidth` (ya da `colresize +conf`) | `layout("cyclewidth")` |
| `dpms on\|off\|toggle`, `exit` | `dpms({ action })`, `exit()` |
| | `reload_config()`, `no_op()` |

Seçiciler: `address:0x..`, `class:`, `title:`, `initialclass:`, `initialtitle:`, `pid:`, `floating`, `tiled`, `active`.
Desen metnin tamamına uymalıdır; `^ $ . * + ? \` ve en dışta `(a|b)` desteklenir, gerisi reddedilir.

## Olaylar (`.socket2.sock`)

| `IpcEvent` | Satırlar |
|---|---|
| Workspace | `workspace>>AD`, `workspacev2>>ID,AD` |
| FocusedMon | `focusedmon>>MON,AD`, `focusedmonv2>>MON,ID` |
| ActiveWindow | `activewindow>>SINIF,BAŞLIK`, `activewindowv2>>ADRES` (odak yoksa boş) |
| OpenWindow / CloseWindow | `openwindow>>ADRES,ALAN,SINIF,BAŞLIK` / `closewindow>>ADRES` |
| MoveWindow | `movewindow>>ADRES,AD`, `movewindowv2>>ADRES,ID,AD` |
| WindowTitle | `windowtitle>>ADRES`, `windowtitlev2>>ADRES,BAŞLIK` |
| CreateWorkspace / DestroyWorkspace | `createworkspace>>AD`, `…v2>>ID,AD` / `destroyworkspace…` |
| MoveWorkspace | `moveworkspace>>AD,MON`, `moveworkspacev2>>ID,AD,MON` |
| ActiveSpecial | `activespecial>>AD,MON`, `activespecialv2>>ID,AD,MON` |
| Fullscreen, ChangeFloating, Pin, Urgent | `fullscreen>>0\|1`, `changefloatingmode>>ADRES,0\|1`, `pin>>ADRES,0\|1`, `urgent>>ADRES` |
| OpenLayer / CloseLayer | `openlayer>>AD` / `closelayer>>AD` |
| MonitorAdded / MonitorRemoved | `monitoradded>>AD`, `monitoraddedv2>>ID,AD,TANIM` / `monitorremoved…` |
| ActiveLayout, Screencast, ConfigReloaded | `activelayout>>KLAVYE,DÜZEN`, `screencast>>0\|1,SAHİP`, `configreloaded>>` |

Adresler `0x`'siz onaltılıktır. Satır sonları boşluğa çevrilir, satır 1024 baytta UTF-8 sınırından kesilir.
Canlı Hyprland'de yalnızca `workspace`, `activewindow` ve `windowtitle` (v2'leriyle) gözlendi; diğer biçimler bilgiye dayanır.

## Kararlar

- **Tek fd.** İçeride ayrı bir epoll var. Sık açılıp kapanan istemci fd'leri sunucunun epoll'una hiç girmez; yeniden
  kullanılan fd numarası sorunu oluşmaz.
- **Sınırlar.** İstek 64 KiB; istek bağlantısının toplam ömrü 5 sn (timerfd, istemci yokken kapalı); 64 istek + 64 olay
  istemcisi, dolunca en eski istek istemcisi kapanır; olay kuyruğu 256 KiB, aşan dinleyici koparılır; batch 256 komut / 4 MiB.
- **İstek sonu.** Protokolde uzunluk yoktur: sokette o an ne varsa tek istektir. İsteğini parça parça yazan istemci desteklenmez.
- **Yetki.** Dizin 0700 ve bağlanan sürecin uid'i aynı (ya da root) olmalı.
- **set/unset** burada görüntüye bakılarak aç/kapa komutuna çevrilir; pencere zaten istenen durumdaysa komut üretilmez.
- **Lua çalıştırılmaz**, sabitlerden oluşan tek çağrı okunur. Bilinmeyen alan hata verir. `exec [kural]` ve `exec_cmd`'nin
  kural tablosu yok sayılır, komut çalışır.
- **Batch**, Hyprland'den farklı olarak tırnak ve parantez içindeki `;`'den bölmez.

## Sözleşmeden sapmalar

İmza değişmedi, eklemeler var: `Dispatch::ResizeWindow` ve `MoveWindowPixel` (sunucunun `match`'i bunları karşılamalı);
`Host`'ta dört varsayılanlı yöntem; `Ipc::set_wayland_display`, `set_test_enabled`; `make_signature`, `Pattern`.
`fds()` her zaman tek öğe döndürür ve `dispatch`'in `fd` değeri kullanılmaz.

## Eksikler

- Özel çalışma alanının JSON `address` ve `type` değerleri tahmindir; canlı oturumda özel alan açık değildi.
- `solitary*`, `tearing*`, `directScanout*`, renk yönetimi ve `hardwareDetails` (backend dışında) sabittir.
- Gemini paneli `GEMINI_BACKEND=hyprland` ile çalışmaz: çok deyimli `eval` gerekir. Örnek ayar `layer` kullanır.
- `hyprctl hyprpaper` doğrudan hyprpaper'ın soketine gider; jw-ipc yalnızca imza dizinini sağlar. Denenmedi.
- `window.kill`, `swap`, `center`, gruplar, monitör taşıma ve `fullscreen_state` yok.

## Test

`scripts/test-env.sh` komutu özel XDG dizinleri, boş D-Bus ve ayrı mount/PID ad alanlarında çalıştırır.

| Komut | Sonuç |
|---|---|
| `cargo test -p jw-ipc` | 11 test geçti |
| `scripts/test-env.sh bash …` içinde `fake_server` + gerçek `hyprctl` | 22 sorgu metin ve JSON; `instances`, `-i 0`, `--batch`, `dispatch` (iki biçim), `eval`, `keyword`, `reload`, `setcursor`, `kill`, `notify`, `screenshot` beklenen yanıtı verdi; olaylar socket2'den okundu |
| Canlı Hyprland ile alan adı/tür karşılaştırması (`jq`, salt okunur) | 22 JSON yanıtın 20'si aynı. Fark: `version` kitaplık alanları; `monitors`'ta boş `…BlockedBy` dizileri |
| hyprshot, duvar kağıdı ve ags-rs'in `hyprctl`/`jq` sorguları; app.tsx soket kodunun `gjs` kopyası | doğru değerler (programların kendisi çalıştırılmadı) |
| `test-env.sh --services` ile portalı uyandırma | portal açıldı, hyprland portalı "Couldn't connect to a wayland compositor" ile çıktı; canlı oturumun portal süreçleri, pencere sayısı ve katmanları önce/sonra aynı |
| `test-env.sh` içinde `/run/user/1000`, `/tmp/.X11-unix`, `/run/dbus` | boş; `systemctl --user` ve sistem bus'ı bağlanamıyor |
| `test-env.sh`'e TERM, HUP ve Ctrl+C (süreç grubuna INT) | `setsid` ile ayrılan çocuk dahil (TERM, HUP) süreç ve geçici dizin kalmadı |

`hyprctl dispatch exec foo --bar` hyprctl'in kendisince reddedilir; `hyprctl dispatch "exec foo --bar"` ya da `--` gerekir.

`test-env.sh` içinde `HOME` özel ve geçicidir, gerçek ev dizini salt okunurdur; yalnızca depo, çalışma dizini ve cargo/rustup
dizinleri yazılabilir. `--real-home` ikisini de kaldırır.

`test-env.sh` sınırları: ağ ad alanı ortaktır (soyut Unix soketleri görünür), `/dev/dri` erişilebilirdir
ama sistem bus'ı gizli olduğundan logind denetimi alınamaz.

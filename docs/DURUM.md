# Durum (27 Aralık 2026)

Önce `MIMARI.md` (sözleşme), sonra bu dosya okunur.

## Biten crate'ler (subagent raporlarına göre testleri geçiyor)
sys, wire, backend, render, gpu, config, xkb, layout, ipc; ayrıca `scripts/`, `session/`, `kurulum.md`
ve [tema](https://github.com/Jeoalist/tema)'daki Jelwindo desteği. `jelpaper` (resim/video duvar kağıdı) ve `jeshot` (ekran görüntüsü) da bitti: `jelpaper.md`, `jeshot.md`.
DRM, logind, GPU ve giriş 23 Aralık 2026'da gerçek ekranda iki kez 120 sn çalıştı (`sunucu.md`, "Donanım denemesi").

## Sunucu
`crates/jelwindo` derleniyor, testleri geçiyor ve gerçek uygulamalarla headless/iç içe denendi. Sonuçlar, eksikler ve
denenmeyenler: `sunucu.md`.

Son eklenenler: yana kayan yerleşim (`layout = "scroll"`, `layout.md`), `SUPER+alan+pencere` rakam dizisi (`workspace_then_window`, `config.md`),
IPC'de çizim sırası ve fiziksel konum (`stackOrder`, `pixelRect`, `ipc.md`).

## Testler
`scripts/test.sh` her şeyi çalıştırır (`testler.md`). Değişiklikten sonra çıkış kodu 0 olmalı.

## Sıradaki adım
SDDM'den jelwindo oturumu açıldı ve kullanılıyor. Bakılacaklar: uzun çizimler için günlükteki "hazırlık" ve "yükleme" payları (`sunucu.md`, "Uzun çizimler"), VT'den
geri dönüş (gerçek ekranda) ve touchpad ayarı.

- nm-applet: oturumda tepsi (`StatusNotifierWatcher`) olmadığından simgesi görünmez ve günlüğe Gtk-CRITICAL yazar. Wi-Fi seçimi ags-rs'te var.
- Gemini paneli: ikinci basışta kapanmaması panelin `toggle.sh` betiğindendi (kilit fd'si panele miras kalıyordu); orada düzeltildi.

## Sunucunun uyması gereken notlar
- İstemcinin bağlandığı sürümden yeni olay gönderme (`Message::since`); libwayland istemcisi kapanır.
- `SignalFd`, `Gpu::open`'dan önce. Hangup'ta `read()` false dönene kadar oku. `Conn::read` 128 KiB / 64 fd'de durur.
- Backend: `fds()` tek epoll fd; fazladan `Presented` zararsız; `age` hasar geçmişinden büyükse tümünü çiz;
  `set_cursor` sonrası `has_hw_cursor()`'a bak; kayıp flip için sunucuda ~1 sn'lik bekçi gerekir.
- GPU: `create_target` örtük modifier dönebilir → `import_fb` ile dene, sonra LINEAR, sonra CPU.
- render: `src` ham tampon pikseli; `fill`/`border` renkleri premultiplied; X baytı tanımsız (screencopy 255 yazar).
- Tuşlar: önce `keysym()`, sonra `key()`; bind eşleşmesi `to_lower(base_keysym)`; `code:N` = evdev+8; `dedupe_binds` şart.
- ipc: soket açılınca `set_wayland_display()`; `Dispatch`'te ayrıca `ResizeWindow` ve `MoveWindowPixel` var.
- Her durumda çalışmalı: Ctrl+Alt+F1..F12, `--exit-after`; Ctrl+Alt+Backspace (kilitliyken hariç).

## Bilinen sınırlar
Tek GPU (HDMI-A-1 ve DP-1 NVIDIA'da, görüntü vermez), X11 yalnızca `xwayland-satellite` ile, ekran paylaşımı yok, NVIDIA'da bir dmabuf testi başarısız.

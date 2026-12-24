# jelwindo

Rust ile sıfırdan yazılan, döşemeli (tiling), sade bir Wayland compositor'ı. crates.io bağımlılığı, wlroots, libwayland ya da
libinput yok; tek dış parça, çalışma anında yüklenen ekran kartı sürücüsü (Mesa).

## Durum

**Geliştirme aşamasında, günlük kullanıma hazır değil.**

- Gerçek donanımda tek bir dizüstünde (Intel + NVIDIA) denendi; SDDM'den oturum olarak açılıyor. Ayrıntı
  [docs/sunucu.md](docs/sunucu.md)'de.
- Tek ekran kartı kullanılır: diğer karta (ör. NVIDIA) bağlı monitörler yanmaz.
- Ekran paylaşımı portalı yok.
- X11 programları (Steam vb.) için ayrı bir program gerekir: [xwayland-satellite](https://github.com/Supreeeme/xwayland-satellite).
  Kuruluysa ilk X11 programıyla kendiliğinden başlar.

İlk denemeden önce [docs/kurulum.md](docs/kurulum.md)'yi okuyun. TTY'deki ilk komut:

```sh
jelwindo --exit-after 120    # 2 dakika sonra kendiliğinden kapanır
```

## Özellikler

- Dwindle, master ve niri benzeri yana kayan (`scroll`) yerleşim, yüzen pencereler, 10 çalışma alanı, özel çalışma alanı
- GPU ile çizim, sorun olursa CPU'ya düşme; boştayken CPU kullanmama
- `SUPER+2, 4` gibi rakam dizisi: SUPER bırakılmadan önce alan, sonra o alandaki pencere
- Animasyon, bulanıklık, gölge ve yuvarlak köşe bilerek yok
- Kaydedildiği an uygulanan tek ayar dosyası: `~/.config/jelwindo/config.toml` ([örnek](config.example.toml))
- `hyprctl` ve Hyprland IPC'si kullanan araçlarla uyum (`keyword` ve genel Lua hariç; [docs/ipc.md](docs/ipc.md))

## jelpaper

Aynı depoda, resim ve video duvar kağıdı gösteren ayrı bir program: `cargo build --release -p jelpaper`,
`jelpaper set YOL`. Çözme işini çalışma anında yüklenen libmpv yapar. Ayrıntı: [docs/jelpaper.md](docs/jelpaper.md).

## jeshot

Ekran görüntüsü aracı (`hyprshot` yerine): `cargo build --release -p jeshot`, sonra `jeshot`, `jeshot region` ya da
`jeshot window`. Kaydeder, panoya kopyalar, bildirim gösterir. Ayrıntı: [docs/jeshot.md](docs/jeshot.md).

## Geliştirme

```sh
cargo build --release
scripts/test.sh              # bütün testler ve denetimler, tek komutta
scripts/test-env.sh KOMUT    # komutu canlı oturumdan yalıtılmış ortamda çalıştırır
```

Mimari ve modül sözleşmesi: [docs/MIMARI.md](docs/MIMARI.md). Testler: [docs/testler.md](docs/testler.md). Her crate'in belgesi `docs/<ad>.md`.

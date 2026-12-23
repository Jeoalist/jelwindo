# jelwindo

Rust ile sıfırdan yazılan, döşemeli (tiling), sade bir Wayland compositor'ı. crates.io bağımlılığı, wlroots, libwayland ya da
libinput yok; tek dış parça, çalışma anında yüklenen ekran kartı sürücüsü (Mesa).

## Durum

**Geliştirme aşamasında, günlük kullanıma hazır değil.**

- Gerçek donanımda tek bir dizüstünde (Intel + NVIDIA) denendi; SDDM'den oturum olarak açılıyor. Ayrıntı
  [docs/sunucu.md](docs/sunucu.md)'de.
- Tek ekran kartı kullanılır: diğer karta (ör. NVIDIA) bağlı monitörler yanmaz.
- XWayland ve ekran paylaşımı portalı yok.

İlk denemeden önce [docs/kurulum.md](docs/kurulum.md)'yi okuyun. TTY'deki ilk komut:

```sh
jelwindo --exit-after 120    # 2 dakika sonra kendiliğinden kapanır
```

## Hedeflenen özellikler

- Dwindle ve master yerleşimi, yüzen pencereler, 10 çalışma alanı, özel çalışma alanı
- GPU ile çizim, sorun olursa CPU'ya düşme; boştayken CPU kullanmama
- Animasyon, bulanıklık, gölge ve yuvarlak köşe bilerek yok
- Kaydedildiği an uygulanan tek ayar dosyası: `~/.config/jelwindo/config.toml` ([örnek](config.example.toml))
- `hyprctl` ve Hyprland IPC'si kullanan araçlarla uyum (`keyword` ve genel Lua hariç; [docs/ipc.md](docs/ipc.md))

## jelpaper

Aynı depoda, resim ve video duvar kağıdı gösteren ayrı bir program: `cargo build --release -p jelpaper`,
`jelpaper set YOL`. Çözme işini çalışma anında yüklenen libmpv yapar. Ayrıntı: [docs/jelpaper.md](docs/jelpaper.md).

## Geliştirme

```sh
cargo build --release
cargo test
scripts/test-env.sh KOMUT    # komutu canlı oturumdan yalıtılmış ortamda çalıştırır
```

Mimari ve modül sözleşmesi: [docs/MIMARI.md](docs/MIMARI.md). Her crate'in belgesi `docs/<ad>.md`.

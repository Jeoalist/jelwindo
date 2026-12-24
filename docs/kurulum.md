# Kurulum ve ilk deneme

> **Önce bunu okuyun.** jelwindo'nun gerçek ekranı, oturumu (logind) ve touchpad'i süren kodu gerçek donanımda **yalnızca iki
> kez, 2'şer dakika** çalıştı; VT'den geri dönüş denenmedi. TTY denemesinde siyah ekran, tepkisiz klavye ya da çökme olabilir. Açık işlerinizi kaydedin ve
> aşağıdaki sırayı izleyin: önce pencere içinde, sonra süreli TTY, en son giriş ekranına kurulum.

**Bilinen sınır:** görüntü yalnızca tek ekran kartından verilir. NVIDIA kartına bağlı çıkışlar (bu dizüstünde `card1`: DP-1 ve
HDMI-A-1) henüz yanmaz. İlk denemeyi harici ekran takılı değilken, dizüstünün kendi ekranıyla yapın.

## 1. Derleme

Rust ve Mesa dışında bir şey gerekmez.

```sh
cd ~/development/jelwindo
cargo build --release
```

Program `target/release/jelwindo` olur.

**İsteğe bağlı:** X11 programları (Steam vb.) için `sudo pacman -S xwayland-satellite` (Xwayland'i de getirir). Sürüm `-listenfd`
desteklemelidir (0.8.3 ile denendi). Kurduktan sonra oturumu yeniden açın; ayar gerekmez.

## 2. Pencere içinde deneme

Hyprland açıkken bir uçbirimden çalıştırın; jelwindo bir pencere olarak açılır:

```sh
target/release/jelwindo --exit-after 120
```

Pencereyi kapatınca ya da süre dolunca biter. Bu deneme ekranı, girişi ve logind'i sınamaz.
Kısayolların bir kısmını dıştaki Hyprland yakalar.

## 3. İlk TTY denemesi

### Başlamadan önce

1. İşlerinizi kaydedin.
2. Hyprland'de `echo $XDG_VTNR` yazın ve çıkan sayıyı not edin. Bu sayı 2 ise Hyprland'e dönüş tuşu **Ctrl+Alt+F2**'dir.
3. Bu sayfayı telefonunuzda açın.
4. İsterseniz [SSH ile kurtarmayı](#ssh-ile-kurtarma-isteğe-bağlı) hazırlayın; klavye tamamen kilitlenirse en rahat yol budur.

Hyprland açık kalabilir, ama `[startup]`'taki tek kopya çalışan programlar (ör. ags-rs) jelwindo yerine
Hyprland'de tepki verebilir. Bu bir jelwindo hatası değildir; temiz deneme için Hyprland'den çıkın.

### Çalıştırma

**Ctrl+Alt+F3** ile boş bir TTY'ye geçip giriş yapın. İlk komut bu olsun:

```sh
~/development/jelwindo/target/release/jelwindo --exit-after 120
```

2 dakika sonra, klavye ve fare çalışmasa bile kendiliğinden kapanır ve TTY geri gelir.

### Geri dönüş

| Tuş | Ne yapar |
|---|---|
| **Ctrl+Alt+F1…F12** | başka TTY'ye geçer; jelwindo'da her zaman çalışması için tasarlandı |
| **Ctrl+Alt+Backspace** | acil çıkış (ekran kilitliyken çalışmaz) |
| **SUPER+M** | normal çıkış (örnek ayarda) |

### Ekran siyah kaldıysa

1. Hiçbir şeye basmadan 2 dakikanın dolmasını bekleyin.
2. Dönmediyse **Ctrl+Alt+Backspace**.
3. Olmadıysa **Ctrl+Alt+F4** ile başka bir TTY'ye geçip giriş yapın. `sudo` gerekmez:

   ```sh
   pkill jelwindo          # düzgün kapat
   sleep 3
   pkill -9 -x jelwindo       # hâlâ duruyorsa zorla
   ```

   Süreç ölünce logind ekranı ve klavyeyi geri alır. Sonra Ctrl+Alt+F*N* ile Hyprland'e dönün.
4. Klavye de çalışmıyorsa SSH'yi kullanın. O da yoksa son çare güç düğmesini basılı tutmaktır; kaydedilmemiş işler gider.

Sonra [günlükleri toplayın](#5-günlükleri-toplama) ve teker teker şunları deneyin:

```sh
JW_NO_ATOMIC=1 jelwindo --exit-after 120                  # ekranı eski (legacy) KMS yoluyla sür
jelwindo --renderer cpu --exit-after 120                  # GPU ile çizme
JW_NO_ATOMIC=1 jelwindo --renderer cpu --exit-after 120   # ikisi birden
```

(Kurulum yapmadıysanız `jelwindo` yerine tam yolu yazın.)

### SSH ile kurtarma (isteğe bağlı)

USB kablosu gerekmez; telefonda Termux yeter.

1. Dizüstünü **telefonun hotspot'una** bağlayın. eduroam gibi ağlar cihazları genellikle birbirinden yalıtır.
2. Dizüstünde SSH'yi yalnızca bu deneme için başlatın (`enable` demeyin) ve adresi öğrenin:

   ```sh
   sudo systemctl start sshd
   ip -4 -brief addr
   ```

3. Termux'ta: `pkg install openssh`, sonra `ssh KULLANICI@ADRES`. Bağlandığını **denemeden önce** görün.
4. Takılırsa SSH'den sırayla:

   ```sh
   pkill jelwindo
   pkill -9 -x jelwindo       # birkaç saniye sonra hâlâ duruyorsa
   sudo chvt N             # N: not ettiğiniz Hyprland $XDG_VTNR sayısı
   ```

5. Bitince, paylaşılan bir ağa dönmeden **önce** kapatın: `sudo systemctl stop sshd`

## 4. Oturum olarak kurma

Süreli denemeler sorunsuzsa:

```sh
scripts/install.sh
```

- `jelwindo` ve `jelwindo-session` → `~/.local/bin`
- systemd hedefi ve portal ayarı → `~/.local/share`
- Örnek ayar → `~/.config/jelwindo/config.toml`; **dosya varsa dokunulmaz**
- Giriş ekranı kaydı → `/usr/share/wayland-sessions/jelwindo.desktop`; önce sorulur, yalnızca bu adım `sudo` ister
  (`--no-session` ile atlanır)

Çıkış yapıp giriş ekranında oturum listesinden **jelwindo**'yu seçin. TTY'den denemek için:
`jelwindo-session --exit-after 120`. Hyprland oturumunuz listede aynen kalır.

`jelwindo-session` ortamı kurar, günlük tutar, systemd'nin grafik oturumunu başlatır ve çıkışta aktardığı değişkenleri
temizler. Başka bir grafik oturum açıksa onu bozmamak için systemd kısmını atlar.

Ekran paylaşımı henüz yapılandırılmadı: portal yalnızca GTK arka ucunu (dosya seçici vb.) kullanır.

Kaldırmak için `scripts/uninstall.sh`; ayarlarınız ve günlükler kalır.

## 5. Günlükleri toplama

```sh
scripts/collect-logs.sh            # bilgisayar bu arada yeniden başlatılmadıysa
scripts/collect-logs.sh -b -1      # yeniden başlatıldıysa: önceki açılışın çekirdek günlüğü
```

Bulunduğunuz dizine `jelwindo-rapor-….txt` yazar: jelwindo günlüğü, çekirdeğin ekran/giriş satırları, kart ve çıkış durumu.
Ortam değişkenleri, pencere başlıkları ve uygulama çıktıları alınmaz, kullanıcı ve makine adı maskelenir.
Yine de paylaşmadan önce okuyun.

Günlükler `~/.local/state/jelwindo/` içindedir: `jelwindo.log` (öncekisi `jelwindo.log.old`) ve oturumla başlatıldıysa
`session.log`. Her çalıştırma günlüğü yenilediği için raporu **yeniden denemeden önce** toplayın.

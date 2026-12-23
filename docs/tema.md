# tema ↔ jelwindo

`tema` (`~/Projeler/tema`) jelwindo'nun hem tema hedefi hem ayar uygulamasıdır. Sözleşme: `MIMARI.md`, "Ayar dosyası".

## Ne eklendi

- **Jelwindo hedefi**: "Uygula" ve `tema --apply`, `[colors]` altına `active_border` (vurgu rengi) ve `inactive_border`
  (kart-hover rengi) yazar. Hyprland hedefiyle aynı roller; gradyanın ikinci rengi kullanılmaz. Bölüm yoksa oluşturulur,
  dosya yoksa hedef kapalı görünür. Yeniden yükleme komutu çalıştırılmaz.
- **Jelwindo sayfası** (`tema --page jelwindo`): general, colors, input, touchpad, cursor, `[[output]]`, `[[bind]]`, `[[rule]]`,
  env ve startup. Listelerde ekleme, düzenleme, silme var. Türkçe ve İngilizce.
- **Tuş yakalama**: "Yakala"ya basıp tuşlara basınca config yazımı üretilir.
- `tema` zaten açıkken `tema --page <ad>` artık açık pencerede o sayfaya geçer (önceden sayfa isteği yok sayılıyordu).
- Sekme sayısı 6'yı geçince 1400 sp'den dar pencerede sekme adları simgenin altına iner; yoksa kısalıyorlardı.

## Nasıl çalışır

- Yol: `$XDG_CONFIG_HOME/jelwindo/config.toml`, yoksa `~/.config/...` (jw-config ile aynı).
- Sekme şu durumlardan birinde görünür: ayar dosyası var, `jelwindo` PATH'te, `XDG_CURRENT_DESKTOP` jelwindo, örnek ayar
  bulundu ya da sayfa `--page jelwindo` ile istendi.
- Dosya `toml_edit` ile değiştirilir. Yalnızca değişen değerler yazılır; yorumlar ve tanınmayan anahtarlar kalır. Dosyada
  olmayan ve varsayılana eşit alan eklenmez.
- Silinen girdinin **üstündeki** yorum sonraki girdiye (yoksa sonraki bölüme ya da dosya sonuna) taşınır. Silinen satırın
  yanındaki yorum girdiyle birlikte gider.
- "Kaydet" dosyayı diskten yeniden okur ve değişiklikleri onun üstüne uygular. Aynı liste diskte de değişmişse yazmaz, bildirir.
- Yazma: geçici dosya + `rename`; ilk yazışta `config.toml.tema-bak`.
- Bozuk dosyaya yazılmaz; hata satırıyla gösterilir.
- Dosya yoksa "Ayar dosyasını oluştur" düğmesi çıkar. Örnek sırayla şuralarda aranır: `~/.local/share/jelwindo/`,
  `/usr/local/share/jelwindo/`, `/usr/share/jelwindo/`, `/usr/share/doc/jelwindo/`, `~/development/jelwindo/`
  (`config.example.toml`). Bulunmazsa 11 kısayollu küçük bir dosya yazılır.
- Yakalanan tuş, Shift'siz keysym adıyla yazılır: `SUPER+SHIFT+1`, `SUPER+idotless`, `gbreve`. Tek harfler büyük yazılır, `i` hariç:
  Türkçe düzende `I`, `ı` tuşunun Shift'lisidir. Adı olmayan tuş `code:N` olur (XKB kodu).
- Yakalama sırasında pencere yöneticisinden `keyboard-shortcuts-inhibit` ile kendi kısayollarını durdurması istenir.

## hyprctl / hyprpaper bağımlılığı

- `hyprctl reload` başarısızsa Hyprland hedefi hata vermez, "yazıldı (Hyprland çalışmıyor)" der.
- `hyprctl` hiç yanıt vermiyorsa duvar kağıdı doğrulaması hyprpaper sürecinin ayakta olmasına bakar (önceden hata veriyordu).
- `uwsm app` hyprpaper'ı başlatamazsa hyprpaper doğrudan başlatılır.
- Açılış sayfasındaki ekran boyutu `hyprctl` yoksa 1920x1080 varsayar (eskiden de böyleydi).

## Değişen dosyalar (tema deposu, commit edilmedi)

| Dosya | Değişiklik |
|---|---|
| `src/jelwindo_conf.rs` | yeni: TOML düzenleme, kaydetme, tuş yazımı, testler |
| `src/jelwindo.rs` | yeni: sayfa, düzenleme pencereleri, tuş yakalama |
| `src/targets.rs` | Jelwindo hedefi, hyprctl/hyprpaper dayanıklılığı |
| `src/main.rs` | sekme, `--page` iletimi, yedek geri yükleme listesi, sekme genişliği |
| `src/i18n.rs` | çeviriler |
| `src/panel.rs` | yalnızca `which` artık `pub` |
| `README.md` | jelwindo bölümü |

## Testler

- `cargo test`: 22 geçti, 0 kaldı (16'sı yeni). `cargo build`: uyarısız.
- Sahte `HOME` + `TEMA_NO_EXEC=1` ile `tema --apply nord`: örnek dosyada yalnızca iki renk satırı değişti. Bozuk dosyada çıkış
  kodu 1, dosya aynı kaldı. Dosya yokken hedef atlandı.
- Sahte, hata veren `hyprctl` ile ve `hyprctl` hiç yokken `tema --apply nord`: çıkış kodu 0.
- Arayüz, headless weston içinde AT-SPI ile sürüldü: anahtar değiştirme, kısayol ekleme/düzenleme/silme, kural ekleme, kaydetme,
  dışarıdan renk yazılınca yenilenme, bozuk dosya, eksik dosya ve oluşturma, açık pencereye `--page jelwindo`.
  Kaydedilen dosyanın `diff`'i yalnızca yapılan değişiklikleri gösterdi.
- Tuş yakalama, Xwayland + `tr` düzeni + XTEST ile gerçek tuş kodlarıyla denendi: q, SHIFT+1, ı, SHIFT+ı, i, ğ, CTRL+ALT+Enter,
  SHIFT+Tab, ses tuşu, ok tuşu, Esc ile vazgeçme.
- jw-config'in o andaki kopyası küçük dosyayı ve tema'nın kaydettiği dosyayı uyarısız yükledi (kopya geçici dizinde derlendi).

## Bilinen eksikler

- jelwindo altında **denenmedi**: sunucu henüz yok. hyprpaper değişiklikleri de gerçek hyprpaper ile çalıştırılmadı.
- Tuş yakalama Wayland'da ve kısayol durdurma (inhibit) gerçek bir pencere yöneticisinde denenmedi.
- Sunucu, Shift'li kısayolları Shift'siz keysym ile de eşleştirmeli (`base_keysym`); yoksa yakalanan `SUPER+SHIFT+1` çalışmaz.
- Fare düğmesi ve tekerlek yakalanmaz, elle yazılır (`SUPER+mouse:272`, `SUPER+wheel_up`).
- Girdilerin sırası arayüzden değiştirilemez. Renk seçicide saydamlık yok; `#rrggbbaa` değer yalnızca renk değiştirilirse kaybolur.
- `config.toml` sembolik bağsa ilk yazışta normal dosyaya dönüşür (tema'nın tüm hedeflerinde böyle).
- Bir arayüz koşusunda bir kez `gtk_widget_is_ancestor` uyarısı görüldü; yinelenemedi, nedeni bilinmiyor.

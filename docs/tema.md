# tema ↔ jelwindo

`tema` (`~/Projeler/tema`) jelwindo'nun hem tema hedefi hem ayar uygulamasıdır. Sözleşme: `MIMARI.md`, "Ayar dosyası".

## Ne eklendi

- **Jelwindo hedefi**: "Uygula" ve `tema --apply`, `[colors]` altına `active_border` (vurgu rengi) ve `inactive_border`
  (kart-hover rengi) yazar. Hyprland hedefiyle aynı roller; gradyanın ikinci rengi kullanılmaz. Bölüm yoksa oluşturulur,
  dosya yoksa hedef kapalı görünür. Yeniden yükleme komutu çalıştırılmaz.
- **Jelwindo sayfası** (`tema --page jelwindo`): general, scroll, colors, input, touchpad, cursor, `[[output]]`, `[[bind]]`, `[[rule]]`,
  env ve startup. Listelerde ekleme, düzenleme, silme var. Türkçe ve İngilizce.
- **Tuş yakalama**: "Yakala"ya basıp tuşlara basınca config yazımı üretilir.
- **"Pencere kenarlıkları" anahtarı** ("Genel" grubunun başında): kapatınca `border_size = 0`, açınca önceki kalınlık yazılır.
- `tema` zaten açıkken `tema --page <ad>` artık açık pencerede o sayfaya geçer (önceden sayfa isteği yok sayılıyordu).
- Sekme sayısı 6'yı geçince 1400 sp'den dar pencerede sekme adları simgenin altına iner; yoksa kısalıyorlardı.

- **Yana kayan yerleşim**: `layout = "scroll"`, `workspace_then_window`, `[scroll] column_width` (sayfada yüzde, dosyada oran) ve
  `cyclewidth` eylemi. Yerleşim `scroll` değilken `[scroll]` grubu devre dışıdır. `scroll.widths` boşlukla ayrılmış yüzdelerdir
  (`50 66.67 100`); geçersiz yazım kırmızı görünür ve kaydedilmez.
- **X11 programları**: `[xwayland]` `enabled` ve `path`.
- **Menü kaydı**: "Jelwindo Ayarları" (`io.github.tema.Tema.jelwindo.desktop`) doğrudan bu sayfayı açar. `tema --install` ya da
  arayüzün açılışı yazar, `tema --uninstall` siler.

## Nasıl çalışır

- Yol: `$XDG_CONFIG_HOME/jelwindo/config.toml`, yoksa `~/.config/...` (jw-config ile aynı).
- Sekme şu durumlardan birinde görünür: ayar dosyası var, `jelwindo` PATH'te, `XDG_CURRENT_DESKTOP` jelwindo, örnek ayar
  bulundu ya da sayfa `--page jelwindo` ile istendi.
- Dosya `toml_edit` ile değiştirilir. Yalnızca değişen değerler yazılır; yorumlar ve tanınmayan anahtarlar kalır. Dosyada
  olmayan ve varsayılana eşit alan eklenmez.
- Tanınmayan yerleşim listede olduğu gibi görünür. Türü yanlış bir değer satırın altında "Dosyadaki değer geçersiz: ..." diye yazar ve
  o satır değiştirilmedikçe dosyada durur. Ekranda yuvarlanan sayılar (ör. ölçek 1.3333) dokunulmadıkça yuvarlanmadan kalır.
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

## Kenarlık anahtarı

- Şemada yeni anahtar yok; dosyaya yalnızca `[general] border_size` yazılır, o da "Kaydet"e basınca.
- Anahtar ile "Kenarlık kalınlığı" satırı iki yönlü bağlıdır: kalınlık 0 olunca anahtar kapanır. Kapalıyken kalınlık satırı ve kenarlık
  renkleri devre dışı kalır. Gizlenmezler: gizlenince art arda "−" basışı alttaki satıra gidiyordu.
- Son sıfırdan büyük kalınlık sayfa açık kaldıkça hatırlanır (dosya dışarıdan değişse de); bilinmiyorsa 1. Mantık: `jelwindo_conf::BorderToggle`.
- "−" ile 3'ten 0'a inildiyse hatırlanan değer 1'dir (son görülen).

### jelwindo tarafı

- jw-config 0'ı kabul eder (`0..=50`). Döşenen, yüzen ve tam ekran pencerelerde 0 iken çizgi de ondan kalan boşluk da yok.
- **Düzeltilen sunucu hatası** (`crates/jelwindo/src/wm.rs`, `state.rs`): kalınlık çalışırken değişince yüzen pencerenin dikdörtgeni eski
  kenarlığı içermeye devam ediyordu; pencere kenara taşınınca eski kalınlığın iki katı kadar kayık duruyordu. Kurulu ikili bunu içermez,
  jelwindo'nun yeniden kurulup oturumun yeniden açılması gerekir. Anahtar eski ikiliyle de çalışır.
- Test: `cargo test -p jelwindo --test pencereler border_zero` (düzeltmeden önce düştü; CPU ve GPU ile geçti).
- 1.5 ölçekte GTK pencerelerinin sağ/alt kenarında, genişlik yarım piksele denk gelirse çok soluk 1 piksellik bir ton farkı kalabilir.
  Kenarlık açıkken de var; tam piksel dolduran `weston-simple-shm`'de yok.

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

- Gerçek ayarın kopyasıyla her alan tek tek (yalnızca bir satır değişmeli), sonuçlar `--check-config` için dizine yazılır:
  `TEMA_TEST_CONFIG=kopya.toml TEMA_TEST_OUT=dizin cargo test real_config -- --ignored`
- `cargo test`: 27 geçti, 0 kaldı, 1 elle çalıştırılan. `cargo build --release`: uyarısız.
- Kenarlık anahtarı, `scripts/test-env.sh` içinde headless jelwindo'da (1920x1200, ölçek 1.5) çalışan tema ile denendi: 3 → 0 → 3,
  her kayıtta canlı yenileme; döşenen, yüzen ve tam ekran görüntüleri piksel piksel bakıldı. Kalınlık satırı fare ile 0'a indirildi.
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

- jelwindo altında yalnızca kenarlık anahtarı ve kaydetme, headless denendi. hyprpaper değişiklikleri de gerçek hyprpaper ile çalıştırılmadı.
- Tuş yakalama Wayland'da ve kısayol durdurma (inhibit) gerçek bir pencere yöneticisinde denenmedi.
- Sunucu, Shift'li kısayolları Shift'siz keysym ile de eşleştirmeli (`base_keysym`); yoksa yakalanan `SUPER+SHIFT+1` çalışmaz.
- Fare düğmesi ve tekerlek yakalanmaz, elle yazılır (`SUPER+mouse:272`, `SUPER+wheel_up`).
- Girdilerin sırası arayüzden değiştirilemez. Renk seçicide saydamlık yok; `#rrggbbaa` değer yalnızca renk değiştirilirse kaybolur.
- `config.toml` sembolik bağsa ilk yazışta normal dosyaya dönüşür (tema'nın tüm hedeflerinde böyle).
- Bir arayüz koşusunda bir kez `gtk_widget_is_ancestor` uyarısı görüldü; yinelenemedi, nedeni bilinmiyor.

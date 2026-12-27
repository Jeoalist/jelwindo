# jw-config: ayar dosyası

Ayarlar tek bir TOML dosyasındadır: `$XDG_CONFIG_HOME/jelwindo/config.toml` (tanımlı değilse
`~/.config/jelwindo/config.toml`). Dosya yoksa depodaki `config.example.toml` oraya yazılır.

- **Hatalı değer** (yanlış tür, aralık dışı sayı, bilinmeyen eylem) satır numaralı uyarı verir; o ayar varsayılana döner ya
  da sınıra çekilir, gerisi uygulanır. Bilinmeyen anahtar da yalnızca uyarıdır.
- **Sözdizimi hatasında** dosyanın hiçbiri uygulanmaz; önceki ayar yürürlükte kalır.

## Anahtarlar

### `[general]`

| Anahtar | Varsayılan | Geçerli değerler | Açıklama |
|---|---|---|---|
| `gaps_in` | `1` | 0..200 | Her pencerenin çevresindeki boşluk; iki pencere arasında bunun iki katı kalır |
| `gaps_out` | `10` | 0..500 | Ekran kenarındaki boşluk |
| `border_size` | `1` | 0..50 | Pencere kenarlığının kalınlığı |
| `layout` | `"dwindle"` | `"dwindle"`, `"master"`, `"scroll"` | Döşeme düzeni. Örnek dosya `"scroll"` yazar; anahtar hiç yoksa `"dwindle"` |
| `workspaces` | `10` | 1..100 | Çalışma alanı sayısı |
| `focus_follows_mouse` | `true` | `true`, `false` | Odak fareyi izler |
| `workspace_then_window` | `true` | `true`, `false` | Alan rakamından sonra, SUPER bırakılmadan basılan rakam pencere seçer (aşağıda) |
| `background` | `"#1e2326"` | renk | Duvar kağıdı yokken arka plan |

**`workspace_then_window`:** SUPER+2 hemen 2. alana geçer. SUPER basılı kalırken gelen her rakam o alanın n'inci penceresini seçer:
SUPER+2, 4 = 2. alanın 4. penceresi. 0, onuncudur.

- Numarası (`1`..) yazılı `workspace` bağları için, bağda en az bir değiştirici varken geçerlidir; her düzende ve zaten açık olan alanda da çalışır.
- Sıra: döşenen pencereler soldan sağa, aynı hizadakiler yukarıdan aşağı; sonra aynı kuralla yüzenler.
- Dizi; değiştirici bırakılınca, başka bir bağ çalışınca, alan başka yoldan (IPC, çubuk, öteki ekran) değişince, oturum
  kilitlenince ya da bu ayar kapatılınca biter; sonraki rakam olağan kısayoldur. Olmayan numara hiçbir şey yapmaz ve diziyi bitirmez.
- Bu arada başka alana rakamla geçmek için SUPER bırakılıp yeniden basılır. Tuş tekrarı pencere seçmez, dizideki rakamlar istemciye gitmez.
- Alanda tam ekran pencere varken döşenen başka bir pencere seçilirse tam ekran kapanır; yüzen seçilirse onun üstünde görünür.

### `[scroll]`

Yalnızca `layout = "scroll"` iken. Davranış: `docs/layout.md`.

| Anahtar | Varsayılan | Geçerli değerler | Açıklama |
|---|---|---|---|
| `column_width` | `0.6667` | 0.1..1.0 | Yeni sütunun, kullanılabilir genişliğe oranı. Tek pencere hep alanı kaplar |
| `widths` | `[0.5, 0.6667, 1.0]` | 0.1..1.0 sayıları | `cyclewidth` bunları sırayla uygular; hatalı öğe atlanır |

### `[colors]`

| Anahtar | Varsayılan | Açıklama |
|---|---|---|
| `active_border` | `"#a7c080"` | Odaktaki pencerenin kenarlığı |
| `inactive_border` | `"#374145"` | Öteki pencerelerin kenarlığı |

Renkler `#rgb`, `#rrggbb` veya `#rrggbbaa` (sonda saydamlık) biçimindedir. Bu bölümü tema uygulaması yazar.

### `[input]`

| Anahtar | Varsayılan | Geçerli değerler | Açıklama |
|---|---|---|---|
| `kb_layout` | `"tr"` | XKB düzeni | Birden çoksa virgülle: `"us,tr"` |
| `kb_variant` | `""` | XKB varyantı | Örneğin `"f"` |
| `kb_options` | `""` | XKB seçenekleri | Örneğin `"grp:alt_shift_toggle"` |
| `repeat_rate` | `25` | 0..1000 | Saniyedeki tuş tekrarı; 0 kapatır |
| `repeat_delay` | `600` | 1..10000 | Tekrar başlayana kadar ms |
| `sensitivity` | `0.0` | -1.0..1.0 | İmleç hızı |
| `natural_scroll` | `false` | `true`, `false` | Fare tekerleği yönünü ters çevirir |

### `[input.touchpad]`

| Anahtar | Varsayılan | Geçerli değerler | Açıklama |
|---|---|---|---|
| `natural_scroll` | `false` | `true`, `false` | Dokunmatik yüzeyde ters kaydırma |
| `tap` | `true` | `true`, `false` | Dokunarak tıklama |
| `scroll_factor` | `1.0` | 0.05..20 | Kaydırma hızı çarpanı |
| `disable_while_typing` | `true` | `true`, `false` | Yazarken dokunmatik yüzeyi yok say |
| `workspace_swipe` | `true` | `true`, `false` | Üç parmak yatay kaydırmayla çalışma alanı değiştir |

### `[cursor]`

| Anahtar | Varsayılan | Geçerli değerler | Açıklama |
|---|---|---|---|
| `theme` | `"default"` | Xcursor tema adı | |
| `size` | `24` | 8..256 | Mantıksal piksel |

### `[xwayland]`

X11 programları (Steam, eski oyunlar) için. `xwayland-satellite` ve `Xwayland` kurulu değilse günlüğe tek satır yazılır, `DISPLAY`
tanımlanmaz, başka hiçbir şey değişmez.

| Anahtar | Varsayılan | Geçerli değerler | Açıklama |
|---|---|---|---|
| `enabled` | `true` | `true`, `false` | Değişikliği **sonraki oturumda** geçerli olur |
| `path` | `"xwayland-satellite"` | `PATH`'te aranan ad ya da yol (`~` açılır) | Açılışta bakılır; sonradan değişirse satellite'in bir sonraki başlayışında kullanılır |

X11 pencerelerinde `[[rule]]`'daki `app_id`, pencerenin WM_CLASS sınıfıdır (ör. `steam_app_3224770`).

### `[[output]]`

Her ekran için bir blok yazılabilir. Önce adı tam uyan ilk blok, yoksa ilk `"*"` bloğu kullanılır.

| Anahtar | Varsayılan | Geçerli değerler | Açıklama |
|---|---|---|---|
| `name` | `"*"` | `"*"` veya `"eDP-2"` gibi | Ekranın bağlayıcı adı |
| `mode` | `"preferred"` | `"preferred"`, `"1920x1200"`, `"1920x1200@144"` | Hz yazılmazsa en yükseği |
| `scale` | `0` | 0 veya 0.5..4 | 0 = otomatik |
| `position` | `"auto"` | `"auto"`, `"0x0"`, `"-1920x0"` | Ekranın sol üst köşesi |

### `[env]`

`AD = "değer"` satırları başlatılan programlara ortam değişkeni olarak geçer. Sayı ve `true`/`false` de yazılabilir. Baştaki
`~` ile değerin herhangi bir yerindeki `$HOME` ve `${HOME}` açılır; başka değişkenler açılmaz.

### `[startup]`

| Anahtar | Varsayılan | Açıklama |
|---|---|---|
| `commands` | `[]` | Açılışta sırayla başlatılan komutlar. `sh -c` ile çalışır; `~`, `$HOME` ve borular kullanılabilir |

### `[[bind]]`

| Anahtar | Varsayılan | Açıklama |
|---|---|---|
| `key` | zorunlu | Değiştiriciler ve tuş, `+` ile: `"SUPER+SHIFT+Q"` |
| `action` | zorunlu | Aşağıdaki eylemlerden biri |
| `arg` | `""` | Eylemin değeri; çalışma alanı için tırnaksız sayı da olur |
| `repeat` | `false` | Tuş basılı tutulurken yinele |
| `locked` | `false` | Ekran kilitliyken de çalış |

Değiştiriciler: `SUPER`, `SHIFT`, `CTRL`, `ALT`. `WIN`, `LOGO`, `MOD4`, `CONTROL` ve `MOD1` da kabul edilir. Büyük/küçük harf fark etmez.

Tuş şunlardan biridir:

- XKB keysym adı: `Q`, `Left`, `Return`, `comma`, `idotless`, `XF86AudioMute`. Artı tuşu `plus`'tır.
- Sayısal tuş takımı: Num Lock açıkken `KP_1`, kapalıyken `KP_End` gibi (1-9, 0 sırasıyla `KP_End`, `KP_Down`, `KP_Next`, `KP_Left`,
  `KP_Begin`, `KP_Right`, `KP_Home`, `KP_Up`, `KP_Prior`, `KP_Insert`). Bağ yalnızca adı geçen durumda çalışır.
- `code:N`: XKB tuş kodu, yani evdev kodu + 8. Hyprland'daki numaralarla aynıdır. Türkçe Q'da `code:31` ı, `code:48` i tuşudur.
- `mouse:272` sol, `mouse:273` sağ, `mouse:274` orta düğme.
- `wheel_up`, `wheel_down`: tekerleğin fiziksel yönü (yukarı = ileri). Hyprland'daki `mouse_down`, `wheel_up`'a karşılık gelir.

| `action` | `arg` | Ne yapar |
|---|---|---|
| `exec` | komut | Komutu `sh -c` ile çalıştırır |
| `close` | | Etkin pencereyi kapatır |
| `quit` | | jelwindo'dan çıkar |
| `float` | | Yüzen / döşenmiş arasında geçirir |
| `fullscreen` | | Tam ekranı açıp kapatır |
| `togglesplit` | | Bölünmeyi yan yana / üst üste çevirir |
| `cyclewidth` | | `scroll` düzeninde sütunu `scroll.widths`'teki sıradaki genişliğe getirir; öteki düzenlerde bir şey yapmaz |
| `pseudo` | | Pencereyi hücresinde kendi boyutunda tutar |
| `focus` | `left` `right` `up` `down` | Odağı o yöndeki pencereye verir |
| `movewindow` | `left` `right` `up` `down` | Pencereyi o yöndekiyle değiştirir |
| `workspace` | `1`..`workspaces`, `+1`, `-1`, `e+1`, `e-1` | Çalışma alanına geçer; `e` yalnızca var olanlar arasında gezer |
| `movetoworkspace` | aynı | Etkin pencereyi taşır |
| `togglespecial` | ad (boşsa `special`) | Özel çalışma alanını gösterir / gizler. Olağan bir alana geçmek de gizler (Hyprland'da açık kalır) |
| `movetospecial` | ad (boşsa `special`) | Pencereyi özel alana taşır |
| `movemouse`, `resizemouse` | | Fareyle taşır / boyutlandırır; yalnızca `mouse:N` ile. Yüzen pencere ayrıca kenarından ya da köşesinden sol tuşla çekilerek boyutlandırılır; bunun için bağ gerekmez |
| `reload` | | Ayarı yeniden okur |

Aynı tuşa birden çok `[[bind]]` verilirse hepsi sırayla çalışır. Bir tuş
basışında `action` ve `arg` değeri aynı olan bağlardan yalnızca biri çalışır.

Hatalı bir `[[bind]]` atlanır ve uyarı verir; öteki bağlar etkilenmez.

### `[[rule]]`

| Anahtar | Varsayılan | Geçerli değerler | Açıklama |
|---|---|---|---|
| `app_id` | `""` | desen | Boşsa bakılmaz |
| `title` | `""` | desen | Boşsa bakılmaz; ikisi de yazılırsa ikisi de uymalı |
| `opacity` | `1.0` | 0.0..1.0 | Saydamlık |
| `float` | `false` | `true`, `false` | Yüzen açılır |
| `pin` | `false` | `true`, `false` | Her çalışma alanında, üstte durur |
| `border` | `true` | `true`, `false` | Kenarlık çizilir |
| `fullscreen` | `false` | `true`, `false` | Tam ekran açılır |
| `workspace` | `0` | 0..`workspaces` | Bu alanda açılır; 0 = etkin alan |

Desende yalnızca `^` (baş), `$` (son), `.*` (herhangi bir metin) ve `\.` gibi kaçışlar vardır. `^` ve `$` yoksa metin içinde
aranır: `code`, `vscode`'a da uyar, `^code$` uymaz. Ters bölü içeren deseni tek tırnakla yazın: `'^org\.gnome\..*'`.

Bir pencereye birden çok kural uyarsa birleşirler: `float`, `pin`, `fullscreen` birinde açıksa açık; `border` birinde kapalıysa
kapalı; `opacity` ve `workspace` için varsayılandan farklı son değer geçerlidir. İki deseni de boş kural atlanır.

## Geliştirici için

```rust
Config::load(&Path) -> Result<(Config, Vec<Warning>), LoadError>      // LoadError::{Io, Syntax{line, msg}}
Config::load_or_create(&Path)                                         // yoksa DEFAULT_CONFIG yazar; var olanı ezmez
Config::parse(&str), Config::builtin(), Config::default(), Config::default_path()
cfg.output_for("eDP-2") -> Option<&Output>;  cfg.rules_for(app_id, title) -> Applied
dedupe_binds(uyan_bağlar) -> Vec<&Bind>;     Color::premultiplied();  toml::parse(&str)
```

### Sunucunun uyması gerekenler

1. **Yinelenen eylemi ele.** Türkçe klavyede SUPER+i basışı örnek dosyadaki `i`, `I`, `Iabovedot` ve `code:48` bağlarının dördüne birden
   uyar. Komut aç/kapa yaptığı için iki kez çalışırsa kendini iptal eder. Tek bir basışa uyan bağların **hepsi** önce toplanmalı,
   `dedupe_binds` ile süzülmeli, sonra çalıştırılmalıdır. Karşılaştırma tipli `Action` üzerindendir (eylem + arg); farklı eylemler
   (`SUPER+F`) korunur. Tekrar (repeat) olayları ayrı birer basış sayılır.
2. **Keysym eşleştirme.** `Mods` bitleri `jw_xkb::ModMask` ile aynıdır. `TriggerKey::Keysym(ad)`, `keysym_from_name` ile çözülüp
   `to_lower` alınmış hali `to_lower(state.base_keysym(kod))` ile karşılaştırılmalıdır. Böylece `SUPER+SHIFT+1` ve `SUPER+Q` beklendiği gibi
   çalışır. `Code(n)` için evdev kodu `n - 8`'dir.
3. **Keysym adını jw-config denetlemez** (jw-xkb'ye bağımlı değildir). Çözülemeyen ad için sunucu, `Bind::line` ile uyarı vermelidir.
4. Açılışta dosya bozuksa eski ayar olmadığından `Config::builtin()` kullanılmalıdır.
5. Komut metinlerindeki `~` ve `$HOME` açılmaz; bunu `sh -c` yapar. `env` değerleri açılmış gelir.

### Tasarım kararları

- `Config::default()` boş dosyanın karşılığıdır: kısayol ve ekran bloğu yoktur. `builtin()` ise örnek dosyadır.
- Ayrıştırıcı TOML 1.0'ı tarih/saat dışında karşılar; iç içelik 64 düzeyle sınırlıdır.
- Hyprland'dan taşınamayanlar: kenarlık renk geçişi, `hyprland-run` konumu, maximize bastırma, XWayland sürükleme kuralı, `epic-mouse-v1` aygıt ayarı.

### Sözleşmeden sapmalar

- `Config::load`, `(Config, Vec<Warning>)` yerine `Result<(Config, Vec<Warning>), LoadError>` döner. Sözleşme metni sözdizimi hatasında
  `Err` istediği için imza buna göre düzeltildi.

### Bilinen eksikler

- Tarih/saat değerleri sözdizimi hatası sayılır.
- `[env]` içinde yalnızca `HOME` açılır.

### Testler

`cargo test -p jw-config`: 15 test geçti. Kapsam: örnek dosyanın uyarısız yüklenmesi, satır numaraları, 60.000 rastgele ve 1.500 bozulmuş dosya
(panik yok), eşleştiricinin geri izlemeli bir uygulamayla 200.000 karşılaştırması.

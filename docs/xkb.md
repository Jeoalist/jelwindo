# jw-xkb: klavye düzeni ve durumu

Derlenmiş XKB keymap metnini ayrıştırır; basılan tuşlardan keysym, değiştirici maskeleri ve LED durumunu hesaplar. libxkbcommon'a bağlanmaz.

## Genel API

```rust
Keymap::from_names(layout, variant, options) -> Result<Keymap, String>
Keymap::from_names_or_embedded(..) -> (Keymap, Option<String>)   // hata varsa gömülü tr/us + kullanıcıya gösterilecek neden
Keymap::from_text(&str) -> Result<Keymap, String>
keymap.text() -> &str;  keymap.repeats(evdev) -> bool
State::new(&Keymap)
state.key(evdev, basıldı) -> bool                                // true: wl_keyboard.modifiers gönder
state.mods() -> Mods { depressed, latched, locked, group }       // olayın alanlarına aynen yazılır
state.keysym(evdev), state.base_keysym(evdev) -> u32             // 0 = sembol yok
state.active(ModMask), state.mod_mask() -> ModMask, state.leds() -> Leds { caps, num, scroll }
state.set_locked(maske)                                          // keymap değişince Caps/Num Lock'u taşır
keysym_from_name, keysym_name, keysym_to_char, to_lower, to_upper, repeats(evdev)
```

Tuş kodları evdev'dir; XKB kodu = evdev + 8.

## Kullanım kuralları

- Bir basışın keysym'i `key()` çağrılmadan **önce** sorulur. Aksi halde latch edilmiş değiştirici o tuşa uygulanmaz.
- Keymap metni istemciye sondaki NUL ile gönderilir; `text()` NUL içermez.
- `mod_mask()` Caps/Num Lock'u ve AltGr'yi içermez, kısayol karşılaştırmasında doğrudan kullanılabilir.
- `keysym_from_name` önce birebir arar, bulamazsa büyük/küçük harfe bakmaz (`left` → `Left`).
- `from_names` gömülü olmayan düzenlerde `xkbcli`'yi en çok 3 saniye bekler (eski sürümde ikinci deneme yapılır); ayar yenilenirken yalnızca klavye ayarı değiştiyse çağrılmalıdır.

## Tasarım kararları

- `tr` ve `us` (varyant ve seçenek boşken) `crates/xkb/data/` içinde gömülüdür. Ötekiler için `xkbcli compile-keymap` çalıştırılır.
- Metin `--format v1` ile üretilir. Kurulu xkbcli 1.13 varsayılan olarak V1 istemcilerin okuyamayacağı `Hyper=0x4000` bildirimleri yazıyor.
- Durum, libxkbcommon'ın "filtre" modelini izler: basılı her değiştirici tuş, bırakılınca geri alacağı işi kendisi tutar.
- Tipi yazılmamış tuşların tipi (ALPHABETIC, FOUR_LEVEL...) libxkbcommon'daki kurallarla sembollerden seçilir.

Verileri yenilemek için:

```sh
python3 crates/xkb/tools/gen_keysyms.py > crates/xkb/src/keysyms.rs
xkbcli compile-keymap --format v1 --layout tr > crates/xkb/data/tr.xkb    # us için de aynısı
```

`data/` değişirse testteki özet değerleri de libxkbcommon ile yeniden hesaplanmalıdır.

## Doğrulama

Karşılaştırma, libxkbcommon 1.13.2'ye bağlanan ve depoya girmeyen küçük C programlarıyla yapıldı. İki tarafa aynı tuş olayları verildi.

| Girdi | Karşılaştırma | Fark |
|---|---|---|
| tr: 702 tuş x 256 değiştirici birleşimi | 181.951 | 0 |
| us: aynı | 181.951 | 0 |
| tr ve us: 300 rastgele dizi x 120 olay (maske, grup, LED, bütün keysym'ler), her biri | 1.721.803 | 0 |
| us+tr+de ve latch/grup eylemli iki yapay keymap | 5.711.262 | 0 |
| `xkbcli list`'teki 600 düzen/varyant, rastgele seçeneklerle | 119.989.200 | 113 |
| Keysym adı ve ad → değer | 1.465.889 | 0 |
| `to_upper` / `to_lower` / `keysym_to_char`, her biri | 1.465.889 | 47 / 20 / 14 |

113 farkın tamamı `ie(UnicodeExpert)` düzenindeki `ʀ` harfinin Caps Lock ile büyütülmesidir: Rust'ın Unicode tablosu libxkbcommon'dakinden yenidir.
Tablo karşılaştırmasında `to_upper` 47, `to_lower` 20, `keysym_to_char` 14 keysym'de ayrılır: yeni Unicode harfleri, Yunanca başlık
harfleri (`ᾀ`), `XF86Numeric0..9` ve açılı ayraçlar.

`cargo test -p jw-xkb`: 9 test geçti. tr/us birleşim taramasının libxkbcommon ile hesaplanmış özeti testte durur; sonraki değişiklikler buna karşı
sınanır. Bozulmuş 400 keymap ile panik denemesi de yapılır.

## Sözleşmeden sapmalar

Yok; imzalar aynıdır. Gömülü düzene düşme `from_names`'te değil, eklenen `from_names_or_embedded`'dadır: `from_names` hatayı `Err` ile bildirir.

## Bilinen eksikler

- Compose ve ölü tuşlar işlenmez; Wayland'de bunu istemci yapar.
- Bir düzeyde birden çok sembol varsa `keysym` 0 döner (`xkb_state_key_get_one_sym` gibi).
- XKB V2'ye özgü eylem bayrakları (`unlockOnPress` gibi) yok sayılır.
- Serbest `repeats(evdev)` işlevi keymap'i bilmez; tr'de 84, 195 ve 584 kodlarında kesin yanıttan ayrılır. `Keymap::repeats` kesindir.

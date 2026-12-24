# Hata avı

Dal: `hata-avi`, temel: `25dcdf6`. Her düzeltme ayrı commit'tir ve sınamasıyla birlikte gelir. Bütün denemeler
`scripts/test-env.sh` içinde, headless (biri iç içe) sunucuya karşı yapıldı; canlı oturuma dokunulmadı, hiçbir şey kurulmadı.

Sınamalar, `scripts/test.sh -j 4`: önce 432 geçti, 0 düştü, 2 yok sayıldı; sonra 450 geçti, 0 düştü, 2 yok sayıldı.
Önceden var olan düşen sınama yoktu.

## Kanıtlanan ve düzeltilenler

Süreler sınama derlemesindendir; "release" yazanlar eski kodun `--release` derlemesinde de denendi.
Yeniden üretmek için ilgili sınamayı eski `crates/jelwindo/src` ile çalıştırmak yeter. Sınamalar aksi yazmıyorsa
`crates/jelwindo/tests/kotu_istemciler.rs` içindedir.

| # | Önem | Hata | Commit |
|---|---|---|---|
| 1 | Kritik | Derin alt yüzey zinciri oturumu düşürüyor | `b0fef18` |
| 2 | Yüksek (günlük kullanım) | Ölen istemcinin penceresi ekranda kalıyor | `181f199` |
| 3 | Yüksek | Bir istemci panoyla odaktaki programı düşürebiliyor | `abd8cb8` |
| 4 | Yüksek | On binlerce pencere/popup oturumu saniyelerce donduruyor | `10dab0d` |
| 5 | Orta | Ölçek, kip ya da konum değişince ekran tamponları sızıyor | `1510e94` |
| 6 | Orta | Reddedilen commit'in tamponu sızıyor | `ddad122` |
| 7 | Düşük | Yok edilen alt yüzeyin frame ve sunum nesneleri sızıyor | `5828633` |
| 8 | Düşük | Dev tamponlu imleç her commit'te sunucuyu tutuyor | `52c717c` |
| 9 | Düşük | Uç konumlar sahne hesabını taşırıyor | `f225351` |

1. **Derin alt yüzey zinciri.** Eşzamanlı alt yüzeyler kök commit'inde özyinelemeyle uygulanır, derinliği istemci seçerdi.
   60 bin katlık zincir yığını taşırdı ve sunucu SIGABRT ile öldü (release'te de). 64'ten uzun zincirde halka denetimi de
   atlanıyordu. Artık 64 kattan derini `bad_parent` hatasıdır. Sınama: `deep_subsurface_chains`.
2. **Ölen istemcinin penceresi.** Kopan istemci döngünün en sonunda toplanıyor, yerleşim ise bir sonraki olayı bekliyordu.
   Odakta olmayan bir pencerenin programı çöker ya da pencereyi kapatmadan çıkarsa kalan pencereler fare oynayana dek
   (sınamada 1,5 sn bekledik, hiç olmadı) büyümüyordu. Kötü niyet gerekmez. Artık toplama biter bitmez yeniden yerleştirilir.
   Sınama: `pencereler.rs`, `survivors_are_laid_out_as_soon_as_a_client_dies`.
3. **Pano.** Seçimin tür listesi odaktaki istemciye sorulmadan gider. 400 tane 60 KB'lık tür, 4 MB'lık "okumuyor"
   sınırını aşırıp suçsuz istemciyi kopardı (release'te de). Tür listesi 32 KB ile sınırlandı ve seçim döngüde bir kez
   duyuruluyor. Sınama: `pano.rs`, `huge_or_rapid_selections_do_not_disconnect_the_focused_client`.
4. **Pencere, popup, katman, boşta nesneleri.** Listeleri baştan sona taranıyor. 40 bin popup'ı yıkmak 7,2 sn (release'te bir
   denemede 17,3 sn), 40 bin pencere 8,5 sn, 60 bin boşta bildirimi 3,3 sn dondurdu; 20 bin katman IPC yanıtını 0,9 sn'ye
   çıkardı. İstemci başına her türden en çok 1024; aşan istemci `no_memory` ile koparılır. Boşta engeli ölçülmeden, aynı
   desende olduğu için eklendi. Sınama: `too_many_windows_popups_layers_and_idle_objects`.
5. **Ekran tamponları.** `sync_outputs` eski tamponları arka uca bildirmeden unutuyordu. İç içe sunucuda ölçeği dört kez
   değiştirip geri almak dıştaki sunucuda tutulan dmabuf fd'lerini 25'ten 73'e çıkardı. Aynı yol KMS'te de kullanılıyor;
   KMS'te ölçülmedi. Sınama (yalnızca GPU turunda): `output_changes_do_not_leak_framebuffers`.
6. **Reddedilen commit.** configure onaylanmadan verilen tampon kilitlenip bırakılmıyordu; istemci gittikten sonra bile
   eşlemesi kalıyordu (20 istemci, 20 eşleme). Sınama: `rejected_commit_does_not_leak_its_buffer`.
7. **Saklı frame nesneleri.** Uygulanmadan yok edilen alt yüzeyin callback'i için `delete_id`, sunum isteği için `discarded`
   gitmiyordu. Sınama: `destroyed_subsurface_releases_its_cached_callbacks`.
8. **Dev imleç.** 16384x4096 tamponu 16x16'ya küçültmek commit başına 170-300 ms (release'te 138 ms) sürüyordu. Kenarı
   2048'i aşan tamponda varsayılan ok gösterilir. Fare odağı gerekir. Sınama: `huge_cursor_buffer_is_not_resampled`.
9. **Uç konumlar.** `i32` ucundaki alt yüzey ve imleç konumları sınama derlemesinde panik yapıyordu. Release'te taşma
   sessizdir, aynı denemeler sunucuyu düşürmedi. Konumlar ±2^20 ile sınırlandı. Sınama: `extreme_surface_offsets`.

## Rastgele sınama

Düzeltmelerden sonra protokolü bilen rastgele üç istemci ile IPC ve sahte girdi birlikte çalıştırıldı: 970 tohum, yaklaşık
8,7 milyon istek (700 tohum CPU, 150 tohum oturum kilidiyle, 120 tohum GPU çizimiyle; üç yerleşim, bir ve iki ekran, ölçek
1 ve 1,5). Çökme, panik ya da istemciler gidince kalan shm eşlemesi çıkmadı. dmabuf ve GPU'ya özgü istekler kapsam dışıydı.
Bu araç depoya eklenmedi.

Boşta uyanma: tek pencereyle 10 sn'de 1 bağlam değişimi, ölçülebilir işlemci süresi yok.

## Kanıtlanmamış şüpheler (düzeltilmedi)

- **fd tükenmesi.** IPC `accept` hatasında (EMFILE) beklemeden dönüyor; seviye tetiklemeli epoll işlemciyi boşa döndürebilir.
  Wayland tarafında bunun önlemi var. Bu makinede sınır 524288 fd, ulaşmak zor.
- **Eşleme sınırı.** `vm.max_map_count` dolarsa SIGBUS işleyicisi de eşleme yapamaz ve süreç ölür. Bu makinede sınır 1048576;
  70 bin havuzla sorun çıkmadı. Sınırı 65530 olan çekirdekte tek istemci yetebilir.
- **Havuz açmak giderek yavaşlıyor.** `Slot::acquire` baştan arar: 7 bin havuzdan sonra 1000 yenisi 61 ms sürdü.
- **Çok kardeşli alt yüzey.** 60 bin kardeşi olan kökün her commit'i yaklaşık 9 ms sürüyor.
- **KMS taraması.** `kms.rs` `scan()` çıktı listesini boşalttıktan sonra `props(...)?` ile erken dönebilir; o anda çıktılar kaybolur.
- **Ekran numarası.** `presented()` çıktıyı sıra numarasıyla bulur. Takma-çıkarmayla aynı turda gelen eski olay yanlış ekrana
  yazılabilir.
- **Takılan kare.** Bir çıktı `Shown::Busy` dönerse yeniden denemeyi garantileyen zamanlayıcı görülmedi.
- **Popup yıkımı.** Üst yüzeyi olmayan bir popup varken ölü bir popup'ı yok etmek yanlışlıkla `not_the_topmost_popup` verebilir.
- **Donmuş program.** Uzun süre okumayan suçsuz bir istemci, başka birinin seçim yağmuruyla hâlâ 4 MB sınırına ulaşabilir;
  3. düzeltme bunu yalnızca çok zorlaştırır.

## Bakılmayanlar

- Gerçek donanım: KMS çizimi, ekran takıp çıkarma, VT geçişi, uyku, touchpad ve logind. `kms.rs`, `drm.rs`, `logind.rs` ve
  `evdev.rs` kısmen okundu; `touchpad.rs` ve `dbus.rs` okunmadı.
- dmabuf ile kötü niyetli GPU tamponları. `gpu` crate'inden yalnızca içe aktarma ve yükleme kodu okundu.
- `layout`, `config`, `xkb`, `jelpaper`, `jeshot` ve IPC'nin Lua/dispatch ayrıştırıcısı ayrıca incelenmedi.
- Günlerce süren çalışmada sızıntı.

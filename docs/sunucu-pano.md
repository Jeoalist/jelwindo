# Sunucu: pano ve sürükle-bırak (`crates/jelwindo/src/data.rs`)

Normal pano, birincil seçim (orta tuşla yapıştırma), pano yöneticileri için veri denetimi ve sürükle-bırak.

| Arayüz | Sürüm | Kim kullanır |
|---|---|---|
| `wl_data_device_manager` | 3 | uygulamalar: kopyala/yapıştır, sürükle-bırak |
| `zwp_primary_selection_device_manager_v1` | 1 | seçince kopyalama |
| `ext_data_control_manager_v1` | 1 | `wl-copy`, `wl-paste`, pano geçmişi araçları |
| `zwlr_data_control_manager_v1` | 2 | aynısının eski hali |

## Nasıl çalışır

- Veri sunucudan **geçmez**. Yapıştıran uygulama bir boru ucu verir, sunucu bunu kopyalayan uygulamaya iletip kendi
  ucunu kapatır. Sunucu hiçbir okuma/yazma beklemez.
- Dört protokol aynı `Source`/`Offer` yapısını paylaşır, aralarındaki fark `Kind`'dadır. Ortak kullanılan istek/olay
  numaralarının gerçekten aynı olduğunu `shared_opcodes_agree` testi tablolardan denetler.
- Teklif kaynağı kimliğiyle tutar. Kaynak ölmüşse `receive` boruyu yalnızca kapatır, alıcı EOF görür.
- Seçim, klavye odağındaki istemciye ve bütün veri denetimi aygıtlarına duyurulur. Odak başka istemciye geçince yeni
  teklif açılır (`wl_keyboard.enter`'dan önce).
- Kopyalayan program kapanırsa seçim boşalır. Kalıcılık için pano yöneticisi gerekir.

## `seat.rs` / `input.rs` / `render.rs` için işlevler (`Server` üzerinde)

| İşlev | Ne zaman |
|---|---|
| `data_focus(Option<Cid>)` | klavye odağındaki istemci değişti |
| `drag_active()` | doğruysa işaretçi olayları aşağıdakilere gider, `wl_pointer`'a değil |
| `drag_motion(time, Option<(Sid, x, y)>)` | imleç hareketi ve altındaki yüzey |
| `drag_drop(time)` | son düğme bırakıldı |
| `drag_cancel()` | Escape, ekran kilidi, oturumun duraklaması |
| `drag_icon()` | simge yüzeyi ve imlece göre konumu |
| `data_surface_gone(Sid)` | bir yüzey öldü |

Buradan `seat.rs`'te çağrılan: `ptr_drag_begin(istemci, yüzey, seri) -> bool`.

## Kararlar

- **Seri numarası:** `set_selection`, seri numarası o istemciye verilmişse **ya da** istemci odaktaysa kabul edilir. Araç
  takımları eski seri numarası gönderebildiği için yalnızca numaraya bakmak kopyalamayı sessizce bozardı. Reddedilen
  kaynak `cancelled` alır.
- **Okumayan kaynak:** Kaynağın soketinde 4 KiB birikmişse yeni yapıştırma isteği düşürülür. Sınır, bağlantı başına 256 fd
  sınırının altında kalacak biçimde seçildi: yoksa istek yağdıran bir uygulama başkasının bağlantısını düşürebilirdi.
- **Eylem seçimi:** Alıcının tercihi, yoksa kopyala > taşı > sor. v3 öncesi taraflar için kopyalama varsayılır.
- **Bırakma:** Alıcı bir tür kabul etmiş ve eylem seçilmişse `drop`, ardından `leave` gönderilir. Sonuç kaynağa bir kez
  bildirilir. v3 öncesi alıcıda teklifin yok edilmesi "bitti" sayılır.
- **Ölen hedef yüzeye** `leave` gönderilmez. Başlatan yüzey (ör. kapanan menü) ölse de kaynaklı sürükleme sürer.
- Kaynak başına en çok 512 veri türü tutulur.

## Bilinen eksikler

- Sürüklerken Ctrl/Shift ile kopyala/taşı değiştirmeyi sunucu yapmaz; alıcı uygulamanın tercihi geçerlidir.
- Dokunmatik ekranla sürükleme ve `xdg-toplevel-drag` (sekmeyi pencereden koparma) yok.
- Alıcı, duyurulmamış bir tür isterse istek yine de kaynağa iletilir.

## Test

Çalıştırılan (23 Aralık 2026):

- `cargo test -p jelwindo --lib data::`: 4 birim testi geçti.
- `cargo test -p jelwindo --test pano`: 5 uçtan uca test geçti, art arda 15 çalıştırmada da kararlı. Kapsam: odakla teklif
  yenileme, odak dışı istemcinin reddi, ölen kaynak, iki istemci arasında sürükle-bırak ve aktarım, kabul edilmeyen
  bırakma, Escape, sürükleme sırasında ölen kaynak ve kapanan hedef, protokol ihlali.
- `scripts/test-env.sh` içinde headless sunucuda gerçek `wl-copy`/`wl-paste`, normal ve `--primary`: Türkçe metin ve 3 MB
  ikili veri bayt bayt aynı; iki seçim birbirinden bağımsız; `--clear`, `--watch` ve öldürülen kaynak doğru.
- Durdurulmuş (SIGSTOP) kaynağa 400 yapıştırma isteği: sunucu ayakta kaldı, fazlası düşürüldü, kaynak sürdürülünce pano
  yeniden çalıştı.

**Denenmeyen:** gerçek GTK/Qt uygulamaları arasında kopyalama ve sürükle-bırak, sürükleme simgesinin görüntüsü, wlr veri
denetimi (`wl-clipboard` ext sürümünü seçiyor).

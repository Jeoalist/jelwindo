# jw-gpu

GLES ile bileştirme: varsayılan çizim yolu. `jw_render::Canvas` ile aynı işlemler (dolgu, çerçeve, dönüşümlü ve
ölçekli görüntü), ama sonucu taranabilir bir GBM tamponuna GPU çizer. Sürücü kitaplıkları (`libgbm.so.1`,
`libEGL.so.1`, `libGLESv2.so.2`) çalışma anında `dlopen` ile yüklenir, link edilmez. Biri eksikse, GPU
açılamazsa ya da sürücü yazılım çizicisiyse (llvmpipe) `Gpu::open` `Err` döner ve sunucu `jw-render`'a düşer.

## API

```rust
Gpu::open(drm_fd: Option<RawFd>, render_node: Option<&Path>) -> Result<Gpu, String>
Gpu::{device_id, texture_formats, create_target, import_dmabuf, upload, frame, is_lost}     // sözleşmedeki imzalar
Gpu::describe(&self) -> String                                                   // günlük için sürücü ve özellikler
Texture::{size() -> (i32, i32), has_alpha() -> bool}
Target::dmabuf(&self) -> &Dmabuf
FrameCtx::{fill, border, image, read_pixels, finish}
```

### Çağıranın bilmesi gerekenler

- `open` önce `render_node`'u, o açılmazsa `drm_fd`'yi dener. `drm_fd` kopyalanır, sahipliği alınmaz.
- `Gpu` tek iş parçacığına aittir (`!Send`). `Gpu`, `Texture` ve `Target` herhangi bir sırada düşürülebilir.
- `create_target` sırası: her biçim için (önce XRGB8888) ortak modifier'lar, listede varsa LINEAR, listede INVALID varsa
  örtük yerleşim. Hiçbiri olmazsa **son çare** olarak listede olmasa da örtük yerleşim denenir; o durumda
  `dmabuf().modifier == DRM_FORMAT_MOD_INVALID` olur ve ekranın kabul ettiği `import_fb` ile sınanmalıdır.
  Boş liste "kısıt yok" demektir. Yeni hedefin içeriği tanımsızdır, ilk kare tam çizilmelidir.
- `texture_formats` listesindeki `DRM_FORMAT_MOD_INVALID`, modifier bilmeyen istemciler içindir.
- `upload`: doku aynı boyut ve biçimdeyse yalnızca `damage` yüklenir (tampon pikseli); değilse doku yeniden kurulur ve
  `damage` ne olursa olsun tümü yüklenir. 32'den çok parça tek sınırlayıcı kutuya indirgenir.
- `frame` hedefin önceki içeriğini korur. `finish` çağrılmadan düşürülen karenin bekleyen çizimleri atılır.
- `read_pixels` her zaman `w*h*4` bayt döner, hedef dışı pikseller sıfırdır. Geçersiz `r` ya da GPU hatasında boştur.
  X baytına güvenilmemelidir. GPU'yu bekletir; yalnızca ekran görüntüsü yolunda kullanılmalı.
- `is_lost` sürücüye sorar; karede bir kez çağırmak yeter. `true` olunca kalıcıdır: `Gpu` ve bütün kaynakları
  düşürülüp yeniden kurulmalıdır. Kayıptan sonra öbür işlevler `Err` döner.
- Başka bir `Gpu`'nun dokusu sessizce çizilmez; başka bir `Gpu`'nun hedefi `frame`'de `Err` verir.

## Tasarım kararları

- **Toplu gönderim.** Çizim çağrıları GL'e gitmez, dörtgenler tek köşe listesinde birikir. Aynı durumdaki ardışık
  dolgular tek çizimde birleşir; her şey `finish`/`read_pixels` anında tek köşe yüklemesiyle gönderilir. Listeler
  kareler arasında yeniden kullanılır. Program, doku, karışım ve FBO bağları önbelleklidir. Zamanlayıcı ya da arka plan
  işi yoktur: `frame` çağrılmadıkça GPU'ya iş gitmez.
- **Dikişsiz kırpma.** Kaynak konumu köşelerden aradeğerlenmez, `gl_FragCoord`'dan hesaplanır. Bir pikselin rengi hangi
  hasar dikdörtgeniyle çizildiğinden bağımsızdır; test, parçalı ve bütün çizimin bayt bayt aynı olduğunu denetler.
- **Süzme.** Birebir çizim (1/128 piksel payla, `jw-render` ile aynı eşik) nearest; 1.25 kata kadar bilinear; üstü alan
  (kutu) filtresi. Kutu, eksen başına en çok 1 piksel genişliğinde parçalara bölünür ve her parçanın ortalaması tek
  bilinear okumayla bulunur; 2 -> 1.5 küçültme 4 okumayla tam alan ortalaması verir. Eksen başına en çok 16 parça vardır.
- **Opak bölge** karışım kapalı, kalanı açık çizilir; ikisi ayrık parçalardır. X biçimlerinde alfa gölgelendiricide 1'dir.
- **Koşulsuz `highp`.** NVIDIA, GLSL ES 1.00'de `GL_FRAGMENT_PRECISION_HIGH` makrosunu tanımlamıyor; makroya bakan ilk
  sürüm mediump'a düşüp 1920 piksellik birebir kopyayı bozuyordu. `highp` yoksa derleme hata verir ve CPU'ya düşülür.
- **İstemci dmabuf'ı** sürücüye gitmeden denetlenir: boyut, düzlem sayısı, adım, konum ve fd'nin gerçek uzunluğu.
  Sürücünün o biçim için duyurmadığı modifier (ör. NVIDIA döşemesi Intel'de) temiz `Err`'dir. YUV biçimleri ve
  external-only modifier'lar `GL_TEXTURE_EXTERNAL_OES` ile örneklenir; renk dönüşümünü sürücü yapar.
- **YUV renk uzayı** istemciden bilinmez: 720 satır ve üstü BT.709, altı BT.601, ikisi de sınırlı aralık varsayılır.
- **Eşzamanlama.** `finish`, `EGL_ANDROID_native_fence_sync` ile sync_file verir; yoksa `glFinish` + `None`. İstemci
  dmabuf'larında örtük eşzamanlamaya güvenilir: Mesa, tampona bağlı çitleri çekirdek üzerinden bekler. Açık
  eşzamanlama (linux-drm-syncobj) yoktur.
- **Bağlam.** GLES3, olmazsa GLES2; sürücü destekliyorsa sıfırlama bildirimi ve yüksek öncelikle kurulur. Kaynaklar
  bağlamı `Rc` ile tutar. Kare sürerken başka bir `Gpu`'nun kaynağı düşürülünce geçerli bağlam değişebildiğinden
  her gönderimde yeniden denetlenir.

## Sözleşmeden sapmalar

İmzalarda sapma yok. Eklemeler: `Gpu::describe`, `Texture::size`, `Texture::has_alpha`.
"`unsafe` mümkün olduğunca `jw-sys` içinde" kuralı burada tutulamaz: GL/EGL/GBM çağrılarının tamamı `unsafe`'tir.

## Bilinen eksikler

- **NVIDIA, LINEAR hedef:** sürücü LINEAR ve örtük XRGB8888'e çizime izin vermiyor (`GL_INVALID_OPERATION`); böyle bir istek
  `Err` döner. Dolayısıyla NVIDIA'nın çizip Intel'in taradığı bir kurulum bu API ile olmaz.
- **NVIDIA, küçük tampon:** `0x...606015` modifier'lı 200x120 hedef doku olarak geri okununca yanlış pikseller geldi; `read_pixels`
  doğruydu. Nedeni bulunmadı. `dmabuf_round_trip_every_modifier` NVIDIA'da bu yüzden kalıyor.
- 10 bit shm yalnızca GLES3'te; GLES2'de `Err`.
- 16 kattan büyük küçültmede kutu seyrek örneklenir.
- Opak listesinin ilk 64 dikdörtgeni kullanılır, kalanı karıştırılarak çizilir (`jw-render` ile aynı).
- Renk yönetimi, HDR ve istemcinin bildirdiği YUV renk uzayı yok.
- Geçersiz bir DRM fd'sinde Mesa stderr'e kendi uyarısını basar (`MESA-LOADER: ...`).

## Test

Makine: Intel Raptor Lake-P (`renderD129`) ve NVIDIA RTX 4050 (`renderD128`), Mesa 26.3.1, NVIDIA 620.73.04. Testler
yalnızca render düğümü açar. Düğüm `JW_GPU_NODE` ile seçilir; yoksa açılış ekranının (`boot_vga`) GPU'su kullanılır. GPU yoksa
testler `ATLANDI: ...` yazıp geçer.

| Komut | Sonuç |
|---|---|
| `cargo test -p jw-gpu` | Intel: 20 geçti, 1 yok sayıldı, uyarı yok |
| `cargo test -p jw-gpu -- --ignored --nocapture` | geçti; NVIDIA tamponu (`0x300000000606014`) Intel'de temiz `Err` |
| `JW_GPU_NODE=/dev/dri/renderD128 cargo test -p jw-gpu` | NVIDIA: 19 geçti (LINEAR isteyen 3 test içeride atlandı), 1 kaldı (yukarıda) |
| `JW_GPU_NODE=/dev/null cargo test -p jw-gpu` | GPU gerektiren testler atlandı, hata yok |
| `cargo clippy -p jw-gpu --all-targets` | uyarı yok |

`Canvas` ile karşılaştırma: dolgu, çerçeve ve 8 bit birebir kopya (8 dönüşüm) birebir aynı; 10 bit biçimlerde ve
karışımda en çok 1, ek alfa çarpanında en çok 2 fark kabul edilir; ölçeklemede ölçülen en büyük fark 2'dir. dmabuf gidiş-dönüşü
Intel'de sürücünün hedef olarak verebildiği her modifier'la (LINEAR, X, Y, CCS çeşitleri) birebir geçti. NV12, YUYV ve P010
tek renkli (kırmızı) tamponla denendi.

Denenmedi: gerçek GPU sıfırlaması (yalnızca kayıp bayrağının yolu), ekrana tarama (KMS), eksik sürücü kitaplığı, gerçek
GLES2 sürücüsü (yalnızca GLES3 özellikleri kapatılarak), gerçek istemci/video tamponları, AMD.

### Başarım

`cargo run -p jw-gpu --release --example gpu_bench -- /dev/dri/renderD129 1000` (NVIDIA: `renderD128 300`). 1920x1200, kare başına ms;
çit işaretlenene dek beklenir. Ölçüm sırasında masaüstü oturumu açıktı.

| Senaryo | Intel ortanca | Intel %99 | NVIDIA ortanca | CPU (jw-render) ortanca |
|---|---|---|---|---|
| Opak kopya | 0.54 | 1.29 | 0.09 | 0.69 |
| Alfa karışımı | 0.40 | 0.55 | 0.09 | 0.84 |
| 2 -> 1.5 küçültme (2560x1600) | 0.57 | 0.68 | 0.14 | 1.87 |
| Masaüstü: duvar kağıdı, 2 ölçekli pencere, çerçeve, çubuk | 0.97 | 1.13 | 0.21 | - |
| Aynısı, 300x40 hasar | 0.06 | 0.07 | 0.03 | - |
| Aynısı, yalnız CPU süresi (GPU beklenmez) | 0.04 | 0.06 | 0.02 | - |
| shm yükleme, tam ekran + çizim | 1.35 | 1.99 | 1.26 | - |
| shm yükleme, 300x40 + çizim | 0.09 | 0.19 | 0.04 | - |

Opak kopya ilk senaryo olduğundan GPU saatinin yükselmesini de içerir; karışımdan yavaş görünmesi muhtemelen bundandır (ayrıca
ölçülmedi). `Gpu::open` Intel'de yaklaşık 26 ms, NVIDIA'da yaklaşık 115 ms sürdü.

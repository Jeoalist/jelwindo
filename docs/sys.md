# jw-sys

libc ile konuşan tek crate. Semboller `extern "C"` ile `src/ffi.rs` içinde bildirilir; dış crate yoktur.
Yapı yerleşimleri yalnızca x86_64 Linux (glibc) içindir, başka hedefte derleme hatası verir.

## Genel API

Sözleşmedeki imzaların tamamı vardır. Ayrıntılar ve eklemeler:

| Öğe | Not |
|---|---|
| `Epoll` | Seviye tetiklemeli. `wait` listeyi önce boşaltır, tek çağrıda en çok 64 olay. `hangup` = HUP veya ERR; `readable` ile birlikte gelebilir, önce veri okunmalı. `remove`, fd kapatılmadan önce çağrılmalı. |
| `Timer` | Tek atımlık. `Some(0)` "hemen" demektir. |
| `SignalFd` | Engellemez; `None` dönene dek okunur. Sinyal sabitleri `jw_sys::signal` içinde. |
| `Inotify` | Birden çok dizin izlenebilir, ama `read_names` hangi dizin olduğunu söylemez. |
| `Mmap` | `map_ro` MAP_PRIVATE (wl_keyboard v7 şartı), `map_rw` MAP_SHARED. `map_ro` üstünde `as_mut_slice` panikler. |
| `ShmMap` | `as_slice()`, `as_mut_slice() -> Option` (screencopy için), `len()`, `faulted()`, `resize()` yalnızca büyütür. |
| `install_sigbus_handler()` | `ShmMap::map` kendisi çağırır; yinelenmesi zararsız. |
| `recv_fds` / `send_fds` | Tek mesajda en çok `MAX_FDS_PER_MSG` = 253 fd. Kontrol verisi kırpılırsa `InvalidData`. |
| `ioc(dir, ty, nr, size)` | Eklendi: `EVIOCGNAME(len)` gibi değişken boylu ioctl'ler için. |
| `pipe()` | CLOEXEC ve engelleyici. |
| `dev_id` / `dev_numbers` | `st_rdev`; aygıt düğümü değilse hata. |
| `spawn_shell` | `env` mevcut ortama eklenir. `sh` başlatılamazsa hata döner, komutun çıkış kodu bilinmez. |
| `Process` | Kabuksuz çocuk. `env` ortamın tamamıdır; 0-2 dışında yalnızca `keep` fd'leri geçer. fd'si (pidfd) epoll'a eklenir, `try_wait` toplar. `Drop` öldürmez. |
| `Dmabuf`, `DmabufPlane` | `Dmabuf::try_clone()` fd'leri çoğaltır. 4 düzlem sınırını kuran taraf denetler. |
| `dlopen` / `Lib::sym` | RTLD_NOW, RTLD_LOCAL. `Lib` `Copy`'dir ve hiç kapatılmaz. Yalnızca `jw-gpu` kullanmalı. |

## Tasarım kararları

- **SIGBUS:** Canlı havuzlar kilitsiz, yalnızca büyüyen bir tabloda atomiklerle tutulur (işleyici kilit alamaz, bellek
  ayıramaz). Hatalı adres bir havuza aitse tüm eşlemenin yerine sıfır sayfalar konur ve komut sürer. Değilse varsayılan
  eyleme dönülür: süreç SIGBUS ile ölür, hata gizlenmez. `faulted()` ile sunucu istemciye hata gönderebilir.
- `ShmMap` önce yazılabilir eşler, izin yoksa (salt okunur ya da mühürlü fd) salt okunura düşer.
- **Inotify:** Yeni sıradan dosya oluşturulunca değil, yazımı bitince bildirilir; yarım ayar dosyası okunmaz. Aygıt düğümü,
  sembolik bağ, dizin ve sabit bağ hemen bildirilir. Sıradan olmayan dosyalarda izin değişimi de bildirilir (udev).
  Boş ad (`""`) "olay kaçmış olabilir ya da dizin silindi, her şeyi yeniden oku" demektir.
- **spawn_shell:** fork öncesi her şey hazırlanır; çocukta yalnızca async-signal-safe çağrılar yapılır. Sinyal maskesi ve
  yok sayılan sinyaller (Rust'ın SIGPIPE'ı dahil) sıfırlanır, CLOEXEC'siz sızmış fd'ler exec'te kapanır.

`dmabuf_fence(fd)` tampona yazan GPU işinin sync_file'ını, `fence_time(fd)` bir sync_file'ın bitiş anını verir (kare ölçümü için).

## Bilinen eksikler

- `ShmMap::as_slice`, istemcinin aynı anda değiştirebileceği belleği `&[u8]` olarak verir (sözleşme gereği). Rust'ın
  bellek modeline göre kusurludur; buradan okunan değerle sınır hesabı yapılmamalıdır.
- `SignalFd::new` yalnızca çağıran iş parçacığını bloklar: Mesa iş parçacığı açabildiğinden `Gpu::open`'dan önce çağrılmalı.
- `RLIMIT_NOFILE` yalnızca `raise_nofile_limit()` çağrılınca yükselir; `spawn_shell` çocukta eski sınırı geri yükler.
- `ioctl` EAGAIN'de sözleşme gereği sonsuza dek yineler.
- `dmabuf_sync` yalnızca hata yolunda ve ioctl numarasıyla sınandı; gerçek bir dma-buf ile çalıştırılmadı.

## Sözleşmeden sapmalar

İmza sapması yok.

## Nasıl test edildi

`cargo test -p jw-sys`: 23 test geçti, uyarı yok. Gerçek `ftruncate` sonrası SIGBUS (okuma, yazma, büyütülmüş havuz,
200 eşzamanlı havuz), yabancı SIGBUS'un ayrı süreci hâlâ öldürdüğü, 253 fd'lik aktarım, `spawn_shell`'in sinyal
maskesi/stdin/ebeveyni ve `dlopen` (libm) kapsanır.

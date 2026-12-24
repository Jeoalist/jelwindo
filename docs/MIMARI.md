# jelwindo mimarisi ve modül sözleşmesi

Wayland için sıfırdan yazılmış, tiling, sade ve hızlı bir pencere yöneticisi (compositor).

## Değişmez kurallar

- **Sıfır bağımlılık.** Yalnızca Rust std + kendi crate'lerimiz. crates.io yok; libwayland, libdrm, libinput,
  libxkbcommon, wlroots yok. `extern "C"` yalnızca libc sembolleri için ve yalnızca `jw-sys` içinde.
- **Tek istisna: ekran kartı sürücüsü (Mesa: libEGL, libGLESv2, libgbm).** Yalnızca `jw-gpu` içinde, çalışma anında
  `dlopen` ile yüklenir (link edilmez). Yüklenemezse jelwindo `jw-render` ile CPU'dan çizmeye devam eder.
- Animasyon, blur, gölge, yuvarlak köşe yok. Boş dururken CPU kullanımı sıfır: yalnızca hasar (damage) varsa çizilir.
- Tek iş parçacığı, epoll döngüsü. İstemciden gelen hiçbir veri compositor'ı panikletemez/çökertemez.
- `unsafe` mümkün olduğunca `jw-sys` içinde. Yorumlar Türkçe, tanımlayıcılar İngilizce.
- Her crate kendi başına derlenir ve test edilir: `cargo test -p jw-<ad>`. Uyarısız derlenmeli.
- Her crate'in belgesi `docs/<ad>.md` (Türkçe): ne yapar, genel API, tasarım kararları, bilinen eksikler, nasıl test edildi
  (gerçekten çalıştırılan komutlar ve sonuçları).
- Aşağıdaki imzalar sözleşmedir. Ekleme serbest; değiştirmek gerekiyorsa crate belgesinde
  "Sözleşmeden sapmalar" başlığı altında yaz.

## Crate'ler

`sys` → `wire` → `backend`; bağımsız saf mantık: `render`, `config`, `xkb`, `layout`; `sys`+`render` → `gpu`; hepsini birleştiren: `jelwindo`.
Varsayılan çizim yolu GPU'dur (`gpu`); `render` yedek, headless test ve ortak geometri (Rect/Region) içindir.

### jw-sys
```rust
pub use std::os::fd::{OwnedFd, BorrowedFd, RawFd, AsRawFd, AsFd};
pub struct Epoll;            // new(), add(fd: RawFd, token: u64, read: bool, write: bool), modify(..), remove(fd),
                             // wait(&mut Vec<Event>, timeout_ms: i32) -> io::Result<()>   (EINTR => boş liste)
pub struct Event { pub token: u64, pub readable: bool, pub writable: bool, pub hangup: bool }
pub struct Timer;            // timerfd, CLOCK_MONOTONIC: new(), set(Option<Duration>), ack(), AsRawFd
pub struct SignalFd;         // new(&[i32]) (sinyalleri bloklar), read() -> Option<i32>
pub struct Inotify;          // new(), watch_dir(&Path), read_names() -> Vec<String>
pub struct Mmap;             // map_ro/map_rw(fd, len, offset) -> io::Result<Mmap>; as_slice(), as_mut_slice(), len(); Drop=munmap
pub struct ShmMap;           // İstemci havuzu: map(fd, len), resize(len). İstemci dosyayı kısaltırsa SIGBUS çökertmez:
                             // install_sigbus_handler() sıfır sayfa eşler. read ile &[u8]
pub fn memfd(name: &str, data: &[u8], seal: bool) -> io::Result<OwnedFd>;
pub fn send_fds(sock: RawFd, data: &[u8], fds: &[RawFd]) -> io::Result<usize>;      // MSG_NOSIGNAL|MSG_DONTWAIT
pub fn recv_fds(sock: RawFd, buf: &mut [u8], fds: &mut Vec<OwnedFd>) -> io::Result<usize>; // MSG_CMSG_CLOEXEC|DONTWAIT
pub unsafe fn ioctl<T>(fd: RawFd, req: u64, arg: *mut T) -> io::Result<i32>;         // EINTR/EAGAIN'de yineler
pub const fn ior/iow/iowr<T>(ty: u8, nr: u8) -> u64;  pub const fn io(ty: u8, nr: u8) -> u64;
pub fn peer_cred(sock: RawFd) -> io::Result<(i32 /*pid*/, u32, u32)>;
pub fn now_ms() -> u32;  pub fn now_ns() -> u64;      // CLOCK_MONOTONIC
pub fn local_time(unix: i64) -> io::Result<[i32; 6]>; // yerel yıl, ay, gün, saat, dakika, saniye
pub fn setsid() -> io::Result<()>;
pub fn set_nonblocking(fd: RawFd) -> io::Result<()>;  pub fn pipe() -> io::Result<(OwnedFd, OwnedFd)>;
pub fn dev_numbers(path: &Path) -> io::Result<(u32, u32)>;  pub fn dev_id(path: &Path) -> io::Result<u64>;
pub fn spawn_shell(cmd: &str, env: &[(String, String)]) -> io::Result<()>; // sh -c, setsid, çift fork: zombi yok,
                                                       // sinyal maskesi çocukta sıfırlanır, stdin=/dev/null
pub struct Process;   // izlenen çocuk: spawn(path, args, env, keep_fds), pid(), try_wait(), signal(); fd'si bitince okunur olur
pub fn process_alive(pid: i32) -> bool;
pub struct Dmabuf { pub w: i32, pub h: i32, pub fourcc: u32, pub modifier: u64, pub planes: Vec<DmabufPlane> } // en çok 4 düzlem
pub struct DmabufPlane { pub fd: OwnedFd, pub offset: u32, pub stride: u32 }
pub fn dlopen(name: &str) -> Option<Lib>;  // Lib::sym(&str) -> Option<*mut c_void>; kapatılmaz
pub fn dmabuf_sync(fd: RawFd, start: bool, write: bool) -> io::Result<()>;
```

### jw-wire
Protokol XML'leri `crates/wire/protocols/` içinde durur; `tools/protogen.py` bunlardan `src/proto.rs` üretir (depoya girer).
```rust
pub struct Interface { pub name: &'static str, pub version: u32, pub requests: &'static [Message], pub events: &'static [Message] }
pub struct Message { pub name: &'static str, pub since: u32, pub args: &'static [ArgKind], pub destructor: bool }
pub enum ArgKind { Int, Uint, Fixed, Str{nullable:bool}, Object{nullable:bool, iface: Option<&'static Interface>},
                   NewId{iface: Option<&'static Interface>}, Array, Fd }
pub enum Arg { Int(i32), Uint(u32), Fixed(i32 /*24.8*/), Str(Option<String>), Object(u32), NewId(u32),
               NewIdDyn{ name: String, version: u32, id: u32 } /* wl_registry.bind */, Array(Vec<u8>), Fd(OwnedFd) }
// proto.rs: her arayüz için modül: proto::wl_surface::{INTERFACE, req::ATTACH: u16, ev::ENTER: u16, <enum>::<GİRDİ>: u32}
pub struct Conn;  // yön bağımsız çerçeveleme, soket üstünde
impl Conn {
  pub fn new(sock: UnixStream) -> io::Result<Conn>;
  pub fn read(&mut self) -> io::Result<bool>;                 // sokette ne varsa tampona al; false = karşı taraf kapattı
  pub fn next_header(&self) -> Result<Option<(u32 /*object*/, u16 /*opcode*/)>, WireError>; // tam mesaj varsa
  pub fn take(&mut self, msg: &Message) -> Result<Vec<Arg>, WireError>;  // başlıktaki mesajı imzaya göre çöz ve tüket
  pub fn send(&mut self, object: u32, opcode: u16, msg: &Message, args: &[Arg]);  // tamponlar; imza uyuşmazlığı debug_assert
  pub fn flush(&mut self) -> io::Result<bool>;                // false = hâlâ bekleyen var (EPOLLOUT iste)
  pub fn pending_out(&self) -> usize;                         // sunucu, 4 MiB üstünde istemciyi koparır
}
```
Gerekli protokoller: wayland, xdg-shell, xdg-decoration, xdg-output, viewporter, fractional-scale, linux-dmabuf-v1,
presentation-time, cursor-shape (+tablet, tip başvurusu için), xdg-activation, primary-selection, idle-inhibit, ext-idle-notify,
ext-session-lock, ext-data-control, wlr-data-control, wlr-layer-shell, wlr-screencopy, wlr-foreign-toplevel-management,
relative-pointer, pointer-constraints, pointer-gestures, single-pixel-buffer, keyboard-shortcuts-inhibit, xdg-toplevel-icon.

### jw-backend
```rust
pub trait Backend {
  fn fds(&self) -> Vec<RawFd>;                       // epoll'a eklenecekler; değişirse Event::FdsChanged
  fn dispatch(&mut self, out: &mut Vec<BackendEvent>) -> io::Result<()>;
  fn outputs(&self) -> &[OutputInfo];
  /// Çizilecek arka tamponu ver. `age`: içeriğin kaç kare eski olduğu (0 = bilinmiyor, tümünü çiz). None = flip bekliyor.
  fn begin_frame(&mut self, output: usize) -> Option<Frame<'_>>;
  fn end_frame(&mut self, output: usize, damage: &[Rect]) -> io::Result<()>;   // flip iste → BackendEvent::Presented
  fn set_cursor(&mut self, img: Option<CursorImage<'_>>);  // donanım imleci (ARGB premultiplied); desteklenmiyorsa false
  fn move_cursor(&mut self, output: usize, x: i32, y: i32);   // fiziksel piksel
  fn has_hw_cursor(&self) -> bool;
  fn switch_vt(&mut self, vt: u32);
  fn set_dpms(&mut self, on: bool);
  fn render_node(&self) -> Option<PathBuf>;                   // taranan ekranın bağlı olduğu GPU'nun render düğümü
  // --- GPU yolu (desteklenmiyorsa varsayılan gövdeler: None / boş / Unsupported) ---
  fn drm_fd(&self) -> Option<RawFd>;                          // GBM aygıtı açmak için (KMS düğümü)
  fn scanout_formats(&self, output: usize) -> Vec<(u32 /*fourcc*/, Vec<u64> /*modifier*/)>;  // birincil düzlem IN_FORMATS
  fn import_fb(&mut self, buf: &Dmabuf) -> io::Result<u32>;   // tarama için framebuffer; istemci tamponu da olabilir
  fn destroy_fb(&mut self, fb: u32);
  /// fb'yi göster; `fence`: GPU çizimi bitince işaretlenen sync_file (IN_FENCE_FD). Presented olayı gelince bir önceki fb serbesttir.
  fn present_fb(&mut self, output: usize, fb: u32, fence: Option<OwnedFd>, damage: &[Rect]) -> io::Result<()>;
  fn test_fb(&mut self, output: usize, fb: u32) -> bool;      // atomic TEST_ONLY: tam ekran istemciyi doğrudan tarama
  fn set_input_config(&mut self, cfg: &InputConfig);
  fn set_leds(&mut self, caps: bool, num: bool, scroll: bool);
}
pub struct Rect { pub x: i32, pub y: i32, pub w: i32, pub h: i32 }
pub struct Frame<'a> { pub pixels: &'a mut [u8], pub stride: usize, pub w: i32, pub h: i32, pub age: u32 }  // XRGB8888
pub struct OutputInfo { pub name: String /* eDP-2 */, pub make: String, pub model: String, pub w: i32, pub h: i32,
                        pub refresh_mhz: i32, pub mm_w: i32, pub mm_h: i32, pub modes: Vec<(i32,i32,i32)> }
pub struct InputConfig { pub sensitivity: f64, pub natural_scroll: bool, pub tap: bool, pub scroll_factor: f64, pub touchpad_natural_scroll: bool,
                         pub disable_while_typing: bool }
pub enum BackendEvent {
  Key{time: u32, code: u32 /*evdev*/, pressed: bool}, Motion{time, dx, dy, raw_dx, raw_dy: f64}, MotionAbs{time, output, x, y /*0..1*/},
  Button{time, code: u32 /*BTN_LEFT..*/, pressed}, Scroll{time, source: Wheel|Finger, dx, dy: f64, v120: (i32,i32), stop: bool},
  SwipeBegin{time, fingers}, SwipeUpdate{time, dx, dy}, SwipeEnd{time, cancelled}, PinchBegin/PinchUpdate{scale,..}/PinchEnd,
  Lid{closed: bool}, Presented{output: usize, time_ns: u64, seq: u32}, OutputsChanged, FdsChanged,
  SessionPaused, SessionResumed, Note(String) /* günlüğe yazılacak bilgi */, Quit }
pub fn open_drm(cfg: &InputConfig, preferred_modes: &[(String,i32,i32,i32)]) -> io::Result<Box<dyn Backend>>;      // logind D-Bus + KMS + evdev
pub fn open_nested(w: i32, h: i32) -> io::Result<Box<dyn Backend>>;   // başka bir compositor içinde pencere (wl_shm)
pub fn open_headless(outputs: &[(i32,i32)]) -> io::Result<Box<dyn Backend>>;  // test; girişleri dışarıdan enjekte edilir
```

### jw-render
CPU ile bileştirme. Hız kritik: 1920x1200@144; opak satırlar memcpy, alfa karışımı otomatik vektörleşebilir döngüler.
```rust
pub struct Rect {x,y,w,h: i32}  /* intersect, union, is_empty, contains, translate */
pub struct Region;              /* add, subtract, intersect, rects(), is_empty, clear, contains; az sayıda dikdörtgen */
pub struct Canvas<'a> { pub pixels: &'a mut [u8], pub stride: usize, pub w: i32, pub h: i32 }
pub enum Format { Argb8888 /*premultiplied*/, Xrgb8888, Abgr8888, Xbgr8888, Argb2101010, Xrgb2101010, Abgr2101010, Xbgr2101010 }
pub enum Transform { Normal, R90, R180, R270, Flipped, Flipped90, Flipped180, Flipped270 }
pub struct Image<'a> { pub data: &'a [u8], pub stride: usize, pub w: i32, pub h: i32, pub format: Format }
impl Canvas { pub fn fill(&mut self, r: Rect, argb_premul: u32, clip: &[Rect]);
  pub fn border(&mut self, outer: Rect, width: i32, argb: u32, clip: &[Rect]);
  /// src: kaynak piksel dikdörtgeni (kesirli). Birebirse kopya/karışım; değilse bilinear, 1'den fazla küçültmede kutu filtresi.
  pub fn image(&mut self, img: &Image, src: (f64,f64,f64,f64), dst: Rect, tr: Transform, alpha: f32, opaque: &[Rect], clip: &[Rect]); }
pub mod cursor { /* Xcursor dosyası okuyucu */ pub struct Theme; Theme::load(name:&str,size:u32), get(&mut self, shape: &str) -> Option<&CursorFrames> }
pub mod png { pub fn encode(rgba:&[u8], w:u32, h:u32) -> Vec<u8>; }
```
Sözleşme: `data` boyutu stride*h'den küçük olabilir → panik değil, çizmeme. Tüm dış değerler sınır denetiminden geçer.

### jw-gpu
GLES2/3 ile bileştirme. Anlam olarak `jw-render::Canvas` ile aynı işlemler; aynı girdi görsel olarak aynı sonucu vermeli.
```rust
pub struct Gpu; pub struct Texture; pub struct Target;   // Drop ile serbest
impl Gpu {
  pub fn open(drm_fd: Option<RawFd>, render_node: Option<&Path>) -> Result<Gpu, String>;  // GBM + EGL, surfaceless context
  pub fn device_id(&self) -> u64;                                     // dmabuf feedback main_device
  pub fn texture_formats(&self) -> &[(u32, Vec<u64>)];                // istemciye duyurulacak dmabuf biçimleri
  pub fn create_target(&mut self, w: i32, h: i32, formats: &[(u32, Vec<u64>)]) -> Result<Target, String>; // taranabilir
  pub fn import_dmabuf(&mut self, buf: &Dmabuf) -> Result<Texture, String>;   // external-only modifier'lar dahil
  pub fn upload(&mut self, tex: &mut Option<Texture>, img: &Image, damage: &[Rect]) -> Result<(), String>; // wl_shm
  pub fn frame<'a>(&'a mut self, target: &'a Target) -> Result<FrameCtx<'a>, String>;
  pub fn is_lost(&self) -> bool;                                      // GPU reset → sunucu yeniden kurar veya CPU'ya düşer
}
impl Target { pub fn dmabuf(&self) -> &Dmabuf }
impl FrameCtx<'_> { fill(..), border(..),                             // Canvas ile aynı imzalar
  pub fn image(&mut self, tex: &Texture, src: (f64,f64,f64,f64), dst: Rect, tr: Transform, alpha: f32, opaque: &[Rect], clip: &[Rect]);
  pub fn read_pixels(&mut self, r: Rect) -> Vec<u8>;                  // screencopy/ekran görüntüsü, BGRX satırları üstten alta
  pub fn finish(self) -> Result<Option<OwnedFd>, String>; }           // sync_file; None ise glFinish yapılmıştır
```

### jw-xkb
```rust
pub struct Keymap; impl Keymap { pub fn from_names(layout:&str, variant:&str, options:&str) -> Result<Keymap,String>;
  pub fn text(&self) -> &str; }   // istemciye gönderilen XKB_V1 metni
pub struct State;  // new(&Keymap), key(code_evdev, pressed) -> bool (mod değişti mi), mods() -> Mods{depressed,latched,locked,group},
                   // keysym(code_evdev) -> u32, base_keysym(code_evdev) -> u32 (shift'siz), active(ModMask) , leds()
pub struct ModMask  /* bitflags benzeri: SUPER, SHIFT, CTRL, ALT */
pub fn keysym_from_name(&str) -> Option<u32>;  pub fn keysym_name(u32) -> Option<String>;
pub fn repeats(code_evdev: u32) -> bool
```
`tr` keymap metni depoya gömülür (`xkbcli compile-keymap --layout tr` çıktısı); başka düzenlerde `xkbcli` süreci çağrılır, yoksa tr/us'a düşülür.

### jw-config
Kendi TOML ayrıştırıcısı (TOML 1.0'ın kullanılan kısmı: tablolar, tablo dizileri, satır içi tablolar, diziler, tüm string türleri, sayılar, bool, yorum).
`Config::load(&Path) -> (Config, Vec<Warning{line, msg}>)`: hatalı değer uyarı verir ve varsayılana döner, asla panik yok. Sözdizimi hatasında `Err`; sunucu eski ayarı korur.
`Config::default_path()` = `$XDG_CONFIG_HOME/jelwindo/config.toml`. `DEFAULT_CONFIG: &str` = `config.example.toml`; dosya yoksa bu yazılır.

### jw-layout
Saf mantık; pencere kimliği `u64`. Çıktı mantıksal piksel dikdörtgenleri.
```rust
pub struct Dwindle; // insert(win, focused: Option<u64>, area), remove(win), toggle_split(win), resize(win, dx, dy, area),
                    // swap(a,b), arrange(area: Rect, gaps_in, gaps_out) -> Vec<(u64, Rect)>, neighbor(win, Dir, ..) -> Option<u64>
pub struct Master;  // aynı arayüz (trait Layout)
```
`split_at_cursor` yok: bölme yönü alanın en/boy oranına göre (dwindle), `preserve_split = true` davranışı.

### jw-ipc
Hyprland uyumlu IPC'nin sunucudan bağımsız kısmı: soketler, istek çözümleme, metin/JSON yanıtları, olaylar.
```rust
pub struct Snapshot { pub monitors: Vec<Monitor>, pub workspaces: Vec<Workspace>, pub clients: Vec<Client>, pub layers: Vec<Layer>,
                      pub active_workspace: i32, pub active_window: Option<u64>, pub cursor: (f64,f64), pub devices: Devices, pub version: String }
pub enum Command { Dispatch(Dispatch), Reload, SetCursor(String,u32), Kill, Notify(String), Screenshot(PathBuf), Test(TestInput) /* yalnızca --test-ipc */ }
pub enum Dispatch { Exec(String), CloseWindow(Sel), Workspace(WsSel), MoveToWorkspace{ws: WsSel, silent: bool, win: Sel}, ToggleSpecial(String), ToggleFloating(Sel),
                    Fullscreen(Sel, u8), MoveFocus(Dir), MoveWindow(Dir), FocusWindow(Sel), ToggleSplit, Pseudo, Pin(Sel),
                    ResizeActive{dx,dy,exact}, MoveActive{dx,dy,exact}, Dpms(Option<bool>), Exit }
pub trait Host { fn snapshot(&self) -> Snapshot; fn run(&mut self, cmd: Command) -> Result<(), String>; }
pub struct Ipc;  // new(runtime_dir, signature) -> io::Result; fds() -> Vec<(RawFd, bool /*yazma da bekleniyor*/)>;
                 // dispatch(&mut self, fd: RawFd, host: &mut dyn Host); emit(&mut self, ev: &IpcEvent); signature(); Drop: soketleri siler
pub enum IpcEvent { Workspace{id,name}, FocusedMon{mon,ws}, ActiveWindow{class,title,addr}, OpenWindow{..}, CloseWindow{addr}, MoveWindow{..},
                    CreateWorkspace{..}, DestroyWorkspace{..}, Fullscreen(bool), OpenLayer(String), CloseLayer(String), ActiveSpecial{..}, ConfigReloaded, .. }
```

### jelwindo (sunucu)
Protokol nesneleri, seat, xdg-shell, layer-shell, pano, screencopy, IPC, ayar yenileme. 2. dalgada yazılır.

## Ayar dosyası: `~/.config/jelwindo/config.toml`

tema uygulaması bu dosyayı düzenler (yorumlar korunur); jelwindo inotify ile izler ve anında uygular.
```toml
[general]
gaps_in = 1
gaps_out = 10
border_size = 1
layout = "dwindle"          # dwindle | master | scroll
workspaces = 10
focus_follows_mouse = true
background = "#1e2326"      # duvar kağıdı yokken

[colors]                    # tema yazar
active_border = "#a7c080"
inactive_border = "#374145"

[input]
kb_layout = "tr"
kb_variant = ""
kb_options = ""
repeat_rate = 25
repeat_delay = 600
sensitivity = 0.0           # -1.0 .. 1.0
natural_scroll = false
[input.touchpad]
natural_scroll = false
tap = true
scroll_factor = 1.0
disable_while_typing = true
workspace_swipe = true      # 3 parmak yatay

[cursor]
theme = "default"
size = 24

[[output]]
name = "*"                  # veya "eDP-2"
mode = "preferred"          # veya "1920x1200@144"
scale = 1.5                 # 0 = otomatik
position = "auto"           # veya "0x0"

[env]
GEMINI_BACKEND = "layer"

[startup]
commands = ["hyprpaper", "ags-rs"]

[[bind]]
key = "SUPER+Q"             # SUPER/SHIFT/CTRL/ALT + keysym adı | code:N | mouse:272 | wheel_up | wheel_down
action = "exec"             # exec close quit float fullscreen togglesplit focus movewindow workspace movetoworkspace togglespecial
arg = "ghostty"             #   movetospecial movemouse resizemouse reload pseudo
repeat = false
locked = false

[[rule]]
app_id = "^code$"           # app_id/title: yalnızca ^ $ ve .* destekli küçük eşleştirici
title = ""
opacity = 0.8
float = false
pin = false
border = true
fullscreen = false
workspace = 0
```
Aynı tuşa birden çok `[[bind]]` verilirse hepsi çalışır. Türkçe klavye: `i`/`idotless`/`Iabovedot` ayrı keysym'lerdir.

## Uyumluluk

- **ags-rs** ve `hyprctl` değiştirilmeden çalışmalı: sunucu `$XDG_RUNTIME_DIR/hypr/<imza>/.socket.sock` ve `.socket2.sock` açar,
  çocuk süreçlere `HYPRLAND_INSTANCE_SIGNATURE` verir (activeworkspace, monitors, clients, dispatch, cursorpos, reload... ve olaylar).
- **jestart**: GTK4 + layer-shell, klavye odağı, kesirli ölçek (viewporter).
- **tema**: paleti `[colors]`'a yazar ve "Jelwindo" sayfası tüm ayarları düzenler.
- X11: çekirdekte yok. İsteğe bağlı `xwayland-satellite` ayrı süreç olarak, ilk X11 bağlantısında başlatılır (`xwayland.rs`).

## Güvenli test

Kullanıcının canlı Hyprland oturumu açık. DRM arka ucu bu oturumda **çalıştırılmaz**, VT değiştirilmez, logind oturumunun denetimi alınmaz.
Testler headless (gerekirse kısa süreli nested) yapılır. Kullanıcının `~/.config` dosyalarına ve çalışan süreçlerine dokunulmaz;
testte ayrı `XDG_CONFIG_HOME`/`XDG_RUNTIME_DIR` kullanılır.

# jw-layout: döşeme düzenleri

Saf mantık: pencereler `u64` kimlik, çıktı mantıksal piksel dikdörtgenleridir. `Dwindle` ve `Master` aynı `Layout` trait'ini uygular.

## Genel API

```rust
trait Layout {
  fn insert(&mut self, win, focused: Option<u64>, area);   fn remove(&mut self, win) -> bool;
  fn toggle_split(&mut self, win) -> bool;                 fn swap(&mut self, a, b) -> bool;
  fn resize(&mut self, win, dx, dy, area) -> bool;         fn move_edge(&mut self, win, Dir, delta, area) -> bool;
  fn arrange(&self, area, gaps_in, gaps_out) -> Vec<(u64, Rect)>;
  fn cell_rects(&self, area) -> Vec<(u64, Rect)>;          fn windows(&self) -> Vec<u64>;
  fn neighbor(&self, win, Dir, area) -> Option<u64>;
}
fn neighbor(&[(u64, Rect)], win, Dir) -> Option<u64>;      // yüzen pencereler için de
const MIN_SIZE: i32 = 32;
```

`area` her çağrıda aynı kullanılabilir alandır: ekrandan layer-shell çubukları çıkarılmış, boşluklar **düşülmemiş**.

## Davranış

- **Dwindle:** yeni pencere, odaktakinin hücresini uzun kenarı boyunca ikiye böler ve sağ/alt yarıya geçer. Yön o anda sabitlenir
  (`preserve_split`); `toggle_split` çevirir. Çıkarılan pencerenin yerini kardeşi alır, ağacın gerisi değişmez.
- **Master:** yeni pencere ana pencere olur (%55), eskisi yığının başına geçer. `toggle_split` ana/yığın eksenini çevirir.
- **Boşluklar:** kenarda `gaps_out`, iki pencere arasında `2 * gaps_in`. Kenarlık, dönen dikdörtgenin içine çizilmelidir.
- **`resize`** pencereyi `dx`, `dy` kadar büyütür: önce sağ/alt kenarı, orası ekran kenarıysa sol/üst kenarı oynatır. Fareyle
  boyutlandırmada tutulan kenar belli olduğundan `move_edge` kullanın; pozitif `delta` pencereyi büyütür.
- **En küçük boyut:** alan yettiği sürece pencere 32 pikselin altına inmez. Yetmezse alan orantılı paylaşılır; çok küçük alanlarda boyut 0
  olabilir. Sunucu istemciye göndermeden önce bunu en az 1'e çekmelidir.
- **Komşu:** merkezi o yönde olan ve dik eksende örtüşen en yakın pencere; eşitlikte en çok örtüşen. Yoksa `None`. Taşıma için `swap` ile birleştirin.
- `arrange` son boşlukları hatırlar; `move_edge` bu sayede ekrandaki piksellerle birebir çalışır.

## Sözleşmeden sapmalar

Değişen imza yok. `neighbor`'ın sözleşmede açık bırakılan parametresi `area` oldu. Eklenenler: `move_edge`, `cell_rects`, `windows`, serbest `neighbor`.

## Bilinen eksikler

- İstemcinin bildirdiği en küçük/en büyük boyut dikkate alınmaz.
- Düzen değiştirilince (dwindle ↔ master) ağaç taşınmaz; sunucu `windows()` sırasıyla yeniden ekler.
- Pencere arama doğrusaldır; 3.000 pencereyle denendi.

## Testler

`cargo test -p jw-layout`: 7 test geçti. Kendi rastgele üretecimizle: 300 tohum x 60 işlemde çakışma ve kayıp piksel yok, pencere kümesi doğru; ekle + çıkar
önceki yerleşimi aynen verir; kenar tam `delta` kadar oynar ya da en küçük boyutta durur; ekran kenarında olmayan her kenarın bitişik bir komşusu
vardır; `i32::MIN/MAX` girdileri paniğe yol açmaz.

#!/usr/bin/env bash
# jw-wire'ı gerçek libwayland ile sınar. Kullanıcının oturumuna dokunmaz: her şey geçici ve özel
# bir XDG_RUNTIME_DIR içinde, WAYLAND_DISPLAY deneme sunucusunu gösterir.
# Gerekenler: cc, wayland-scanner, libwayland-client, grim, wl-clipboard.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
here=$root/tools/interop
tmp=$(mktemp -d)
pids=()
cleanup() {
    if [ $? -ne 0 ]; then tail -n 40 "$tmp"/*.log >&2 || true; fi
    for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done
    wait 2>/dev/null || true
    rm -rf -- "$tmp"
}
trap cleanup EXIT
# tr_TR'de [a-z] aralığı w, x, q harflerini içermez.
export LC_ALL=C.UTF-8
chmod 700 "$tmp"
unset DISPLAY WAYLAND_SOCKET HYPRLAND_INSTANCE_SIGNATURE DBUS_SESSION_BUS_ADDRESS
export XDG_RUNTIME_DIR=$tmp WAYLAND_DISPLAY=jw-interop

cd "$root"
cargo build -q -p jw-wire --examples
bin=${CARGO_TARGET_DIR:-$root/target}/debug/examples

echo "== proto.rs / wayland-scanner karşılaştırması"
mkdir "$tmp/gen"
for x in crates/wire/protocols/*.xml; do
    wayland-scanner public-code "$x" "$tmp/gen/$(basename "$x" .xml).c"
done
"$bin/dump_tables" > "$tmp/rust.txt"
sed -nE 's/^([a-z0-9_]+) v[0-9]+$/X(\1)/p' "$tmp/rust.txt" > "$tmp/ifaces.h"
cc -I"$tmp" -o "$tmp/dump" "$here/dump.c" "$tmp"/gen/*.c
"$tmp/dump" > "$tmp/c.txt"
diff "$tmp/c.txt" "$tmp/rust.txt"
echo "tamam: $(wc -l < "$tmp/rust.txt") satır aynı"

"$bin/interop_server" "$tmp/$WAYLAND_DISPLAY" > "$tmp/server.log" 2>&1 &
pids+=($!)
for _ in {1..100}; do [ -S "$tmp/$WAYLAND_DISPLAY" ] && break; sleep 0.05; done

echo "== libwayland-client: 100 havuz + 100 keymap fd'si"
cc -Wall -Wextra -o "$tmp/client" "$here/client.c" -lwayland-client
timeout 20 "$tmp/client"

echo "== grim (screencopy + shm)"
WAYLAND_DEBUG=1 timeout 20 grim -t ppm "$tmp/out.ppm" 2> "$tmp/grim.log"
python3 -I - "$tmp/out.ppm" <<'PY'
import sys
d = open(sys.argv[1], "rb").read()
head = b"P6\n64 32\n255\n"
want = b"".join(bytes((0x7f, y, x)) for y in range(32) for x in range(64))
assert d == head + want, (d[:20], len(d))
print("tamam: 64x32 görüntü piksel piksel aynı")
PY

echo "== wl-copy / wl-paste (data-control, istemciler arası fd aktarımı)"
head -c 300000 /dev/urandom | base64 > "$tmp/pano"
timeout 20 wl-copy --foreground --type text/plain < "$tmp/pano" &
pids+=($!)
for _ in {1..100}; do grep -q set_selection "$tmp/server.log" && break; sleep 0.05; done
timeout 20 wl-paste --list-types
timeout 20 wl-paste --no-newline --type text/plain | cmp - "$tmp/pano"
echo "tamam: $(wc -c < "$tmp/pano") bayt aynı"
grep -oE '[a-z]+_data_control_manager_v1#[0-9]+\.[a-z_]+' "$tmp/server.log" | sed 's/#[0-9]*//' | sort | uniq -c

if [ "${1:-}" = -v ]; then cat "$tmp/grim.log"; fi
if grep -i panicked "$tmp/server.log"; then exit 1; fi

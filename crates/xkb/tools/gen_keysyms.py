#!/usr/bin/env python3
"""src/keysyms.rs dosyasını xkbcommon-keysyms.h'den üretir.

Kullanım: python3 crates/xkb/tools/gen_keysyms.py > crates/xkb/src/keysyms.rs
"""
import re
import sys

HEADER = sys.argv[1] if len(sys.argv) > 1 else "/usr/include/xkbcommon/xkbcommon-keysyms.h"
DEFINE = re.compile(r"^#define XKB_KEY_(\w+)\s+0x([0-9a-fA-F]+)\s*(.*)$")
UNICODE = re.compile(r"/[/*]\s*[(<]?U\+([0-9A-Fa-f]{4,6})\b")

names, canonical, chars = [], {}, {}
for line in open(HEADER, encoding="utf-8"):
    m = DEFINE.match(line)
    if not m:
        continue
    name, value = m[1], int(m[2], 16)
    names.append((name, value))
    canonical.setdefault(value, name)  # başlıktaki ilk ad asıl addır
    u = UNICODE.search(m[3])
    # 0x01000000 üstü Unicode keysym'ler hesapla çözülür.
    if u and value < 0x01000000:
        chars.setdefault(value, int(u[1], 16))

names.sort()
print("// tools/gen_keysyms.py tarafından üretildi; elle düzenlemeyin.\n")
print("/// Ada göre sıralı (bayt sırası).")
print("pub(crate) static BY_NAME: &[(&str, u32)] = &[")
for n, v in names:
    print(f'    ("{n}", {v:#x}),')
print("];\n\n/// Değere göre sıralı; asıl (kanonik) ad.")
print("pub(crate) static BY_VALUE: &[(u32, &str)] = &[")
for v, n in sorted(canonical.items()):
    print(f'    ({v:#x}, "{n}"),')
print("];\n\n/// Eski (Unicode olmayan) keysym'lerin karakter karşılığı; keysym'e göre sıralı.")
print("pub(crate) static CHARS: &[(u32, u32)] = &[")
for v, c in sorted(chars.items()):
    print(f"    ({v:#x}, {c:#x}),")
print("];")

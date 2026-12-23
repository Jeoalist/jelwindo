#!/usr/bin/env python3
"""Wayland protokol XML'lerinden crates/wire/src/proto.rs üretir. Yalnızca standart kitaplık.

    python3 tools/protogen.py           # üret
    python3 tools/protogen.py --check   # depodaki dosya güncel mi? (değilse çıkış kodu 1)
"""
import re
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
XML_DIR = ROOT / "crates/wire/protocols"
OUT = ROOT / "crates/wire/src/proto.rs"

KEYWORDS = set(
    "as async await break const continue crate dyn else enum extern false fn for gen if impl in let loop "
    "match mod move mut pub ref return self static struct super trait true try type unsafe use where while "
    "abstract become box do final macro override priv typeof unsized virtual yield".split()
)
SIMPLE = {"int": "Int", "uint": "Uint", "fixed": "Fixed", "array": "Array", "fd": "Fd"}


def die(msg):
    sys.exit(f"protogen: {msg}")


def ident(name):
    """Geçerli Rust tanımlayıcısı: rakamla başlarsa başına, anahtar sözcükse sonuna '_' gelir."""
    if not re.fullmatch(r"[A-Za-z0-9_]+", name):
        die(f"geçersiz ad: {name!r}")
    if name[0].isdigit():
        name = "_" + name
    return name + "_" if name in KEYWORDS else name


def string(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def unique(names, where):
    seen = set()
    for n in names:
        if n in seen:
            die(f"{where}: yinelenen ad {n}")
        seen.add(n)


def arg_kind(arg, known, where):
    kind, iface = arg.get("type"), arg.get("interface")
    nullable = "true" if arg.get("allow-null") == "true" else "false"
    if iface is not None and iface not in known:
        die(f"{where}: bilinmeyen arayüz {iface} (XML'i protocols/ içine ekleyin)")
    ref = f"Some(&super::{ident(iface)}::INTERFACE)" if iface else "None"
    if kind in SIMPLE:
        return SIMPLE[kind]
    if kind == "string":
        return f"Str {{ nullable: {nullable} }}"
    if kind == "object":
        return f"Object {{ nullable: {nullable}, iface: {ref} }}"
    if kind == "new_id":
        # Arayüzsüz new_id telde (string, uint, new_id) olur; bunu kodlayıcı halleder.
        return f"NewId {{ iface: {ref} }}"
    die(f"{where}: bilinmeyen argüman türü {kind}")


def messages(iface, tag, known):
    out = []
    for m in iface.findall(tag):
        where = f"{iface.get('name')}.{m.get('name')}"
        args = ", ".join(arg_kind(a, known, where) for a in m.findall("arg"))
        destructor = "true" if m.get("type") == "destructor" else "false"
        out.append(
            f"            Message {{ name: {string(m.get('name'))}, since: {int(m.get('since', '1'))}, "
            f"args: &[{args}], destructor: {destructor} }},"
        )
    return out


def opcodes(iface, tag, module):
    names = [ident(m.get("name").upper()) for m in iface.findall(tag)]
    if not names:
        return []
    unique(names, f"{iface.get('name')}.{module}")
    return (
        [f"    pub mod {module} {{"]
        + [f"        pub const {n}: u16 = {i};" for i, n in enumerate(names)]
        + ["    }"]
    )


def interface(iface, known):
    name = iface.get("name")
    out = [f"pub mod {ident(name)} {{", "    use crate::{ArgKind::*, Interface, Message};"]
    out.append("    pub static INTERFACE: Interface = Interface {")
    out.append(f"        name: {string(name)},")
    out.append(f"        version: {int(iface.get('version'))},")
    for field, tag in (("requests", "request"), ("events", "event")):
        body = messages(iface, tag, known)
        out += [f"        {field}: &["] + body + ["        ],"] if body else [f"        {field}: &[],"]
    out.append("    };")
    out += opcodes(iface, "request", "req") + opcodes(iface, "event", "ev")
    enums = [ident(e.get("name")) for e in iface.findall("enum")]
    unique(enums + ["req", "ev"], name)
    for mod, enum in zip(enums, iface.findall("enum")):
        entries = [(ident(e.get("name").upper()), int(e.get("value"), 0)) for e in enum.findall("entry")]
        unique([n for n, _ in entries], f"{name}.{mod}")
        out.append(f"    pub mod {mod} {{")
        for n, v in entries:
            if not 0 <= v < 1 << 32:
                die(f"{name}.{mod}.{n}: değer u32'ye sığmıyor")
            out.append(f"        pub const {n}: u32 = {v:#x};" if v > 9 else f"        pub const {n}: u32 = {v};")
        out.append("    }")
    out.append("}")
    # Mesajsız arayüzde kullanılmayan içe aktarma uyarısı olmasın.
    text = "\n".join(out)
    if "Message {" not in text.split("INTERFACE", 1)[1]:
        text = text.replace("use crate::{ArgKind::*, Interface, Message};", "use crate::Interface;")
    elif not re.search(r"args: &\[[^\]]", text):
        text = text.replace("ArgKind::*, ", "")
    return text


def generate():
    files = sorted(XML_DIR.glob("*.xml"), key=lambda p: (p.name != "wayland.xml", p.name))
    if not files:
        die(f"{XML_DIR} boş")
    protocols = [(f.name, ET.parse(f).getroot()) for f in files]
    names = [i.get("name") for _, root in protocols for i in root.findall("interface")]
    unique(names, "protocols")
    known = set(names)
    out = [
        "// tools/protogen.py tarafından üretildi; elle düzenlemeyin.",
        "// Telif ve lisans bildirimleri kaynak XML'lerdedir (crates/wire/protocols/).",
    ]
    for file, root in protocols:
        out.append(f"\n// ---- {file} ----\n")
        out += [interface(i, known) for i in root.findall("interface")]
    out.append("\n/// Bilinen tüm arayüzler.")
    out.append("pub static ALL: &[&crate::Interface] = &[")
    out += [f"    &{ident(n)}::INTERFACE," for n in names]
    out.append("];")
    return "\n".join(out) + "\n", len(files), len(names)


def main():
    if sys.argv[1:] not in ([], ["--check"]):
        die("kullanım: protogen.py [--check]")
    text, files, count = generate()
    if sys.argv[1:]:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != text:
            die("proto.rs güncel değil; tools/protogen.py çalıştırın")
    else:
        OUT.write_text(text, encoding="utf-8")
    print(f"{files} protokol, {count} arayüz")


if __name__ == "__main__":
    main()

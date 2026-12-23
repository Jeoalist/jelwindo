//! proto.rs tablolarını wayland-scanner imza biçiminde yazar; tools/interop/run.sh, C tablolarıyla karşılaştırır.

use jw_wire::{ArgKind, Interface, Message, proto};

fn line(i: &Interface, tag: &str, m: &Message) -> String {
    let mut sig = if m.since > 1 { m.since.to_string() } else { String::new() };
    let mut types = Vec::new();
    for a in m.args {
        let (s, t) = match a {
            ArgKind::Int => ("i", None),
            ArgKind::Uint => ("u", None),
            ArgKind::Fixed => ("f", None),
            ArgKind::Str { nullable } => (if *nullable { "?s" } else { "s" }, None),
            ArgKind::Object { nullable, iface } => (if *nullable { "?o" } else { "o" }, *iface),
            ArgKind::NewId { iface: Some(i) } => ("n", Some(*i)),
            ArgKind::NewId { iface: None } => {
                types.extend(["-", "-"]);
                ("sun", None)
            }
            ArgKind::Array => ("a", None),
            ArgKind::Fd => ("h", None),
        };
        sig += s;
        types.push(t.map_or("-", |i| i.name));
    }
    format!("{} {tag} {} {sig} {}", i.name, m.name, types.join(","))
}

fn main() {
    for i in proto::ALL {
        println!("{} v{}", i.name, i.version);
        i.requests.iter().for_each(|m| println!("{}", line(i, "req", m)));
        i.events.iter().for_each(|m| println!("{}", line(i, "ev", m)));
    }
}

//! Pencere seçicileri için küçük düzenli ifade alt kümesi.
//!
//! Hyprland (RE2) gibi metnin TAMAMI eşleşmelidir. Destek: `^ $ . * + ? \` ve en dışta `(a|b)`.
//! Geri izleme yoktur (durum kümesi benzetimi): kötü niyetli desen sunucuyu oyalayamaz.

#[derive(Clone, Debug)]
struct Atom {
    /// None = herhangi bir karakter
    ch: Option<char>,
    optional: bool,
    repeat: bool,
}

#[derive(Clone, Debug)]
pub struct Pattern {
    alts: Vec<Vec<Atom>>,
}

impl Pattern {
    pub fn new(src: &str) -> Result<Pattern, String> {
        if src.len() > 1024 {
            return Err("pattern too long".into());
        }
        let mut s = src.strip_prefix('^').unwrap_or(src);
        if s.ends_with('$') && !s.ends_with("\\$") {
            s = &s[..s.len() - 1];
        }
        if s.starts_with('(') && s.ends_with(')') && !s.ends_with("\\)") {
            s = &s[1..s.len() - 1];
        }
        let mut alts = vec![Vec::new()];
        let mut it = s.chars();
        while let Some(c) = it.next() {
            let cur: &mut Vec<Atom> = alts.last_mut().expect("en az bir seçenek var");
            let ch = match c {
                '|' => {
                    alts.push(Vec::new());
                    continue;
                }
                '*' | '+' | '?' => {
                    let a = cur.last_mut().ok_or("nothing to repeat in pattern")?;
                    a.optional |= c != '+';
                    a.repeat |= c != '?';
                    continue;
                }
                '.' => None,
                '\\' => match it.next() {
                    Some(e) if !e.is_ascii_alphanumeric() => Some(e),
                    _ => return Err("unsupported escape in pattern".into()),
                },
                '(' | ')' | '[' | ']' | '{' | '}' | '^' | '$' => {
                    return Err(format!("unsupported '{c}' in pattern (escape it with \\)"));
                }
                c => Some(c),
            };
            cur.push(Atom { ch, optional: false, repeat: false });
        }
        Ok(Pattern { alts })
    }

    pub fn matches(&self, text: &str) -> bool {
        self.alts.iter().any(|a| run(a, text))
    }
}

fn run(atoms: &[Atom], text: &str) -> bool {
    let n = atoms.len();
    // on[i]: i. atomdan önceyiz
    let mut on = vec![false; n + 1];
    on[0] = true;
    let close = |on: &mut [bool]| {
        for i in 0..n {
            if on[i] && atoms[i].optional {
                on[i + 1] = true;
            }
        }
    };
    close(&mut on);
    for c in text.chars() {
        let mut next = vec![false; n + 1];
        for i in 0..n {
            if on[i] && atoms[i].ch.is_none_or(|a| a == c) {
                next[i + 1] = true;
                if atoms[i].repeat {
                    // Yinelemede atomun başına dönülür; `+` için bu ek eşleşme demektir.
                    next[i] = true;
                }
            }
        }
        close(&mut next);
        on = next;
        if !on.contains(&true) {
            return false;
        }
    }
    on[n]
}

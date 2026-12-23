//! Küçük, düzenli ifadeye benzeyen eşleştirici: `^`, `$`, `.*`, `\.` gibi kaçışlar ve düz metin.

/// Derlenmiş desen. `^`/`$` yoksa metnin herhangi bir yerinde aranır.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    source: String,
    /// `.*` ile ayrılmış düz metin parçaları; en az bir eleman.
    parts: Vec<String>,
    start: bool,
    end: bool,
}

impl Pattern {
    /// Her metin geçerli bir desendir; desteklenmeyen işleçler düz karakter sayılır.
    /// İkinci değer, düzenli ifade işleci sanılmış olabilecek ilk karakterdir (uyarı için).
    pub fn new(source: &str) -> (Pattern, Option<char>) {
        let mut parts = vec![String::new()];
        let (mut start, mut end) = (false, false);
        let mut suspicious = None;
        let mut chars = source.chars().enumerate().peekable();
        while let Some((i, c)) = chars.next() {
            let next = chars.peek().map(|&(_, c)| c);
            match (c, next) {
                ('^', _) if i == 0 => start = true,
                ('$', None) => end = true,
                ('.', Some('*')) => {
                    chars.next();
                    parts.push(String::new());
                }
                ('\\', Some(escaped)) => {
                    chars.next();
                    push(&mut parts, escaped);
                }
                _ => {
                    if "^$*+?()[]{}|\\".contains(c) {
                        suspicious = suspicious.or(Some(c));
                    }
                    push(&mut parts, c);
                }
            }
        }
        (Pattern { source: source.to_string(), parts, start, end }, suspicious)
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn is_match(&self, text: &str) -> bool {
        let last = self.parts.len() - 1;
        let mut rest = text;
        for (i, part) in self.parts.iter().enumerate() {
            let at_start = i == 0 && self.start;
            if i == last && self.end {
                return if at_start { rest == part } else { rest.ends_with(part.as_str()) };
            }
            // En soldaki eşleşme kalan parçalara en çok yeri bırakır; geri izleme gerekmez.
            let found = if at_start { rest.starts_with(part.as_str()).then_some(0) } else { rest.find(part.as_str()) };
            match found {
                Some(pos) => rest = &rest[pos + part.len()..],
                None => return false,
            }
        }
        true
    }
}

fn push(parts: &mut [String], c: char) {
    if let Some(p) = parts.last_mut() {
        p.push(c);
    }
}

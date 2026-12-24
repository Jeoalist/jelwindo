//! Compositor'ın IPC yanıtları için küçük JSON okuyucu.

#[derive(Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

const MAX_DEPTH: u32 = 32;
static NULL: Json = Json::Null;

impl Json {
    pub fn parse(t: &str) -> Option<Json> {
        let mut p = Parser { b: t.as_bytes(), i: 0 };
        let v = p.value(MAX_DEPTH)?;
        p.peek().is_none().then_some(v)
    }
    /// Alan yoksa `Null`.
    pub fn get(&self, k: &str) -> &Json {
        let Json::Obj(o) = self else { return &NULL };
        o.iter().find(|e| e.0 == k).map_or(&NULL, |e| &e.1)
    }
    pub fn items(&self) -> &[Json] {
        if let Json::Arr(a) = self { a } else { &[] }
    }
    pub fn num(&self) -> Option<f64> {
        if let Json::Num(n) = self { Some(*n) } else { None }
    }
    pub fn int(&self) -> Option<i32> {
        self.num().map(|n| n as i32)
    }
    pub fn str(&self) -> &str {
        if let Json::Str(s) = self { s } else { "" }
    }
    /// `true` ya da sıfırdan farklı sayı.
    pub fn truthy(&self) -> bool {
        matches!(self, Json::Bool(true)) || self.num().is_some_and(|n| n != 0.0)
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    /// Boşlukları geçer, sıradaki baytı tüketmeden verir.
    fn peek(&mut self) -> Option<u8> {
        while self.b.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
        self.b.get(self.i).copied()
    }
    fn eat(&mut self, c: u8) -> Option<()> {
        (self.peek()? == c).then(|| self.i += 1)
    }
    fn word(&mut self, w: &str, v: Json) -> Option<Json> {
        self.b[self.i..].starts_with(w.as_bytes()).then(|| self.i += w.len())?;
        Some(v)
    }
    fn list<T>(&mut self, end: u8, mut item: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        self.i += 1;
        let mut v = Vec::new();
        if self.eat(end).is_some() {
            return Some(v);
        }
        loop {
            v.push(item(self)?);
            if self.eat(b',').is_none() {
                return self.eat(end).map(|_| v);
            }
        }
    }
    fn value(&mut self, depth: u32) -> Option<Json> {
        let depth = depth.checked_sub(1)?;
        match self.peek()? {
            b'{' => self
                .list(b'}', |p| {
                    p.peek()?;
                    let k = p.string()?;
                    p.eat(b':')?;
                    Some((k, p.value(depth)?))
                })
                .map(Json::Obj),
            b'[' => self.list(b']', |p| p.value(depth)).map(Json::Arr),
            b'"' => self.string().map(Json::Str),
            b't' => self.word("true", Json::Bool(true)),
            b'f' => self.word("false", Json::Bool(false)),
            b'n' => self.word("null", Json::Null),
            _ => {
                let from = self.i;
                while self.b.get(self.i).is_some_and(|c| b"+-.eE0123456789".contains(c)) {
                    self.i += 1;
                }
                std::str::from_utf8(&self.b[from..self.i]).ok()?.parse().ok().map(Json::Num)
            }
        }
    }
    fn string(&mut self) -> Option<String> {
        (self.b.get(self.i) == Some(&b'"')).then(|| self.i += 1)?;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return Some(String::from_utf8_lossy(&out).into_owned()),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    out.push(match e {
                        b'n' => b'\n',
                        b't' => b'\t',
                        b'r' => b'\r',
                        b'b' => 8,
                        b'f' => 12,
                        b'u' => {
                            // Yalnızca çıktı adları kullanılır; vekil çiftleri birleştirmeye gerek yok.
                            let h = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
                            self.i += 4;
                            let c = char::from_u32(u32::from_str_radix(h, 16).ok()?).unwrap_or('\u{fffd}');
                            out.extend(c.encode_utf8(&mut [0; 4]).bytes());
                            continue;
                        }
                        c => c,
                    });
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_and_rejects_garbage() {
        let j = Json::parse(r#" {"a":[1,-2.5e1,true,null,{}],"b":"x\"\u00fc\n","c":[]} "#).unwrap();
        assert_eq!(j.get("a").items()[1].num(), Some(-25.0));
        assert!(j.get("a").items()[2].truthy() && !j.get("yok").truthy());
        assert_eq!(j.get("b").str(), "x\"ü\n");
        assert!(j.get("c").items().is_empty());
        for bad in ["", "{", "[1,]", "{\"a\"}", "[1] x", "\"\\u12", "tru", "unknown request", "-"] {
            assert!(Json::parse(bad).is_none(), "{bad}");
        }
        assert!(Json::parse(&"[".repeat(100_000)).is_none());
    }
}

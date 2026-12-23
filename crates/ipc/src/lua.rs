//! `hyprctl dispatch 'hl.dsp...'` için küçük Lua ifade okuyucu.
//!
//! Lua çalıştırılmaz: yalnızca tek bir `hl.dsp.<yol>(<sabitler>)` çağrısı okunur. Değişken,
//! işleç, fonksiyon ve birden çok deyim açık bir hatayla reddedilir.

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Num(f64),
    Bool(bool),
    Nil,
    Table(Vec<(String, Value)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// `hl.dsp.` öneki atılmış yol, ör. `window.move`
    pub path: String,
    pub args: Vec<Value>,
}

struct P<'a> {
    s: &'a str,
}

type R<T> = Result<T, String>;

/// `return`, `hl.dispatch(...)` sarmalayıcısı ve sondaki `;` isteğe bağlıdır.
pub fn parse_call(src: &str) -> R<Call> {
    let mut p = P { s: src };
    p.ws()?;
    let mut name = p.path()?;
    if name == "return" {
        name = p.path()?;
    }
    let wrapped = name == "hl.dispatch";
    if wrapped {
        p.expect("(")?;
        name = p.path()?;
    }
    let path = name
        .strip_prefix("hl.dsp.")
        .ok_or_else(|| format!("unsupported Lua: '{name}' (only a single hl.dsp.* call is understood)"))?
        .to_owned();
    p.expect("(")?;
    let mut args = Vec::new();
    if !p.eat(")")? {
        loop {
            args.push(p.value(0)?);
            if args.len() > 8 {
                return Err("too many arguments".into());
            }
            if !p.eat(",")? {
                break;
            }
        }
        p.expect(")")?;
    }
    if wrapped {
        p.expect(")")?;
    }
    p.eat(";")?;
    if !p.s.is_empty() {
        return Err("unsupported Lua: only a single hl.dsp.* call is understood".into());
    }
    Ok(Call { path, args })
}

impl P<'_> {
    fn ws(&mut self) -> R<()> {
        self.s = self.s.trim_start();
        if self.s.starts_with("--") { Err("Lua comments are not supported".into()) } else { Ok(()) }
    }

    fn eat(&mut self, t: &str) -> R<bool> {
        let Some(rest) = self.s.strip_prefix(t) else { return Ok(false) };
        self.s = rest;
        self.ws()?;
        Ok(true)
    }

    fn expect(&mut self, t: &str) -> R<()> {
        if self.eat(t)? {
            Ok(())
        } else {
            let near: String = self.s.chars().take(20).collect();
            Err(format!("Lua syntax: expected '{t}' near '{near}'"))
        }
    }

    fn take_while(&mut self, f: impl Fn(char) -> bool) -> R<String> {
        let n = self.s.find(|c| !f(c)).unwrap_or(self.s.len());
        let (a, rest) = self.s.split_at(n);
        self.s = rest;
        self.ws()?;
        Ok(a.to_owned())
    }

    fn path(&mut self) -> R<String> {
        let w = self.take_while(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')?;
        if w.is_empty() { Err("Lua syntax: expected a function call".into()) } else { Ok(w) }
    }

    fn value(&mut self, depth: u32) -> R<Value> {
        match self.s.chars().next() {
            Some('"' | '\'') => self.string().map(Value::Str),
            Some('[') if self.s.starts_with("[[") => {
                let end = self.s.find("]]").ok_or("Lua syntax: unterminated string")?;
                let v = self.s[2..end].to_owned();
                self.s = &self.s[end + 2..];
                self.ws()?;
                Ok(Value::Str(v))
            }
            Some('{') if depth < 4 => self.table(depth),
            Some(c) if c.is_ascii_digit() || matches!(c, '-' | '+' | '.') => {
                let t = self.take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '.'))?;
                match t.parse::<f64>() {
                    Ok(v) if v.is_finite() => Ok(Value::Num(v)),
                    _ => Err(format!("Lua syntax: bad number '{t}'")),
                }
            }
            _ => match self.path()?.as_str() {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                "nil" => Ok(Value::Nil),
                w => Err(format!("unsupported Lua value '{w}'")),
            },
        }
    }

    fn table(&mut self, depth: u32) -> R<Value> {
        self.expect("{")?;
        let mut out = Vec::new();
        while !self.eat("}")? {
            if out.len() >= 64 {
                return Err("Lua table too large".into());
            }
            let key = if !self.s.starts_with("[[") && self.eat("[")? {
                let k = self.string()?;
                self.expect("]")?;
                k
            } else {
                self.path()?
            };
            self.expect("=")?;
            out.push((key, self.value(depth + 1)?));
            if !self.eat(",")? && !self.eat(";")? {
                self.expect("}")?;
                break;
            }
        }
        Ok(Value::Table(out))
    }

    fn string(&mut self) -> R<String> {
        let mut it = self.s.char_indices();
        let q = match it.next() {
            Some((_, q @ ('"' | '\''))) => q,
            _ => return Err("Lua syntax: expected a string".into()),
        };
        let mut out = String::new();
        while let Some((i, c)) = it.next() {
            match c {
                c if c == q => {
                    self.s = &self.s[i + 1..];
                    self.ws()?;
                    return Ok(out);
                }
                '\\' => match it.next() {
                    Some((_, 'n')) => out.push('\n'),
                    Some((_, 't')) => out.push('\t'),
                    Some((_, e @ ('\\' | '"' | '\''))) => out.push(e),
                    _ => return Err("unsupported escape in Lua string".into()),
                },
                c => out.push(c),
            }
        }
        Err("Lua syntax: unterminated string".into())
    }
}

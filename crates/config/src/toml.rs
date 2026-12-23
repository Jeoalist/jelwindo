//! TOML 1.0 ayrıştırıcısı. Tarih/saat dışında dilin tamamı; her değer satır numarasını taşır.

/// İç içe dizi/satır içi tablo sınırı: kötü niyetli girdi yığını taşıramasın.
const MAX_DEPTH: u32 = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<Item>),
    Table(Table),
}

impl Value {
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Str(_) => "metin",
            Value::Int(_) => "tam sayı",
            Value::Float(_) => "ondalık sayı",
            Value::Bool(_) => "true/false",
            Value::Array(_) => "dizi",
            Value::Table(_) => "tablo",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub value: Value,
    pub line: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Origin {
    /// Yalnızca `[a.b]` içindeki `a` gibi, dolaylı oluştu; sonradan `[a]` açılabilir.
    #[default]
    Implicit,
    /// `[a]` başlığıyla açıldı.
    Header,
    /// `a.b = 1` ile oluştu; başlıkla yeniden açılamaz.
    Dotted,
    /// `{ ... }`: kapalı, eklenemez.
    Inline,
}

/// Dosyadaki sırayı koruyan tablo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub entries: Vec<(String, Item)>,
    origin: Origin,
}

impl Table {
    pub fn get(&self, key: &str) -> Option<&Item> {
        self.entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn position(&self, key: &str) -> Option<usize> {
        self.entries.iter().position(|(k, _)| k == key)
    }

    fn with_origin(origin: Origin) -> Table {
        Table { entries: Vec::new(), origin }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: u32,
    pub msg: String,
}

type Res<T> = Result<T, ParseError>;

pub fn parse(text: &str) -> Res<Table> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut p = Parser { s: text, pos: 0, line: 1 };
    let mut root = Table::with_origin(Origin::Header);
    // Geçerli tablonun kökten yolu; `[[x]]` için son elemana inilir.
    let mut current: Vec<String> = Vec::new();
    loop {
        p.skip_blank()?;
        let line = p.line;
        match p.peek() {
            None => return Ok(root),
            Some('[') => {
                p.bump();
                let is_array = p.eat('[');
                p.skip_ws();
                let path = p.key_path()?;
                if !p.eat(']') || (is_array && !p.eat(']')) {
                    let want = if is_array { "]]" } else { "]" };
                    return p.err(format!("tablo başlığı '{want}' ile kapanmalı"));
                }
                p.end_of_line()?;
                open_header(&mut root, &path, is_array, line)?;
                current = path;
            }
            Some(_) => {
                let (path, item) = p.key_value(0)?;
                p.end_of_line()?;
                let table = descend(&mut root, &current, line)?;
                insert_dotted(table, path, item, line)?;
            }
        }
    }
}

fn fail<T>(line: u32, msg: impl Into<String>) -> Res<T> {
    Err(ParseError { line, msg: msg.into() })
}

/// Yoldaki tablolara iner, eksikleri oluşturur; tablo dizilerinde son elemana girer.
fn descend<'a>(mut table: &'a mut Table, path: &[String], line: u32) -> Res<&'a mut Table> {
    for key in path {
        let idx = match table.position(key) {
            Some(i) => i,
            None => {
                let value = Value::Table(Table::default());
                table.entries.push((key.clone(), Item { value, line }));
                table.entries.len() - 1
            }
        };
        table = match &mut table.entries[idx].1.value {
            Value::Table(t) if t.origin != Origin::Inline => t,
            Value::Array(items) => match items.last_mut().map(|i| &mut i.value) {
                Some(Value::Table(t)) if t.origin != Origin::Inline => t,
                _ => return fail(line, format!("'{key}' bir tablo değil")),
            },
            _ => return fail(line, format!("'{key}' bir tablo değil ya da kapalı bir satır içi tablo")),
        };
    }
    Ok(table)
}

fn open_header(root: &mut Table, path: &[String], is_array: bool, line: u32) -> Res<()> {
    let Some((name, parents)) = path.split_last() else {
        return fail(line, "boş tablo adı");
    };
    let parent = descend(root, parents, line)?;
    let fresh = || Item { value: Value::Table(Table::with_origin(Origin::Header)), line };
    let Some(idx) = parent.position(name) else {
        let item = if is_array { Item { value: Value::Array(vec![fresh()]), line } } else { fresh() };
        parent.entries.push((name.clone(), item));
        return Ok(());
    };
    match &mut parent.entries[idx].1.value {
        // `x = [..]` ile yazılmış dizi, elemanları Header olmadığı için uzatılamaz.
        Value::Array(items)
            if is_array
                && matches!(items.last(), Some(Item { value: Value::Table(t), .. }) if t.origin == Origin::Header) =>
        {
            items.push(fresh());
            Ok(())
        }
        Value::Table(t) if !is_array && t.origin == Origin::Implicit => {
            t.origin = Origin::Header;
            Ok(())
        }
        _ => fail(line, format!("'{name}' daha önce tanımlanmış")),
    }
}

fn insert_dotted(mut table: &mut Table, mut path: Vec<String>, item: Item, line: u32) -> Res<()> {
    let Some(last) = path.pop() else {
        return fail(line, "boş anahtar");
    };
    for key in path {
        let idx = match table.position(&key) {
            Some(i) => i,
            None => {
                let value = Value::Table(Table::with_origin(Origin::Dotted));
                table.entries.push((key.clone(), Item { value, line }));
                table.entries.len() - 1
            }
        };
        table = match &mut table.entries[idx].1.value {
            Value::Table(t) if matches!(t.origin, Origin::Dotted | Origin::Implicit) => t,
            _ => return fail(line, format!("'{key}' daha önce tanımlanmış")),
        };
    }
    if table.position(&last).is_some() {
        return fail(line, format!("'{last}' anahtarı yineleniyor"));
    }
    table.entries.push((last, item));
    Ok(())
}

struct Parser<'a> {
    s: &'a str,
    pos: usize,
    line: u32,
}

impl<'a> Parser<'a> {
    fn err<T>(&self, msg: impl Into<String>) -> Res<T> {
        fail(self.line, msg)
    }

    fn rest(&self) -> &'a str {
        &self.s[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        self.line += u32::from(c == '\n');
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        let hit = self.peek() == Some(c);
        if hit {
            self.bump();
        }
        hit
    }

    fn eat_str(&mut self, s: &str) -> bool {
        let hit = self.rest().starts_with(s);
        if hit {
            self.pos += s.len();
            self.line += s.matches('\n').count() as u32;
        }
        hit
    }

    fn eat_newline(&mut self) -> bool {
        self.eat_str("\r\n") || self.eat_str("\n")
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.bump();
        }
    }

    fn skip_comment(&mut self) -> Res<()> {
        if self.peek() == Some('#') {
            while let Some(c) = self.peek() {
                if c == '\n' || self.rest().starts_with("\r\n") {
                    break;
                }
                if c.is_control() && c != '\t' {
                    return self.err("yorumda denetim karakteri");
                }
                self.bump();
            }
        }
        Ok(())
    }

    /// Boşluk, yorum ve satır sonlarını atlar.
    fn skip_blank(&mut self) -> Res<()> {
        loop {
            self.skip_ws();
            self.skip_comment()?;
            if !self.eat_newline() {
                return Ok(());
            }
        }
    }

    fn end_of_line(&mut self) -> Res<()> {
        self.skip_ws();
        self.skip_comment()?;
        match self.peek() {
            None => Ok(()),
            _ if self.eat_newline() => Ok(()),
            Some(c) => self.err(format!("satır sonu beklenirken {c:?} bulundu")),
        }
    }

    fn key_path(&mut self) -> Res<Vec<String>> {
        let mut path = Vec::new();
        loop {
            self.skip_ws();
            path.push(self.key()?);
            self.skip_ws();
            if path.len() > MAX_DEPTH as usize {
                return self.err("çok derin iç içe anahtar");
            }
            if !self.eat('.') {
                return Ok(path);
            }
        }
    }

    fn key(&mut self) -> Res<String> {
        match self.peek() {
            Some('"') => {
                self.bump();
                self.basic_string(false)
            }
            Some('\'') => {
                self.bump();
                self.literal_string(false)
            }
            _ => {
                let rest = self.rest();
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .unwrap_or(rest.len());
                if end == 0 {
                    return match self.peek() {
                        Some(c) => self.err(format!("anahtar beklenirken {c:?} bulundu")),
                        None => self.err("anahtar beklenirken dosya bitti"),
                    };
                }
                self.pos += end;
                Ok(rest[..end].to_string())
            }
        }
    }

    fn key_value(&mut self, depth: u32) -> Res<(Vec<String>, Item)> {
        let path = self.key_path()?;
        if !self.eat('=') {
            return self.err("anahtardan sonra '=' beklenir");
        }
        self.skip_ws();
        Ok((path, self.value(depth)?))
    }

    fn value(&mut self, depth: u32) -> Res<Item> {
        if depth > MAX_DEPTH {
            return self.err("çok derin iç içe değer");
        }
        let line = self.line;
        let value = match self.peek() {
            Some('"') => {
                self.bump();
                if self.eat_str("\"\"") {
                    self.eat_newline();
                    Value::Str(self.basic_string(true)?)
                } else {
                    Value::Str(self.basic_string(false)?)
                }
            }
            Some('\'') => {
                self.bump();
                if self.eat_str("''") {
                    self.eat_newline();
                    Value::Str(self.literal_string(true)?)
                } else {
                    Value::Str(self.literal_string(false)?)
                }
            }
            Some('[') => {
                self.bump();
                let mut items = Vec::new();
                loop {
                    self.skip_blank()?;
                    if self.eat(']') {
                        break;
                    }
                    items.push(self.value(depth + 1)?);
                    self.skip_blank()?;
                    if self.eat(']') {
                        break;
                    }
                    if !self.eat(',') {
                        return self.err("dizide ',' veya ']' beklenir");
                    }
                }
                Value::Array(items)
            }
            Some('{') => {
                self.bump();
                let mut table = Table::with_origin(Origin::Dotted);
                self.skip_ws();
                if !self.eat('}') {
                    loop {
                        let line = self.line;
                        let (path, item) = self.key_value(depth + 1)?;
                        insert_dotted(&mut table, path, item, line)?;
                        self.skip_ws();
                        if self.eat('}') {
                            break;
                        }
                        if !self.eat(',') {
                            return self.err("satır içi tabloda ',' veya '}' beklenir");
                        }
                    }
                }
                table.origin = Origin::Inline;
                Value::Table(table)
            }
            _ => self.scalar()?,
        };
        Ok(Item { value, line })
    }

    fn scalar(&mut self) -> Res<Value> {
        let rest = self.rest();
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || "+-_.:".contains(c)))
            .unwrap_or(rest.len());
        let word = &rest[..end];
        let value = match word {
            "" => return self.err("değer eksik"),
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => match number(word) {
                Some(v) => v,
                None if word.starts_with(|c: char| c.is_ascii_digit()) && (word.contains(':') || word.matches('-').count() == 2) => {
                    return self.err("tarih/saat değerleri desteklenmiyor");
                }
                None => return self.err(format!("geçersiz değer '{word}' (metinler tırnak içinde yazılır)")),
            },
        };
        self.pos += end;
        Ok(value)
    }

    fn literal_string(&mut self, multi: bool) -> Res<String> {
        let start = self.line;
        let mut out = String::new();
        loop {
            if self.close_quote('\'', multi, &mut out) {
                return Ok(out);
            }
            let c = self.string_char(multi, start)?;
            out.push(c);
        }
    }

    fn basic_string(&mut self, multi: bool) -> Res<String> {
        let start = self.line;
        let mut out = String::new();
        loop {
            if self.close_quote('"', multi, &mut out) {
                return Ok(out);
            }
            let c = self.string_char(multi, start)?;
            if c != '\\' {
                out.push(c);
                continue;
            }
            // Çok satırlıda satır sonu ters bölüsü: sonraki boşlukların hepsi atlanır.
            if multi {
                let trimmed = self.rest().trim_start_matches([' ', '\t']);
                if trimmed.starts_with('\n') || trimmed.starts_with("\r\n") {
                    while matches!(self.peek(), Some(' ' | '\t' | '\n')) || self.rest().starts_with("\r\n") {
                        self.bump();
                    }
                    continue;
                }
            }
            let c = match self.bump() {
                Some('b') => '\u{8}',
                Some('t') => '\t',
                Some('n') => '\n',
                Some('f') => '\u{c}',
                Some('r') => '\r',
                Some('"') => '"',
                Some('\\') => '\\',
                Some('u') => self.unicode_escape(4)?,
                Some('U') => self.unicode_escape(8)?,
                _ => return fail(start, "geçersiz kaçış dizisi (ters bölü için \\\\ yazın ya da 'tek tırnak' kullanın)"),
            };
            out.push(c);
        }
    }

    /// Kapanış tırnağını tüketir. Çok satırlıda `""""` ve `"""""` sonundaki fazlalık metne aittir.
    fn close_quote(&mut self, q: char, multi: bool, out: &mut String) -> bool {
        if !multi {
            return self.eat(q);
        }
        let run = self.rest().chars().take(5).take_while(|&c| c == q).count();
        if run < 3 {
            return false;
        }
        self.pos += run;
        out.extend(std::iter::repeat_n(q, run - 3));
        true
    }

    fn string_char(&mut self, multi: bool, start: u32) -> Res<char> {
        if multi && self.eat_newline() {
            return Ok('\n');
        }
        match self.peek() {
            None => fail(start, "metin kapanmamış (tırnak eksik)"),
            Some('\n') => fail(start, "metin satır sonunda kapanmamış (tırnak eksik)"),
            Some(c) if c.is_ascii_control() && c != '\t' => self.err("metinde denetim karakteri"),
            Some(c) => {
                self.bump();
                Ok(c)
            }
        }
    }

    fn unicode_escape(&mut self, digits: usize) -> Res<char> {
        let c = self
            .rest()
            .get(..digits)
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .and_then(char::from_u32);
        match c {
            Some(c) => {
                self.pos += digits;
                Ok(c)
            }
            None => self.err("geçersiz \\u kaçışı"),
        }
    }
}

fn number(word: &str) -> Option<Value> {
    let (sign, body) = match word.as_bytes().first()? {
        b'+' => (1.0, &word[1..]),
        b'-' => (-1.0, &word[1..]),
        _ => (1.0, word),
    };
    match body {
        "inf" => return Some(Value::Float(sign * f64::INFINITY)),
        "nan" => return Some(Value::Float(f64::NAN)),
        _ => {}
    }
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(digits) = body.strip_prefix(prefix) {
            if body.len() != word.len() || !digits_ok(digits, radix) {
                return None;
            }
            return i64::from_str_radix(&digits.replace('_', ""), radix).ok().map(Value::Int);
        }
    }
    let exp = body.find(['e', 'E']);
    let mantissa = &body[..exp.unwrap_or(body.len())];
    let (int, frac) = match mantissa.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (mantissa, None),
    };
    let leading_zero = int.len() > 1 && int.starts_with('0');
    if !digits_ok(int, 10) || leading_zero || frac.is_some_and(|f| !digits_ok(f, 10)) {
        return None;
    }
    if let Some(e) = exp {
        let e = &body[e + 1..];
        if !digits_ok(e.strip_prefix(['+', '-']).unwrap_or(e), 10) {
            return None;
        }
    }
    let clean = word.replace('_', "");
    if exp.is_none() && frac.is_none() {
        clean.parse().ok().map(Value::Int)
    } else {
        clean.parse().ok().map(Value::Float)
    }
}

/// Rakamlar arasında tek alt çizgiye izin verir.
fn digits_ok(s: &str, radix: u32) -> bool {
    !s.is_empty() && s.split('_').all(|g| !g.is_empty() && g.chars().all(|c| c.is_digit(radix)))
}

//! Just enough JSON for the signer's requests and replies: integers (no
//! fractions), strings, objects, arrays. A missing field reads as zero, as Go's
//! decoder leaves one.

pub(super) enum Json {
    Null,
    Bool,
    Num(i128),
    Str(Vec<u8>),
    Arr(Vec<Json>),
    Obj(Vec<(Vec<u8>, Json)>),
}

impl Json {
    pub(super) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(fields) => fields.iter().find(|(k, _)| k == key.as_bytes()).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Overwrites every string with zeros: the request carried a private key.
    pub(super) fn wipe(&mut self) {
        match self {
            Json::Str(s) => s.fill(0),
            Json::Arr(a) => a.iter_mut().for_each(Json::wipe),
            Json::Obj(o) => o.iter_mut().for_each(|(_, v)| v.wipe()),
            _ => {}
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

const BAD: &str = "the request is not JSON the signer reads";

impl Reader<'_> {
    fn space(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.space();
        self.b.get(self.i).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn word(&mut self, w: &[u8]) -> Result<(), String> {
        if self.b[self.i..].starts_with(w) {
            self.i += w.len();
            Ok(())
        } else {
            Err(BAD.into())
        }
    }

    fn value(&mut self, depth: u32) -> Result<Json, String> {
        if depth > 8 {
            return Err(BAD.into());
        }
        match self.peek().ok_or(BAD)? {
            b'{' => {
                self.i += 1;
                let mut fields = Vec::new();
                if self.eat(b'}') {
                    return Ok(Json::Obj(fields));
                }
                loop {
                    if self.peek() != Some(b'"') {
                        return Err(BAD.into());
                    }
                    let k = self.string()?;
                    if !self.eat(b':') {
                        return Err(BAD.into());
                    }
                    fields.push((k, self.value(depth + 1)?));
                    if self.eat(b'}') {
                        return Ok(Json::Obj(fields));
                    }
                    if !self.eat(b',') {
                        return Err(BAD.into());
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut items = Vec::new();
                if self.eat(b']') {
                    return Ok(Json::Arr(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    if self.eat(b']') {
                        return Ok(Json::Arr(items));
                    }
                    if !self.eat(b',') {
                        return Err(BAD.into());
                    }
                }
            }
            b'"' => Ok(Json::Str(self.string()?)),
            b't' => self.word(b"true").map(|_| Json::Bool),
            b'f' => self.word(b"false").map(|_| Json::Bool),
            b'n' => self.word(b"null").map(|_| Json::Null),
            _ => self.number(),
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let neg = self.b[self.i] == b'-';
        if neg {
            self.i += 1;
        }
        let start = self.i;
        let mut n: i128 = 0;
        while let Some(c @ b'0'..=b'9') = self.b.get(self.i).copied() {
            n = n.checked_mul(10).and_then(|n| n.checked_add((c - b'0') as i128)).ok_or("a number in the request is too large")?;
            self.i += 1;
        }
        if self.i == start {
            return Err(BAD.into());
        }
        if matches!(self.b.get(self.i), Some(b'.' | b'e' | b'E')) {
            return Err("a number in the request is not a whole one".into());
        }
        Ok(Json::Num(if neg { -n } else { n }))
    }

    fn string(&mut self) -> Result<Vec<u8>, String> {
        self.i += 1;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i).ok_or(BAD)?;
            self.i += 1;
            match c {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or(BAD)?;
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'u' => {
                            let h = self.b.get(self.i..self.i + 4).ok_or(BAD)?;
                            let code = u32::from_str_radix(std::str::from_utf8(h).map_err(|_| BAD)?, 16).map_err(|_| BAD)?;
                            self.i += 4;
                            let ch = char::from_u32(code).unwrap_or('\u{fffd}');
                            out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                        }
                        _ => out.push(e),
                    }
                }
                _ => out.push(c),
            }
        }
    }
}

pub(super) fn parse(b: &[u8]) -> Result<Json, String> {
    let mut r = Reader { b, i: 0 };
    let v = r.value(0)?;
    if r.peek().is_some() {
        return Err(BAD.into());
    }
    Ok(v)
}

/// An object written field by field, in the order given.
pub(super) struct Writer {
    s: String,
}

impl Writer {
    pub(super) fn new() -> Writer {
        Writer { s: String::from("{") }
    }

    fn name(&mut self, n: &str) {
        if self.s.len() > 1 {
            self.s.push(',');
        }
        quote(&mut self.s, n);
        self.s.push(':');
    }

    pub(super) fn num(&mut self, n: &str, v: i64) {
        self.name(n);
        let mut digits = [0u8; 20];
        let mut i = digits.len();
        let mut m = v.unsigned_abs();
        loop {
            i -= 1;
            digits[i] = b'0' + (m % 10) as u8;
            m /= 10;
            if m == 0 {
                break;
            }
        }
        if v < 0 {
            self.s.push('-');
        }
        self.s.push_str(std::str::from_utf8(&digits[i..]).unwrap());
    }

    pub(super) fn str(&mut self, n: &str, v: &str) {
        self.name(n);
        quote(&mut self.s, v);
    }

    pub(super) fn raw(&mut self, n: &str, v: &str) {
        self.name(n);
        self.s.push_str(v);
    }

    /// An array of objects, each written by `item`.
    pub(super) fn array<T>(&mut self, n: &str, items: impl Iterator<Item = T>, item: impl Fn(&mut Writer, T)) {
        self.name(n);
        self.s.push('[');
        for (i, x) in items.enumerate() {
            if i > 0 {
                self.s.push(',');
            }
            let mut w = Writer::new();
            item(&mut w, x);
            self.s.push_str(&w.finish());
        }
        self.s.push(']');
    }

    pub(super) fn finish(mut self) -> String {
        self.s.push('}');
        self.s
    }
}

fn quote(s: &mut String, v: &str) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    s.push('"');
    for c in v.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                s.push_str("\\u00");
                s.push(HEX[(c as usize) >> 4] as char);
                s.push(HEX[(c as usize) & 15] as char);
            }
            c => s.push(c),
        }
    }
    s.push('"');
}

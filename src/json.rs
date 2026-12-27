//! Маленький разбор JSON: без зависимостей, строки без экранирования не копируются.
use std::borrow::Cow;

#[derive(Debug, Clone, PartialEq)]
pub enum J<'a> {
    Null,
    Bool(bool),
    Num(f64),
    Str(Cow<'a, str>),
    Arr(Vec<J<'a>>),
    Obj(Vec<(Cow<'a, str>, J<'a>)>),
}

static NULL: J<'static> = J::Null;

impl<'a> J<'a> {
    pub fn parse(s: &'a str) -> Option<J<'a>> {
        let mut p = P { s: s.as_bytes(), src: s, i: 0 };
        p.ws();
        let v = p.val(0)?;
        p.ws();
        if p.i == p.s.len() { Some(v) } else { None }
    }
    /// Поле объекта; для отсутствующего - Null, чтобы цепочки не падали.
    pub fn get(&self, k: &str) -> &J<'a> {
        if let J::Obj(o) = self {
            for (n, v) in o {
                if n == k { return v; }
            }
        }
        // Null не содержит заимствований, поэтому годится для любого времени жизни
        unsafe { &*(&NULL as *const J<'static> as *const J<'a>) }
    }
    pub fn arr(&self) -> &[J<'a>] { if let J::Arr(a) = self { a } else { &[] } }
    pub fn obj(&self) -> &[(Cow<'a, str>, J<'a>)] { if let J::Obj(a) = self { a } else { &[] } }
    pub fn str(&self) -> &str { if let J::Str(s) = self { s } else { "" } }
    /// Число; числовые строки тоже понимает («50» в magnitudes у трейда).
    pub fn num(&self) -> Option<f64> {
        match self { J::Num(n) => Some(*n), J::Str(s) => s.trim().parse().ok(), _ => None }
    }
    pub fn bool(&self) -> bool { matches!(self, J::Bool(true)) }
    pub fn is_null(&self) -> bool { matches!(self, J::Null) }
}

struct P<'a> { s: &'a [u8], src: &'a str, i: usize }

impl<'a> P<'a> {
    fn ws(&mut self) { while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\n' | b'\r' | b'\t') { self.i += 1; } }
    fn eat(&mut self, c: u8) -> Option<()> { if *self.s.get(self.i)? == c { self.i += 1; Some(()) } else { None } }
    fn lit(&mut self, w: &str, v: J<'a>) -> Option<J<'a>> { if self.s[self.i..].starts_with(w.as_bytes()) { self.i += w.len(); Some(v) } else { None } }
    fn val(&mut self, depth: u32) -> Option<J<'a>> {
        if depth > 96 { return None; }
        match *self.s.get(self.i)? {
            b'{' => {
                self.i += 1;
                let mut o = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') { self.i += 1; return Some(J::Obj(o)); }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.ws(); self.eat(b':')?; self.ws();
                    let v = self.val(depth + 1)?;
                    o.push((k, v));
                    self.ws();
                    match *self.s.get(self.i)? { b',' => self.i += 1, b'}' => { self.i += 1; return Some(J::Obj(o)); } _ => return None }
                }
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') { self.i += 1; return Some(J::Arr(a)); }
                loop {
                    self.ws();
                    a.push(self.val(depth + 1)?);
                    self.ws();
                    match *self.s.get(self.i)? { b',' => self.i += 1, b']' => { self.i += 1; return Some(J::Arr(a)); } _ => return None }
                }
            }
            b'"' => Some(J::Str(self.string()?)),
            b't' => self.lit("true", J::Bool(true)),
            b'f' => self.lit("false", J::Bool(false)),
            b'n' => self.lit("null", J::Null),
            _ => {
                let b = self.i;
                while self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') { self.i += 1; }
                self.src[b..self.i].parse().ok().map(J::Num)
            }
        }
    }
    fn string(&mut self) -> Option<Cow<'a, str>> {
        self.eat(b'"')?;
        let b = self.i;
        while *self.s.get(self.i)? != b'"' && self.s[self.i] != b'\\' { self.i += 1; }
        if self.s[self.i] == b'"' { let r = &self.src[b..self.i]; self.i += 1; return Some(Cow::Borrowed(r)); }
        let mut o = String::from(&self.src[b..self.i]);
        loop {
            match *self.s.get(self.i)? {
                b'"' => { self.i += 1; return Some(Cow::Owned(o)); }
                b'\\' => {
                    self.i += 1;
                    let c = *self.s.get(self.i)?;
                    self.i += 1;
                    match c {
                        b'n' => o.push('\n'), b't' => o.push('\t'), b'r' => o.push('\r'), b'b' => o.push('\u{8}'), b'f' => o.push('\u{c}'),
                        b'u' => {
                            let mut u = self.hex4()?;
                            if (0xD800..0xDC00).contains(&u) && self.s.get(self.i) == Some(&b'\\') && self.s.get(self.i + 1) == Some(&b'u') {
                                self.i += 2;
                                let l = self.hex4()?;
                                u = if (0xDC00..0xE000).contains(&l) { 0x10000 + ((u - 0xD800) << 10) + (l - 0xDC00) } else { 0xFFFD };
                            }
                            o.push(char::from_u32(u).unwrap_or('\u{FFFD}'));
                        }
                        b'"' | b'\\' | b'/' => o.push(c as char),
                        _ => return None,
                    }
                }
                _ => {
                    let b = self.i;
                    while !matches!(*self.s.get(self.i)?, b'"' | b'\\') { self.i += 1; }
                    o.push_str(&self.src[b..self.i]);
                }
            }
        }
    }
    fn hex4(&mut self) -> Option<u32> {
        let h = self.src.get(self.i..self.i + 4)?;
        self.i += 4;
        u32::from_str_radix(h, 16).ok()
    }
}

/// Строка в кавычках с экранированием - для сборки запросов.
pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""), '\\' => o.push_str("\\\\"), '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn basics() {
        let j = J::parse(r#" {"a":[1,-2.5,"x\u0041\n\ud83d\ude00"],"b":{"c":true,"d":null},"e":"50"} "#).unwrap();
        assert_eq!(j.get("a").arr()[1].num(), Some(-2.5));
        assert_eq!(j.get("a").arr()[2].str(), "xA\n😀");
        assert!(j.get("b").get("c").bool());
        assert!(j.get("нет").get("тоже").is_null());
        assert_eq!(j.get("e").num(), Some(50.0));
        for bad in ["{", "[1,]", "\"abc", "{\"a\":}", "1 2", "", "\"\\u12\"", "[\"\\x\"]"] { assert!(J::parse(bad).is_none(), "{bad}"); }
        assert!(J::parse(&"[".repeat(5000)).is_none());
        assert_eq!(J::parse(&quote("a\"\\\n\u{1}ж")).unwrap().str(), "a\"\\\n\u{1}ж");
    }
}

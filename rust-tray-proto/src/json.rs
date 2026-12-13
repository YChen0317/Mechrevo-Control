//! Small bounded JSON codec. Keep numeric tokens exact, including 0 vs 0.0.
use std::fmt::{self, Write};

#[derive(Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn object<const N: usize>(fields: [(&str, Self); N]) -> Self {
        Self::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    pub fn get(&self, name: &str) -> &Self {
        self.field(name).unwrap_or(&Self::Null)
    }

    pub fn field(&self, name: &str) -> Option<&Self> {
        if let Self::Object(fields) = self {
            for (key, value) in fields {
                if key == name {
                    return Some(value);
                }
            }
        }
        None
    }

    pub fn text(&self) -> Option<&str> {
        if let Self::Str(s) = self {
            Some(s)
        } else {
            None
        }
    }

    pub fn boolean(&self) -> Option<bool> {
        if let Self::Bool(value) = self {
            Some(*value)
        } else {
            None
        }
    }

    pub fn integer(&self) -> Option<u64> {
        if let Self::Number(n) = self {
            n.parse().ok()
        } else {
            None
        }
    }

    pub fn decimal(&self) -> Option<f64> {
        if let Self::Number(n) = self {
            n.parse().ok().filter(|x: &f64| x.is_finite())
        } else {
            None
        }
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let mut p = Parser(std::str::from_utf8(bytes).ok()?);
        let value = p.value(0)?;
        p.space();
        p.0.is_empty().then_some(value)
    }
}

impl From<&str> for Json {
    fn from(s: &str) -> Self {
        Self::Str(s.to_owned())
    }
}
impl From<bool> for Json {
    fn from(b: bool) -> Self {
        Self::Bool(b)
    }
}
impl From<u64> for Json {
    fn from(n: u64) -> Self {
        Self::Number(n.to_string())
    }
}
impl From<u32> for Json {
    fn from(n: u32) -> Self {
        Self::from(u64::from(n))
    }
}
impl TryFrom<f64> for Json {
    type Error = ();
    fn try_from(n: f64) -> Result<Self, ()> {
        if n.is_finite() {
            Ok(Self::Number(format!("{n:?}")))
        } else {
            Err(())
        }
    }
}
impl<T: Into<Json>> From<Option<T>> for Json {
    fn from(v: Option<T>) -> Self {
        v.map(Into::into).unwrap_or(Self::Null)
    }
}

fn quote(s: &str, out: &mut fmt::Formatter<'_>) -> fmt::Result {
    out.write_char('"')?;
    for c in s.chars() {
        match c {
            '"' => out.write_str("\\\"")?,
            '\\' => out.write_str("\\\\")?,
            '\n' => out.write_str("\\n")?,
            '\r' => out.write_str("\\r")?,
            '\t' => out.write_str("\\t")?,
            '\0'..='\x1f' => write!(out, "\\u{:04x}", c as u32)?,
            _ => out.write_char(c)?,
        }
    }
    out.write_char('"')
}

impl fmt::Display for Json {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => out.write_str("null"),
            Self::Bool(v) => v.fmt(out),
            Self::Number(n) => out.write_str(n),
            Self::Str(s) => quote(s, out),
            Self::Array(items) => {
                out.write_char('[')?;
                for (i, v) in items.iter().enumerate() {
                    if i != 0 {
                        out.write_char(',')?;
                    }
                    v.fmt(out)?;
                }
                out.write_char(']')
            }
            Self::Object(fields) => {
                out.write_char('{')?;
                for (i, (k, v)) in fields.iter().enumerate() {
                    if i != 0 {
                        out.write_char(',')?;
                    }
                    quote(k, out)?;
                    out.write_char(':')?;
                    v.fmt(out)?;
                }
                out.write_char('}')
            }
        }
    }
}

struct Parser<'a>(&'a str);
impl Parser<'_> {
    fn space(&mut self) {
        self.0 = self.0.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    fn take(&mut self, s: &str) -> bool {
        if let Some(rest) = self.0.strip_prefix(s) {
            self.0 = rest;
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: u8) -> Option<Json> {
        self.space();
        if depth >= 32 && self.0.starts_with(['{', '[']) {
            return None;
        }
        if self.take("{") {
            let mut fields = Vec::new();
            self.space();
            if !self.take("}") {
                loop {
                    self.space();
                    let key = self.string()?;
                    self.space();
                    if !self.take(":") || fields.iter().any(|(k, _)| k == &key) {
                        return None;
                    }
                    fields.push((key, self.value(depth + 1)?));
                    self.space();
                    if self.take("}") {
                        break;
                    }
                    if !self.take(",") {
                        return None;
                    }
                }
            }
            Some(Json::Object(fields))
        } else if self.take("[") {
            let mut items = Vec::new();
            self.space();
            if !self.take("]") {
                loop {
                    items.push(self.value(depth + 1)?);
                    self.space();
                    if self.take("]") {
                        break;
                    }
                    if !self.take(",") {
                        return None;
                    }
                }
            }
            Some(Json::Array(items))
        } else if self.take("null") {
            Some(Json::Null)
        } else if self.take("true") {
            Some(Json::Bool(true))
        } else if self.take("false") {
            Some(Json::Bool(false))
        } else if self.0.starts_with('"') {
            Some(Json::Str(self.string()?))
        } else {
            let start = self.0;
            self.take("-");
            if !self.take("0") {
                self.digits()?;
            }
            if self.take(".") {
                self.digits()?;
            }
            if self.take("e") || self.take("E") {
                if !self.take("-") {
                    self.take("+");
                }
                self.digits()?;
            }
            let token = &start[..start.len() - self.0.len()];
            token
                .parse::<f64>()
                .ok()?
                .is_finite()
                .then(|| Json::Number(token.to_owned()))
        }
    }

    fn digits(&mut self) -> Option<()> {
        let len = self.0.len();
        self.0 = self.0.trim_start_matches(|c: char| c.is_ascii_digit());
        (self.0.len() < len).then_some(())
    }

    fn hex(&mut self) -> Option<u32> {
        let (hex, rest) = self.0.split_at_checked(4)?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.0 = rest;
        u32::from_str_radix(hex, 16).ok()
    }

    fn pop(&mut self) -> Option<char> {
        let c = self.0.chars().next()?;
        self.0 = &self.0[c.len_utf8()..];
        Some(c)
    }

    fn string(&mut self) -> Option<String> {
        if !self.take("\"") {
            return None;
        }
        let mut out = String::new();
        loop {
            out.push(match self.pop()? {
                '"' => return Some(out),
                '\\' => match self.pop()? {
                    c @ ('"' | '/' | '\\') => c,
                    'b' => '\x08',
                    'f' => '\x0c',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'u' => {
                        let mut cp = self.hex()?;
                        if (0xd800..=0xdbff).contains(&cp) {
                            if !self.take("\\u") {
                                return None;
                            }
                            let lo = self.hex()?;
                            if !(0xdc00..=0xdfff).contains(&lo) {
                                return None;
                            }
                            cp = 0x10000 + ((cp - 0xd800) << 10) + lo - 0xdc00;
                        }
                        char::from_u32(cp)?
                    }
                    _ => return None,
                },
                '\0'..='\x1f' => return None,
                c => c,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_surrogates() {
        let j = Json::parse(br#""\u96ea\ud83d\ude00\"\\\/\b\f\n\r\t\u0000""#).unwrap();
        assert_eq!(j.text(), Some("雪😀\"\\/\x08\x0c\n\r\t\0"));
        assert_eq!(Json::parse(j.to_string().as_bytes()), Some(j));
    }

    #[test]
    fn numbers_and_zero() {
        let s = r#"{"x":[0,0.0,false,null,-0.15e+3,1E-9,18446744073709551615]}"#;
        assert_eq!(Json::parse(s.as_bytes()).unwrap().to_string(), s);
        assert_eq!(Json::try_from(0.0).unwrap().to_string(), "0.0");
        assert_eq!(Json::from(Some(false)).to_string(), "false");
        assert_eq!(Json::from(None::<u32>), Json::Null);
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(Json::try_from(x).is_err());
        }
    }

    #[test]
    fn depth_counts_containers_including_empty_ones() {
        for (open, close, leaf) in [
            ("[", "]", "[]"),
            ("{\"k\":", "}", "{}"),
            ("[", "]", "{}"),
            ("{\"k\":", "}", "[]"),
        ] {
            for levels in [31, 32] {
                for end in [leaf, "0"] {
                    let s = format!("{} {end}{}", open.repeat(levels), close.repeat(levels));
                    assert_eq!(
                        Json::parse(s.as_bytes()).is_some(),
                        levels == 31 || end == "0"
                    );
                }
            }
        }
    }

    #[test]
    fn reject_malformed() {
        for s in [
            "",
            "01",
            "-01",
            "+1",
            "1.",
            "1e+",
            ".1",
            "NaN",
            "Inf",
            "-Infinity",
            "1e999",
            "[]x",
            "[1,]",
            "{,}",
            r#"{"a":1,"\u0061":2}"#,
            r#""\uD800""#,
            r#""\uDE00""#,
            r#""\u+123""#,
            r#""\x12""#,
            "\"\n\"",
            "\u{feff}{}",
            "true false",
            "[true false]",
            r#"{"a":1,}"#,
        ] {
            assert!(Json::parse(s.as_bytes()).is_none(), "{s}");
        }
        assert!(Json::parse(&[0xff]).is_none());
        assert!(Json::parse(&[b'['; 4096]).is_none());
    }
}

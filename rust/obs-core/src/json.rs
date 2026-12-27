//! JSON writer and reader for `Data` and `Value`.
//!
//! The C code uses a JSON library for profiles, scene collections and
//! import/export. This module covers that with no external crate:
//! `to_json` / `to_json_pretty` write a `Value`, `from_json` parses text
//! back into a `Value`. Object keys are written in sorted order (`Data` is a
//! `BTreeMap`), and `null` maps to `Value::None`.

use crate::data::{Data, Value};
use crate::error::{ObsError, Result};

/// Compact JSON for a value.
pub fn to_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out, None, 0);
    out
}

/// JSON with two-space indentation for profiles and scene collections.
pub fn to_json_pretty(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out, Some(2), 0);
    out
}

/// Compact JSON for a settings object.
pub fn data_to_json(data: &Data) -> String {
    to_json(&Value::Object(data.clone()))
}

/// Pretty JSON for a settings object.
pub fn data_to_json_pretty(data: &Data) -> String {
    to_json_pretty(&Value::Object(data.clone()))
}

/// Parse JSON text into a `Value`.
pub fn from_json(text: &str) -> Result<Value> {
    let mut parser = Parser {
        src: text.as_bytes(),
        text,
        pos: 0,
        depth: 0,
    };
    parser.skip_ws();
    let value = parser.value()?;
    parser.skip_ws();
    if parser.pos != parser.src.len() {
        return Err(parser.err("trailing characters after JSON value"));
    }
    Ok(value)
}

/// Parse JSON text whose top-level value is an object, as settings.
pub fn data_from_json(text: &str) -> Result<Data> {
    match from_json(text)? {
        Value::Object(data) => Ok(data),
        _ => Err(ObsError::Parse(
            "top-level JSON value must be an object".to_string(),
        )),
    }
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn newline(out: &mut String, indent: Option<usize>, depth: usize) {
    if let Some(step) = indent {
        out.push('\n');
        for _ in 0..step * depth {
            out.push(' ');
        }
    }
}

fn write_value(value: &Value, out: &mut String, indent: Option<usize>, depth: usize) {
    match value {
        Value::None => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(v) => out.push_str(&v.to_string()),
        Value::Float(v) => {
            if v.is_finite() {
                // `{:?}` keeps the decimal point, so "440.0" parses back as
                // a float and not as an integer.
                out.push_str(&format!("{v:?}"));
            } else {
                out.push_str("null");
            }
        }
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, indent, depth + 1);
                write_value(item, out, indent, depth + 1);
            }
            newline(out, indent, depth);
            out.push(']');
        }
        Value::Object(data) => {
            if data.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (i, (key, item)) in data.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, indent, depth + 1);
                write_string(out, key);
                out.push(':');
                if indent.is_some() {
                    out.push(' ');
                }
                write_value(item, out, indent, depth + 1);
            }
            newline(out, indent, depth);
            out.push('}');
        }
    }
}

const MAX_DEPTH: usize = 64;

struct Parser<'a> {
    src: &'a [u8],
    text: &'a str,
    pos: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn err(&self, message: &str) -> ObsError {
        ObsError::Parse(format!("{message} at byte {}", self.pos))
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn expect(&mut self, byte: u8) -> Result<()> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.err(&format!("expected `{}`", byte as char)))
        }
    }

    fn literal(&mut self, word: &str, value: Value) -> Result<Value> {
        if self.src[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(self.err("invalid literal"))
        }
    }

    fn value(&mut self) -> Result<Value> {
        let Some(b) = self.peek() else {
            return Err(self.err("unexpected end of input"));
        };
        match b {
            b'n' => self.literal("null", Value::None),
            b't' => self.literal("true", Value::Bool(true)),
            b'f' => self.literal("false", Value::Bool(false)),
            b'"' => Ok(Value::String(self.string()?)),
            b'[' => self.array(),
            b'{' => self.object(),
            b'-' | b'0'..=b'9' => self.number(),
            _ => Err(self.err("unexpected character")),
        }
    }

    fn array(&mut self) -> Result<Value> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err("JSON is nested too deep"));
        }
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.err("expected `,` or `]` in array")),
            }
        }
        self.depth -= 1;
        Ok(Value::Array(items))
    }

    fn object(&mut self) -> Result<Value> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err("JSON is nested too deep"));
        }
        self.expect(b'{')?;
        let mut data = Data::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            self.depth -= 1;
            return Ok(Value::Object(data));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("expected string key in object"));
            }
            let key = self.string()?;
            self.skip_ws();
            self.expect(b':')?;
            self.skip_ws();
            let value = self.value()?;
            data.set(&key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => return Err(self.err("expected `,` or `}` in object")),
            }
        }
        self.depth -= 1;
        Ok(Value::Object(data))
    }

    fn hex4(&mut self) -> Result<u32> {
        if self.pos + 4 > self.src.len() {
            return Err(self.err("short \\u escape"));
        }
        let mut value = 0u32;
        for _ in 0..4 {
            let b = self.src[self.pos];
            self.pos += 1;
            let digit = match b {
                b'0'..=b'9' => (b - b'0') as u32,
                b'a'..=b'f' => (b - b'a' + 10) as u32,
                b'A'..=b'F' => (b - b'A' + 10) as u32,
                _ => return Err(self.err("invalid \\u escape")),
            };
            value = value * 16 + digit;
        }
        Ok(value)
    }

    fn string(&mut self) -> Result<String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let Some(b) = self.peek() else {
                return Err(self.err("unterminated string"));
            };
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(esc) = self.peek() else {
                        return Err(self.err("unterminated escape"));
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&first) {
                                // High surrogate: needs a following \uXXXX.
                                if !self.src[self.pos..].starts_with(b"\\u") {
                                    return Err(self.err("unpaired high surrogate"));
                                }
                                self.pos += 2;
                                let second = self.hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&second) {
                                    return Err(self.err("invalid low surrogate"));
                                }
                                0x1_0000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                            } else {
                                first
                            };
                            let ch = char::from_u32(code)
                                .ok_or_else(|| self.err("invalid unicode escape"))?;
                            out.push(ch);
                        }
                        _ => return Err(self.err("invalid escape")),
                    }
                }
                0x00..=0x1f => return Err(self.err("control character in string")),
                0x20..=0x7f => {
                    out.push(b as char);
                    self.pos += 1;
                }
                _ => {
                    // Multi-byte UTF-8: copy one whole character.
                    let rest = std::str::from_utf8(&self.src[self.pos..])
                        .map_err(|_| self.err("invalid UTF-8 in string"))?;
                    let ch = rest.chars().next().ok_or_else(|| self.err("invalid UTF-8"))?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn number(&mut self) -> Result<Value> {
        let start = self.pos;
        let mut is_float = false;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.pos == digits_start {
            return Err(self.err("invalid number"));
        }
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            let frac_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == frac_start {
                return Err(self.err("invalid number fraction"));
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(self.err("invalid number exponent"));
            }
        }
        let raw = &self.text[start..self.pos];
        if !is_float {
            if let Ok(int) = raw.parse::<i64>() {
                return Ok(Value::Int(int));
            }
        }
        let float = raw
            .parse::<f64>()
            .map_err(|_| self.err("invalid number"))?;
        if !float.is_finite() {
            return Err(self.err("number out of range"));
        }
        Ok(Value::Float(float))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data;

    #[test]
    fn roundtrip_all_value_kinds() {
        let mut nested = Data::new();
        nested.set("volume", 0.25f64);
        nested.set("count", 3i64);
        let data = data! {
            "none" => Value::None,
            "yes" => true,
            "no" => false,
            "int" => -42i64,
            "float" => 440.0f64,
            "tiny" => 1.5e-9f64,
            "text" => "hello \"world\"\nline\ttab \\ / \u{1}",
            "unicode" => "snowman \u{2603} emoji \u{1F600}",
            "nested" => Value::Object(nested),
            "list" => Value::Array(vec![Value::Int(1), Value::String("two".into()), Value::Bool(true)]),
        };
        for text in [to_json(&Value::Object(data.clone())), to_json_pretty(&Value::Object(data.clone()))] {
            let back = from_json(&text).unwrap();
            assert_eq!(back, Value::Object(data.clone()), "text was: {text}");
        }
    }

    #[test]
    fn float_stays_float() {
        let parsed = data_from_json(r#"{"a": 440.0, "b": 2, "c": 1e3}"#).unwrap();
        assert_eq!(parsed.get("a"), Some(&Value::Float(440.0)));
        assert_eq!(parsed.get("b"), Some(&Value::Int(2)));
        assert_eq!(parsed.get("c"), Some(&Value::Float(1000.0)));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(from_json("").is_err());
        assert!(from_json("{").is_err());
        assert!(from_json("[1, 2,]").is_err());
        assert!(from_json("{\"a\": 1} extra").is_err());
        assert!(from_json("{\"a\": \"unterminated}").is_err());
        assert!(from_json("nope").is_err());
        assert!(from_json("[1, 2").is_err());
        assert!(from_json("{\"a\": 01x}").is_err());
        assert!(data_from_json("[1]").is_err());
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        assert!(from_json(&deep).is_err());
    }

    #[test]
    fn parses_escapes_and_surrogates() {
        let v = from_json(r#""a\u0041\u2603\ud83d\ude00""#).unwrap();
        assert_eq!(v, Value::String("aA\u{2603}\u{1F600}".to_string()));
        let parsed = data_from_json(r#"{ "k": "v\/w" }"#).unwrap();
        assert_eq!(parsed.get_string("k"), Some("v/w"));
    }
}

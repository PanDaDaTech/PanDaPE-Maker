//! A very small JSON reader and writer.
//!
//! PanDa PE stores two flat objects (settings and last-run state) and one
//! nested object per exported log summary. Pulling in a full serialisation
//! framework for that would add a proc-macro dependency to a crate that is
//! otherwise dependency free, which keeps both the build and the binary's
//! static import surface lean for Windows 7 (stable MSVC + YY-Thunks).
//!
//! The supported subset is deliberately narrow:
//!
//! * one object at the top level,
//! * string, number, boolean and null values,
//! * `//` line comments and `/* ... */` block comments wherever whitespace is
//!   allowed, so hand-edited files can carry Chinese explanations,
//! * trailing commas before `}`,
//! * nested objects and arrays are read for tolerance but not written.
//!
//! Everything outside the subset is treated as an absent key rather than an
//! error, so a settings file written by a future version never prevents the
//! application from starting.

use std::collections::BTreeMap;

/// What a value can be in the supported subset.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        self.as_f64().filter(|v| *v >= 0.0).map(|v| v.round() as u64)
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.as_f64().map(|v| v.round() as i64)
    }

    pub fn as_f32(&self) -> Option<f32> {
        self.as_f64().map(|v| v as f32)
    }
}

/// A flat, ordered object.
pub type Object = BTreeMap<String, Value>;

/// Serialises a flat object with two-space indentation and a trailing newline.
pub fn write_object(object: &Object) -> String {
    if object.is_empty() {
        return "{}\n".to_string();
    }

    let mut out = String::from("{\n");
    for (index, (key, value)) in object.iter().enumerate() {
        out.push_str("  ");
        write_string(&mut out, key);
        out.push_str(": ");
        write_value(&mut out, value);
        if index + 1 != object.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("}\n");
    out
}

fn write_value(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => {
            if number.fract() == 0.0 && number.abs() < 9.0e15 {
                out.push_str(&format!("{}", *number as i64));
            } else {
                out.push_str(&format!("{number}"));
            }
        }
        Value::String(text) => write_string(out, text),
    }
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Reads the top-level object. Returns an empty object when the text is not a
/// valid flat object, so a corrupt file degrades to defaults.
pub fn read_object(text: &str) -> Object {
    // A byte-order mark is not JSON whitespace, and it is the one byte that
    // silently costs every setting in the file: Notepad, PowerShell's
    // `Set-Content -Encoding UTF8` and most editors on Windows all write one,
    // and without this the object fails to parse, `unwrap_or_default` returns
    // an empty map, and every preference reverts to its default with nothing
    // anywhere saying so.
    let text = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    let mut parser = Parser {
        bytes: text.chars().collect(),
        position: 0,
    };
    parser.parse_object().unwrap_or_default()
}

/// `U+FEFF` — what a byte-order mark decodes to, and the only non-JSON
/// character this reader tolerates ahead of the opening brace.
const BYTE_ORDER_MARK: char = '\u{feff}';

struct Parser {
    bytes: Vec<char>,
    position: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.bytes.get(self.position).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek();
        if ch.is_some() {
            self.position += 1;
        }
        ch
    }

    fn skip_whitespace(&mut self) {
        loop {
            while matches!(self.peek(), Some(' ' | '\t' | '\n' | '\r')) {
                self.position += 1;
            }
            if self.peek() == Some('/')
                && self.bytes.get(self.position + 1).copied() == Some('/')
            {
                while let Some(ch) = self.peek() {
                    if ch == '\n' {
                        break;
                    }
                    self.position += 1;
                }
                continue;
            }
            if self.peek() == Some('/')
                && self.bytes.get(self.position + 1).copied() == Some('*')
            {
                self.position += 2;
                while self.peek().is_some() {
                    if self.peek() == Some('*')
                        && self.bytes.get(self.position + 1).copied() == Some('/')
                    {
                        self.position += 2;
                        break;
                    }
                    self.position += 1;
                }
                continue;
            }
            break;
        }
    }

    fn expect(&mut self, expected: char) -> Option<()> {
        self.skip_whitespace();
        if self.peek() == Some(expected) {
            self.position += 1;
            Some(())
        } else {
            None
        }
    }

    fn parse_object(&mut self) -> Option<Object> {
        let mut object = Object::new();
        self.expect('{')?;
        loop {
            self.skip_whitespace();
            if self.peek() == Some('}') {
                self.position += 1;
                return Some(object);
            }

            let key = self.parse_string()?;
            self.expect(':')?;
            self.skip_whitespace();
            let value = self.parse_value()?;
            object.insert(key, value);

            self.skip_whitespace();
            match self.bump() {
                Some(',') => continue,
                Some('}') => return Some(object),
                _ => return None,
            }
        }
    }

    fn parse_value(&mut self) -> Option<Value> {
        self.skip_whitespace();
        match self.peek()? {
            '{' => {
                // Read and discard the nested object; the application keeps its
                // configuration flat but must not choke on a nested file.
                self.skip_composite('{', '}')?;
                Some(Value::Null)
            }
            '[' => {
                self.skip_composite('[', ']')?;
                Some(Value::Null)
            }
            '"' => Some(Value::String(self.parse_string()?)),
            't' => {
                self.expect_literal("true")?;
                Some(Value::Bool(true))
            }
            'f' => {
                self.expect_literal("false")?;
                Some(Value::Bool(false))
            }
            'n' => {
                self.expect_literal("null")?;
                Some(Value::Null)
            }
            _ => self.parse_number(),
        }
    }

    fn expect_literal(&mut self, literal: &str) -> Option<()> {
        for expected in literal.chars() {
            if self.bump()? != expected {
                return None;
            }
        }
        Some(())
    }

    fn skip_composite(&mut self, open: char, close: char) -> Option<()> {
        let mut depth = 0usize;
        loop {
            match self.bump()? {
                '"' => {
                    // Skip over a string without interpreting its contents.
                    loop {
                        match self.bump()? {
                            '\\' => {
                                self.bump()?;
                            }
                            '"' => break,
                            _ => {}
                        }
                    }
                }
                c if c == open => depth += 1,
                c if c == close => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(());
                    }
                }
                _ => {}
            }
        }
    }

    fn parse_number(&mut self) -> Option<Value> {
        let start = self.position;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit() || "+-.eE".contains(c)) {
            self.position += 1;
        }
        let text: String = self.bytes[start..self.position].iter().collect();
        text.parse::<f64>().ok().map(Value::Number)
    }

    fn parse_string(&mut self) -> Option<String> {
        self.skip_whitespace();
        self.expect('"')?;
        let mut out = String::new();
        loop {
            match self.bump()? {
                '"' => return Some(out),
                '\\' => match self.bump()? {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{8}'),
                    'f' => out.push('\u{c}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let mut code = 0u32;
                        for _ in 0..4 {
                            code = code * 16 + self.bump()?.to_digit(16)?;
                        }
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                    }
                    other => out.push(other),
                },
                ch => out.push(ch),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Object {
        let mut object = Object::new();
        object.insert("theme".into(), Value::String("dark".into()));
        object.insert("hue".into(), Value::Number(250.0));
        object.insert("checksum".into(), Value::Bool(true));
        object.insert("label".into(), Value::String("PanDaPE-USB".into()));
        object.insert("phases".into(), Value::Number(3.0));
        object
    }

    #[test]
    fn writes_a_readable_object() {
        let text = write_object(&sample());
        // The object is a `BTreeMap`, so the members come out in key order.
        assert_eq!(
            text,
            "{\n  \
             \"checksum\": true,\n  \
             \"hue\": 250,\n  \
             \"label\": \"PanDaPE-USB\",\n  \
             \"phases\": 3,\n  \
             \"theme\": \"dark\"\n}\n"
        );
        assert!(text.starts_with("{\n"));
        assert!(text.ends_with("}\n"));
        // No trailing comma on the last member.
        assert!(!text.contains(",\n}"));
    }

    #[test]
    fn round_trips() {
        let text = write_object(&sample());
        let parsed = read_object(&text);
        assert_eq!(parsed, sample());
    }

    #[test]
    fn numbers_stay_integers_when_whole() {
        let mut object = Object::new();
        object.insert("five".into(), Value::Number(5.0));
        object.insert("half".into(), Value::Number(0.5));
        let text = write_object(&object);
        assert!(text.contains("\"five\": 5"));
        assert!(text.contains("\"half\": 0.5"));
    }

    #[test]
    fn escapes_are_symmetric() {
        let mut object = Object::new();
        object.insert(
            "path".into(),
            Value::String("C:\\Program Files\\\"PanDa\"\n".into()),
        );
        let text = write_object(&object);
        assert!(text.contains("\\\\Program Files\\\\"));
        assert_eq!(read_object(&text), object);
    }

    #[test]
    fn keeps_non_ascii_verbatim() {
        let mut object = Object::new();
        object.insert("label".into(), Value::String("金士顿 DTX 32G".into()));
        let text = write_object(&object);
        assert!(text.contains("金士顿 DTX 32G"));
        assert_eq!(
            read_object(&text).get("label").and_then(Value::as_str),
            Some("金士顿 DTX 32G")
        );
    }

    #[test]
    fn tolerates_trailing_and_leading_whitespace() {
        let parsed = read_object("\n\n  {  \"a\" : 1 , \"b\" : \"x\" }  \n");
        assert_eq!(parsed.get("a").and_then(Value::as_u64), Some(1));
        assert_eq!(parsed.get("b").and_then(Value::as_str), Some("x"));
    }

    #[test]
    fn skips_nested_structures_without_failing() {
        let parsed = read_object(
            r#"{"known": 1, "nested": {"deep": [1, 2, {"x": "y"}]}, "after": true}"#,
        );
        assert_eq!(parsed.get("known").and_then(Value::as_u64), Some(1));
        assert_eq!(parsed.get("nested"), Some(&Value::Null));
        assert_eq!(parsed.get("after").and_then(Value::as_bool), Some(true));
    }

    #[test]
    fn handles_unicode_escapes() {
        let parsed = read_object(r#"{"s":"\u4e2d\u6587"}"#);
        assert_eq!(parsed.get("s").and_then(Value::as_str), Some("中文"));
    }

    #[test]
    fn a_leading_byte_order_mark_is_ignored() {
        // Both files this reader is pointed at are on disk, where an editor can
        // have added a mark. A marked file has to read exactly like an unmarked
        // one, or every setting in it is lost without a word.
        let text = format!("\u{feff}{}", write_object(&sample()));
        assert_eq!(read_object(&text), sample());

        // And a mark on its own is still nothing at all, not a panic.
        assert!(read_object("\u{feff}").is_empty());
    }

    #[test]
    fn skips_chinese_line_and_block_comments_and_trailing_commas() {
        let text = "\u{feff}{\n  // EFI 分区大小注释\n  \"efiSizeMib\": 4096, /* 四 GB */ \"label\": \"金士顿\",\n}\n";
        let parsed = read_object(text);
        assert_eq!(parsed.get("efiSizeMib").and_then(Value::as_u64), Some(4096));
        assert_eq!(parsed.get("label").and_then(Value::as_str), Some("金士顿"));
    }

    #[test]
    fn a_corrupt_file_degrades_to_defaults() {
        assert!(read_object("").is_empty());
        assert!(read_object("{").is_empty());
        assert!(read_object("not json at all").is_empty());
        assert!(read_object("{\"a\": }").is_empty());
    }

    #[test]
    fn empty_object_round_trips() {
        let text = write_object(&Object::new());
        assert_eq!(text, "{}\n");
        assert!(read_object(&text).is_empty());
    }

    #[test]
    fn negative_and_exponent_numbers_parse() {
        let parsed = read_object(r#"{"a": -12, "b": 1.5e3}"#);
        assert_eq!(parsed.get("a").and_then(Value::as_i64), Some(-12));
        assert_eq!(parsed.get("b").and_then(Value::as_f64), Some(1500.0));
    }
}

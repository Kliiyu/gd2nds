//! variant.rs
//! Parser for Godot's text value syntax: the part after `=` in
//! `.tscn`, `.tres` and `project.godot` files.

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    /// `&"name"`
    StringName(String),
    /// `^"path/to/node"`
    NodePath(String),
    Array(Vec<Value>),
    /// Keeps the file's order, which matters for stable output.
    Dictionary(Vec<(Value, Value)>),
    /// `Name(arg, ...)`: Vector2, Rect2, Color, ExtResource,
    /// SubResource, PackedStringArray, Array[int], ...
    Call {
        name: String,
        args: Vec<Value>,
    },
}

#[derive(Debug, PartialEq)]
pub struct ValueError {
    /// Byte offset into the text where parsing failed.
    pub offset: usize,
    pub message: String,
}

pub fn parse_value(text: &str) -> Result<Value, ValueError> {
    let mut p = Parser {
        src: text.as_bytes(),
        pos: 0,
    };
    let value = p.value()?;
    p.skip_ws();
    if p.pos != p.src.len() {
        return Err(p.error("unexpected text after the value"));
    }
    Ok(value)
}

pub fn parse_value_prefix(text: &str) -> Result<(Value, usize), ValueError> {
    let mut p = Parser {
        src: text.as_bytes(),
        pos: 0,
    };
    let value = p.value()?;
    Ok((value, p.pos))
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn error(&self, message: &str) -> ValueError {
        ValueError {
            offset: self.pos,
            message: message.to_string(),
        }
    }

    fn expect(&mut self, c: u8) -> Result<(), ValueError> {
        self.skip_ws();
        if self.peek() == Some(c) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.error(&format!("expected '{}'", c as char)))
        }
    }

    fn value(&mut self) -> Result<Value, ValueError> {
        self.skip_ws();
        match self.peek() {
            Some(b'"') => Ok(Value::String(self.string()?)),
            Some(b'&') => {
                self.pos += 1;
                Ok(Value::StringName(self.string()?))
            }
            Some(b'^') => {
                self.pos += 1;
                Ok(Value::NodePath(self.string()?))
            }
            Some(b'[') => {
                self.pos += 1;
                Ok(Value::Array(self.list(b']')?))
            }
            Some(b'{') => self.dictionary(),
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => self.word(),
            Some(_) => Err(self.error("unexpected character")),
            None => Err(self.error("expected a value")),
        }
    }

    fn number(&mut self) -> Result<Value, ValueError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let mut is_float = false;
        while let Some(c) = self.peek() {
            match c {
                b'0'..=b'9' => {}
                b'.' | b'e' | b'E' => is_float = true,
                // A sign is only valid right after an exponent: 1e-05
                b'+' | b'-' if matches!(self.src[self.pos - 1], b'e' | b'E') => {}
                _ => break,
            }
            self.pos += 1;
        }
        let text = std::str::from_utf8(&self.src[start..self.pos]).unwrap();
        let parsed = if is_float {
            text.parse().map(Value::Float).ok()
        } else {
            text.parse().map(Value::Int).ok()
        };
        parsed.ok_or_else(|| ValueError {
            offset: start,
            message: format!("bad number {text:?}"),
        })
    }

    // The current byte is ". Step past it, then collect bytes until the closing ".
    // On a backslash, look at the next byte: n becomes a newline, t a tab, " and \ themselves,
    // and uXXXX the Unicode character with that hex code (use u32::from_str_radix and char::from_u32).
    // Reaching the end of the text first is an error "unterminated string". Convert the bytes with String::from_utf8.
    // Note that real newlines inside a string are allowed and kept.
    fn string(&mut self) -> Result<String, ValueError> {
        // Step past the opening quote.
        self.pos += 1;
        let mut bytes = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(self.error("unterminated string"));
            };
            self.pos += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(esc) = self.peek() else {
                        return Err(self.error("unterminated string"));
                    };
                    self.pos += 1;
                    match esc {
                        b'n' => bytes.push(b'\n'),
                        b't' => bytes.push(b'\t'),
                        b'u' => {
                            let ch = self.unicode_escape()?;
                            let mut buf = [0u8; 4];
                            bytes.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        other => bytes.push(other),
                    }
                }
                _ => bytes.push(c),
            }
        }
        String::from_utf8(bytes).map_err(|_| self.error("invalid UTF-8 in string"))
    }

    // The four hex digits after '\u'.
    fn unicode_escape(&mut self) -> Result<char, ValueError> {
        let hex = self
            .src
            .get(self.pos..self.pos + 4)
            .and_then(|h| std::str::from_utf8(h).ok())
            .ok_or_else(|| self.error("\\u needs four hex digits"))?;
        let ch = u32::from_str_radix(hex, 16)
            .ok()
            .and_then(std::char::from_u32)
            .ok_or_else(|| self.error("bad \\u escape"))?;
        self.pos += 4;
        Ok(ch)
    }

    // The opening bracket is already consumed.
    // Loop: skip whitespace; if the next byte is close, step past it and return.
    // Otherwise parse a value(), skip whitespace, and then either step past a , and loop again,
    // or call self.expect(close) and return. This accepts [], [1, 2] and a trailing comma [1, 2,].
    // You will reuse it for call arguments with close = b')'.
    fn list(&mut self, close: u8) -> Result<Vec<Value>, ValueError> {
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            // Empty list, or the close right after a trailing comma.
            if self.peek() == Some(close) {
                self.pos += 1;
                return Ok(items);
            }
            items.push(self.value()?);
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
            } else {
                self.expect(close)?;
                return Ok(items);
            }
        }
    }

    // The current byte is { (value() does not step past it for you, unlike arrays).
    // Step past it, then work like list with },
    // but each entry is value() : value(); use self.expect(b':') between them.
    // Return Value::Dictionary.
    fn dictionary(&mut self) -> Result<Value, ValueError> {
        // Step past the opening {.
        self.pos += 1;
        let mut entries = Vec::new();
        loop {
            self.skip_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return Ok(Value::Dictionary(entries));
            }
            let key = self.value()?;
            self.expect(b':')?;
            let value = self.value()?;
            entries.push((key, value));
            self.skip_ws();
            if self.peek() == Some(b',') {
                self.pos += 1;
            } else {
                self.expect(b'}')?;
                return Ok(Value::Dictionary(entries));
            }
        }
    }

    // Read a name of letters, digits and _. Then:
    //      true, false and null become Bool and Nil; inf and nan become Float(f64::INFINITY) and Float(f64::NAN).
    //      If the name is Array or Dictionary and the next byte is [, it is a typed collection such as Array[StringName]([&"a"]). Copy everything up to the matching ] into the name, so the name becomes Array[StringName].
    //      Then self.expect(b'('), self.list(b')') for the arguments, and return Value::Call.
    fn word(&mut self) -> Result<Value, ValueError> {
        let start = self.pos;
        while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == b'_') {
            self.pos += 1;
        }
        // Only ASCII bytes accepted
        let mut name = std::str::from_utf8(&self.src[start..self.pos])
            .unwrap()
            .to_string();

        match name.as_str() {
            "true" => return Ok(Value::Bool(true)),
            "false" => return Ok(Value::Bool(false)),
            "null" => return Ok(Value::Nil),
            "inf" => return Ok(Value::Float(f64::INFINITY)),
            "nan" => return Ok(Value::Float(f64::NAN)),
            _ => {}
        }

        if (name == "Array" || name == "Dictionary") && self.peek() == Some(b'[') {
            let type_start = self.pos;
            let mut depth = 0;
            loop {
                let Some(c) = self.peek() else {
                    return Err(self.error("unterminated type in brackets"));
                };
                self.pos += 1;
                match c {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            name.push_str(std::str::from_utf8(&self.src[type_start..self.pos]).unwrap());
        }

        if name == "Object" {
            return self.object();
        }

        self.expect(b'(')?;
        let args = self.list(b')')?;
        Ok(Value::Call { name, args })
    }

    fn object(&mut self) -> Result<Value, ValueError> {
        self.expect(b'(')?;
        self.skip_ws();
        let start = self.pos;
        while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == b'_') {
            self.pos += 1;
        }
        let class = std::str::from_utf8(&self.src[start..self.pos])
            .unwrap()
            .to_string();

        let mut props = Vec::new();
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b')') => {
                    self.pos += 1;
                    break;
                }
                Some(b',') => {
                    self.pos += 1;
                    self.skip_ws();
                    if self.peek() == Some(b')') {
                        continue;
                    }
                    let key = self.value()?;
                    self.expect(b':')?;
                    let value = self.value()?;
                    props.push((key, value));
                }
                _ => return Err(self.error("expected ',' or ')' in Object(...)")),
            }
        }
        Ok(Value::Call {
            name: "Object".to_string(),
            args: vec![Value::String(class), Value::Dictionary(props)],
        })
    }
}

impl Value {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// The text of a String or StringName.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) | Value::StringName(s) => Some(s),
            _ => None,
        }
    }

    /// The arguments if this is `name(...)`.
    pub fn call_args(&self, name: &str) -> Option<&[Value]> {
        match self {
            Value::Call { name: n, args } if n == name => Some(args),
            _ => None,
        }
    }

    pub fn as_vector2(&self) -> Option<(f64, f64)> {
        match self.call_args("Vector2")? {
            [x, y] => Some((x.as_f64()?, y.as_f64()?)),
            _ => None,
        }
    }

    pub fn as_vector2i(&self) -> Option<(i32, i32)> {
        match self.call_args("Vector2i")? {
            [Value::Int(x), Value::Int(y)] => {
                Some((i32::try_from(*x).ok()?, i32::try_from(*y).ok()?))
            }
            _ => None,
        }
    }

    /// Red, green, blue and alpha, from 0 to 1.
    pub fn as_color(&self) -> Option<[f64; 4]> {
        match self.call_args("Color")? {
            [r, g, b, a] => Some([r.as_f64()?, g.as_f64()?, b.as_f64()?, a.as_f64()?]),
            _ => None,
        }
    }

    /// A PackedByteArray, which Godot writes as numbers or, in newer files,
    /// as one base64 string.
    pub fn as_bytes(&self) -> Option<Vec<u8>> {
        match self.call_args("PackedByteArray")? {
            [Value::String(text)] => decode_base64(text),
            numbers => numbers
                .iter()
                .map(|n| match n {
                    Value::Int(i) => u8::try_from(*i).ok(),
                    _ => None,
                })
                .collect(),
        }
    }

    pub fn as_rect2(&self) -> Option<(f64, f64, f64, f64)> {
        match self.call_args("Rect2")? {
            [x, y, w, h] => Some((x.as_f64()?, y.as_f64()?, w.as_f64()?, h.as_f64()?)),
            _ => None,
        }
    }

    /// The local id inside ExtResource("id") or SubResource("id").
    pub fn resource_ref(&self) -> Option<ResourceRef<'_>> {
        if let Some([id]) = self.call_args("ExtResource") {
            return Some(ResourceRef::Ext(id.as_str()?));
        }
        if let Some([id]) = self.call_args("SubResource") {
            return Some(ResourceRef::Sub(id.as_str()?));
        }
        None
    }

    /// Look up a key in a Dictionary by string.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dictionary(entries) => entries
                .iter()
                .find(|(k, _)| k.as_str() == Some(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }
}

/// Standard base64, padded with `=`.
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let digit = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | digit as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ResourceRef<'a> {
    Ext(&'a str),
    Sub(&'a str),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Value {
        parse_value(text).unwrap_or_else(|e| panic!("{text:?}: {e:?}"))
    }

    #[test]
    fn packed_byte_arrays() {
        assert_eq!(v("PackedByteArray(0, 255)").as_bytes(), Some(vec![0, 255]));
        assert_eq!(v("PackedByteArray()").as_bytes(), Some(vec![]));
        assert_eq!(
            v("PackedByteArray(\"AAEC/w==\")").as_bytes(),
            Some(vec![0, 1, 2, 255])
        );
        assert_eq!(v("PackedByteArray(\"+/\")").as_bytes(), Some(vec![0xfb]));
        assert_eq!(v("PackedByteArray(\"?\")").as_bytes(), None);
        assert_eq!(v("PackedByteArray(256)").as_bytes(), None);
    }

    #[test]
    fn scalars() {
        assert_eq!(v("null"), Value::Nil);
        assert_eq!(v("true"), Value::Bool(true));
        assert_eq!(v("-12"), Value::Int(-12));
        assert_eq!(v("1.5"), Value::Float(1.5));
        assert_eq!(v("1e-05"), Value::Float(0.00001));
        assert_eq!(v("inf"), Value::Float(f64::INFINITY));
    }

    #[test]
    fn strings() {
        assert_eq!(
            v(r#""a \"b\" \\ \n""#),
            Value::String("a \"b\" \\ \n".into())
        );
        assert_eq!(v(r#"&"default""#), Value::StringName("default".into()));
        assert_eq!(v(r#"^"Group/Coin""#), Value::NodePath("Group/Coin".into()));
        assert_eq!(v(r#""é""#), Value::String("é".into()));
        assert_eq!(v("\"ゲーム\""), Value::String("ゲーム".into()));
    }

    #[test]
    fn calls() {
        assert_eq!(v("Vector2(64, 96.5)").as_vector2(), Some((64.0, 96.5)));
        assert_eq!(
            v(r#"ExtResource("1_p4k2x")"#).resource_ref(),
            Some(ResourceRef::Ext("1_p4k2x"))
        );
        let typed = v(r#"Array[StringName]([&"a"])"#);
        assert!(typed.call_args("Array[StringName]").is_some());
    }

    #[test]
    fn collections() {
        assert_eq!(v("[]"), Value::Array(vec![]));
        assert_eq!(
            v("[1, 2,]"),
            Value::Array(vec![Value::Int(1), Value::Int(2)])
        );
        let d = v("{\n\"loop\": true,\n\"speed\": 8.0\n}");
        assert_eq!(d.get("loop"), Some(&Value::Bool(true)));
        assert_eq!(d.get("speed").and_then(Value::as_f64), Some(8.0));
    }

    #[test]
    fn the_animations_value_from_step_1() {
        // Whole `animations = [...]` value from main.tscn.
        let anims = v(r#"[{
"frames": [{
"duration": 1.0,
"texture": SubResource("AtlasTexture_a1b2c")
}, {
"duration": 1.0,
"texture": SubResource("AtlasTexture_d3e4f")
}],
"loop": true,
"name": &"default",
"speed": 8.0
}]"#);
        let Value::Array(list) = &anims else { panic!() };
        assert_eq!(list[0].get("name").and_then(Value::as_str), Some("default"));
    }

    #[test]
    fn input_events() {
        let ev = v(r#"Object(InputEventKey,"device":-1,"keycode":65,"script":null)"#);
        let args = ev.call_args("Object").unwrap();
        assert_eq!(args[0].as_str(), Some("InputEventKey"));
        assert_eq!(args[1].get("keycode"), Some(&Value::Int(65)));
    }

    #[test]
    fn errors_point_at_the_problem() {
        assert_eq!(parse_value("[1, 2").unwrap_err().offset, 5);
        assert!(parse_value("\"open").is_err());
        assert!(parse_value("Vector2(1, 2) junk").is_err());
    }
}

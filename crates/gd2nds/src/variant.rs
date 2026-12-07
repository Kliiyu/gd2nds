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
    Call { name: String, args: Vec<Value> },
}

#[derive(Debug, PartialEq)]
pub struct ValueError {
    /// Byte offset into the text where parsing failed.
    pub offset: usize,
    pub message: String,
}

pub fn parse_value(text: &str) -> Result<Value, ValueError> {
    let mut p = Parser { src: text.as_bytes(), pos: 0 };
    let value = p.value()?;
    p.skip_ws();
    if p.pos != p.src.len() {
        return Err(p.error("unexpected text after the value"));
    }
    Ok(value)
}

struct Parser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl Parser <'_> {
    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn error(&self, message: &str) -> ValueError {
        ValueError { offset: self.pos, message: message.to_string() }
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
}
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
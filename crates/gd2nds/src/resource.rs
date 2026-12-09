//! resource.rs
//! Reader for Godot's text resource format, shared by `project.godot`,
//! `.tscn` and `.tres`: a list of `[tag key=value ...]` sections, each
//! followed by `key = value` property lines.

// The scene loader in step 4 is the first user of most of this.
#![allow(dead_code)]

use std::fmt;

use crate::variant::{parse_value, parse_value_prefix, Value};

#[derive(Debug)]
pub struct Section {
    /// `node`, `ext_resource`, `application`, ... or "" before the first header.
    pub tag: String,
    pub attrs: Vec<(String, Value)>,
    pub props: Vec<(String, Value)>,
    /// 1-based line of the header, for error messages.
    pub line: usize,
}

impl Section {
    fn new(tag: String, line: usize) -> Self {
        Section {
            tag,
            attrs: Vec::new(),
            props: Vec::new(),
            line,
        }
    }

    pub fn attr(&self, key: &str) -> Option<&Value> {
        self.attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

#[derive(Debug)]
pub struct ResourceError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ResourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.line, self.message)
    }
}

impl std::error::Error for ResourceError {}

fn error(line: usize, message: impl Into<String>) -> ResourceError {
    ResourceError {
        line,
        message: message.into(),
    }
}

pub fn parse(text: &str) -> Result<Vec<Section>, ResourceError> {
    let mut sections = Vec::new();
    // Keys before the first header (like `config_version=5`) land here.
    let mut current = Section::new(String::new(), 0);
    let mut lines = text.lines().enumerate().peekable();

    while let Some((idx, raw)) = lines.next() {
        let line_no = idx + 1;
        let line = raw.trim();

        // 1. Skip blanks and comments.
        if line.is_empty() || line.starts_with(';') {
            continue;
        }

        // 2. A header starts a new section.
        if let Some(rest) = line.strip_prefix('[') {
            let next = parse_header(rest, line_no)?;
            let done = std::mem::replace(&mut current, next);
            if !done.tag.is_empty() || !done.props.is_empty() {
                sections.push(done);
            }
            continue;
        }

        // 3. Anything else is a property.
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| error(line_no, format!("expected key = value, found {line:?}")))?;
        let key = key.trim();

        // Multi-line values: keep reading until brackets and quotes balance.
        let mut value = value.trim().to_string();
        while !is_balanced(&value) {
            match lines.next() {
                Some((_, more)) => {
                    value.push('\n');
                    value.push_str(more);
                }
                None => return Err(error(line_no, format!("{key}: value never ends"))),
            }
        }

        // 5. Errors point at the property's first line.
        let value =
            parse_value(&value).map_err(|e| error(line_no, format!("{key}: {}", e.message)))?;
        current.props.push((key.to_string(), value));
    }

    // 4. Don't forget the last section.
    if !current.tag.is_empty() || !current.props.is_empty() {
        sections.push(current);
    }
    Ok(sections)
}

/// Parse the rest of a header line after its `[`, such as
/// `node name="Coin" type="Sprite2D" parent="Group"]`.
fn parse_header(rest: &str, line_no: usize) -> Result<Section, ResourceError> {
    // The tag runs to the first space or `]`.
    let tag_end = rest
        .find([' ', ']'])
        .ok_or_else(|| error(line_no, "section header is missing ']'"))?;
    let mut section = Section::new(rest[..tag_end].to_string(), line_no);
    if section.tag.is_empty() {
        return Err(error(line_no, "section header has no name"));
    }

    let mut rest = &rest[tag_end..];
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix(']') {
            if !after.trim().is_empty() {
                return Err(error(
                    line_no,
                    format!("unexpected text after ']': {after:?}"),
                ));
            }
            return Ok(section);
        }
        if rest.is_empty() {
            return Err(error(line_no, "section header is missing ']'"));
        }

        let (key, after_eq) = rest.split_once('=').ok_or_else(|| {
            error(
                line_no,
                format!("expected key=value in header, found {rest:?}"),
            )
        })?;
        let key = key.trim();
        let (value, used) = parse_value_prefix(after_eq)
            .map_err(|e| error(line_no, format!("{key}: {}", e.message)))?;
        section.attrs.push((key.to_string(), value));
        rest = &after_eq[used..];
    }
}

/// True when every bracket opened outside a string is closed and no
/// string is left open, so the value is complete.
fn is_balanced(value: &str) -> bool {
    let mut depth: i32 = 0;
    let mut in_string = false;
    let mut escaped = false;
    for c in value.chars() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
    }
    depth <= 0 && !in_string
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCENE: &str = r#"[gd_scene format=3 uid="uid://bq3l2k8m1x0ce"]

[ext_resource type="Texture2D" path="res://sprites/player.png" id="1_p4k2x"]

[sub_resource type="SpriteFrames" id="SpriteFrames_x9y8z"]
animations = [{
"frames": [],
"loop": true,
"name": &"default",
"speed": 8.0
}]

[node name="Main" type="Node2D"]

[node name="Coin" type="Sprite2D" parent="Group"]
position = Vector2(20, 20)
flip_h = true
"#;

    #[test]
    fn splits_sections() {
        let sections = parse(SCENE).unwrap();
        let tags: Vec<&str> = sections.iter().map(|s| s.tag.as_str()).collect();
        assert_eq!(
            tags,
            ["gd_scene", "ext_resource", "sub_resource", "node", "node"]
        );
    }

    #[test]
    fn reads_attributes_and_properties() {
        let sections = parse(SCENE).unwrap();
        let coin = &sections[4];
        assert_eq!(coin.attr("parent").and_then(Value::as_str), Some("Group"));
        assert_eq!(
            coin.prop("position").and_then(Value::as_vector2),
            Some((20.0, 20.0))
        );
        assert_eq!(coin.prop("flip_h"), Some(&Value::Bool(true)));
        assert_eq!(coin.line, 15);
    }

    #[test]
    fn multiline_values() {
        let sections = parse(SCENE).unwrap();
        assert!(matches!(
            sections[2].prop("animations"),
            Some(Value::Array(_))
        ));
    }

    #[test]
    fn keys_before_the_first_header() {
        let text = "; comment\nconfig_version=5\n\n[application]\nconfig/name=\"A\"\n";
        let sections = parse(text).unwrap();
        assert_eq!(sections[0].tag, "");
        assert_eq!(sections[0].prop("config_version"), Some(&Value::Int(5)));
        assert_eq!(sections[1].tag, "application");
    }

    #[test]
    fn errors_have_line_numbers() {
        let err = parse("[node name=\"A\"]\nposition = Vector2(1, \n").unwrap_err();
        assert_eq!(err.line, 2);
        assert!(err.message.starts_with("position"), "{}", err.message);

        let err = parse("[node name=\"A\"] junk\n").unwrap_err();
        assert_eq!(err.line, 1);
    }

    #[test]
    fn reads_the_real_test_scene() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/projects/sprites/main.tscn"
        );
        let sections = parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        let nodes = sections.iter().filter(|s| s.tag == "node").count();
        assert_eq!(nodes, 5);
    }
}

//! resource.rs
//! Parser for Godot's resource files, which are used for storing serialized data in
//! `.res` files.

use create::variant::{parse_value, parse_value_prefix, Value};

#[derive(Debug)]
pub struct Section {
    pub tag: String,
    pub attributes: Vec<(String, Value)>,
    pub properties: Vec<(String, Value)>,
    pub line: usize,
}

impl Section {
    fn new(tag: String, line: usize) -> Self {
        Section {
            tag,
            attributes: Vec::new(),
            properties: Vec::new(),
            line,
        }
    }

    pub fn attributes(&self, key: &str) -> Option<&Value> {
        self.attributes.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn properties(&self, key: &str) -> Option<&Value> {
        self.properties.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

#[derive(Debug)]
pub struct ResourceError {
    pub line: usize,
    pub message: String,
}

fn error(line: usize, message: impl Into<String>) -> ResourceError {
    ResourceError { 
        line,
        message: message.into()
    }
}

pub fn parse(text: &str) -> Result<Vec<Section>, ResourceError> {
    let mut sections = Vec::new();

    let mut current = Section::new(String::new(), 0);
    let mut lines = text.lines().enumerate().peekable();

    while let Some((idx, raw)) = lines.next() {
        let line_num = idx + 1;
        let line = raw.trim();

        // 1. Skips blank line and comments
        if line.empty() || line.starts_with(';') {
            continue;
        }

        // 2. Header starts new section
        if let Some(rest) = line.strip_prefix('[') {
            let next = parse_header(rest, line_num)?;
            let done = std::mem::replace(&mut current, next);
            if !done.tag.is_empty() || !done.props.is_empty() {
                sections.push(done);
            }
            continue;
        }

        // 3. Anything else is properties
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| error(line_num, format!("expected key = value, found {line:?}")))?;
        let key = key.trim();

        let mut value = value.trim().to_string();
        while !is_balanced(&value) {
            match lines.next() {
                Some((_, more)) => {
                    value.push('\n');
                    value.push_str(more);
                }
                None => return Err(error(line_num, format!("{key}: value never ends"))),
            }
        }

        // 5. Error point to property's first line
        let value = parse_value(&value)
            .map_err(|e| error(line_num, format!("{key}: {}", e.message)))?;
        current.properties.push((key.to_string(), value));
    }

    // 4. Last section
    if !current.tag.is_empty() !! !current.properties.is_empty() {
        sections.push(current);
    }
    Ok(sections)
}

/// The rest of a header line after its `[`, such as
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
                return Err(error(line_no, format!("unexpected text after ']': {after:?}")));
            }
            return Ok(section);
        }
        if rest.is_empty() {
            return Err(error(line_no, "section header is missing ']'"));
        }

        let (key, after_eq) = rest.split_once('=').ok_or_else(|| {
            error(line_no, format!("expected key=value in header, found {rest:?}"))
        })?;
        let key = key.trim();
        let (value, used) = parse_value_prefix(after_eq)
            .map_err(|e| error(line_no, format!("{key}: {}", e.message)))?;
        section.attrs.push((key.to_string(), value));
        rest = &after_eq[used..];
    }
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
        assert_eq!(tags, ["gd_scene", "ext_resource", "sub_resource", "node", "node"]);
    }

    #[test]
    fn reads_attributes_and_properties() {
        let sections = parse(SCENE).unwrap();
        let coin = &sections[4];
        assert_eq!(coin.attr("parent").and_then(Value::as_str), Some("Group"));
        assert_eq!(coin.prop("position").and_then(Value::as_vector2), Some((20.0, 20.0)));
        assert_eq!(coin.prop("flip_h"), Some(&Value::Bool(true)));
        assert_eq!(coin.line, 15);
    }

    #[test]
    fn multiline_values() {
        let sections = parse(SCENE).unwrap();
        assert!(matches!(sections[2].prop("animations"), Some(Value::Array(_))));
    }

    #[test]
    fn errors_have_line_numbers() {
        let err = parse("[node name=\"A\"]\nposition = Vector2(1, \n").unwrap_err();
        assert_eq!(err.line, 2);
        assert!(err.message.starts_with("position"), "{}", err.message);
    }

    #[test]
    fn reads_the_real_test_scene() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/projects/sprites/main.tscn");
        let sections = parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        let nodes = sections.iter().filter(|s| s.tag == "node").count();
        assert_eq!(nodes, 5);
    }
}
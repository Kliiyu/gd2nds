//! project.rs
//! Reader for Godot 4 `project.godot` files, on top of the shared text
//! resource parser in `resource.rs`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;

use crate::resource::{self, ResourceError};
use crate::variant::Value;

/// The Godot minor version gd2nds targets.
pub const TARGET_GODOT_VERSION: &str = "4.7";

/// `config_version` written by Godot 4.x.
const GODOT4_CONFIG_VERSION: i64 = 5;

#[derive(Debug)]
pub enum ProjectError {
    Io(std::io::Error),
    Parse { line: usize, message: String },
    NotGodot4 { found: Option<String> },
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProjectError::Io(e) => write!(f, "could not read project.godot: {e}"),
            ProjectError::Parse { line, message } => {
                write!(f, "project.godot:{line}: {message}")
            }
            ProjectError::NotGodot4 { found } => match found {
                Some(v) => write!(
                    f,
                    "project.godot has config_version={v}; gd2nds needs a Godot 4 project (config_version=5)"
                ),
                None => write!(
                    f,
                    "project.godot has no config_version; gd2nds needs a Godot 4 project"
                ),
            },
        }
    }
}

impl std::error::Error for ProjectError {}

impl From<std::io::Error> for ProjectError {
    fn from(e: std::io::Error) -> Self {
        ProjectError::Io(e)
    }
}

impl From<ResourceError> for ProjectError {
    fn from(e: ResourceError) -> Self {
        ProjectError::Parse {
            line: e.line,
            message: e.message,
        }
    }
}

/// The properties of a `project.godot`, grouped by section.
/// Keys before the first section live in the "" section.
#[derive(Debug, Default)]
pub struct ProjectConfig {
    sections: BTreeMap<String, BTreeMap<String, Value>>,
}

impl ProjectConfig {
    pub fn load(project_dir: &Path) -> Result<Self, ProjectError> {
        let text = std::fs::read_to_string(project_dir.join("project.godot"))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<Self, ProjectError> {
        let mut config = ProjectConfig::default();
        for section in resource::parse(text)? {
            config
                .sections
                .entry(section.tag)
                .or_default()
                .extend(section.props);
        }

        match config.get("", "config_version") {
            Some(Value::Int(GODOT4_CONFIG_VERSION)) => Ok(config),
            Some(other) => Err(ProjectError::NotGodot4 {
                found: Some(match other {
                    Value::Int(n) => n.to_string(),
                    _ => format!("{other:?}"),
                }),
            }),
            None => Err(ProjectError::NotGodot4 { found: None }),
        }
    }

    pub fn get(&self, section: &str, key: &str) -> Option<&Value> {
        self.sections.get(section)?.get(key)
    }

    /// Every key and value of a section, in order; none if it is missing.
    pub fn section(&self, section: &str) -> impl Iterator<Item = (&String, &Value)> {
        self.sections.get(section).into_iter().flatten()
    }

    /// The colour Godot clears the screen to, red, green and blue.
    pub fn clear_color(&self) -> [u8; 3] {
        let color = self
            .get("rendering", "environment/defaults/default_clear_color")
            .and_then(Value::as_color)
            .unwrap_or([0.3, 0.3, 0.3, 1.0]);
        [color[0], color[1], color[2]].map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8)
    }

    /// A value that is a String or StringName.
    pub fn get_string(&self, section: &str, key: &str) -> Option<String> {
        self.get(section, key)?.as_str().map(str::to_string)
    }

    pub fn name(&self) -> String {
        self.get_string("application", "config/name")
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "Untitled".to_string())
    }

    /// Feature strings from `config/features`, such as `["4.7", "GL Compatibility"]`.
    pub fn features(&self) -> Vec<String> {
        self.get("application", "config/features")
            .and_then(|v| v.call_args("PackedStringArray"))
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect()
    }

    /// The Godot minor version the project was saved with, if recorded.
    pub fn godot_version(&self) -> Option<String> {
        self.features()
            .into_iter()
            .find(|f| f.starts_with(|c: char| c.is_ascii_digit()) && f.contains('.'))
    }

    /// `run/main_scene`, which recent Godot versions write as a uid://
    /// string and older ones as a res:// path.
    pub fn main_scene(&self) -> Option<String> {
        self.get_string("application", "run/main_scene")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"; Engine configuration file.
config_version=5

[application]

config/name="Hello \"DS\""
config/features=PackedStringArray("4.7", "GL Compatibility")

[input]

jump={
"deadzone": 0.5,
"events": []
}
"#;

    #[test]
    fn reads_name_and_version() {
        let cfg = ProjectConfig::parse(SAMPLE).unwrap();
        assert_eq!(cfg.name(), "Hello \"DS\"");
        assert_eq!(cfg.godot_version().as_deref(), Some("4.7"));
        assert_eq!(cfg.features(), vec!["4.7", "GL Compatibility"]);
    }

    #[test]
    fn reads_multiline_values() {
        let cfg = ProjectConfig::parse(SAMPLE).unwrap();
        let jump = cfg.get("input", "jump").unwrap();
        assert_eq!(jump.get("deadzone").and_then(Value::as_f64), Some(0.5));
    }

    #[test]
    fn rejects_godot3_projects() {
        let err = ProjectConfig::parse("config_version=4\n").unwrap_err();
        assert!(matches!(err, ProjectError::NotGodot4 { .. }));
    }

    #[test]
    fn missing_name_falls_back() {
        let cfg = ProjectConfig::parse("config_version=5\n").unwrap();
        assert_eq!(cfg.name(), "Untitled");
    }
}

//! scene.rs
//! Loads a `.tscn` into a flat node table: resources by id, nodes with
//! parent indices, and each node's position on screen.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::project::ProjectConfig;
use crate::resource::{self, Section};
use crate::variant::Value;

#[derive(Debug)]
pub struct SceneError {
    pub file: PathBuf,
    /// 0 when the error is about the whole file.
    pub line: usize,
    pub message: String,
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}: {}", self.file.display(), self.message)
        } else {
            write!(f, "{}:{}: {}", self.file.display(), self.line, self.message)
        }
    }
}

impl std::error::Error for SceneError {}

#[derive(Debug)]
pub struct Scene {
    pub path: PathBuf,
    pub ext_resources: Vec<ExtResource>,
    pub sub_resources: Vec<SubResource>,
    pub nodes: Vec<Node>,
}

#[derive(Debug)]
pub struct ExtResource {
    pub id: String,
    pub type_name: String,
    /// Absolute path on disk, with res:// resolved.
    pub path: PathBuf,
}

#[derive(Debug)]
pub struct SubResource {
    pub id: String,
    pub type_name: String,
    pub props: Vec<(String, Value)>,
}

impl SubResource {
    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

#[derive(Debug)]
pub struct Node {
    pub name: String,
    pub type_name: String,
    /// Index into `Scene::nodes`; None for the root.
    pub parent: Option<usize>,
    pub props: Vec<(String, Value)>,
    /// Position on screen, after adding up the parents' positions.
    pub global_position: (f64, f64),
    /// False if this node or any parent has `visible = false`.
    pub global_visible: bool,
    pub line: usize,
}

impl Node {
    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn bool_prop(&self, key: &str, default: bool) -> bool {
        match self.prop(key) {
            Some(Value::Bool(b)) => *b,
            _ => default,
        }
    }

    pub fn f64_prop(&self, key: &str, default: f64) -> f64 {
        self.prop(key).and_then(Value::as_f64).unwrap_or(default)
    }

    pub fn str_prop(&self, key: &str) -> Option<&str> {
        self.prop(key).and_then(Value::as_str)
    }

    pub fn position(&self) -> (f64, f64) {
        self.prop("position")
            .and_then(Value::as_vector2)
            .unwrap_or((0.0, 0.0))
    }

    pub fn offset(&self) -> (f64, f64) {
        self.prop("offset")
            .and_then(Value::as_vector2)
            .unwrap_or((0.0, 0.0))
    }

    pub fn visible(&self) -> bool {
        self.bool_prop("visible", true)
    }

    pub fn centered(&self) -> bool {
        self.bool_prop("centered", true)
    }

    pub fn flip_h(&self) -> bool {
        self.bool_prop("flip_h", false)
    }

    pub fn flip_v(&self) -> bool {
        self.bool_prop("flip_v", false)
    }
}

/// Node types that have a 2D position, so their children are placed
/// relative to them. Grows as node types arrive.
fn is_canvas_item(type_name: &str) -> bool {
    matches!(type_name, "Node2D" | "Sprite2D" | "AnimatedSprite2D")
}

impl Scene {
    pub fn load(project_dir: &Path, path: &Path) -> Result<Scene, SceneError> {
        let text = std::fs::read_to_string(path).map_err(|e| SceneError {
            file: path.to_path_buf(),
            line: 0,
            message: format!("could not read the scene: {e}"),
        })?;
        Self::parse(project_dir, path, &text)
    }

    pub fn parse(project_dir: &Path, path: &Path, text: &str) -> Result<Scene, SceneError> {
        let err = |line: usize, message: String| SceneError {
            file: path.to_path_buf(),
            line,
            message,
        };

        let sections = resource::parse(text).map_err(|e| err(e.line, e.message))?;

        let Some(header) = sections.first() else {
            return Err(err(0, "the file is empty".into()));
        };
        let format = header.attr("format").and_then(Value::as_f64);
        if header.tag != "gd_scene" || format != Some(3.0) {
            return Err(err(
                header.line,
                "not a Godot 4 scene (gd_scene format=3)".into(),
            ));
        }

        let mut scene = Scene {
            path: path.to_path_buf(),
            ext_resources: Vec::new(),
            sub_resources: Vec::new(),
            nodes: Vec::new(),
        };
        // Node path ("." for the root, "Group/Coin" for a grandchild) -> index.
        let mut paths: HashMap<String, usize> = HashMap::new();

        for section in &sections[1..] {
            match section.tag.as_str() {
                "ext_resource" => {
                    let id = required_attr(section, "id").map_err(|m| err(section.line, m))?;
                    let type_name =
                        required_attr(section, "type").map_err(|m| err(section.line, m))?;
                    let res = required_attr(section, "path").map_err(|m| err(section.line, m))?;
                    let file = res_path(project_dir, &res).ok_or_else(|| {
                        err(section.line, format!("path {res:?} is not a res:// path"))
                    })?;
                    scene.ext_resources.push(ExtResource {
                        id,
                        type_name,
                        path: file,
                    });
                }
                "sub_resource" => {
                    let id = required_attr(section, "id").map_err(|m| err(section.line, m))?;
                    let type_name =
                        required_attr(section, "type").map_err(|m| err(section.line, m))?;
                    scene.sub_resources.push(SubResource {
                        id,
                        type_name,
                        props: section.props.clone(),
                    });
                }
                "node" => {
                    let name = required_attr(section, "name").map_err(|m| err(section.line, m))?;
                    if section.attr("instance").is_some() {
                        return Err(err(
                            section.line,
                            format!("{name}: instanced scenes are not supported yet"),
                        ));
                    }
                    // Nodes with no type are only used for instance overrides.
                    let type_name =
                        required_attr(section, "type").map_err(|m| err(section.line, m))?;

                    let (parent, own_path) = match section.attr("parent").and_then(Value::as_str) {
                        None if scene.nodes.is_empty() => (None, ".".to_string()),
                        None => {
                            return Err(err(
                                section.line,
                                format!("{name}: only the first node may have no parent"),
                            ))
                        }
                        Some(parent_path) => {
                            let Some(&index) = paths.get(parent_path) else {
                                return Err(err(
                                    section.line,
                                    format!("{name}: parent {parent_path:?} not found"),
                                ));
                            };
                            let own = if parent_path == "." {
                                name.clone()
                            } else {
                                format!("{parent_path}/{name}")
                            };
                            (Some(index), own)
                        }
                    };

                    paths.insert(own_path, scene.nodes.len());
                    scene.nodes.push(Node {
                        name,
                        type_name,
                        parent,
                        props: section.props.clone(),
                        global_position: (0.0, 0.0),
                        global_visible: true,
                        line: section.line,
                    });
                }
                // `connection` (signals) and others come in later milestones.
                _ => {}
            }
        }

        if scene.nodes.is_empty() {
            return Err(err(0, "the scene has no nodes".into()));
        }

        scene.compute_globals();
        Ok(scene)
    }

    /// Fill in `global_position` and `global_visible`. Parents always come
    /// before their children, so one pass in order is enough.
    fn compute_globals(&mut self) {
        for i in 0..self.nodes.len() {
            let node = &self.nodes[i];
            for key in ["rotation", "scale", "skew"] {
                if node.prop(key).is_some() {
                    eprintln!(
                        "warning: {}:{}: {}: {key} is ignored for now",
                        self.path.display(),
                        node.line,
                        node.name
                    );
                }
            }

            let local = node.position();
            let (base, parent_visible) = match node.parent {
                Some(p) => {
                    let parent = &self.nodes[p];
                    let base = if is_canvas_item(&parent.type_name) {
                        parent.global_position
                    } else {
                        (0.0, 0.0)
                    };
                    (base, parent.global_visible)
                }
                None => ((0.0, 0.0), true),
            };
            let visible = parent_visible && node.visible();

            let node = &mut self.nodes[i];
            node.global_position = (base.0 + local.0, base.1 + local.1);
            node.global_visible = visible;
        }
    }

    pub fn ext(&self, id: &str) -> Option<&ExtResource> {
        self.ext_resources.iter().find(|r| r.id == id)
    }

    pub fn sub(&self, id: &str) -> Option<&SubResource> {
        self.sub_resources.iter().find(|r| r.id == id)
    }

    pub fn error(&self, line: usize, message: impl Into<String>) -> SceneError {
        SceneError {
            file: self.path.clone(),
            line,
            message: message.into(),
        }
    }
}

fn required_attr(section: &Section, key: &str) -> Result<String, String> {
    section
        .attr(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("[{}] is missing {key}=\"...\"", section.tag))
}

/// `res://sprites/player.png` -> `<project_dir>/sprites/player.png`.
pub fn res_path(project_dir: &Path, res: &str) -> Option<PathBuf> {
    let rel = res.strip_prefix("res://")?;
    Some(project_dir.join(rel))
}

/// Find the `.tscn` whose header declares `uid`, by scanning the project.
pub fn find_scene_by_uid(project_dir: &Path, uid: &str) -> Option<PathBuf> {
    let needle = format!("uid=\"{uid}\"");
    let mut stack = vec![project_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() {
                if name != ".godot" && name != ".gd2nds" && name != ".git" {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|e| e == "tscn") {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                if text.lines().next().is_some_and(|l| l.contains(&needle)) {
                    return Some(path);
                }
            }
        }
    }
    None
}

/// The main scene file named by `run/main_scene`, if the project has one.
pub fn main_scene_path(
    project_dir: &Path,
    config: &ProjectConfig,
) -> Result<Option<PathBuf>, String> {
    let Some(main) = config.main_scene() else {
        return Ok(None);
    };
    if main.starts_with("uid://") {
        find_scene_by_uid(project_dir, &main)
            .map(Some)
            .ok_or_else(|| format!("run/main_scene is {main}, but no .tscn declares that uid"))
    } else {
        res_path(project_dir, &main)
            .map(Some)
            .ok_or_else(|| format!("run/main_scene {main:?} is not a uid:// or res:// path"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprites_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/sprites")
    }

    fn parse(text: &str) -> Result<Scene, SceneError> {
        Scene::parse(Path::new("/p"), Path::new("/p/t.tscn"), text)
    }

    #[test]
    fn loads_the_test_scene() {
        let dir = sprites_dir();
        let scene = Scene::load(&dir, &dir.join("main.tscn")).unwrap();
        let names: Vec<&str> = scene.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["Main", "Player", "Group", "Coin", "Enemy"]);
        let coin = &scene.nodes[3];
        assert_eq!(coin.parent, Some(2));
        assert_eq!(coin.global_position, (120.0, 40.0));
        assert!(coin.flip_v());
        assert!(coin.centered()); // default, not in the file
        assert!(scene.ext_resources[0].path.ends_with("sprites/player.png"));
    }

    #[test]
    fn finds_the_main_scene_by_uid() {
        let dir = sprites_dir();
        let config = ProjectConfig::load(&dir).unwrap();
        let path = main_scene_path(&dir, &config).unwrap().unwrap();
        assert!(path.ends_with("main.tscn"));
    }

    #[test]
    fn hidden_parents_hide_children() {
        let scene = parse(
            "[gd_scene format=3]\n[node name=\"A\" type=\"Node2D\"]\n\
             [node name=\"B\" type=\"Node2D\" parent=\".\"]\nvisible = false\n\
             [node name=\"C\" type=\"Sprite2D\" parent=\"B\"]\n",
        )
        .unwrap();
        assert!(!scene.nodes[2].global_visible);
    }

    #[test]
    fn plain_nodes_break_the_position_chain() {
        let scene = parse(
            "[gd_scene format=3]\n[node name=\"A\" type=\"Node2D\"]\nposition = Vector2(10, 10)\n\
             [node name=\"T\" type=\"Node\" parent=\".\"]\n\
             [node name=\"S\" type=\"Sprite2D\" parent=\"T\"]\nposition = Vector2(5, 5)\n",
        )
        .unwrap();
        assert_eq!(scene.nodes[2].global_position, (5.0, 5.0));
    }

    #[test]
    fn rejects_instanced_scenes() {
        let err = parse(
            "[gd_scene format=3]\n[node name=\"A\" type=\"Node2D\"]\n\
             [node name=\"B\" parent=\".\" instance=ExtResource(\"1\")]\n",
        )
        .unwrap_err();
        assert!(err.message.contains("instanced"), "{err}");
        assert_eq!(err.line, 3);
    }

    #[test]
    fn rejects_unknown_parents() {
        let err = parse(
            "[gd_scene format=3]\n[node name=\"A\" type=\"Node2D\"]\n\
             [node name=\"B\" type=\"Node2D\" parent=\"Nope\"]\n",
        )
        .unwrap_err();
        assert!(err.message.contains("not found"), "{err}");
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse("[gd_resource type=\"SpriteFrames\" format=3]\n").is_err());
    }
}

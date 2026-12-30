//! scene.rs
//! Loads a `.tscn` into a flat node table: resources by id, nodes with
//! parent indices, each node's local and global 2D transform, the script
//! attached to it, and the scene's signal connections.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::project::ProjectConfig;
use crate::resource::{self, Section};
use crate::transform::Transform2D;
use crate::variant::{ResourceRef, Value};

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
    pub project_dir: PathBuf,
    pub ext_resources: Vec<ExtResource>,
    pub sub_resources: Vec<SubResource>,
    pub nodes: Vec<Node>,
    /// `[connection]` sections, in file order.
    pub connections: Vec<Connection>,
}

#[derive(Debug)]
pub struct ExtResource {
    pub id: String,
    pub type_name: String,
    /// The path as written, such as `res://player.gd`.
    pub res: String,
    /// Absolute path on disk, with res:// resolved.
    pub path: PathBuf,
}

/// A script attached to a node with `script = ExtResource(...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptRef {
    /// The path as written, such as `res://player.gd`.
    pub res: String,
    /// Absolute path on disk.
    pub path: PathBuf,
}

/// A signal connection from the editor's Node dock:
/// `[connection signal="timeout" from="Timer" to="." method="_on_timeout"]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub signal: String,
    /// Index of the node that emits the signal.
    pub from: usize,
    /// Index of the node whose method is called.
    pub to: usize,
    pub method: String,
    /// Godot's `ConnectFlags`, such as 4 for one-shot.
    pub flags: i64,
    /// Extra arguments passed after the signal's own.
    pub binds: Vec<Value>,
    /// How many of the signal's own arguments to drop from the end.
    pub unbinds: i64,
    pub line: usize,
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
    /// Position, rotation, scale and skew relative to the parent. Identity
    /// for nodes that are not 2D, such as a plain `Node`.
    pub local: Transform2D,
    /// Where the node ends up on screen: the parents' transforms applied
    /// to `local`, up to the nearest node that is not 2D.
    pub global: Transform2D,
    /// False if this node or a 2D parent has `visible = false`.
    pub global_visible: bool,
    /// `z_index` with the 2D parents' added, as Godot orders drawing by.
    pub global_z: i32,
    /// The path from the scene's root: "." for the root, "Body/Arm" for a
    /// grandchild.
    pub path: String,
    /// The attached script, if any.
    pub script: Option<ScriptRef>,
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

    /// Radians, as Godot saves them.
    pub fn rotation(&self) -> f64 {
        self.f64_prop("rotation", 0.0)
    }

    pub fn scale(&self) -> (f64, f64) {
        self.prop("scale")
            .and_then(Value::as_vector2)
            .unwrap_or((1.0, 1.0))
    }

    /// Radians, as Godot saves them.
    pub fn skew(&self) -> f64 {
        self.f64_prop("skew", 0.0)
    }

    /// The node's position on screen.
    pub fn global_position(&self) -> (f64, f64) {
        self.global.origin
    }

    pub fn is_canvas_item(&self) -> bool {
        is_canvas_item(&self.type_name)
    }

    pub fn offset(&self) -> (f64, f64) {
        self.prop("offset")
            .and_then(Value::as_vector2)
            .unwrap_or((0.0, 0.0))
    }

    pub fn visible(&self) -> bool {
        self.bool_prop("visible", true)
    }

    pub fn z_index(&self) -> i32 {
        self.f64_prop("z_index", 0.0) as i32
    }

    /// Whether `z_index` adds to the parent's.
    pub fn z_as_relative(&self) -> bool {
        self.bool_prop("z_as_relative", true)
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

    /// Whether the node can be found with `%Name` ("Access as Unique Name").
    // Used by the script compiler, which arrives in a later step.
    pub fn unique_name(&self) -> bool {
        self.bool_prop("unique_name_in_owner", false)
    }
}

/// Node types that have a 2D transform, so their children are placed
/// relative to them. Grows as node types arrive.
pub fn is_canvas_item(type_name: &str) -> bool {
    matches!(
        type_name,
        "Node2D" | "Sprite2D" | "AnimatedSprite2D" | "TileMapLayer" | "TileMap" | "Camera2D"
    )
}

/// A resource saved in its own `.tres` file, such as a TileSet.
#[derive(Debug)]
pub struct ResourceFile {
    pub path: PathBuf,
    pub ext_resources: Vec<ExtResource>,
    pub sub_resources: Vec<SubResource>,
    /// The file's own resource; its id is empty.
    pub main: SubResource,
}

impl ResourceFile {
    pub fn load(project_dir: &Path, path: &Path) -> Result<ResourceFile, SceneError> {
        let err = |line: usize, message: String| SceneError {
            file: path.to_path_buf(),
            line,
            message,
        };
        let text = std::fs::read_to_string(path)
            .map_err(|e| err(0, format!("could not read the resource: {e}")))?;
        let sections = resource::parse(&text).map_err(|e| err(e.line, e.message))?;
        let header = sections.first().filter(|h| h.tag == "gd_resource");
        let Some(type_name) = header.and_then(|h| h.attr("type")).and_then(Value::as_str) else {
            return Err(err(0, "not a Godot text resource (.tres)".into()));
        };

        let mut file = ResourceFile {
            path: path.to_path_buf(),
            ext_resources: Vec::new(),
            sub_resources: Vec::new(),
            main: SubResource {
                id: String::new(),
                type_name: type_name.to_string(),
                props: Vec::new(),
            },
        };
        for section in &sections[1..] {
            let at = |m| err(section.line, m);
            match section.tag.as_str() {
                "ext_resource" => file
                    .ext_resources
                    .push(ext_resource(project_dir, section).map_err(at)?),
                "sub_resource" => file.sub_resources.push(sub_resource(section).map_err(at)?),
                "resource" => file.main.props = section.props.clone(),
                _ => {}
            }
        }
        Ok(file)
    }
}

fn ext_resource(project_dir: &Path, section: &Section) -> Result<ExtResource, String> {
    let res = required_attr(section, "path")?;
    let path =
        res_path(project_dir, &res).ok_or_else(|| format!("path {res:?} is not a res:// path"))?;
    Ok(ExtResource {
        id: required_attr(section, "id")?,
        type_name: required_attr(section, "type")?,
        res,
        path,
    })
}

fn sub_resource(section: &Section) -> Result<SubResource, String> {
    Ok(SubResource {
        id: required_attr(section, "id")?,
        type_name: required_attr(section, "type")?,
        props: section.props.clone(),
    })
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
        // Format 4 is the same but for base64 PackedByteArrays, which Godot
        // uses for tile maps.
        if header.tag != "gd_scene" || !matches!(format, Some(3.0 | 4.0)) {
            return Err(err(
                header.line,
                "not a Godot 4 scene (gd_scene format=3 or 4)".into(),
            ));
        }

        let mut scene = Scene {
            path: path.to_path_buf(),
            project_dir: project_dir.to_path_buf(),
            ext_resources: Vec::new(),
            sub_resources: Vec::new(),
            nodes: Vec::new(),
            connections: Vec::new(),
        };
        // Node path ("." for the root, "Group/Coin" for a grandchild) -> index.
        let mut paths: HashMap<String, usize> = HashMap::new();

        for section in &sections[1..] {
            match section.tag.as_str() {
                "ext_resource" => {
                    let ext = ext_resource(project_dir, section);
                    scene
                        .ext_resources
                        .push(ext.map_err(|m| err(section.line, m))?);
                }
                "sub_resource" => {
                    let sub = sub_resource(section);
                    scene
                        .sub_resources
                        .push(sub.map_err(|m| err(section.line, m))?);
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

                    let script = match section.prop("script") {
                        None | Some(Value::Nil) => None,
                        Some(value) => Some(
                            scene
                                .script_ref(value)
                                .map_err(|m| err(section.line, format!("{name}: {m}")))?,
                        ),
                    };

                    paths.insert(own_path.clone(), scene.nodes.len());
                    scene.nodes.push(Node {
                        name,
                        type_name,
                        parent,
                        props: section.props.clone(),
                        local: Transform2D::IDENTITY,
                        global: Transform2D::IDENTITY,
                        global_visible: true,
                        global_z: 0,
                        path: own_path,
                        script,
                        line: section.line,
                    });
                }
                "connection" => {
                    let line = section.line;
                    let attr = |key| required_attr(section, key).map_err(|m| err(line, m));
                    let signal = attr("signal")?;
                    let method = attr("method")?;
                    let node = |key| -> Result<usize, SceneError> {
                        let path = attr(key)?;
                        paths.get(&path).copied().ok_or_else(|| {
                            err(line, format!("connection {key}={path:?}: no such node"))
                        })
                    };
                    let from = node("from")?;
                    let to = node("to")?;
                    let flags = match section.attr("flags") {
                        Some(Value::Int(n)) => *n,
                        _ => 0,
                    };
                    let unbinds = match section.attr("unbinds") {
                        Some(Value::Int(n)) => *n,
                        _ => 0,
                    };
                    let binds = match section.attr("binds") {
                        Some(Value::Array(items)) => items.clone(),
                        _ => Vec::new(),
                    };
                    scene.connections.push(Connection {
                        signal,
                        from,
                        to,
                        method,
                        flags,
                        binds,
                        unbinds,
                        line,
                    });
                }
                // `editable` and others come in later milestones.
                _ => {}
            }
        }

        if scene.nodes.is_empty() {
            return Err(err(0, "the scene has no nodes".into()));
        }

        scene.compute_globals();
        Ok(scene)
    }

    /// Fill in `local`, `global` and `global_visible`. Parents always come
    /// before their children, so one pass in order is enough.
    ///
    /// Like Godot, a node that is not 2D (a plain `Node`) breaks both chains:
    /// its 2D children are placed and shown as if they had no parent.
    fn compute_globals(&mut self) {
        for i in 0..self.nodes.len() {
            let node = &self.nodes[i];
            if !node.is_canvas_item() {
                let node = &mut self.nodes[i];
                node.local = Transform2D::IDENTITY;
                node.global = Transform2D::IDENTITY;
                node.global_visible = true;
                continue;
            }

            let local =
                Transform2D::new(node.rotation(), node.scale(), node.skew(), node.position());
            let (base, parent_visible, parent_z) = match node.parent.map(|p| &self.nodes[p]) {
                Some(parent) if parent.is_canvas_item() => {
                    (parent.global, parent.global_visible, parent.global_z)
                }
                _ => (Transform2D::IDENTITY, true, 0),
            };
            let z = node.z_index() + if node.z_as_relative() { parent_z } else { 0 };
            let visible = parent_visible && node.visible();

            let node = &mut self.nodes[i];
            node.local = local;
            node.global = base * local;
            node.global_visible = visible;
            node.global_z = z.clamp(-4096, 4096);
        }
    }

    /// Resolve a node's `script = ...` value to the script file.
    fn script_ref(&self, value: &Value) -> Result<ScriptRef, String> {
        match value.resource_ref() {
            Some(ResourceRef::Ext(id)) => {
                let ext = self
                    .ext(id)
                    .ok_or_else(|| format!("script ExtResource(\"{id}\") is not declared"))?;
                if ext.type_name != "Script" && ext.type_name != "GDScript" {
                    return Err(format!(
                        "script ExtResource(\"{id}\") is a {}, not a script",
                        ext.type_name
                    ));
                }
                if !ext.res.ends_with(".gd") {
                    return Err(format!(
                        "script {} is not a .gd file; only GDScript can be compiled",
                        ext.res
                    ));
                }
                Ok(ScriptRef {
                    res: ext.res.clone(),
                    path: ext.path.clone(),
                })
            }
            Some(ResourceRef::Sub(_)) => {
                Err("built-in scripts are not supported yet; save the script to a .gd file".into())
            }
            None => Err(format!("script = {value:?} is not a script resource")),
        }
    }

    /// The node `path` leads to from node `from`, the way `get_node` reads
    /// it: names separated by `/`, `..` for the parent, `.` for the node
    /// itself, and `%Name` for a node marked "Access as Unique Name".
    /// Absolute paths (`/root/...`) can't be resolved inside one scene.
    pub fn get_node(&self, from: usize, path: &str) -> Option<usize> {
        if path.starts_with('/') {
            return None;
        }
        let mut current = from;
        for part in path.split('/') {
            current = match part {
                "" | "." => current,
                ".." => self.nodes[current].parent?,
                unique if unique.starts_with('%') => {
                    let name = &unique[1..];
                    self.nodes
                        .iter()
                        .position(|n| n.unique_name() && n.name == name)?
                }
                name => self
                    .nodes
                    .iter()
                    .enumerate()
                    .find(|(_, n)| n.parent == Some(current) && n.name == name)
                    .map(|(i, _)| i)?,
            };
        }
        Some(current)
    }

    /// Indices of the nodes that have `script` attached, by its res:// path.
    pub fn nodes_with_script<'a>(&'a self, res: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.nodes
            .iter()
            .enumerate()
            .filter(move |(_, n)| n.script.as_ref().is_some_and(|s| s.res == res))
            .map(|(i, _)| i)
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

/// Every `.tscn` in the project, sorted, skipping Godot's and gd2nds's
/// own folders.
pub fn scene_files(project_dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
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
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// A file's path inside the project with `/` separators, as `res://`
/// paths spell it: `<project_dir>/levels/one.tscn` -> `levels/one.tscn`.
pub fn project_rel_path(project_dir: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(project_dir).ok()?;
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    Some(parts?.join("/"))
}

/// Find the `.tscn` whose header declares `uid`, by scanning the project.
pub fn find_scene_by_uid(project_dir: &Path, uid: &str) -> Option<PathBuf> {
    let needle = format!("uid=\"{uid}\"");
    scene_files(project_dir).into_iter().find(|path| {
        std::fs::read_to_string(path)
            .is_ok_and(|text| text.lines().next().is_some_and(|l| l.contains(&needle)))
    })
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
        assert_eq!(coin.global_position(), (120.0, 40.0));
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
    fn lists_scene_files_with_res_paths() {
        let dir = sprites_dir();
        let files = scene_files(&dir);
        assert_eq!(files.len(), 1);
        assert_eq!(project_rel_path(&dir, &files[0]).unwrap(), "main.tscn");
        assert_eq!(
            project_rel_path(Path::new("/p"), Path::new("/p/a/b.tscn")).unwrap(),
            "a/b.tscn"
        );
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
        assert_eq!(scene.nodes[2].global_position(), (5.0, 5.0));
    }

    #[test]
    fn plain_nodes_break_the_visibility_chain() {
        let scene = parse(
            "[gd_scene format=3]\n[node name=\"A\" type=\"Node2D\"]\nvisible = false\n\
             [node name=\"T\" type=\"Node\" parent=\".\"]\n\
             [node name=\"S\" type=\"Sprite2D\" parent=\"T\"]\n",
        )
        .unwrap();
        assert!(scene.nodes[2].global_visible);
    }

    #[test]
    fn children_follow_rotated_and_scaled_parents() {
        let scene = parse(
            "[gd_scene format=3]\n[node name=\"A\" type=\"Node2D\"]\n\
             position = Vector2(64, 140)\nrotation = 1.5707964\nscale = Vector2(2, 2)\n\
             [node name=\"B\" type=\"Sprite2D\" parent=\".\"]\nposition = Vector2(16, 0)\n",
        )
        .unwrap();
        let (x, y) = scene.nodes[1].global_position();
        assert!(
            (x - 64.0).abs() < 1e-4 && (y - 172.0).abs() < 1e-4,
            "({x}, {y})"
        );
        // The child inherits the parent's rotation and scale.
        let gx = scene.nodes[1].global.x;
        assert!(gx.0.abs() < 1e-4 && (gx.1 - 2.0).abs() < 1e-4, "{gx:?}");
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

    fn player_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/player")
    }

    #[test]
    fn keeps_attached_scripts() {
        let dir = player_dir();
        let scene = Scene::load(&dir, &dir.join("main.tscn")).unwrap();
        let player = &scene.nodes[scene.get_node(0, "Player").unwrap()];
        let script = player.script.as_ref().unwrap();
        assert_eq!(script.res, "res://player.gd");
        assert!(script.path.ends_with("player.gd"));
        assert_eq!(player.path, "Player");
        // Exported values set in the editor stay in the node's properties.
        assert_eq!(player.f64_prop("speed", 0.0), 70.0);
        assert!(scene.nodes[0].script.is_none());
        assert_eq!(scene.nodes_with_script("res://enemy.gd").count(), 1);
    }

    #[test]
    fn resolves_node_paths() {
        let scene = parse(
            "[gd_scene format=3]\n[node name=\"Root\" type=\"Node2D\"]\n\
             [node name=\"Body\" type=\"Node2D\" parent=\".\"]\n\
             [node name=\"Arm\" type=\"Sprite2D\" parent=\"Body\"]\n\
             [node name=\"Score\" type=\"Node2D\" parent=\"Body/Arm\"]\nunique_name_in_owner = true\n",
        )
        .unwrap();
        assert_eq!(scene.get_node(0, "Body/Arm"), Some(2));
        assert_eq!(scene.get_node(2, ".."), Some(1));
        assert_eq!(scene.get_node(2, "../.."), Some(0));
        assert_eq!(scene.get_node(1, "."), Some(1));
        assert_eq!(scene.get_node(0, "%Score"), Some(3));
        assert_eq!(scene.get_node(0, "Nope"), None);
        assert_eq!(scene.get_node(0, ".."), None);
        assert_eq!(scene.nodes[3].path, "Body/Arm/Score");
    }

    #[test]
    fn reads_connections() {
        let scene = parse(
            "[gd_scene format=3]\n[node name=\"Root\" type=\"Node2D\"]\n\
             [node name=\"Timer\" type=\"Timer\" parent=\".\"]\n\
             [connection signal=\"timeout\" from=\"Timer\" to=\".\" method=\"_on_timeout\" flags=4 binds=[1]]\n",
        )
        .unwrap();
        let c = &scene.connections[0];
        assert_eq!((c.signal.as_str(), c.from, c.to), ("timeout", 1, 0));
        assert_eq!((c.method.as_str(), c.flags), ("_on_timeout", 4));
        assert_eq!(c.binds, [Value::Int(1)]);
        assert_eq!(c.line, 4);

        let err = parse(
            "[gd_scene format=3]\n[node name=\"Root\" type=\"Node2D\"]\n\
             [connection signal=\"x\" from=\"Gone\" to=\".\" method=\"m\"]\n",
        )
        .unwrap_err();
        assert!(err.message.contains("no such node"), "{err}");
    }

    #[test]
    fn rejects_built_in_scripts() {
        let err = parse(
            "[gd_scene format=3]\n[sub_resource type=\"GDScript\" id=\"s\"]\n\
             [node name=\"Root\" type=\"Node2D\"]\nscript = SubResource(\"s\")\n",
        )
        .unwrap_err();
        assert!(err.message.contains("built-in scripts"), "{err}");
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse("[gd_resource type=\"SpriteFrames\" format=3]\n").is_err());
    }
}

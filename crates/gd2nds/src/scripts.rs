//! scripts.rs
//! Compiles a project's GDScript to C with the `gd2nds-gdscript` crate,
//! and works out what each scene file says about scripts.
//!
//! Every `.gd` file in the project is compiled, except in hidden folders
//! and `addons/` (editor plugins, which never run in a game), along with
//! any script a scene attaches. Scripts are checked together, so one can
//! use another's `class_name`, and each attached script sees the scenes it
//! is attached in, so `$Path` and `@onready` are typed from the scene.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gd2nds_gdscript::check::{self, Attachment, NodeInfo, ScriptInput};
use gd2nds_gdscript::typed::Type;
use gd2nds_gdscript::{emit_c, ir, lower};

use crate::input_map::InputMap;
use crate::scene::{self, Scene};
use crate::scene_bin::{ExportValue, SceneScripts, Value as SceneValue};
use crate::variant::Value;

/// The project's scripts as C, and what the scenes need to know of them.
#[derive(Debug, Default)]
pub struct CompiledScripts {
    /// Files for the build's `scripts/` folder: (path inside it, contents).
    pub files: Vec<(String, String)>,
    /// Each script's index in the runtime's `gd_script_classes`.
    class_index: HashMap<String, u16>,
    /// Each script's exported variables, its base scripts' included.
    exports: HashMap<String, Vec<(String, Type)>>,
    pub warnings: Vec<String>,
}

/// The `.gd` files gd2nds compiles, sorted.
pub fn script_files(project_dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![project_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if path.is_dir() {
                let top_addons = dir == project_dir && name == "addons";
                if !name.starts_with('.') && !top_addons {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|e| e == "gd") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// The scripts attached to one node, for the type checker.
fn attachment(scene_res: &str, scene: &Rc<Scene>, node: usize) -> Attachment {
    let lookup_scene = Rc::clone(scene);
    Attachment {
        scene: scene_res.to_string(),
        node: scene.nodes[node].path.clone(),
        node_type: scene.nodes[node].type_name.clone(),
        lookup: Box::new(move |path| {
            let target = lookup_scene.get_node(node, path)?;
            let n = &lookup_scene.nodes[target];
            Some(NodeInfo {
                type_name: n.type_name.clone(),
                script: n.script.as_ref().map(|s| s.res.clone()),
            })
        }),
    }
}

/// Compile every script. `scenes` are the project's scenes with their
/// `res://` paths. Errors are one message per problem, ready to print.
pub fn compile(
    project_dir: &Path,
    scenes: &[(String, Rc<Scene>)],
    input_map: &InputMap,
) -> Result<CompiledScripts, Vec<String>> {
    // res:// path -> file on disk.
    let mut sources: Vec<(String, PathBuf)> = Vec::new();
    let mut seen = BTreeSet::new();
    let attached = scenes
        .iter()
        .flat_map(|(_, s)| s.nodes.iter().filter_map(|n| n.script.as_ref()))
        .map(|s| (s.res.clone(), s.path.clone()));
    let found = script_files(project_dir).into_iter().filter_map(|path| {
        let rel = scene::project_rel_path(project_dir, &path)?;
        Some((format!("res://{rel}"), path))
    });
    for (res, path) in found.chain(attached) {
        if seen.insert(res.clone()) {
            sources.push((res, path));
        }
    }
    if sources.is_empty() {
        return Ok(CompiledScripts::default());
    }

    let mut inputs = Vec::new();
    let mut errors = Vec::new();
    for (res, path) in sources {
        let source = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                errors.push(format!("{res}: could not read the script: {e}"));
                continue;
            }
        };
        let mut attachments = Vec::new();
        for (scene_res, scene) in scenes {
            for node in scene.nodes_with_script(&res) {
                attachments.push(attachment(scene_res, scene, node));
            }
        }
        inputs.push(ScriptInput {
            res,
            source,
            attachments,
        });
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let typed = check::check(inputs)
        .map_err(|errs| errs.iter().map(|e| e.to_string()).collect::<Vec<String>>())?;
    let program = lower::lower(&typed);
    let c = emit_c::emit(&program);

    let mut out = CompiledScripts::default();
    for (i, class) in program.classes.iter().enumerate() {
        out.class_index.insert(class.res.clone(), i as u16);
        out.exports
            .insert(class.res.clone(), exports_of(&program, i));
    }
    for (path, contents) in c.files {
        let path = path.strip_prefix("scripts/").unwrap_or(&path).to_string();
        out.files.push((path, contents));
    }
    let (header, warnings) = input_map
        .header(&c.actions, emit_c::c_ident)
        .map_err(|e| vec![e])?;
    out.files.push(("gd2nds_input.h".into(), header));
    out.warnings = warnings;
    Ok(out)
}

fn exports_of(program: &ir::Program, class: usize) -> Vec<(String, Type)> {
    let mut chain = vec![class];
    while let Some(base) = program.classes[*chain.last().unwrap()].base {
        chain.push(base);
    }
    chain
        .iter()
        .rev()
        .flat_map(|&c| program.classes[c].fields.iter())
        .filter(|f| f.export)
        .map(|f| (f.name.clone(), f.ty.clone()))
        .collect()
}

impl CompiledScripts {
    /// What a scene file says about scripts: each node's class, and the
    /// values the scene gives exported variables.
    pub fn for_scene(&self, scene: &Scene) -> Result<SceneScripts, String> {
        let mut out = SceneScripts::default();
        for (i, node) in scene.nodes.iter().enumerate() {
            let Some(script) = &node.script else {
                out.classes.push(None);
                continue;
            };
            let index = self
                .class_index
                .get(&script.res)
                .ok_or_else(|| format!("{} was not compiled", script.res))?;
            out.classes.push(Some(*index));
            for (name, ty) in &self.exports[&script.res] {
                let Some(value) = node.prop(name) else {
                    continue;
                };
                let value = export_value(ty, value).ok_or_else(|| {
                    format!(
                        "node {} sets {name} to {value:?}, but {} exports it as {ty:?}",
                        node.path, script.res
                    )
                })?;
                out.exports.push(ExportValue {
                    node: i,
                    name: name.clone(),
                    value,
                });
            }
        }
        Ok(out)
    }
}

fn export_value(ty: &Type, value: &Value) -> Option<SceneValue> {
    Some(match (ty, value) {
        (Type::Bool, Value::Bool(b)) => SceneValue::Bool(*b),
        (Type::Int | Type::Enum(_), Value::Int(i)) => SceneValue::Int(i32::try_from(*i).ok()?),
        (Type::Float, v) => SceneValue::Float(v.as_f64()?),
        (Type::Vector2, v) => {
            let (x, y) = v.as_vector2()?;
            SceneValue::Vector2(x, y)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::ProjectConfig;

    fn player() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/player")
    }

    #[test]
    fn compiles_the_player_project() {
        let dir = player();
        let config = ProjectConfig::load(&dir).unwrap();
        let input = InputMap::from_project(&config).unwrap();
        let scene = Rc::new(Scene::load(&dir, &dir.join("main.tscn")).unwrap());
        let scenes = vec![("res://main.tscn".to_string(), Rc::clone(&scene))];
        let compiled = compile(&dir, &scenes, &input).unwrap();

        let names: Vec<&str> = compiled.files.iter().map(|(p, _)| p.as_str()).collect();
        for f in ["enemy.c", "player.c", "gd2nds_scripts.c", "gd2nds_input.h"] {
            assert!(names.contains(&f), "{names:?}");
        }
        let input_h = &compiled
            .files
            .iter()
            .find(|(p, _)| p == "gd2nds_input.h")
            .unwrap()
            .1;
        assert!(
            input_h.contains("#define GD_ACTION_run 0x0100u /* R */"),
            "{input_h}"
        );
        assert!(input_h.contains("#define GD_ACTION_ui_left 0x0020u /* LEFT */"));

        let s = compiled.for_scene(&scene).unwrap();
        let player = scene.nodes.iter().position(|n| n.name == "Player").unwrap();
        let enemy = scene.nodes.iter().position(|n| n.name == "Enemy").unwrap();
        assert!(s.classes[player].is_some() && s.classes[enemy].is_some());
        assert_ne!(s.classes[player], s.classes[enemy]);
        assert_eq!(s.classes[0], None);
        let values: Vec<_> = s
            .exports
            .iter()
            .map(|e| (e.node, e.name.as_str(), e.value))
            .collect();
        assert!(
            values.contains(&(player, "speed", SceneValue::Float(70.0))),
            "{values:?}"
        );
        assert!(
            values.contains(&(enemy, "height", SceneValue::Float(10.0))),
            "{values:?}"
        );
    }

    #[test]
    fn reports_script_errors_with_their_file() {
        let dir = std::env::temp_dir().join(format!("gd2nds-scripts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("addons/tool")).unwrap();
        std::fs::write(dir.join("bad.gd"), "extends Node\nvar x = 1\n").unwrap();
        // Editor plugins are not compiled.
        std::fs::write(
            dir.join("addons/tool/plugin.gd"),
            "@tool\nextends EditorPlugin\n",
        )
        .unwrap();
        let errors = compile(&dir, &[], &InputMap::default()).unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].starts_with("res://bad.gd:2:"), "{errors:?}");
    }
}

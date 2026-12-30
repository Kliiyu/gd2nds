//! camera.rs
//! Reads the scene's Camera2D nodes for the runtime, which follows Godot's
//! camera code, and warns about what DS backgrounds can't do.

use crate::scene::{Node, Scene, SceneError};
use crate::variant::Value;

/// Must match GD_MAX_CAMERAS in the runtime.
pub const MAX_CAMERAS: usize = 16;

/// Godot's default limits, as good as none.
const NO_LIMIT: f64 = 10_000_000.0;

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedCamera {
    /// Index into `Scene::nodes`.
    pub node: usize,
    pub enabled: bool,
    pub fixed_top_left: bool,
    pub offset: (f64, f64),
    pub limit_enabled: bool,
    pub limit_smoothed: bool,
    /// Left, top, right, bottom, in pixels.
    pub limit: [i32; 4],
    pub smoothing: bool,
    pub smoothing_speed: f64,
    pub drag_horizontal: bool,
    pub drag_vertical: bool,
    /// Left, top, right, bottom, from 0 to 1.
    pub drag_margin: [f64; 4],
    pub drag_offset: (f64, f64),
}

const SIDES: [&str; 4] = ["left", "top", "right", "bottom"];

pub fn plan_cameras(scene: &Scene) -> Result<Vec<PlannedCamera>, SceneError> {
    let cameras: Vec<PlannedCamera> = scene
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.type_name == "Camera2D")
        .map(|(i, n)| camera(scene, i, n))
        .collect();
    if cameras.len() > MAX_CAMERAS {
        return Err(scene.error(
            0,
            format!(
                "the scene has {} cameras; the DS runtime holds at most {MAX_CAMERAS}",
                cameras.len()
            ),
        ));
    }
    Ok(cameras)
}

fn camera(scene: &Scene, index: usize, node: &Node) -> PlannedCamera {
    let warn = |message: &str| {
        eprintln!(
            "warning: {}:{}: {}: {message}",
            scene.path.display(),
            node.line,
            node.name
        )
    };
    let zoom = node.prop("zoom").and_then(Value::as_vector2);
    if zoom.is_some_and(|z| z != (1.0, 1.0)) {
        warn("camera zoom is not supported on the DS; the scene shows at its own size");
    }
    if !node.bool_prop("ignore_rotation", true) {
        warn("camera rotation is not supported on the DS; the scene shows upright");
    }

    PlannedCamera {
        node: index,
        enabled: node.bool_prop("enabled", true),
        fixed_top_left: node.f64_prop("anchor_mode", 1.0) == 0.0,
        offset: node.offset(),
        limit_enabled: node.bool_prop("limit_enabled", true),
        limit_smoothed: node.bool_prop("limit_smoothed", false),
        limit: SIDES.map(|side| {
            let default = match side {
                "left" | "top" => -NO_LIMIT,
                _ => NO_LIMIT,
            };
            node.f64_prop(&format!("limit_{side}"), default) as i32
        }),
        smoothing: node.bool_prop("position_smoothing_enabled", false),
        smoothing_speed: node.f64_prop("position_smoothing_speed", 5.0),
        drag_horizontal: node.bool_prop("drag_horizontal_enabled", false),
        drag_vertical: node.bool_prop("drag_vertical_enabled", false),
        drag_margin: SIDES.map(|side| node.f64_prop(&format!("drag_{side}_margin"), 0.2)),
        drag_offset: (
            node.f64_prop("drag_horizontal_offset", 0.0),
            node.f64_prop("drag_vertical_offset", 0.0),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn reads_cameras_with_godots_defaults() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/platformer");
        let scene = Scene::load(&dir, &dir.join("main.tscn")).unwrap();
        let cameras = plan_cameras(&scene).unwrap();
        assert_eq!(cameras.len(), 1);
        let c = &cameras[0];
        assert_eq!(scene.nodes[c.node].name, "Camera");
        assert_eq!(c.limit, [0, 0, 1024, 256]);
        assert!(c.smoothing && c.enabled && c.limit_enabled);
        assert_eq!(c.smoothing_speed, 6.0);
        assert!(!c.fixed_top_left && !c.drag_horizontal && !c.limit_smoothed);
        assert_eq!(c.drag_margin, [0.2; 4]);
    }

    #[test]
    fn too_many_cameras_is_an_error() {
        let text = String::from("[gd_scene format=4]\n[node name=\"Main\" type=\"Node2D\"]\n")
            + &(0..=MAX_CAMERAS)
                .map(|i| format!("[node name=\"C{i}\" type=\"Camera2D\" parent=\".\"]\n"))
                .collect::<String>();
        let dir = Path::new(".");
        let scene = Scene::parse(dir, &dir.join("t.tscn"), &text).unwrap();
        let message = plan_cameras(&scene).unwrap_err().to_string();
        assert!(message.contains("17 cameras"), "{message}");
    }
}

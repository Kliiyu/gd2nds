//! sprites.rs
//! Turns the scene's Sprite2D and AnimatedSprite2D nodes into a sprite
//! plan: which graphics each sprite shows, where, and for how long.
//! A Sprite2D is planned as a one-frame animation that never advances,
//! so the runtime only needs one kind of sprite.
//!
//! Where a sprite sits is not planned here: the runtime works that out
//! from its node's transform every frame, so scripts can move nodes later.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use image::RgbaImage;

use crate::gfx::{self, Graphic, Palette, Region};
use crate::scene::{Node, Scene, SceneError};
use crate::transform::{Transform2D, FX_ONE};
use crate::variant::{ResourceRef, Value};

/// The DS has 128 OAM entries per screen.
pub const MAX_SPRITES: usize = 128;

/// Each DS engine has 32 affine matrices for rotated, scaled or skewed
/// sprites. Sprites with the same matrix share one.
pub const MAX_AFFINE_MATRICES: usize = 32;

/// Frames per second the runtime advances animations at.
const TICKS_PER_SECOND: f64 = 60.0;

/// Everything the emitter needs for one scene.
#[derive(Debug, Default)]
pub struct SpritePlan {
    pub palette: Palette,
    pub graphics: Vec<Graphic>,
    /// Where each graphic came from, for comments in the generated C.
    pub graphic_sources: Vec<String>,
    pub sprites: Vec<PlannedSprite>,
}

#[derive(Debug)]
pub struct PlannedSprite {
    pub name: String,
    /// Index into `Scene::nodes` of the node this sprite draws.
    pub node: usize,
    pub flip_h: bool,
    pub flip_v: bool,
    pub frames: Vec<PlannedFrame>,
    pub start_frame: usize,
    pub playing: bool,
    pub looping: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlannedFrame {
    /// Index into SpritePlan::graphics.
    pub graphic: usize,
    /// Top-left of the image relative to the node position.
    pub dx: i32,
    pub dy: i32,
    /// How many 60 Hz frames this frame stays on screen; 0 = forever.
    pub ticks: u16,
}

/// Converts each (image file, region) pair once, however many sprites use it.
struct Builder<'a> {
    scene: &'a Scene,
    plan: SpritePlan,
    images: HashMap<PathBuf, RgbaImage>,
    graphics: HashMap<(PathBuf, Region), usize>,
}

pub fn plan_sprites(scene: &Scene) -> Result<SpritePlan, SceneError> {
    let mut b = Builder {
        scene,
        plan: SpritePlan::default(),
        images: HashMap::new(),
        graphics: HashMap::new(),
    };

    // Tree order is draw order: later nodes draw on top. Hidden sprites are
    // planned too, so a script can show them later.
    for (index, node) in scene.nodes.iter().enumerate() {
        let sprite = match node.type_name.as_str() {
            "Sprite2D" => b.sprite2d(index, node)?,
            "AnimatedSprite2D" => b.animated_sprite2d(index, node)?,
            _ => None,
        };
        b.plan.sprites.extend(sprite);
    }

    if b.plan.sprites.len() > MAX_SPRITES {
        return Err(scene.error(
            0,
            format!(
                "the scene has {} sprites; the DS shows at most {MAX_SPRITES}",
                b.plan.sprites.len()
            ),
        ));
    }
    check_affine(scene, &b.plan)?;
    Ok(b.plan)
}

/// The matrix the runtime gives a rotated, scaled or skewed sprite: the
/// node's linear transform with the flips folded in, since the hardware
/// ignores the flip bits on affine sprites. None for sprites that only move.
pub fn affine_matrix(global: &Transform2D, flip_h: bool, flip_v: bool) -> Option<[i32; 4]> {
    if global.is_translation() {
        return None;
    }
    let mut lin = global.linear();
    if flip_h {
        lin.x = (-lin.x.0, -lin.x.1);
    }
    if flip_v {
        lin.y = (-lin.y.0, -lin.y.1);
    }
    Some(lin.linear_fx())
}

/// Check what the DS cannot draw: more distinct affine matrices than it
/// has (an error that names the sprites; hidden sprites count, since a
/// script may show them), and transformed images that
/// spill out of their double-size box (a warning, since they still show).
fn check_affine(scene: &Scene, plan: &SpritePlan) -> Result<(), SceneError> {
    let mut matrices: BTreeMap<[i32; 4], Vec<&str>> = BTreeMap::new();
    for sprite in &plan.sprites {
        let node = &scene.nodes[sprite.node];
        let Some(m) = affine_matrix(&node.global, sprite.flip_h, sprite.flip_v) else {
            continue;
        };
        matrices.entry(m).or_default().push(&sprite.name);

        // The box is twice the shape, centred on the shape's centre, and the
        // matrix (flips included) maps the image's corners into it.
        let [a, b, c, d] = m.map(|v| v as f64 / FX_ONE as f64);
        let lin = Transform2D {
            x: (a, b),
            y: (c, d),
            origin: (0.0, 0.0),
        };
        let clipped = sprite.frames.iter().any(|f| {
            let g = &plan.graphics[f.graphic];
            let (cx, cy) = (g.shape.width as f64 / 2.0, g.shape.height as f64 / 2.0);
            [(0, 0), (g.width, 0), (0, g.height), (g.width, g.height)]
                .iter()
                .any(|&(x, y)| {
                    let (sx, sy) = lin.apply((x as f64 - cx, y as f64 - cy));
                    sx.abs() > g.shape.width as f64 + 0.5 || sy.abs() > g.shape.height as f64 + 0.5
                })
        });
        if clipped {
            eprintln!(
                "warning: {}:{}: {}: the DS draws a transformed sprite in a box twice its \
                 size, and this rotation or scale goes past it, so the edges will be cut off",
                scene.path.display(),
                node.line,
                sprite.name
            );
        }
    }

    if matrices.len() > MAX_AFFINE_MATRICES {
        let groups: Vec<String> = matrices.values().map(|names| names.join(" + ")).collect();
        return Err(scene.error(
            0,
            format!(
                "{} sprites are rotated, scaled or skewed in {} different ways, but the DS \
                 has only {MAX_AFFINE_MATRICES} transform slots; sprites with the same \
                 rotation, scale, skew and flips share one. The groups are: {}",
                matrices.values().map(Vec::len).sum::<usize>(),
                matrices.len(),
                groups.join(", ")
            ),
        ));
    }
    Ok(())
}

impl Builder<'_> {
    fn sprite2d(&mut self, index: usize, node: &Node) -> Result<Option<PlannedSprite>, SceneError> {
        // A Sprite2D with no texture draws nothing.
        let Some(texture) = node.prop("texture") else {
            return Ok(None);
        };
        let (path, mut region) = self.resolve_texture(node, texture)?;

        if node.bool_prop("region_enabled", false) {
            let rect = node
                .prop("region_rect")
                .and_then(Value::as_rect2)
                .ok_or_else(|| self.err(node, "region_enabled is on but region_rect is missing"))?;
            region = Some(to_region(rect));
        }
        let hframes = node.f64_prop("hframes", 1.0) as u32;
        let vframes = node.f64_prop("vframes", 1.0) as u32;
        if hframes != 1 || vframes != 1 {
            return Err(self.err(
                node,
                "hframes/vframes are not supported yet; use an AnimatedSprite2D",
            ));
        }

        let frame = self.frame(node, path, region, 0)?;
        Ok(Some(self.sprite(index, node, vec![frame], 0, false, false)))
    }

    fn animated_sprite2d(
        &mut self,
        index: usize,
        node: &Node,
    ) -> Result<Option<PlannedSprite>, SceneError> {
        let Some(frames_value) = node.prop("sprite_frames") else {
            return Ok(None);
        };
        let frames_res = match frames_value.resource_ref() {
            Some(ResourceRef::Sub(id)) => self
                .scene
                .sub(id)
                .ok_or_else(|| self.err(node, format!("SubResource {id:?} not found")))?,
            Some(ResourceRef::Ext(_)) => {
                return Err(self.err(
                    node,
                    "SpriteFrames saved as a .tres file are not supported yet; \
                     make the SpriteFrames local to the scene",
                ))
            }
            None => return Err(self.err(node, "sprite_frames is not a resource")),
        };
        if frames_res.type_name != "SpriteFrames" {
            return Err(self.err(
                node,
                format!(
                    "sprite_frames is a {}, not SpriteFrames",
                    frames_res.type_name
                ),
            ));
        }
        let Some(Value::Array(animations)) = frames_res.prop("animations") else {
            return Err(self.err(node, "SpriteFrames has no animations"));
        };

        // Which animation, and is it playing?
        let autoplay = node.str_prop("autoplay").unwrap_or("");
        let (wanted, playing) = if autoplay.is_empty() {
            (node.str_prop("animation").unwrap_or("default"), false)
        } else {
            (autoplay, true)
        };
        let Some(anim) = animations
            .iter()
            .find(|a| a.get("name").and_then(Value::as_str) == Some(wanted))
        else {
            let names: Vec<&str> = animations
                .iter()
                .filter_map(|a| a.get("name").and_then(Value::as_str))
                .collect();
            return Err(self.err(
                node,
                format!(
                    "no animation {wanted:?} in SpriteFrames (has: {})",
                    names.join(", ")
                ),
            ));
        };

        let speed = anim.get("speed").and_then(Value::as_f64).unwrap_or(5.0)
            * node.f64_prop("speed_scale", 1.0);
        let looping = match anim.get("loop") {
            Some(Value::Bool(b)) => *b,
            Some(Value::Int(n)) => *n != 0,
            _ => false,
        };
        let Some(Value::Array(frame_list)) = anim.get("frames") else {
            return Err(self.err(node, format!("animation {wanted:?} has no frames")));
        };
        if frame_list.is_empty() {
            eprintln!(
                "warning: {}:{}: {}: animation {wanted:?} is empty, the sprite is skipped",
                self.scene.path.display(),
                node.line,
                node.name
            );
            return Ok(None);
        }
        if speed < 0.0 {
            return Err(self.err(node, "playing backwards is not supported yet"));
        }

        let mut frames = Vec::new();
        for f in frame_list {
            let texture = f
                .get("texture")
                .ok_or_else(|| self.err(node, "a frame has no texture"))?;
            let duration = f.get("duration").and_then(Value::as_f64).unwrap_or(1.0);
            let ticks = if speed == 0.0 {
                0
            } else {
                (duration / speed * TICKS_PER_SECOND).round().max(1.0) as u16
            };
            let (path, region) = self.resolve_texture(node, texture)?;
            frames.push(self.frame(node, path, region, ticks)?);
        }

        let start = if playing {
            0
        } else {
            (node.f64_prop("frame", 0.0) as usize).min(frames.len() - 1)
        };
        Ok(Some(
            self.sprite(index, node, frames, start, playing, looping),
        ))
    }

    fn sprite(
        &self,
        index: usize,
        node: &Node,
        frames: Vec<PlannedFrame>,
        start_frame: usize,
        playing: bool,
        looping: bool,
    ) -> PlannedSprite {
        PlannedSprite {
            name: node.name.clone(),
            node: index,
            flip_h: node.flip_h(),
            flip_v: node.flip_v(),
            frames,
            start_frame,
            playing,
            looping,
        }
    }

    /// Convert one frame's image and work out where it sits.
    fn frame(
        &mut self,
        node: &Node,
        path: PathBuf,
        region: Option<Region>,
        ticks: u16,
    ) -> Result<PlannedFrame, SceneError> {
        let graphic = self.graphic(node, path, region)?;
        let g = &self.plan.graphics[graphic];
        let (ox, oy) = node.offset();
        let (mut dx, mut dy) = (ox.round() as i32, oy.round() as i32);
        if node.centered() {
            dx -= (g.width / 2) as i32;
            dy -= (g.height / 2) as i32;
        }
        Ok(PlannedFrame {
            graphic,
            dx,
            dy,
            ticks,
        })
    }

    fn graphic(
        &mut self,
        node: &Node,
        path: PathBuf,
        region: Option<Region>,
    ) -> Result<usize, SceneError> {
        if !self.images.contains_key(&path) {
            let img = image::open(&path)
                .map_err(|e| self.err(node, format!("could not load {}: {e}", path.display())))?
                .to_rgba8();
            self.images.insert(path.clone(), img);
        }
        let img = &self.images[&path];
        let region = region.unwrap_or((0, 0, img.width(), img.height()));

        if let Some(&index) = self.graphics.get(&(path.clone(), region)) {
            return Ok(index);
        }
        let graphic = gfx::to_tiles(img, region, &mut self.plan.palette)
            .map_err(|e| self.err(node, format!("{}: {e}", path.display())))?;
        let index = self.plan.graphics.len();
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let (x, y, w, h) = region;
        self.plan
            .graphic_sources
            .push(format!("{file} ({w}x{h} at {x},{y})"));
        self.plan.graphics.push(graphic);
        self.graphics.insert((path, region), index);
        Ok(index)
    }

    /// The image file and the region of it that a texture value shows.
    /// None means the whole image.
    fn resolve_texture(
        &self,
        node: &Node,
        value: &Value,
    ) -> Result<(PathBuf, Option<Region>), SceneError> {
        match value.resource_ref() {
            Some(ResourceRef::Ext(id)) => {
                let ext = self
                    .scene
                    .ext(id)
                    .ok_or_else(|| self.err(node, format!("ExtResource {id:?} not found")))?;
                if ext.type_name != "Texture2D" {
                    return Err(self.err(
                        node,
                        format!("texture {id:?} is a {}, not a Texture2D", ext.type_name),
                    ));
                }
                Ok((ext.path.clone(), None))
            }
            Some(ResourceRef::Sub(id)) => {
                let sub = self
                    .scene
                    .sub(id)
                    .ok_or_else(|| self.err(node, format!("SubResource {id:?} not found")))?;
                if sub.type_name != "AtlasTexture" {
                    return Err(self.err(
                        node,
                        format!("textures of type {} are not supported", sub.type_name),
                    ));
                }
                let atlas = sub
                    .prop("atlas")
                    .ok_or_else(|| self.err(node, format!("AtlasTexture {id:?} has no atlas")))?;
                let (path, _) = self.resolve_texture(node, atlas)?;
                let rect = sub
                    .prop("region")
                    .and_then(Value::as_rect2)
                    .ok_or_else(|| self.err(node, format!("AtlasTexture {id:?} has no region")))?;
                Ok((path, Some(to_region(rect))))
            }
            None => Err(self.err(node, "texture is not a resource")),
        }
    }

    fn err(&self, node: &Node, message: impl std::fmt::Display) -> SceneError {
        self.scene
            .error(node.line, format!("{}: {message}", node.name))
    }
}

fn to_region((x, y, w, h): (f64, f64, f64, f64)) -> Region {
    (x as u32, y as u32, w as u32, h as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn plans_the_test_scene() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/sprites");
        let scene = Scene::load(&dir, &dir.join("main.tscn")).unwrap();
        let plan = plan_sprites(&scene).unwrap();

        let names: Vec<&str> = plan.sprites.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Player", "Coin", "Enemy"]);

        // player.png is 16x16, centred on its node.
        let player = &plan.sprites[0];
        assert_eq!(scene.nodes[player.node].name, "Player");
        assert_eq!((player.frames[0].dx, player.frames[0].dy), (-8, -8));
        assert!(!player.playing);

        // Player and Coin share one graphic; Enemy's two frames add two more.
        assert_eq!(plan.sprites[1].frames[0].graphic, player.frames[0].graphic);
        assert_eq!(plan.graphics.len(), 3);

        let coin = &plan.sprites[1];
        assert_eq!(coin.node, 3);
        assert!(coin.flip_v);

        // 1.0 / 8 fps = 7.5 frames at 60 Hz, rounded to 8.
        let enemy = &plan.sprites[2];
        assert!(enemy.playing && enemy.looping);
        assert_eq!(enemy.frames.len(), 2);
        assert!(enemy.frames.iter().all(|f| f.ticks == 8 && f.dx == -8));
    }

    fn plan_text(text: &str) -> Result<SpritePlan, SceneError> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/sprites");
        let scene = Scene::parse(&dir, &dir.join("t.tscn"), text)?;
        plan_sprites(&scene)
    }

    fn rotated_sprites(count: usize) -> String {
        let mut text = String::from(
            "[gd_scene format=3]\n\
             [ext_resource type=\"Texture2D\" path=\"res://sprites/player.png\" id=\"1\"]\n\
             [node name=\"Main\" type=\"Node2D\"]\n",
        );
        for i in 0..count {
            text.push_str(&format!(
                "[node name=\"S{i}\" type=\"Sprite2D\" parent=\".\"]\n\
                 rotation = {}\ntexture = ExtResource(\"1\")\n",
                0.1 * (i + 1) as f64
            ));
        }
        text
    }

    #[test]
    fn hidden_sprites_are_planned() {
        let plan = plan_text(
            "[gd_scene format=3]\n\
             [ext_resource type=\"Texture2D\" path=\"res://sprites/player.png\" id=\"1\"]\n\
             [node name=\"Main\" type=\"Node2D\"]\nvisible = false\n\
             [node name=\"S\" type=\"Sprite2D\" parent=\".\"]\ntexture = ExtResource(\"1\")\n",
        )
        .unwrap();
        assert_eq!(plan.sprites.len(), 1);
    }

    #[test]
    fn flips_fold_into_the_affine_matrix() {
        let t = Transform2D::new(0.0, (2.0, 2.0), 0.0, (0.0, 0.0));
        assert_eq!(affine_matrix(&t, true, false), Some([-8192, 0, 0, 8192]));
        assert_eq!(affine_matrix(&Transform2D::IDENTITY, true, true), None);
    }

    #[test]
    fn hidden_sprites_count_towards_affine_matrices() {
        let text = rotated_sprites(33).replace("rotation = 3.3", "visible = false\nrotation = 3.3");
        assert!(text.contains("visible = false"));
        assert!(plan_text(&text).is_err());
    }

    #[test]
    fn allows_32_affine_matrices() {
        assert!(plan_text(&rotated_sprites(32)).is_ok());
    }

    #[test]
    fn names_sprites_past_32_affine_matrices() {
        let err = plan_text(&rotated_sprites(33)).unwrap_err();
        assert!(err.message.contains("33 different ways"), "{err}");
        assert!(err.message.contains("S32"), "{err}");
    }
}

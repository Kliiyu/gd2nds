//! sprites.rs
//! Turns the scene's Sprite2D and AnimatedSprite2D nodes into a sprite
//! plan: which graphics each sprite shows, where, and for how long.
//! A Sprite2D is planned as a one-frame animation that never advances,
//! so the runtime only needs one kind of sprite.

use std::collections::HashMap;
use std::path::PathBuf;

use image::RgbaImage;

use crate::gfx::{self, Graphic, Palette, Region};
use crate::scene::{Node, Scene, SceneError};
use crate::variant::{ResourceRef, Value};

/// The DS has 128 OAM entries per screen.
pub const MAX_SPRITES: usize = 128;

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
    /// The node's global position, rounded to whole pixels.
    pub x: i32,
    pub y: i32,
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

    // Tree order is draw order: later nodes draw on top.
    for node in &scene.nodes {
        if !node.global_visible {
            continue;
        }
        let sprite = match node.type_name.as_str() {
            "Sprite2D" => b.sprite2d(node)?,
            "AnimatedSprite2D" => b.animated_sprite2d(node)?,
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
    Ok(b.plan)
}

impl Builder<'_> {
    fn sprite2d(&mut self, node: &Node) -> Result<Option<PlannedSprite>, SceneError> {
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
        Ok(Some(self.sprite(node, vec![frame], 0, false, false)))
    }

    fn animated_sprite2d(&mut self, node: &Node) -> Result<Option<PlannedSprite>, SceneError> {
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
        Ok(Some(self.sprite(node, frames, start, playing, looping)))
    }

    fn sprite(
        &self,
        node: &Node,
        frames: Vec<PlannedFrame>,
        start_frame: usize,
        playing: bool,
        looping: bool,
    ) -> PlannedSprite {
        let (x, y) = node.global_position;
        PlannedSprite {
            name: node.name.clone(),
            x: x.round() as i32,
            y: y.round() as i32,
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

        // player.png is 16x16, centred on (64, 96).
        let player = &plan.sprites[0];
        assert_eq!((player.x, player.y), (64, 96));
        assert_eq!((player.frames[0].dx, player.frames[0].dy), (-8, -8));
        assert!(!player.playing);

        // Player and Coin share one graphic; Enemy's two frames add two more.
        assert_eq!(plan.sprites[1].frames[0].graphic, player.frames[0].graphic);
        assert_eq!(plan.graphics.len(), 3);

        let coin = &plan.sprites[1];
        assert_eq!((coin.x, coin.y), (120, 40));
        assert!(coin.flip_v);

        // 1.0 / 8 fps = 7.5 frames at 60 Hz, rounded to 8.
        let enemy = &plan.sprites[2];
        assert!(enemy.playing && enemy.looping);
        assert_eq!(enemy.frames.len(), 2);
        assert!(enemy.frames.iter().all(|f| f.ticks == 8 && f.dx == -8));
    }
}

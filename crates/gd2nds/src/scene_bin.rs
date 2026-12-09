//! scene_bin.rs
//! The scene file the runtime loads from NitroFS: one little-endian blob
//! with the node tree, sprites, animation frames, graphics, palette and
//! pixels, compressed with the BIOS LZ77 format.
//!
//! The layout matches the structs in runtime/include/gdds/scene_format.h,
//! so the runtime reads it in place after decompressing. Every section
//! starts on a 4-byte boundary.
//!
//! ```text
//! header   52 bytes   magic "GDSC", version, counts, VRAM step, offsets
//! nodes    32 bytes each
//! sprites  12 bytes each
//! frames    8 bytes each
//! graphics 12 bytes each
//! palette   2 bytes each
//! names     NUL-terminated node names
//! pixels    each graphic's tiles, at the offset its record gives
//! ```

use crate::lz77;
use crate::scene::Scene;
use crate::sprites::SpritePlan;
use crate::transform::to_fx;
use crate::vram::VramPlan;

pub const MAGIC: &[u8; 4] = b"GDSC";
pub const VERSION: u16 = 1;

/// Must match GD_MAX_NODES in the runtime.
pub const MAX_NODES: usize = 1024;

pub const HEADER_SIZE: usize = 52;
pub const NODE_SIZE: usize = 32;
pub const SPRITE_SIZE: usize = 12;
pub const FRAME_SIZE: usize = 8;
pub const GRAPHIC_SIZE: usize = 12;

/// Node types the runtime knows. Anything else is a plain node: it is
/// kept in the tree, but has no transform and draws nothing.
pub const TYPE_NODE: u8 = 0;
pub const TYPE_NODE2D: u8 = 1;
pub const TYPE_SPRITE2D: u8 = 2;
pub const TYPE_ANIMATED_SPRITE2D: u8 = 3;

pub const NODE_VISIBLE: u8 = 1;
pub const NODE_CANVAS_ITEM: u8 = 2;

pub const SPRITE_FLIP_H: u8 = 1;
pub const SPRITE_FLIP_V: u8 = 2;
pub const SPRITE_PLAYING: u8 = 4;
pub const SPRITE_LOOPING: u8 = 8;

/// Root nodes have this as their parent.
pub const NO_PARENT: u16 = 0xFFFF;

fn node_type(type_name: &str) -> u8 {
    match type_name {
        "Node2D" => TYPE_NODE2D,
        "Sprite2D" => TYPE_SPRITE2D,
        "AnimatedSprite2D" => TYPE_ANIMATED_SPRITE2D,
        _ => TYPE_NODE,
    }
}

struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i16(&mut self, v: i16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn align4(&mut self) {
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
    }
    fn pos(&self) -> u32 {
        self.0.len() as u32
    }
    fn set_u32(&mut self, at: usize, v: u32) {
        self.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
}

fn to_u16(n: usize, what: &str) -> Result<u16, String> {
    u16::try_from(n).map_err(|_| format!("the scene has {n} {what}; at most 65535 fit"))
}

/// Lay the scene out as the runtime reads it, before compression.
pub fn encode(scene: &Scene, plan: &SpritePlan, vram: &VramPlan) -> Result<Vec<u8>, String> {
    if scene.nodes.len() > MAX_NODES {
        return Err(format!(
            "the scene has {} nodes; the DS runtime holds at most {MAX_NODES}",
            scene.nodes.len()
        ));
    }
    let frame_count: usize = plan.sprites.iter().map(|s| s.frames.len()).sum();
    let colors = plan.palette.colors();

    let mut w = Writer(Vec::new());
    w.0.extend_from_slice(MAGIC);
    w.u16(VERSION);
    w.u16(to_u16(scene.nodes.len(), "nodes")?);
    w.u16(to_u16(plan.sprites.len(), "sprites")?);
    w.u16(to_u16(frame_count, "animation frames")?);
    w.u16(to_u16(plan.graphics.len(), "graphics")?);
    w.u16(to_u16(colors.len(), "colours")?);
    w.u8(vram.step_shift());
    w.u8(vram.banks() as u8);
    w.u16(0);
    // Section offsets, filled in as the sections are written.
    let offsets_at = w.0.len();
    for _ in 0..8 {
        w.u32(0);
    }
    debug_assert_eq!(w.0.len(), HEADER_SIZE);

    // Names first, in memory, so nodes can point into them.
    let mut names = Vec::new();
    let mut name_offsets = Vec::new();
    for node in &scene.nodes {
        name_offsets.push(to_u16(names.len(), "bytes of node names")?);
        names.extend_from_slice(node.name.as_bytes());
        names.push(0);
    }

    let nodes_off = w.pos();
    for (node, &name) in scene.nodes.iter().zip(&name_offsets) {
        let t = &node.local;
        let [a, b, c, d] = t.linear_fx();
        for v in [a, b, c, d, to_fx(t.origin.0), to_fx(t.origin.1)] {
            w.i32(v);
        }
        w.u16(node.parent.map_or(NO_PARENT, |p| p as u16));
        w.u8(node_type(&node.type_name));
        let mut flags = 0;
        if node.visible() {
            flags |= NODE_VISIBLE;
        }
        if node.is_canvas_item() {
            flags |= NODE_CANVAS_ITEM;
        }
        w.u8(flags);
        w.u16(name);
        w.u16(0);
    }

    let sprites_off = w.pos();
    let mut first_frame = 0;
    for s in &plan.sprites {
        w.u16(s.node as u16);
        w.u16(first_frame as u16);
        w.u16(s.frames.len() as u16);
        w.u16(s.start_frame as u16);
        let mut flags = 0;
        for (on, bit) in [
            (s.flip_h, SPRITE_FLIP_H),
            (s.flip_v, SPRITE_FLIP_V),
            (s.playing, SPRITE_PLAYING),
            (s.looping, SPRITE_LOOPING),
        ] {
            if on {
                flags |= bit;
            }
        }
        w.u8(flags);
        w.u8(0);
        w.u16(0);
        first_frame += s.frames.len();
    }

    let frames_off = w.pos();
    for f in plan.sprites.iter().flat_map(|s| &s.frames) {
        w.u16(f.graphic as u16);
        w.i16(f.dx as i16);
        w.i16(f.dy as i16);
        w.u16(f.ticks);
    }

    let graphics_off = w.pos();
    let mut pixel_offset = 0;
    for (g, &vram_offset) in plan.graphics.iter().zip(&vram.offsets) {
        w.u32(pixel_offset);
        w.u32(vram_offset);
        w.u8(g.shape.width as u8);
        w.u8(g.shape.height as u8);
        w.u8(g.width as u8);
        w.u8(g.height as u8);
        // Shapes are at least 8x8, so this stays 4-byte aligned.
        pixel_offset += g.pixels.len() as u32;
    }

    let palette_off = w.pos();
    for &c in colors {
        w.u16(c);
    }
    w.align4();

    let names_off = w.pos();
    w.0.extend_from_slice(&names);
    w.align4();

    let pixels_off = w.pos();
    for g in &plan.graphics {
        w.0.extend_from_slice(&g.pixels);
    }
    let total = w.pos();

    let section = |from: u32, to: u32| (to - from) as usize;
    debug_assert_eq!(
        section(nodes_off, sprites_off),
        scene.nodes.len() * NODE_SIZE
    );
    debug_assert_eq!(
        section(sprites_off, frames_off),
        plan.sprites.len() * SPRITE_SIZE
    );
    debug_assert_eq!(section(frames_off, graphics_off), frame_count * FRAME_SIZE);
    debug_assert_eq!(
        section(graphics_off, palette_off),
        plan.graphics.len() * GRAPHIC_SIZE
    );

    for (i, v) in [
        nodes_off,
        sprites_off,
        frames_off,
        graphics_off,
        palette_off,
        names_off,
        pixels_off,
        total,
    ]
    .into_iter()
    .enumerate()
    {
        w.set_u32(offsets_at + 4 * i, v);
    }
    Ok(w.0)
}

/// The compressed file as it goes into NitroFS.
pub fn encode_compressed(
    scene: &Scene,
    plan: &SpritePlan,
    vram: &VramPlan,
) -> Result<Vec<u8>, String> {
    Ok(lz77::compress(&encode(scene, plan, vram)?))
}

/// The header of a decoded scene file, for `dump-scene` and tests.
#[derive(Debug, PartialEq)]
pub struct Header {
    pub version: u16,
    pub nodes: u16,
    pub sprites: u16,
    pub frames: u16,
    pub graphics: u16,
    pub colors: u16,
    pub step_shift: u8,
    pub banks: u8,
    pub total_size: u32,
}

/// Unpack and check a scene file's header.
pub fn read_header(file: &[u8]) -> Result<Header, String> {
    let data = lz77::decompress(file).ok_or("not LZ77 data")?;
    if data.len() < HEADER_SIZE || &data[..4] != MAGIC {
        return Err("not a gd2nds scene".into());
    }
    let u16_at = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]);
    let header = Header {
        version: u16_at(4),
        nodes: u16_at(6),
        sprites: u16_at(8),
        frames: u16_at(10),
        graphics: u16_at(12),
        colors: u16_at(14),
        step_shift: data[16],
        banks: data[17],
        total_size: u32::from_le_bytes(data[48..52].try_into().unwrap()),
    };
    if header.total_size as usize != data.len() {
        return Err(format!(
            "the header says {} bytes but there are {}",
            header.total_size,
            data.len()
        ));
    }
    Ok(header)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sprites, vram};
    use std::path::Path;

    #[test]
    fn encodes_the_test_scene() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/sprites");
        let scene = Scene::load(&dir, &dir.join("main.tscn")).unwrap();
        let plan = sprites::plan_sprites(&scene).unwrap();
        let vram = vram::plan(&plan.graphics, &plan.graphic_sources).unwrap();
        let raw = encode(&scene, &plan, &vram).unwrap();

        let header = read_header(&lz77::compress(&raw)).unwrap();
        assert_eq!(
            header,
            Header {
                version: VERSION,
                nodes: 5,
                sprites: 3,
                frames: 4,
                graphics: 3,
                colors: plan.palette.colors().len() as u16,
                step_shift: 5,
                banks: 1,
                total_size: raw.len() as u32,
            }
        );

        // Coin is node 3: local position (20, 20) under Group, flip_v.
        let node = &raw[HEADER_SIZE + 3 * NODE_SIZE..][..NODE_SIZE];
        let i32_at = |i: usize| i32::from_le_bytes(node[i..i + 4].try_into().unwrap());
        assert_eq!([i32_at(0), i32_at(12)], [4096, 4096]);
        assert_eq!([i32_at(16), i32_at(20)], [20 * 4096, 20 * 4096]);
        assert_eq!(u16::from_le_bytes([node[24], node[25]]), 2);
        assert_eq!(node[26], TYPE_SPRITE2D);
        assert_eq!(node[27], NODE_VISIBLE | NODE_CANVAS_ITEM);

        let sprites_off = u32::from_le_bytes(raw[24..28].try_into().unwrap()) as usize;
        let coin = &raw[sprites_off + SPRITE_SIZE..][..SPRITE_SIZE];
        assert_eq!(coin[0], 3);
        assert_eq!(coin[8], SPRITE_FLIP_V);
    }

    #[test]
    fn rejects_other_files() {
        assert!(read_header(&lz77::compress(b"hello")).is_err());
        assert!(read_header(b"GDSC").is_err());
    }
}

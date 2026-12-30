//! tileset.rs
//! Reads a Godot TileSet, from the scene or its own `.tres` file: its
//! atlas images, and where and how each tile is drawn. Collision shapes,
//! terrains and custom data are ignored, since nothing on the DS uses them
//! yet.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use image::RgbaImage;

use crate::scene::{ExtResource, ResourceFile, SubResource};
use crate::variant::{ResourceRef, Value};

#[derive(Debug)]
pub struct TileSet {
    /// The size of a cell, in pixels.
    pub tile_size: (i32, i32),
    /// Atlases by source id. None for a source gd2nds can't draw.
    pub sources: BTreeMap<u16, Option<Atlas>>,
    /// What the DS will not show, for the build's output.
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub struct Atlas {
    pub image: RgbaImage,
    margins: (i32, i32),
    separation: (i32, i32),
    region_size: (i32, i32),
    tiles: HashMap<(u16, u16), AtlasTile>,
}

#[derive(Debug)]
struct AtlasTile {
    size_in_atlas: (i32, i32),
    /// The tile's settings, by alternative id; 0 is the tile itself.
    alternatives: HashMap<u16, TileData>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TileData {
    pub texture_origin: (i32, i32),
    pub flip_h: bool,
    pub flip_v: bool,
    pub transpose: bool,
}

/// The bits Godot adds to a cell's alternative id when the cell is flipped
/// or turned in the editor.
pub const CELL_FLIP_H: u16 = 1 << 12;
pub const CELL_FLIP_V: u16 = 1 << 13;
pub const CELL_TRANSPOSE: u16 = 1 << 14;

/// x, y, width and height in the atlas image.
pub type Rect = (i32, i32, i32, i32);

impl Atlas {
    /// The part of the image a tile shows, and its settings. None if the
    /// atlas has no such tile, which Godot draws as nothing.
    pub fn tile(&self, coords: (u16, u16), alternative: u16) -> Option<(Rect, TileData)> {
        let tile = self.tiles.get(&coords)?;
        let id = alternative & !(CELL_FLIP_H | CELL_FLIP_V | CELL_TRANSPOSE);
        let data = tile.alternatives.get(&id)?;
        let place = |margin, coord: u16, region, separation| {
            margin + i32::from(coord) * (region + separation)
        };
        let size = |count, region, separation| count * region + (count - 1) * separation;
        let (rw, rh) = self.region_size;
        let (sx, sy) = self.separation;
        Some((
            (
                place(self.margins.0, coords.0, rw, sx),
                place(self.margins.1, coords.1, rh, sy),
                size(tile.size_in_atlas.0, rw, sx),
                size(tile.size_in_atlas.1, rh, sy),
            ),
            *data,
        ))
    }
}

/// Where a TileSet's resources are looked up: the scene or `.tres` file
/// that holds it.
struct Lookup<'a> {
    ext: &'a [ExtResource],
    sub: &'a [SubResource],
}

/// Read the TileSet that `value`, a node's `tile_set`, points to.
pub fn load(
    project_dir: &Path,
    value: &Value,
    ext: &[ExtResource],
    sub: &[SubResource],
) -> Result<TileSet, String> {
    match value.resource_ref() {
        Some(ResourceRef::Sub(id)) => {
            let set = find_sub(sub, id)?;
            read(set, &Lookup { ext, sub })
        }
        Some(ResourceRef::Ext(id)) => {
            let file = ext
                .iter()
                .find(|r| r.id == id)
                .ok_or_else(|| format!("ExtResource {id:?} not found"))?;
            if file.path.extension().is_none_or(|e| e != "tres") {
                return Err(format!(
                    "the TileSet {} is not a .tres file; save it as text",
                    file.res
                ));
            }
            let file = ResourceFile::load(project_dir, &file.path).map_err(|e| e.to_string())?;
            let lookup = Lookup {
                ext: &file.ext_resources,
                sub: &file.sub_resources,
            };
            read(&file.main, &lookup).map_err(|e| format!("{}: {e}", file.path.display()))
        }
        None => Err("tile_set is not a resource".into()),
    }
}

fn find_sub<'a>(sub: &'a [SubResource], id: &str) -> Result<&'a SubResource, String> {
    sub.iter()
        .find(|r| r.id == id)
        .ok_or_else(|| format!("SubResource {id:?} not found"))
}

fn vector2i(res: &SubResource, key: &str, default: (i32, i32)) -> (i32, i32) {
    res.prop(key)
        .and_then(Value::as_vector2i)
        .unwrap_or(default)
}

fn read(set: &SubResource, lookup: &Lookup) -> Result<TileSet, String> {
    if set.type_name != "TileSet" {
        return Err(format!("tile_set is a {}, not a TileSet", set.type_name));
    }
    if set.prop("tile_shape").is_some_and(|v| *v != Value::Int(0)) {
        return Err("isometric and hexagonal TileSets are not supported; use square tiles".into());
    }
    let tile_size = vector2i(set, "tile_size", (16, 16));
    if tile_size.0 < 1 || tile_size.1 < 1 {
        return Err(format!("the TileSet's tile_size is {tile_size:?}"));
    }

    let mut out = TileSet {
        tile_size,
        sources: BTreeMap::new(),
        warnings: Vec::new(),
    };
    for (key, value) in &set.props {
        let Some(id) = key.strip_prefix("sources/") else {
            continue;
        };
        let id: u16 = id
            .parse()
            .map_err(|_| format!("bad TileSet source id {id:?}"))?;
        let Some(ResourceRef::Sub(source)) = value.resource_ref() else {
            return Err(format!(
                "TileSet source {id} is not saved inside the TileSet"
            ));
        };
        let source = find_sub(lookup.sub, source)?;
        let atlas = if source.type_name == "TileSetAtlasSource" {
            read_atlas(id, source, lookup, &mut out.warnings)?
        } else {
            out.warnings.push(format!(
                "TileSet source {id} is a {}, which the DS can't draw; its tiles are left out",
                source.type_name
            ));
            None
        };
        out.sources.insert(id, atlas);
    }
    Ok(out)
}

fn read_atlas(
    id: u16,
    source: &SubResource,
    lookup: &Lookup,
    warnings: &mut Vec<String>,
) -> Result<Option<Atlas>, String> {
    let Some(texture) = source.prop("texture") else {
        return Ok(None);
    };
    let file = match texture.resource_ref() {
        Some(ResourceRef::Ext(ext)) => lookup.ext.iter().find(|r| r.id == ext),
        _ => None,
    }
    .ok_or_else(|| format!("the texture of TileSet source {id} is not an image file"))?;
    let image = image::open(&file.path)
        .map_err(|e| format!("could not load {}: {e}", file.path.display()))?
        .to_rgba8();

    let mut tiles: HashMap<(u16, u16), AtlasTile> = HashMap::new();
    let mut animated = 0;
    let mut tinted = 0;
    // Tiles are properties such as `2:0/0 = 0` (the tile exists),
    // `2:0/size_in_atlas` and `2:0/1/flip_h` (of alternative 1).
    for (key, value) in &source.props {
        let mut parts = key.splitn(3, '/');
        let Some(coords) = parts.next().and_then(parse_coords) else {
            continue;
        };
        let Some(second) = parts.next() else {
            continue;
        };
        let tile = tiles.entry(coords).or_insert_with(|| AtlasTile {
            size_in_atlas: (1, 1),
            alternatives: HashMap::new(),
        });
        let Ok(alternative) = second.parse::<u16>() else {
            match second {
                "size_in_atlas" => tile.size_in_atlas = value.as_vector2i().unwrap_or((1, 1)),
                "animation_frames_count" => animated += 1,
                _ => {}
            }
            continue;
        };
        let data = tile.alternatives.entry(alternative).or_default();
        let on = *value == Value::Bool(true);
        match parts.next() {
            Some("texture_origin") => {
                data.texture_origin = value.as_vector2i().unwrap_or((0, 0));
            }
            Some("flip_h") => data.flip_h = on,
            Some("flip_v") => data.flip_v = on,
            Some("transpose") => data.transpose = on,
            Some("modulate" | "z_index") => tinted += 1,
            _ => {}
        }
    }
    let name = &file.res;
    if animated > 0 {
        warnings.push(format!(
            "{name}: {animated} animated tile(s) show only their first frame on the DS"
        ));
    }
    if tinted > 0 {
        warnings.push(format!(
            "{name}: tiles' modulate and z_index are not supported on the DS yet"
        ));
    }

    Ok(Some(Atlas {
        image,
        margins: vector2i(source, "margins", (0, 0)),
        separation: vector2i(source, "separation", (0, 0)),
        region_size: vector2i(source, "texture_region_size", (16, 16)),
        tiles,
    }))
}

/// `"3:1"` -> `(3, 1)`.
fn parse_coords(text: &str) -> Option<(u16, u16)> {
    let (x, y) = text.split_once(':')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

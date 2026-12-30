//! tiles.rs
//! Turns the scene's TileMapLayer nodes (and older TileMaps) into DS
//! backgrounds: 8x8 tiles without duplicates, their palettes, and a map of
//! tile numbers for each layer.
//!
//! Each layer is painted, cell by cell, the way Godot draws it, onto a grid
//! of 8x8 blocks, and the blocks become the DS tiles. That way any cell
//! size works, as do tiles bigger than their cell, and two Godot tiles that
//! share a corner share DS tiles too.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::scene::{Node, Scene, SceneError};
use crate::sprites::SpritePlan;
use crate::tileset::{self, TileSet};
use crate::variant::Value;

/// The main engine's backgrounds; must match GD_MAX_LAYERS in the runtime.
pub const MAX_LAYERS: usize = 4;

/// VRAM for tiles: bank D less the 16 KB the runtime keeps screen maps in.
/// Must match GD_BG_TILES_MAX in the runtime.
pub const TILES_CAPACITY: usize = 112 * 1024;

/// A map entry has 10 bits for the tile number.
const MAX_TILES: usize = 1024;

/// A background reads its tiles from a multiple of 16 KB.
const TILE_BASE_STEP: usize = 16 * 1024;

const MAP_FLIP_H: u16 = 1 << 10;
const MAP_FLIP_V: u16 = 1 << 11;

#[derive(Debug, Default)]
pub struct TilePlan {
    pub layers: Vec<PlannedLayer>,
    /// The background palette. Entry 0 is the project's clear colour.
    pub palette: Vec<u16>,
    /// 256 colours per tile, instead of 16 palettes of 15 colours.
    pub colors_256: bool,
    /// Tile graphics, as they go into VRAM after the screen maps.
    pub tiles: Vec<u8>,
}

#[derive(Debug)]
pub struct PlannedLayer {
    pub name: String,
    /// Index into `Scene::nodes`.
    pub node: usize,
    /// Added to the node's z_index: a TileMap layer's own.
    pub z_index: i32,
    /// The map's top-left corner, in 8x8 tiles from the node.
    pub x: i32,
    pub y: i32,
    /// In 8x8 tiles.
    pub width: usize,
    pub height: usize,
    /// width * height DS map entries, row by row.
    pub map: Vec<u16>,
    /// Where the layer's tiles start in background VRAM, in 16 KB steps.
    pub tile_base: u8,
    /// How many tiles that tile set has, for `dump-scene`.
    pub tile_count: usize,
}

/// 8x8 pixels, row by row: 15-bit colours, or CLEAR.
type Block = [u16; 64];
const CLEAR: u16 = 0xFFFF;
const CLEAR_BLOCK: Block = [CLEAR; 64];

/// A layer as painted, before it is split into tiles.
struct Painted<'a> {
    name: String,
    node: &'a Node,
    node_index: usize,
    z_index: i32,
    blocks: BTreeMap<(i32, i32), Block>,
}

/// One cell of a tile map, as Godot saves it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cell {
    x: i32,
    y: i32,
    source: u16,
    atlas: (u16, u16),
    alternative: u16,
}

/// A 15-bit DS colour.
pub fn ds_color([r, g, b]: [u8; 3]) -> u16 {
    (r as u16 >> 3) | ((g as u16 >> 3) << 5) | ((b as u16 >> 3) << 10)
}

/// Plan every tile layer. `backdrop` is the clear colour, which shows where
/// nothing is drawn.
pub fn plan_tiles(scene: &Scene, backdrop: u16) -> Result<TilePlan, SceneError> {
    let layers = paint_layers(scene)?;
    if layers.len() > MAX_LAYERS {
        let names: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
        return Err(scene.error(
            0,
            format!(
                "the scene has {} tile layers ({}), but the DS has only {MAX_LAYERS} backgrounds; \
                 merge some of them",
                layers.len(),
                names.join(", ")
            ),
        ));
    }

    // Layers share a tile set while its tiles fit in the map's 10 bits.
    let mut sets: Vec<TileBank> = Vec::new();
    let mut layer_sets = Vec::new();
    for layer in &layers {
        let shared = sets.iter().enumerate().find_map(|(i, set)| {
            let set = set.with(layer);
            (set.tiles.len() <= MAX_TILES).then_some((i, set))
        });
        let (index, set) = shared.unwrap_or_else(|| (sets.len(), TileBank::new().with(layer)));
        if set.tiles.len() > MAX_TILES {
            return Err(scene.error(
                layer.node.line,
                format!(
                    "{}: the layer uses {} different 8x8 tiles, but a DS background can have \
                     at most {MAX_TILES}",
                    layer.name,
                    set.tiles.len()
                ),
            ));
        }
        if index < sets.len() {
            sets[index] = set;
        } else {
            sets.push(set);
        }
        layer_sets.push(index);
    }

    let mut plan = TilePlan {
        palette: vec![backdrop],
        ..TilePlan::default()
    };
    let all_tiles = || sets.iter().flat_map(|s| &s.tiles);
    let palettes = pack_palettes(all_tiles());
    match &palettes {
        Some(palettes) => {
            for (i, colors) in palettes.iter().enumerate() {
                plan.palette.resize(i * 16 + 1, backdrop);
                plan.palette.extend(colors);
            }
        }
        None => {
            let colors: BTreeSet<u16> = all_tiles().flat_map(tile_colors).collect();
            if colors.len() > 255 {
                return Err(scene.error(
                    0,
                    format!(
                        "the scene's tile layers use {} colours (after converting to 15-bit \
                         colour), but the DS has 255 for backgrounds",
                        colors.len()
                    ),
                ));
            }
            plan.colors_256 = true;
            plan.palette.extend(colors);
        }
    }

    // Lay the tile sets out in VRAM, and number the tiles' colours.
    let mut bases = Vec::new();
    let mut tile_palettes = Vec::new();
    for set in &sets {
        plan.tiles
            .resize(plan.tiles.len().next_multiple_of(TILE_BASE_STEP), 0);
        bases.push(1 + plan.tiles.len() / TILE_BASE_STEP);
        let mut numbers = Vec::new();
        for tile in &set.tiles {
            match &palettes {
                Some(palettes) => {
                    let used = tile_colors(tile);
                    let number = palettes
                        .iter()
                        .position(|p| used.iter().all(|c| p.contains(c)))
                        .expect("every tile was packed");
                    let index = |c| match c {
                        CLEAR => 0,
                        c => palettes[number].iter().position(|&p| p == c).unwrap() as u8 + 1,
                    };
                    // Two pixels a byte, the left one in the low half.
                    for pair in tile.chunks(2) {
                        plan.tiles.push(index(pair[0]) | (index(pair[1]) << 4));
                    }
                    numbers.push(number as u16);
                }
                None => {
                    for &c in tile {
                        plan.tiles.push(match c {
                            CLEAR => 0,
                            c => plan.palette[1..].iter().position(|&p| p == c).unwrap() as u8 + 1,
                        });
                    }
                    numbers.push(0);
                }
            }
        }
        tile_palettes.push(numbers);
    }
    if plan.tiles.len() > TILES_CAPACITY {
        let counts: Vec<String> = layers
            .iter()
            .zip(&layer_sets)
            .map(|(l, &s)| format!("{} ({} tiles)", l.name, sets[s].tiles.len()))
            .collect();
        return Err(scene.error(
            0,
            format!(
                "the scene's tile layers need {} KB of VRAM for tiles, but the DS has {} KB: {}",
                plan.tiles.len().div_ceil(1024),
                TILES_CAPACITY / 1024,
                counts.join(", ")
            ),
        ));
    }

    for (layer, &set) in layers.iter().zip(&layer_sets) {
        plan.layers.push(map_layer(
            layer,
            &sets[set],
            &tile_palettes[set],
            bases[set] as u8,
        ));
    }
    Ok(plan)
}

/// A layer's blocks as DS map entries, cut to the part that has tiles.
fn map_layer(layer: &Painted, set: &TileBank, palettes: &[u16], tile_base: u8) -> PlannedLayer {
    let xs = || layer.blocks.keys().map(|k| k.0);
    let ys = || layer.blocks.keys().map(|k| k.1);
    let (x, y) = (xs().min().unwrap_or(0), ys().min().unwrap_or(0));
    let width = xs().max().map_or(0, |max| (max - x + 1) as usize);
    let height = ys().max().map_or(0, |max| (max - y + 1) as usize);
    let mut map = vec![0; width * height];
    for (&(bx, by), block) in &layer.blocks {
        let entry = set.numbers[block];
        let palette = palettes[(entry & (MAX_TILES as u16 - 1)) as usize];
        map[(by - y) as usize * width + (bx - x) as usize] = entry | (palette << 12);
    }
    PlannedLayer {
        name: layer.name.clone(),
        node: layer.node_index,
        z_index: layer.z_index,
        x,
        y,
        width,
        height,
        map,
        tile_base,
        tile_count: set.tiles.len(),
    }
}

/// Up to 1024 different tiles. Mirrored tiles count as the same, since
/// the map can flip them.
#[derive(Clone)]
struct TileBank {
    tiles: Vec<Block>,
    /// The map entry (tile number and flips) that shows a block.
    numbers: HashMap<Block, u16>,
}

impl TileBank {
    /// Tile 0 is always empty, for the space around a map.
    fn new() -> Self {
        let mut set = TileBank {
            tiles: Vec::new(),
            numbers: HashMap::new(),
        };
        set.add(&CLEAR_BLOCK);
        set
    }

    fn add(&mut self, block: &Block) {
        if self.numbers.contains_key(block) {
            return;
        }
        let number = self.tiles.len() as u16;
        self.tiles.push(*block);
        for flips in [0, MAP_FLIP_H, MAP_FLIP_V, MAP_FLIP_H | MAP_FLIP_V] {
            // A symmetric tile keeps its plain entry.
            self.numbers
                .entry(flipped(block, flips))
                .or_insert(number | flips);
        }
    }

    /// This set with a layer's tiles added.
    fn with(&self, layer: &Painted) -> TileBank {
        let mut set = self.clone();
        for block in layer.blocks.values() {
            set.add(block);
        }
        set
    }
}

fn flipped(block: &Block, flips: u16) -> Block {
    std::array::from_fn(|i| {
        let (mut x, mut y) = (i % 8, i / 8);
        if flips & MAP_FLIP_H != 0 {
            x = 7 - x;
        }
        if flips & MAP_FLIP_V != 0 {
            y = 7 - y;
        }
        block[y * 8 + x]
    })
}

fn tile_colors(tile: &Block) -> BTreeSet<u16> {
    tile.iter().copied().filter(|&c| c != CLEAR).collect()
}

/// Share the tiles' colours out over at most 16 palettes of 15, so that
/// each tile finds all of its colours in one. None if they don't fit.
fn pack_palettes<'a>(tiles: impl Iterator<Item = &'a Block>) -> Option<Vec<Vec<u16>>> {
    let sets: BTreeSet<BTreeSet<u16>> = tiles.map(tile_colors).collect();
    let mut sets: Vec<BTreeSet<u16>> = sets.into_iter().collect();
    // Big sets first; small ones often fit inside them.
    sets.sort_by_key(|s| std::cmp::Reverse(s.len()));

    let mut palettes: Vec<Vec<u16>> = Vec::new();
    for set in sets {
        let missing = |p: &Vec<u16>| set.iter().filter(|c| !p.contains(c)).count();
        let best = palettes
            .iter()
            .enumerate()
            .filter(|(_, p)| p.len() + missing(p) <= 15)
            .min_by_key(|(_, p)| missing(p))
            .map(|(i, _)| i);
        let index = match best {
            Some(i) => i,
            None if palettes.len() < 16 && set.len() <= 15 => {
                palettes.push(Vec::new());
                palettes.len() - 1
            }
            None => return None,
        };
        for c in set {
            if !palettes[index].contains(&c) {
                palettes[index].push(c);
            }
        }
    }
    Some(palettes)
}

// ---------------------------------------------------------------------------
// Painting

fn paint_layers(scene: &Scene) -> Result<Vec<Painted<'_>>, SceneError> {
    let mut layers = Vec::new();
    // Layers often share a TileSet; read each once.
    let mut tilesets: HashMap<String, TileSet> = HashMap::new();

    for (index, node) in scene.nodes.iter().enumerate() {
        let err = |m: String| scene.error(node.line, format!("{}: {m}", node.name));
        let cells = match node.type_name.as_str() {
            "TileMapLayer" => layer_cells(node).map_err(err)?,
            "TileMap" => tile_map_cells(node).map_err(err)?,
            _ => continue,
        };
        let cells: Vec<_> = cells.into_iter().filter(|l| !l.cells.is_empty()).collect();
        let Some(tile_set) = node.prop("tile_set") else {
            continue;
        };
        if cells.is_empty() {
            continue;
        }
        let warn = |m: &str| {
            eprintln!(
                "warning: {}:{}: {}: {m}",
                scene.path.display(),
                node.line,
                node.name
            )
        };
        if !node.global.is_translation() {
            return Err(err(
                "a rotated, scaled or skewed tile layer is not supported on the DS".into(),
            ));
        }
        if node.bool_prop("y_sort_enabled", false) {
            warn("y_sort_enabled is not supported on the DS yet; the layer draws by z_index");
        }

        let key = format!("{tile_set:?}");
        if !tilesets.contains_key(&key) {
            let set = tileset::load(
                &scene.project_dir,
                tile_set,
                &scene.ext_resources,
                &scene.sub_resources,
            )
            .map_err(err)?;
            for w in &set.warnings {
                warn(w);
            }
            tilesets.insert(key.clone(), set);
        }
        let set = &tilesets[&key];

        let quadrant = (node.f64_prop("rendering_quadrant_size", 16.0) as i32).max(1);
        for layer in cells {
            let (blocks, missing) = paint(set, layer.cells, quadrant);
            if missing > 0 {
                warn(&format!(
                    "{missing} cell(s) use tiles the TileSet does not have; they stay empty"
                ));
            }
            layers.push(Painted {
                name: layer.name,
                node,
                node_index: index,
                z_index: layer.z_index,
                blocks,
            });
        }
    }
    Ok(layers)
}

struct LayerCells {
    name: String,
    z_index: i32,
    cells: Vec<Cell>,
}

/// A TileMapLayer's cells: a version number, then 12 bytes for each.
fn layer_cells(node: &Node) -> Result<Vec<LayerCells>, String> {
    let Some(data) = node.prop("tile_map_data") else {
        return Ok(Vec::new());
    };
    if !node.bool_prop("enabled", true) {
        return Ok(Vec::new());
    }
    let bytes = data
        .as_bytes()
        .ok_or("tile_map_data is not a PackedByteArray")?;
    let cells = match bytes.split_first_chunk::<2>() {
        None => Vec::new(),
        Some(([0, 0], cells)) if cells.len() % 12 == 0 => decode_cells(cells),
        Some(([0, 0], _)) => return Err("tile_map_data is cut short".into()),
        Some((version, _)) => {
            return Err(format!(
                "tile_map_data has format {}; gd2nds reads format 0, from Godot 4.7",
                u16::from_le_bytes(*version)
            ))
        }
    };
    Ok(vec![LayerCells {
        name: node.name.clone(),
        z_index: 0,
        cells,
    }])
}

/// The cells of each layer of a TileMap, the node TileMapLayer replaced.
fn tile_map_cells(node: &Node) -> Result<Vec<LayerCells>, String> {
    let mut layers = Vec::new();
    for i in 0.. {
        let prefix = format!("layer_{i}/");
        if !node.props.iter().any(|(k, _)| k.starts_with(&prefix)) {
            break;
        }
        let key = |name: &str| format!("{prefix}{name}");
        let Some(data) = node.prop(&key("tile_data")) else {
            continue;
        };
        if !node.bool_prop(&key("enabled"), true) {
            continue;
        }
        if node.f64_prop("format", 0.0) != 2.0 {
            return Err(
                "the TileMap was saved by an old Godot; open and save the scene in Godot 4.7"
                    .into(),
            );
        }
        // The same 12 bytes a cell as a TileMapLayer, as three ints.
        let bytes: Option<Vec<u8>> = data.call_args("PackedInt32Array").and_then(|ints| {
            let ints: Option<Vec<[u8; 4]>> = ints
                .iter()
                .map(|v| match v {
                    Value::Int(n) => Some((*n as i32).to_le_bytes()),
                    _ => None,
                })
                .collect();
            Some(ints?.concat())
        });
        let bytes = bytes
            .filter(|b| b.len() % 12 == 0)
            .ok_or_else(|| format!("{prefix}tile_data is damaged"))?;
        let name = node.str_prop(&key("name")).unwrap_or("");
        layers.push(LayerCells {
            name: if name.is_empty() {
                format!("{}/{i}", node.name)
            } else {
                format!("{}/{name}", node.name)
            },
            z_index: node.f64_prop(&key("z_index"), 0.0) as i32,
            cells: decode_cells(&bytes),
        });
    }
    Ok(layers)
}

fn decode_cells(bytes: &[u8]) -> Vec<Cell> {
    bytes
        .as_chunks::<12>()
        .0
        .iter()
        .map(|c| {
            let u = |i: usize| u16::from_le_bytes([c[i], c[i + 1]]);
            Cell {
                x: i32::from(u(0) as i16),
                y: i32::from(u(2) as i16),
                source: u(4),
                atlas: (u(6), u(8)),
                alternative: u(10),
            }
        })
        .collect()
}

/// Godot's drawing order, which shows where tiles overlap: square groups of
/// cells ("quadrants") from the top, right to left; in each, columns from
/// the left, top to bottom.
fn paint_order(cell: &Cell, quadrant: i32) -> (i32, std::cmp::Reverse<i32>, i32, i32) {
    (
        cell.y.div_euclid(quadrant),
        std::cmp::Reverse(cell.x.div_euclid(quadrant)),
        cell.x,
        cell.y,
    )
}

/// Draw the cells. Also counts the cells whose tile the set does not have.
fn paint(
    set: &TileSet,
    mut cells: Vec<Cell>,
    quadrant: i32,
) -> (BTreeMap<(i32, i32), Block>, usize) {
    cells.sort_by_key(|c| paint_order(c, quadrant));
    let mut blocks: BTreeMap<(i32, i32), Block> = BTreeMap::new();
    let mut missing = 0;
    for cell in cells {
        let atlas = match set.sources.get(&cell.source) {
            Some(Some(atlas)) => atlas,
            // A kind of source that has had its own warning.
            Some(None) => continue,
            None => {
                missing += 1;
                continue;
            }
        };
        let Some((region, tile)) = atlas.tile(cell.atlas, cell.alternative) else {
            missing += 1;
            continue;
        };
        let placed = place_tile(set.tile_size, &cell, region, &tile);
        let (rx, ry, rw, rh) = region;
        for dy in 0..placed.height {
            for dx in 0..placed.width {
                let mut sx = if placed.flip_h {
                    placed.width - 1 - dx
                } else {
                    dx
                };
                let mut sy = if placed.flip_v {
                    placed.height - 1 - dy
                } else {
                    dy
                };
                if placed.transpose {
                    std::mem::swap(&mut sx, &mut sy);
                }
                debug_assert!(sx < rw && sy < rh);
                let (ix, iy) = ((rx + sx) as u32, (ry + sy) as u32);
                if ix >= atlas.image.width() || iy >= atlas.image.height() {
                    continue;
                }
                let [r, g, b, a] = atlas.image.get_pixel(ix, iy).0;
                if a < 128 {
                    continue;
                }
                let (x, y) = (placed.x + dx, placed.y + dy);
                let block = blocks
                    .entry((x.div_euclid(8), y.div_euclid(8)))
                    .or_insert(CLEAR_BLOCK);
                block[(y.rem_euclid(8) * 8 + x.rem_euclid(8)) as usize] = ds_color([r, g, b]);
            }
        }
    }
    (blocks, missing)
}

#[derive(Debug, PartialEq)]
struct Placed {
    /// The top-left pixel, from the layer's node.
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flip_h: bool,
    flip_v: bool,
    transpose: bool,
}

/// Where a cell's tile goes, as in TileMapLayer's
/// compute_transformed_tile_dest_rect() in Godot: centred on the cell, then
/// moved by its texture origin, with the cell's flips applied to all of it.
fn place_tile(
    cell_size: (i32, i32),
    cell: &Cell,
    region: tileset::Rect,
    tile: &tileset::TileData,
) -> Placed {
    let on = |bit| cell.alternative & bit != 0;
    let (cell_flip_h, cell_flip_v) = (on(tileset::CELL_FLIP_H), on(tileset::CELL_FLIP_V));
    let cell_transpose = on(tileset::CELL_TRANSPOSE);
    let transpose = tile.transpose != cell_transpose;
    let (tile_h, tile_v, origin) = if cell_transpose {
        let (ox, oy) = tile.texture_origin;
        (tile.flip_v, tile.flip_h, (oy, ox))
    } else {
        (tile.flip_h, tile.flip_v, tile.texture_origin)
    };
    let (_, _, rw, rh) = region;
    let (width, height) = if transpose { (rh, rw) } else { (rw, rh) };

    // In half pixels, so the centre of an odd size is exact.
    let axis = |size: i32, origin: i32, flip: bool, cell: i32, cell_size: i32| {
        let mut start = -size - 2 * origin;
        if flip {
            start = -(start + 2 * size);
        }
        (start + 2 * cell * cell_size + cell_size).div_euclid(2)
    };
    Placed {
        x: axis(width, origin.0, cell_flip_h, cell.x, cell_size.0),
        y: axis(height, origin.1, cell_flip_v, cell.y, cell_size.1),
        width,
        height,
        flip_h: cell_flip_h != tile_h,
        flip_v: cell_flip_v != tile_v,
        transpose,
    }
}

// ---------------------------------------------------------------------------
// Draw order

/// Warn if sprites and layers alternate more than the DS's four priorities
/// allow. The runtime then draws the sprites furthest back too far forward.
/// This counts everything visible at the start, on screen or not.
pub fn check_priorities(scene: &Scene, sprites: &SpritePlan, tiles: &TilePlan) {
    if let Some(message) = priority_problem(scene, sprites, tiles) {
        eprintln!("warning: {}: {message}", scene.path.display());
    }
}

fn priority_problem(scene: &Scene, sprites: &SpritePlan, tiles: &TilePlan) -> Option<String> {
    struct Item<'a> {
        order: (i32, usize, usize), // z, node, layer
        sprite: Option<&'a str>,    // its name, or None for a layer
    }
    let mut items = Vec::new();
    let visible = |node: usize| scene.nodes[node].global_visible;
    for (i, l) in tiles
        .layers
        .iter()
        .enumerate()
        .filter(|(_, l)| visible(l.node))
    {
        let z = scene.nodes[l.node].global_z + l.z_index;
        items.push(Item {
            order: (z, l.node, i),
            sprite: None,
        });
    }
    for s in sprites.sprites.iter().filter(|s| visible(s.node)) {
        items.push(Item {
            order: (scene.nodes[s.node].global_z, s.node, 0),
            sprite: Some(&s.name),
        });
    }
    items.sort_by_key(|item| std::cmp::Reverse(item.order));

    // Front to back, as in the runtime's order.c.
    let (mut priority, mut has_layer) = (0, false);
    let mut stuck = Vec::new();
    for item in items {
        match item.sprite {
            None => has_layer = true,
            Some(name) => {
                if has_layer {
                    priority += 1;
                    has_layer = false;
                }
                if priority > 3 {
                    stuck.push(name);
                }
            }
        }
    }
    (!stuck.is_empty()).then(|| {
        format!(
            "the DS can put sprites at 4 depths between tile layers, and this scene needs {}; \
             these sprites may show in front of a layer that should cover them: {}",
            priority + 1,
            stuck.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sprites;
    use image::{Rgba, RgbaImage};
    use std::path::{Path, PathBuf};

    const RED: u16 = 31;
    const GREEN: u16 = 31 << 5;
    const BLUE: u16 = 31 << 10;

    /// A project folder with one atlas, removed when dropped.
    struct Project(PathBuf);

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Project {
        fn new(name: &str, image: RgbaImage) -> Project {
            let dir = std::env::temp_dir().join(format!("gd2nds-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            image.save(dir.join("atlas.png")).unwrap();
            Project(dir)
        }

        fn scene(&self, nodes: &str) -> Scene {
            self.scene_with("", nodes)
        }

        /// A scene whose TileSet "set" has tiles 0:0, 1:0, 2:0 and so on, of
        /// 8x8 pixels.
        fn scene_with(&self, tile_props: &str, nodes: &str) -> Scene {
            let tiles: String = (0..8).map(|x| format!("{x}:0/0 = 0\n")).collect();
            let text = format!(
                "[gd_scene format=4]\n\
                 [ext_resource type=\"Texture2D\" path=\"res://atlas.png\" id=\"img\"]\n\
                 [sub_resource type=\"TileSetAtlasSource\" id=\"atlas\"]\n\
                 texture = ExtResource(\"img\")\n\
                 texture_region_size = Vector2i(8, 8)\n\
                 {tiles}{tile_props}\n\
                 [sub_resource type=\"TileSet\" id=\"set\"]\n\
                 tile_size = Vector2i(8, 8)\n\
                 sources/0 = SubResource(\"atlas\")\n\
                 [node name=\"Main\" type=\"Node2D\"]\n{nodes}"
            );
            Scene::parse(&self.0, &self.0.join("main.tscn"), &text).unwrap()
        }

        fn plan(&self, nodes: &str) -> Result<TilePlan, SceneError> {
            plan_tiles(&self.scene(nodes), 0)
        }
    }

    /// x, y, atlas x, alternative (with the cell's flips).
    type TestCell = (i16, i16, u16, u16);

    fn cell_bytes(cells: &[TestCell]) -> Vec<u8> {
        cells
            .iter()
            .flat_map(|&(x, y, tile, alt)| [x as u16, y as u16, 0, tile, 0, alt])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn layer(name: &str, props: &str, cells: &[TestCell]) -> String {
        let mut bytes = vec![0, 0];
        bytes.extend(cell_bytes(cells));
        let bytes: Vec<String> = bytes.iter().map(u8::to_string).collect();
        format!(
            "[node name=\"{name}\" type=\"TileMapLayer\" parent=\".\"]\n{props}\n\
             tile_map_data = PackedByteArray({})\ntile_set = SubResource(\"set\")\n",
            bytes.join(", ")
        )
    }

    /// 8x8 tiles in a row, each with a colour for every pixel.
    fn atlas(tiles: u32, color: impl Fn(u32, u32, u32) -> [u8; 3]) -> RgbaImage {
        RgbaImage::from_fn(tiles * 8, 8, |x, y| {
            let [r, g, b] = color(x / 8, x % 8, y);
            Rgba([r, g, b, 255])
        })
    }

    /// Tile 0 is red with a green top-left corner, tile 1 its mirror image,
    /// the rest are blue.
    fn corners() -> RgbaImage {
        atlas(8, |tile, x, y| match (tile, x, y) {
            (0, 0, 0) | (1, 7, 0) => [0, 255, 0],
            (0 | 1, _, _) => [255, 0, 0],
            _ => [0, 0, 255],
        })
    }

    /// The colour the DS shows at a pixel of a layer, as its background
    /// hardware works it out. None where it is clear.
    fn pixel(plan: &TilePlan, layer: usize, x: i32, y: i32) -> Option<u16> {
        let l = &plan.layers[layer];
        let (tx, ty) = (x.div_euclid(8) - l.x, y.div_euclid(8) - l.y);
        if tx < 0 || ty < 0 || tx as usize >= l.width || ty as usize >= l.height {
            return None;
        }
        let entry = l.map[ty as usize * l.width + tx as usize];
        let (mut px, mut py) = (x.rem_euclid(8) as usize, y.rem_euclid(8) as usize);
        if entry & MAP_FLIP_H != 0 {
            px = 7 - px;
        }
        if entry & MAP_FLIP_V != 0 {
            py = 7 - py;
        }
        let base = (l.tile_base as usize - 1) * TILE_BASE_STEP;
        let number = (entry & 1023) as usize;
        let index = if plan.colors_256 {
            plan.tiles[base + number * 64 + py * 8 + px] as usize
        } else {
            let byte = plan.tiles[base + number * 32 + py * 4 + px / 2];
            match (byte >> (px % 2 * 4)) & 15 {
                0 => 0,
                i => (entry >> 12) as usize * 16 + i as usize,
            }
        };
        (index != 0).then(|| plan.palette[index])
    }

    #[test]
    fn mirrored_tiles_share_graphics() {
        let project = Project::new("mirror", corners());
        let plan = project
            .plan(&layer("Ground", "", &[(-2, 3, 0, 0), (0, 3, 1, 0)]))
            .unwrap();
        let l = &plan.layers[0];
        assert_eq!((l.x, l.y, l.width, l.height), (-2, 3, 3, 1));
        // The empty tile, and one for both corners.
        assert_eq!(l.tile_count, 2);
        assert_eq!(l.map, [1, 0, 1 | MAP_FLIP_H]);
        assert_eq!(pixel(&plan, 0, -16, 24), Some(GREEN));
        assert_eq!(pixel(&plan, 0, -9, 24), Some(RED));
        assert_eq!(pixel(&plan, 0, -8, 24), None);
        assert_eq!(pixel(&plan, 0, 7, 24), Some(GREEN));
        assert!(!plan.colors_256);
    }

    #[test]
    fn cells_turn_and_flip() {
        use crate::tileset::{CELL_FLIP_H, CELL_FLIP_V, CELL_TRANSPOSE};
        // One green pixel at (2, 1), so every orientation differs.
        let image = atlas(8, |_, x, y| {
            if (x, y) == (2, 1) {
                [0, 255, 0]
            } else {
                [255, 0, 0]
            }
        });
        let project = Project::new("turn", image);
        // Godot transposes first, then flips.
        for (bits, x, y) in [
            (0, 2, 1),
            (CELL_FLIP_H, 5, 1),
            (CELL_FLIP_V, 2, 6),
            (CELL_TRANSPOSE, 1, 2),
            (CELL_TRANSPOSE | CELL_FLIP_H, 6, 2),
            (CELL_TRANSPOSE | CELL_FLIP_V, 1, 5),
            (CELL_TRANSPOSE | CELL_FLIP_H | CELL_FLIP_V, 6, 5),
        ] {
            let plan = project
                .plan(&layer("Ground", "", &[(0, 0, 0, bits)]))
                .unwrap();
            let green: Vec<(i32, i32)> = (0..64)
                .map(|i| (i % 8, i / 8))
                .filter(|&(x, y)| pixel(&plan, 0, x, y) == Some(GREEN))
                .collect();
            assert_eq!(green, [(x, y)], "bits {bits:#x}");
        }
    }

    #[test]
    fn overlapping_tiles_draw_in_godots_order() {
        // Tile 0 is 24 pixels wide, red, and centred on its 8 pixel cell.
        let image = RgbaImage::from_fn(64, 8, |x, _| {
            Rgba(if x < 24 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            })
        });
        let project = Project::new("overlap", image);
        let plan = |cells: &[TestCell]| {
            let scene = project.scene_with(
                "0:0/size_in_atlas = Vector2i(3, 1)\n",
                &layer("Ground", "", cells),
            );
            plan_tiles(&scene, 0).unwrap()
        };
        // In a quadrant of 16x16 cells the cell on the right is in front.
        assert_eq!(
            pixel(&plan(&[(4, 0, 0, 0), (5, 0, 3, 0)]), 0, 40, 0),
            Some(BLUE)
        );
        assert_eq!(
            pixel(&plan(&[(4, 0, 3, 0), (5, 0, 0, 0)]), 0, 32, 0),
            Some(RED)
        );
        // Quadrants draw right to left, so across the edge it is behind.
        assert_eq!(
            pixel(&plan(&[(15, 0, 0, 0), (16, 0, 3, 0)]), 0, 128, 0),
            Some(RED)
        );
        assert_eq!(
            pixel(&plan(&[(15, 0, 3, 0), (16, 0, 0, 0)]), 0, 120, 0),
            Some(BLUE)
        );
    }

    #[test]
    fn many_colours_need_256_colour_tiles() {
        // 20 colours in one tile.
        let image = atlas(8, |_, x, y| [((y * 8 + x) % 20) as u8 * 8, 0, 0]);
        let project = Project::new("colours", image);
        let plan = project.plan(&layer("Ground", "", &[(0, 0, 0, 0)])).unwrap();
        assert!(plan.colors_256);
        assert_eq!(plan.palette.len(), 21);
        for i in 0..64 {
            assert_eq!(pixel(&plan, 0, i % 8, i / 8), Some(i as u16 % 20));
        }

        // More than 255 is an error.
        let image = atlas(8, |tile, x, y| {
            [
                ((tile * 64 + y * 8 + x) % 32) as u8 * 8,
                tile as u8 * 16,
                y as u8 * 8,
            ]
        });
        let project = Project::new("colours2", image);
        let cells: Vec<TestCell> = (0..8).map(|i| (i, 0, i as u16, 0)).collect();
        let message = project
            .plan(&layer("Ground", "", &cells))
            .unwrap_err()
            .to_string();
        assert!(message.contains("the DS has 255"), "{message}");
    }

    #[test]
    fn palettes_hold_whole_tiles() {
        let block = |colors: std::ops::Range<u16>| -> Block {
            let n = colors.len();
            std::array::from_fn(|i| colors.start + (i % n) as u16)
        };
        // 10 + 5 colours fill one palette; 8 more need another.
        let tiles = [block(0..10), block(10..15), block(20..28), block(2..6)];
        let palettes = pack_palettes(tiles.iter()).unwrap();
        assert_eq!(palettes.len(), 2);
        for t in &tiles {
            let used = tile_colors(t);
            assert!(palettes.iter().any(|p| used.iter().all(|c| p.contains(c))));
        }
        assert!(palettes.iter().all(|p| p.len() <= 15));

        assert!(pack_palettes([block(0..16)].iter()).is_none());
        let many: Vec<Block> = (0..17).map(|i| block(i * 15..i * 15 + 15)).collect();
        assert!(pack_palettes(many[..16].iter()).is_some());
        assert!(pack_palettes(many.iter()).is_none());
    }

    #[test]
    fn limits_name_the_layers() {
        let project = Project::new("limits", corners());
        let one = [(0, 0, 0, 0)];
        let five: String = (1..=5).map(|i| layer(&format!("L{i}"), "", &one)).collect();
        let message = project.plan(&five).unwrap_err().to_string();
        assert!(
            message.contains("5 tile layers (L1, L2, L3, L4, L5)")
                && message.contains("only 4 backgrounds"),
            "{message}"
        );

        let message = project
            .plan(&layer("Tilted", "rotation = 0.5", &one))
            .unwrap_err()
            .to_string();
        assert!(message.contains("Tilted: a rotated"), "{message}");

        // Empty and disabled layers cost nothing.
        let four = five.replace(
            "L5\" type=\"TileMapLayer\" parent=\".\"]",
            "L5\" type=\"TileMapLayer\" parent=\".\"]\nenabled = false",
        );
        assert_eq!(project.plan(&four).unwrap().layers.len(), 4);
        let plan = project.plan(&layer("Empty", "", &[])).unwrap();
        assert!(plan.layers.is_empty() && plan.tiles.is_empty());
    }

    #[test]
    fn too_many_tiles_is_an_error() {
        // 8 rows of 8x8 tiles 160 wide, with every tile different.
        let image = RgbaImage::from_fn(160 * 8, 64, |x, y| {
            let (tile, px) = ((y / 8) * 160 + x / 8, (y % 8) * 8 + x % 8);
            let on = px == 0 || px == 62 || (1..12).contains(&px) && tile >> (px - 1) & 1 == 1;
            Rgba(if on { [255; 4] } else { [0, 0, 0, 255] })
        });
        let project = Project::new("tiles", image);
        let text = |count: usize| {
            let tiles: String = (0..count)
                .map(|i| format!("{}:{}/0 = 0\n", i % 160, i / 160))
                .collect();
            let bytes: Vec<u8> = (0..count as u16)
                .flat_map(|i| [i % 160, i / 160, 0, i % 160, i / 160, 0])
                .flat_map(u16::to_le_bytes)
                .collect();
            let bytes: Vec<String> = [0, 0].iter().chain(&bytes).map(u8::to_string).collect();
            let node = format!(
                "[node name=\"Big\" type=\"TileMapLayer\" parent=\".\"]\n\
                 tile_map_data = PackedByteArray({})\ntile_set = SubResource(\"set\")\n",
                bytes.join(",")
            );
            plan_tiles(&project.scene_with(&tiles, &node), 0)
        };
        let plan = text(1000).unwrap();
        assert_eq!(plan.layers[0].tile_count, 1001);
        let message = text(1100).unwrap_err().to_string();
        assert!(
            message.contains("Big: the layer uses 1101 different 8x8 tiles"),
            "{message}"
        );
    }

    #[test]
    fn reads_the_older_tile_map() {
        let project = Project::new("tilemap", corners());
        let ints = |cells: &[TestCell]| {
            let ints: Vec<String> = cell_bytes(cells)
                .chunks(4)
                .map(|c| i32::from_le_bytes(c.try_into().unwrap()).to_string())
                .collect();
            format!("PackedInt32Array({})", ints.join(", "))
        };
        let nodes = format!(
            "[node name=\"Map\" type=\"TileMap\" parent=\".\"]\n\
             tile_set = SubResource(\"set\")\nformat = 2\n\
             layer_0/name = \"Back\"\nlayer_0/tile_data = {}\n\
             layer_1/z_index = 3\nlayer_1/tile_data = {}\n",
            ints(&[(0, 0, 2, 0)]),
            ints(&[(-1, -1, 0, 0)])
        );
        let plan = project.plan(&nodes).unwrap();
        let layers: Vec<_> = plan
            .layers
            .iter()
            .map(|l| (l.name.as_str(), l.z_index, l.x, l.y))
            .collect();
        assert_eq!(layers, [("Map/Back", 0, 0, 0), ("Map/1", 3, -1, -1)]);
        assert_eq!(pixel(&plan, 0, 0, 0), Some(BLUE));
        assert_eq!(pixel(&plan, 1, -8, -8), Some(GREEN));

        let message = project
            .plan(&nodes.replace("format = 2", "format = 1"))
            .unwrap_err()
            .to_string();
        assert!(message.contains("old Godot"), "{message}");
    }

    #[test]
    fn warns_when_sprites_run_out_of_depths() {
        let project = Project::new("depths", corners());
        let sprite = |name: &str| {
            format!(
                "[node name=\"{name}\" type=\"Sprite2D\" parent=\".\"]\n\
                 texture = ExtResource(\"img\")\n"
            )
        };
        let one = [(0, 0, 0, 0)];
        let mut nodes = String::new();
        for i in 1..=4 {
            nodes += &sprite(&format!("S{i}"));
            nodes += &layer(&format!("L{i}"), "", &one);
        }
        let problem = |nodes: &str| {
            let scene = project.scene(nodes);
            let sprites = sprites::plan_sprites(&scene).unwrap();
            priority_problem(&scene, &sprites, &plan_tiles(&scene, 0).unwrap())
        };
        // Behind four layers takes a fifth depth.
        let message = problem(&nodes).unwrap();
        assert!(
            message.contains("needs 5") && message.ends_with(": S1"),
            "{message}"
        );
        // In front of the last layer, it needs only four.
        let front = nodes
            .replace("[node name=\"L1\"", "[node name=\"L0\"")
            .replacen("texture =", "z_index = 1\ntexture =", 1);
        assert_eq!(problem(&front), None);
    }

    #[test]
    fn plans_the_test_projects() {
        let projects = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects");
        let load = |name: &str| {
            let dir = projects.join(name);
            Scene::load(&dir, &dir.join("main.tscn")).unwrap()
        };
        let scene = load("platformer");
        let plan = plan_tiles(&scene, 0).unwrap();
        let names: Vec<&str> = plan.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["Hills", "Ground", "Plants"]);
        assert!(!plan.colors_256 && plan.tiles.len() < 8 * 1024);

        // 18x18 tiles don't fit the 8x8 grid, and still take one tile set.
        let plan = plan_tiles(&load("tiles"), 0).unwrap();
        assert!(plan.layers.iter().all(|l| l.tile_base == 1));
        assert!(plan.layers[0].tile_count < MAX_TILES);
    }
}

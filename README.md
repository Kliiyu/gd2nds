# gd2nds

Compile a Godot 4 project into a Nintendo DS `.nds` ROM.

gd2nds is an ahead-of-time compiler. GDScript is translated to C, scenes and
assets are converted to DS-native data, and everything is linked against a
small C runtime (`libgdds`) with [BlocksDS](https://github.com/blocksds/sdk).
There is no Godot engine and no script interpreter on the DS, so games run as
native ARM9 code.

- **Target:** Godot 4.7, 2D scenes first
- **Host compiler:** Rust
- **DS SDK:** BlocksDS

📖 **Documentation:** <https://kliiyu.github.io/gd2nds-docs/>

## Status

gd2nds is in early development and cannot compile real games yet.

| Milestone | What it delivers | State |
| --- | --- | --- |
| 1. Hello ROM | CLI reads `project.godot`, builds a ROM with a test sprite | Done, runs in melonDS |
| 2. Scenes and assets | `.tscn` parsing, sprites and `SpriteFrames` shown at editor positions, with rotation, scale and skew; scenes packed into NitroFS | Done, runs in melonDS |
| 3. GDScript core | Typed GDScript compiled to C: `_ready`, `_process`, `Input`, `position` | Core done, runs in DeSmuME; signals, timers and scene changes next |
| 4. Tilemaps and camera | `TileMapLayer` backgrounds, `Camera2D` scrolling, z-order | Done, runs in DeSmuME |
| 5. Hardening | Error messages with file and line, emulator tests, VRAM report | Planned |

Today the ROM shows the project's main scene on the top screen: its
`Sprite2D` and `AnimatedSprite2D` nodes where the Godot editor places them,
rotated, scaled, skewed and flipped, with animations playing. Every `.tscn`
is packed into the ROM, so later milestones can change scenes from scripts.

`TileMapLayer` nodes (and older `TileMap` nodes) become DS backgrounds that
scroll with the scene's `Camera2D`, with its limits, smoothing, drag margins
and offset working as in Godot. Levels can be far bigger than the screen.
Sprites and tile layers are drawn in Godot's order: by `z_index`, then by
place in the tree. Tiles have no collision yet, camera zoom and rotation are
ignored with a warning, and animated tiles show their first frame.

Typed GDScript attached to those nodes is compiled to C and runs every
frame: `_ready`, `_process` and `_physics_process`, exported and `@onready`
variables, `$Path` lookups, `Input` actions mapped to DS buttons, `Vector2`
maths on fixed point, `print()` to the bottom screen, and inheritance
between scripts. Untyped code, signals, `Timer`, `preload` and scene changes
are not supported yet; see [docs/decisions.md](docs/decisions.md) for the
choices behind int sizes, untyped code and input mapping.

## Requirements

- [Rust](https://rustup.rs/) (stable) to build gd2nds
- [BlocksDS](https://blocksds.skylyrac.net/) installed locally, **or** Docker
  to use the `skylyrac/blocksds` image
- An emulator such as [melonDS](https://melonds.kuribo64.net/), or a DS with a
  flashcart, to run the ROM

## Build gd2nds

```sh
git clone https://github.com/Kliiyu/gd2nds
cd gd2nds
cargo build --release
# the binary is target/release/gd2nds
```

## Usage

```text
gd2nds build <project_dir> [--out <dir>] [--emit-only]
gd2nds dump-scene <project_dir>

  --out <dir>    Build directory (default: <project_dir>/.gd2nds/build)
  --emit-only    Write the generated sources and stop before running make

Environment:
  BLOCKSDS       Path to BlocksDS core (default: /opt/blocksds/core)
```

### With BlocksDS installed

```sh
gd2nds build path/to/godot_project
# -> path/to/godot_project/.gd2nds/build/<name>.nds
```

### With Docker

```sh
gd2nds build tests/projects/hello --out build/hello --emit-only
docker run --rm -v "$PWD:/work" -w /work/build/hello skylyrac/blocksds:slim-v2.0.2 make
# -> build/hello/hello_ds.nds
```

Every pull request also builds the ROMs for `tests/projects/` in CI with
BlocksDS 2.0.2 and uploads them as the `test-roms` artifact.

### How a build is laid out

`gd2nds build` writes a BlocksDS project: the runtime sources, a `main.c`
that loads the main scene, and one file per scene under `nitrofs/scenes/`
(`res://levels/one.tscn` becomes `scenes/levels/one.scn`). A scene file holds
the node tree with fixed-point transforms, the sprites, their animation
frames, palette and graphics, compressed with the DS BIOS LZ77 format.
Sprite VRAM is planned at build time: gd2nds picks the sprite mapping that
fits, maps VRAM bank B after bank A when a scene needs more than 128 KB, and
fails with the names of the textures that do not fit in 256 KB.

## DS limits to keep in mind

The DS has a 67 MHz ARM9 with no FPU, 4 MB of RAM, 656 KB of VRAM and 128
sprites per screen. gd2nds will check these limits at build time and fail
with the assets responsible, rather than producing a ROM that misbehaves.
Two that apply today: a scene can use 256 KB of sprite graphics, and its
rotated, scaled or skewed sprites can use 32 different transforms (sprites
with the same rotation, scale, skew and flips share one).

Tile layers have limits of their own:

- 4 tile layers in a scene, since the DS has 4 backgrounds
- 1024 different 8x8 tiles in a layer (mirrored tiles count once) and 112 KB
  of tiles in all
- 16 palettes of 15 colours where every 8x8 tile fits in one palette, or
  else 255 colours for all layers together, which takes twice the VRAM
- 4 depths for sprites between tile layers; gd2nds warns when a scene needs
  more

`gd2nds dump-scene` shows how much of this a scene uses. See the
documentation for details.

## Repository layout

| Path | What it is |
| --- | --- |
| `crates/gd2nds` | The CLI and compiler (Rust) |
| `runtime/` | `libgdds`, the C runtime linked into every ROM |
| `templates/rom/` | BlocksDS Makefile and the `main.c` that loads the main scene |
| `tests/projects/` | Godot test projects |
| `.github/workflows/` | CI: `cargo fmt`, `clippy`, tests and a ROM build |

## Contributing

Bug reports and feature requests are welcome in
[Issues](https://github.com/Kliiyu/gd2nds/issues). Before opening a pull
request, run:

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
```

## License

[MIT](LICENSE)

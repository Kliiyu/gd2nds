//! main.rs
//! gd2nds: compile a Godot 4 project into a Nintendo DS ROM.
//!
//! It reads `project.godot` and every scene, compiles the project's
//! GDScript to C, converts sprites and tile maps to DS graphics, plans VRAM, packs
//! each scene into an LZ77-compressed file for NitroFS, writes a BlocksDS
//! build directory with the C runtime, and runs `make` to produce a `.nds`
//! file.

mod camera;
mod emit;
mod gfx;
mod input_map;
mod lz77;
mod project;
mod resource;
mod scene;
mod scene_bin;
mod scripts;
mod sprites;
mod tiles;
mod tileset;
mod transform;
mod variant;
mod vram;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::rc::Rc;

use camera::PlannedCamera;
use emit::PackedScene;
use input_map::InputMap;
use project::{ProjectConfig, TARGET_GODOT_VERSION};
use scene::Scene;
use scene_bin::SceneScripts;
use sprites::SpritePlan;
use tiles::TilePlan;
use vram::VramPlan;

const USAGE: &str = "\
gd2nds - compile a Godot 4 project into a Nintendo DS ROM

Usage:
  gd2nds build <project_dir> [--out <dir>] [--emit-only]
  gd2nds dump-scene <project_dir>
  gd2nds --version
  gd2nds --help

Options:
  --out <dir>    Build directory (default: <project_dir>/.gd2nds/build)
  --emit-only    Write the generated sources and stop before running make

Environment:
  BLOCKSDS       Path to BlocksDS core (default: /opt/blocksds/core)
";

struct BuildArgs {
    project_dir: PathBuf,
    out_dir: Option<PathBuf>,
    emit_only: bool,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("build") => match parse_build_args(&args[1..]) {
            Ok(build_args) => run_build(build_args),
            Err(message) => {
                eprintln!("error: {message}\n\n{USAGE}");
                ExitCode::from(2)
            }
        },
        Some("dump-scene") => match args.get(1..) {
            Some([dir]) => run_dump_scene(Path::new(dir)),
            _ => {
                eprintln!("error: dump-scene needs one project directory\n\n{USAGE}");
                ExitCode::from(2)
            }
        },
        Some("--version" | "-V") => {
            println!("gd2nds {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h") | None => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("error: unknown command {other:?}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn parse_build_args(args: &[String]) -> Result<BuildArgs, String> {
    let mut project_dir = None;
    let mut out_dir = None;
    let mut emit_only = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--emit-only" => emit_only = true,
            "--out" => {
                let dir = iter.next().ok_or("--out needs a directory")?;
                out_dir = Some(PathBuf::from(dir));
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag:?}")),
            path => {
                if project_dir.replace(PathBuf::from(path)).is_some() {
                    return Err("only one project directory can be given".into());
                }
            }
        }
    }
    Ok(BuildArgs {
        project_dir: project_dir.ok_or("missing <project_dir>")?,
        out_dir,
        emit_only,
    })
}

fn run_build(args: BuildArgs) -> ExitCode {
    let config = match ProjectConfig::load(&args.project_dir) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("error: {}: {e}", args.project_dir.display());
            return ExitCode::FAILURE;
        }
    };

    match config.godot_version() {
        Some(v) if v == TARGET_GODOT_VERSION => {}
        Some(v) => eprintln!(
            "warning: project was saved with Godot {v}; gd2nds targets Godot {TARGET_GODOT_VERSION}"
        ),
        None => eprintln!("warning: project.godot does not record a Godot version"),
    }

    let input_map = match InputMap::from_project(&config) {
        Ok(map) => map,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };

    let (scenes, main_scene, scripts) =
        match compile_project(&args.project_dir, &config, &input_map) {
            Ok(compiled) => compiled,
            Err(messages) => {
                for m in messages {
                    eprintln!("error: {m}");
                }
                return ExitCode::FAILURE;
            }
        };
    if main_scene.is_none() {
        eprintln!("warning: the project has no main scene; the ROM will show nothing");
    }
    for w in &scripts.warnings {
        eprintln!("warning: {w}");
    }
    let mut script_files = scripts.files;
    if !script_files.iter().any(|(p, _)| p == "gd2nds_input.h") {
        let (header, _) = input_map
            .header(&[], gd2nds_gdscript::emit_c::c_ident)
            .expect("no actions to look up");
        script_files.push(("gd2nds_input.h".to_string(), header));
    }

    let build_dir = args
        .out_dir
        .unwrap_or_else(|| args.project_dir.join(".gd2nds").join("build"));
    let output = match emit::emit(
        &config,
        &scenes,
        &script_files,
        main_scene.as_deref(),
        &build_dir,
    ) {
        Ok(output) => output,
        Err(e) => {
            eprintln!("error: could not write {}: {e}", build_dir.display());
            return ExitCode::FAILURE;
        }
    };
    println!(
        "gd2nds: \"{}\" -> {}",
        config.name(),
        output.build_dir.display()
    );

    if args.emit_only {
        println!("gd2nds: sources written; run `make` in the build directory to get the ROM");
        return ExitCode::SUCCESS;
    }

    run_make(&output.build_dir, &output.rom_name)
}

/// One scene, ready for the DS.
struct Compiled {
    scene: Scene,
    plan: SpritePlan,
    vram: VramPlan,
    tiles: TilePlan,
    cameras: Vec<PlannedCamera>,
    /// The LZ77-compressed scene file.
    data: Vec<u8>,
}

/// Plan a loaded scene's sprites, tile layers, cameras and VRAM, and pack it
/// into a scene file. `backdrop` is the project's clear colour.
fn pack_scene(scene: Scene, backdrop: u16, scripts: &SceneScripts) -> Result<Compiled, String> {
    let path = scene.path.clone();
    let plan = sprites::plan_sprites(&scene).map_err(|e| e.to_string())?;
    let vram = vram::plan(&plan.graphics, &plan.graphic_sources)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let tiles = tiles::plan_tiles(&scene, backdrop).map_err(|e| e.to_string())?;
    tiles::check_priorities(&scene, &plan, &tiles);
    let cameras = camera::plan_cameras(&scene).map_err(|e| e.to_string())?;
    let data = scene_bin::encode_compressed(&scene, &plan, &vram, &tiles, &cameras, scripts)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Compiled {
        scene,
        plan,
        vram,
        tiles,
        cameras,
        data,
    })
}

/// One scene on its own, without its scripts, for `dump-scene`.
fn compile_scene(
    project_dir: &Path,
    config: &ProjectConfig,
    path: &Path,
) -> Result<Compiled, String> {
    let scene = Scene::load(project_dir, path).map_err(|e| e.to_string())?;
    let backdrop = tiles::ds_color(config.clear_color());
    pack_scene(scene, backdrop, &SceneScripts::default())
}

/// Compile every scene in the project, so the game can change to any of
/// them, and every script. A broken main scene or script stops the build;
/// a broken other scene is left out with a warning, since the game may
/// never load it. Returns the scenes, the main scene's path inside the
/// project, and the compiled scripts; or the errors.
fn compile_project(
    project_dir: &Path,
    config: &ProjectConfig,
    input_map: &InputMap,
) -> Result<(Vec<PackedScene>, Option<String>, scripts::CompiledScripts), Vec<String>> {
    let main_path = scene::main_scene_path(project_dir, config).map_err(|e| vec![e])?;
    let mut files = scene::scene_files(project_dir);
    if let Some(main) = &main_path {
        if !main.is_file() {
            return Err(vec![format!(
                "run/main_scene points to {}, which does not exist",
                main.display()
            )]);
        }
        if !files.contains(main) {
            files.push(main.clone());
        }
    }

    let skip = |rel_path: &str, message: String| {
        eprintln!(
            "warning: {message}\nwarning: res://{rel_path} is left out of the ROM; \
             changing to it on the DS will fail"
        )
    };

    // Load the scenes first: scripts are typed from the scenes they are in.
    let mut loaded = Vec::new();
    for path in &files {
        let rel_path = scene::project_rel_path(project_dir, path)
            .ok_or_else(|| vec![format!("{} is outside the project", path.display())])?;
        match Scene::load(project_dir, path) {
            Ok(scene) => loaded.push((rel_path, Rc::new(scene))),
            Err(e) if Some(path) == main_path.as_ref() => return Err(vec![e.to_string()]),
            Err(e) => skip(&rel_path, e.to_string()),
        }
    }

    let with_res: Vec<(String, Rc<Scene>)> = loaded
        .iter()
        .map(|(rel, s)| (format!("res://{rel}"), Rc::clone(s)))
        .collect();
    let compiled_scripts = scripts::compile(project_dir, &with_res, input_map)?;
    drop(with_res);

    let backdrop = tiles::ds_color(config.clear_color());
    let mut scenes = Vec::new();
    for (rel_path, scene) in loaded {
        let is_main = main_path.as_ref() == Some(&scene.path);
        let scene = Rc::try_unwrap(scene).expect("the script compiler is done with the scene");
        let packed = compiled_scripts
            .for_scene(&scene)
            .map_err(|e| format!("res://{rel_path}: {e}"))
            .and_then(|s| pack_scene(scene, backdrop, &s));
        match packed {
            Ok(compiled) => scenes.push(PackedScene {
                rel_path,
                data: compiled.data,
            }),
            Err(message) if is_main => return Err(vec![message]),
            Err(message) => skip(&rel_path, message),
        }
    }

    let main_rel = main_path.and_then(|p| scene::project_rel_path(project_dir, &p));
    Ok((scenes, main_rel, compiled_scripts))
}

/// Print the main scene's node tree, sprites, VRAM plan and scene file,
/// for debugging.
fn run_dump_scene(project_dir: &Path) -> ExitCode {
    let config = match ProjectConfig::load(project_dir) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("error: {}: {e}", project_dir.display());
            return ExitCode::FAILURE;
        }
    };
    let path = match scene::main_scene_path(project_dir, &config) {
        Ok(Some(path)) => path,
        Ok(None) => {
            eprintln!("error: the project has no main scene (run/main_scene)");
            return ExitCode::FAILURE;
        }
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };
    let Compiled {
        scene,
        plan,
        vram,
        tiles,
        cameras,
        data,
    } = match compile_scene(project_dir, &config, &path) {
        Ok(compiled) => compiled,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };

    println!("{}", scene.path.display());
    println!("\nNodes (global transforms):");
    for (i, node) in scene.nodes.iter().enumerate() {
        let parent = node.parent.map_or("-".to_string(), |p| p.to_string());
        let hidden = if node.global_visible { "" } else { "  hidden" };
        let g = &node.global;
        let (x, y) = node.global_position();
        let place = if !node.is_canvas_item() {
            "no transform".to_string()
        } else if g.is_translation() {
            format!("at ({x:.1}, {y:.1})")
        } else {
            let rotation = g.x.1.atan2(g.x.0).to_degrees();
            let sx = g.x.0.hypot(g.x.1);
            let sy = (g.x.0 * g.y.1 - g.y.0 * g.x.1) / sx;
            format!("at ({x:.1}, {y:.1}) rotated {rotation:.1} deg, scaled ({sx:.2}, {sy:.2})")
        };
        println!(
            "  {i:<3}{:<12}{:<18}parent {parent:<4}{place}{hidden}",
            node.name, node.type_name
        );
    }

    let scripted: Vec<_> = scene.nodes.iter().filter(|n| n.script.is_some()).collect();
    if !scripted.is_empty() {
        println!("\nScripts:");
        for node in scripted {
            println!("  {:<16}{}", node.path, node.script.as_ref().unwrap().res);
        }
    }
    if !scene.connections.is_empty() {
        println!("\nConnections:");
        for c in &scene.connections {
            println!(
                "  {}.{} -> {}.{}()",
                scene.nodes[c.from].name, c.signal, scene.nodes[c.to].name, c.method
            );
        }
    }

    println!(
        "\nGraphics ({} palette colours, {} KB of sprite VRAM in {} bank(s), {}-byte steps):",
        plan.palette.colors().len() - 1,
        vram.used.div_ceil(1024),
        vram.banks(),
        vram.step
    );
    for (i, g) in plan.graphics.iter().enumerate() {
        println!(
            "  {i:<3}{} in a {}x{} shape at VRAM +0x{:05x}",
            plan.graphic_sources[i], g.shape.width, g.shape.height, vram.offsets[i]
        );
    }

    println!("\nSprites:");
    for s in &plan.sprites {
        let node = &scene.nodes[s.node];
        let state = if s.playing { "playing" } else { "still" };
        let affine = match sprites::affine_matrix(&node.global, s.flip_h, s.flip_v) {
            Some(m) => format!(", affine {m:?}"),
            None => String::new(),
        };
        println!(
            "  {:<12}node {}, {} frame(s), {state}{}{}{affine}",
            s.name,
            s.node,
            s.frames.len(),
            if s.flip_h { ", flip_h" } else { "" },
            if s.flip_v { ", flip_v" } else { "" }
        );
        for f in &s.frames {
            println!(
                "      graphic {} at ({}, {}) from the node for {} ticks",
                f.graphic, f.dx, f.dy, f.ticks
            );
        }
    }

    if !tiles.layers.is_empty() {
        println!(
            "\nTile layers ({} KB of tiles in VRAM, {}):",
            tiles.tiles.len().div_ceil(1024),
            if tiles.colors_256 {
                "256 colours".to_string()
            } else {
                format!("{} palettes of 16", tiles.palette.len().div_ceil(16))
            }
        );
    }
    for l in &tiles.layers {
        println!(
            "  {:<16}{}x{} DS tiles from ({}, {}), {} different, z {}",
            l.name,
            l.width,
            l.height,
            l.x,
            l.y,
            l.tile_count,
            scene.nodes[l.node].global_z + l.z_index
        );
    }
    if !cameras.is_empty() {
        println!("\nCameras:");
    }
    for c in &cameras {
        println!(
            "  {:<16}limits {:?}{}{}",
            scene.nodes[c.node].name,
            c.limit,
            if c.smoothing { ", smoothed" } else { "" },
            if c.enabled { "" } else { ", disabled" }
        );
    }

    match scene_bin::read_header(&data) {
        Ok(h) => println!(
            "\nScene file: {} bytes, {} unpacked (format {})",
            data.len(),
            h.total_size,
            h.version
        ),
        Err(e) => println!("\nScene file: {} bytes, unreadable: {e}", data.len()),
    }
    ExitCode::SUCCESS
}

fn run_make(build_dir: &Path, rom_name: &str) -> ExitCode {
    let blocksds = std::env::var_os("BLOCKSDS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/opt/blocksds/core"));
    if !blocksds.join("sys").is_dir() {
        eprintln!(
            "error: BlocksDS not found at {}.\n\
             Install BlocksDS and set BLOCKSDS, or build inside the BlocksDS Docker image:\n  \
             docker run --rm -v \"$PWD:/work\" -w /work/{} skylyrac/blocksds:slim-v2.0.2 make",
            blocksds.display(),
            build_dir.display()
        );
        return ExitCode::FAILURE;
    }

    let status = Command::new("make")
        .current_dir(build_dir)
        .env("BLOCKSDS", &blocksds)
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("gd2nds: built {}", build_dir.join(rom_name).display());
            ExitCode::SUCCESS
        }
        Ok(s) => {
            eprintln!("error: make failed ({s})");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("error: could not run make: {e}");
            ExitCode::FAILURE
        }
    }
}

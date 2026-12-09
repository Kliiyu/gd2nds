//! main.rs
//! gd2nds: compile a Godot 4 project into a Nintendo DS ROM.
//!
//! Milestone 2 reads `project.godot` and the main scene, converts its
//! sprites to DS graphics, writes a BlocksDS build directory with the C
//! runtime and the generated scene, and runs `make` to produce a `.nds` file.

mod emit;
mod gfx;
mod project;
mod resource;
mod scene;
mod sprites;
mod variant;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use project::{ProjectConfig, TARGET_GODOT_VERSION};
use scene::Scene;
use sprites::SpritePlan;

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

    let (scene_name, plan) = match load_main_scene(&args.project_dir, &config) {
        Ok(Some((scene, plan))) => {
            let name = scene
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            (name, plan)
        }
        Ok(None) => {
            eprintln!("warning: the project has no main scene; the ROM will show nothing");
            ("no main scene".to_string(), SpritePlan::default())
        }
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };

    let build_dir = args
        .out_dir
        .unwrap_or_else(|| args.project_dir.join(".gd2nds").join("build"));
    let output = match emit::emit(&config, &plan, &scene_name, &build_dir) {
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

/// Load the main scene and plan its sprites. Ok(None) if there is no main scene.
fn load_main_scene(
    project_dir: &Path,
    config: &ProjectConfig,
) -> Result<Option<(Scene, SpritePlan)>, String> {
    let Some(path) = scene::main_scene_path(project_dir, config)? else {
        return Ok(None);
    };
    let scene = Scene::load(project_dir, &path).map_err(|e| e.to_string())?;
    let plan = sprites::plan_sprites(&scene).map_err(|e| e.to_string())?;
    Ok(Some((scene, plan)))
}

/// Print the main scene's node table and sprite plan, for debugging.
fn run_dump_scene(project_dir: &Path) -> ExitCode {
    let config = match ProjectConfig::load(project_dir) {
        Ok(config) => config,
        Err(e) => {
            eprintln!("error: {}: {e}", project_dir.display());
            return ExitCode::FAILURE;
        }
    };
    let (scene, plan) = match load_main_scene(project_dir, &config) {
        Ok(Some(loaded)) => loaded,
        Ok(None) => {
            eprintln!("error: the project has no main scene (run/main_scene)");
            return ExitCode::FAILURE;
        }
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };

    println!("{}", scene.path.display());
    println!("\nNodes:");
    for (i, node) in scene.nodes.iter().enumerate() {
        let parent = node.parent.map_or("-".to_string(), |p| p.to_string());
        let (x, y) = node.global_position;
        let hidden = if node.global_visible { "" } else { "  hidden" };
        println!(
            "  {i:<3}{:<12}{:<18}parent {parent:<4}at ({x}, {y}){hidden}",
            node.name, node.type_name
        );
    }

    println!(
        "\nGraphics ({} palette colours):",
        plan.palette.colors().len() - 1
    );
    for (i, g) in plan.graphics.iter().enumerate() {
        println!(
            "  {i:<3}{} in a {}x{} shape",
            plan.graphic_sources[i], g.shape.width, g.shape.height
        );
    }

    println!("\nSprites:");
    for s in &plan.sprites {
        let state = if s.playing { "playing" } else { "still" };
        println!(
            "  {:<12}at ({}, {}), {} frame(s), {state}{}",
            s.name,
            s.x,
            s.y,
            s.frames.len(),
            if s.flip_h { ", flip_h" } else { "" }
        );
        for f in &s.frames {
            println!(
                "      graphic {} top-left ({}, {}) for {} ticks",
                f.graphic,
                s.x + f.dx,
                s.y + f.dy,
                f.ticks
            );
        }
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
             docker run --rm -v \"$PWD:/work\" -w /work/{} skylyrac/blocksds:slim-latest make",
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

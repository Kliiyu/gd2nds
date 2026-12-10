//! End to end: build tests/projects/player with gd2nds, compile its
//! generated scripts with the runtime on the host (runtime/tests/
//! scene_host.c stands in for the DS's scene loader), and check the
//! scripts do what they do in Godot. Skipped if there is no `cc`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const RIGHT: u32 = 1 << 4;
const UP: u32 = 1 << 6;
const R: u32 = 1 << 8;

/// Build the project and the host runner; None if there is no C compiler.
fn build_runner(out: &Path) -> Option<PathBuf> {
    if Command::new("cc").arg("--version").output().is_err() {
        eprintln!("no C compiler; skipping");
        return None;
    }
    let _ = std::fs::remove_dir_all(out);
    let built = Command::new(env!("CARGO_BIN_EXE_gd2nds"))
        .arg("build")
        .arg(repo_root().join("tests/projects/player"))
        .arg("--out")
        .arg(out)
        .arg("--emit-only")
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );

    let exe = out.join("scene_host");
    let mut cc = Command::new("cc");
    cc.args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-fwrapv"]);
    cc.arg("-I").arg(out.join("runtime/include"));
    cc.arg("-I").arg(out.join("scripts"));
    for f in ["math.c", "tree.c", "script.c", "input.c"] {
        cc.arg(out.join("runtime/src").join(f));
    }
    for entry in std::fs::read_dir(out.join("scripts")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "c") {
            cc.arg(path);
        }
    }
    // The runner includes "../src/internal.h", so it sits next to the
    // build's runtime/src.
    let runner = out.join("runtime/tests/scene_host.c");
    std::fs::create_dir_all(runner.parent().unwrap()).unwrap();
    std::fs::copy(repo_root().join("runtime/tests/scene_host.c"), &runner).unwrap();
    cc.arg(&runner).arg("-lm").arg("-o").arg(&exe);
    let compiled = cc.output().unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    Some(exe)
}

fn run(exe: &Path, scene: &Path, frames: u32, commands: &[String]) -> String {
    let ran = Command::new(exe)
        .arg(scene)
        .arg(frames.to_string())
        .args(commands)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&ran.stdout).into_owned();
    assert!(
        ran.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    stdout
}

fn vector(out: &str, prefix: &str) -> (f64, f64) {
    let line = out
        .lines()
        .find(|l| l.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix:?} in:\n{out}"));
    let inner = line[prefix.len()..].trim().trim_matches(['(', ')']);
    let (x, y) = inner.split_once(", ").unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}

#[test]
fn the_player_moves_like_in_godot() {
    let out = std::env::temp_dir().join(format!("gd2nds-player-{}", std::process::id()));
    let Some(exe) = build_runner(&out) else {
        return;
    };
    let scene = out.join("nitrofs/scenes/main.scn");
    let commands: Vec<String> = [
        // A second of right at the exported speed of 70, then a second of
        // right with run (R) at 120, then up into the top margin.
        format!("hold:0:60:{RIGHT}"),
        format!("hold:60:120:{}", RIGHT | R),
        format!("hold:120:200:{UP}"),
        "visible:30:Shadow".into(),
        "pos:29:Enemy".into(),
        "pos:59:Player".into(),
        "pos:119:Player".into(),
        "pos:199:Player".into(),
        "visible:205:Shadow".into(),
    ]
    .to_vec();
    let stdout = run(&exe, &scene, 210, &commands);
    let _ = std::fs::remove_dir_all(&out);

    // _ready runs once, with the scene's position.
    assert!(
        stdout.starts_with("player ready at (64.0, 96.0)\n"),
        "{stdout}"
    );
    // speed is exported as 70 in main.tscn (60 in player.gd); a second of
    // frames adds up to exactly 1.0 s.
    assert_eq!(vector(&stdout, "59 Player "), (134.0, 96.0));
    assert_eq!(vector(&stdout, "119 Player "), (254.0f64.min(248.0), 96.0));
    // Clamped to MARGIN at the top.
    assert_eq!(vector(&stdout, "199 Player ").1, 8.0);
    // The shadow hides while moving and shows again when still.
    assert!(stdout.contains("30 Shadow false\n"), "{stdout}");
    assert!(stdout.contains("205 Shadow true\n"), "{stdout}");
    // The enemy bobs: height 10 (from the scene), half a second in is the
    // top of the sine wave, 10 px below its start of 64.
    let (_, y) = vector(&stdout, "29 Enemy ");
    assert!((y - 74.0).abs() < 0.05, "{stdout}");
}

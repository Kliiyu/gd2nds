//! End to end: build tests/projects/player, run it on the host and check
//! the scripts do what they do in Godot. Skipped if there is no `cc`.

mod common;

use common::{build_runner, run, vector};

const RIGHT: u32 = 1 << 4;
const UP: u32 = 1 << 6;
const R: u32 = 1 << 8;

#[test]
fn the_player_moves_like_in_godot() {
    let out = std::env::temp_dir().join(format!("gd2nds-player-{}", std::process::id()));
    let Some(exe) = build_runner("player", &out) else {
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

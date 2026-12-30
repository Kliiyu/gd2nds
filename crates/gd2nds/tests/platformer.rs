//! End to end: run tests/projects/platformer on the host and check that the
//! player and the camera are where Godot 4.7.1 puts them. Skipped if there
//! is no `cc`.

mod common;

use std::path::Path;

use common::{build_runner, run, vector};

const A: u32 = 1;
const RIGHT: u32 = 1 << 4;
const LEFT: u32 = 1 << 5;

const FRAMES: [u32; 7] = [30, 61, 90, 150, 230, 330, 399];

/// The player with the buttons below held, recorded from Godot.
const PLAYER: [(f64, f64); 7] = [
    (71.5, 200.0),
    (118.0, 191.5),
    (161.5, 143.1667),
    (251.5, 200.0),
    (233.5, 150.6667),
    (266.5, 200.0),
    (362.5, 200.0),
];

const SMOOTHING: &str = "position_smoothing_enabled = true\n";

/// Run the project with changes to its scene file. `camera` is where
/// Godot's get_screen_center_position() was with the same changes.
fn check(name: &str, edits: &[(&str, &str)], camera: [(f64, f64); 7]) {
    let tmp = std::env::temp_dir().join(format!("gd2nds-{name}-{}", std::process::id()));
    let project = tmp.join("project");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/projects/platformer"),
        &project,
    );
    let main = project.join("main.tscn");
    let mut scene = std::fs::read_to_string(&main).unwrap();
    for (from, to) in edits {
        assert!(scene.contains(from), "{from:?} is not in main.tscn");
        scene = scene.replace(from, to);
    }
    std::fs::write(&main, scene).unwrap();

    let out = tmp.join("build");
    if let Some(exe) = build_runner(project.to_str().unwrap(), &out) {
        let mut commands: Vec<String> = [
            (10, 170, RIGHT),
            (60, 62, A),
            (200, 260, LEFT),
            (215, 217, A),
            (280, 395, RIGHT),
        ]
        .map(|(from, to, keys)| format!("hold:{from}:{to}:{keys}"))
        .to_vec();
        for f in FRAMES {
            commands.push(format!("pos:{f}:Player"));
            commands.push(format!("camera:{f}"));
        }
        let stdout = run(&exe, &out.join("nitrofs/scenes/main.scn"), 400, &commands);
        for (i, f) in FRAMES.iter().enumerate() {
            near(&stdout, &format!("{f} Player "), PLAYER[i]);
            near(&stdout, &format!("{f} camera "), camera[i]);
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Within a tenth of a pixel: 20.12 fixed point rounds each frame's step.
fn near(out: &str, prefix: &str, want: (f64, f64)) {
    let got = vector(out, prefix);
    assert!(
        (got.0 - want.0).abs() < 0.1 && (got.1 - want.1).abs() < 0.1,
        "{prefix}: got {got:?}, Godot has {want:?}"
    );
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if entry.path().is_file() {
            std::fs::copy(entry.path(), to.join(name)).unwrap();
        } else if !name.to_string_lossy().starts_with('.') {
            copy_dir(&entry.path(), &to.join(name));
        }
    }
}

#[test]
fn smoothing_and_limits() {
    check(
        "camera-smooth",
        &[],
        [
            (128.0, 160.0),
            (128.0, 160.0),
            (148.0027, 148.6064),
            (238.0001, 160.0),
            (246.4631, 160.0),
            (253.0703, 160.0),
            (354.5285, 160.0),
        ],
    );
}

#[test]
fn drag_margins_and_offset() {
    let drag = "drag_horizontal_enabled = true\ndrag_vertical_enabled = true\n\
                drag_left_margin = 0.4\ndrag_right_margin = 0.1\noffset = Vector2(20, -12)\n";
    check(
        "camera-drag",
        &[(SMOOTHING, drag)],
        [
            (148.0, 148.0),
            (148.0, 148.0),
            (168.7, 148.0),
            (258.7, 148.0),
            (287.2, 148.0),
            (273.7, 148.0),
            (369.7, 148.0),
        ],
    );
}

#[test]
fn smoothed_limits() {
    let smoothed = "position_smoothing_enabled = true\nlimit_smoothed = true\n\
                    drag_horizontal_offset = 0.5\n";
    check(
        "camera-soft",
        &[
            (SMOOTHING, smoothed),
            ("limit_right = 1024", "limit_right = 300"),
        ],
        [
            (124.6426, 161.5261),
            (128.2689, 160.0582),
            (161.0146, 145.9279),
            (171.9803, 159.9477),
            (172.0, 157.6375),
            (172.0, 159.9962),
            (172.0, 159.9999),
        ],
    );
}

#[test]
fn a_level_smaller_than_the_screen_is_centred() {
    check(
        "camera-small",
        &[
            ("limit_right = 1024", "limit_right = 200"),
            ("limit_bottom = 256", "limit_bottom = 100"),
        ],
        [(100.0, 50.0); 7],
    );
}

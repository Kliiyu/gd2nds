//! Host tests for the parts of the DS runtime that build without libnds.
//! Each test compiles a C test program from runtime/tests with the host's
//! C compiler and runs it. They are skipped if there is no `cc`.

use std::path::PathBuf;
use std::process::Command;

fn runtime() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runtime")
}

/// The program's output, or None if there is no C compiler.
fn run_c_test(name: &str, sources: &[&str]) -> Option<String> {
    if Command::new("cc").arg("--version").output().is_err() {
        eprintln!("no C compiler; skipping");
        return None;
    }
    let exe = std::env::temp_dir().join(format!("gd2nds-{name}-{}", std::process::id()));
    let mut cc = Command::new("cc");
    cc.args([
        "-std=c99",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-D_DEFAULT_SOURCE",
    ])
    .arg("-I")
    .arg(runtime().join("include"));
    for s in sources {
        cc.arg(runtime().join(s));
    }
    let built = cc.arg("-lm").arg("-o").arg(&exe).output().unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_file(&exe);
    let stdout = String::from_utf8_lossy(&ran.stdout).into_owned();
    assert!(ran.status.success(), "{stdout}");
    Some(stdout)
}

#[test]
fn fixed_point_math() {
    run_c_test("math", &["src/math.c", "tests/math_test.c"]);
}

#[test]
fn script_instances_and_print() {
    let Some(out) = run_c_test(
        "script",
        &[
            "src/math.c",
            "src/tree.c",
            "src/script.c",
            "tests/script_test.c",
        ],
    ) else {
        return;
    };
    assert!(
        out.contains("error: node not found: \"A/Nope\" (from \"Main\")\n"),
        "{out}"
    );
    assert!(
        out.contains("floats 2.0 0.0999 -93.25 0.0002 0.9998\n"),
        "{out}"
    );
    assert!(
        out.contains("(64.0, -96.5) -42 true A:<Sprite2D#1>\n"),
        "{out}"
    );
}

#[test]
fn input_actions() {
    run_c_test(
        "input",
        &["src/math.c", "src/input.c", "tests/input_test.c"],
    );
}

#[test]
fn tile_streaming_and_draw_order() {
    run_c_test(
        "tilemap",
        &["src/tilemap.c", "src/order.c", "tests/tilemap_test.c"],
    );
}

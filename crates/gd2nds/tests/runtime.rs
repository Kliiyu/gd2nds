//! Host tests for the parts of the DS runtime that build without libnds.
//! Each test compiles a C test program from runtime/tests with the host's
//! C compiler and runs it. They are skipped if there is no `cc`.

use std::path::PathBuf;
use std::process::Command;

fn runtime() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runtime")
}

fn run_c_test(name: &str, sources: &[&str]) {
    if Command::new("cc").arg("--version").output().is_err() {
        eprintln!("no C compiler; skipping");
        return;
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
    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stdout)
    );
}

#[test]
fn fixed_point_math() {
    run_c_test("math", &["src/math.c", "tests/math_test.c"]);
}

//! Helpers for the end-to-end tests: build a test project with gd2nds,
//! compile its generated scripts with the runtime on the host
//! (runtime/tests/scene_host.c stands in for the DS's scene loader) and run
//! it for some frames.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Build tests/projects/<project> and the host runner; None if there is
/// no C compiler.
pub fn build_runner(project: &str, out: &Path) -> Option<PathBuf> {
    if Command::new("cc").arg("--version").output().is_err() {
        eprintln!("no C compiler; skipping");
        return None;
    }
    let _ = std::fs::remove_dir_all(out);
    let built = Command::new(env!("CARGO_BIN_EXE_gd2nds"))
        .arg("build")
        .arg(repo_root().join("tests/projects").join(project))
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
    for f in ["math.c", "tree.c", "script.c", "input.c", "camera.c"] {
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

pub fn run(exe: &Path, scene: &Path, frames: u32, commands: &[String]) -> String {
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

pub fn vector(out: &str, prefix: &str) -> (f64, f64) {
    let line = out
        .lines()
        .find(|l| l.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix:?} in:\n{out}"));
    let inner = line[prefix.len()..].trim().trim_matches(['(', ')']);
    let (x, y) = inner.split_once(", ").unwrap();
    (x.parse().unwrap(), y.parse().unwrap())
}

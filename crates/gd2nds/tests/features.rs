//! End to end: build tests/projects/features, run it on the host and check
//! the scripts do what they do in Godot. Skipped if there is no `cc`.

mod common;

use common::{build_runner, run, vector};

const A: u32 = 1 << 0;

#[test]
fn the_feature_tour_runs_like_in_godot() {
    let out = std::env::temp_dir().join(format!("gd2nds-features-{}", std::process::id()));
    let Some(exe) = build_runner("features", &out) else {
        return;
    };
    let scene = out.join("nitrofs/scenes/main.scn");
    let commands: Vec<String> = vec![
        "pos:0:Orbiter".into(),
        "pos:59:Bouncer".into(),
        // A pauses the bouncer for a second, then A again resumes it.
        format!("hold:60:61:{A}"),
        "pos:61:Bouncer".into(),
        "pos:119:Bouncer".into(),
        format!("hold:120:121:{A}"),
        "pos:179:Bouncer".into(),
        "pos:299:Orbiter".into(),
        "pos:599:Bouncer".into(),
    ];
    let stdout = run(&exe, &scene, 600, &commands);
    let _ = std::fs::remove_dir_all(&out);

    // report.gd's _ready: loops, while, match and `is` on a script class.
    assert!(
        stdout.starts_with(
            "fib(20) = 6765\n\
             odd numbers below 100 add up to 2500\n\
             collatz(27) takes 111 steps\n\
             7 is odd\n\
             12 is even\n\
             bouncer is a Mover: true\n"
        ),
        "{stdout}"
    );
    // The expected positions come from running the same steps on floats,
    // as Godot does; fixed point stays within a tenth of a pixel.
    let near = |prefix: &str, want: (f64, f64)| {
        let got = vector(&stdout, prefix);
        assert!(
            (got.0 - want.0).abs() < 0.1 && (got.1 - want.1).abs() < 0.1,
            "{prefix}: got {got:?}, want {want:?}\n{stdout}"
        );
    };
    // The orbiter starts at %Centre + (radius, 0) from _ready, then the
    // inherited _process moves it a 30th of a radian a frame.
    near("0 Orbiter ", (159.98, 97.07));
    near("299 Orbiter ", (101.15, 78.59));
    // The bouncer moves 90 px a second, stands still while paused, and
    // bounces off the bottom margin and later the right one.
    near("59 Bouncer ", (130.0, 120.0));
    near("61 Bouncer ", (130.0, 120.0));
    near("119 Bouncer ", (130.0, 120.0));
    near("179 Bouncer ", (220.0, 156.0));
    near("599 Bouncer ", (121.0, 144.0));
    // A line a second, with the distance added up in the base class.
    assert!(
        stdout.contains("second 1: orbiter went 64 px\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("second 10: orbiter went 640 px\n"),
        "{stdout}"
    );
}

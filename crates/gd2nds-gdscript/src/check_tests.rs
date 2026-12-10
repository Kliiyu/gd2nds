//! Tests for the type checker.

use super::*;

/// A script attached to one node, with children `(path, type, script)`.
fn attached(node_type: &str, children: &[(&str, &str, Option<&str>)]) -> Vec<Attachment> {
    let children: Vec<(String, NodeInfo)> = children
        .iter()
        .map(|(p, t, s)| {
            (
                p.to_string(),
                NodeInfo {
                    type_name: t.to_string(),
                    script: s.map(str::to_string),
                },
            )
        })
        .collect();
    vec![Attachment {
        scene: "res://main.tscn".into(),
        node: "Player".into(),
        node_type: node_type.into(),
        lookup: Box::new(move |path| {
            children
                .iter()
                .find(|(p, _)| p == path)
                .map(|(_, i)| i.clone())
        }),
    }]
}

fn script(res: &str, source: &str) -> ScriptInput {
    ScriptInput {
        res: res.into(),
        source: source.into(),
        attachments: Vec::new(),
    }
}

fn ok(source: &str) -> Program {
    check(vec![script("res://a.gd", source)]).unwrap_or_else(|errors| {
        panic!(
            "{}",
            errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        )
    })
}

fn fails(source: &str) -> ScriptError {
    match check(vec![script("res://a.gd", source)]) {
        Ok(_) => panic!("expected an error"),
        Err(mut errors) => errors.remove(0),
    }
}

fn method<'a>(p: &'a Program, name: &str) -> &'a Method {
    p.classes[0]
        .methods
        .iter()
        .find(|m| m.name == name)
        .unwrap()
}

#[test]
fn checks_the_test_project() {
    let player = ScriptInput {
        res: "res://player.gd".into(),
        source: include_str!("../../../tests/projects/player/player.gd").into(),
        attachments: attached("Sprite2D", &[("Shadow", "Sprite2D", None)]),
    };
    let enemy = ScriptInput {
        res: "res://enemy.gd".into(),
        source: include_str!("../../../tests/projects/player/enemy.gd").into(),
        attachments: attached("AnimatedSprite2D", &[]),
    };
    let program = check(vec![player, enemy]).unwrap_or_else(|e| panic!("{e:?}"));
    let player = &program.classes[0];
    assert_eq!(player.c_name, "player");
    assert_eq!(player.native_base, "Sprite2D");
    let names: Vec<_> = player.members.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["speed", "run_speed", "shadow", "steps"]);
    assert!(player.members[0].export);
    assert!(player.members[2].onready);
    assert_eq!(
        player.members[2].ty,
        Type::Object(ObjType::Native("Sprite2D".into()))
    );
    let process = player
        .methods
        .iter()
        .find(|m| m.name == "_process")
        .unwrap();
    assert!(process.engine_callback);
    // `direction` is inferred from Input.get_vector().
    assert_eq!(process.locals[1].name, "direction");
    assert_eq!(process.locals[1].ty, Type::Vector2);
    let consts: Vec<_> = player.consts.iter().map(|c| &c.value).collect();
    assert_eq!(
        consts,
        [
            &ConstValue::Vector2(8.0, 8.0),
            &ConstValue::Vector2(256.0, 192.0)
        ]
    );
}

#[test]
fn infers_and_converts_numbers() {
    let p = ok("extends Node2D\n\
         func f() -> float:\n\
         \tvar a := 3\n\
         \tvar b: float = a\n\
         \tvar c := a * 2.5\n\
         \treturn c + 1\n");
    let f = method(&p, "f");
    let types: Vec<_> = f.locals.iter().map(|l| l.ty.clone()).collect();
    assert_eq!(types, [Type::Int, Type::Float, Type::Float]);
    // `var b: float = a` converts the int.
    let TStmtKind::Local { value: Some(v), .. } = &f.body[1].kind else {
        panic!()
    };
    assert!(matches!(v.kind, TExprKind::Convert(_)));
}

#[test]
fn folds_constants() {
    let p = ok("extends Node2D\n\
         const A := 2 + 3 * 4\n\
         const B := Vector2(1, 2) * 2\n\
         const C := A > 10 and true\n\
         const D := -Vector2.ONE\n\
         const E := PI / 2\n");
    let v: Vec<_> = p.classes[0]
        .consts
        .iter()
        .map(|c| c.value.clone())
        .collect();
    assert_eq!(v[0], ConstValue::Int(14));
    assert_eq!(v[1], ConstValue::Vector2(2.0, 4.0));
    assert_eq!(v[2], ConstValue::Bool(true));
    assert_eq!(v[3], ConstValue::Vector2(-1.0, -1.0));
    assert_eq!(v[4], ConstValue::Float(std::f64::consts::FRAC_PI_2));
}

#[test]
fn enums() {
    let p = ok("extends Node2D\n\
         enum State { IDLE, RUN = 5, JUMP }\n\
         enum { A, B }\n\
         var state: State = State.RUN\n\
         func f() -> int:\n\
         \tmatch state:\n\t\tState.IDLE:\n\t\t\treturn B\n\t\tState.JUMP, State.RUN:\n\t\t\treturn 6\n\t\t_:\n\t\t\treturn 0\n");
    let m = &p.classes[0].members[0];
    assert!(matches!(m.ty, Type::Enum(_)));
    assert_eq!(
        m.value.as_ref().unwrap().kind,
        TExprKind::Const(ConstValue::Int(5))
    );
    assert_eq!(p.classes[0].consts[1].value, ConstValue::Int(1));
}

#[test]
fn properties_and_fields() {
    let p = ok("extends Sprite2D\n\
         func _process(delta: float) -> void:\n\
         \tposition.y += 10 * delta\n\
         \tvisible = position.x > 3\n");
    let body = &method(&p, "_process").body;
    let TStmtKind::Assign {
        place: Place::Field { base, name, .. },
        op: Some((BinOp::Add, Type::Float)),
        ..
    } = &body[0].kind
    else {
        panic!("{:?}", body[0].kind)
    };
    assert_eq!(name, "y");
    assert!(matches!(**base, Place::NativeProp { ref name, .. } if name == "position"));
}

#[test]
fn input_and_utilities() {
    let p = ok("extends Node2D\n\
         func f() -> float:\n\
         \tvar v := Input.get_vector(\"ui_left\", \"ui_right\", \"ui_up\", \"ui_down\")\n\
         \tvar a := abs(-3)\n\
         \tvar b := clamp(v.x, 0, 1)\n\
         \tvar c := abs(v)\n\
         \treturn sin(b) + a\n");
    let f = method(&p, "f");
    let types: Vec<_> = f.locals.iter().map(|l| l.ty.clone()).collect();
    assert_eq!(
        types,
        [Type::Vector2, Type::Int, Type::Float, Type::Vector2]
    );
    let TStmtKind::Local { value: Some(v), .. } = &f.body[0].kind else {
        panic!()
    };
    // The optional deadzone argument is filled in.
    let TExprKind::Singleton { args, .. } = &v.kind else {
        panic!()
    };
    assert_eq!(args.len(), 5);
    let TStmtKind::Local { value: Some(b), .. } = &f.body[2].kind else {
        panic!()
    };
    assert!(matches!(&b.kind, TExprKind::Utility { name, .. } if name == "clampf"));
}

#[test]
fn get_node_is_typed_from_the_scene() {
    let program = check(vec![
        ScriptInput {
            res: "res://player.gd".into(),
            source:
                "extends Node2D\n@onready var hand := $Arm/Hand\n@onready var enemy := %Enemy\n"
                    .into(),
            attachments: attached(
                "Node2D",
                &[
                    ("Arm/Hand", "Sprite2D", None),
                    ("%Enemy", "AnimatedSprite2D", Some("res://enemy.gd")),
                ],
            ),
        },
        script(
            "res://enemy.gd",
            "extends AnimatedSprite2D\nvar hp: int = 3\n",
        ),
    ])
    .unwrap();
    let player = program
        .classes
        .iter()
        .find(|c| c.c_name == "player")
        .unwrap();
    let enemy = program
        .classes
        .iter()
        .position(|c| c.c_name == "enemy")
        .unwrap();
    assert_eq!(
        player.members[0].ty,
        Type::Object(ObjType::Native("Sprite2D".into()))
    );
    assert_eq!(player.members[1].ty, Type::Object(ObjType::Script(enemy)));

    let err = check(vec![ScriptInput {
        res: "res://player.gd".into(),
        source: "extends Node2D\nfunc _ready() -> void:\n\tvar x := $Missing\n".into(),
        attachments: attached("Node2D", &[]),
    }])
    .unwrap_err();
    assert!(
        err[0].diagnostic.message.contains("no node at 'Missing'"),
        "{}",
        err[0]
    );
    assert_eq!(err[0].diagnostic.pos, Pos::new(3, 11));
}

#[test]
fn classes_and_inheritance() {
    let program = check(vec![
        script(
            "res://mover.gd",
            "class_name Mover extends Node2D\nvar speed: float = 1.0\nfunc step() -> float:\n\treturn speed\n",
        ),
        script(
            "res://fast.gd",
            "extends Mover\nfunc step() -> float:\n\treturn speed * 2\nfunc other(m: Mover) -> float:\n\treturn m.step() + m.speed\n",
        ),
    ])
    .unwrap();
    // Bases come first.
    assert_eq!(program.classes[0].class_name.as_deref(), Some("Mover"));
    assert_eq!(program.classes[1].base, Base::Script(0));
    assert_eq!(program.classes[1].native_base, "Node2D");

    let err = check(vec![
        script(
            "res://a.gd",
            "extends Node2D\nfunc f() -> int:\n\treturn 1\n",
        ),
        script(
            "res://b.gd",
            "extends \"res://a.gd\"\nfunc f() -> float:\n\treturn 1.0\n",
        ),
    ])
    .unwrap_err();
    assert!(
        err[0].diagnostic.message.contains("different signature"),
        "{}",
        err[0]
    );
}

#[test]
fn names_clash_with_base_script_methods() {
    let base = "class_name Base extends Node2D\nvar hp := 1\nfunc heal() -> void:\n\tpass\n";
    for child in [
        "extends Base\nvar heal := 2\n",
        "extends Base\nconst heal = 2\n",
        "extends Base\nsignal heal\n",
        "extends Base\nenum { heal }\n",
        "extends Base\nfunc hp() -> void:\n\tpass\n",
    ] {
        let err = check(vec![
            script("res://base.gd", base),
            script("res://c.gd", child),
        ])
        .unwrap_err();
        assert!(
            err[0]
                .diagnostic
                .message
                .contains("already declared in res://base.gd"),
            "{child}: {}",
            err[0]
        );
    }
    // Overriding a method is still fine.
    check(vec![
        script("res://base.gd", base),
        script("res://c.gd", "extends Base\nfunc heal() -> void:\n\tpass\n"),
    ])
    .unwrap();
}

#[test]
fn engine_callbacks_must_match() {
    let e = fails("extends Node2D\nfunc _process(delta: int) -> void:\n\tpass\n");
    assert!(
        e.diagnostic
            .message
            .contains("func _process(delta: float) -> void"),
        "{e}"
    );
    let e = fails("extends Node2D\nfunc _input(event: InputEvent) -> void:\n\tpass\n");
    assert!(
        e.diagnostic.message.contains("'_input' is not supported"),
        "{e}"
    );
}

#[test]
fn errors_have_positions_and_explanations() {
    let cases: &[(&str, &str, (u32, u32))] = &[
        ("extends Node2D\nvar x = 1\n", "needs a type", (2, 1)),
        (
            "extends Node2D\nfunc f(a):\n\tpass\n",
            "needs a type",
            (2, 8),
        ),
        (
            "extends Node2D\nfunc f():\n\treturn 1\n",
            "needs a return type",
            (2, 1),
        ),
        (
            "extends Node2D\nfunc f() -> int:\n\tpass\n",
            "not every path",
            (2, 1),
        ),
        (
            "extends Node2D\nfunc f() -> void:\n\tvar x: int = Vector2()\n",
            "expects a int",
            (3, 15),
        ),
        (
            "extends Node2D\nfunc f() -> void:\n\tvar x := y\n",
            "'y' is not declared",
            (3, 11),
        ),
        (
            "extends Node2D\nfunc f() -> void:\n\tvar s: String = \"a\"\n",
            "String variable",
            (3, 2),
        ),
        (
            "extends Node2D\nfunc f() -> void:\n\tvar a := [1]\n",
            "an Array is not supported",
            (3, 11),
        ),
        (
            "extends Node2D\nfunc f() -> void:\n\tvar x := 3000000000\n",
            "32 bits",
            (3, 11),
        ),
        (
            "extends Node2D\nfunc f() -> void:\n\trotation = 1.0\n",
            "Node2D.rotation",
            (3, 2),
        ),
        (
            "extends Node2D\nfunc f() -> void:\n\tbreak\n",
            "inside a loop",
            (3, 2),
        ),
        ("extends Node2D\nvar a := position\n", "@onready", (2, 10)),
        ("extends Node2D\nvar a := $X\n", "@onready", (2, 10)),
        ("extends Resource\n", "not a Node", (1, 9)),
        (
            "extends Node2D\nfunc f() -> void:\n\tInput.is_action_pressed(nope)\n",
            "not declared",
            (3, 26),
        ),
        (
            "extends Node2D\nfunc f() -> void:\n\t1 + 2\n",
            "does nothing",
            (3, 2),
        ),
        ("extends Node2D\n@tool\n", "@tool", (2, 1)),
    ];
    for (src, needle, (line, col)) in cases {
        let e = fails(src);
        assert!(e.diagnostic.message.contains(needle), "{src:?}: {e}");
        assert_eq!(e.diagnostic.pos, Pos::new(*line, *col), "{src:?}: {e}");
    }
}

#[test]
fn attachments_must_match_the_base_class() {
    let err = check(vec![ScriptInput {
        res: "res://p.gd".into(),
        source: "extends Sprite2D\n".into(),
        attachments: attached("Node2D", &[]),
    }])
    .unwrap_err();
    assert!(
        err[0].diagnostic.message.contains("which is a Node2D"),
        "{}",
        err[0]
    );
}

#[test]
fn loops() {
    let p = ok("extends Node2D\n\
         func f() -> int:\n\
         \tvar total := 0\n\
         \tfor i in range(1, 10, 2):\n\t\ttotal += i\n\
         \tfor j in 3:\n\t\tif j == 1:\n\t\t\tcontinue\n\t\ttotal -= j\n\
         \twhile total > 100:\n\t\ttotal /= 2\n\
         \treturn total\n");
    let f = method(&p, "f");
    assert!(matches!(f.body[1].kind, TStmtKind::ForRange { .. }));
    assert!(matches!(f.body[2].kind, TStmtKind::ForRange { .. }));
}

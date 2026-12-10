# Decisions

Choices that shape how gd2nds compiles a project. Each one is easy to
revisit later; this file records what the compiler does today and why.

## Milestone 3

### Untyped GDScript is a compile error

Every variable, parameter and member needs a static type, either written
out (`var speed: float = 90.0`) or inferred with `:=` (`var speed := 90.0`).
Untyped code is reported with its file and line and a hint to add a type.

A function with no `-> Type` is treated as `-> void` when it never returns a
value, since `func _ready():` is so common. A function that returns a value
needs a return type.

*Why:* the tagged `Variant` fallback in the architecture plan is a large piece
of runtime work (dynamic dispatch through a name table) that the MVP test
project does not need. Typed code also compiles to much faster C. The
`Variant` path can come after the MVP without changing any typed code.

### `int` is `int32_t`

GDScript's `int` compiles to a 32-bit `int32_t`, not Godot's 64-bit integer.
Arithmetic that overflows 32 bits wraps around (two's complement), where
Godot would keep counting. Integer literals that do not fit in 32 bits are a
compile error.

*Why:* the ARM9 has 32-bit registers, and 64-bit maths costs two or more
instructions per operation. Game code rarely needs values above two billion.
An `int64_t` build option can be added later if a project needs it.

`float` stays 20.12 fixed point (`fx32`), as decided in milestone 1: about
three decimal places of precision and a range of roughly ±524,287.

### gd2nds settings live in a `[gd2nds]` section of `project.godot`

Settings such as input overrides go in the project file Godot already has,
for example:

```ini
[gd2nds]

input/jump="A"
input/run="R"
```

*Why:* Godot keeps unknown sections when it saves `project.godot`, and these
keys show up under Project Settings (with "Advanced Settings" on), so there is
one file to edit and nothing extra to keep next to the project. A separate
`gd2nds.toml` can still be added later if settings outgrow this.

### Input actions become DS button masks

`Input.is_action_pressed("jump")` and friends compile to a test on a mask
of DS buttons, written to the generated `gd2nds_input.h`. An action's
buttons come from, in order:

1. `input/<action>="A, B"` in the `[gd2nds]` section (button names: A, B, X,
   Y, L, R, START, SELECT, UP, DOWN, LEFT, RIGHT; join several with `,` or
   `+`). This replaces everything else for that action.
2. The action's events in Project Settings > Input Map:
   - keyboard: arrows and WASD are the D-pad, Space/J/X are A, K/Z are B,
     I is X, U is Y, Q and Shift are L, E and Ctrl are R, Enter is START,
     Escape and Backspace are SELECT;
   - gamepad buttons by position, so Godot's bottom button (Xbox A) is the
     DS's B and its right button is the DS's A; shoulders are L and R;
   - the left stick is the D-pad, and the triggers are L and R.
3. Godot's built-in `ui_*` actions keep working without setup: the D-pad
   for directions, A for `ui_accept`, B for `ui_cancel`, Y for `ui_select`,
   L and R for page up and down, START for `ui_menu`.

A script that names an action the project does not define is a compile
error. An action with no DS button is a warning, since it can never fire.

*Why:* most projects already have an input map built for keyboard and
gamepad, and following the gamepad by button position matches what players
expect from Nintendo hardware. The `[gd2nds]` overrides cover the rest
without touching the Godot input map.

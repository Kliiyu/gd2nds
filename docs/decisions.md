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

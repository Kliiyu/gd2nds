//! input_map.rs
//! Turns Godot input actions into DS buttons.
//!
//! Scripts name actions, such as `Input.is_action_pressed("jump")`. On the
//! DS each action becomes a bit mask of buttons, written to
//! `gd2nds_input.h` as `GD_ACTION_<name>`. An action's buttons come from,
//! in order of preference:
//!
//! 1. `input/<action>="A, B"` in the `[gd2nds]` section of project.godot;
//! 2. the action's events in the `[input]` section, where keyboard keys,
//!    gamepad buttons and gamepad sticks map to the DS buttons below;
//! 3. for Godot's built-in `ui_*` actions, the defaults in [`UI_DEFAULTS`].

use std::collections::BTreeMap;

use crate::project::ProjectConfig;
use crate::variant::Value;

/// DS buttons, with libnds's KEY_* bits.
pub const BUTTONS: &[(&str, u32)] = &[
    ("A", 1 << 0),
    ("B", 1 << 1),
    ("SELECT", 1 << 2),
    ("START", 1 << 3),
    ("RIGHT", 1 << 4),
    ("LEFT", 1 << 5),
    ("UP", 1 << 6),
    ("DOWN", 1 << 7),
    ("R", 1 << 8),
    ("L", 1 << 9),
    ("X", 1 << 10),
    ("Y", 1 << 11),
];

fn button(name: &str) -> u32 {
    BUTTONS.iter().find(|(n, _)| *n == name).unwrap().1
}

/// Godot's built-in UI actions, for projects that leave them as they are.
/// Confirm is A and cancel is B, as on Nintendo consoles.
pub const UI_DEFAULTS: &[(&str, &str)] = &[
    ("ui_accept", "A"),
    ("ui_select", "Y"),
    ("ui_cancel", "B"),
    ("ui_left", "LEFT"),
    ("ui_right", "RIGHT"),
    ("ui_up", "UP"),
    ("ui_down", "DOWN"),
    ("ui_page_up", "L"),
    ("ui_page_down", "R"),
    ("ui_focus_next", "R"),
    ("ui_focus_prev", "L"),
    ("ui_menu", "START"),
];

/// Keyboard keys, by Godot keycode, as a DS emulator lays them out.
fn key_button(code: i64) -> Option<&'static str> {
    const SPECIAL: i64 = 1 << 22;
    Some(match code {
        c if c == SPECIAL + 15 => "LEFT",                     // KEY_LEFT
        c if c == SPECIAL + 16 => "UP",                       // KEY_UP
        c if c == SPECIAL + 17 => "RIGHT",                    // KEY_RIGHT
        c if c == SPECIAL + 18 => "DOWN",                     // KEY_DOWN
        c if c == SPECIAL + 5 || c == SPECIAL + 6 => "START", // KEY_ENTER, KEY_KP_ENTER
        c if c == SPECIAL + 1 => "SELECT",                    // KEY_ESCAPE
        c if c == SPECIAL + 4 => "SELECT",                    // KEY_BACKSPACE
        c if c == SPECIAL + 21 => "L",                        // KEY_SHIFT
        c if c == SPECIAL + 22 => "R",                        // KEY_CTRL
        32 => "A",                                            // KEY_SPACE
        0x41 => "LEFT",                                       // A
        0x44 => "RIGHT",                                      // D
        0x57 => "UP",                                         // W
        0x53 => "DOWN",                                       // S
        0x4A | 0x58 => "A",                                   // J, X
        0x4B | 0x5A => "B",                                   // K, Z
        0x49 => "X",                                          // I
        0x55 => "Y",                                          // U
        0x51 => "L",                                          // Q
        0x45 => "R",                                          // E
        _ => return None,
    })
}

/// Gamepad buttons, by where they sit: Godot numbers them as on an Xbox
/// pad, whose bottom button is the DS's B and right button the DS's A.
fn joypad_button(index: i64) -> Option<&'static str> {
    Some(match index {
        0 => "B",
        1 => "A",
        2 => "Y",
        3 => "X",
        4 => "SELECT",
        6 => "START",
        9 => "L",
        10 => "R",
        11 => "UP",
        12 => "DOWN",
        13 => "LEFT",
        14 => "RIGHT",
        _ => return None,
    })
}

/// Gamepad sticks and triggers: the left stick is the D-pad.
fn joypad_motion(axis: i64, value: f64) -> Option<&'static str> {
    Some(match (axis, value < 0.0) {
        (0, true) => "LEFT",
        (0, false) => "RIGHT",
        (1, true) => "UP",
        (1, false) => "DOWN",
        (4, _) => "L",
        (5, _) => "R",
        _ => return None,
    })
}

fn int(props: &Value, key: &str) -> i64 {
    match props.get(key) {
        Some(Value::Int(i)) => *i,
        _ => 0,
    }
}

/// The DS buttons for one of an action's events, if it has one.
fn event_button(event: &Value) -> Option<&'static str> {
    let args = event.call_args("Object")?;
    let class = args.first()?.as_str()?;
    let props = args.get(1)?;
    match class {
        "InputEventKey" => {
            let physical = int(props, "physical_keycode");
            key_button(if physical != 0 {
                physical
            } else {
                int(props, "keycode")
            })
        }
        "InputEventJoypadButton" => joypad_button(int(props, "button_index")),
        "InputEventJoypadMotion" => joypad_motion(
            int(props, "axis"),
            props
                .get("axis_value")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
        ),
        _ => None,
    }
}

/// Parse "A, B" or "L+R" into a mask.
fn parse_buttons(text: &str) -> Result<u32, String> {
    let mut mask = 0;
    for part in text.split([',', '+', ' ']).filter(|p| !p.is_empty()) {
        let upper = part.to_ascii_uppercase();
        match BUTTONS.iter().find(|(n, _)| *n == upper) {
            Some((_, bit)) => mask |= bit,
            None => {
                let names: Vec<&str> = BUTTONS.iter().map(|(n, _)| *n).collect();
                return Err(format!(
                    "\"{part}\" is not a DS button; use {}",
                    names.join(", ")
                ));
            }
        }
    }
    Ok(mask)
}

/// Every action the project knows, with its DS buttons.
#[derive(Debug, Default)]
pub struct InputMap {
    pub actions: BTreeMap<String, u32>,
}

impl InputMap {
    pub fn from_project(config: &ProjectConfig) -> Result<Self, String> {
        let mut actions = BTreeMap::new();
        for (name, buttons) in UI_DEFAULTS {
            actions.insert(name.to_string(), button(buttons));
        }
        for (name, value) in config.section("input") {
            let mut mask = 0;
            if let Some(Value::Array(events)) = value.get("events") {
                for e in events {
                    if let Some(b) = event_button(e) {
                        mask |= button(b);
                    }
                }
            }
            actions.insert(name.clone(), mask);
        }
        for (key, value) in config.section("gd2nds") {
            let Some(name) = key.strip_prefix("input/") else {
                continue;
            };
            let text = value
                .as_str()
                .ok_or_else(|| format!("project.godot: [gd2nds] {key} must be a string"))?;
            let mask =
                parse_buttons(text).map_err(|e| format!("project.godot: [gd2nds] {key}: {e}"))?;
            actions.insert(name.to_string(), mask);
        }
        Ok(InputMap { actions })
    }

    /// `gd2nds_input.h` for the actions scripts use. Unknown actions are
    /// errors; actions with no DS button are warnings, as they can never
    /// be pressed.
    pub fn header(
        &self,
        used: &[String],
        c_ident: impl Fn(&str) -> String,
    ) -> Result<(String, Vec<String>), String> {
        let mut out = String::from(
            "/* Generated by gd2nds. Do not edit. */\n\
             /* Input actions the scripts use, as masks of DS buttons. */\n\
             #ifndef GD2NDS_INPUT_H\n\
             #define GD2NDS_INPUT_H\n\n",
        );
        let mut warnings = Vec::new();
        for name in used {
            let Some(&mask) = self.actions.get(name) else {
                return Err(format!(
                    "the scripts use the input action \"{name}\", which the project does not \
                     define; add it under Project Settings > Input Map"
                ));
            };
            if mask == 0 {
                warnings.push(format!(
                    "input action \"{name}\" has no DS button; set one with \
                     input/{name}=\"A\" in the [gd2nds] section of project.godot"
                ));
            }
            let names: Vec<&str> = BUTTONS
                .iter()
                .filter(|(_, bit)| mask & bit != 0)
                .map(|(n, _)| *n)
                .collect();
            out.push_str(&format!(
                "#define GD_ACTION_{} 0x{mask:04x}u /* {} */\n",
                c_ident(name),
                if names.is_empty() {
                    "none".to_string()
                } else {
                    names.join(" ")
                }
            ));
        }
        out.push_str("\n#endif\n");
        Ok((out, warnings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(extra: &str) -> InputMap {
        let text = format!("config_version=5\n{extra}");
        InputMap::from_project(&ProjectConfig::parse(&text).unwrap()).unwrap()
    }

    #[test]
    fn ui_actions_have_defaults() {
        let m = map("");
        assert_eq!(m.actions["ui_left"], button("LEFT"));
        assert_eq!(m.actions["ui_accept"], button("A"));
    }

    #[test]
    fn maps_project_events() {
        let m = map(r#"
[input]

jump={
"deadzone": 0.5,
"events": [Object(InputEventKey,"physical_keycode":32,"keycode":0), Object(InputEventJoypadButton,"button_index":0)]
}
left={
"deadzone": 0.5,
"events": [Object(InputEventJoypadMotion,"axis":0,"axis_value":-1.0)]
}
ui_left={
"deadzone": 0.5,
"events": [Object(InputEventKey,"physical_keycode":0,"keycode":65)]
}
nothing={
"deadzone": 0.5,
"events": [Object(InputEventMouseButton,"button_index":1)]
}
"#);
        assert_eq!(m.actions["jump"], button("A") | button("B"));
        assert_eq!(m.actions["left"], button("LEFT"));
        assert_eq!(m.actions["ui_left"], button("LEFT"));
        assert_eq!(m.actions["nothing"], 0);
    }

    #[test]
    fn gd2nds_section_overrides() {
        let m =
            map("[gd2nds]\n\ninput/run=\"R\"\ninput/ui_accept=\"a, start\"\ninput/both=\"L+R\"\n");
        assert_eq!(m.actions["run"], button("R"));
        assert_eq!(m.actions["ui_accept"], button("A") | button("START"));
        assert_eq!(m.actions["both"], button("L") | button("R"));

        let config =
            ProjectConfig::parse("config_version=5\n[gd2nds]\ninput/x=\"TOUCH\"\n").unwrap();
        let err = InputMap::from_project(&config).unwrap_err();
        assert!(err.contains("\"TOUCH\" is not a DS button"), "{err}");
    }

    #[test]
    fn writes_the_header() {
        let m = map("[input]\n\nnone={\n\"deadzone\": 0.5,\n\"events\": []\n}\n");
        let (h, warnings) = m
            .header(&["ui_left".into(), "none".into()], |s| s.to_string())
            .unwrap();
        assert!(
            h.contains("#define GD_ACTION_ui_left 0x0020u /* LEFT */\n"),
            "{h}"
        );
        assert!(
            h.contains("#define GD_ACTION_none 0x0000u /* none */\n"),
            "{h}"
        );
        assert_eq!(warnings.len(), 1);
        let err = m.header(&["fly".into()], |s| s.to_string()).unwrap_err();
        assert!(err.contains("\"fly\""));
    }
}

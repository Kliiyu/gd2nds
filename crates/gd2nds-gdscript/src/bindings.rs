//! bindings.rs
//! What the DS runtime (`libgdds`) implements, and the C function behind
//! each piece.
//!
//! The Godot API (`api`) says what exists and what types it has; this
//! table says which of those things gd2nds can compile today. The type
//! checker reports anything missing here as "not supported on the DS yet",
//! and the C emitter uses the function names. Growing gd2nds's coverage of
//! Godot mostly means adding rows here and the C functions they name.

/// A property of a Godot class. The getter takes the node; the setter
/// takes the node and the value.
pub struct PropBinding {
    pub class: &'static str,
    pub name: &'static str,
    pub get: &'static str,
    pub set: Option<&'static str>,
}

pub const PROPS: &[PropBinding] = &[
    PropBinding {
        class: "Node2D",
        name: "position",
        get: "gd_node2d_get_position",
        set: Some("gd_node2d_set_position"),
    },
    PropBinding {
        class: "Node2D",
        name: "global_position",
        get: "gd_node2d_get_global_position",
        set: None,
    },
    PropBinding {
        class: "CanvasItem",
        name: "visible",
        get: "gd_canvas_item_is_visible",
        set: Some("gd_canvas_item_set_visible"),
    },
    PropBinding {
        class: "CanvasItem",
        name: "z_index",
        get: "gd_canvas_item_get_z_index",
        set: Some("gd_canvas_item_set_z_index"),
    },
    PropBinding {
        class: "CanvasItem",
        name: "z_as_relative",
        get: "gd_canvas_item_is_z_relative",
        set: Some("gd_canvas_item_set_z_relative"),
    },
    PropBinding {
        class: "Camera2D",
        name: "enabled",
        get: "gd_camera2d_is_enabled",
        set: Some("gd_camera2d_set_enabled"),
    },
    PropBinding {
        class: "Camera2D",
        name: "offset",
        get: "gd_camera2d_get_offset",
        set: Some("gd_camera2d_set_offset"),
    },
    PropBinding {
        class: "Camera2D",
        name: "limit_enabled",
        get: "gd_camera2d_get_limit_enabled",
        set: Some("gd_camera2d_set_limit_enabled"),
    },
    PropBinding {
        class: "Camera2D",
        name: "limit_smoothed",
        get: "gd_camera2d_get_limit_smoothed",
        set: Some("gd_camera2d_set_limit_smoothed"),
    },
    PropBinding {
        class: "Camera2D",
        name: "position_smoothing_enabled",
        get: "gd_camera2d_get_position_smoothing_enabled",
        set: Some("gd_camera2d_set_position_smoothing_enabled"),
    },
    PropBinding {
        class: "Camera2D",
        name: "drag_horizontal_enabled",
        get: "gd_camera2d_get_drag_horizontal_enabled",
        set: Some("gd_camera2d_set_drag_horizontal_enabled"),
    },
    PropBinding {
        class: "Camera2D",
        name: "drag_vertical_enabled",
        get: "gd_camera2d_get_drag_vertical_enabled",
        set: Some("gd_camera2d_set_drag_vertical_enabled"),
    },
    PropBinding {
        class: "Camera2D",
        name: "limit_left",
        get: "gd_camera2d_get_limit_left",
        set: Some("gd_camera2d_set_limit_left"),
    },
    PropBinding {
        class: "Camera2D",
        name: "limit_top",
        get: "gd_camera2d_get_limit_top",
        set: Some("gd_camera2d_set_limit_top"),
    },
    PropBinding {
        class: "Camera2D",
        name: "limit_right",
        get: "gd_camera2d_get_limit_right",
        set: Some("gd_camera2d_set_limit_right"),
    },
    PropBinding {
        class: "Camera2D",
        name: "limit_bottom",
        get: "gd_camera2d_get_limit_bottom",
        set: Some("gd_camera2d_set_limit_bottom"),
    },
    PropBinding {
        class: "Camera2D",
        name: "position_smoothing_speed",
        get: "gd_camera2d_get_position_smoothing_speed",
        set: Some("gd_camera2d_set_position_smoothing_speed"),
    },
    PropBinding {
        class: "Camera2D",
        name: "drag_left_margin",
        get: "gd_camera2d_get_drag_left_margin",
        set: Some("gd_camera2d_set_drag_left_margin"),
    },
    PropBinding {
        class: "Camera2D",
        name: "drag_top_margin",
        get: "gd_camera2d_get_drag_top_margin",
        set: Some("gd_camera2d_set_drag_top_margin"),
    },
    PropBinding {
        class: "Camera2D",
        name: "drag_right_margin",
        get: "gd_camera2d_get_drag_right_margin",
        set: Some("gd_camera2d_set_drag_right_margin"),
    },
    PropBinding {
        class: "Camera2D",
        name: "drag_bottom_margin",
        get: "gd_camera2d_get_drag_bottom_margin",
        set: Some("gd_camera2d_set_drag_bottom_margin"),
    },
    PropBinding {
        class: "Camera2D",
        name: "drag_horizontal_offset",
        get: "gd_camera2d_get_drag_horizontal_offset",
        set: Some("gd_camera2d_set_drag_horizontal_offset"),
    },
    PropBinding {
        class: "Camera2D",
        name: "drag_vertical_offset",
        get: "gd_camera2d_get_drag_vertical_offset",
        set: Some("gd_camera2d_set_drag_vertical_offset"),
    },
];

/// A method of a Godot class. The C function takes the node first.
pub struct MethodBinding {
    pub class: &'static str,
    pub name: &'static str,
    pub c: &'static str,
}

pub const METHODS: &[MethodBinding] = &[
    MethodBinding {
        class: "CanvasItem",
        name: "show",
        c: "gd_canvas_item_show",
    },
    MethodBinding {
        class: "CanvasItem",
        name: "hide",
        c: "gd_canvas_item_hide",
    },
    MethodBinding {
        class: "CanvasItem",
        name: "is_visible_in_tree",
        c: "gd_canvas_item_is_visible_in_tree",
    },
    MethodBinding {
        class: "Node2D",
        name: "translate",
        c: "gd_node2d_translate",
    },
    MethodBinding {
        class: "Node",
        name: "get_parent",
        c: "gd_node_get_parent",
    },
    MethodBinding {
        class: "Camera2D",
        name: "make_current",
        c: "gd_camera2d_make_current",
    },
    MethodBinding {
        class: "Camera2D",
        name: "is_current",
        c: "gd_camera2d_is_current",
    },
    MethodBinding {
        class: "Camera2D",
        name: "reset_smoothing",
        c: "gd_camera2d_reset_smoothing",
    },
    MethodBinding {
        class: "Camera2D",
        name: "force_update_scroll",
        c: "gd_camera2d_force_update_scroll",
    },
    MethodBinding {
        class: "Camera2D",
        name: "get_screen_center_position",
        c: "gd_camera2d_get_screen_center_position",
    },
    MethodBinding {
        class: "Camera2D",
        name: "get_target_position",
        c: "gd_camera2d_get_target_position",
    },
];

/// Godot classes the runtime can test with `is`, and the C test for
/// each, which takes a node.
pub const IS_TYPES: &[(&str, &str)] = &[
    ("Node", "gd_node_is_node"),
    ("CanvasItem", "gd_node_is_canvas_item"),
    ("Node2D", "gd_node_is_node2d"),
    ("Sprite2D", "gd_node_is_sprite2d"),
    ("AnimatedSprite2D", "gd_node_is_animated_sprite2d"),
    ("TileMapLayer", "gd_node_is_tile_map_layer"),
    ("Camera2D", "gd_node_is_camera2d"),
];

pub fn is_type(class: &str) -> Option<&'static str> {
    IS_TYPES.iter().find(|(n, _)| *n == class).map(|(_, c)| *c)
}

/// Engine callbacks a script can override, and when the runtime calls them.
pub const CALLBACKS: &[&str] = &["_ready", "_process", "_physics_process"];

/// Methods of singletons such as `Input`. Their first arguments are input
/// action names, which must be constant strings; the emitter turns them
/// into DS button masks.
pub struct SingletonBinding {
    pub class: &'static str,
    pub name: &'static str,
    pub c: &'static str,
    /// How many leading arguments are action names.
    pub actions: usize,
}

pub const SINGLETONS: &[SingletonBinding] = &[
    SingletonBinding {
        class: "Input",
        name: "is_action_pressed",
        c: "gd_input_is_action_pressed",
        actions: 1,
    },
    SingletonBinding {
        class: "Input",
        name: "is_action_just_pressed",
        c: "gd_input_is_action_just_pressed",
        actions: 1,
    },
    SingletonBinding {
        class: "Input",
        name: "is_action_just_released",
        c: "gd_input_is_action_just_released",
        actions: 1,
    },
    SingletonBinding {
        class: "Input",
        name: "get_action_strength",
        c: "gd_input_get_action_strength",
        actions: 1,
    },
    SingletonBinding {
        class: "Input",
        name: "get_axis",
        c: "gd_input_get_axis",
        actions: 2,
    },
    SingletonBinding {
        class: "Input",
        name: "get_vector",
        c: "gd_input_get_vector",
        actions: 4,
    },
];

/// Methods of `Vector2`. The C function takes the vector first.
pub const VECTOR2_METHODS: &[(&str, &str)] = &[
    ("abs", "gd_v2_abs"),
    ("ceil", "gd_v2_ceil"),
    ("clamp", "gd_v2_clamp"),
    ("clampf", "gd_v2_clampf"),
    ("cross", "gd_v2_cross"),
    ("direction_to", "gd_v2_direction_to"),
    ("distance_squared_to", "gd_v2_distance_squared_to"),
    ("distance_to", "gd_v2_distance_to"),
    ("dot", "gd_v2_dot"),
    ("floor", "gd_v2_floor"),
    ("is_zero_approx", "gd_v2_is_zero_approx"),
    ("length", "gd_v2_length"),
    ("length_squared", "gd_v2_length_squared"),
    ("lerp", "gd_v2_lerp"),
    ("limit_length", "gd_v2_limit_length"),
    ("max", "gd_v2_max"),
    ("maxf", "gd_v2_maxf"),
    ("min", "gd_v2_min"),
    ("minf", "gd_v2_minf"),
    ("move_toward", "gd_v2_move_toward"),
    ("normalized", "gd_v2_normalized"),
    ("orthogonal", "gd_v2_orthogonal"),
    ("rotated", "gd_v2_rotated"),
    ("round", "gd_v2_round"),
    ("sign", "gd_v2_sign"),
];

/// Global functions, by their typed names.
pub const UTILITIES: &[(&str, &str)] = &[
    ("absf", "gd_absf"),
    ("absi", "gd_absi"),
    ("ceilf", "gd_ceilf"),
    ("ceili", "gd_ceili"),
    ("clampf", "gd_clampf"),
    ("clampi", "gd_clampi"),
    ("cos", "gd_cos"),
    ("deg_to_rad", "gd_deg_to_rad"),
    ("floorf", "gd_floorf"),
    ("floori", "gd_floori"),
    ("fmod", "gd_fmod"),
    ("fposmod", "gd_fposmod"),
    ("is_equal_approx", "gd_is_equal_approx"),
    ("is_zero_approx", "gd_is_zero_approx"),
    ("lerpf", "gd_lerpf"),
    ("maxf", "gd_maxf"),
    ("maxi", "gd_maxi"),
    ("minf", "gd_minf"),
    ("mini", "gd_mini"),
    ("move_toward", "gd_move_toward"),
    ("posmod", "gd_posmod"),
    ("rad_to_deg", "gd_rad_to_deg"),
    ("randf", "gd_randf"),
    ("randf_range", "gd_randf_range"),
    ("randi", "gd_randi"),
    ("randi_range", "gd_randi_range"),
    ("roundf", "gd_roundf"),
    ("roundi", "gd_roundi"),
    ("signf", "gd_signf"),
    ("signi", "gd_signi"),
    ("sin", "gd_sin"),
    ("sqrt", "gd_sqrt"),
    ("tan", "gd_tan"),
    ("wrapf", "gd_wrapf"),
    ("wrapi", "gd_wrapi"),
];

/// Generic global functions that take and return Variants in Godot.
/// gd2nds picks the typed form from the arguments:
/// (name, int form, float form, Vector2 method).
pub const GENERIC_UTILITIES: &[(&str, Option<&str>, &str, Option<&str>)] = &[
    ("abs", Some("absi"), "absf", Some("abs")),
    ("sign", Some("signi"), "signf", Some("sign")),
    ("clamp", Some("clampi"), "clampf", Some("clamp")),
    ("min", Some("mini"), "minf", Some("min")),
    ("max", Some("maxi"), "maxf", Some("max")),
    ("lerp", None, "lerpf", Some("lerp")),
    ("wrap", Some("wrapi"), "wrapf", None),
    ("floor", Some("floori"), "floorf", Some("floor")),
    ("ceil", Some("ceili"), "ceilf", Some("ceil")),
    ("round", Some("roundi"), "roundf", Some("round")),
];

pub fn prop(class: &str, name: &str) -> Option<&'static PropBinding> {
    PROPS.iter().find(|p| p.class == class && p.name == name)
}

pub fn method(class: &str, name: &str) -> Option<&'static MethodBinding> {
    METHODS.iter().find(|m| m.class == class && m.name == name)
}

pub fn singleton(class: &str, name: &str) -> Option<&'static SingletonBinding> {
    SINGLETONS
        .iter()
        .find(|s| s.class == class && s.name == name)
}

pub fn vector2_method(name: &str) -> Option<&'static str> {
    VECTOR2_METHODS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| *c)
}

pub fn utility(name: &str) -> Option<&'static str> {
    UTILITIES.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

pub fn generic_utility(
    name: &str,
) -> Option<&'static (
    &'static str,
    Option<&'static str>,
    &'static str,
    Option<&'static str>,
)> {
    GENERIC_UTILITIES.iter().find(|g| g.0 == name)
}

/// Every utility name in the tables exists in Godot, with the arguments
/// the runtime expects.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::api;

    #[test]
    fn every_binding_exists_in_godot() {
        let api = api();
        for p in PROPS {
            let (owner, _) = api.find_property(p.class, p.name).unwrap();
            assert_eq!(owner.name, p.class, "{}", p.name);
        }
        for m in METHODS {
            let (owner, _) = api.find_method(m.class, m.name).unwrap();
            assert_eq!(owner.name, m.class, "{}", m.name);
        }
        for s in SINGLETONS {
            assert!(api.find_method(s.class, s.name).is_some(), "{}", s.name);
        }
        for (name, _) in VECTOR2_METHODS {
            assert!(
                api.builtins["Vector2"].methods.contains_key(*name),
                "{name}"
            );
        }
        for (name, _) in UTILITIES {
            assert!(api.utilities.contains_key(*name), "{name}");
        }
        for (name, int, float, _) in GENERIC_UTILITIES {
            assert!(api.utilities.contains_key(*name), "{name}");
            assert!(utility(float).is_some(), "{float}");
            if let Some(int) = int {
                assert!(utility(int).is_some(), "{int}");
            }
        }
        for c in CALLBACKS {
            assert!(api.find_method("Node", c).unwrap().1.is_virtual);
        }
    }
}

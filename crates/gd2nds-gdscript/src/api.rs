//! api.rs
//! Godot's own classes, read from the pinned `api/extension_api.json`.
//!
//! The type checker asks this module what Godot provides: that `Sprite2D`
//! inherits `Node2D`, that `Node2D.position` is a `Vector2`, which
//! arguments `Input.get_vector` takes, and what `Vector2 * float` returns.
//! Whether the DS runtime implements something is a separate question,
//! answered by `bindings`.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value as Json;

const API_JSON: &str = include_str!("../../../api/extension_api.json");

#[derive(Debug, Clone)]
pub struct Arg {
    pub name: String,
    pub ty: String,
    /// The default as Godot writes it, such as `-1.0` or `false`.
    pub default: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Method {
    pub name: String,
    pub args: Vec<Arg>,
    /// None for `void`.
    pub ret: Option<String>,
    pub is_virtual: bool,
    pub is_static: bool,
    pub is_vararg: bool,
}

impl Method {
    /// How many arguments must be given.
    pub fn required_args(&self) -> usize {
        self.args.iter().filter(|a| a.default.is_none()).count()
    }
}

#[derive(Debug, Clone)]
pub struct Property {
    pub name: String,
    pub ty: String,
    pub has_setter: bool,
}

#[derive(Debug, Default)]
pub struct Class {
    pub name: String,
    pub inherits: Option<String>,
    pub methods: HashMap<String, Method>,
    pub properties: HashMap<String, Property>,
    pub constants: HashMap<String, i64>,
    /// Enum name -> its values.
    pub enums: HashMap<String, Vec<(String, i64)>>,
    pub signals: HashMap<String, Vec<Arg>>,
}

#[derive(Debug, Clone)]
pub struct Operator {
    /// `+`, `unary-`, `==`, ...
    pub name: String,
    /// None for unary operators.
    pub right: Option<String>,
    pub ret: String,
}

/// A Variant type such as `int`, `Vector2` or `Color`.
#[derive(Debug, Default)]
pub struct Builtin {
    pub name: String,
    /// Fields such as `x` and `y`.
    pub members: Vec<(String, String)>,
    /// Name -> (type, value as Godot writes it, such as `Vector2(0, 0)`).
    pub constants: HashMap<String, (String, String)>,
    pub methods: HashMap<String, Method>,
    pub operators: Vec<Operator>,
    /// Each constructor's argument types.
    pub constructors: Vec<Vec<Arg>>,
}

#[derive(Debug, Default)]
pub struct Api {
    pub classes: HashMap<String, Class>,
    pub builtins: HashMap<String, Builtin>,
    pub utilities: HashMap<String, Method>,
    /// Singletons such as `Input`, by name, with their class.
    pub singletons: HashMap<String, String>,
    /// `KEY_A`, `MOUSE_BUTTON_LEFT`, `SIDE_LEFT`, ... -> value.
    pub global_constants: HashMap<String, i64>,
    /// Global enum name (such as `Key`) -> its values.
    pub global_enums: HashMap<String, Vec<(String, i64)>>,
}

/// The API, parsed once on first use.
pub fn api() -> &'static Api {
    static API: OnceLock<Api> = OnceLock::new();
    API.get_or_init(|| Api::parse(API_JSON).expect("api/extension_api.json is valid"))
}

fn str_of(v: &Json, key: &str) -> String {
    v.get(key).and_then(Json::as_str).unwrap_or("").to_string()
}

fn args_of(v: &Json) -> Vec<Arg> {
    v.get("arguments")
        .and_then(Json::as_array)
        .map(|args| {
            args.iter()
                .map(|a| Arg {
                    name: str_of(a, "name"),
                    ty: str_of(a, "type"),
                    default: a
                        .get("default_value")
                        .and_then(Json::as_str)
                        .map(str::to_string),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn method_of(m: &Json, ret_key: &str) -> Method {
    let ret = match ret_key {
        // Classes: "return_value": {"type": ...}
        "return_value" => m
            .get("return_value")
            .and_then(|r| r.get("type"))
            .and_then(Json::as_str)
            .map(str::to_string),
        // Builtins and utilities: "return_type": "..."
        key => m.get(key).and_then(Json::as_str).map(str::to_string),
    };
    let flag = |k: &str| m.get(k).and_then(Json::as_bool).unwrap_or(false);
    Method {
        name: str_of(m, "name"),
        args: args_of(m),
        ret,
        is_virtual: flag("is_virtual"),
        is_static: flag("is_static"),
        is_vararg: flag("is_vararg"),
    }
}

fn each<'a>(v: &'a Json, key: &str) -> impl Iterator<Item = &'a Json> {
    v.get(key)
        .and_then(Json::as_array)
        .map(|a| a.iter())
        .into_iter()
        .flatten()
}

fn enum_values(e: &Json) -> Vec<(String, i64)> {
    each(e, "values")
        .map(|v| {
            (
                str_of(v, "name"),
                v.get("value").and_then(Json::as_i64).unwrap_or(0),
            )
        })
        .collect()
}

impl Api {
    pub fn parse(text: &str) -> Result<Api, serde_json::Error> {
        let root: Json = serde_json::from_str(text)?;
        let mut api = Api::default();

        for c in each(&root, "classes") {
            let mut class = Class {
                name: str_of(c, "name"),
                inherits: c.get("inherits").and_then(Json::as_str).map(str::to_string),
                ..Class::default()
            };
            for m in each(c, "methods") {
                let m = method_of(m, "return_value");
                class.methods.insert(m.name.clone(), m);
            }
            for p in each(c, "properties") {
                class.properties.insert(
                    str_of(p, "name"),
                    Property {
                        name: str_of(p, "name"),
                        ty: str_of(p, "type"),
                        has_setter: p.get("setter").is_some(),
                    },
                );
            }
            for k in each(c, "constants") {
                class.constants.insert(
                    str_of(k, "name"),
                    k.get("value").and_then(Json::as_i64).unwrap_or(0),
                );
            }
            for e in each(c, "enums") {
                let values = enum_values(e);
                for (name, value) in &values {
                    class.constants.insert(name.clone(), *value);
                }
                class.enums.insert(str_of(e, "name"), values);
            }
            for s in each(c, "signals") {
                class.signals.insert(str_of(s, "name"), args_of(s));
            }
            api.classes.insert(class.name.clone(), class);
        }

        for b in each(&root, "builtin_classes") {
            let mut builtin = Builtin {
                name: str_of(b, "name"),
                ..Builtin::default()
            };
            for m in each(b, "members") {
                builtin.members.push((str_of(m, "name"), str_of(m, "type")));
            }
            for k in each(b, "constants") {
                builtin
                    .constants
                    .insert(str_of(k, "name"), (str_of(k, "type"), str_of(k, "value")));
            }
            for m in each(b, "methods") {
                let m = method_of(m, "return_type");
                builtin.methods.insert(m.name.clone(), m);
            }
            for o in each(b, "operators") {
                builtin.operators.push(Operator {
                    name: str_of(o, "name"),
                    right: o
                        .get("right_type")
                        .and_then(Json::as_str)
                        .map(str::to_string),
                    ret: str_of(o, "return_type"),
                });
            }
            for c in each(b, "constructors") {
                builtin.constructors.push(args_of(c));
            }
            api.builtins.insert(builtin.name.clone(), builtin);
        }

        for u in each(&root, "utility_functions") {
            let m = method_of(u, "return_type");
            api.utilities.insert(m.name.clone(), m);
        }
        for s in each(&root, "singletons") {
            api.singletons.insert(str_of(s, "name"), str_of(s, "type"));
        }
        for k in each(&root, "global_constants") {
            api.global_constants.insert(
                str_of(k, "name"),
                k.get("value").and_then(Json::as_i64).unwrap_or(0),
            );
        }
        for e in each(&root, "global_enums") {
            let values = enum_values(e);
            for (name, value) in &values {
                api.global_constants.insert(name.clone(), *value);
            }
            api.global_enums.insert(str_of(e, "name"), values);
        }
        Ok(api)
    }

    /// Whether `class` is `ancestor` or inherits from it.
    pub fn inherits(&self, class: &str, ancestor: &str) -> bool {
        let mut current = Some(class);
        while let Some(name) = current {
            if name == ancestor {
                return true;
            }
            current = self.classes.get(name).and_then(|c| c.inherits.as_deref());
        }
        false
    }

    /// Walk from `class` up to `Object`, yielding each class.
    pub fn ancestry<'a>(&'a self, class: &str) -> impl Iterator<Item = &'a Class> + 'a {
        let mut current = self.classes.get(class);
        std::iter::from_fn(move || {
            let c = current?;
            current = c.inherits.as_deref().and_then(|p| self.classes.get(p));
            Some(c)
        })
    }

    /// A method of `class` or one of its ancestors, with the class that
    /// declares it.
    pub fn find_method(&self, class: &str, name: &str) -> Option<(&Class, &Method)> {
        self.ancestry(class)
            .find_map(|c| c.methods.get(name).map(|m| (c, m)))
    }

    pub fn find_property(&self, class: &str, name: &str) -> Option<(&Class, &Property)> {
        self.ancestry(class)
            .find_map(|c| c.properties.get(name).map(|p| (c, p)))
    }

    pub fn find_constant(&self, class: &str, name: &str) -> Option<i64> {
        self.ancestry(class)
            .find_map(|c| c.constants.get(name).copied())
    }

    pub fn find_signal(&self, class: &str, name: &str) -> Option<&Vec<Arg>> {
        self.ancestry(class).find_map(|c| c.signals.get(name))
    }

    /// The first class both `a` and `b` inherit from.
    pub fn common_ancestor(&self, a: &str, b: &str) -> String {
        for c in self.ancestry(a) {
            if self.inherits(b, &c.name) {
                return c.name.clone();
            }
        }
        "Object".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_pinned_api() {
        let api = api();
        assert!(api.inherits("Sprite2D", "Node2D"));
        assert!(api.inherits("Sprite2D", "Node"));
        assert!(!api.inherits("Node2D", "Sprite2D"));
        let (owner, prop) = api.find_property("Sprite2D", "position").unwrap();
        assert_eq!(
            (owner.name.as_str(), prop.ty.as_str()),
            ("Node2D", "Vector2")
        );
        let (_, m) = api.find_method("Sprite2D", "_process").unwrap();
        assert!(m.is_virtual);
        assert_eq!(m.args[0].ty, "float");
        assert_eq!(api.singletons["Input"], "Input");
        let (_, get_vector) = api.find_method("Input", "get_vector").unwrap();
        assert_eq!(get_vector.required_args(), 4);
        assert_eq!(get_vector.ret.as_deref(), Some("Vector2"));
        assert_eq!(api.utilities["sin"].ret.as_deref(), Some("float"));
        assert_eq!(api.builtins["Vector2"].constants["ZERO"].1, "Vector2(0, 0)");
        assert!(api.global_constants.contains_key("KEY_SPACE"));
        assert_eq!(
            api.common_ancestor("Sprite2D", "AnimatedSprite2D"),
            "Node2D"
        );
    }
}

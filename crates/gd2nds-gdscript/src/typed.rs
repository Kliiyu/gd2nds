//! typed.rs
//! The checked program: every name resolved, every expression typed.
//!
//! The type checker builds this from the syntax tree, inserting implicit
//! conversions (such as `int` to `float`) where GDScript makes them, so
//! later stages never have to work out a type or look a name up again.

use crate::ast::{BinOp, UnaryOp};
use crate::diagnostic::Pos;

/// Index of a script class in `Program::classes`.
pub type ClassId = usize;

/// A static type.
#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Void,
    /// The type of `null`.
    Nil,
    Bool,
    /// `int32_t` on the DS; see docs/decisions.md.
    Int,
    /// 20.12 fixed point on the DS.
    Float,
    String,
    StringName,
    Vector2,
    /// A named enum: an `int` that remembers where it came from.
    Enum(String),
    Object(ObjType),
    /// A Godot value type the DS can't hold yet, such as `Color`.
    Other(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ObjType {
    /// A Godot class such as `Sprite2D`.
    Native(String),
    /// A class from a `.gd` file.
    Script(ClassId),
}

impl Type {
    pub fn is_numeric(&self) -> bool {
        matches!(self, Type::Int | Type::Float | Type::Enum(_))
    }

    pub fn is_int_like(&self) -> bool {
        matches!(self, Type::Int | Type::Enum(_))
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Type::Object(_))
    }
}

/// A value known at compile time.
#[derive(Debug, Clone, PartialEq)]
pub enum ConstValue {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    Vector2(f64, f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TExpr {
    pub kind: TExprKind,
    pub ty: Type,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TExprKind {
    Const(ConstValue),
    /// A parameter or local variable, by index into `Method::locals`.
    Local(usize),
    SelfRef,
    /// A script variable of `object`, declared by `class`.
    Member {
        object: Box<TExpr>,
        class: ClassId,
        index: usize,
    },
    /// A property of a Godot class, such as `position`, declared by `class`.
    NativeProp {
        object: Box<TExpr>,
        class: String,
        name: String,
    },
    /// A field of a value type, such as `v.x`.
    Field {
        object: Box<TExpr>,
        name: String,
    },
    /// A method from a `.gd` file, declared by `class`.
    Call {
        object: Box<TExpr>,
        class: ClassId,
        method: usize,
        args: Vec<TExpr>,
    },
    /// A method of a Godot class, such as `hide()`, declared by `class`.
    NativeCall {
        object: Box<TExpr>,
        class: String,
        name: String,
        args: Vec<TExpr>,
    },
    /// A method of a value type, such as `v.normalized()`.
    BuiltinCall {
        receiver: Box<TExpr>,
        name: String,
        args: Vec<TExpr>,
    },
    /// A global function such as `sin` or `clampf`. Generic functions are
    /// resolved to their typed form: `clamp(1.0, ...)` becomes `clampf`.
    Utility {
        name: String,
        args: Vec<TExpr>,
    },
    /// `print(...)`, which takes any number of values of any type.
    Print(Vec<TExpr>),
    /// A method of a singleton, such as `Input.is_action_pressed`.
    Singleton {
        class: String,
        name: String,
        args: Vec<TExpr>,
    },
    /// `Vector2(x, y)`, `float(n)`, `int(x)`, `bool(x)`.
    Construct(Vec<TExpr>),
    /// Convert the inner value to this expression's type: `int` to `float`,
    /// `float` to `int`, a value to `bool`, or an object to another class.
    Convert(Box<TExpr>),
    Unary(UnaryOp, Box<TExpr>),
    Binary(BinOp, Box<TExpr>, Box<TExpr>),
    Ternary {
        cond: Box<TExpr>,
        then: Box<TExpr>,
        otherwise: Box<TExpr>,
    },
    /// `$Path` or `get_node("Path")`, from `from`.
    GetNode {
        from: Box<TExpr>,
        path: String,
    },
    /// `value is Class`.
    Is {
        value: Box<TExpr>,
        class: ObjType,
    },
}

/// Something that can be assigned to.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Local(usize),
    Member {
        object: Box<TExpr>,
        class: ClassId,
        index: usize,
    },
    NativeProp {
        object: Box<TExpr>,
        class: String,
        name: String,
    },
    /// A field of a value held somewhere else, such as `position.y`:
    /// assigning reads the whole value, changes the field and writes it back.
    Field {
        base: Box<Place>,
        base_ty: Type,
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct TStmt {
    pub kind: TStmtKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TStmtKind {
    Expr(TExpr),
    /// Declare a local; without a value it starts at its type's zero.
    Local {
        local: usize,
        value: Option<TExpr>,
    },
    /// `place = value`, or `place op= value`. For `op=`, `value` is the
    /// right-hand side only and `result` the type `place op value` has
    /// before it's converted back to the place's type.
    Assign {
        place: Place,
        place_ty: Type,
        op: Option<(BinOp, Type)>,
        value: TExpr,
    },
    If {
        branches: Vec<(TExpr, Vec<TStmt>)>,
        else_block: Option<Vec<TStmt>>,
    },
    While {
        cond: TExpr,
        body: Vec<TStmt>,
    },
    /// `for var in range(start, end, step)`, all ints.
    ForRange {
        var: usize,
        start: TExpr,
        end: TExpr,
        step: TExpr,
        body: Vec<TStmt>,
    },
    Match {
        subject: TExpr,
        arms: Vec<TArm>,
    },
    Return(Option<TExpr>),
    Break,
    Continue,
    Pass,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TArm {
    pub patterns: Vec<TPattern>,
    pub guard: Option<TExpr>,
    pub body: Vec<TStmt>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TPattern {
    Wildcard,
    /// `var name`: binds the subject to this local.
    Bind(usize),
    Value(TExpr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Local {
    pub name: String,
    pub ty: Type,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Method {
    pub name: String,
    /// The first `params` locals are the parameters.
    pub params: usize,
    pub locals: Vec<Local>,
    pub ret: Type,
    pub body: Vec<TStmt>,
    /// Set when this overrides an engine callback such as `_process`.
    pub engine_callback: bool,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub name: String,
    pub ty: Type,
    /// Runs when the node's script instance is created, or just before
    /// `_ready` for `@onready`.
    pub value: Option<TExpr>,
    pub export: bool,
    pub onready: bool,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Const {
    pub name: String,
    pub ty: Type,
    pub value: ConstValue,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Base {
    Native(String),
    Script(ClassId),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    /// `res://player.gd`
    pub res: String,
    /// The `class_name`, if any.
    pub class_name: Option<String>,
    /// A C-safe name, unique in the program: `player`, `Enemy`, ...
    pub c_name: String,
    pub base: Base,
    /// The nearest Godot class this script extends, such as `Sprite2D`.
    pub native_base: String,
    pub members: Vec<Member>,
    pub consts: Vec<Const>,
    pub methods: Vec<Method>,
    pub signals: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Program {
    /// Base classes come before the classes that extend them.
    pub classes: Vec<Class>,
}

impl Program {
    /// Find a method by name in `class` or the script classes it extends.
    pub fn find_method(&self, class: ClassId, name: &str) -> Option<(ClassId, usize)> {
        let mut current = Some(class);
        while let Some(c) = current {
            if let Some(i) = self.classes[c].methods.iter().position(|m| m.name == name) {
                return Some((c, i));
            }
            current = match self.classes[c].base {
                Base::Script(parent) => Some(parent),
                Base::Native(_) => None,
            };
        }
        None
    }
}

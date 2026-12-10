//! ir.rs
//! The lowered program: close to C, but still typed.
//!
//! Lowering (`lower`) turns the checked tree into this form. What's gone
//! compared to `typed`: compound assignments, assignments to properties
//! and to fields of properties (`position.y = 1` reads the position, sets
//! `y` and writes it back), `for x in range(...)` (a counted loop with its
//! end and step held in temporaries), `match` (an if/else chain on a
//! temporary), and `$Path` lookups from `self` (cached in a hidden field
//! filled just before `_ready`). Every Godot call names its C function.

use crate::ast::{BinOp, UnaryOp};
use crate::typed::{ClassId, ConstValue, ObjType, Type};

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    /// Base classes come before the classes that extend them.
    pub classes: Vec<Class>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    pub res: String,
    pub c_name: String,
    /// The script class this one extends, if any.
    pub base: Option<ClassId>,
    /// The nearest Godot class, such as `Sprite2D`.
    pub native_base: String,
    /// This class's own fields; a base class's come first in memory.
    pub fields: Vec<Field>,
    /// Sets each field to its starting value. Calls the base's first.
    pub init: Function,
    /// Fills `@onready` fields and cached nodes, just before `_ready`.
    /// Calls the base's first.
    pub ready_vars: Function,
    pub methods: Vec<Function>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    /// Set from the scene when the node has a value for it.
    pub export: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub name: String,
    /// The first `params` vars are the parameters.
    pub params: usize,
    pub vars: Vec<Var>,
    pub ret: Type,
    pub body: Vec<Stmt>,
    /// Some subclass overrides it, so calls go through the vtable.
    pub is_virtual: bool,
    /// One of the engine callbacks in `bindings::CALLBACKS`.
    pub engine_callback: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Var {
    pub name: String,
    pub ty: Type,
    /// Made by lowering rather than declared in the script.
    pub temp: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Expr(Expr),
    Assign(LValue, Expr),
    /// Write a Godot property through its setter.
    SetProp {
        object: Expr,
        setter: &'static str,
        value: Expr,
    },
    If {
        cond: Expr,
        then: Vec<Stmt>,
        otherwise: Vec<Stmt>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    /// `for (var = start; step > 0 ? var < end : var > end; var += step)`.
    /// `end` and `step` are constants or temporaries set before the loop.
    For {
        var: usize,
        start: Expr,
        end: Expr,
        step: Expr,
        body: Vec<Stmt>,
    },
    Break,
    Continue,
    Return(Option<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum LValue {
    Var(usize),
    /// A script field of `object` (a node), declared by `class`.
    Field {
        object: Expr,
        class: ClassId,
        field: usize,
    },
    /// `x` or `y` of a Vector2 held in another lvalue.
    VecField(Box<LValue>, Axis),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Const(ConstValue, Type),
    Var(usize),
    /// The node the running script is attached to.
    SelfNode,
    Field {
        object: Box<Expr>,
        class: ClassId,
        field: usize,
        ty: Type,
    },
    VecField(Box<Expr>, Axis),
    /// Read a Godot property through its getter.
    PropGet {
        object: Box<Expr>,
        getter: &'static str,
        ty: Type,
    },
    /// A method from a script. `class` declares it; `virtual_call` says
    /// whether to go through the vtable.
    CallMethod {
        object: Box<Expr>,
        class: ClassId,
        method: usize,
        virtual_call: bool,
        args: Vec<Expr>,
        ty: Type,
    },
    /// A runtime C function: Godot methods (node first), Vector2 methods
    /// (vector first), math functions and Input.
    CallC {
        func: &'static str,
        args: Vec<Expr>,
        ty: Type,
    },
    /// An input action, which the emitter turns into a DS button mask.
    Action(String),
    Print(Vec<Expr>),
    Vector2(Box<Expr>, Box<Expr>),
    Convert {
        from: Type,
        to: Type,
        value: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        ty: Type,
        operand: Box<Expr>,
    },
    /// `operand_ty` is the type both operands have (after conversions),
    /// except for `Vector2 * float` and the like, where the right side is
    /// the float.
    Binary {
        op: BinOp,
        left_ty: Type,
        right_ty: Type,
        ty: Type,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
        ty: Type,
    },
    /// Look up a node by path at run time, from `from`.
    GetNode {
        from: Box<Expr>,
        path: String,
    },
    /// Whether the node is of this class.
    Is {
        value: Box<Expr>,
        class: ObjType,
    },
}

impl Expr {
    /// Whether evaluating it twice is free and has no side effects.
    pub fn is_simple(&self) -> bool {
        matches!(self, Expr::Const(..) | Expr::Var(_) | Expr::SelfNode)
    }
}

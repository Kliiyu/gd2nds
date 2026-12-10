//! ast.rs
//! The syntax tree the parser builds: one `Script` per `.gd` file.
//!
//! The tree records what was written, with positions for error messages.
//! Names are not resolved and nothing is typed yet; that is the type
//! checker's job.

use crate::diagnostic::Pos;

#[derive(Debug, Clone, PartialEq)]
pub struct Script {
    pub extends: Option<Extends>,
    pub class_name: Option<Name>,
    /// File-level annotations such as `@tool` and `@icon(...)`.
    pub annotations: Vec<Annotation>,
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Name {
    pub name: String,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Extends {
    /// `extends Node2D` or `extends MyClass`
    Class(Name),
    /// `extends "res://base.gd"`
    Path(String, Pos),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub name: String,
    pub args: Vec<Expr>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Member {
    Var(VarDecl),
    Const(ConstDecl),
    Func(FuncDecl),
    Signal(SignalDecl),
    Enum(EnumDecl),
}

impl Member {
    pub fn pos(&self) -> Pos {
        match self {
            Member::Var(v) => v.pos,
            Member::Const(c) => c.pos,
            Member::Func(f) => f.pos,
            Member::Signal(s) => s.pos,
            Member::Enum(e) => e.pos,
        }
    }
}

/// A written type, such as `int`, `Node2D`, `Array[int]` or `MyEnum`.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeRef {
    /// Dotted names are joined: `MyClass.State`.
    pub name: String,
    /// `Array[int]` has one argument.
    pub args: Vec<TypeRef>,
    pub pos: Pos,
}

/// How a declaration gets its type.
#[derive(Debug, Clone, PartialEq)]
pub enum DeclType {
    /// `var x` or `var x = 1`: no static type.
    Untyped,
    /// `var x: int`
    Explicit(TypeRef),
    /// `var x := 1`
    Inferred,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    pub name: String,
    pub ty: DeclType,
    pub value: Option<Expr>,
    pub annotations: Vec<Annotation>,
    pub is_static: bool,
    pub pos: Pos,
}

impl VarDecl {
    pub fn annotation(&self, name: &str) -> Option<&Annotation> {
        self.annotations.iter().find(|a| a.name == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstDecl {
    pub name: String,
    pub ty: DeclType,
    pub value: Expr,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: DeclType,
    pub default: Option<Expr>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FuncDecl {
    pub name: String,
    pub params: Vec<Param>,
    /// None when no `-> Type` is written. `-> void` is a TypeRef named "void".
    pub ret: Option<TypeRef>,
    pub body: Block,
    pub is_static: bool,
    pub annotations: Vec<Annotation>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SignalDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumDecl {
    /// None for an unnamed enum, whose values go straight into the class.
    pub name: Option<String>,
    pub values: Vec<EnumValue>,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumValue {
    pub name: String,
    pub value: Option<Expr>,
    pub pos: Pos,
}

pub type Block = Vec<Stmt>;

#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    Expr(Expr),
    Var(VarDecl),
    Const(ConstDecl),
    /// `target = value`, or `target += value` with `op` set.
    Assign {
        target: Expr,
        op: Option<BinOp>,
        value: Expr,
    },
    If {
        /// `if` and each `elif`, in order.
        branches: Vec<(Expr, Block)>,
        else_block: Option<Block>,
    },
    While {
        cond: Expr,
        body: Block,
    },
    For {
        var: Name,
        var_type: Option<TypeRef>,
        iter: Expr,
        body: Block,
    },
    Match {
        subject: Expr,
        arms: Vec<MatchArm>,
    },
    Return(Option<Expr>),
    Break,
    Continue,
    Pass,
    Breakpoint,
    Assert {
        cond: Expr,
        message: Option<Expr>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pub patterns: Vec<Pattern>,
    pub guard: Option<Expr>,
    pub body: Block,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    /// `_`
    Wildcard(Pos),
    /// `var name`
    Bind(Name),
    /// A literal or a constant expression such as `State.IDLE`.
    Value(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub pos: Pos,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Int(i64),
    Float(f64),
    Str(String),
    StringName(String),
    NodePath(String),
    Bool(bool),
    Null,
    Ident(String),
    SelfRef,
    /// `$Path`
    GetNode(String),
    /// `%Name`
    UniqueNode(String),
    Array(Vec<Expr>),
    Dict(Vec<(Expr, Expr)>),
    Unary(UnaryOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// `then if cond else otherwise`
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    /// `object.name`
    Attr(Box<Expr>, String),
    /// `object[index]`
    Index(Box<Expr>, Box<Expr>),
    /// `value is Type`, or `is not` with `negated`.
    Is {
        value: Box<Expr>,
        ty: TypeRef,
        negated: bool,
    },
    /// `value as Type`
    As(Box<Expr>, TypeRef),
    /// `preload("res://...")`, or a constant holding the path.
    Preload(Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Plus,
    BitNot,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Shl,
    Shr,
    BitAnd,
    BitOr,
    BitXor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    In,
    NotIn,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Mod => "%",
            BinOp::Pow => "**",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
            BinOp::BitAnd => "&",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "and",
            BinOp::Or => "or",
            BinOp::In => "in",
            BinOp::NotIn => "not in",
        }
    }
}

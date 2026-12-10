//! check.rs
//! The resolver and type checker: from syntax trees to a typed `Program`.
//!
//! It runs over all of a project's scripts together, in passes:
//!
//! 1. parse each file, and register `class_name`s;
//! 2. resolve `extends`, putting base classes before derived ones, and
//!    check each script against the nodes it's attached to;
//! 3. declare constants, enums, signals, method signatures and member
//!    types, so bodies can refer to anything in any script;
//! 4. check member initializers and method bodies.
//!
//! Godot's classes come from the pinned API dump (`api`); what the DS
//! runtime can do comes from `bindings`. Anything outside that is reported
//! with its file, line and column, and checking carries on with the next
//! function so one build shows as many errors as it can.

use std::collections::HashMap;

use crate::api::{self, Api};
use crate::ast::{self, BinOp, DeclType, Expr, ExprKind, Stmt, StmtKind, UnaryOp};
use crate::bindings;
use crate::diagnostic::{Diagnostic, Pos};
use crate::parser;
use crate::typed::*;

/// One `.gd` file to compile.
pub struct ScriptInput {
    /// `res://player.gd`
    pub res: String,
    pub source: String,
    /// The nodes in the project's scenes that use this script.
    pub attachments: Vec<Attachment>,
}

/// Resolves a node path relative to an attached node.
pub type NodeLookup = Box<dyn Fn(&str) -> Option<NodeInfo>>;

/// A node that has a script attached, with a way to look up the nodes
/// around it, so `$Path` can be typed.
pub struct Attachment {
    /// `res://main.tscn`, for messages.
    pub scene: String,
    /// The node's path in its scene, for messages.
    pub node: String,
    /// The node's Godot class.
    pub node_type: String,
    /// Resolve a node path relative to this node, as `get_node` would.
    pub lookup: NodeLookup,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NodeInfo {
    pub type_name: String,
    /// The `res://` path of the node's script, if it has one.
    pub script: Option<String>,
}

/// An error in one script.
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptError {
    pub res: String,
    pub diagnostic: Diagnostic,
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.diagnostic.render(&self.res))
    }
}

/// Check every script of a project together.
pub fn check(scripts: Vec<ScriptInput>) -> Result<Program, Vec<ScriptError>> {
    Checker::new(scripts).run()
}

type R<T> = Result<T, Diagnostic>;

fn err<T>(pos: Pos, message: impl Into<String>) -> R<T> {
    Err(Diagnostic::new(pos, message))
}

fn not_on_ds<T>(pos: Pos, what: impl std::fmt::Display) -> R<T> {
    err(pos, format!("{what} is not supported on the DS yet"))
}

/// A script while it's being checked.
struct Unit {
    res: String,
    ast: ast::Script,
    attachments: Vec<Attachment>,
    /// Named enums: name -> values.
    enums: HashMap<String, Vec<(String, i64)>>,
    /// Whether the member at each index has a known type yet.
    member_ready: Vec<bool>,
}

/// What a name refers to.
enum Resolved {
    Value(TExpr),
    /// A script class, by `class_name`.
    ScriptClass(ClassId),
    NativeClass(String),
    /// A value type such as `Vector2`.
    BuiltinType(String),
    Singleton(String),
    /// An enum type: its name (for the type) and values.
    Enum(String, Vec<(String, i64)>),
}

/// Locals and scopes of the function being checked.
struct Ctx {
    class: ClassId,
    locals: Vec<Local>,
    /// Innermost last. Each maps a name to a local, or to a local constant.
    scopes: Vec<Vec<(String, Scoped)>>,
    ret: Type,
    loops: usize,
    /// Checking a member initializer, where `$Path` is only allowed for
    /// `@onready` members.
    onready: bool,
    in_initializer: bool,
}

#[derive(Clone)]
enum Scoped {
    Local(usize),
    Const(TExpr),
}

impl Ctx {
    fn new(class: ClassId, ret: Type) -> Self {
        Ctx {
            class,
            locals: Vec::new(),
            scopes: vec![Vec::new()],
            ret,
            loops: 0,
            onready: false,
            in_initializer: false,
        }
    }

    fn find(&self, name: &str) -> Option<&Scoped> {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v))
    }

    fn declare(&mut self, name: &str, ty: Type, pos: Pos) -> R<usize> {
        if self.scopes.last().unwrap().iter().any(|(n, _)| n == name) {
            return err(pos, format!("'{name}' is already declared in this block"));
        }
        let index = self.locals.len();
        self.locals.push(Local {
            name: name.to_string(),
            ty,
            pos,
        });
        self.scopes
            .last_mut()
            .unwrap()
            .push((name.to_string(), Scoped::Local(index)));
        Ok(index)
    }
}

struct Checker {
    api: &'static Api,
    units: Vec<Unit>,
    program: Program,
    by_class_name: HashMap<String, ClassId>,
    by_res: HashMap<String, ClassId>,
    errors: Vec<ScriptError>,
}

fn self_expr(class: ClassId, pos: Pos) -> TExpr {
    TExpr {
        kind: TExprKind::SelfRef,
        ty: Type::Object(ObjType::Script(class)),
        pos,
    }
}

fn konst(value: ConstValue, ty: Type, pos: Pos) -> TExpr {
    TExpr {
        kind: TExprKind::Const(value),
        ty,
        pos,
    }
}

impl Checker {
    fn new(scripts: Vec<ScriptInput>) -> Self {
        let mut checker = Checker {
            api: api::api(),
            units: Vec::new(),
            program: Program::default(),
            by_class_name: HashMap::new(),
            by_res: HashMap::new(),
            errors: Vec::new(),
        };
        for s in scripts {
            match parser::parse(&s.source) {
                Ok(ast) => checker.units.push(Unit {
                    res: s.res,
                    ast,
                    attachments: s.attachments,
                    enums: HashMap::new(),
                    member_ready: Vec::new(),
                }),
                Err(d) => checker.errors.push(ScriptError {
                    res: s.res,
                    diagnostic: d,
                }),
            }
        }
        checker
    }

    fn report(&mut self, class: ClassId, d: Diagnostic) {
        let res = self.units[class].res.clone();
        self.errors.push(ScriptError { res, diagnostic: d });
    }

    fn run(mut self) -> Result<Program, Vec<ScriptError>> {
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        self.order_classes();
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        for c in 0..self.units.len() {
            self.check_attachments(c);
        }
        for c in 0..self.units.len() {
            if let Err(d) = self.declare_consts(c) {
                self.report(c, d);
            }
        }
        for c in 0..self.units.len() {
            if let Err(d) = self.declare_methods(c) {
                self.report(c, d);
            }
        }
        for c in 0..self.units.len() {
            self.declare_members(c);
        }
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        for c in 0..self.units.len() {
            if let Err(d) = self.check_inherited_names(c) {
                self.report(c, d);
            }
        }
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        for c in 0..self.units.len() {
            self.check_bodies(c);
        }
        if self.errors.is_empty() {
            Ok(self.program)
        } else {
            Err(self.errors)
        }
    }

    // -----------------------------------------------------------------
    // Pass 1 and 2: classes and inheritance

    /// Register class names, resolve `extends`, and reorder the units so
    /// every base class comes before the classes that extend it.
    fn order_classes(&mut self) {
        for (i, u) in self.units.iter().enumerate() {
            self.by_res.insert(u.res.clone(), i);
        }
        let mut class_names: HashMap<String, usize> = HashMap::new();
        let mut dup = Vec::new();
        for (i, u) in self.units.iter().enumerate() {
            if let Some(n) = &u.ast.class_name {
                if self.api.classes.contains_key(&n.name) || self.api.builtins.contains_key(&n.name)
                {
                    dup.push((
                        i,
                        n.pos,
                        format!("class_name {} is already a Godot class", n.name),
                    ));
                } else if let Some(&other) = class_names.get(&n.name) {
                    dup.push((
                        i,
                        n.pos,
                        format!(
                            "class_name {} is also used by {}",
                            n.name, self.units[other].res
                        ),
                    ));
                } else {
                    class_names.insert(n.name.clone(), i);
                }
            }
        }
        for (i, pos, m) in dup {
            let res = self.units[i].res.clone();
            self.errors.push(ScriptError {
                res,
                diagnostic: Diagnostic::new(pos, m),
            });
        }

        // Each unit's base: Ok(native) or Err(unit index).
        let mut bases: Vec<Option<Result<String, usize>>> = Vec::new();
        for i in 0..self.units.len() {
            let u = &self.units[i];
            let base = match &u.ast.extends {
                None => Err(Diagnostic::new(
                    Pos::new(1, 1),
                    "the script has no 'extends'; scripts on nodes must extend a node type \
                     such as Node2D",
                )),
                Some(ast::Extends::Class(n)) => {
                    if let Some(&other) = class_names.get(&n.name) {
                        Ok(Err(other))
                    } else if self.api.classes.contains_key(&n.name) {
                        if self.api.inherits(&n.name, "Node") {
                            Ok(Ok(n.name.clone()))
                        } else {
                            Err(Diagnostic::new(
                                n.pos,
                                format!(
                                    "scripts that extend {} (not a Node) are not supported on the \
                                     DS yet",
                                    n.name
                                ),
                            ))
                        }
                    } else {
                        Err(Diagnostic::new(
                            n.pos,
                            format!("unknown class '{}'", n.name),
                        ))
                    }
                }
                Some(ast::Extends::Path(path, pos)) => match self.by_res.get(path) {
                    Some(&other) => Ok(Err(other)),
                    None => Err(Diagnostic::new(*pos, format!("no script at {path}"))),
                },
            };
            match base {
                Ok(b) => bases.push(Some(b)),
                Err(d) => {
                    let res = u.res.clone();
                    self.errors.push(ScriptError { res, diagnostic: d });
                    bases.push(None);
                }
            }
        }
        if !self.errors.is_empty() {
            return;
        }

        // Depth-first order, catching cycles.
        let n = self.units.len();
        let mut order = Vec::new();
        let mut state = vec![0u8; n]; // 0 new, 1 visiting, 2 done
        for start in 0..n {
            let mut chain = Vec::new();
            let mut cur = start;
            loop {
                if state[cur] == 2 {
                    break;
                }
                if state[cur] == 1 {
                    let res = self.units[cur].res.clone();
                    self.errors.push(ScriptError {
                        res,
                        diagnostic: Diagnostic::new(
                            Pos::new(1, 1),
                            "the script extends itself, through other scripts",
                        ),
                    });
                    return;
                }
                state[cur] = 1;
                chain.push(cur);
                match bases[cur].as_ref().unwrap() {
                    Ok(_) => break,
                    Err(parent) => cur = *parent,
                }
            }
            for &c in chain.iter().rev() {
                state[c] = 2;
                order.push(c);
            }
        }

        // Rebuild the units in that order, and the classes with them.
        let mut new_index = vec![0; n];
        for (new, &old) in order.iter().enumerate() {
            new_index[old] = new;
        }
        let mut old_units: Vec<Option<Unit>> = std::mem::take(&mut self.units)
            .into_iter()
            .map(Some)
            .collect();
        let mut used_c_names: Vec<String> = Vec::new();
        for &old in &order {
            let unit = old_units[old].take().unwrap();
            let base = match bases[old].as_ref().unwrap() {
                Ok(native) => Base::Native(native.clone()),
                Err(parent) => Base::Script(new_index[*parent]),
            };
            let native_base = match &base {
                Base::Native(n) => n.clone(),
                Base::Script(p) => self.program.classes[*p].native_base.clone(),
            };
            let class_name = unit.ast.class_name.as_ref().map(|n| n.name.clone());
            let c_name = unique_c_name(
                class_name.clone().unwrap_or_else(|| file_stem(&unit.res)),
                &mut used_c_names,
            );
            self.program.classes.push(Class {
                res: unit.res.clone(),
                class_name,
                c_name,
                base,
                native_base,
                members: Vec::new(),
                consts: Vec::new(),
                methods: Vec::new(),
                signals: Vec::new(),
            });
            self.units.push(unit);
        }
        self.by_res.clear();
        for (i, u) in self.units.iter().enumerate() {
            self.by_res.insert(u.res.clone(), i);
            if let Some(n) = &u.ast.class_name {
                self.by_class_name.insert(n.name.clone(), i);
            }
        }
    }

    /// Each node a script is attached to must be of the class the script
    /// extends (or a subclass).
    fn check_attachments(&mut self, c: ClassId) {
        let native = self.program.classes[c].native_base.clone();
        let mut problems = Vec::new();
        for a in &self.units[c].attachments {
            if !self.api.inherits(&a.node_type, &native) {
                problems.push(format!(
                    "the script extends {native}, but it is attached to {} in {}, which is a {}",
                    a.node, a.scene, a.node_type
                ));
            }
        }
        let pos = match &self.units[c].ast.extends {
            Some(ast::Extends::Class(n)) => n.pos,
            Some(ast::Extends::Path(_, p)) => *p,
            None => Pos::new(1, 1),
        };
        for m in problems {
            self.report(c, Diagnostic::new(pos, m));
        }
    }

    fn class_chain(&self, c: ClassId) -> Vec<ClassId> {
        let mut chain = vec![c];
        let mut cur = c;
        while let Base::Script(p) = self.program.classes[cur].base {
            chain.push(p);
            cur = p;
        }
        chain
    }

    fn is_subclass(&self, c: ClassId, ancestor: ClassId) -> bool {
        self.class_chain(c).contains(&ancestor)
    }

    // -----------------------------------------------------------------
    // Pass 3: declarations

    fn declare_consts(&mut self, c: ClassId) -> R<()> {
        // Annotations on the file.
        for a in &self.units[c].ast.annotations {
            match a.name.as_str() {
                "icon" | "static_unload" => {}
                "tool" => return not_on_ds(a.pos, "@tool"),
                other => return err(a.pos, format!("@{other} can't be used here")),
            }
        }
        let members = self.units[c].ast.members.clone();
        for m in &members {
            match m {
                ast::Member::Enum(e) => {
                    let mut values = Vec::new();
                    let mut next = 0i64;
                    for v in &e.values {
                        let value = match &v.value {
                            Some(expr) => {
                                let mut ctx = Ctx::new(c, Type::Void);
                                let t = self.expr(&mut ctx, expr)?;
                                match (&t.kind, t.ty.is_int_like()) {
                                    (TExprKind::Const(ConstValue::Int(n)), true) => *n,
                                    _ => return err(v.pos, "an enum value must be a constant int"),
                                }
                            }
                            None => next,
                        };
                        next = value + 1;
                        values.push((v.name.clone(), value));
                    }
                    match &e.name {
                        Some(name) => {
                            self.check_new_name(c, name, e.pos)?;
                            self.units[c].enums.insert(name.clone(), values);
                        }
                        None => {
                            for (name, value) in values {
                                self.check_new_name(c, &name, e.pos)?;
                                self.program.classes[c].consts.push(Const {
                                    name,
                                    ty: Type::Int,
                                    value: ConstValue::Int(value),
                                });
                            }
                        }
                    }
                }
                ast::Member::Const(k) => {
                    self.check_new_name(c, &k.name, k.pos)?;
                    let mut ctx = Ctx::new(c, Type::Void);
                    let (ty, value) =
                        self.const_value(&mut ctx, &k.name, &k.ty, &k.value, k.pos)?;
                    self.program.classes[c].consts.push(Const {
                        name: k.name.clone(),
                        ty,
                        value,
                    });
                }
                ast::Member::Signal(s) => {
                    self.check_new_name(c, &s.name, s.pos)?;
                    self.program.classes[c].signals.push(s.name.clone());
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Type and fold a constant's value.
    fn const_value(
        &mut self,
        ctx: &mut Ctx,
        name: &str,
        decl: &DeclType,
        value: &Expr,
        pos: Pos,
    ) -> R<(Type, ConstValue)> {
        let mut t = self.expr(ctx, value)?;
        if let DeclType::Explicit(tr) = decl {
            let ty = self.resolve_type(ctx.class, tr)?;
            t = self.coerce(t, &ty, &format!("constant '{name}'"))?;
        }
        match t.kind {
            TExprKind::Const(v) => {
                let ty = match (&t.ty, &v) {
                    (Type::Nil, _) => {
                        return err(pos, format!("constant '{name}' can't be null"));
                    }
                    (ty, _) => ty.clone(),
                };
                Ok((ty, v))
            }
            _ => err(
                value.pos,
                format!("the value of constant '{name}' must be known when compiling"),
            ),
        }
    }

    /// A name declared in a class must not clash with anything else in it
    /// or in the classes it extends.
    fn check_new_name(&self, c: ClassId, name: &str, pos: Pos) -> R<()> {
        for cls in self.class_chain(c) {
            let k = &self.program.classes[cls];
            let unit = &self.units[cls];
            if k.consts.iter().any(|x| x.name == name)
                || k.members.iter().any(|x| x.name == name)
                || k.signals.iter().any(|x| x == name)
                || unit.enums.contains_key(name)
                || (cls == c && k.methods.iter().any(|x| x.name == name))
            {
                let whose = if cls == c {
                    "in this script".to_string()
                } else {
                    format!("in {}", self.units[cls].res)
                };
                return err(pos, format!("'{name}' is already declared {whose}"));
            }
        }
        Ok(())
    }

    /// Methods are declared before variables, and a method may override
    /// one from a base script, so `check_new_name` can't see every clash
    /// between a method and a variable, constant, signal or enum value of
    /// another script in the chain. Once everything is declared, check
    /// those here.
    fn check_inherited_names(&self, c: ClassId) -> R<()> {
        let chain = self.class_chain(c);
        for m in &self.units[c].ast.members {
            let (names, is_func): (Vec<&str>, bool) = match m {
                ast::Member::Func(f) => (vec![f.name.as_str()], true),
                ast::Member::Var(v) => (vec![v.name.as_str()], false),
                ast::Member::Const(k) => (vec![k.name.as_str()], false),
                ast::Member::Signal(s) => (vec![s.name.as_str()], false),
                ast::Member::Enum(e) => match &e.name {
                    Some(name) => (vec![name.as_str()], false),
                    None => (e.values.iter().map(|v| v.name.as_str()).collect(), false),
                },
            };
            for name in names {
                for &base in &chain[1..] {
                    let k = &self.program.classes[base];
                    let clash = if is_func {
                        k.members.iter().any(|x| x.name == name)
                    } else {
                        k.methods.iter().any(|x| x.name == name)
                    };
                    if clash {
                        let res = &self.units[base].res;
                        return err(m.pos(), format!("'{name}' is already declared in {res}"));
                    }
                }
            }
        }
        Ok(())
    }

    fn declare_methods(&mut self, c: ClassId) -> R<()> {
        let members = self.units[c].ast.members.clone();
        let native = self.program.classes[c].native_base.clone();
        for m in &members {
            let ast::Member::Func(f) = m else { continue };
            if f.is_static {
                return not_on_ds(f.pos, "a static function");
            }
            if let Some(a) = f.annotations.first() {
                return match a.name.as_str() {
                    "rpc" => not_on_ds(a.pos, "@rpc"),
                    other => err(a.pos, format!("@{other} can't be used on a function")),
                };
            }
            if self.program.classes[c]
                .methods
                .iter()
                .any(|x| x.name == f.name)
            {
                return err(f.pos, format!("function '{}' is declared twice", f.name));
            }
            self.check_new_name(c, &f.name, f.pos)?;

            if self
                .api
                .find_method(&native, &f.name)
                .is_some_and(|(_, m)| m.is_virtual)
                && !bindings::CALLBACKS.contains(&f.name.as_str())
            {
                return not_on_ds(f.pos, format!("the engine callback '{}'", f.name));
            }

            let mut ctx = Ctx::new(c, Type::Void);
            let mut locals = Vec::new();
            for p in &f.params {
                let ty = match &p.ty {
                    DeclType::Explicit(tr) => self.resolve_type(c, tr)?,
                    DeclType::Inferred => {
                        let d = self.expr(&mut ctx, p.default.as_ref().unwrap())?;
                        self.inferred(d.ty, &p.name, p.pos)?
                    }
                    DeclType::Untyped => {
                        return err(
                            p.pos,
                            format!(
                                "parameter '{}' needs a type, such as '{}: int'; untyped code \
                                 is not supported (see docs/decisions.md)",
                                p.name, p.name
                            ),
                        )
                    }
                };
                self.storable(&ty, p.pos, &format!("parameter '{}'", p.name))?;
                if p.default.is_some() {
                    return not_on_ds(p.pos, "a default parameter value");
                }
                if locals.iter().any(|l: &Local| l.name == p.name) {
                    return err(p.pos, format!("parameter '{}' is declared twice", p.name));
                }
                locals.push(Local {
                    name: p.name.clone(),
                    ty,
                    pos: p.pos,
                });
            }
            let ret = match &f.ret {
                Some(tr) => self.resolve_type(c, tr)?,
                None if returns_value(&f.body) => {
                    return err(
                        f.pos,
                        format!(
                            "function '{}' returns a value, so it needs a return type, such as \
                             '-> int'",
                            f.name
                        ),
                    )
                }
                None => Type::Void,
            };
            if ret != Type::Void {
                self.storable(&ret, f.pos, "a return value")?;
            }

            // Engine callbacks must match Godot's signature.
            let mut engine_callback = false;
            if let Some((_, virt)) = self
                .api
                .find_method(&native, &f.name)
                .filter(|(_, m)| m.is_virtual)
            {
                let want: Vec<Type> = virt.args.iter().map(|a| self.api_type(&a.ty)).collect();
                let got: Vec<Type> = locals.iter().map(|l| l.ty.clone()).collect();
                if want != got || ret != Type::Void {
                    let sig: Vec<String> = virt
                        .args
                        .iter()
                        .map(|a| format!("{}: {}", a.name, a.ty))
                        .collect();
                    return err(
                        f.pos,
                        format!(
                            "'{}' must be declared as 'func {}({}) -> void'",
                            f.name,
                            f.name,
                            sig.join(", ")
                        ),
                    );
                }
                engine_callback = true;
            } else if let Some((owner, _)) = self.api.find_method(&native, &f.name) {
                return err(
                    f.pos,
                    format!(
                        "'{}' is already a method of {}; overriding Godot methods is not \
                         supported",
                        f.name, owner.name
                    ),
                );
            }

            // Overriding a method of a base script keeps its signature.
            if let Base::Script(parent) = self.program.classes[c].base {
                if let Some((pc, pm)) = self.program.find_method(parent, &f.name) {
                    let base = &self.program.classes[pc].methods[pm];
                    let base_params: Vec<&Type> =
                        base.locals[..base.params].iter().map(|l| &l.ty).collect();
                    let params: Vec<&Type> = locals.iter().map(|l| &l.ty).collect();
                    if base_params != params || base.ret != ret {
                        return err(
                            f.pos,
                            format!(
                                "'{}' overrides the one in {} with a different signature",
                                f.name, self.program.classes[pc].res
                            ),
                        );
                    }
                }
            }

            self.program.classes[c].methods.push(Method {
                name: f.name.clone(),
                params: locals.len(),
                locals,
                ret,
                body: Vec::new(),
                engine_callback,
                pos: f.pos,
            });
        }
        Ok(())
    }

    fn declare_members(&mut self, c: ClassId) {
        let members = self.units[c].ast.members.clone();
        for m in &members {
            let ast::Member::Var(v) = m else { continue };
            if let Err(d) = self.declare_member(c, v) {
                self.report(c, d);
                // Keep going with a placeholder so later uses don't cascade.
                self.program.classes[c].members.push(Member {
                    name: v.name.clone(),
                    ty: Type::Other("error".into()),
                    value: None,
                    export: false,
                    onready: false,
                    pos: v.pos,
                });
            }
            self.units[c].member_ready.push(true);
        }
    }

    fn declare_member(&mut self, c: ClassId, v: &ast::VarDecl) -> R<()> {
        if v.is_static {
            return not_on_ds(v.pos, "a static variable");
        }
        self.check_new_name(c, &v.name, v.pos)?;
        let mut export = false;
        let mut onready = false;
        for a in &v.annotations {
            match a.name.as_str() {
                "onready" => onready = true,
                "export_group" | "export_subgroup" | "export_category" => {}
                "export_tool_button" | "export_storage" | "export_custom" => {
                    return not_on_ds(a.pos, format!("@{}", a.name))
                }
                name if name.starts_with("export") => export = true,
                other => return err(a.pos, format!("@{other} can't be used on a variable")),
            }
        }
        let mut ctx = Ctx::new(c, Type::Void);
        ctx.in_initializer = true;
        ctx.onready = onready;
        let (ty, value) = match (&v.ty, &v.value) {
            (DeclType::Untyped, _) => {
                return err(
                    v.pos,
                    format!(
                        "'{}' needs a type, such as 'var {}: int = ...' or 'var {} := ...'; \
                         untyped code is not supported (see docs/decisions.md)",
                        v.name, v.name, v.name
                    ),
                )
            }
            (DeclType::Explicit(tr), value) => {
                let ty = self.resolve_type(c, tr)?;
                let value = match value {
                    Some(e) => {
                        let t = self.expr(&mut ctx, e)?;
                        Some(self.coerce(t, &ty, &format!("'{}'", v.name))?)
                    }
                    None => None,
                };
                (ty, value)
            }
            (DeclType::Inferred, Some(e)) => {
                let t = self.expr(&mut ctx, e)?;
                (self.inferred(t.ty.clone(), &v.name, v.pos)?, Some(t))
            }
            (DeclType::Inferred, None) => unreachable!("the parser requires a value"),
        };
        self.storable(&ty, v.pos, &format!("'{}'", v.name))?;
        if export {
            if !matches!(
                ty,
                Type::Bool | Type::Int | Type::Float | Type::Vector2 | Type::Enum(_)
            ) {
                return not_on_ds(v.pos, format!("exporting a {}", type_name(&ty, self)));
            }
            if let Some(val) = &value {
                if !matches!(val.kind, TExprKind::Const(_)) {
                    return err(
                        val.pos,
                        "an exported variable's default must be known when compiling",
                    );
                }
            }
        }
        if !ctx.locals.is_empty() {
            return not_on_ds(v.pos, "a member initializer that declares variables");
        }
        self.program.classes[c].members.push(Member {
            name: v.name.clone(),
            ty,
            value,
            export,
            onready,
            pos: v.pos,
        });
        Ok(())
    }

    /// The type of `var x := value`: Godot can't infer from `null`.
    fn inferred(&self, ty: Type, name: &str, pos: Pos) -> R<Type> {
        match ty {
            Type::Nil | Type::Void => err(
                pos,
                format!("can't infer the type of '{name}' from this value; write its type"),
            ),
            ty => Ok(ty),
        }
    }

    /// Whether a variable, parameter or return value can hold this type
    /// on the DS.
    fn storable(&self, ty: &Type, pos: Pos, what: &str) -> R<()> {
        match ty {
            Type::Bool | Type::Int | Type::Float | Type::Vector2 | Type::Enum(_) => Ok(()),
            Type::Object(ObjType::Script(_)) => Ok(()),
            Type::Object(ObjType::Native(n)) if self.api.inherits(n, "Node") => Ok(()),
            Type::String | Type::StringName => not_on_ds(pos, format!("{what}: a String variable")),
            other => not_on_ds(pos, format!("{what}: the type {}", type_name(other, self))),
        }
    }

    // -----------------------------------------------------------------
    // Pass 4: bodies

    fn check_bodies(&mut self, c: ClassId) {
        let members = self.units[c].ast.members.clone();
        let mut index = 0;
        for m in &members {
            let ast::Member::Func(f) = m else { continue };
            let method_index = index;
            index += 1;
            match self.check_method(c, method_index, f) {
                Ok((locals, body)) => {
                    let method = &mut self.program.classes[c].methods[method_index];
                    method.locals = locals;
                    method.body = body;
                }
                Err(d) => self.report(c, d),
            }
        }
    }

    fn check_method(
        &mut self,
        c: ClassId,
        index: usize,
        f: &ast::FuncDecl,
    ) -> R<(Vec<Local>, Vec<TStmt>)> {
        let sig = self.program.classes[c].methods[index].clone();
        let mut ctx = Ctx::new(c, sig.ret.clone());
        for l in &sig.locals[..sig.params] {
            ctx.declare(&l.name, l.ty.clone(), l.pos)?;
        }
        let body = self.block(&mut ctx, &f.body)?;
        if sig.ret != Type::Void && !always_returns(&body) {
            return err(
                f.pos,
                format!("not every path through '{}' returns a value", f.name),
            );
        }
        Ok((ctx.locals, body))
    }

    fn block(&mut self, ctx: &mut Ctx, stmts: &[Stmt]) -> R<Vec<TStmt>> {
        ctx.scopes.push(Vec::new());
        let mut out = Vec::new();
        let mut result = Ok(());
        for s in stmts {
            match self.stmt(ctx, s) {
                Ok(Some(t)) => out.push(t),
                Ok(None) => {}
                Err(d) => {
                    result = Err(d);
                    break;
                }
            }
        }
        ctx.scopes.pop();
        result.map(|_| out)
    }

    fn stmt(&mut self, ctx: &mut Ctx, s: &Stmt) -> R<Option<TStmt>> {
        let pos = s.pos;
        let kind = match &s.kind {
            StmtKind::Expr(e) => {
                let t = self.expr(ctx, e)?;
                if !matches!(
                    t.kind,
                    TExprKind::Call { .. }
                        | TExprKind::NativeCall { .. }
                        | TExprKind::Print(_)
                        | TExprKind::Utility { .. }
                        | TExprKind::Singleton { .. }
                        | TExprKind::BuiltinCall { .. }
                ) {
                    return err(e.pos, "this expression does nothing on its own");
                }
                TStmtKind::Expr(t)
            }
            StmtKind::Var(v) => {
                if let Some(a) = v.annotations.first() {
                    return err(
                        a.pos,
                        format!("@{} can't be used on a local variable", a.name),
                    );
                }
                let (ty, value) = match (&v.ty, &v.value) {
                    (DeclType::Untyped, _) => {
                        return err(
                            v.pos,
                            format!(
                                "'{}' needs a type, such as 'var {}: int = ...' or 'var {} := \
                                 ...'; untyped code is not supported (see docs/decisions.md)",
                                v.name, v.name, v.name
                            ),
                        )
                    }
                    (DeclType::Explicit(tr), value) => {
                        let ty = self.resolve_type(ctx.class, tr)?;
                        let value = match value {
                            Some(e) => {
                                let t = self.expr(ctx, e)?;
                                Some(self.coerce(t, &ty, &format!("'{}'", v.name))?)
                            }
                            None => None,
                        };
                        (ty, value)
                    }
                    (DeclType::Inferred, Some(e)) => {
                        let t = self.expr(ctx, e)?;
                        (self.inferred(t.ty.clone(), &v.name, v.pos)?, Some(t))
                    }
                    (DeclType::Inferred, None) => unreachable!("the parser requires a value"),
                };
                self.storable(&ty, v.pos, &format!("'{}'", v.name))?;
                // Declared after its value is checked: `var x := x` refers
                // to an outer x.
                let local = ctx.declare(&v.name, ty, v.pos)?;
                TStmtKind::Local { local, value }
            }
            StmtKind::Const(k) => {
                let (ty, value) = self.const_value(ctx, &k.name, &k.ty, &k.value, k.pos)?;
                if ctx.scopes.last().unwrap().iter().any(|(n, _)| n == &k.name) {
                    return err(
                        k.pos,
                        format!("'{}' is already declared in this block", k.name),
                    );
                }
                let e = konst(value, ty, k.pos);
                ctx.scopes
                    .last_mut()
                    .unwrap()
                    .push((k.name.clone(), Scoped::Const(e)));
                return Ok(None);
            }
            StmtKind::Assign { target, op, value } => self.assign(ctx, target, *op, value)?,
            StmtKind::If {
                branches,
                else_block,
            } => {
                let mut out = Vec::new();
                for (cond, body) in branches {
                    let cond = self.expr(ctx, cond)?;
                    let cond = self.truthy(cond)?;
                    out.push((cond, self.block(ctx, body)?));
                }
                let else_block = match else_block {
                    Some(b) => Some(self.block(ctx, b)?),
                    None => None,
                };
                TStmtKind::If {
                    branches: out,
                    else_block,
                }
            }
            StmtKind::While { cond, body } => {
                let cond = self.expr(ctx, cond)?;
                let cond = self.truthy(cond)?;
                ctx.loops += 1;
                let body = self.block(ctx, body);
                ctx.loops -= 1;
                TStmtKind::While { cond, body: body? }
            }
            StmtKind::For {
                var,
                var_type,
                iter,
                body,
            } => self.for_loop(ctx, var, var_type.as_ref(), iter, body)?,
            StmtKind::Match { subject, arms } => self.match_stmt(ctx, subject, arms)?,
            StmtKind::Return(value) => {
                let ret = ctx.ret.clone();
                if ctx.in_initializer {
                    return err(pos, "'return' outside a function");
                }
                match (value, &ret) {
                    (None, Type::Void) => TStmtKind::Return(None),
                    (None, _) => {
                        return err(
                            pos,
                            format!("this function must return a {}", type_name(&ret, self)),
                        )
                    }
                    (Some(e), Type::Void) => {
                        return err(
                            e.pos,
                            "this function returns void, so it can't return a value",
                        )
                    }
                    (Some(e), ret) => {
                        let t = self.expr(ctx, e)?;
                        TStmtKind::Return(Some(self.coerce(t, ret, "the return value")?))
                    }
                }
            }
            StmtKind::Break | StmtKind::Continue if ctx.loops == 0 => {
                return err(pos, "'break' and 'continue' only work inside a loop");
            }
            StmtKind::Break => TStmtKind::Break,
            StmtKind::Continue => TStmtKind::Continue,
            StmtKind::Pass => TStmtKind::Pass,
            StmtKind::Breakpoint => return Ok(None),
            StmtKind::Assert { cond, message } => {
                // Godot leaves asserts out of release builds; so does gd2nds,
                // after checking them.
                let c = self.expr(ctx, cond)?;
                self.truthy(c)?;
                if let Some(m) = message {
                    self.expr(ctx, m)?;
                }
                return Ok(None);
            }
        };
        Ok(Some(TStmt { kind, pos }))
    }

    fn assign(
        &mut self,
        ctx: &mut Ctx,
        target: &Expr,
        op: Option<BinOp>,
        value: &Expr,
    ) -> R<TStmtKind> {
        let (place, place_ty) = self.place(ctx, target)?;
        let rhs = self.expr(ctx, value)?;
        match op {
            None => {
                let value = self.coerce(rhs, &place_ty, "the assignment")?;
                Ok(TStmtKind::Assign {
                    place,
                    place_ty,
                    op: None,
                    value,
                })
            }
            Some(op) => {
                // Type `place op value` as if the place were read.
                let lhs = TExpr {
                    kind: TExprKind::Const(ConstValue::Nil),
                    ty: place_ty.clone(),
                    pos: target.pos,
                };
                let combined = self.binary(op, lhs, rhs, target.pos)?;
                let TExprKind::Binary(_, _, rhs) = combined.kind else {
                    unreachable!()
                };
                // The result must fit back into the place.
                let probe = TExpr {
                    kind: TExprKind::Const(ConstValue::Nil),
                    ty: combined.ty.clone(),
                    pos: target.pos,
                };
                self.coerce(probe, &place_ty, "the assignment")?;
                Ok(TStmtKind::Assign {
                    place,
                    place_ty,
                    op: Some((op, combined.ty)),
                    value: *rhs,
                })
            }
        }
    }

    /// Resolve an assignment target.
    fn place(&mut self, ctx: &mut Ctx, target: &Expr) -> R<(Place, Type)> {
        let pos = target.pos;
        match &target.kind {
            ExprKind::Ident(name) => {
                if let Some(scoped) = ctx.find(name) {
                    return match scoped.clone() {
                        Scoped::Local(i) => Ok((Place::Local(i), ctx.locals[i].ty.clone())),
                        Scoped::Const(_) => err(pos, format!("'{name}' is a constant")),
                    };
                }
                let object = self_expr(ctx.class, pos);
                self.object_place(object, name, pos)
            }
            ExprKind::Attr(object, name) => {
                let obj = self.expr(ctx, object)?;
                match &obj.ty {
                    Type::Object(_) => self.object_place(obj, name, pos),
                    Type::Vector2 => {
                        if name != "x" && name != "y" {
                            return err(pos, format!("Vector2 has no field '{name}'"));
                        }
                        let (base, base_ty) = self.place(ctx, object)?;
                        Ok((
                            Place::Field {
                                base: Box::new(base),
                                base_ty,
                                name: name.clone(),
                            },
                            Type::Float,
                        ))
                    }
                    other => err(
                        pos,
                        format!(
                            "a {} has no field '{name}' to assign",
                            type_name(other, self)
                        ),
                    ),
                }
            }
            ExprKind::Index(..) => not_on_ds(pos, "assigning to an index"),
            _ => err(pos, "this can't be assigned to"),
        }
    }

    /// An assignable member or property of an object.
    fn object_place(&mut self, object: TExpr, name: &str, pos: Pos) -> R<(Place, Type)> {
        let Type::Object(ot) = object.ty.clone() else {
            unreachable!()
        };
        let native = match &ot {
            ObjType::Script(c) => {
                for cls in self.class_chain(*c) {
                    if let Some(i) = self.program.classes[cls]
                        .members
                        .iter()
                        .position(|m| m.name == name)
                    {
                        let ty = self.program.classes[cls].members[i].ty.clone();
                        return Ok((
                            Place::Member {
                                object: Box::new(object),
                                class: cls,
                                index: i,
                            },
                            ty,
                        ));
                    }
                    if self.program.classes[cls]
                        .consts
                        .iter()
                        .any(|k| k.name == name)
                    {
                        return err(pos, format!("'{name}' is a constant"));
                    }
                }
                self.program.classes[*c].native_base.clone()
            }
            ObjType::Native(n) => n.clone(),
        };
        match self.api.find_property(&native, name) {
            Some((owner, prop)) => {
                let Some(binding) = bindings::prop(&owner.name, name) else {
                    return not_on_ds(pos, format!("the property {}.{name}", owner.name));
                };
                if binding.set.is_none() || !prop.has_setter {
                    return not_on_ds(pos, format!("setting {}.{name}", owner.name));
                }
                let ty = self.api_type(&prop.ty);
                Ok((
                    Place::NativeProp {
                        object: Box::new(object),
                        class: owner.name.clone(),
                        name: name.to_string(),
                    },
                    ty,
                ))
            }
            None => err(pos, format!("'{name}' is not declared")),
        }
    }

    fn for_loop(
        &mut self,
        ctx: &mut Ctx,
        var: &ast::Name,
        var_type: Option<&ast::TypeRef>,
        iter: &Expr,
        body: &[Stmt],
    ) -> R<TStmtKind> {
        if let Some(tr) = var_type {
            let ty = self.resolve_type(ctx.class, tr)?;
            if ty != Type::Int {
                return not_on_ds(tr.pos, "a for loop over anything but ints");
            }
        }
        let int = |e: TExpr, me: &mut Self| -> R<TExpr> {
            if !e.ty.is_int_like() {
                return not_on_ds(e.pos, format!("a range of {}", type_name(&e.ty, me)));
            }
            Ok(e)
        };
        let one = konst(ConstValue::Int(1), Type::Int, iter.pos);
        let zero = konst(ConstValue::Int(0), Type::Int, iter.pos);
        let (start, end, step) = match &iter.kind {
            ExprKind::Call { callee, args }
                if matches!(&callee.kind, ExprKind::Ident(n) if n == "range")
                    && ctx.find("range").is_none() =>
            {
                let mut a = Vec::new();
                for arg in args {
                    let t = self.expr(ctx, arg)?;
                    a.push(int(t, self)?);
                }
                match a.len() {
                    1 => (zero, a.remove(0), one),
                    2 => {
                        let end = a.remove(1);
                        (a.remove(0), end, one)
                    }
                    3 => {
                        let step = a.remove(2);
                        if matches!(step.kind, TExprKind::Const(ConstValue::Int(0))) {
                            return err(step.pos, "range() can't step by 0");
                        }
                        let end = a.remove(1);
                        (a.remove(0), end, step)
                    }
                    _ => return err(iter.pos, "range() takes 1 to 3 arguments"),
                }
            }
            _ => {
                let t = self.expr(ctx, iter)?;
                if t.ty.is_int_like() {
                    (zero, t, one)
                } else {
                    return not_on_ds(
                        iter.pos,
                        format!("a for loop over a {}", type_name(&t.ty, self)),
                    );
                }
            }
        };
        ctx.scopes.push(Vec::new());
        let result = (|| {
            let var = ctx.declare(&var.name, Type::Int, var.pos)?;
            ctx.loops += 1;
            let body = self.block(ctx, body);
            ctx.loops -= 1;
            Ok(TStmtKind::ForRange {
                var,
                start,
                end,
                step,
                body: body?,
            })
        })();
        ctx.scopes.pop();
        result
    }

    fn match_stmt(
        &mut self,
        ctx: &mut Ctx,
        subject: &Expr,
        arms: &[ast::MatchArm],
    ) -> R<TStmtKind> {
        let subject = self.expr(ctx, subject)?;
        if !matches!(
            subject.ty,
            Type::Int | Type::Enum(_) | Type::Bool | Type::Float | Type::Vector2
        ) {
            return not_on_ds(
                subject.pos,
                format!("matching on a {}", type_name(&subject.ty, self)),
            );
        }
        let mut out = Vec::new();
        for arm in arms {
            ctx.scopes.push(Vec::new());
            let result = (|| {
                let mut patterns = Vec::new();
                for p in &arm.patterns {
                    patterns.push(match p {
                        ast::Pattern::Wildcard(_) => TPattern::Wildcard,
                        ast::Pattern::Bind(n) => {
                            if arm.patterns.len() > 1 {
                                return err(n.pos, "a 'var' pattern must be the only pattern");
                            }
                            TPattern::Bind(ctx.declare(&n.name, subject.ty.clone(), n.pos)?)
                        }
                        ast::Pattern::Value(e) => {
                            let t = self.expr(ctx, e)?;
                            if !matches!(t.kind, TExprKind::Const(_)) {
                                return err(e.pos, "a pattern must be a constant");
                            }
                            TPattern::Value(self.coerce(t, &subject.ty, "the pattern")?)
                        }
                    });
                }
                let guard = match &arm.guard {
                    Some(g) => {
                        let t = self.expr(ctx, g)?;
                        Some(self.truthy(t)?)
                    }
                    None => None,
                };
                let body = self.block(ctx, &arm.body)?;
                Ok(TArm {
                    patterns,
                    guard,
                    body,
                    pos: arm.pos,
                })
            })();
            ctx.scopes.pop();
            out.push(result?);
        }
        Ok(TStmtKind::Match { subject, arms: out })
    }

    // -----------------------------------------------------------------
    // Types

    fn resolve_type(&self, c: ClassId, tr: &ast::TypeRef) -> R<Type> {
        if !tr.args.is_empty() {
            return not_on_ds(tr.pos, format!("the type {}[...]", tr.name));
        }
        let name = tr.name.as_str();
        // Enums: `State`, `Player.State`, `Node.ProcessMode`.
        if let Some((owner, inner)) = name.split_once('.') {
            if let Some(&cls) = self.by_class_name.get(owner) {
                if self.find_enum(cls, inner).is_some() {
                    return Ok(Type::Enum(name.to_string()));
                }
            }
            if let Some(class) = self.api.classes.get(owner) {
                if class.enums.contains_key(inner) {
                    return Ok(Type::Enum(name.to_string()));
                }
            }
            return err(tr.pos, format!("unknown type '{name}'"));
        }
        if self.find_enum(c, name).is_some() {
            return Ok(Type::Enum(format!(
                "{}.{name}",
                self.program.classes[c].class_name.as_deref().unwrap_or("")
            )));
        }
        Ok(match name {
            "void" => Type::Void,
            "bool" => Type::Bool,
            "int" => Type::Int,
            "float" => Type::Float,
            "String" => Type::String,
            "StringName" => Type::StringName,
            "Vector2" => Type::Vector2,
            "Variant" => {
                return err(
                    tr.pos,
                    "Variant is not supported; untyped code is a compile error for now (see \
                     docs/decisions.md)",
                )
            }
            _ => {
                if let Some(&cls) = self.by_class_name.get(name) {
                    Type::Object(ObjType::Script(cls))
                } else if self.api.classes.contains_key(name) {
                    Type::Object(ObjType::Native(name.to_string()))
                } else if self.api.builtins.contains_key(name) {
                    Type::Other(name.to_string())
                } else if self.api.global_enums.contains_key(name) {
                    Type::Enum(name.to_string())
                } else {
                    return err(tr.pos, format!("unknown type '{name}'"));
                }
            }
        })
    }

    /// A named enum of class `c` or a class it extends.
    fn find_enum(&self, c: ClassId, name: &str) -> Option<Vec<(String, i64)>> {
        self.class_chain(c)
            .into_iter()
            .find_map(|cls| self.units[cls].enums.get(name).cloned())
    }

    /// A type named in the Godot API.
    fn api_type(&self, name: &str) -> Type {
        match name {
            "bool" => Type::Bool,
            "int" => Type::Int,
            "float" => Type::Float,
            "String" => Type::String,
            "StringName" => Type::StringName,
            "Vector2" => Type::Vector2,
            "Nil" | "void" | "" => Type::Void,
            n if n.starts_with("enum::") || n.starts_with("bitfield::") => {
                Type::Enum(n.split_once("::").unwrap().1.to_string())
            }
            n if self.api.classes.contains_key(n) => Type::Object(ObjType::Native(n.to_string())),
            n => Type::Other(n.to_string()),
        }
    }

    /// The nearest Godot class of an object type.
    fn native_of(&self, ot: &ObjType) -> String {
        match ot {
            ObjType::Native(n) => n.clone(),
            ObjType::Script(c) => self.program.classes[*c].native_base.clone(),
        }
    }

    fn obj_inherits(&self, a: &ObjType, b: &ObjType) -> bool {
        match (a, b) {
            (ObjType::Script(x), ObjType::Script(y)) => self.is_subclass(*x, *y),
            (ObjType::Script(x), ObjType::Native(n)) => {
                self.api.inherits(&self.program.classes[*x].native_base, n)
            }
            (ObjType::Native(_), ObjType::Script(_)) => false,
            (ObjType::Native(x), ObjType::Native(y)) => self.api.inherits(x, y),
        }
    }

    /// Convert `e` to type `to` where GDScript would, or explain why not.
    fn coerce(&self, e: TExpr, to: &Type, what: &str) -> R<TExpr> {
        if &e.ty == to {
            return Ok(e);
        }
        let pos = e.pos;
        let relabel = |mut e: TExpr| {
            e.ty = to.clone();
            Ok(e)
        };
        match (&e.ty, to) {
            (Type::Int, Type::Float) => match e.kind {
                TExprKind::Const(ConstValue::Int(n)) => {
                    Ok(konst(ConstValue::Float(n as f64), Type::Float, pos))
                }
                _ => Ok(convert(e, Type::Float)),
            },
            // Godot allows these with a warning; the value is truncated.
            (Type::Float, Type::Int) | (Type::Float, Type::Enum(_)) => match e.kind {
                TExprKind::Const(ConstValue::Float(n)) => {
                    Ok(konst(ConstValue::Int(n.trunc() as i64), to.clone(), pos))
                }
                _ => Ok(convert(e, to.clone())),
            },
            (Type::Int, Type::Enum(_))
            | (Type::Enum(_), Type::Int)
            | (Type::Enum(_), Type::Enum(_)) => relabel(e),
            (Type::String, Type::StringName) => relabel(e),
            (Type::Nil, Type::Object(_)) => relabel(e),
            (Type::Object(a), Type::Object(b)) => {
                if self.obj_inherits(a, b) {
                    relabel(e)
                } else if self.obj_inherits(b, a) {
                    // A downcast, which Godot allows statically.
                    Ok(convert(e, to.clone()))
                } else {
                    err(
                        pos,
                        format!(
                            "{what} expects a {}, but this is a {}",
                            type_name(to, self),
                            type_name(&e.ty, self)
                        ),
                    )
                }
            }
            _ => err(
                pos,
                format!(
                    "{what} expects a {}, but this is a {}",
                    type_name(to, self),
                    type_name(&e.ty, self)
                ),
            ),
        }
    }

    /// A condition: bools as they are; numbers and objects compared with
    /// zero or null, as Godot does.
    fn truthy(&self, e: TExpr) -> R<TExpr> {
        match &e.ty {
            Type::Bool => Ok(e),
            Type::Int | Type::Float | Type::Enum(_) | Type::Object(_) | Type::Vector2 => {
                Ok(convert(e, Type::Bool))
            }
            other => not_on_ds(
                e.pos,
                format!("using a {} as a condition", type_name(other, self)),
            ),
        }
    }

    // -----------------------------------------------------------------
    // Expressions

    fn expr(&mut self, ctx: &mut Ctx, e: &Expr) -> R<TExpr> {
        let pos = e.pos;
        match &e.kind {
            ExprKind::Int(n) => {
                if *n < i32::MIN as i64 || *n > i32::MAX as i64 {
                    return err(
                        pos,
                        format!("{n} doesn't fit in an int, which is 32 bits on the DS"),
                    );
                }
                Ok(konst(ConstValue::Int(*n), Type::Int, pos))
            }
            ExprKind::Float(n) => {
                if n.abs() >= 524288.0 {
                    return err(
                        pos,
                        format!("{n} is too large for a float on the DS (at most 524287.999)"),
                    );
                }
                Ok(konst(ConstValue::Float(*n), Type::Float, pos))
            }
            ExprKind::Str(s) => Ok(konst(ConstValue::String(s.clone()), Type::String, pos)),
            ExprKind::StringName(s) => {
                Ok(konst(ConstValue::String(s.clone()), Type::StringName, pos))
            }
            ExprKind::Bool(b) => Ok(konst(ConstValue::Bool(*b), Type::Bool, pos)),
            ExprKind::Null => Ok(konst(ConstValue::Nil, Type::Nil, pos)),
            ExprKind::NodePath(_) => not_on_ds(pos, "a NodePath value"),
            ExprKind::SelfRef => {
                if ctx.in_initializer && !ctx.onready {
                    return err(pos, "'self' can't be used in a member's initial value");
                }
                Ok(self_expr(ctx.class, pos))
            }
            ExprKind::Ident(name) => match self.name(ctx, name, pos)? {
                Resolved::Value(t) => Ok(t),
                _ => err(pos, format!("'{name}' is a type, not a value")),
            },
            ExprKind::GetNode(path) => self.get_node(ctx, self_expr(ctx.class, pos), path, pos),
            ExprKind::UniqueNode(path) => {
                self.get_node(ctx, self_expr(ctx.class, pos), &format!("%{path}"), pos)
            }
            ExprKind::Array(_) => not_on_ds(pos, "an Array"),
            ExprKind::Dict(_) => not_on_ds(pos, "a Dictionary"),
            ExprKind::Unary(op, operand) => {
                let x = self.expr(ctx, operand)?;
                self.unary(*op, x, pos)
            }
            ExprKind::Binary(op, l, r) => {
                let l = self.expr(ctx, l)?;
                let r = self.expr(ctx, r)?;
                self.binary(*op, l, r, pos)
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                let cond = self.expr(ctx, cond)?;
                let cond = self.truthy(cond)?;
                let a = self.expr(ctx, then)?;
                let b = self.expr(ctx, otherwise)?;
                let ty = self.unify(&a.ty, &b.ty).ok_or_else(|| {
                    Diagnostic::new(
                        pos,
                        format!(
                            "the two values have different types: {} and {}",
                            type_name(&a.ty, self),
                            type_name(&b.ty, self)
                        ),
                    )
                })?;
                let a = self.coerce(a, &ty, "the conditional")?;
                let b = self.coerce(b, &ty, "the conditional")?;
                Ok(TExpr {
                    kind: TExprKind::Ternary {
                        cond: Box::new(cond),
                        then: Box::new(a),
                        otherwise: Box::new(b),
                    },
                    ty,
                    pos,
                })
            }
            ExprKind::Call { callee, args } => self.call(ctx, callee, args, pos),
            ExprKind::Attr(object, name) => self.attr(ctx, object, name, pos),
            ExprKind::Index(..) => not_on_ds(pos, "indexing with []"),
            ExprKind::Is { value, ty, negated } => {
                let v = self.expr(ctx, value)?;
                let Type::Object(_) = v.ty else {
                    return not_on_ds(pos, "'is' on a value that isn't an object");
                };
                let Type::Object(class) = self.resolve_type(ctx.class, ty)? else {
                    return not_on_ds(ty.pos, format!("'is {}'", ty.name));
                };
                if let ObjType::Native(n) = &class {
                    if bindings::is_type(n).is_none() {
                        return not_on_ds(ty.pos, format!("'is {n}'"));
                    }
                }
                let is = TExpr {
                    kind: TExprKind::Is {
                        value: Box::new(v),
                        class,
                    },
                    ty: Type::Bool,
                    pos,
                };
                if *negated {
                    self.unary(UnaryOp::Not, is, pos)
                } else {
                    Ok(is)
                }
            }
            ExprKind::As(value, ty) => {
                let v = self.expr(ctx, value)?;
                let to = self.resolve_type(ctx.class, ty)?;
                match (&v.ty, &to) {
                    (Type::Object(_), Type::Object(_)) => self.coerce(v, &to, "'as'"),
                    (a, b) if a.is_numeric() && b.is_numeric() => self.coerce(v, &to, "'as'"),
                    _ => not_on_ds(pos, format!("'as {}' on this value", ty.name)),
                }
            }
            ExprKind::Preload(_) => not_on_ds(pos, "preload()"),
        }
    }

    /// The type both branches of a conditional can take.
    fn unify(&self, a: &Type, b: &Type) -> Option<Type> {
        if a == b {
            return Some(a.clone());
        }
        match (a, b) {
            (x, y) if x.is_numeric() && y.is_numeric() => {
                if matches!(x, Type::Float) || matches!(y, Type::Float) {
                    Some(Type::Float)
                } else {
                    Some(Type::Int)
                }
            }
            (Type::Nil, o @ Type::Object(_)) | (o @ Type::Object(_), Type::Nil) => Some(o.clone()),
            (Type::Object(x), Type::Object(y)) => {
                if self.obj_inherits(x, y) {
                    Some(b.clone())
                } else if self.obj_inherits(y, x) {
                    Some(a.clone())
                } else {
                    Some(Type::Object(ObjType::Native(
                        self.api
                            .common_ancestor(&self.native_of(x), &self.native_of(y)),
                    )))
                }
            }
            _ => None,
        }
    }

    fn unary(&self, op: UnaryOp, x: TExpr, pos: Pos) -> R<TExpr> {
        let ty = match (op, &x.ty) {
            (UnaryOp::Not, _) => {
                let x = self.truthy(x)?;
                if let TExprKind::Const(ConstValue::Bool(b)) = x.kind {
                    return Ok(konst(ConstValue::Bool(!b), Type::Bool, pos));
                }
                return Ok(TExpr {
                    kind: TExprKind::Unary(op, Box::new(x)),
                    ty: Type::Bool,
                    pos,
                });
            }
            (UnaryOp::Neg | UnaryOp::Plus, Type::Int | Type::Float | Type::Vector2) => x.ty.clone(),
            (UnaryOp::Neg | UnaryOp::Plus, Type::Enum(_)) => Type::Int,
            (UnaryOp::BitNot, Type::Int | Type::Enum(_)) => Type::Int,
            (_, other) => {
                return err(
                    pos,
                    format!("this operator doesn't work on a {}", type_name(other, self)),
                )
            }
        };
        if op == UnaryOp::Plus {
            return Ok(TExpr { ty, ..x });
        }
        if let TExprKind::Const(v) = &x.kind {
            let folded = match (op, v) {
                (UnaryOp::Neg, ConstValue::Int(n)) => Some(ConstValue::Int(n.wrapping_neg())),
                (UnaryOp::Neg, ConstValue::Float(n)) => Some(ConstValue::Float(-n)),
                (UnaryOp::Neg, ConstValue::Vector2(a, b)) => Some(ConstValue::Vector2(-a, -b)),
                (UnaryOp::BitNot, ConstValue::Int(n)) => Some(ConstValue::Int(!n)),
                _ => None,
            };
            if let Some(v) = folded {
                return Ok(konst(v, ty, pos));
            }
        }
        Ok(TExpr {
            kind: TExprKind::Unary(op, Box::new(x)),
            ty,
            pos,
        })
    }

    /// Type a binary operation, converting operands so both sides of an
    /// arithmetic operator have the same representation, and folding
    /// constants.
    fn binary(&self, op: BinOp, l: TExpr, r: TExpr, pos: Pos) -> R<TExpr> {
        use BinOp::*;
        let make = |op, l: TExpr, r: TExpr, ty: Type| -> TExpr {
            if let Some(v) = fold(op, &l, &r) {
                return konst(v, ty, pos);
            }
            TExpr {
                kind: TExprKind::Binary(op, Box::new(l), Box::new(r)),
                ty,
                pos,
            }
        };
        let bad = |me: &Self, l: &TExpr, r: &TExpr| -> R<TExpr> {
            err(
                pos,
                format!(
                    "'{}' doesn't work on a {} and a {}",
                    op.symbol(),
                    type_name(&l.ty, me),
                    type_name(&r.ty, me)
                ),
            )
        };
        // Enums take part as ints.
        let as_int = |e: TExpr| {
            if let Type::Enum(_) = e.ty {
                TExpr { ty: Type::Int, ..e }
            } else {
                e
            }
        };
        let (l, r) = (as_int(l), as_int(r));
        match op {
            And | Or => {
                let l = self.truthy(l)?;
                let r = self.truthy(r)?;
                return Ok(make(op, l, r, Type::Bool));
            }
            In | NotIn => return not_on_ds(pos, format!("'{}'", op.symbol())),
            _ => {}
        }
        let cmp = matches!(op, Eq | Ne | Lt | Le | Gt | Ge);
        match (&l.ty, &r.ty) {
            (Type::Int, Type::Int) => {
                if op == Pow {
                    if let TExprKind::Const(ConstValue::Int(n)) = r.kind {
                        if n < 0 {
                            return not_on_ds(pos, "an int raised to a negative power");
                        }
                    }
                }
                let ty = if cmp { Type::Bool } else { Type::Int };
                Ok(make(op, l, r, ty))
            }
            (a, b) if a.is_numeric() && b.is_numeric() => {
                // One side is a float: the other becomes one too.
                if matches!(op, Shl | Shr | BitAnd | BitOr | BitXor) {
                    return bad(self, &l, &r);
                }
                if op == Pow {
                    return not_on_ds(pos, "'**' on floats");
                }
                let l = self.coerce(l, &Type::Float, "")?;
                let r = self.coerce(r, &Type::Float, "")?;
                let ty = if cmp { Type::Bool } else { Type::Float };
                Ok(make(op, l, r, ty))
            }
            (Type::Vector2, Type::Vector2) => match op {
                Add | Sub | Mul | Div => Ok(make(op, l, r, Type::Vector2)),
                Eq | Ne => Ok(make(op, l, r, Type::Bool)),
                Lt | Le | Gt | Ge => not_on_ds(pos, "comparing Vector2s with '<' or '>'"),
                _ => bad(self, &l, &r),
            },
            (Type::Vector2, n) if n.is_numeric() && matches!(op, Mul | Div) => {
                let r = self.coerce(r, &Type::Float, "")?;
                Ok(make(op, l, r, Type::Vector2))
            }
            (n, Type::Vector2) if n.is_numeric() && op == Mul => {
                let l = self.coerce(l, &Type::Float, "")?;
                Ok(make(op, l, r, Type::Vector2))
            }
            (Type::Bool, Type::Bool) if matches!(op, Eq | Ne) => Ok(make(op, l, r, Type::Bool)),
            (Type::Object(_) | Type::Nil, Type::Object(_) | Type::Nil) if matches!(op, Eq | Ne) => {
                Ok(make(op, l, r, Type::Bool))
            }
            (Type::String, _) | (_, Type::String) => not_on_ds(pos, "an operator on Strings"),
            _ => bad(self, &l, &r),
        }
    }

    /// Resolve a bare name: locals, then the class and its bases, then
    /// the Godot class the script extends, then globals.
    fn name(&mut self, ctx: &mut Ctx, name: &str, pos: Pos) -> R<Resolved> {
        if let Some(scoped) = ctx.find(name) {
            return Ok(Resolved::Value(match scoped.clone() {
                Scoped::Local(i) => TExpr {
                    kind: TExprKind::Local(i),
                    ty: ctx.locals[i].ty.clone(),
                    pos,
                },
                Scoped::Const(mut e) => {
                    e.pos = pos;
                    e
                }
            }));
        }
        for cls in self.class_chain(ctx.class) {
            let k = &self.program.classes[cls];
            if let Some(i) = k.members.iter().position(|m| m.name == name) {
                if cls == ctx.class
                    && ctx.in_initializer
                    && !self.units[cls]
                        .member_ready
                        .get(i)
                        .copied()
                        .unwrap_or(false)
                {
                    return err(pos, format!("'{name}' is declared after this"));
                }
                if ctx.in_initializer && !ctx.onready {
                    return err(
                        pos,
                        format!(
                            "a member's initial value can't use another member ('{name}'); \
                             use @onready or set it in _ready()"
                        ),
                    );
                }
                return Ok(Resolved::Value(TExpr {
                    kind: TExprKind::Member {
                        object: Box::new(self_expr(ctx.class, pos)),
                        class: cls,
                        index: i,
                    },
                    ty: k.members[i].ty.clone(),
                    pos,
                }));
            }
            if let Some(kc) = k.consts.iter().find(|x| x.name == name) {
                return Ok(Resolved::Value(konst(kc.value.clone(), kc.ty.clone(), pos)));
            }
            if let Some(values) = self.units[cls].enums.get(name) {
                let full = format!("{}.{name}", k.class_name.as_deref().unwrap_or(""));
                return Ok(Resolved::Enum(full, values.clone()));
            }
            if k.methods.iter().any(|m| m.name == name) {
                return not_on_ds(pos, format!("using the method '{name}' as a value"));
            }
            if k.signals.iter().any(|s| s == name) {
                return not_on_ds(pos, format!("the signal '{name}' as a value"));
            }
        }
        let native = self.program.classes[ctx.class].native_base.clone();
        if let Some((owner, prop)) = self.api.find_property(&native, name) {
            if bindings::prop(&owner.name, name).is_none() {
                return not_on_ds(pos, format!("the property {}.{name}", owner.name));
            }
            if ctx.in_initializer && !ctx.onready {
                return err(
                    pos,
                    format!("a member's initial value can't use '{name}'; use @onready"),
                );
            }
            let ty = self.api_type(&prop.ty);
            return Ok(Resolved::Value(TExpr {
                kind: TExprKind::NativeProp {
                    object: Box::new(self_expr(ctx.class, pos)),
                    class: owner.name.clone(),
                    name: name.to_string(),
                },
                ty,
                pos,
            }));
        }
        if let Some(v) = self.api.find_constant(&native, name) {
            return Ok(Resolved::Value(konst(ConstValue::Int(v), Type::Int, pos)));
        }
        if self.api.find_method(&native, name).is_some() {
            return not_on_ds(pos, format!("using the method '{name}' as a value"));
        }
        self.global(name, pos)
    }

    fn global(&self, name: &str, pos: Pos) -> R<Resolved> {
        let float = |v: f64| {
            Ok(Resolved::Value(konst(
                ConstValue::Float(v),
                Type::Float,
                pos,
            )))
        };
        match name {
            "PI" => return float(std::f64::consts::PI),
            "TAU" => return float(std::f64::consts::TAU),
            "INF" | "NAN" => return not_on_ds(pos, format!("{name} (floats are fixed point)")),
            _ => {}
        }
        if let Some(&c) = self.by_class_name.get(name) {
            return Ok(Resolved::ScriptClass(c));
        }
        if let Some(class) = self.api.singletons.get(name) {
            return Ok(Resolved::Singleton(class.clone()));
        }
        if self.api.classes.contains_key(name) {
            return Ok(Resolved::NativeClass(name.to_string()));
        }
        if self.api.builtins.contains_key(name) {
            return Ok(Resolved::BuiltinType(name.to_string()));
        }
        if let Some(values) = self.api.global_enums.get(name) {
            return Ok(Resolved::Enum(name.to_string(), values.clone()));
        }
        if let Some(&v) = self.api.global_constants.get(name) {
            return Ok(Resolved::Value(konst(ConstValue::Int(v), Type::Int, pos)));
        }
        if self.api.utilities.contains_key(name) || is_gdscript_function(name) {
            return not_on_ds(pos, format!("using the function '{name}' as a value"));
        }
        err(pos, format!("'{name}' is not declared"))
    }

    /// `object.name`, not called.
    fn attr(&mut self, ctx: &mut Ctx, object: &Expr, name: &str, pos: Pos) -> R<TExpr> {
        match self.operand(ctx, object)? {
            Resolved::Value(obj) => self.value_attr(obj, name, pos),
            Resolved::Enum(full, values) => match values.iter().find(|(n, _)| n == name) {
                Some((_, v)) => Ok(konst(ConstValue::Int(*v), Type::Enum(full), pos)),
                None => err(pos, format!("{full} has no value '{name}'")),
            },
            Resolved::BuiltinType(t) => {
                let Some((ty, value)) = self.api.builtins[&t].constants.get(name) else {
                    return err(pos, format!("{t} has no constant '{name}'"));
                };
                match parse_const(ty, value) {
                    Some(v) => Ok(konst(v, self.api_type(ty), pos)),
                    None => not_on_ds(pos, format!("{t}.{name}")),
                }
            }
            Resolved::NativeClass(c) | Resolved::Singleton(c) => {
                if let Some(v) = self.api.find_constant(&c, name) {
                    return Ok(konst(ConstValue::Int(v), Type::Int, pos));
                }
                if let Some(values) = self.api.ancestry(&c).find_map(|k| k.enums.get(name)) {
                    // Only reachable through a further `.VALUE`.
                    let _ = values;
                    return err(pos, format!("{c}.{name} is an enum type, not a value"));
                }
                err(pos, format!("{c} has no constant '{name}'"))
            }
            Resolved::ScriptClass(c) => {
                for cls in self.class_chain(c) {
                    if let Some(k) = self.program.classes[cls]
                        .consts
                        .iter()
                        .find(|k| k.name == name)
                    {
                        return Ok(konst(k.value.clone(), k.ty.clone(), pos));
                    }
                }
                if self.find_enum(c, name).is_some() {
                    return err(pos, format!("'{name}' is an enum type, not a value"));
                }
                err(
                    pos,
                    format!(
                        "{} has no constant '{name}'",
                        self.program.classes[c]
                            .class_name
                            .as_deref()
                            .unwrap_or("the class")
                    ),
                )
            }
        }
    }

    /// The left side of `.`: a value, or a type, enum or singleton.
    fn operand(&mut self, ctx: &mut Ctx, object: &Expr) -> R<Resolved> {
        match &object.kind {
            ExprKind::Ident(name) => self.name(ctx, name, object.pos),
            // `Class.Enum` used as the left side of `.VALUE`.
            ExprKind::Attr(inner, enum_name) => {
                if let ExprKind::Ident(outer) = &inner.kind {
                    if ctx.find(outer).is_none() {
                        if let Ok(Resolved::ScriptClass(c)) = self.global(outer, inner.pos) {
                            if let Some(values) = self.find_enum(c, enum_name) {
                                return Ok(Resolved::Enum(format!("{outer}.{enum_name}"), values));
                            }
                        }
                        if let Some(class) = self.api.classes.get(outer) {
                            if let Some(values) = class.enums.get(enum_name) {
                                return Ok(Resolved::Enum(
                                    format!("{outer}.{enum_name}"),
                                    values.clone(),
                                ));
                            }
                        }
                    }
                }
                Ok(Resolved::Value(self.expr(ctx, object)?))
            }
            _ => Ok(Resolved::Value(self.expr(ctx, object)?)),
        }
    }

    fn value_attr(&mut self, obj: TExpr, name: &str, pos: Pos) -> R<TExpr> {
        match obj.ty.clone() {
            Type::Vector2 => {
                if name != "x" && name != "y" {
                    return err(pos, format!("Vector2 has no field '{name}'"));
                }
                if let TExprKind::Const(ConstValue::Vector2(x, y)) = obj.kind {
                    let v = if name == "x" { x } else { y };
                    return Ok(konst(ConstValue::Float(v), Type::Float, pos));
                }
                Ok(TExpr {
                    kind: TExprKind::Field {
                        object: Box::new(obj),
                        name: name.to_string(),
                    },
                    ty: Type::Float,
                    pos,
                })
            }
            Type::Object(ot) => {
                if let ObjType::Script(c) = &ot {
                    for cls in self.class_chain(*c) {
                        let k = &self.program.classes[cls];
                        if let Some(i) = k.members.iter().position(|m| m.name == name) {
                            return Ok(TExpr {
                                ty: k.members[i].ty.clone(),
                                kind: TExprKind::Member {
                                    object: Box::new(obj),
                                    class: cls,
                                    index: i,
                                },
                                pos,
                            });
                        }
                        if let Some(kc) = k.consts.iter().find(|x| x.name == name) {
                            return Ok(konst(kc.value.clone(), kc.ty.clone(), pos));
                        }
                    }
                }
                let native = self.native_of(&ot);
                match self.api.find_property(&native, name) {
                    Some((owner, prop)) => {
                        if bindings::prop(&owner.name, name).is_none() {
                            return not_on_ds(pos, format!("the property {}.{name}", owner.name));
                        }
                        Ok(TExpr {
                            ty: self.api_type(&prop.ty),
                            kind: TExprKind::NativeProp {
                                object: Box::new(obj),
                                class: owner.name.clone(),
                                name: name.to_string(),
                            },
                            pos,
                        })
                    }
                    None => match self.api.find_constant(&native, name) {
                        Some(v) => Ok(konst(ConstValue::Int(v), Type::Int, pos)),
                        None => err(
                            pos,
                            format!("{} has no property '{name}'", type_name(&obj.ty, self)),
                        ),
                    },
                }
            }
            other => err(
                pos,
                format!("a {} has no property '{name}'", type_name(&other, self)),
            ),
        }
    }

    /// `$Path` or `get_node("Path")`: typed from the scenes the script is
    /// used in.
    fn get_node(&mut self, ctx: &mut Ctx, from: TExpr, path: &str, pos: Pos) -> R<TExpr> {
        if ctx.in_initializer && !ctx.onready {
            return err(
                pos,
                "nodes can't be looked up before the node is ready; add @onready to this \
                 variable",
            );
        }
        let ty = if matches!(from.kind, TExprKind::SelfRef) {
            self.node_type_at(ctx.class, path, pos)?
        } else {
            Type::Object(ObjType::Native("Node".into()))
        };
        Ok(TExpr {
            kind: TExprKind::GetNode {
                from: Box::new(from),
                path: path.to_string(),
            },
            ty,
            pos,
        })
    }

    fn node_type_at(&self, c: ClassId, path: &str, pos: Pos) -> R<Type> {
        let mut found: Option<ObjType> = None;
        for a in &self.units[c].attachments {
            let Some(info) = (a.lookup)(path) else {
                return err(
                    pos,
                    format!(
                        "there is no node at '{path}' from {} in {}",
                        a.node, a.scene
                    ),
                );
            };
            let t = match info.script.as_ref().and_then(|s| self.by_res.get(s)) {
                Some(&sc) => ObjType::Script(sc),
                None => ObjType::Native(info.type_name.clone()),
            };
            found = Some(match found {
                None => t,
                Some(prev) if prev == t => prev,
                Some(prev) => ObjType::Native(
                    self.api
                        .common_ancestor(&self.native_of(&prev), &self.native_of(&t)),
                ),
            });
        }
        Ok(Type::Object(
            found.unwrap_or_else(|| ObjType::Native("Node".into())),
        ))
    }

    fn call(&mut self, ctx: &mut Ctx, callee: &Expr, args: &[Expr], pos: Pos) -> R<TExpr> {
        match &callee.kind {
            ExprKind::Ident(name) => {
                if ctx.find(name).is_some() {
                    return not_on_ds(pos, "calling a variable");
                }
                // A method of this script or a base script.
                if let Some((cls, m)) = self.program.find_method(ctx.class, name) {
                    let object = self_expr(ctx.class, pos);
                    return self.script_call(ctx, object, cls, m, args, pos);
                }
                let native = self.program.classes[ctx.class].native_base.clone();
                if name == "get_node" {
                    return self.get_node_call(ctx, self_expr(ctx.class, pos), args, pos);
                }
                if self.api.find_method(&native, name).is_some() {
                    let object = self_expr(ctx.class, pos);
                    return self.native_call(ctx, object, name, args, pos);
                }
                self.global_call(ctx, name, args, pos)
            }
            ExprKind::Attr(object, name) => match self.operand(ctx, object)? {
                Resolved::Value(obj) => self.method_call(ctx, obj, name, args, pos),
                Resolved::Singleton(class) => self.singleton_call(ctx, &class, name, args, pos),
                Resolved::BuiltinType(t) => not_on_ds(pos, format!("{t}.{name}()")),
                Resolved::NativeClass(c) => not_on_ds(pos, format!("{c}.{name}()")),
                Resolved::ScriptClass(_) => not_on_ds(pos, format!("calling '{name}' on a class")),
                Resolved::Enum(e, _) => err(pos, format!("{e} has no method '{name}'")),
            },
            _ => not_on_ds(pos, "calling this kind of value"),
        }
    }

    fn method_call(
        &mut self,
        ctx: &mut Ctx,
        obj: TExpr,
        name: &str,
        args: &[Expr],
        pos: Pos,
    ) -> R<TExpr> {
        match obj.ty.clone() {
            Type::Object(ot) => {
                if let ObjType::Script(c) = ot {
                    if let Some((cls, m)) = self.program.find_method(c, name) {
                        return self.script_call(ctx, obj, cls, m, args, pos);
                    }
                }
                if name == "get_node" {
                    return self.get_node_call(ctx, obj, args, pos);
                }
                self.native_call(ctx, obj, name, args, pos)
            }
            Type::Vector2 => {
                let Some(m) = self.api.builtins["Vector2"].methods.get(name).cloned() else {
                    return err(pos, format!("Vector2 has no method '{name}'"));
                };
                if bindings::vector2_method(name).is_none() {
                    return not_on_ds(pos, format!("Vector2.{name}()"));
                }
                let args = self.api_args(ctx, &m, args, pos, &format!("Vector2.{name}()"))?;
                let ty = m.ret.as_deref().map_or(Type::Void, |t| self.api_type(t));
                Ok(TExpr {
                    kind: TExprKind::BuiltinCall {
                        receiver: Box::new(obj),
                        name: name.to_string(),
                        args,
                    },
                    ty,
                    pos,
                })
            }
            other => not_on_ds(
                pos,
                format!("calling '{name}' on a {}", type_name(&other, self)),
            ),
        }
    }

    fn script_call(
        &mut self,
        ctx: &mut Ctx,
        object: TExpr,
        cls: ClassId,
        m: usize,
        args: &[Expr],
        pos: Pos,
    ) -> R<TExpr> {
        if ctx.in_initializer && !ctx.onready {
            return err(
                pos,
                "a member's initial value can't call the script's methods; use @onready",
            );
        }
        let method = self.program.classes[cls].methods[m].clone();
        if args.len() != method.params {
            return err(
                pos,
                format!(
                    "'{}' takes {} argument(s), but {} were given",
                    method.name,
                    method.params,
                    args.len()
                ),
            );
        }
        let mut targs = Vec::new();
        for (a, p) in args.iter().zip(&method.locals[..method.params]) {
            let t = self.expr(ctx, a)?;
            targs.push(self.coerce(t, &p.ty, &format!("parameter '{}'", p.name))?);
        }
        Ok(TExpr {
            kind: TExprKind::Call {
                object: Box::new(object),
                class: cls,
                method: m,
                args: targs,
            },
            ty: method.ret,
            pos,
        })
    }

    fn native_call(
        &mut self,
        ctx: &mut Ctx,
        object: TExpr,
        name: &str,
        args: &[Expr],
        pos: Pos,
    ) -> R<TExpr> {
        let Type::Object(ot) = &object.ty else {
            unreachable!()
        };
        let native = self.native_of(ot);
        let Some((owner, m)) = self.api.find_method(&native, name) else {
            return err(pos, format!("{native} has no method '{name}'"));
        };
        let owner = owner.name.clone();
        if bindings::method(&owner, name).is_none() {
            return not_on_ds(pos, format!("{owner}.{name}()"));
        }
        if ctx.in_initializer && !ctx.onready {
            return err(
                pos,
                format!("a member's initial value can't call {name}(); use @onready"),
            );
        }
        let m = m.clone();
        let args = self.api_args(ctx, &m, args, pos, &format!("{name}()"))?;
        let ty = m.ret.as_deref().map_or(Type::Void, |t| self.api_type(t));
        Ok(TExpr {
            kind: TExprKind::NativeCall {
                object: Box::new(object),
                class: owner,
                name: name.to_string(),
                args,
            },
            ty,
            pos,
        })
    }

    fn get_node_call(&mut self, ctx: &mut Ctx, from: TExpr, args: &[Expr], pos: Pos) -> R<TExpr> {
        let [arg] = args else {
            return err(pos, "get_node() takes one argument");
        };
        let t = self.expr(ctx, arg)?;
        match t.kind {
            TExprKind::Const(ConstValue::String(path)) => self.get_node(ctx, from, &path, pos),
            _ => not_on_ds(arg.pos, "get_node() with a path that isn't a constant"),
        }
    }

    fn singleton_call(
        &mut self,
        ctx: &mut Ctx,
        class: &str,
        name: &str,
        args: &[Expr],
        pos: Pos,
    ) -> R<TExpr> {
        let Some((_, m)) = self.api.find_method(class, name) else {
            return err(pos, format!("{class} has no method '{name}'"));
        };
        let Some(binding) = bindings::singleton(class, name) else {
            return not_on_ds(pos, format!("{class}.{name}()"));
        };
        let m = m.clone();
        let targs = self.api_args(ctx, &m, args, pos, &format!("{class}.{name}()"))?;
        for a in targs.iter().take(binding.actions) {
            if !matches!(a.kind, TExprKind::Const(ConstValue::String(_))) {
                return not_on_ds(a.pos, "an input action name that isn't a constant string");
            }
        }
        let ty = m.ret.as_deref().map_or(Type::Void, |t| self.api_type(t));
        Ok(TExpr {
            kind: TExprKind::Singleton {
                class: class.to_string(),
                name: name.to_string(),
                args: targs,
            },
            ty,
            pos,
        })
    }

    /// Check arguments against a Godot signature, filling in defaults.
    fn api_args(
        &mut self,
        ctx: &mut Ctx,
        m: &api::Method,
        args: &[Expr],
        pos: Pos,
        what: &str,
    ) -> R<Vec<TExpr>> {
        if args.len() < m.required_args() || (args.len() > m.args.len() && !m.is_vararg) {
            let n = m.required_args();
            let range = if n == m.args.len() {
                n.to_string()
            } else {
                format!("{n} to {}", m.args.len())
            };
            return err(
                pos,
                format!(
                    "{what} takes {range} argument(s), but {} were given",
                    args.len()
                ),
            );
        }
        let mut out = Vec::new();
        for (i, param) in m.args.iter().enumerate() {
            let t = match args.get(i) {
                Some(a) => self.expr(ctx, a)?,
                None => {
                    let default = param.default.as_deref().unwrap_or("");
                    match parse_const(&param.ty, default) {
                        Some(v) => konst(v, self.api_type(&param.ty), pos),
                        None => {
                            return not_on_ds(
                                pos,
                                format!("leaving out '{}' of {what}", param.name),
                            )
                        }
                    }
                }
            };
            let ty = self.api_type(&param.ty);
            if let Type::Other(o) = &ty {
                return not_on_ds(pos, format!("{what}: a {o} argument"));
            }
            out.push(self.coerce(t, &ty, &format!("argument '{}' of {what}", param.name))?);
        }
        Ok(out)
    }

    fn global_call(&mut self, ctx: &mut Ctx, name: &str, args: &[Expr], pos: Pos) -> R<TExpr> {
        // Constructors and casts.
        match name {
            "Vector2" => {
                let mut targs = Vec::new();
                for a in args {
                    targs.push(self.expr(ctx, a)?);
                }
                return match targs.len() {
                    0 => Ok(konst(ConstValue::Vector2(0.0, 0.0), Type::Vector2, pos)),
                    1 if targs[0].ty == Type::Vector2 => Ok(targs.remove(0)),
                    2 => {
                        let y = self.coerce(targs.remove(1), &Type::Float, "Vector2()")?;
                        let x = self.coerce(targs.remove(0), &Type::Float, "Vector2()")?;
                        if let (
                            TExprKind::Const(ConstValue::Float(a)),
                            TExprKind::Const(ConstValue::Float(b)),
                        ) = (&x.kind, &y.kind)
                        {
                            return Ok(konst(ConstValue::Vector2(*a, *b), Type::Vector2, pos));
                        }
                        Ok(TExpr {
                            kind: TExprKind::Construct(vec![x, y]),
                            ty: Type::Vector2,
                            pos,
                        })
                    }
                    _ => err(pos, "Vector2() takes no arguments, a Vector2, or x and y"),
                };
            }
            "int" | "float" | "bool" => {
                let [a] = args else {
                    return err(pos, format!("{name}() takes one argument"));
                };
                let t = self.expr(ctx, a)?;
                let to = match name {
                    "int" => Type::Int,
                    "float" => Type::Float,
                    _ => Type::Bool,
                };
                return match (&t.ty, &to) {
                    (_, Type::Bool) => self.truthy(t),
                    (from, _) if from.is_numeric() || *from == Type::Bool => {
                        if t.ty == Type::Bool {
                            return Ok(convert(t, to));
                        }
                        self.coerce(t, &to, name)
                    }
                    _ => not_on_ds(pos, format!("{name}() of a {}", type_name(&t.ty, self))),
                };
            }
            "print" | "prints" | "printt" | "print_rich" | "print_debug" => {
                if name != "print" {
                    return not_on_ds(pos, format!("{name}()"));
                }
                let mut targs = Vec::new();
                for a in args {
                    let t = self.expr(ctx, a)?;
                    match &t.ty {
                        Type::Bool
                        | Type::Int
                        | Type::Float
                        | Type::Vector2
                        | Type::Enum(_)
                        | Type::String
                        | Type::StringName
                        | Type::Object(_)
                        | Type::Nil => {}
                        other => {
                            return not_on_ds(
                                t.pos,
                                format!("printing a {}", type_name(other, self)),
                            )
                        }
                    }
                    targs.push(t);
                }
                return Ok(TExpr {
                    kind: TExprKind::Print(targs),
                    ty: Type::Void,
                    pos,
                });
            }
            "range" => return not_on_ds(pos, "range() outside a for loop"),
            "preload" | "load" | "len" | "str" | "typeof" | "is_instance_of" | "char" | "ord"
            | "type_exists" | "convert" | "inst_to_dict" | "dict_to_inst" | "Color8"
            | "print_stack" | "get_stack" | "instance_from_id" | "weakref" | "funcref" => {
                return not_on_ds(pos, format!("{name}()"))
            }
            _ => {}
        }

        // Generic math functions pick a typed form from their arguments.
        let mut typed_name = name.to_string();
        if let Some((_, int_form, float_form, v2_method)) = bindings::generic_utility(name) {
            let mut targs = Vec::new();
            for a in args {
                targs.push(self.expr(ctx, a)?);
            }
            if targs.first().is_some_and(|t| t.ty == Type::Vector2) {
                let Some(method) = v2_method else {
                    return not_on_ds(pos, format!("{name}() on a Vector2"));
                };
                let receiver = targs.remove(0);
                let m = self.api.builtins["Vector2"].methods[*method].clone();
                if targs.len() != m.args.len() {
                    return err(
                        pos,
                        format!("{name}() takes {} argument(s)", m.args.len() + 1),
                    );
                }
                let mut out = Vec::new();
                for (t, p) in targs.into_iter().zip(&m.args) {
                    let ty = self.api_type(&p.ty);
                    out.push(self.coerce(t, &ty, &format!("{name}()"))?);
                }
                return Ok(TExpr {
                    kind: TExprKind::BuiltinCall {
                        receiver: Box::new(receiver),
                        name: method.to_string(),
                        args: out,
                    },
                    ty: Type::Vector2,
                    pos,
                });
            }
            let all_int = targs.iter().all(|t| t.ty.is_int_like());
            if targs.iter().any(|t| !t.ty.is_numeric()) {
                let bad = targs.iter().find(|t| !t.ty.is_numeric()).unwrap();
                return not_on_ds(
                    bad.pos,
                    format!("{name}() of a {}", type_name(&bad.ty, self)),
                );
            }
            typed_name = match (all_int, int_form) {
                (true, Some(i)) => i.to_string(),
                _ => float_form.to_string(),
            };
            let m = self.api.utilities[&typed_name].clone();
            return self.utility_call(ctx, &typed_name, &m, Some(targs), args, pos);
        }

        let Some(m) = self.api.utilities.get(&typed_name).cloned() else {
            return err(pos, format!("'{name}' is not declared"));
        };
        if bindings::utility(&typed_name).is_none() {
            return not_on_ds(pos, format!("{name}()"));
        }
        self.utility_call(ctx, &typed_name, &m, None, args, pos)
    }

    fn utility_call(
        &mut self,
        ctx: &mut Ctx,
        name: &str,
        m: &api::Method,
        checked: Option<Vec<TExpr>>,
        args: &[Expr],
        pos: Pos,
    ) -> R<TExpr> {
        let targs = match checked {
            None => self.api_args(ctx, m, args, pos, &format!("{name}()"))?,
            Some(targs) => {
                if targs.len() != m.args.len() {
                    return err(
                        pos,
                        format!(
                            "{name}() takes {} argument(s), but {} were given",
                            m.args.len(),
                            targs.len()
                        ),
                    );
                }
                let mut out = Vec::new();
                for (t, p) in targs.into_iter().zip(&m.args) {
                    let ty = self.api_type(&p.ty);
                    out.push(self.coerce(t, &ty, &format!("{name}()"))?);
                }
                out
            }
        };
        let ty = m.ret.as_deref().map_or(Type::Void, |t| self.api_type(t));
        Ok(TExpr {
            kind: TExprKind::Utility {
                name: name.to_string(),
                args: targs,
            },
            ty,
            pos,
        })
    }
}

fn convert(e: TExpr, to: Type) -> TExpr {
    let pos = e.pos;
    TExpr {
        kind: TExprKind::Convert(Box::new(e)),
        ty: to,
        pos,
    }
}

/// Fold a binary operation on two constants.
fn fold(op: BinOp, l: &TExpr, r: &TExpr) -> Option<ConstValue> {
    use BinOp::*;
    use ConstValue as V;
    let (TExprKind::Const(a), TExprKind::Const(b)) = (&l.kind, &r.kind) else {
        return None;
    };
    Some(match (a, b) {
        (V::Int(x), V::Int(y)) => {
            let (x, y) = (*x as i32, *y as i32);
            match op {
                Add => V::Int(x.wrapping_add(y) as i64),
                Sub => V::Int(x.wrapping_sub(y) as i64),
                Mul => V::Int(x.wrapping_mul(y) as i64),
                Div if y != 0 => V::Int(x.wrapping_div(y) as i64),
                Mod if y != 0 => V::Int(x.wrapping_rem(y) as i64),
                Pow if y >= 0 => V::Int(x.wrapping_pow(y as u32) as i64),
                Shl => V::Int(x.wrapping_shl(y as u32) as i64),
                Shr => V::Int(x.wrapping_shr(y as u32) as i64),
                BitAnd => V::Int((x & y) as i64),
                BitOr => V::Int((x | y) as i64),
                BitXor => V::Int((x ^ y) as i64),
                Eq => V::Bool(x == y),
                Ne => V::Bool(x != y),
                Lt => V::Bool(x < y),
                Le => V::Bool(x <= y),
                Gt => V::Bool(x > y),
                Ge => V::Bool(x >= y),
                _ => return None,
            }
        }
        (V::Float(x), V::Float(y)) => match op {
            Add => V::Float(x + y),
            Sub => V::Float(x - y),
            Mul => V::Float(x * y),
            Div if *y != 0.0 => V::Float(x / y),
            Mod if *y != 0.0 => V::Float(x % y),
            Eq => V::Bool(x == y),
            Ne => V::Bool(x != y),
            Lt => V::Bool(x < y),
            Le => V::Bool(x <= y),
            Gt => V::Bool(x > y),
            Ge => V::Bool(x >= y),
            _ => return None,
        },
        (V::Vector2(a, b), V::Vector2(c, d)) => match op {
            Add => V::Vector2(a + c, b + d),
            Sub => V::Vector2(a - c, b - d),
            Mul => V::Vector2(a * c, b * d),
            Div if *c != 0.0 && *d != 0.0 => V::Vector2(a / c, b / d),
            Eq => V::Bool(a == c && b == d),
            Ne => V::Bool(a != c || b != d),
            _ => return None,
        },
        (V::Vector2(a, b), V::Float(s)) => match op {
            Mul => V::Vector2(a * s, b * s),
            Div if *s != 0.0 => V::Vector2(a / s, b / s),
            _ => return None,
        },
        (V::Float(s), V::Vector2(a, b)) if op == Mul => V::Vector2(a * s, b * s),
        (V::Bool(x), V::Bool(y)) => match op {
            And => V::Bool(*x && *y),
            Or => V::Bool(*x || *y),
            Eq => V::Bool(x == y),
            Ne => V::Bool(x != y),
            _ => return None,
        },
        _ => return None,
    })
}

/// Parse a constant as the API writes it: `Vector2(0, 0)`, `-1.0`, `false`.
fn parse_const(ty: &str, text: &str) -> Option<ConstValue> {
    match ty {
        "bool" => match text {
            "true" => Some(ConstValue::Bool(true)),
            "false" => Some(ConstValue::Bool(false)),
            _ => None,
        },
        "int" => text.parse().ok().map(ConstValue::Int),
        "float" => text.parse().ok().map(ConstValue::Float),
        "Vector2" => {
            let inner = text.strip_prefix("Vector2(")?.strip_suffix(')')?;
            let (x, y) = inner.split_once(',')?;
            let parse = |s: &str| -> Option<f64> {
                match s.trim() {
                    "inf" | "-inf" => None,
                    s => s.parse().ok(),
                }
            };
            Some(ConstValue::Vector2(parse(x)?, parse(y)?))
        }
        t if t.starts_with("enum::") => text.parse().ok().map(ConstValue::Int),
        _ => None,
    }
}

/// GDScript's own functions, which aren't in the API's utility list.
fn is_gdscript_function(name: &str) -> bool {
    matches!(
        name,
        "range"
            | "len"
            | "str"
            | "preload"
            | "load"
            | "typeof"
            | "is_instance_of"
            | "char"
            | "ord"
            | "print_stack"
            | "get_stack"
            | "convert"
            | "type_exists"
    )
}

/// How a type reads in an error message.
fn type_name(ty: &Type, checker: &Checker) -> String {
    match ty {
        Type::Void => "void".into(),
        Type::Nil => "null".into(),
        Type::Bool => "bool".into(),
        Type::Int => "int".into(),
        Type::Float => "float".into(),
        Type::String => "String".into(),
        Type::StringName => "StringName".into(),
        Type::Vector2 => "Vector2".into(),
        Type::Enum(e) => e.trim_start_matches('.').to_string(),
        Type::Object(ObjType::Native(n)) => n.clone(),
        Type::Object(ObjType::Script(c)) => {
            let k = &checker.program.classes[*c];
            k.class_name.clone().unwrap_or_else(|| k.res.clone())
        }
        Type::Other(o) => o.clone(),
    }
}

fn file_stem(res: &str) -> String {
    let name = res.rsplit('/').next().unwrap_or(res);
    name.strip_suffix(".gd").unwrap_or(name).to_string()
}

/// A C identifier from a class or file name, unique among `used`.
fn unique_c_name(name: String, used: &mut Vec<String>) -> String {
    let mut base: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if base.is_empty() || base.starts_with(|c: char| c.is_ascii_digit()) {
        base.insert(0, '_');
    }
    let mut candidate = base.clone();
    let mut n = 2;
    while used.contains(&candidate) {
        candidate = format!("{base}_{n}");
        n += 1;
    }
    used.push(candidate.clone());
    candidate
}

/// Whether a function body contains `return <value>` anywhere.
fn returns_value(block: &[Stmt]) -> bool {
    block.iter().any(|s| match &s.kind {
        StmtKind::Return(Some(_)) => true,
        StmtKind::If {
            branches,
            else_block,
        } => {
            branches.iter().any(|(_, b)| returns_value(b))
                || else_block.as_deref().is_some_and(returns_value)
        }
        StmtKind::While { body, .. } | StmtKind::For { body, .. } => returns_value(body),
        StmtKind::Match { arms, .. } => arms.iter().any(|a| returns_value(&a.body)),
        _ => false,
    })
}

/// Whether every path through a block ends in `return`.
fn always_returns(block: &[TStmt]) -> bool {
    block.iter().any(|s| match &s.kind {
        TStmtKind::Return(_) => true,
        TStmtKind::If {
            branches,
            else_block: Some(e),
        } => branches.iter().all(|(_, b)| always_returns(b)) && always_returns(e),
        TStmtKind::Match { arms, .. } => {
            arms.iter().any(|a| {
                a.guard.is_none()
                    && a.patterns
                        .iter()
                        .any(|p| matches!(p, TPattern::Wildcard | TPattern::Bind(_)))
            }) && arms.iter().all(|a| always_returns(&a.body))
        }
        TStmtKind::While { cond, body } => {
            matches!(cond.kind, TExprKind::Const(ConstValue::Bool(true))) && !has_break(body)
        }
        _ => false,
    })
}

fn has_break(block: &[TStmt]) -> bool {
    block.iter().any(|s| match &s.kind {
        TStmtKind::Break => true,
        TStmtKind::If {
            branches,
            else_block,
        } => {
            branches.iter().any(|(_, b)| has_break(b))
                || else_block.as_deref().is_some_and(has_break)
        }
        TStmtKind::Match { arms, .. } => arms.iter().any(|a| has_break(&a.body)),
        _ => false,
    })
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;

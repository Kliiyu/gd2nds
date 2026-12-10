//! lower.rs
//! From the checked tree (`typed`) to the C-shaped IR (`ir`).
//!
//! See `ir` for what changes. The work is mostly about assignments, which
//! GDScript lets you write to places C can't assign directly, and about
//! evaluating every part of the source exactly once.

use crate::ast::BinOp;
use crate::bindings;
use crate::ir::{self, Axis, Expr, LValue, Stmt};
use crate::typed::{
    self, Base, ClassId, ConstValue, Place, TExpr, TExprKind, TPattern, TStmt, TStmtKind, Type,
};

pub fn lower(program: &typed::Program) -> ir::Program {
    let overridden = overridden_methods(program);
    let mut classes = Vec::new();
    for (id, class) in program.classes.iter().enumerate() {
        classes.push(lower_class(program, &overridden, id, class));
    }
    ir::Program { classes }
}

/// For each class and method, whether some subclass overrides it.
fn overridden_methods(program: &typed::Program) -> Vec<Vec<bool>> {
    let mut result: Vec<Vec<bool>> = program
        .classes
        .iter()
        .map(|c| vec![false; c.methods.len()])
        .collect();
    for class in &program.classes {
        let Base::Script(parent) = class.base else {
            continue;
        };
        for m in &class.methods {
            if let Some((owner, index)) = program.find_method(parent, &m.name) {
                // Every class between the subclass and the owner that
                // declares the method is overridden too, but those are
                // found when their own subclasses are visited.
                result[owner][index] = true;
                let mut cur = Some(parent);
                while let Some(c) = cur {
                    if let Some(i) = program.classes[c]
                        .methods
                        .iter()
                        .position(|x| x.name == m.name)
                    {
                        result[c][i] = true;
                    }
                    cur = match program.classes[c].base {
                        Base::Script(p) => Some(p),
                        Base::Native(_) => None,
                    };
                }
            }
        }
    }
    result
}

fn lower_class(
    program: &typed::Program,
    overridden: &[Vec<bool>],
    id: ClassId,
    class: &typed::Class,
) -> ir::Class {
    let mut fields: Vec<ir::Field> = class
        .members
        .iter()
        .map(|m| ir::Field {
            name: m.name.clone(),
            ty: m.ty.clone(),
            export: m.export,
        })
        .collect();
    // `$Path` from self in method bodies: path -> hidden field.
    let mut node_cache: Vec<(String, usize, Type)> = Vec::new();

    let mut methods = Vec::new();
    for (i, m) in class.methods.iter().enumerate() {
        let mut fx = Fx::new(program, overridden, &m.locals, true);
        let body = fx.block(&m.body);
        let vars = fx.vars;
        for (path, ty) in fx.new_caches {
            if !node_cache.iter().any(|(p, _, _)| *p == path) {
                // The index keeps `$A/B` and `$A_B` apart; extra leading
                // '_' keep clear of a field the script declares itself.
                let mut name = format!("_node{}_{}", node_cache.len(), c_safe(&path));
                while fields.iter().any(|f| f.name == name) {
                    name.insert(0, '_');
                }
                fields.push(ir::Field {
                    name,
                    ty: ty.clone(),
                    export: false,
                });
                node_cache.push((path, fields.len() - 1, ty));
            }
        }
        methods.push(ir::Function {
            name: m.name.clone(),
            params: m.params,
            vars,
            ret: m.ret.clone(),
            body,
            is_virtual: overridden[id][i],
            engine_callback: m.engine_callback,
        });
    }
    // Method bodies were lowered before every cache was known, so patch
    // cache reads to their final field indices.
    for f in &mut methods {
        patch_caches(&mut f.body, id, &node_cache);
    }

    // Starting values, and @onready values plus cached nodes.
    let mut init = Fx::new(program, overridden, &[], false);
    let mut ready = Fx::new(program, overridden, &[], false);
    let mut init_body = Vec::new();
    let mut ready_body = Vec::new();
    // Cached nodes first, so an @onready value that calls a method which
    // reads `$Path` finds the node.
    for (path, field, _) in &node_cache {
        ready_body.push(Stmt::Assign(
            self_field(id, *field),
            Expr::GetNode {
                from: Box::new(Expr::SelfNode),
                path: path.clone(),
            },
        ));
    }
    for (i, m) in class.members.iter().enumerate() {
        let Some(value) = &m.value else { continue };
        if m.onready {
            let v = ready.expr(value);
            ready_body.push(Stmt::Assign(self_field(id, i), v));
        } else {
            // Exported defaults are written by the scene loader too, but
            // scripts made in code need them here.
            let v = init.expr(value);
            init_body.push(Stmt::Assign(self_field(id, i), v));
        }
    }

    ir::Class {
        res: class.res.clone(),
        c_name: class.c_name.clone(),
        base: match class.base {
            Base::Script(p) => Some(p),
            Base::Native(_) => None,
        },
        native_base: class.native_base.clone(),
        fields,
        init: ir::Function {
            name: "_init_vars".into(),
            params: 0,
            vars: init.vars,
            ret: Type::Void,
            body: init_body,
            is_virtual: false,
            engine_callback: false,
        },
        ready_vars: ir::Function {
            name: "_ready_vars".into(),
            params: 0,
            vars: ready.vars,
            ret: Type::Void,
            body: ready_body,
            is_virtual: false,
            engine_callback: false,
        },
        methods,
    }
}

fn self_field(class: ClassId, field: usize) -> LValue {
    LValue::Field {
        object: Expr::SelfNode,
        class,
        field,
    }
}

/// A C-safe name for a node path: `Body/Arm` -> `Body_Arm`.
fn c_safe(path: &str) -> String {
    path.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// Cached node reads are lowered as a `GetNode` whose path starts with
/// `\0`; this swaps in a read of the cache field, once every function's
/// caches are known.
fn patch_caches(body: &mut [Stmt], class: ClassId, cache: &[(String, usize, Type)]) {
    fn expr(e: &mut Expr, class: ClassId, cache: &[(String, usize, Type)]) {
        match e {
            Expr::GetNode { from, path }
                if matches!(**from, Expr::SelfNode) && path.starts_with('\0') =>
            {
                let real = &path[1..];
                let (_, field, ty) = cache.iter().find(|(p, _, _)| p == real).unwrap();
                *e = Expr::Field {
                    object: Box::new(Expr::SelfNode),
                    class,
                    field: *field,
                    ty: ty.clone(),
                };
            }
            _ => {}
        }
        match e {
            Expr::Field { object, .. } => expr(object, class, cache),
            Expr::VecField(x, _) => expr(x, class, cache),
            Expr::PropGet { object, .. } => expr(object, class, cache),
            Expr::CallMethod { object, args, .. } => {
                expr(object, class, cache);
                args.iter_mut().for_each(|a| expr(a, class, cache));
            }
            Expr::CallC { args, .. } | Expr::Print(args) => {
                args.iter_mut().for_each(|a| expr(a, class, cache))
            }
            Expr::Vector2(a, b) => {
                expr(a, class, cache);
                expr(b, class, cache);
            }
            Expr::Convert { value, .. } => expr(value, class, cache),
            Expr::Unary { operand, .. } => expr(operand, class, cache),
            Expr::Binary { lhs, rhs, .. } => {
                expr(lhs, class, cache);
                expr(rhs, class, cache);
            }
            Expr::Ternary {
                cond,
                then,
                otherwise,
                ..
            } => {
                expr(cond, class, cache);
                expr(then, class, cache);
                expr(otherwise, class, cache);
            }
            Expr::GetNode { from, .. } => expr(from, class, cache),
            Expr::Is { value, .. } => expr(value, class, cache),
            Expr::Const(..) | Expr::Var(_) | Expr::SelfNode | Expr::Action(_) => {}
        }
    }
    fn lvalue(l: &mut LValue, class: ClassId, cache: &[(String, usize, Type)]) {
        match l {
            LValue::Var(_) => {}
            LValue::Field { object, .. } => expr(object, class, cache),
            LValue::VecField(inner, _) => lvalue(inner, class, cache),
        }
    }
    for s in body {
        match s {
            Stmt::Expr(e) => expr(e, class, cache),
            Stmt::Assign(l, e) => {
                lvalue(l, class, cache);
                expr(e, class, cache);
            }
            Stmt::SetProp { object, value, .. } => {
                expr(object, class, cache);
                expr(value, class, cache);
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                expr(cond, class, cache);
                patch_caches(then, class, cache);
                patch_caches(otherwise, class, cache);
            }
            Stmt::While { cond, body } => {
                expr(cond, class, cache);
                patch_caches(body, class, cache);
            }
            Stmt::For {
                start,
                end,
                step,
                body,
                ..
            } => {
                expr(start, class, cache);
                expr(end, class, cache);
                expr(step, class, cache);
                patch_caches(body, class, cache);
            }
            Stmt::Return(Some(e)) => expr(e, class, cache),
            Stmt::Break | Stmt::Continue | Stmt::Return(None) => {}
        }
    }
}

/// Lowers one function body.
struct Fx<'a> {
    program: &'a typed::Program,
    overridden: &'a [Vec<bool>],
    vars: Vec<ir::Var>,
    /// Look `$Path` from self up once and keep it in a field.
    cache_nodes: bool,
    /// Paths this function reads through the cache, with their types.
    new_caches: Vec<(String, Type)>,
}

impl<'a> Fx<'a> {
    fn new(
        program: &'a typed::Program,
        overridden: &'a [Vec<bool>],
        locals: &[typed::Local],
        cache_nodes: bool,
    ) -> Self {
        Fx {
            program,
            overridden,
            vars: locals
                .iter()
                .map(|l| ir::Var {
                    name: l.name.clone(),
                    ty: l.ty.clone(),
                    temp: false,
                })
                .collect(),
            cache_nodes,
            new_caches: Vec::new(),
        }
    }

    fn temp(&mut self, ty: Type) -> usize {
        self.vars.push(ir::Var {
            name: format!("_t{}", self.vars.len()),
            ty,
            temp: true,
        });
        self.vars.len() - 1
    }

    /// Evaluate `e` once: simple expressions as they are, others into a
    /// temporary.
    fn once(&mut self, e: Expr, ty: Type, out: &mut Vec<Stmt>) -> Expr {
        if e.is_simple() {
            return e;
        }
        let t = self.temp(ty);
        out.push(Stmt::Assign(LValue::Var(t), e));
        Expr::Var(t)
    }

    fn block(&mut self, stmts: &[TStmt]) -> Vec<Stmt> {
        let mut out = Vec::new();
        for s in stmts {
            self.stmt(s, &mut out);
        }
        out
    }

    fn stmt(&mut self, s: &TStmt, out: &mut Vec<Stmt>) {
        match &s.kind {
            TStmtKind::Expr(e) => {
                let e = self.expr(e);
                out.push(Stmt::Expr(e));
            }
            TStmtKind::Local { local, value } => {
                let ty = self.vars[*local].ty.clone();
                let v = match value {
                    Some(v) => self.expr(v),
                    None => zero(&ty),
                };
                out.push(Stmt::Assign(LValue::Var(*local), v));
            }
            TStmtKind::Assign {
                place,
                place_ty,
                op,
                value,
            } => {
                let value = self.expr(value);
                let value_ty = match &s.kind {
                    TStmtKind::Assign { value, .. } => value.ty.clone(),
                    _ => unreachable!(),
                };
                let mut value = Some(value);
                let mut compute = |read: Expr, _: &mut Vec<Stmt>| {
                    let value = value.take().expect("computed once");
                    match op {
                        None => value,
                        Some((op, result_ty)) => {
                            combine(*op, read, place_ty, value, &value_ty, result_ty)
                        }
                    }
                };
                self.store(place, place_ty, &mut compute, out);
            }
            TStmtKind::If {
                branches,
                else_block,
            } => {
                let mut otherwise = match else_block {
                    Some(b) => self.block(b),
                    None => Vec::new(),
                };
                for (cond, body) in branches.iter().rev() {
                    let mut pre = Vec::new();
                    let cond = self.expr(cond);
                    let then = self.block(body);
                    pre.push(Stmt::If {
                        cond,
                        then,
                        otherwise,
                    });
                    otherwise = pre;
                }
                out.extend(otherwise);
            }
            TStmtKind::While { cond, body } => {
                let cond = self.expr(cond);
                let body = self.block(body);
                out.push(Stmt::While { cond, body });
            }
            TStmtKind::ForRange {
                var,
                start,
                end,
                step,
                body,
            } => {
                // range(start, end, step) evaluates its arguments in order,
                // so if end or step can have side effects, a start that they
                // could change (anything but a constant or local) goes in a
                // temporary first.
                let mut start = self.expr(start);
                let end = self.expr(end);
                let step = self.expr(step);
                if !start.is_simple() && !(end.is_simple() && step.is_simple()) {
                    let t = self.temp(Type::Int);
                    out.push(Stmt::Assign(LValue::Var(t), start));
                    start = Expr::Var(t);
                }
                let end = self.once(end, Type::Int, out);
                let step = self.once(step, Type::Int, out);
                let body = self.block(body);
                out.push(Stmt::For {
                    var: *var,
                    start,
                    end,
                    step,
                    body,
                });
            }
            TStmtKind::Match { subject, arms } => {
                let subject_ty = subject.ty.clone();
                let subject = self.expr(subject);
                let subject = self.once(subject, subject_ty.clone(), out);
                // Bindings take the subject before any guard runs.
                for arm in arms {
                    for p in &arm.patterns {
                        if let TPattern::Bind(local) = p {
                            out.push(Stmt::Assign(LValue::Var(*local), subject.clone()));
                        }
                    }
                }
                let mut chain: Vec<Stmt> = Vec::new();
                for arm in arms.iter().rev() {
                    let mut cond: Option<Expr> = None;
                    let mut always = false;
                    for p in &arm.patterns {
                        let test = match p {
                            TPattern::Wildcard | TPattern::Bind(_) => {
                                always = true;
                                continue;
                            }
                            TPattern::Value(v) => {
                                let v = self.expr(v);
                                Expr::Binary {
                                    op: BinOp::Eq,
                                    left_ty: subject_ty.clone(),
                                    right_ty: subject_ty.clone(),
                                    ty: Type::Bool,
                                    lhs: Box::new(subject.clone()),
                                    rhs: Box::new(v),
                                }
                            }
                        };
                        cond = Some(match cond {
                            None => test,
                            Some(c) => or(c, test),
                        });
                    }
                    let mut cond = if always {
                        Expr::Const(ConstValue::Bool(true), Type::Bool)
                    } else {
                        cond.unwrap()
                    };
                    if let Some(g) = &arm.guard {
                        let g = self.expr(g);
                        cond = if always { g } else { and(cond, g) };
                    }
                    let then = self.block(&arm.body);
                    chain = vec![Stmt::If {
                        cond,
                        then,
                        otherwise: chain,
                    }];
                }
                out.extend(chain);
            }
            TStmtKind::Return(v) => {
                let v = v.as_ref().map(|v| self.expr(v));
                out.push(Stmt::Return(v));
            }
            TStmtKind::Break => out.push(Stmt::Break),
            TStmtKind::Continue => out.push(Stmt::Continue),
            TStmtKind::Pass => {}
        }
    }

    /// Write a new value to a place. `compute` gets an expression that
    /// reads the old value, may add statements to run before the write,
    /// and returns the value to write.
    fn store(
        &mut self,
        place: &Place,
        place_ty: &Type,
        compute: &mut dyn FnMut(Expr, &mut Vec<Stmt>) -> Expr,
        out: &mut Vec<Stmt>,
    ) {
        if let Some((lvalue, read)) = self.direct(place, out) {
            let value = compute(read, out);
            out.push(Stmt::Assign(lvalue, value));
            return;
        }
        match place {
            Place::NativeProp {
                object,
                class,
                name,
            } => {
                let obj = self.expr(object);
                let obj = self.once(obj, object.ty.clone(), out);
                let b = bindings::prop(class, name).expect("checked");
                let read = Expr::PropGet {
                    object: Box::new(obj.clone()),
                    getter: b.get,
                    ty: place_ty.clone(),
                };
                let value = compute(read, out);
                out.push(Stmt::SetProp {
                    object: obj,
                    setter: b.set.expect("checked"),
                    value,
                });
            }
            Place::Field {
                base,
                base_ty,
                name,
            } => {
                // The base is a property: read it whole into a temporary,
                // change the field there, and write the whole back.
                let tmp = self.temp(base_ty.clone());
                let a = axis(name);
                self.store(
                    base,
                    base_ty,
                    &mut |read_base, out| {
                        out.push(Stmt::Assign(LValue::Var(tmp), read_base));
                        let field = Expr::VecField(Box::new(Expr::Var(tmp)), a);
                        let value = compute(field, out);
                        out.push(Stmt::Assign(
                            LValue::VecField(Box::new(LValue::Var(tmp)), a),
                            value,
                        ));
                        Expr::Var(tmp)
                    },
                    out,
                );
            }
            Place::Local(_) | Place::Member { .. } => unreachable!("direct"),
        }
    }

    /// A place C can assign directly, with an expression that reads it.
    /// Objects are evaluated once, into `out`.
    fn direct(&mut self, place: &Place, out: &mut Vec<Stmt>) -> Option<(LValue, Expr)> {
        match place {
            Place::Local(i) => Some((LValue::Var(*i), Expr::Var(*i))),
            Place::Member {
                object,
                class,
                index,
            } => {
                let obj = self.expr(object);
                let obj = self.once(obj, object.ty.clone(), out);
                let ty = self.program.classes[*class].members[*index].ty.clone();
                Some((
                    LValue::Field {
                        object: obj.clone(),
                        class: *class,
                        field: *index,
                    },
                    Expr::Field {
                        object: Box::new(obj),
                        class: *class,
                        field: *index,
                        ty,
                    },
                ))
            }
            Place::Field { base, name, .. } => {
                if !is_direct(base) {
                    return None;
                }
                let (lv, read) = self.direct(base, out)?;
                let a = axis(name);
                Some((
                    LValue::VecField(Box::new(lv), a),
                    Expr::VecField(Box::new(read), a),
                ))
            }
            Place::NativeProp { .. } => None,
        }
    }

    fn exprs(&mut self, es: &[TExpr]) -> Vec<Expr> {
        es.iter().map(|e| self.expr(e)).collect()
    }

    fn expr(&mut self, e: &TExpr) -> Expr {
        match &e.kind {
            TExprKind::Const(v) => Expr::Const(v.clone(), e.ty.clone()),
            TExprKind::Local(i) => Expr::Var(*i),
            TExprKind::SelfRef => Expr::SelfNode,
            TExprKind::Member {
                object,
                class,
                index,
            } => Expr::Field {
                object: Box::new(self.expr(object)),
                class: *class,
                field: *index,
                ty: e.ty.clone(),
            },
            TExprKind::NativeProp {
                object,
                class,
                name,
            } => Expr::PropGet {
                object: Box::new(self.expr(object)),
                getter: bindings::prop(class, name).expect("checked").get,
                ty: e.ty.clone(),
            },
            TExprKind::Field { object, name } => {
                Expr::VecField(Box::new(self.expr(object)), axis(name))
            }
            TExprKind::Call {
                object,
                class,
                method,
                args,
            } => Expr::CallMethod {
                object: Box::new(self.expr(object)),
                class: *class,
                method: *method,
                virtual_call: self.overridden[*class][*method],
                args: self.exprs(args),
                ty: e.ty.clone(),
            },
            TExprKind::NativeCall {
                object,
                class,
                name,
                args,
            } => {
                let mut all = vec![self.expr(object)];
                all.extend(self.exprs(args));
                Expr::CallC {
                    func: bindings::method(class, name).expect("checked").c,
                    args: all,
                    ty: e.ty.clone(),
                }
            }
            TExprKind::BuiltinCall {
                receiver,
                name,
                args,
            } => {
                let mut all = vec![self.expr(receiver)];
                all.extend(self.exprs(args));
                Expr::CallC {
                    func: bindings::vector2_method(name).expect("checked"),
                    args: all,
                    ty: e.ty.clone(),
                }
            }
            TExprKind::Utility { name, args } => Expr::CallC {
                func: bindings::utility(name).expect("checked"),
                args: self.exprs(args),
                ty: e.ty.clone(),
            },
            TExprKind::Print(args) => Expr::Print(self.exprs(args)),
            TExprKind::Singleton { class, name, args } => {
                let b = bindings::singleton(class, name).expect("checked");
                let mut all = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    if i < b.actions {
                        let TExprKind::Const(ConstValue::String(action)) = &a.kind else {
                            unreachable!("checked")
                        };
                        all.push(Expr::Action(action.clone()));
                    } else {
                        all.push(self.expr(a));
                    }
                }
                Expr::CallC {
                    func: b.c,
                    args: all,
                    ty: e.ty.clone(),
                }
            }
            TExprKind::Construct(args) => {
                let x = self.expr(&args[0]);
                let y = self.expr(&args[1]);
                Expr::Vector2(Box::new(x), Box::new(y))
            }
            TExprKind::Convert(inner) => Expr::Convert {
                from: inner.ty.clone(),
                to: e.ty.clone(),
                value: Box::new(self.expr(inner)),
            },
            TExprKind::Unary(op, x) => Expr::Unary {
                op: *op,
                ty: e.ty.clone(),
                operand: Box::new(self.expr(x)),
            },
            TExprKind::Binary(op, l, r) => Expr::Binary {
                op: *op,
                left_ty: l.ty.clone(),
                right_ty: r.ty.clone(),
                ty: e.ty.clone(),
                lhs: Box::new(self.expr(l)),
                rhs: Box::new(self.expr(r)),
            },
            TExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => Expr::Ternary {
                cond: Box::new(self.expr(cond)),
                then: Box::new(self.expr(then)),
                otherwise: Box::new(self.expr(otherwise)),
                ty: e.ty.clone(),
            },
            TExprKind::GetNode { from, path } => {
                if self.cache_nodes && matches!(from.kind, TExprKind::SelfRef) {
                    if !self.new_caches.iter().any(|(p, _)| p == path) {
                        self.new_caches.push((path.clone(), e.ty.clone()));
                    }
                    // Patched to the cache field once all are known.
                    return Expr::GetNode {
                        from: Box::new(Expr::SelfNode),
                        path: format!("\0{path}"),
                    };
                }
                Expr::GetNode {
                    from: Box::new(self.expr(from)),
                    path: path.clone(),
                }
            }
            TExprKind::Is { value, class } => Expr::Is {
                value: Box::new(self.expr(value)),
                class: class.clone(),
            },
        }
    }
}

fn is_direct(place: &Place) -> bool {
    match place {
        Place::Local(_) | Place::Member { .. } => true,
        Place::Field { base, .. } => is_direct(base),
        Place::NativeProp { .. } => false,
    }
}

fn axis(name: &str) -> Axis {
    if name == "x" {
        Axis::X
    } else {
        Axis::Y
    }
}

/// `read op value`, converted back to the place's type.
fn combine(
    op: BinOp,
    read: Expr,
    place_ty: &Type,
    value: Expr,
    value_ty: &Type,
    result_ty: &Type,
) -> Expr {
    // The checker typed `place op value`, converting the place's side to a
    // float when the other side is one.
    let numeric_result = matches!(result_ty, Type::Float) && place_ty.is_int_like();
    let (left, left_ty) = if numeric_result {
        (
            Expr::Convert {
                from: place_ty.clone(),
                to: Type::Float,
                value: Box::new(read),
            },
            Type::Float,
        )
    } else {
        (read, place_ty.clone())
    };
    let combined = Expr::Binary {
        op,
        left_ty,
        right_ty: value_ty.clone(),
        ty: result_ty.clone(),
        lhs: Box::new(left),
        rhs: Box::new(value),
    };
    if result_ty == place_ty || (result_ty.is_int_like() && place_ty.is_int_like()) {
        combined
    } else {
        Expr::Convert {
            from: result_ty.clone(),
            to: place_ty.clone(),
            value: Box::new(combined),
        }
    }
}

fn and(a: Expr, b: Expr) -> Expr {
    Expr::Binary {
        op: BinOp::And,
        left_ty: Type::Bool,
        right_ty: Type::Bool,
        ty: Type::Bool,
        lhs: Box::new(a),
        rhs: Box::new(b),
    }
}

fn or(a: Expr, b: Expr) -> Expr {
    Expr::Binary {
        op: BinOp::Or,
        left_ty: Type::Bool,
        right_ty: Type::Bool,
        ty: Type::Bool,
        lhs: Box::new(a),
        rhs: Box::new(b),
    }
}

/// The value a variable of this type starts with.
pub fn zero(ty: &Type) -> Expr {
    let v = match ty {
        Type::Bool => ConstValue::Bool(false),
        Type::Int | Type::Enum(_) => ConstValue::Int(0),
        Type::Float => ConstValue::Float(0.0),
        Type::Vector2 => ConstValue::Vector2(0.0, 0.0),
        _ => ConstValue::Nil,
    };
    Expr::Const(v, ty.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::{check, ScriptInput};

    fn lower_src(sources: &[(&str, &str)]) -> ir::Program {
        let inputs = sources
            .iter()
            .map(|(res, src)| ScriptInput {
                res: res.to_string(),
                source: src.to_string(),
                attachments: Vec::new(),
            })
            .collect();
        let typed = check(inputs).unwrap_or_else(|e| panic!("{e:?}"));
        lower(&typed)
    }

    fn body<'a>(p: &'a ir::Program, method: &str) -> &'a [Stmt] {
        &p.classes[0]
            .methods
            .iter()
            .find(|m| m.name == method)
            .unwrap()
            .body
    }

    #[test]
    fn property_assignments_use_setters() {
        let p = lower_src(&[(
            "res://a.gd",
            "extends Node2D\nfunc f(d: Vector2) -> void:\n\tposition += d\n",
        )]);
        let [Stmt::SetProp {
            object: Expr::SelfNode,
            setter: "gd_node2d_set_position",
            value:
                Expr::Binary {
                    op: BinOp::Add,
                    lhs,
                    ..
                },
        }] = body(&p, "f")
        else {
            panic!("{:#?}", body(&p, "f"))
        };
        assert!(matches!(
            **lhs,
            Expr::PropGet {
                getter: "gd_node2d_get_position",
                ..
            }
        ));
    }

    #[test]
    fn fields_of_properties_are_written_back() {
        let p = lower_src(&[(
            "res://a.gd",
            "extends Node2D\nfunc f() -> void:\n\tposition.y -= 2\n",
        )]);
        let b = body(&p, "f");
        // tmp = get_position(); tmp.y = tmp.y - 2.0; set_position(tmp)
        assert_eq!(b.len(), 3, "{b:#?}");
        assert!(matches!(&b[0], Stmt::Assign(LValue::Var(t), Expr::PropGet { .. }) if *t == 0));
        assert!(matches!(
            &b[1],
            Stmt::Assign(LValue::VecField(_, Axis::Y), Expr::Binary { .. })
        ));
        assert!(matches!(
            &b[2],
            Stmt::SetProp {
                value: Expr::Var(0),
                ..
            }
        ));
        assert!(p.classes[0].methods[0].vars[0].temp);
    }

    #[test]
    fn members_and_their_fields_assign_directly() {
        let p = lower_src(&[(
            "res://a.gd",
            "extends Node2D\nvar v: Vector2\nvar n: int\nfunc f() -> void:\n\tv.x = 1\n\tn += 1.5\n",
        )]);
        let b = body(&p, "f");
        assert!(
            matches!(&b[0], Stmt::Assign(LValue::VecField(inner, Axis::X), _) if matches!(**inner, LValue::Field { field: 0, .. }))
        );
        // int += float is computed as a float and truncated back.
        let Stmt::Assign(
            LValue::Field { field: 1, .. },
            Expr::Convert {
                from: Type::Float,
                to: Type::Int,
                ..
            },
        ) = &b[1]
        else {
            panic!("{:#?}", b[1])
        };
    }

    #[test]
    fn node_paths_from_self_are_cached() {
        let p = lower_src(&[(
            "res://a.gd",
            "extends Node2D\nfunc f() -> void:\n\tvar a := $Arm.get_parent()\n\tvar b := $Arm.get_parent()\n",
        )]);
        let c = &p.classes[0];
        assert_eq!(c.fields.last().unwrap().name, "_node0_Arm");
        assert_eq!(c.fields.len(), 1);
        let [Stmt::Assign(_, Expr::GetNode { path, .. })] = &c.ready_vars.body[..] else {
            panic!("{:#?}", c.ready_vars.body)
        };
        assert_eq!(path, "Arm");
        let Stmt::Assign(_, Expr::CallC { args, .. }) = &body(&p, "f")[1] else {
            panic!()
        };
        assert!(matches!(args[0], Expr::Field { field: 0, .. }));
    }

    #[test]
    fn cache_names_avoid_declared_fields() {
        let p = lower_src(&[(
            "res://a.gd",
            "extends Node2D\nvar _node0_Arm := 1\nfunc f() -> Node:\n\treturn $Arm\n",
        )]);
        let names: Vec<&str> = p.classes[0]
            .fields
            .iter()
            .map(|f| f.name.as_str())
            .collect();
        assert_eq!(names, ["_node0_Arm", "__node0_Arm"]);
    }

    #[test]
    fn cached_nodes_are_ready_before_onready_values() {
        let p = lower_src(&[(
            "res://a.gd",
            "extends Node2D\n@onready var p := arm_parent()\n\
             func arm_parent() -> Node:\n\treturn $A/B.get_parent()\n\
             func f() -> Node:\n\treturn $A_B.get_parent()\n",
        )]);
        let c = &p.classes[0];
        // `$A/B` and `$A_B` get fields of their own.
        let names: Vec<&str> = c.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["p", "_node0_A_B", "_node1_A_B"]);
        // Both caches are filled before `p` calls the method that reads one.
        let fields: Vec<usize> = c
            .ready_vars
            .body
            .iter()
            .map(|s| match s {
                Stmt::Assign(LValue::Field { field, .. }, _) => *field,
                other => panic!("{other:#?}"),
            })
            .collect();
        assert_eq!(fields, [1, 2, 0]);
    }

    #[test]
    fn range_arguments_run_in_order() {
        let p = lower_src(&[(
            "res://a.gd",
            "extends Node2D\nvar n: int\nfunc g() -> int:\n\tn += 1\n\treturn n\n\
             func f() -> void:\n\tfor i in range(n, g()):\n\t\tpass\n",
        )]);
        let b = body(&p, "f");
        // start (n) is saved before end (g()) runs.
        assert!(
            matches!(&b[0], Stmt::Assign(LValue::Var(_), Expr::Field { .. })),
            "{b:#?}"
        );
        assert!(matches!(
            &b[1],
            Stmt::Assign(LValue::Var(_), Expr::CallMethod { .. })
        ));
        assert!(matches!(
            &b[2],
            Stmt::For {
                start: Expr::Var(_),
                ..
            }
        ));
    }

    #[test]
    fn loops_and_match() {
        let p = lower_src(&[(
            "res://a.gd",
            "extends Node2D\nfunc g() -> int:\n\treturn 3\n\
             func f() -> int:\n\tvar t := 0\n\tfor i in range(g()):\n\t\tt += i\n\
             \tmatch t:\n\t\t1, 2:\n\t\t\treturn 1\n\t\tvar other when other > 3:\n\t\t\treturn other\n\
             \treturn 0\n",
        )]);
        let b = body(&p, "f");
        // t = 0; end temp = g(); for; bind; if-chain; return
        assert!(matches!(
            &b[1],
            Stmt::Assign(LValue::Var(_), Expr::CallMethod { .. })
        ));
        assert!(matches!(
            &b[2],
            Stmt::For {
                end: Expr::Var(_),
                step: Expr::Const(..),
                ..
            }
        ));
        assert!(matches!(&b[3], Stmt::Assign(LValue::Var(_), Expr::Var(0))));
        let Stmt::If { otherwise, .. } = &b[4] else {
            panic!("{:#?}", b[4])
        };
        assert!(matches!(&otherwise[0], Stmt::If { otherwise, .. } if otherwise.is_empty()));
    }

    #[test]
    fn overridden_methods_are_virtual() {
        let p = lower_src(&[
            ("res://base.gd", "class_name Base extends Node2D\nfunc a() -> void:\n\tpass\nfunc b() -> void:\n\ta()\n"),
            ("res://sub.gd", "extends Base\nfunc a() -> void:\n\tpass\n"),
        ]);
        let base = &p.classes[0];
        assert!(base.methods[0].is_virtual);
        assert!(!base.methods[1].is_virtual);
        let [Stmt::Expr(Expr::CallMethod {
            virtual_call: true, ..
        })] = &base.methods[1].body[..]
        else {
            panic!()
        };
    }

    #[test]
    fn lowers_the_test_project() {
        let p = lower_src(&[
            (
                "res://player.gd",
                include_str!("../../../tests/projects/player/player.gd"),
            ),
            (
                "res://enemy.gd",
                include_str!("../../../tests/projects/player/enemy.gd"),
            ),
        ]);
        let player = &p.classes[0];
        // speed and run_speed start at their defaults; shadow is @onready.
        assert_eq!(player.init.body.len(), 3);
        assert_eq!(player.ready_vars.body.len(), 1);
    }
}

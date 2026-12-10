//! parser.rs
//! A recursive-descent parser from tokens to the syntax tree in `ast`.
//!
//! Expressions use precedence climbing with Godot's own operator order
//! (see `Prec`). Features the compiler can't handle yet, such as lambdas,
//! `await`, `super` and inner classes, are reported here with a clear
//! message instead of a confusing syntax error.

use crate::ast::*;
use crate::diagnostic::{Diagnostic, Pos};
use crate::lexer::{self, Tok, Token};

/// Parse a whole `.gd` file.
pub fn parse(source: &str) -> Result<Script, Diagnostic> {
    let tokens = lexer::lex(source)?;
    Parser { tokens, i: 0 }.script()
}

/// Parse a single expression, for tests and tools.
pub fn parse_expr(source: &str) -> Result<Expr, Diagnostic> {
    let tokens = lexer::lex(source)?;
    let mut p = Parser { tokens, i: 0 };
    let e = p.expr()?;
    p.skip_newlines();
    p.expect(&Tok::Eof, "the end of the expression")?;
    Ok(e)
}

/// Binding strength, weakest first, as in Godot's gdscript_parser.cpp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Prec {
    Lowest,
    Cast,
    Ternary,
    Or,
    And,
    Not,
    In,
    Comparison,
    BitOr,
    BitXor,
    BitAnd,
    Shift,
    Add,
    Mul,
    Sign,
    BitNot,
    Power,
    TypeTest,
}

struct Parser {
    tokens: Vec<Token>,
    i: usize,
}

type PResult<T> = Result<T, Diagnostic>;

fn unsupported<T>(pos: Pos, what: &str) -> PResult<T> {
    Err(Diagnostic::new(
        pos,
        format!("{what} is not supported by gd2nds yet"),
    ))
}

impl Parser {
    // -----------------------------------------------------------------
    // Token helpers

    fn peek(&self) -> &Tok {
        &self.tokens[self.i].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        let i = (self.i + n).min(self.tokens.len() - 1);
        &self.tokens[i].tok
    }

    fn pos(&self) -> Pos {
        self.tokens[self.i].pos
    }

    fn bump(&mut self) -> Token {
        let t = self.tokens[self.i].clone();
        if self.i < self.tokens.len() - 1 {
            self.i += 1;
        }
        t
    }

    fn at(&self, tok: &Tok) -> bool {
        self.peek() == tok
    }

    fn eat(&mut self, tok: &Tok) -> bool {
        if self.at(tok) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, tok: &Tok, what: &str) -> PResult<Token> {
        if self.at(tok) {
            Ok(self.bump())
        } else {
            self.error_here(format!("expected {what}, found {}", self.peek().describe()))
        }
    }

    fn error_here<T>(&self, message: impl Into<String>) -> PResult<T> {
        Err(Diagnostic::new(self.pos(), message))
    }

    fn ident(&mut self, what: &str) -> PResult<Name> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::Ident(name) => {
                self.bump();
                Ok(Name { name, pos })
            }
            other => Err(Diagnostic::new(
                pos,
                format!("expected {what}, found {}", other.describe()),
            )),
        }
    }

    /// A name after `.`, where keywords are allowed: `dict.if`.
    fn attr_name(&mut self) -> PResult<Name> {
        let pos = self.pos();
        if let Tok::Ident(_) = self.peek() {
            return self.ident("a name after '.'");
        }
        let text = self.peek().describe();
        match text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
            Some(word) if word.chars().all(|c| c.is_alphanumeric() || c == '_') => {
                let name = word.to_string();
                self.bump();
                Ok(Name { name, pos })
            }
            _ => self.error_here(format!("expected a name after '.', found {text}")),
        }
    }

    fn skip_newlines(&mut self) {
        while self.eat(&Tok::Newline) {}
    }

    /// The end of a simple statement: a newline, a `;`, or the end of a
    /// block that closes on the same line.
    fn end_statement(&mut self) -> PResult<()> {
        match self.peek() {
            Tok::Newline => {
                self.bump();
                Ok(())
            }
            Tok::Semicolon => {
                while self.eat(&Tok::Semicolon) {}
                self.eat(&Tok::Newline);
                Ok(())
            }
            Tok::Dedent | Tok::Eof => Ok(()),
            other => self.error_here(format!(
                "expected the end of the line, found {}",
                other.describe()
            )),
        }
    }

    // -----------------------------------------------------------------
    // The file and its members

    fn script(mut self) -> PResult<Script> {
        let mut script = Script {
            extends: None,
            class_name: None,
            annotations: Vec::new(),
            members: Vec::new(),
        };
        let mut pending: Vec<Annotation> = Vec::new();
        let mut seen_member = false;

        loop {
            self.skip_newlines();
            let pos = self.pos();
            match self.peek().clone() {
                Tok::Eof => break,
                Tok::Annotation(name) if name.starts_with("warning_ignore") => {
                    self.annotation()?;
                    self.eat(&Tok::Newline);
                }
                Tok::Annotation(_) => {
                    let a = self.annotation()?;
                    // Annotations on their own line before any member
                    // (such as @tool) belong to the file.
                    let file_level = matches!(a.name.as_str(), "tool" | "icon" | "static_unload")
                        || (!seen_member && a.name == "abstract");
                    if file_level {
                        script.annotations.push(a);
                    } else {
                        pending.push(a);
                    }
                    if self.at(&Tok::Newline) {
                        self.bump();
                    }
                }
                Tok::Extends => {
                    if script.extends.is_some() {
                        return self.error_here("the script already has an 'extends'");
                    }
                    self.bump();
                    script.extends = Some(self.extends_target()?);
                    self.end_statement()?;
                }
                Tok::ClassName => {
                    if script.class_name.is_some() {
                        return self.error_here("the script already has a 'class_name'");
                    }
                    self.bump();
                    script.class_name = Some(self.ident("a class name")?);
                    // `class_name Foo extends Bar` on one line.
                    if self.eat(&Tok::Extends) {
                        if script.extends.is_some() {
                            return self.error_here("the script already has an 'extends'");
                        }
                        script.extends = Some(self.extends_target()?);
                    }
                    self.end_statement()?;
                }
                Tok::Static if self.peek_at(1) == &Tok::Func || self.peek_at(1) == &Tok::Var => {
                    self.bump();
                    seen_member = true;
                    let annotations = std::mem::take(&mut pending);
                    if self.at(&Tok::Func) {
                        let mut f = self.func(annotations)?;
                        f.is_static = true;
                        f.pos = pos;
                        script.members.push(Member::Func(f));
                    } else {
                        let mut v = self.var_decl(annotations, true)?;
                        v.is_static = true;
                        v.pos = pos;
                        script.members.push(Member::Var(v));
                    }
                }
                Tok::Var => {
                    seen_member = true;
                    let annotations = std::mem::take(&mut pending);
                    let v = self.var_decl(annotations, true)?;
                    script.members.push(Member::Var(v));
                }
                Tok::Const => {
                    seen_member = true;
                    self.no_annotations(&mut pending, "a constant")?;
                    let c = self.const_decl()?;
                    script.members.push(Member::Const(c));
                }
                Tok::Func => {
                    seen_member = true;
                    let annotations = std::mem::take(&mut pending);
                    let f = self.func(annotations)?;
                    script.members.push(Member::Func(f));
                }
                Tok::Signal => {
                    seen_member = true;
                    self.no_annotations(&mut pending, "a signal")?;
                    let s = self.signal()?;
                    script.members.push(Member::Signal(s));
                }
                Tok::Enum => {
                    seen_member = true;
                    self.no_annotations(&mut pending, "an enum")?;
                    let e = self.enum_decl()?;
                    script.members.push(Member::Enum(e));
                }
                Tok::Str(_) => {
                    // A bare string works as a comment.
                    self.bump();
                    self.end_statement()?;
                }
                Tok::Class => return unsupported(pos, "an inner class"),
                Tok::Indent => return self.error_here("unexpected indentation"),
                other => {
                    return self.error_here(format!(
                        "expected a declaration such as 'var' or 'func', found {}",
                        other.describe()
                    ))
                }
            }
        }

        if let Some(a) = pending.first() {
            return Err(Diagnostic::new(
                a.pos,
                format!("@{} is not followed by anything it can apply to", a.name),
            ));
        }
        Ok(script)
    }

    fn no_annotations(&self, pending: &mut [Annotation], what: &str) -> PResult<()> {
        match pending.first() {
            Some(a) => Err(Diagnostic::new(
                a.pos,
                format!("@{} can't be used on {what}", a.name),
            )),
            None => Ok(()),
        }
    }

    fn extends_target(&mut self) -> PResult<Extends> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::Str(path) => {
                self.bump();
                if self.at(&Tok::Dot) {
                    return unsupported(self.pos(), "extending an inner class of another script");
                }
                Ok(Extends::Path(path, pos))
            }
            Tok::Ident(_) => {
                let mut name = self.ident("a class name")?;
                while self.eat(&Tok::Dot) {
                    let part = self.ident("a class name")?;
                    name.name = format!("{}.{}", name.name, part.name);
                }
                Ok(Extends::Class(name))
            }
            other => self.error_here(format!(
                "expected a class name or a script path after 'extends', found {}",
                other.describe()
            )),
        }
    }

    fn annotation(&mut self) -> PResult<Annotation> {
        let pos = self.pos();
        let Tok::Annotation(name) = self.bump().tok else {
            unreachable!()
        };
        let mut args = Vec::new();
        if self.eat(&Tok::LParen) {
            while !self.at(&Tok::RParen) {
                args.push(self.expr()?);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(&Tok::RParen, "')' after the annotation's arguments")?;
        }
        Ok(Annotation { name, args, pos })
    }

    fn type_ref(&mut self) -> PResult<TypeRef> {
        let pos = self.pos();
        let mut name = if self.eat(&Tok::Void) {
            "void".to_string()
        } else {
            self.ident("a type")?.name
        };
        while self.at(&Tok::Dot) {
            self.bump();
            name.push('.');
            name.push_str(&self.ident("a type")?.name);
        }
        let mut args = Vec::new();
        if self.eat(&Tok::LBracket) {
            loop {
                args.push(self.type_ref()?);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(&Tok::RBracket, "']' after the type's arguments")?;
        }
        Ok(TypeRef { name, args, pos })
    }

    /// `: Type`, `:=` or nothing, after a declared name.
    fn decl_type(&mut self) -> PResult<DeclType> {
        if self.at(&Tok::Colon) {
            if self.peek_at(1) == &Tok::Assign {
                self.bump();
                return Ok(DeclType::Inferred);
            }
            // `var x:` followed by a newline starts a setter/getter block.
            if matches!(self.peek_at(1), Tok::Newline) {
                return Ok(DeclType::Untyped);
            }
            self.bump();
            return Ok(DeclType::Explicit(self.type_ref()?));
        }
        Ok(DeclType::Untyped)
    }

    fn var_decl(&mut self, annotations: Vec<Annotation>, member: bool) -> PResult<VarDecl> {
        let pos = self.pos();
        self.expect(&Tok::Var, "'var'")?;
        let name = self.ident("a variable name")?;
        let ty = self.decl_type()?;
        let value = if self.eat(&Tok::Assign) {
            Some(self.expr()?)
        } else {
            if ty == DeclType::Inferred {
                return self.error_here(format!(
                    "'{}' uses ':=' but has no value to infer its type from",
                    name.name
                ));
            }
            None
        };
        if self.at(&Tok::Colon) {
            if member {
                return unsupported(self.pos(), "a property with 'set' or 'get'");
            }
            return self.error_here("expected the end of the line, found ':'");
        }
        self.end_statement()?;
        Ok(VarDecl {
            name: name.name,
            ty,
            value,
            annotations,
            is_static: false,
            pos,
        })
    }

    fn const_decl(&mut self) -> PResult<ConstDecl> {
        let pos = self.pos();
        self.expect(&Tok::Const, "'const'")?;
        let name = self.ident("a constant name")?;
        let ty = self.decl_type()?;
        self.expect(&Tok::Assign, "'=' and the constant's value")?;
        let value = self.expr()?;
        self.end_statement()?;
        Ok(ConstDecl {
            name: name.name,
            ty,
            value,
            pos,
        })
    }

    fn params(&mut self) -> PResult<Vec<Param>> {
        self.expect(&Tok::LParen, "'('")?;
        let mut params = Vec::new();
        while !self.at(&Tok::RParen) {
            let name = self.ident("a parameter name")?;
            let ty = self.decl_type()?;
            let default = if self.eat(&Tok::Assign) {
                Some(self.expr()?)
            } else {
                if ty == DeclType::Inferred {
                    return self.error_here(format!(
                        "parameter '{}' uses ':=' but has no default value",
                        name.name
                    ));
                }
                None
            };
            params.push(Param {
                name: name.name,
                ty,
                default,
                pos: name.pos,
            });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen, "')' after the parameters")?;
        Ok(params)
    }

    fn func(&mut self, annotations: Vec<Annotation>) -> PResult<FuncDecl> {
        let pos = self.pos();
        self.expect(&Tok::Func, "'func'")?;
        let name = self.ident("a function name")?;
        let params = self.params()?;
        let ret = if self.eat(&Tok::Arrow) {
            Some(self.type_ref()?)
        } else {
            None
        };
        self.expect(&Tok::Colon, "':' after the function's signature")?;
        let body = self.block()?;
        Ok(FuncDecl {
            name: name.name,
            params,
            ret,
            body,
            is_static: false,
            annotations,
            pos,
        })
    }

    fn signal(&mut self) -> PResult<SignalDecl> {
        let pos = self.pos();
        self.expect(&Tok::Signal, "'signal'")?;
        let name = self.ident("a signal name")?;
        let params = if self.at(&Tok::LParen) {
            self.params()?
        } else {
            Vec::new()
        };
        self.end_statement()?;
        Ok(SignalDecl {
            name: name.name,
            params,
            pos,
        })
    }

    fn enum_decl(&mut self) -> PResult<EnumDecl> {
        let pos = self.pos();
        self.expect(&Tok::Enum, "'enum'")?;
        let name = match self.peek() {
            Tok::Ident(_) => Some(self.ident("an enum name")?.name),
            _ => None,
        };
        self.expect(&Tok::LBrace, "'{' to start the enum's values")?;
        let mut values = Vec::new();
        while !self.at(&Tok::RBrace) {
            let n = self.ident("an enum value name")?;
            let value = if self.eat(&Tok::Assign) {
                Some(self.expr()?)
            } else {
                None
            };
            values.push(EnumValue {
                name: n.name,
                value,
                pos: n.pos,
            });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RBrace, "'}' after the enum's values")?;
        self.end_statement()?;
        Ok(EnumDecl { name, values, pos })
    }

    // -----------------------------------------------------------------
    // Statements

    /// The body after a `:`: an indented block, or statements on the same
    /// line such as `if x: return`.
    fn block(&mut self) -> PResult<Block> {
        if self.eat(&Tok::Newline) {
            if !self.eat(&Tok::Indent) {
                return self.error_here("expected an indented block");
            }
            let mut stmts = Vec::new();
            loop {
                self.skip_newlines();
                if self.eat(&Tok::Dedent) || self.at(&Tok::Eof) {
                    break;
                }
                stmts.push(self.statement()?);
            }
            if stmts.is_empty() {
                return self.error_here("expected an indented block");
            }
            Ok(stmts)
        } else {
            // One line: simple statements separated by `;`.
            let mut stmts = vec![self.statement()?];
            while !matches!(self.tokens[self.i - 1].tok, Tok::Newline)
                && !matches!(self.peek(), Tok::Newline | Tok::Dedent | Tok::Eof)
            {
                stmts.push(self.statement()?);
            }
            Ok(stmts)
        }
    }

    fn statement(&mut self) -> PResult<Stmt> {
        let pos = self.pos();
        let kind = match self.peek().clone() {
            Tok::Var => StmtKind::Var(self.var_decl(Vec::new(), false)?),
            Tok::Const => StmtKind::Const(self.const_decl()?),
            Tok::If => self.if_statement()?,
            Tok::While => {
                self.bump();
                let cond = self.expr()?;
                self.expect(&Tok::Colon, "':' after the condition")?;
                let body = self.block()?;
                StmtKind::While { cond, body }
            }
            Tok::For => {
                self.bump();
                let var = self.ident("a loop variable")?;
                let var_type = if self.eat(&Tok::Colon) {
                    Some(self.type_ref()?)
                } else {
                    None
                };
                self.expect(&Tok::In, "'in'")?;
                let iter = self.expr()?;
                self.expect(&Tok::Colon, "':' after the loop's range")?;
                let body = self.block()?;
                StmtKind::For {
                    var,
                    var_type,
                    iter,
                    body,
                }
            }
            Tok::Match => self.match_statement()?,
            Tok::Return => {
                self.bump();
                let value = if matches!(
                    self.peek(),
                    Tok::Newline | Tok::Semicolon | Tok::Dedent | Tok::Eof
                ) {
                    None
                } else {
                    Some(self.expr()?)
                };
                self.end_statement()?;
                StmtKind::Return(value)
            }
            Tok::Break => {
                self.bump();
                self.end_statement()?;
                StmtKind::Break
            }
            Tok::Continue => {
                self.bump();
                self.end_statement()?;
                StmtKind::Continue
            }
            Tok::Pass => {
                self.bump();
                self.end_statement()?;
                StmtKind::Pass
            }
            Tok::Breakpoint => {
                self.bump();
                self.end_statement()?;
                StmtKind::Breakpoint
            }
            Tok::Assert => {
                self.bump();
                self.expect(&Tok::LParen, "'(' after 'assert'")?;
                let cond = self.expr()?;
                let message = if self.eat(&Tok::Comma) && !self.at(&Tok::RParen) {
                    let m = self.expr()?;
                    self.eat(&Tok::Comma);
                    Some(m)
                } else {
                    None
                };
                self.expect(&Tok::RParen, "')'")?;
                self.end_statement()?;
                StmtKind::Assert { cond, message }
            }
            Tok::Func => return unsupported(pos, "a lambda or nested function"),
            Tok::Class => return unsupported(pos, "an inner class"),
            Tok::Annotation(name) if name.starts_with("warning_ignore") => {
                // Warning controls only matter to Godot's editor.
                self.annotation()?;
                self.eat(&Tok::Newline);
                return self.statement();
            }
            Tok::Annotation(name) => {
                return self.error_here(format!("@{name} can't be used inside a function"))
            }
            Tok::Indent => return self.error_here("unexpected indentation"),
            _ => {
                let target = self.expr()?;
                let op = match self.peek() {
                    Tok::Assign => Some(None),
                    Tok::PlusAssign => Some(Some(BinOp::Add)),
                    Tok::MinusAssign => Some(Some(BinOp::Sub)),
                    Tok::StarAssign => Some(Some(BinOp::Mul)),
                    Tok::SlashAssign => Some(Some(BinOp::Div)),
                    Tok::PercentAssign => Some(Some(BinOp::Mod)),
                    Tok::StarStarAssign => Some(Some(BinOp::Pow)),
                    Tok::AmpAssign => Some(Some(BinOp::BitAnd)),
                    Tok::PipeAssign => Some(Some(BinOp::BitOr)),
                    Tok::CaretAssign => Some(Some(BinOp::BitXor)),
                    Tok::ShlAssign => Some(Some(BinOp::Shl)),
                    Tok::ShrAssign => Some(Some(BinOp::Shr)),
                    _ => None,
                };
                let kind = match op {
                    Some(op) => {
                        self.bump();
                        let value = self.expr()?;
                        StmtKind::Assign { target, op, value }
                    }
                    None => StmtKind::Expr(target),
                };
                self.end_statement()?;
                kind
            }
        };
        Ok(Stmt { kind, pos })
    }

    fn if_statement(&mut self) -> PResult<StmtKind> {
        self.expect(&Tok::If, "'if'")?;
        let mut branches = Vec::new();
        let cond = self.expr()?;
        self.expect(&Tok::Colon, "':' after the condition")?;
        branches.push((cond, self.block()?));
        let mut else_block = None;
        loop {
            self.skip_newlines_before(&[Tok::Elif, Tok::Else]);
            if self.eat(&Tok::Elif) {
                let cond = self.expr()?;
                self.expect(&Tok::Colon, "':' after the condition")?;
                branches.push((cond, self.block()?));
            } else if self.eat(&Tok::Else) {
                self.expect(&Tok::Colon, "':' after 'else'")?;
                else_block = Some(self.block()?);
                break;
            } else {
                break;
            }
        }
        Ok(StmtKind::If {
            branches,
            else_block,
        })
    }

    /// Skip blank lines only if one of `toks` follows them, so `elif` and
    /// `else` can follow an `if` without eating the next statement's newline.
    fn skip_newlines_before(&mut self, toks: &[Tok]) {
        let mut j = self.i;
        while self.tokens[j].tok == Tok::Newline {
            j += 1;
        }
        if toks.contains(&self.tokens[j].tok) {
            self.i = j;
        }
    }

    fn match_statement(&mut self) -> PResult<StmtKind> {
        self.expect(&Tok::Match, "'match'")?;
        let subject = self.expr()?;
        self.expect(&Tok::Colon, "':' after the match value")?;
        self.expect(&Tok::Newline, "a new line after 'match ...:'")?;
        self.expect(&Tok::Indent, "an indented list of patterns")?;
        let mut arms = Vec::new();
        if self.at(&Tok::Pass) {
            // `match x:` with only `pass` in it.
            self.bump();
            self.end_statement()?;
            self.skip_newlines();
            self.expect(&Tok::Dedent, "the end of the match")?;
            return Ok(StmtKind::Match { subject, arms });
        }
        loop {
            self.skip_newlines();
            if self.eat(&Tok::Dedent) || self.at(&Tok::Eof) {
                break;
            }
            let pos = self.pos();
            let mut patterns = vec![self.pattern()?];
            while self.eat(&Tok::Comma) {
                patterns.push(self.pattern()?);
            }
            let guard = if self.eat(&Tok::When) {
                Some(self.expr()?)
            } else {
                None
            };
            self.expect(&Tok::Colon, "':' after the pattern")?;
            let body = self.block()?;
            arms.push(MatchArm {
                patterns,
                guard,
                body,
                pos,
            });
        }
        if arms.is_empty() {
            return self.error_here("a match needs at least one pattern");
        }
        Ok(StmtKind::Match { subject, arms })
    }

    fn pattern(&mut self) -> PResult<Pattern> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::Ident(name) if name == "_" => {
                self.bump();
                Ok(Pattern::Wildcard(pos))
            }
            Tok::Var => {
                self.bump();
                Ok(Pattern::Bind(self.ident("a name to bind")?))
            }
            Tok::LBracket => unsupported(pos, "an array pattern in 'match'"),
            Tok::LBrace => unsupported(pos, "a dictionary pattern in 'match'"),
            _ => Ok(Pattern::Value(self.expr_prec(Prec::Ternary)?)),
        }
    }

    // -----------------------------------------------------------------
    // Expressions

    fn expr(&mut self) -> PResult<Expr> {
        self.expr_prec(Prec::Lowest)
    }

    /// Parse an expression whose operators all bind at least as tightly as
    /// `min`.
    fn expr_prec(&mut self, min: Prec) -> PResult<Expr> {
        let mut left = self.prefix()?;
        loop {
            let pos = left.pos;
            let tok = self.peek().clone();
            // Binary operators: (precedence, op).
            let bin = match tok {
                Tok::Or | Tok::PipePipe => Some((Prec::Or, BinOp::Or)),
                Tok::And | Tok::AmpAmp => Some((Prec::And, BinOp::And)),
                Tok::In => Some((Prec::In, BinOp::In)),
                Tok::Not if self.peek_at(1) == &Tok::In => Some((Prec::In, BinOp::NotIn)),
                Tok::Eq => Some((Prec::Comparison, BinOp::Eq)),
                Tok::Ne => Some((Prec::Comparison, BinOp::Ne)),
                Tok::Lt => Some((Prec::Comparison, BinOp::Lt)),
                Tok::Le => Some((Prec::Comparison, BinOp::Le)),
                Tok::Gt => Some((Prec::Comparison, BinOp::Gt)),
                Tok::Ge => Some((Prec::Comparison, BinOp::Ge)),
                Tok::Pipe => Some((Prec::BitOr, BinOp::BitOr)),
                Tok::Caret => Some((Prec::BitXor, BinOp::BitXor)),
                Tok::Amp => Some((Prec::BitAnd, BinOp::BitAnd)),
                Tok::Shl => Some((Prec::Shift, BinOp::Shl)),
                Tok::Shr => Some((Prec::Shift, BinOp::Shr)),
                Tok::Plus => Some((Prec::Add, BinOp::Add)),
                Tok::Minus => Some((Prec::Add, BinOp::Sub)),
                Tok::Star => Some((Prec::Mul, BinOp::Mul)),
                Tok::Slash => Some((Prec::Mul, BinOp::Div)),
                Tok::Percent => Some((Prec::Mul, BinOp::Mod)),
                Tok::StarStar => Some((Prec::Power, BinOp::Pow)),
                _ => None,
            };
            if let Some((prec, op)) = bin {
                if prec < min {
                    break;
                }
                self.bump();
                if op == BinOp::NotIn {
                    self.bump();
                }
                // All of Godot's binary operators are left-associative,
                // `**` included; comparisons chain left to right as well.
                let right = self.expr_prec(next_prec(prec))?;
                left = Expr {
                    kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                    pos,
                };
                continue;
            }
            match tok {
                Tok::Is if Prec::TypeTest >= min => {
                    self.bump();
                    let negated = self.eat(&Tok::Not);
                    let ty = self.type_ref()?;
                    left = Expr {
                        kind: ExprKind::Is {
                            value: Box::new(left),
                            ty,
                            negated,
                        },
                        pos,
                    };
                }
                Tok::If if Prec::Ternary >= min => {
                    self.bump();
                    let cond = self.expr_prec(next_prec(Prec::Ternary))?;
                    self.expect(&Tok::Else, "'else' in the conditional expression")?;
                    // Right-associative: `a if x else b if y else c`.
                    let otherwise = self.expr_prec(Prec::Ternary)?;
                    left = Expr {
                        kind: ExprKind::Ternary {
                            cond: Box::new(cond),
                            then: Box::new(left),
                            otherwise: Box::new(otherwise),
                        },
                        pos,
                    };
                }
                Tok::As if Prec::Cast >= min => {
                    self.bump();
                    let ty = self.type_ref()?;
                    left = Expr {
                        kind: ExprKind::As(Box::new(left), ty),
                        pos,
                    };
                }
                _ => break,
            }
        }
        Ok(left)
    }

    /// A unary operator and its operand, or a primary expression with its
    /// calls, attributes and subscripts.
    fn prefix(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        let unary = match self.peek() {
            Tok::Minus => Some((Prec::Sign, UnaryOp::Neg)),
            Tok::Plus => Some((Prec::Sign, UnaryOp::Plus)),
            Tok::Tilde => Some((Prec::BitNot, UnaryOp::BitNot)),
            Tok::Not | Tok::Bang => Some((Prec::Not, UnaryOp::Not)),
            _ => None,
        };
        // A unary operator at the start of an operand always applies,
        // as in `2 ** -1`; its operand binds at the operator's own level.
        if let Some((prec, op)) = unary {
            self.bump();
            let operand = self.expr_prec(prec)?;
            // Fold `-5` into a literal so `-2147483648` fits in an int.
            return Ok(match (op, operand.kind) {
                (UnaryOp::Neg, ExprKind::Int(n)) => Expr {
                    kind: ExprKind::Int(n.wrapping_neg()),
                    pos,
                },
                (UnaryOp::Neg, ExprKind::Float(n)) => Expr {
                    kind: ExprKind::Float(-n),
                    pos,
                },
                (op, kind) => Expr {
                    kind: ExprKind::Unary(
                        op,
                        Box::new(Expr {
                            kind,
                            pos: operand.pos,
                        }),
                    ),
                    pos,
                },
            });
        }
        let primary = self.primary()?;
        self.postfix(primary)
    }

    fn postfix(&mut self, mut e: Expr) -> PResult<Expr> {
        loop {
            match self.peek() {
                Tok::LParen => {
                    self.bump();
                    let args = self.args(Tok::RParen)?;
                    let pos = e.pos;
                    e = Expr {
                        kind: ExprKind::Call {
                            callee: Box::new(e),
                            args,
                        },
                        pos,
                    };
                }
                Tok::Dot => {
                    self.bump();
                    let name = self.attr_name()?;
                    let pos = e.pos;
                    e = Expr {
                        kind: ExprKind::Attr(Box::new(e), name.name),
                        pos,
                    };
                }
                Tok::LBracket => {
                    self.bump();
                    let index = self.expr()?;
                    self.expect(&Tok::RBracket, "']'")?;
                    let pos = e.pos;
                    e = Expr {
                        kind: ExprKind::Index(Box::new(e), Box::new(index)),
                        pos,
                    };
                }
                _ => return Ok(e),
            }
        }
    }

    /// Comma-separated expressions up to `close`, which is consumed. A
    /// trailing comma is allowed.
    fn args(&mut self, close: Tok) -> PResult<Vec<Expr>> {
        let mut args = Vec::new();
        while !self.at(&close) {
            args.push(self.expr()?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&close, &format!("{} or ','", close.describe()))?;
        Ok(args)
    }

    fn primary(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        let kind = match self.peek().clone() {
            Tok::Int(n) => {
                self.bump();
                ExprKind::Int(n)
            }
            Tok::Float(n) => {
                self.bump();
                ExprKind::Float(n)
            }
            Tok::Str(s) => {
                self.bump();
                ExprKind::Str(s)
            }
            Tok::StringName(s) => {
                self.bump();
                ExprKind::StringName(s)
            }
            Tok::NodePath(s) => {
                self.bump();
                ExprKind::NodePath(s)
            }
            Tok::True => {
                self.bump();
                ExprKind::Bool(true)
            }
            Tok::False => {
                self.bump();
                ExprKind::Bool(false)
            }
            Tok::Null => {
                self.bump();
                ExprKind::Null
            }
            Tok::SelfKw => {
                self.bump();
                ExprKind::SelfRef
            }
            Tok::Ident(name) if name == "yield" && self.peek_at(1) == &Tok::LParen => {
                return self.error_here("'yield' was removed in Godot 4; use 'await' instead")
            }
            Tok::Ident(name) => {
                self.bump();
                ExprKind::Ident(name)
            }
            Tok::GetNode(path) => {
                self.bump();
                ExprKind::GetNode(path)
            }
            Tok::UniqueNode(name) => {
                self.bump();
                ExprKind::UniqueNode(name)
            }
            Tok::LParen => {
                self.bump();
                let inner = self.expr()?;
                self.expect(&Tok::RParen, "')'")?;
                return Ok(inner);
            }
            Tok::LBracket => {
                self.bump();
                ExprKind::Array(self.args(Tok::RBracket)?)
            }
            Tok::LBrace => {
                self.bump();
                let mut entries = Vec::new();
                while !self.at(&Tok::RBrace) {
                    // `{key: value}`, or Lua style `{key = value}` where the
                    // key is a name or a string.
                    let mut key = self.expr()?;
                    if self.at(&Tok::Assign) {
                        key = match key.kind {
                            ExprKind::Ident(name) => Expr {
                                kind: ExprKind::Str(name),
                                pos: key.pos,
                            },
                            ExprKind::Str(_) => key,
                            _ => {
                                return self
                                    .error_here("expected ':' between the key and the value")
                            }
                        };
                        self.bump();
                    } else {
                        self.expect(&Tok::Colon, "':' between the key and the value")?;
                    }
                    entries.push((key, self.expr()?));
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(&Tok::RBrace, "'}' or ','")?;
                ExprKind::Dict(entries)
            }
            Tok::Preload => {
                self.bump();
                self.expect(&Tok::LParen, "'(' after 'preload'")?;
                let path = self.expr()?;
                self.eat(&Tok::Comma);
                self.expect(&Tok::RParen, "')' after the preload path")?;
                ExprKind::Preload(Box::new(path))
            }
            Tok::Await => return unsupported(pos, "'await'"),
            Tok::Super => return unsupported(pos, "'super'"),
            Tok::Func => return unsupported(pos, "a lambda"),
            Tok::Dot if matches!(self.peek_at(1), Tok::Ident(_)) => {
                return unsupported(pos, "an enum value shorthand such as '.NAME'")
            }
            other => {
                return self.error_here(format!("expected a value, found {}", other.describe()))
            }
        };
        Ok(Expr { kind, pos })
    }
}

/// The precedence for the right operand of a left-associative operator.
fn next_prec(p: Prec) -> Prec {
    use Prec::*;
    match p {
        Lowest => Cast,
        Cast => Ternary,
        Ternary => Or,
        Or => And,
        And => Not,
        Not => In,
        In => Comparison,
        Comparison => BitOr,
        BitOr => BitXor,
        BitXor => BitAnd,
        BitAnd => Shift,
        Shift => Add,
        Add => Mul,
        Mul => Sign,
        Sign => BitNot,
        BitNot => Power,
        Power => TypeTest,
        TypeTest => TypeTest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Print an expression fully parenthesised, to check precedence.
    fn show(e: &Expr) -> String {
        match &e.kind {
            ExprKind::Int(n) => n.to_string(),
            ExprKind::Float(n) => format!("{n:?}"),
            ExprKind::Str(s) => format!("{s:?}"),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Null => "null".into(),
            ExprKind::Ident(n) => n.clone(),
            ExprKind::SelfRef => "self".into(),
            ExprKind::GetNode(p) => format!("${p}"),
            ExprKind::UniqueNode(p) => format!("%{p}"),
            ExprKind::Unary(op, x) => format!("({op:?} {})", show(x)),
            ExprKind::Binary(op, a, b) => format!("({} {} {})", show(a), op.symbol(), show(b)),
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => format!(
                "({} if {} else {})",
                show(then),
                show(cond),
                show(otherwise)
            ),
            ExprKind::Call { callee, args } => format!(
                "{}({})",
                show(callee),
                args.iter().map(show).collect::<Vec<_>>().join(", ")
            ),
            ExprKind::Attr(x, n) => format!("{}.{n}", show(x)),
            ExprKind::Index(x, i) => format!("{}[{}]", show(x), show(i)),
            ExprKind::Is { value, ty, negated } => format!(
                "({} is{} {})",
                show(value),
                if *negated { " not" } else { "" },
                ty.name
            ),
            ExprKind::As(x, ty) => format!("({} as {})", show(x), ty.name),
            ExprKind::Array(items) => format!(
                "[{}]",
                items.iter().map(show).collect::<Vec<_>>().join(", ")
            ),
            other => format!("{other:?}"),
        }
    }

    fn expr(src: &str) -> String {
        show(&parse_expr(src).unwrap())
    }

    #[test]
    fn precedence_follows_godot() {
        assert_eq!(expr("1 + 2 * 3"), "(1 + (2 * 3))");
        assert_eq!(expr("1 - 2 - 3"), "((1 - 2) - 3)");
        assert_eq!(expr("2 ** 2 ** 3"), "((2 ** 2) ** 3)");
        assert_eq!(expr("-x ** 2"), "(Neg (x ** 2))");
        assert_eq!(expr("a or b and not c"), "(a or (b and (Not c)))");
        assert_eq!(expr("a < b == c"), "((a < b) == c)");
        assert_eq!(expr("x & 1 | y ^ 2"), "((x & 1) | (y ^ 2))");
        assert_eq!(expr("1 << 2 + 3"), "(1 << (2 + 3))");
        assert_eq!(expr("a in b and c not in d"), "((a in b) and (c not in d))");
        assert_eq!(expr("not a == b"), "(Not (a == b))");
        assert_eq!(expr("x is Node2D and y"), "((x is Node2D) and y)");
        assert_eq!(expr("x is not Node"), "(x is not Node)");
        assert_eq!(
            expr("a if c else b if d else e"),
            "(a if c else (b if d else e))"
        );
        assert_eq!(expr("a + 1 if c else 2"), "((a + 1) if c else 2)");
        assert_eq!(expr("n as Node2D"), "(n as Node2D)");
        assert_eq!(expr("-5"), "-5");
        assert_eq!(expr("2 ** -1"), "(2 ** -1)");
        assert_eq!(expr("a * -b"), "(a * (Neg b))");
    }

    #[test]
    fn postfix_chains() {
        assert_eq!(
            expr("Input.get_vector(\"l\", \"r\", \"u\", \"d\").normalized().x"),
            "Input.get_vector(\"l\", \"r\", \"u\", \"d\").normalized().x"
        );
        assert_eq!(expr("$Sprite.position.y"), "$Sprite.position.y");
        assert_eq!(expr("items[i + 1].name"), "items[(i + 1)].name");
        assert_eq!(expr("[1, 2, 3,]"), "[1, 2, 3]");
    }

    fn script(src: &str) -> Script {
        parse(src).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn parses_a_whole_script() {
        let s = script(
            "@tool\nclass_name Player extends CharacterBody2D\n\n\
             signal hit(damage: int)\n\
             enum State { IDLE, RUN = 5 }\n\
             const SPEED := 10.0\n\
             @export var hp: int = 3\n\
             @export_range(0, 10)\nvar level := 1\n\
             @onready var sprite: Sprite2D = $Sprite\n\n\
             func _ready() -> void:\n\
             \tpass\n\n\
             static func twice(x: int) -> int:\n\
             \treturn x * 2\n",
        );
        assert_eq!(s.annotations[0].name, "tool");
        assert_eq!(s.class_name.as_ref().unwrap().name, "Player");
        assert!(matches!(&s.extends, Some(Extends::Class(n)) if n.name == "CharacterBody2D"));
        assert_eq!(s.members.len(), 8);
        let Member::Var(level) = &s.members[4] else {
            panic!()
        };
        assert_eq!(level.ty, DeclType::Inferred);
        assert_eq!(level.annotations[0].name, "export_range");
        assert_eq!(level.annotations[0].args.len(), 2);
        let Member::Func(twice) = &s.members[7] else {
            panic!()
        };
        assert!(twice.is_static);
        assert_eq!(twice.ret.as_ref().unwrap().name, "int");
    }

    #[test]
    fn parses_statements() {
        let s = script(
            "func f(a: int, b := 2.0) -> void:\n\
             \tvar x: int = 0\n\
             \tif a > 0:\n\t\tx += 1\n\telif a < 0: x -= 1\n\telse:\n\t\tpass\n\
             \tfor i in range(3):\n\t\tcontinue\n\
             \twhile x < 10:\n\t\tx *= 2\n\t\tbreak\n\
             \tmatch x:\n\t\t1, 2:\n\t\t\tpass\n\t\tvar other when other > 5:\n\t\t\tpass\n\t\t_:\n\t\t\treturn\n\
             \tposition.y = 3; return\n",
        );
        let Member::Func(f) = &s.members[0] else {
            panic!()
        };
        assert_eq!(f.params[1].ty, DeclType::Inferred);
        let kinds: Vec<_> = f
            .body
            .iter()
            .map(|s| match &s.kind {
                StmtKind::Var(_) => "var",
                StmtKind::If { .. } => "if",
                StmtKind::For { .. } => "for",
                StmtKind::While { .. } => "while",
                StmtKind::Match { .. } => "match",
                StmtKind::Assign { .. } => "assign",
                StmtKind::Return(_) => "return",
                _ => "other",
            })
            .collect();
        assert_eq!(
            kinds,
            ["var", "if", "for", "while", "match", "assign", "return"]
        );
        let StmtKind::If {
            branches,
            else_block,
        } = &f.body[1].kind
        else {
            panic!()
        };
        assert_eq!(branches.len(), 2);
        assert!(else_block.is_some());
        let StmtKind::Match { arms, .. } = &f.body[4].kind else {
            panic!()
        };
        assert_eq!(arms[0].patterns.len(), 2);
        assert!(arms[1].guard.is_some());
        assert!(matches!(arms[2].patterns[0], Pattern::Wildcard(_)));
    }

    #[test]
    fn parses_the_test_project() {
        for src in [
            include_str!("../../../tests/projects/player/player.gd"),
            include_str!("../../../tests/projects/player/enemy.gd"),
        ] {
            script(src);
        }
    }

    fn error(src: &str) -> Diagnostic {
        parse(src).unwrap_err()
    }

    #[test]
    fn reports_unsupported_features_clearly() {
        let e = error("func f():\n\tawait get_tree().process_frame\n");
        assert_eq!(e.pos, Pos::new(2, 2));
        assert!(e.message.contains("'await' is not supported"), "{e}");
        assert!(error("func f():\n\tsuper()\n").message.contains("'super'"));
        assert!(error("var f = func(): pass\n").message.contains("lambda"));
        assert!(error("class Inner:\n\tpass\n")
            .message
            .contains("inner class"));
        assert!(error("var x: int:\n\tget:\n\t\treturn 1\n")
            .message
            .contains("'set' or 'get'"));
    }

    #[test]
    fn reports_syntax_errors_with_positions() {
        let e = error("func f()\n\tpass\n");
        assert_eq!(e.pos.line, 1);
        assert!(e.message.contains("':'"), "{e}");
        let e = error("var x := \n");
        assert!(e.message.contains("expected a value"), "{e}");
        let e = error("func f():\n\tvar a = 1 2\n");
        assert_eq!(e.pos, Pos::new(2, 12));
        assert!(error("func f():\n\t$23\n").message.contains("node path"));
        assert!(error("var x := 1__0\n").message.contains("'_'"));
        assert!(error("func f():\n\tyield(x)\n").message.contains("await"));
        let e = error("@export\n");
        assert!(e.message.contains("not followed"), "{e}");
    }
}

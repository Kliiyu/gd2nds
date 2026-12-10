//! lexer.rs
//! Turns GDScript source into tokens.
//!
//! Blocks work like Python's: the lexer tracks indentation and emits
//! `Indent` when a line is indented deeper than the one before and one
//! `Dedent` per level when it comes back out. Lines inside brackets, and
//! lines ending in a backslash, continue the line before. Blank lines and
//! comments produce no tokens.

use crate::diagnostic::{Diagnostic, Pos};

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    /// An integer literal. Kept as i64 so the type checker can report
    /// values that don't fit in 32 bits.
    Int(i64),
    Float(f64),
    Str(String),
    /// `&"name"`
    StringName(String),
    /// `^"path"`
    NodePath(String),
    /// `$Path/To/Node` or `$"Path"`: the path, without the `$`.
    GetNode(String),
    /// `%Name` or `%"Name"`: a scene-unique node, without the `%`.
    UniqueNode(String),
    /// `@name`, without the `@`.
    Annotation(String),

    // Keywords.
    If,
    Elif,
    Else,
    For,
    While,
    Match,
    When,
    Break,
    Continue,
    Pass,
    Return,
    Class,
    ClassName,
    Extends,
    Is,
    In,
    As,
    SelfKw,
    Super,
    Signal,
    Func,
    Static,
    Const,
    Enum,
    Var,
    Breakpoint,
    Preload,
    Await,
    Assert,
    Void,
    And,
    Or,
    Not,
    True,
    False,
    Null,

    // Operators and punctuation.
    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    Percent,
    Caret,
    Amp,
    Pipe,
    Tilde,
    Shl,
    Shr,
    AmpAmp,
    PipePipe,
    Bang,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Assign,
    PlusAssign,
    MinusAssign,
    StarAssign,
    StarStarAssign,
    SlashAssign,
    PercentAssign,
    AmpAssign,
    PipeAssign,
    CaretAssign,
    ShlAssign,
    ShrAssign,
    Arrow,
    Dot,
    DotDot,
    Colon,
    ColonColon,
    Comma,
    Semicolon,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Question,

    // Layout.
    Newline,
    Indent,
    Dedent,
    Eof,
}

impl Tok {
    /// How the token looks in source, for error messages.
    pub fn describe(&self) -> String {
        match self {
            Tok::Ident(name) => format!("'{name}'"),
            Tok::Int(n) => format!("'{n}'"),
            Tok::Float(n) => format!("'{n}'"),
            Tok::Str(_) => "a string".into(),
            Tok::StringName(_) => "a StringName".into(),
            Tok::NodePath(_) => "a NodePath".into(),
            Tok::GetNode(p) => format!("'${p}'"),
            Tok::UniqueNode(p) => format!("'%{p}'"),
            Tok::Annotation(a) => format!("'@{a}'"),
            Tok::Newline => "the end of the line".into(),
            Tok::Indent => "an indented block".into(),
            Tok::Dedent => "the end of the block".into(),
            Tok::Eof => "the end of the file".into(),
            other => match keyword_text(other).or_else(|| symbol_text(other)) {
                Some(text) => format!("'{text}'"),
                None => format!("{other:?}"),
            },
        }
    }

    /// Whether this token can end an expression, so a following `%` is
    /// the modulo operator rather than a `%Unique` node.
    fn ends_operand(&self) -> bool {
        matches!(
            self,
            Tok::Ident(_)
                | Tok::Int(_)
                | Tok::Float(_)
                | Tok::Str(_)
                | Tok::StringName(_)
                | Tok::NodePath(_)
                | Tok::GetNode(_)
                | Tok::UniqueNode(_)
                | Tok::True
                | Tok::False
                | Tok::Null
                | Tok::SelfKw
                | Tok::RParen
                | Tok::RBracket
                | Tok::RBrace
        )
    }
}

const KEYWORDS: &[(&str, Tok)] = &[
    ("if", Tok::If),
    ("elif", Tok::Elif),
    ("else", Tok::Else),
    ("for", Tok::For),
    ("while", Tok::While),
    ("match", Tok::Match),
    ("when", Tok::When),
    ("break", Tok::Break),
    ("continue", Tok::Continue),
    ("pass", Tok::Pass),
    ("return", Tok::Return),
    ("class", Tok::Class),
    ("class_name", Tok::ClassName),
    ("extends", Tok::Extends),
    ("is", Tok::Is),
    ("in", Tok::In),
    ("as", Tok::As),
    ("self", Tok::SelfKw),
    ("super", Tok::Super),
    ("signal", Tok::Signal),
    ("func", Tok::Func),
    ("static", Tok::Static),
    ("const", Tok::Const),
    ("enum", Tok::Enum),
    ("var", Tok::Var),
    ("breakpoint", Tok::Breakpoint),
    ("preload", Tok::Preload),
    ("await", Tok::Await),
    ("assert", Tok::Assert),
    ("void", Tok::Void),
    ("and", Tok::And),
    ("or", Tok::Or),
    ("not", Tok::Not),
    ("true", Tok::True),
    ("false", Tok::False),
    ("null", Tok::Null),
];

/// Longest first, so `**=` wins over `**` and `*`.
const SYMBOLS: &[(&str, Tok)] = &[
    ("**=", Tok::StarStarAssign),
    ("<<=", Tok::ShlAssign),
    (">>=", Tok::ShrAssign),
    ("**", Tok::StarStar),
    ("<<", Tok::Shl),
    (">>", Tok::Shr),
    ("&&", Tok::AmpAmp),
    ("||", Tok::PipePipe),
    ("==", Tok::Eq),
    ("!=", Tok::Ne),
    ("<=", Tok::Le),
    (">=", Tok::Ge),
    ("+=", Tok::PlusAssign),
    ("-=", Tok::MinusAssign),
    ("*=", Tok::StarAssign),
    ("/=", Tok::SlashAssign),
    ("%=", Tok::PercentAssign),
    ("&=", Tok::AmpAssign),
    ("|=", Tok::PipeAssign),
    ("^=", Tok::CaretAssign),
    ("->", Tok::Arrow),
    ("..", Tok::DotDot),
    ("::", Tok::ColonColon),
    ("+", Tok::Plus),
    ("-", Tok::Minus),
    ("*", Tok::Star),
    ("/", Tok::Slash),
    ("%", Tok::Percent),
    ("^", Tok::Caret),
    ("&", Tok::Amp),
    ("|", Tok::Pipe),
    ("~", Tok::Tilde),
    ("!", Tok::Bang),
    ("<", Tok::Lt),
    (">", Tok::Gt),
    ("=", Tok::Assign),
    (".", Tok::Dot),
    (":", Tok::Colon),
    (",", Tok::Comma),
    (";", Tok::Semicolon),
    ("(", Tok::LParen),
    (")", Tok::RParen),
    ("[", Tok::LBracket),
    ("]", Tok::RBracket),
    ("{", Tok::LBrace),
    ("}", Tok::RBrace),
    ("?", Tok::Question),
];

fn keyword_text(tok: &Tok) -> Option<&'static str> {
    KEYWORDS.iter().find(|(_, t)| t == tok).map(|(s, _)| *s)
}

fn symbol_text(tok: &Tok) -> Option<&'static str> {
    SYMBOLS.iter().find(|(_, t)| t == tok).map(|(s, _)| *s)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub pos: Pos,
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || (!c.is_ascii() && !c.is_whitespace())
}

/// Letters, digits, `_`, and other non-ASCII characters such as combining
/// marks, which Godot allows in identifiers.
fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || (!c.is_ascii() && !c.is_whitespace())
}

/// Lex a whole file. The result always ends with `Newline` (if the file
/// had any tokens), the `Dedent`s that close open blocks, and `Eof`.
pub fn lex(source: &str) -> Result<Vec<Token>, Diagnostic> {
    Lexer::new(source).run()
}

struct Lexer {
    chars: Vec<char>,
    i: usize,
    line: u32,
    col: u32,
    tokens: Vec<Token>,
    /// Indentation levels, in columns, with the outermost (0) first.
    indents: Vec<usize>,
    /// The character used for indentation so far, to catch mixing.
    indent_char: Option<char>,
    /// Open brackets. Inside them, newlines and indentation don't count.
    brackets: Vec<char>,
    /// A backslash ended a line and no token has followed yet, so
    /// comment-only lines don't end the statement either.
    continuing: bool,
}

impl Lexer {
    fn new(source: &str) -> Self {
        Lexer {
            chars: source.chars().collect(),
            i: 0,
            line: 1,
            col: 1,
            tokens: Vec::new(),
            indents: vec![0],
            indent_char: None,
            brackets: Vec::new(),
            continuing: false,
        }
    }

    fn pos(&self) -> Pos {
        Pos::new(self.line, self.col)
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn peek_at(&self, n: usize) -> Option<char> {
        self.chars.get(self.i + n).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    fn push(&mut self, tok: Tok, pos: Pos) {
        self.continuing = false;
        self.tokens.push(Token { tok, pos });
    }

    fn error<T>(&self, pos: Pos, message: impl Into<String>) -> Result<T, Diagnostic> {
        Err(Diagnostic::new(pos, message))
    }

    fn run(mut self) -> Result<Vec<Token>, Diagnostic> {
        // Each pass of this loop handles one physical line's start: its
        // indentation, then the tokens on it.
        let mut at_line_start = true;
        while self.peek().is_some() {
            if at_line_start && self.brackets.is_empty() {
                if !self.indentation()? {
                    // A blank or comment-only line.
                    continue;
                }
                at_line_start = false;
            }
            let Some(c) = self.peek() else { break };
            match c {
                '\n' => {
                    let pos = self.pos();
                    self.bump();
                    if self.brackets.is_empty() && !self.continuing {
                        self.end_line(pos);
                        at_line_start = true;
                    }
                }
                ' ' | '\t' | '\r' => {
                    self.bump();
                }
                '#' => self.skip_comment(),
                '\\' if matches!(self.peek_at(1), Some('\n'))
                    || (self.peek_at(1) == Some('\r') && self.peek_at(2) == Some('\n')) =>
                {
                    // Line continuation: skip the backslash and the newline.
                    self.continuing = true;
                    self.bump();
                    if self.peek() == Some('\r') {
                        self.bump();
                    }
                    self.bump();
                }
                _ => self.token()?,
            }
        }

        let end = self.pos();
        self.end_line(end);
        if let Some(open) = self.brackets.last() {
            return self.error(end, format!("'{open}' is never closed"));
        }
        while self.indents.len() > 1 {
            self.indents.pop();
            self.push(Tok::Dedent, end);
        }
        self.push(Tok::Eof, end);
        Ok(self.tokens)
    }

    /// End a logical line: emit `Newline` unless the line was empty.
    fn end_line(&mut self, pos: Pos) {
        match self.tokens.last().map(|t| &t.tok) {
            None | Some(Tok::Newline) | Some(Tok::Indent) | Some(Tok::Dedent) => {}
            Some(_) => self.push(Tok::Newline, pos),
        }
    }

    fn skip_comment(&mut self) {
        while let Some(c) = self.peek() {
            if c == '\n' {
                break;
            }
            self.bump();
        }
    }

    /// Measure the indentation at the start of a line and emit `Indent` or
    /// `Dedent`s. Returns false for a blank or comment-only line, having
    /// consumed it.
    fn indentation(&mut self) -> Result<bool, Diagnostic> {
        let start = self.pos();
        let mut width = 0;
        let mut first: Option<char> = None;
        let mut mixed: Option<Pos> = None;
        while let Some(c @ (' ' | '\t')) = self.peek() {
            match first {
                None => first = Some(c),
                Some(f) if f != c && mixed.is_none() => mixed = Some(self.pos()),
                _ => {}
            }
            width += 1;
            self.bump();
        }
        match self.peek() {
            None => return Ok(false),
            Some('\n') => {
                self.bump();
                return Ok(false);
            }
            Some('\r') if self.peek_at(1) == Some('\n') => {
                self.bump();
                self.bump();
                return Ok(false);
            }
            Some('#') => {
                self.skip_comment();
                return Ok(false);
            }
            _ => {}
        }
        // Blank lines may mix tabs and spaces; lines with code may not.
        if let Some(pos) = mixed {
            return self.error(
                pos,
                "mixed tabs and spaces in indentation; use one or the other",
            );
        }

        if let Some(c) = first {
            match self.indent_char {
                None => self.indent_char = Some(c),
                Some(prev) if prev != c => {
                    let (used, other) = if prev == '\t' {
                        ("tabs", "spaces")
                    } else {
                        ("spaces", "tabs")
                    };
                    return self.error(
                        start,
                        format!("this line is indented with {other}, but the file uses {used}"),
                    );
                }
                _ => {}
            }
        }

        let pos = self.pos();
        let current = *self.indents.last().unwrap();
        if width > current {
            self.indents.push(width);
            self.push(Tok::Indent, pos);
        } else if width < current {
            while width < *self.indents.last().unwrap() {
                self.indents.pop();
                self.push(Tok::Dedent, pos);
            }
            if width != *self.indents.last().unwrap() {
                return self.error(
                    pos,
                    "this line's indentation doesn't match any block around it",
                );
            }
        }
        Ok(true)
    }

    fn prev_ends_operand(&self) -> bool {
        self.tokens.last().is_some_and(|t| t.tok.ends_operand())
    }

    fn token(&mut self) -> Result<(), Diagnostic> {
        let pos = self.pos();
        let c = self.peek().unwrap();

        if is_ident_start(c) {
            // r"raw string"
            if c == 'r' && matches!(self.peek_at(1), Some('"' | '\'')) {
                self.bump();
                let s = self.string(true)?;
                self.push(Tok::Str(s), pos);
                return Ok(());
            }
            let word = self.word();
            let tok = KEYWORDS
                .iter()
                .find(|(k, _)| *k == word)
                .map(|(_, t)| t.clone())
                .unwrap_or(Tok::Ident(word));
            self.push(tok, pos);
            return Ok(());
        }

        if c.is_ascii_digit() || (c == '.' && self.peek_at(1).is_some_and(|d| d.is_ascii_digit())) {
            let tok = self.number()?;
            self.push(tok, pos);
            return Ok(());
        }

        match c {
            '"' | '\'' => {
                let s = self.string(false)?;
                self.push(Tok::Str(s), pos);
                return Ok(());
            }
            '&' if matches!(self.peek_at(1), Some('"' | '\'')) => {
                self.bump();
                let s = self.string(false)?;
                self.push(Tok::StringName(s), pos);
                return Ok(());
            }
            '^' if matches!(self.peek_at(1), Some('"' | '\'')) => {
                self.bump();
                let s = self.string(false)?;
                self.push(Tok::NodePath(s), pos);
                return Ok(());
            }
            '@' => {
                self.bump();
                if !self.peek().is_some_and(|c| c.is_alphabetic() || c == '_') {
                    return self.error(pos, "expected an annotation name after '@'");
                }
                let name = self.word();
                self.push(Tok::Annotation(name), pos);
                return Ok(());
            }
            '$' => {
                self.bump();
                // `$` takes the whole path, `%Unique` segments included.
                let path = self.node_path(pos, '$')?;
                self.push(Tok::GetNode(path), pos);
                return Ok(());
            }
            '%' if !self.prev_ends_operand()
                && self
                    .peek_at(1)
                    .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '"' || c == '\'') =>
            {
                self.bump();
                let path = self.node_path(pos, '%')?;
                self.push(Tok::UniqueNode(path), pos);
                return Ok(());
            }
            _ => {}
        }

        for (text, tok) in SYMBOLS {
            if self.matches(text) {
                for _ in 0..text.chars().count() {
                    self.bump();
                }
                match tok {
                    Tok::LParen => self.brackets.push('('),
                    Tok::LBracket => self.brackets.push('['),
                    Tok::LBrace => self.brackets.push('{'),
                    Tok::RParen | Tok::RBracket | Tok::RBrace => {
                        let want = match tok {
                            Tok::RParen => '(',
                            Tok::RBracket => '[',
                            _ => '{',
                        };
                        match self.brackets.pop() {
                            Some(open) if open == want => {}
                            Some(open) => {
                                return self.error(
                                    pos,
                                    format!("'{}' closes '{open}'", symbol_text(tok).unwrap()),
                                )
                            }
                            None => {
                                return self.error(
                                    pos,
                                    format!(
                                        "'{}' has no opening bracket",
                                        symbol_text(tok).unwrap()
                                    ),
                                )
                            }
                        }
                    }
                    _ => {}
                }
                self.push(tok.clone(), pos);
                return Ok(());
            }
        }

        self.error(pos, format!("unexpected character {c:?}"))
    }

    fn matches(&self, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(n, c)| self.peek_at(n) == Some(c))
    }

    fn word(&mut self) -> String {
        let mut s = String::new();
        while let Some(c) = self.peek() {
            if is_ident_char(c) {
                s.push(c);
                self.bump();
            } else {
                break;
            }
        }
        s
    }

    /// The path after `$` or `%`: segments separated by `/`, where each
    /// segment is a name, `..` or a quoted string, optionally marked
    /// scene-unique with `%`: `$Body/Arm`, `$"Odd name"`, `%Hey/%Howdy`.
    fn node_path(&mut self, pos: Pos, sigil: char) -> Result<String, Diagnostic> {
        let mut path = String::new();
        loop {
            if self.peek() == Some('%') {
                path.push('%');
                self.bump();
            }
            match self.peek() {
                Some('"' | '\'') => {
                    let segment = self.string(false)?;
                    path.push_str(&segment);
                }
                Some('.') if self.peek_at(1) == Some('.') => {
                    path.push_str("..");
                    self.bump();
                    self.bump();
                }
                Some(c) if is_ident_start(c) => path.push_str(&self.word()),
                _ => return self.error(pos, format!("expected a node path after '{sigil}'")),
            }
            // `$A/2` and `$A/.5` divide: a segment starts with a name,
            // `..`, `%` or a quote, never a digit or a lone '.'.
            let next_starts_segment = match self.peek_at(1) {
                Some('.') => self.peek_at(2) == Some('.'),
                Some(c) => is_ident_start(c) || matches!(c, '%' | '"' | '\''),
                None => false,
            };
            if self.peek() == Some('/') && next_starts_segment {
                path.push('/');
                self.bump();
            } else {
                return Ok(path);
            }
        }
    }

    fn number(&mut self) -> Result<Tok, Diagnostic> {
        let pos = self.pos();
        // Hex and binary.
        if self.peek() == Some('0') && matches!(self.peek_at(1), Some('x' | 'X' | 'b' | 'B')) {
            let radix = if matches!(self.peek_at(1), Some('x' | 'X')) {
                16
            } else {
                2
            };
            self.bump();
            self.bump();
            let mut digits = String::new();
            while let Some(c) = self.peek() {
                if c == '_' {
                    if self.peek_at(1) == Some('_') {
                        return self.error(self.pos(), "a number can't have two '_' in a row");
                    }
                    self.bump();
                } else if c.is_digit(radix) {
                    digits.push(c);
                    self.bump();
                } else {
                    break;
                }
            }
            if digits.is_empty() {
                return self.error(pos, "expected digits after the number prefix");
            }
            return match u64::from_str_radix(&digits, radix) {
                Ok(n) => self.int_literal(pos, n),
                Err(_) => self.error(pos, "this number is too large"),
            };
        }

        let mut text = String::new();
        let mut is_float = false;
        let digits = |lexer: &mut Self, text: &mut String| -> Result<(), Diagnostic> {
            while let Some(c) = lexer.peek() {
                if c == '_' {
                    if lexer.peek_at(1) == Some('_') {
                        return lexer.error(lexer.pos(), "a number can't have two '_' in a row");
                    }
                    lexer.bump();
                } else if c.is_ascii_digit() {
                    text.push(c);
                    lexer.bump();
                } else {
                    break;
                }
            }
            Ok(())
        };
        digits(self, &mut text)?;
        // A '.' makes a float, unless it's `..` or a method call on an int
        // such as `1.foo()`.
        if self.peek() == Some('.')
            && self.peek_at(1) != Some('.')
            && !self
                .peek_at(1)
                .is_some_and(|c| c.is_alphabetic() || c == '_')
        {
            is_float = true;
            text.push('.');
            self.bump();
            digits(self, &mut text)?;
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            let sign = matches!(self.peek_at(1), Some('+' | '-'));
            let digit_at = if sign { 2 } else { 1 };
            if self.peek_at(digit_at).is_some_and(|c| c.is_ascii_digit()) {
                is_float = true;
                text.push('e');
                self.bump();
                if sign {
                    text.push(self.bump().unwrap());
                }
                digits(self, &mut text)?;
            }
        }
        if is_float {
            if text.starts_with('.') {
                text.insert(0, '0');
            }
            text.parse::<f64>()
                .map(Tok::Float)
                .or_else(|_| self.error(pos, "this number can't be read"))
        } else {
            match text.parse::<u64>() {
                Ok(n) => self.int_literal(pos, n),
                Err(_) => self.error(pos, "this number is too large"),
            }
        }
    }

    /// An int token. Up to 2^63 is read, so `-9223372036854775808` works
    /// (2^63 becomes `i64::MIN`, which negates to itself); anything larger
    /// is an error rather than wrapping to a negative value. The type
    /// checker reports anything that doesn't fit in a DS int.
    fn int_literal(&self, pos: Pos, n: u64) -> Result<Tok, Diagnostic> {
        if n > 1 << 63 {
            return self.error(pos, "this number is too large");
        }
        Ok(Tok::Int(n as i64))
    }

    /// A string literal starting at the quote. Handles `"""` and `'''`
    /// multi-line strings, and escapes unless `raw`.
    fn string(&mut self, raw: bool) -> Result<String, Diagnostic> {
        let pos = self.pos();
        let quote = self.bump().unwrap();
        let triple = self.peek() == Some(quote) && self.peek_at(1) == Some(quote);
        if triple {
            self.bump();
            self.bump();
        }
        let mut s = String::new();
        loop {
            let Some(c) = self.peek() else {
                return self.error(pos, "this string is never closed");
            };
            if c == quote {
                if !triple {
                    self.bump();
                    return Ok(s);
                }
                if self.peek_at(1) == Some(quote) && self.peek_at(2) == Some(quote) {
                    self.bump();
                    self.bump();
                    self.bump();
                    return Ok(s);
                }
            }
            if c == '\n' && !triple && !raw {
                return self.error(pos, "this string is never closed on its line");
            }
            if c == '\\' {
                let esc_pos = self.pos();
                self.bump();
                let Some(e) = self.bump() else {
                    return self.error(pos, "this string is never closed");
                };
                if raw {
                    // Raw strings keep backslashes, but a backslash still
                    // stops the quote from ending the string.
                    s.push('\\');
                    s.push(e);
                    continue;
                }
                match e {
                    'n' => s.push('\n'),
                    't' => s.push('\t'),
                    'r' => s.push('\r'),
                    'a' => s.push('\u{7}'),
                    'b' => s.push('\u{8}'),
                    'f' => s.push('\u{c}'),
                    'v' => s.push('\u{b}'),
                    '"' | '\'' | '\\' => s.push(e),
                    '\n' => {} // an escaped newline joins the lines
                    '\r' if self.peek() == Some('\n') => {
                        self.bump(); // the same, with CRLF line endings
                    }
                    'u' | 'U' => {
                        let len = if e == 'u' { 4 } else { 6 };
                        let mut hex = String::new();
                        for _ in 0..len {
                            match self.peek() {
                                Some(h) if h.is_ascii_hexdigit() => {
                                    hex.push(h);
                                    self.bump();
                                }
                                _ => break,
                            }
                        }
                        let ch = u32::from_str_radix(&hex, 16)
                            .ok()
                            .filter(|_| hex.len() == len)
                            .and_then(char::from_u32);
                        match ch {
                            Some(ch) => s.push(ch),
                            None => return self.error(esc_pos, "bad unicode escape"),
                        }
                    }
                    other => {
                        return self.error(esc_pos, format!("unknown escape '\\{other}'"));
                    }
                }
                continue;
            }
            s.push(c);
            self.bump();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(src: &str) -> Vec<Tok> {
        lex(src).unwrap().into_iter().map(|t| t.tok).collect()
    }

    fn ident(s: &str) -> Tok {
        Tok::Ident(s.to_string())
    }

    #[test]
    fn blocks_produce_indent_and_dedent() {
        let src = "func f():\n\tif x:\n\t\tpass\n\treturn\n";
        assert_eq!(
            toks(src),
            vec![
                Tok::Func,
                ident("f"),
                Tok::LParen,
                Tok::RParen,
                Tok::Colon,
                Tok::Newline,
                Tok::Indent,
                Tok::If,
                ident("x"),
                Tok::Colon,
                Tok::Newline,
                Tok::Indent,
                Tok::Pass,
                Tok::Newline,
                Tok::Dedent,
                Tok::Return,
                Tok::Newline,
                Tok::Dedent,
                Tok::Eof,
            ]
        );
    }

    #[test]
    fn blank_lines_and_comments_do_not_count() {
        let src = "# header\n\nvar a := 1 # trailing\n\n\t# indented comment\nvar b := 2";
        assert_eq!(
            toks(src),
            vec![
                Tok::Var,
                ident("a"),
                Tok::Colon,
                Tok::Assign,
                Tok::Int(1),
                Tok::Newline,
                Tok::Var,
                ident("b"),
                Tok::Colon,
                Tok::Assign,
                Tok::Int(2),
                Tok::Newline,
                Tok::Eof,
            ]
        );
    }

    #[test]
    fn brackets_and_backslashes_continue_lines() {
        let src = "var v := Vector2(\n    1,\n        2)\nvar w := 1 + \\\n  2\n";
        let t = toks(src);
        assert_eq!(t.iter().filter(|t| **t == Tok::Newline).count(), 2);
        assert!(!t.contains(&Tok::Indent));
    }

    #[test]
    fn numbers() {
        assert_eq!(
            toks("1 1_000 0x1F 0b101 1.5 .5 1. 2e3 1.5e-2"),
            vec![
                Tok::Int(1),
                Tok::Int(1000),
                Tok::Int(31),
                Tok::Int(5),
                Tok::Float(1.5),
                Tok::Float(0.5),
                Tok::Float(1.0),
                Tok::Float(2000.0),
                Tok::Float(0.015),
                Tok::Newline,
                Tok::Eof,
            ]
        );
        // `..` and method calls on ints are not decimals.
        assert_eq!(toks("1..2")[..3], [Tok::Int(1), Tok::DotDot, Tok::Int(2)]);
    }

    #[test]
    fn strings() {
        assert_eq!(
            toks(r#""a\tb" 'c\'d' &"name" ^"path/x" r"raw\n" "\u00e9""#)[..6],
            [
                Tok::Str("a\tb".into()),
                Tok::Str("c'd".into()),
                Tok::StringName("name".into()),
                Tok::NodePath("path/x".into()),
                Tok::Str("raw\\n".into()),
                Tok::Str("é".into()),
            ]
        );
        assert_eq!(toks("\"\"\"one\ntwo\"\"\"")[0], Tok::Str("one\ntwo".into()));
    }

    #[test]
    fn node_paths_and_modulo() {
        assert_eq!(
            toks("f($Sprite, $Body/Arm, $\"Odd name\", %Score, $../Other, a % b)")[2..15],
            [
                Tok::GetNode("Sprite".into()),
                Tok::Comma,
                Tok::GetNode("Body/Arm".into()),
                Tok::Comma,
                Tok::GetNode("Odd name".into()),
                Tok::Comma,
                Tok::UniqueNode("Score".into()),
                Tok::Comma,
                Tok::GetNode("../Other".into()),
                Tok::Comma,
                ident("a"),
                Tok::Percent,
                ident("b"),
            ]
        );
        // `$A / 2` divides; the path only takes a `/` directly before a name.
        assert_eq!(
            toks("$A / 2")[..3],
            [Tok::GetNode("A".into()), Tok::Slash, Tok::Int(2)]
        );
    }

    #[test]
    fn operators_take_the_longest_match() {
        assert_eq!(
            toks("a **= b ** c -> d <<= 1 := e")[..12],
            [
                ident("a"),
                Tok::StarStarAssign,
                ident("b"),
                Tok::StarStar,
                ident("c"),
                Tok::Arrow,
                ident("d"),
                Tok::ShlAssign,
                Tok::Int(1),
                Tok::Colon,
                Tok::Assign,
                ident("e"),
            ]
        );
    }

    #[test]
    fn annotations_and_keywords() {
        assert_eq!(
            toks("@export var speed: float")[..5],
            [
                Tok::Annotation("export".into()),
                Tok::Var,
                ident("speed"),
                Tok::Colon,
                ident("float"),
            ]
        );
    }

    #[test]
    fn positions_are_line_and_column() {
        let tokens = lex("var a\n\tb").unwrap();
        assert_eq!(tokens[1].pos, Pos::new(1, 5));
        let b = tokens.iter().find(|t| t.tok == ident("b")).unwrap();
        assert_eq!(b.pos, Pos::new(2, 2));
    }

    #[test]
    fn errors() {
        let e = lex("func f():\n\tpass\n    pass\n").unwrap_err();
        assert_eq!(e.pos.line, 3);
        assert!(e.message.contains("spaces"), "{}", e.message);

        let e = lex("if a:\n\t\tb\n\tc\n").unwrap_err();
        assert!(e.message.contains("doesn't match"), "{}", e.message);

        assert!(lex("\"open").unwrap_err().message.contains("never closed"));
        assert!(lex("f(1, 2").unwrap_err().message.contains("never closed"));
        assert!(lex("f(1]").unwrap_err().message.contains("closes"));
        assert!(lex("a ` b").unwrap_err().message.contains("unexpected"));
    }

    #[test]
    fn dedents_close_at_end_of_file() {
        let t = toks("func f():\n\tif a:\n\t\tpass");
        assert_eq!(
            t[t.len() - 4..],
            [Tok::Newline, Tok::Dedent, Tok::Dedent, Tok::Eof]
        );
    }

    #[test]
    fn lexes_the_test_project() {
        for src in [
            include_str!("../../../tests/projects/player/player.gd"),
            include_str!("../../../tests/projects/player/enemy.gd"),
        ] {
            let tokens = lex(src).unwrap();
            let indents = tokens.iter().filter(|t| t.tok == Tok::Indent).count();
            let dedents = tokens.iter().filter(|t| t.tok == Tok::Dedent).count();
            assert!(indents > 0);
            assert_eq!(indents, dedents);
        }
    }

    #[test]
    fn cases_from_godots_test_suite() {
        // Comment lines inside a backslash continuation.
        let t = toks("if a \\\n\t\t# note\n\t\tand b:\n\tpass\n");
        assert_eq!(
            t[..5],
            [Tok::If, ident("a"), Tok::And, ident("b"), Tok::Colon]
        );
        // Blank lines may mix tabs and spaces.
        assert!(lex("func f():\n \t\n\tpass\n").is_ok());
        // Combining marks in names.
        assert_eq!(toks("var क्ष := 1")[1], ident("क्ष"));
        // Paths with unique segments and quoted parts.
        assert_eq!(
            toks("f($%\"Hey\"/\"%Howdy\")")[2],
            Tok::GetNode("%Hey/%Howdy".into())
        );
        // The most negative 64-bit int, written out.
        assert_eq!(toks("9223372036854775808")[0], Tok::Int(i64::MIN));
    }

    #[test]
    fn review_fixes() {
        // Division right after a path, with no spaces.
        assert_eq!(
            toks("$A/2")[..3],
            [Tok::GetNode("A".into()), Tok::Slash, Tok::Int(2)]
        );
        assert_eq!(
            toks("$A/.5")[..3],
            [Tok::GetNode("A".into()), Tok::Slash, Tok::Float(0.5)]
        );
        assert_eq!(toks("$A/../B")[0], Tok::GetNode("A/../B".into()));
        // A backslash continuation in a string with CRLF line endings.
        assert_eq!(toks("\"a\\\r\nb\"")[0], Tok::Str("ab".into()));
        // Literals past 2^63 are errors, not negative numbers.
        assert!(lex("9223372036854775809").is_err());
        assert!(lex("18446744073709551615").is_err());
        assert!(lex("0xFFFFFFFFFFFFFFFF").is_err());
        assert_eq!(toks("0x8000000000000000")[0], Tok::Int(i64::MIN));
        // Repeated '_' in hex and binary, as in decimal.
        assert!(lex("0x1__0").is_err());
        assert!(lex("0b1__0").is_err());
        assert_eq!(toks("0x1_0")[0], Tok::Int(16));
    }
}

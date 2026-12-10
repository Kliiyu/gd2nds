//! lib.rs
//! The GDScript front end of gd2nds: it turns `.gd` files into C.
//!
//! The stages run in order, each in its own module:
//!
//! 1. [`lexer`]: source text to tokens, with INDENT and DEDENT for blocks.
//! 2. [`parser`]: tokens to the syntax tree in [`ast`].
//! 3. [`check`]: names resolved and types checked across all of a
//!    project's scripts, giving the typed program in [`typed`]. Godot's
//!    classes come from [`api`]; what the DS supports, from [`bindings`].
//! 4. [`lower`]: the typed program to the C-shaped [`ir`].
//! 5. [`emit_c`]: the IR to C99 for the DS runtime.

pub mod api;
pub mod ast;
pub mod bindings;
pub mod check;
pub mod diagnostic;
pub mod emit_c;
pub mod ir;
pub mod lexer;
pub mod lower;
pub mod parser;
pub mod typed;

pub use diagnostic::Diagnostic;

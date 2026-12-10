//! lib.rs
//! The GDScript front end of gd2nds: it turns `.gd` files into C.
//!
//! The stages run in order, each in its own module:
//!
//! 1. [`lexer`]: source text to tokens, with INDENT and DEDENT for blocks.

pub mod diagnostic;
pub mod lexer;

pub use diagnostic::Diagnostic;

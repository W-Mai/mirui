//! Shared `syn` + `xrune` DSL frontend and normalized intermediate language
//! for `mirui-macros` (AOT Rust code generation) and `mircc` (bytecode compilation).
//!
//! Deliberately depends only on `proc_macro2`, `syn`, `quote`, `xrune`, and
//! `mirui-schema` — never on `proc_macro` — so compilers, linters, and build
//! tools can invoke the exact same parser outside procedural macros.

pub mod anim;
pub mod animate;
pub mod binding;
pub mod component;
pub mod compose;
pub mod compose_decl;
pub mod event;
pub mod expr_macro;
pub mod install;
pub mod layout;
pub mod model;
pub mod model_decl;
pub mod module;
pub mod niche;
#[doc(hidden)]
pub mod resolve;
pub mod signature;
pub mod style;
pub mod system;
pub mod timer;
pub mod ui;
pub mod ui_rules;
pub mod visit_id;

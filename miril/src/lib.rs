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
pub mod diag;
pub mod event;
pub mod expr_macro;
pub mod hir;
pub mod infer;
pub mod install;
pub mod layout;
pub mod model;
pub mod model_decl;
pub mod module;
pub mod niche;
pub mod preview_decl;
#[doc(hidden)]
pub mod resolve;
pub mod resolve_names;
pub mod signature;
pub mod style;
pub mod style_expand;
pub mod system;
pub mod thir;
pub mod timer;
pub mod ui;
pub mod ui_rules;
pub mod undescribed;
pub mod vector;
pub mod visit_id;

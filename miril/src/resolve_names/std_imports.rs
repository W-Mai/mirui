//! Imports from `std`, `core` and `alloc` that name no prelude item but
//! are valid Rust: the built-in macros (`use alloc::format;`), the
//! traits whose methods are built in (`ToString`, `ToOwned`, `fmt::Write`),
//! and language types by their full path (`alloc::rc::Rc`), which are then
//! reported where they are used, as without the import.

use super::{Binding, Ns, Resolver, STD_ROOTS, lang_by_name, lang_ns};
use crate::hir::{DefId, UseDecl};

/// Macros the type checker expands by name.
const BUILTIN_MACROS: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "concat",
    "dbg",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "eprint",
    "eprintln",
    "format",
    "format_args",
    "include_bytes",
    "include_str",
    "matches",
    "panic",
    "print",
    "println",
    "stringify",
    "todo",
    "unimplemented",
    "unreachable",
    "vec",
    "write",
    "writeln",
];

/// Traits whose methods the type checker provides for the language types.
const BUILTIN_METHOD_TRAITS: &[&str] = &["ToString", "ToOwned"];

impl Resolver<'_> {
    /// Bind a standard library import the prelude has no item for;
    /// `true` when it is one.
    pub(super) fn std_import(&mut self, module: DefId, decl: &UseDecl, alias: &str) -> bool {
        let (Some(root), Some(last)) = (decl.path.first(), decl.path.last()) else {
            return false;
        };
        if decl.glob || decl.path.len() < 2 || !STD_ROOTS.contains(&root.as_str()) {
            return false;
        }
        // `fmt::Write` brings `write!` on a `String` into scope.
        let fmt_write = last == "Write" && decl.path.len() == 3 && decl.path[1] == "fmt";
        if fmt_write
            || BUILTIN_MACROS.contains(&last.as_str())
            || BUILTIN_METHOD_TRAITS.contains(&last.as_str())
        {
            return true;
        }
        let Some(lang) = lang_by_name(last) else {
            return false;
        };
        let scope = self.scopes.get_mut(&module).expect("module scope");
        let map = match lang_ns(lang) {
            Ns::Type => &mut scope.types,
            Ns::Value => &mut scope.values,
        };
        map.entry(alias.to_string()).or_insert(Binding {
            res: super::Res::Lang(lang),
            public: decl.public,
        });
        true
    }
}

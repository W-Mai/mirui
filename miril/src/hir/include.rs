//! `include_str!` and `include_bytes!`: the named file is read when the
//! crate is built, relative to the source file that names it, as in Rust.

use std::collections::BTreeMap;

use syn::visit::Visit;

use super::SourceLoader;
use crate::diag::FileId;

/// File contents by naming source file and written path; `None` when the
/// file could not be read.
pub type Includes = BTreeMap<(FileId, String), Option<Vec<u8>>>;

/// The written path of an `include_str!` / `include_bytes!` call.
pub fn include_path(mac: &syn::Macro) -> Option<String> {
    let name = mac.path.segments.last()?.ident.to_string();
    if !matches!(name.as_str(), "include_str" | "include_bytes") {
        return None;
    }
    mac.parse_body::<syn::LitStr>().ok().map(|l| l.value())
}

/// Read every file the macros of `parsed` include.
pub(super) fn collect(
    parsed: &syn::File,
    file: FileId,
    path: &str,
    loader: &mut dyn SourceLoader,
    out: &mut Includes,
) {
    struct Find(Vec<String>);
    impl<'ast> Visit<'ast> for Find {
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            if let Some(p) = include_path(mac) {
                self.0.push(p);
            }
        }
    }
    let mut find = Find(Vec::new());
    find.visit_file(parsed);
    for rel in find.0 {
        out.entry((file, rel.clone()))
            .or_insert_with(|| loader.load_file(path, &rel));
    }
}

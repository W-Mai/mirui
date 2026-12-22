use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use syn::visit::Visit;

/// Allowed single-file integration test binaries directly under `<crate>/tests/<name>.rs`.
///
/// Format: `(crate_rel_dir, target_stem)`.
const ALLOWED_LOOSE_INTEGRATION_TESTS: &[(&str, &str)] = &[
    // L4 process-global / custom-harness isolated binaries in root `mirui`
    (".", "log_bridge"),
    (".", "native_clipboard"),
    (".", "sdl_poll_event"),
    // L3 cross-crate derive check
    ("mirui-macros", "model_cross_crate"),
    // L4 full demo matrix in `gallery`
    ("gallery", "gallery_theme_viewport_matrix"),
    // Small single-target / two-target crates
    ("miril", "style_expand"),
    ("docs/examples/first-app", "checkpoints"),
    ("docs/examples/mirvm-playground", "dual_mode"),
    ("docs/examples/mirvm-playground", "pace"),
];

/// Production source filenames ending in `_test.rs` that are real library modules,
/// not unit-test files (verified to contain zero `#[test]` / inline `#[cfg(test)]`).
const PRODUCTION_TEST_SUFFIX_FILES: &[&str] = &["hit_test.rs"];

/// Only permitted `harness = false` OS-main-thread integration test that includes
/// platform clipboard modules directly (cannot execute under libtest worker threads).
const ALLOWED_SRC_PIERCING_INTEGRATION_TESTS: &[&str] = &["tests/native_clipboard.rs"];

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    pub(crate) crates_checked: usize,
    pub(crate) src_files_checked: usize,
    pub(crate) test_files_checked: usize,
}

pub(super) fn check() -> super::Result {
    let root = PathBuf::from(super::project_root());
    match check_workspace(&root) {
        Ok(summary) => {
            println!(
                "  ✅ test-layout passed ({} crates, {} src files, {} test files).",
                summary.crates_checked, summary.src_files_checked, summary.test_files_checked
            );
            Ok(())
        }
        Err(violations) => {
            let mut msg = format!(
                "test-layout failed with {} violation(s) (see docs/zh/test-architecture.md):\n",
                violations.len()
            );
            for v in violations {
                msg.push_str("  - ");
                msg.push_str(&v);
                msg.push('\n');
            }
            Err(msg.into())
        }
    }
}

pub(crate) fn check_workspace(root: &Path) -> std::result::Result<Summary, Vec<String>> {
    let crate_dirs = discover_workspace_crates(root)?;
    let mut violations = Vec::new();
    let mut summary = Summary::default();

    for rel_crate in crate_dirs {
        let crate_dir = if rel_crate == "." {
            root.to_path_buf()
        } else {
            root.join(&rel_crate)
        };
        if !crate_dir.join("Cargo.toml").is_file() {
            continue;
        }
        summary.crates_checked += 1;
        check_crate(root, &rel_crate, &crate_dir, &mut summary, &mut violations);
    }

    if violations.is_empty() {
        Ok(summary)
    } else {
        Err(violations)
    }
}

fn discover_workspace_crates(root: &Path) -> std::result::Result<Vec<String>, Vec<String>> {
    let manifest_path = root.join("Cargo.toml");
    let text = fs::read_to_string(&manifest_path)
        .map_err(|err| vec![format!("failed to read {}: {err}", manifest_path.display())])?;
    let mut members = BTreeSet::new();
    if root.join("src").is_dir() {
        members.insert(".".to_owned());
    }
    let mut in_workspace = false;
    let mut in_members = false;
    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            in_workspace = line == "[workspace]";
            in_members = false;
            continue;
        }
        if !in_workspace {
            continue;
        }
        if let Some(rest) = line.strip_prefix("members") {
            let rest = rest.trim_start();
            if let Some(after_eq) = rest.strip_prefix('=') {
                in_members = true;
                extract_quoted_strings(after_eq, &mut members);
                if after_eq.contains(']') {
                    in_members = false;
                }
            }
            continue;
        }
        if in_members {
            extract_quoted_strings(line, &mut members);
            if line.contains(']') {
                in_members = false;
            }
        }
    }
    Ok(members.into_iter().collect())
}

fn extract_quoted_strings(s: &str, out: &mut BTreeSet<String>) {
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '"' {
            let mut val = String::new();
            for ch in chars.by_ref() {
                if ch == '"' {
                    break;
                }
                val.push(ch);
            }
            if !val.is_empty() {
                out.insert(val);
            }
        }
    }
}

fn check_crate(
    workspace_root: &Path,
    rel_crate: &str,
    crate_dir: &Path,
    summary: &mut Summary,
    violations: &mut Vec<String>,
) {
    let manifest_text = fs::read_to_string(crate_dir.join("Cargo.toml")).unwrap_or_default();
    let test_required_features = parse_test_required_features(&manifest_text);
    let has_contract_metadata = manifest_text.contains("contract-tests");

    // 1. Check `src/` for R1, R2, R6
    let src_dir = crate_dir.join("src");
    if src_dir.is_dir() {
        for file in collect_rs_files(&src_dir) {
            summary.src_files_checked += 1;
            let rel_from_root = rel_posix(&file, workspace_root);
            let rel_from_src = rel_posix(&file, &src_dir);
            let file_name = file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();

            // R1: zero test-only files inside src/
            let in_tests_subdir = rel_from_src.split('/').any(|seg| seg == "tests");
            let is_forbidden_name = file_name == "tests.rs"
                || file_name == "test_support.rs"
                || file_name.ends_with("_tests.rs")
                || (file_name.ends_with("_test.rs")
                    && !PRODUCTION_TEST_SUFFIX_FILES.contains(&file_name));
            if in_tests_subdir || is_forbidden_name {
                violations.push(format!(
                    "[R1] test-only file under src/: {rel_from_root} (move to {}/tests/unit/)",
                    if rel_crate == "." { "." } else { rel_crate }
                ));
            }

            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };

            // R2 & R6: parse with syn only when relevant tokens are present (zero false negatives)
            let maybe_test =
                text.contains("test") || text.contains("kani") || text.contains("verus_keep_ghost");
            let maybe_alloc =
                rel_from_root != "test-support/src/alloc_track.rs" && text.contains("GlobalAlloc");
            if (maybe_test || maybe_alloc)
                && let Ok(parsed) = syn::parse_file(&text)
            {
                if maybe_alloc {
                    let mut alloc_visitor = GlobalAllocVisitor {
                        file: &rel_from_root,
                        violations,
                    };
                    alloc_visitor.visit_file(&parsed);
                }
                if maybe_test {
                    let mut visitor = SrcInlineTestVisitor {
                        file: &rel_from_root,
                        violations,
                    };
                    visitor.visit_file(&parsed);
                }
            }
        }
    }

    // 2. Check `tests/` for R3, R4, R5, R6, R7
    let tests_dir = crate_dir.join("tests");
    if !tests_dir.is_dir() {
        return;
    }

    // R3: disallow loose tests/*.rs outside explicit allowlist
    if let Ok(entries) = fs::read_dir(&tests_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().is_some_and(|e| e == "rs") {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                let allowed = ALLOWED_LOOSE_INTEGRATION_TESTS
                    .iter()
                    .any(|&(c, t)| c == rel_crate && t == stem);
                if !allowed {
                    violations.push(format!(
                        "[R3] loose integration test binary {}: group into tests/<crate>_<domain>/main.rs",
                        rel_posix(&path, workspace_root)
                    ));
                }
            }
        }
    }

    let mut trybuild_calls: Vec<String> = Vec::new();
    let mut integration_entries: Vec<(String, PathBuf)> = Vec::new();

    if let Ok(entries) = fs::read_dir(&tests_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().is_some_and(|e| e == "rs") {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    integration_entries.push((stem.to_owned(), path));
                }
            } else if path.is_dir() {
                let main_rs = path.join("main.rs");
                if main_rs.is_file()
                    && let Some(dir_name) = path.file_name().and_then(|s| s.to_str())
                {
                    integration_entries.push((dir_name.to_owned(), main_rs));
                }
            }
        }
    }

    // R7: inner #![cfg(feature = "...")] on integration test entrypoints must declare [[test]] required-features
    for (target_name, entry_path) in integration_entries {
        let Ok(text) = fs::read_to_string(&entry_path) else {
            continue;
        };
        if !text.contains("feature") {
            continue;
        }
        let Ok(parsed) = syn::parse_file(&text) else {
            continue;
        };
        let required_by_cfg = extract_inner_required_features(&parsed.attrs);
        if !required_by_cfg.is_empty() {
            let declared = test_required_features.get(&target_name);
            let missing: Vec<_> = required_by_cfg
                .iter()
                .filter(|feat| !declared.is_some_and(|set| set.contains(*feat)))
                .cloned()
                .collect();
            if !missing.is_empty() {
                violations.push(format!(
                    "[R7] {} gates target `{target_name}` with inner `#![cfg(...)]` for feature(s) {:?} without matching `[[test]] required-features` in Cargo.toml",
                    rel_posix(&entry_path, workspace_root),
                    missing
                ));
            }
        }
    }

    for file in collect_rs_files(&tests_dir) {
        summary.test_files_checked += 1;
        let rel_from_root = rel_posix(&file, workspace_root);
        let rel_from_tests = rel_posix(&file, &tests_dir);
        let is_unit_dir = rel_from_tests.starts_with("unit/");

        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };

        // Ignore trybuild fixture sources under ui/, /fail/, or /pass/
        let is_trybuild_fixture = rel_from_tests.contains("/fail/")
            || rel_from_tests.contains("/pass/")
            || rel_from_tests.starts_with("ui/");
        if is_trybuild_fixture {
            continue;
        }

        let maybe_alloc = text.contains("GlobalAlloc");
        let maybe_trybuild = text.contains("TestCases");
        let maybe_src_pierce = !is_unit_dir
            && !ALLOWED_SRC_PIERCING_INTEGRATION_TESTS.contains(&rel_from_root.as_str())
            && text.contains("src/");
        if !maybe_alloc && !maybe_trybuild && !maybe_src_pierce {
            continue;
        }

        let Ok(parsed) = syn::parse_file(&text) else {
            continue;
        };

        // R6: single GlobalAlloc across workspace
        if maybe_alloc {
            let mut alloc_visitor = GlobalAllocVisitor {
                file: &rel_from_root,
                violations,
            };
            alloc_visitor.visit_file(&parsed);
        }

        // R4: trybuild::TestCases::new() count per crate
        if maybe_trybuild {
            let mut trybuild_visitor = TrybuildVisitor::default();
            trybuild_visitor.visit_file(&parsed);
            for _ in 0..trybuild_visitor.count {
                trybuild_calls.push(rel_from_root.clone());
            }
        }

        // R5: disallow #[path = "...src/..."] or include!("...src/...") outside tests/unit/
        if maybe_src_pierce {
            let mut visitor = SrcPiercingVisitor {
                file: &rel_from_root,
                violations,
            };
            visitor.visit_file(&parsed);
        }
    }

    if trybuild_calls.len() > 1 {
        violations.push(format!(
            "[R4] crate `{rel_crate}` creates {} trybuild::TestCases instances (max 1): {}",
            trybuild_calls.len(),
            trybuild_calls.join(", ")
        ));
    }
    if !trybuild_calls.is_empty() && !has_contract_metadata {
        violations.push(format!(
            "[R4] crate `{rel_crate}` runs trybuild ({}) without registering `[package.metadata.ci].contract-tests` in Cargo.toml",
            trybuild_calls.join(", ")
        ));
    }
}

struct GlobalAllocVisitor<'a> {
    file: &'a str,
    violations: &'a mut Vec<String>,
}

impl<'ast> Visit<'ast> for GlobalAllocVisitor<'_> {
    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        if node.trait_.as_ref().is_some_and(|(_, path, _)| {
            path.segments
                .last()
                .is_some_and(|seg| seg.ident == "GlobalAlloc")
        }) {
            self.violations.push(format!(
                "[R6] duplicate `impl GlobalAlloc` in {} (use `mirui_test_support::install_tracking_allocator!()`)",
                self.file
            ));
        }
        syn::visit::visit_item_impl(self, node);
    }
}

#[derive(Default)]
struct TrybuildVisitor {
    count: usize,
}

impl<'ast> Visit<'ast> for TrybuildVisitor {
    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if let syn::Expr::Path(expr_path) = node.func.as_ref() {
            let mut rev = expr_path.path.segments.iter().rev();
            if rev.next().is_some_and(|seg| seg.ident == "new")
                && rev.next().is_some_and(|seg| seg.ident == "TestCases")
            {
                self.count += 1;
            }
        }
        syn::visit::visit_expr_call(self, node);
    }
}

struct SrcInlineTestVisitor<'a> {
    file: &'a str,
    violations: &'a mut Vec<String>,
}

impl<'ast> Visit<'ast> for SrcInlineTestVisitor<'_> {
    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        if has_test_attr(&node.attrs) {
            self.violations.push(format!(
                "[R2] standalone `#[test]` fn `{}` inside src/: {} (move to tests/unit/)",
                node.sig.ident, self.file
            ));
        }
        if has_kani_proof_attr(&node.attrs) {
            self.violations.push(format!(
                "[R2] standalone `#[kani::proof]` fn `{}` inside src/: {} (move to proofs/kani/)",
                node.sig.ident, self.file
            ));
        }
        syn::visit::visit_item_fn(self, node);
    }

    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if node.content.is_some() && is_cfg_test_only(&node.attrs) {
            self.violations.push(format!(
                "[R2] inline `#[cfg(test)] mod {} {{ ... }}` inside src/: {} (extract to tests/unit/)",
                node.ident, self.file
            ));
            // Do not double-report every #[test] inside this already-flagged inline mod.
            return;
        }
        if node.content.is_some() && is_cfg_only(&node.attrs, "kani") {
            self.violations.push(format!(
                "[R2] inline `#[cfg(kani)] mod {} {{ ... }}` inside src/: {} (extract to proofs/kani/)",
                node.ident, self.file
            ));
            return;
        }
        if node.content.is_some() && is_cfg_only(&node.attrs, "verus_keep_ghost") {
            self.violations.push(format!(
                "[R2] inline `#[cfg(verus_keep_ghost)] mod {} {{ ... }}` inside src/: {} (extract to proofs/verus/)",
                node.ident, self.file
            ));
            return;
        }
        syn::visit::visit_item_mod(self, node);
    }
}

struct SrcPiercingVisitor<'a> {
    file: &'a str,
    violations: &'a mut Vec<String>,
}

impl<'ast> Visit<'ast> for SrcPiercingVisitor<'_> {
    fn visit_attribute(&mut self, attr: &'ast syn::Attribute) {
        if attr.path().is_ident("path")
            && let syn::Meta::NameValue(nv) = &attr.meta
            && let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(lit),
                ..
            }) = &nv.value
        {
            let val = lit.value();
            if val.contains("src/") {
                self.violations.push(format!(
                    "[R5] integration test {} pierces private source via `#[path = \"{val}\"]` (move to tests/unit/)",
                    self.file
                ));
            }
        }
        syn::visit::visit_attribute(self, attr);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac.path.is_ident("include")
            && let Ok(lit) = syn::parse2::<syn::LitStr>(mac.tokens.clone())
        {
            let val = lit.value();
            if val.contains("src/") {
                self.violations.push(format!(
                    "[R5] integration test {} pierces private source via `include!(\"{val}\")` (move to tests/unit/)",
                    self.file
                ));
            }
        }
        syn::visit::visit_macro(self, mac);
    }
}

fn has_test_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        let segs: Vec<_> = attr
            .path()
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        segs.last().is_some_and(|last| last == "test")
            && (segs.len() == 1 || segs.ends_with(&["v1".into(), "test".into()]))
    })
}

fn has_kani_proof_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        let segs: Vec<_> = attr
            .path()
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        segs.len() == 2 && segs[0] == "kani" && segs[1] == "proof"
    })
}

fn is_cfg_test_only(attrs: &[syn::Attribute]) -> bool {
    is_cfg_only(attrs, "test")
}

fn is_cfg_only(attrs: &[syn::Attribute], flag: &str) -> bool {
    attrs.iter().any(|attr| {
        if !attr.path().is_ident("cfg") {
            return false;
        }
        let Ok(meta) = attr.parse_args::<syn::Meta>() else {
            return false;
        };
        meta_requires_flag(&meta, flag)
    })
}

fn meta_requires_flag(meta: &syn::Meta, flag: &str) -> bool {
    match meta {
        syn::Meta::Path(path) => path.is_ident(flag),
        syn::Meta::List(list) if list.path.is_ident("all") => list
            .parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            )
            .is_ok_and(|items| items.iter().any(|item| meta_requires_flag(item, flag))),
        _ => false,
    }
}

fn extract_inner_required_features(attrs: &[syn::Attribute]) -> Vec<String> {
    let mut out = Vec::new();
    for attr in attrs {
        if !matches!(attr.style, syn::AttrStyle::Inner(_)) || !attr.path().is_ident("cfg") {
            continue;
        }
        if let Ok(meta) = attr.parse_args::<syn::Meta>() {
            collect_and_features(&meta, &mut out);
        }
    }
    out
}

fn collect_and_features(meta: &syn::Meta, out: &mut Vec<String>) {
    match meta {
        syn::Meta::NameValue(nv) if nv.path.is_ident("feature") => {
            if let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(lit),
                ..
            }) = &nv.value
            {
                out.push(lit.value());
            }
        }
        syn::Meta::List(list) if list.path.is_ident("all") => {
            if let Ok(items) = list.parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            ) {
                for item in &items {
                    collect_and_features(item, out);
                }
            }
        }
        _ => {}
    }
}

fn parse_test_required_features(manifest: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut in_test = false;
    let mut cur_name: Option<String> = None;
    let mut cur_feats: BTreeSet<String> = BTreeSet::new();
    let mut in_req_array = false;

    let flush = |name: &mut Option<String>,
                 feats: &mut BTreeSet<String>,
                 map: &mut BTreeMap<String, BTreeSet<String>>| {
        if let Some(n) = name.take()
            && !feats.is_empty()
        {
            map.insert(n, std::mem::take(feats));
        }
        feats.clear();
    };

    for raw_line in manifest.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            flush(&mut cur_name, &mut cur_feats, &mut map);
            in_test = line == "[[test]]";
            in_req_array = false;
            continue;
        }
        if !in_test {
            continue;
        }
        if let Some(rest) = line.strip_prefix("name")
            && let Some(after_eq) = rest.trim_start().strip_prefix('=')
        {
            let mut vals = BTreeSet::new();
            extract_quoted_strings(after_eq, &mut vals);
            cur_name = vals.into_iter().next();
            continue;
        }
        if let Some(rest) = line.strip_prefix("required-features")
            && let Some(after_eq) = rest.trim_start().strip_prefix('=')
        {
            in_req_array = true;
            extract_quoted_strings(after_eq, &mut cur_feats);
            if after_eq.contains(']') {
                in_req_array = false;
            }
            continue;
        }
        if in_req_array {
            extract_quoted_strings(line, &mut cur_feats);
            if line.contains(']') {
                in_req_array = false;
            }
        }
    }
    flush(&mut cur_name, &mut cur_feats, &mut map);
    map
}

fn collect_rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_rs_files_inner(dir, &mut out);
    out.sort();
    out
}

fn collect_rs_files_inner(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files_inner(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn rel_posix(path: &Path, base: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[cfg(test)]
#[path = "../tests/unit/test_layout.rs"]
mod tests;

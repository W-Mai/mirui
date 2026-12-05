//! `cargo xtask dyn-corpus`: compile the dynamic-module corpus with both
//! pipelines.
//!
//! A unit of the corpus is a module file. Files are compiled per crate, from
//! the crate root through the `mod` graph, so `use super::..` and
//! `crate::..` resolve as they do natively: every `lib.rs` / `main.rs` under a
//! group is a root, and a module file no root reaches is a root of its own
//! (dynamic modules such as `modules/panel.rs`). Each gallery demo is a
//! crate of its own, rooted at the gallery's `mod.rs` reduced to the demo,
//! the other demos it names and the registry's constants; the rest of that
//! `mod.rs` is the gallery's host code. A `lib.rs` /
//! `main.rs` root is host code: it is compiled reduced to its `mod`
//! declarations, so the crate is its module tree. Host entry points
//! (`lib.rs`, `main.rs`, `web.rs`, `build.rs`, generated `*.bind.rs`) are
//! never counted as units.
//!
//! - typed pipeline: the front end checks the whole crate, host root
//!   included, and a file passes when no diagnostic points into it and, once
//!   no module file has one, the crate without its host code (the reduced
//!   root) compiles, generates code and verifies. Diagnostics in host code
//!   are listed but not held against module files;
//! - old pipeline (`mircc check`): it stops at the first error, so a file
//!   passes only when its whole crate compiles.
//!
//! `--new-pipeline` makes `--failures` and `--errors` describe the typed
//! pipeline (every error, by kind) instead of the old one (first error per
//! crate). `--list` prints every typed-pipeline error with its file and
//! line; `--group` limits the run to one group. Corpus files are only parsed and compiled; nothing in them is
//! built or run.
//!
//! `--scoped` marks each unit file in or out of the acceptance scope: the
//! module part of potato-bro (`data`, `sim`, `model`, `ui`, `i18n`,
//! `theme`, `input`, `systems`), the gallery demos and the templates are
//! in; host-side and platform glue (potato-bro's `audio`, `save`, `view`,
//! the docs examples and the example firmware crates) is out. It prints
//! the in-scope files per group that compile on the typed pipeline and
//! those it owns (their crate compiles and every `#[compose]` in them was
//! compiled by the typed pipeline, none by the role lowering), lists the out-of-scope files
//! once, and limits `--errors` and `--list` to in-scope files. Host-side
//! items are out of scope too, per item: the in-scope groups are checked
//! from copies (under the target directory) in which the functions whose
//! signature names `App` (`setup_app`, with its `with_widget`
//! registrations) and the `DemoSize` constants are blanked out; they are
//! listed once.
//!
//! Both pipelines see the APIs the potato-bro build has: `mirui` with its
//! `audio` and `persistence` namespaces, and the sprite-stack extension,
//! whose description file its `native_api` example writes (as for
//! `mircc --extension`). `--extension` adds more description files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mircc::new_pipeline::{self, Input};
use miril::diag::{FileId, Severity};
use mirui::api::ApiDescription;

use crate::Result;

const USAGE: &str = "usage: cargo xtask dyn-corpus [--templates <dir>] [--examples <dir>] \
                     [--potato <dir>] [--extension <api.mrapi>]... [--new-pipeline] \
                     [--group <name>] [--failures] [--errors] [--list] [--scoped]";

const HOST_FILES: &[&str] = &["lib.rs", "main.rs", "web.rs", "build.rs"];

struct Group {
    name: &'static str,
    /// Module files counted as units.
    files: Vec<PathBuf>,
    /// Crate roots (`lib.rs` / `main.rs`) found under the group.
    roots: Vec<PathBuf>,
    /// Why the group has no files, when it was not found.
    missing: Option<String>,
    /// Each file is a demo of the gallery, a crate of its own (see
    /// [`Group::demo_crates`]).
    demos: bool,
}

/// One crate: a root and the unit files it loads.
struct Crate {
    root: PathBuf,
    files: Vec<PathBuf>,
    /// The root's text, when it is not the file's own.
    text: Option<String>,
}

impl Crate {
    /// The root text without host code (see [`root_text`]).
    fn module_text(&self) -> Option<String> {
        self.text.clone().or_else(|| root_text(&self.root))
    }
}

/// Result of one pipeline over one crate.
#[derive(Default)]
struct Outcome {
    /// Errors per unit file, one line each.
    by_file: BTreeMap<PathBuf, Vec<String>>,
    /// Errors of the crate as a whole (code generation, verification,
    /// panics); they fail every file.
    other: Vec<String>,
    /// Diagnostics in host code (a `lib.rs` / `main.rs` root, `web.rs`);
    /// listed, but not held against the module files.
    host: Vec<String>,
    /// `#[compose]` functions the role lowering compiled, per file, when
    /// the crate compiled.
    role_lowered: BTreeMap<PathBuf, Vec<String>>,
    /// The crate compiled through code generation, so `role_lowered` is
    /// known.
    generated: bool,
}

impl Outcome {
    fn passes(&self, file: &Path) -> bool {
        self.other.is_empty() && !self.by_file.contains_key(file)
    }

    /// The crate compiles and the typed pipeline owns all of the file's
    /// composes. Unknown, so false, while the crate does not compile.
    fn typed_owned(&self, file: &Path) -> bool {
        self.generated && self.passes(file) && !self.role_lowered.contains_key(file)
    }

    fn crate_passes(&self) -> bool {
        self.other.is_empty() && self.by_file.is_empty()
    }

    fn first(&self) -> Option<&String> {
        self.other
            .first()
            .or_else(|| self.by_file.values().flatten().next())
    }
}

#[derive(Default)]
struct Tally {
    files: usize,
    crates: usize,
    old_files: usize,
    old_crates: usize,
    new_files: usize,
    new_crates: usize,
}

pub fn run(args: &[String]) -> Result {
    let mut templates = None;
    let mut examples = None;
    let mut potato = None;
    let mut failures = false;
    let mut errors = false;
    let mut new_pipeline = false;
    let mut extension_files = Vec::new();
    let mut only = None;
    let mut list = false;
    let mut scoped = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--templates" => templates = args.next().map(PathBuf::from),
            "--examples" => examples = args.next().map(PathBuf::from),
            "--potato" => potato = args.next().map(PathBuf::from),
            "--failures" => failures = true,
            "--errors" => errors = true,
            "--list" => list = true,
            "--scoped" => scoped = true,
            "--group" => only = Some(args.next().ok_or(USAGE)?.clone()),
            "--new-pipeline" => new_pipeline = true,
            "--extension" => extension_files.push(PathBuf::from(args.next().ok_or(USAGE)?)),
            _ => return Err(USAGE.into()),
        }
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("xtask has no parent directory")?
        .to_path_buf();
    // With `--scoped`, the in-scope groups are checked from copies without
    // their host-side items.
    let mut paths = Paths {
        root: root.clone(),
        copies: Vec::new(),
    };
    let mut host_items = Vec::new();
    let mut module_part = |name: &str, dir: Option<PathBuf>| -> Result<Option<PathBuf>> {
        match dir {
            Some(dir) if scoped && dir.is_dir() => {
                let copy = scoped_copy_dir(&root)?.join(name);
                if copy.exists() {
                    std::fs::remove_dir_all(&copy)?;
                }
                copy_without_host_items(&dir, &copy, &mut host_items)?;
                paths.copies.push((canonical(&copy), dir));
                Ok(Some(copy))
            }
            dir => Ok(dir),
        }
    };
    let gallery = module_part("gallery", Some(root.join("src/gallery/demos")))?.unwrap_or_default();
    let templates = module_part("templates", templates.map(|dir| dir.join("templates")))?;
    let potato = module_part("potato-bro", potato)?;
    let groups = [
        Group::demos("gallery", &gallery),
        Group::recursive("docs", Some(root.join("docs/examples")), "src"),
        Group::recursive("templates", templates, ""),
        Group::recursive(
            "examples",
            examples.map(|dir| dir.join("examples")),
            "modules",
        ),
        Group::recursive("potato-bro", potato, ""),
    ];

    let extra = extension_apis(&root, &extension_files)?;
    let compiler = with_apis(mircc::Compiler::new(), &extra);
    let apis = new_pipeline::catalog_apis(&extra);
    let mut total = Tally::default();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut out_of_scope = Vec::new();
    let mut scope_lines = Vec::new();
    println!(
        "{:<12} {:>6} {:>8} {:>8} {:>7} {:>8} {:>8}",
        "group", "files", "old pass", "new pass", "crates", "old pass", "new pass"
    );
    for group in &groups {
        if only.as_ref().is_some_and(|g| g != group.name) {
            continue;
        }
        if let Some(reason) = &group.missing {
            println!("{:<12} skipped ({reason})", group.name);
            continue;
        }
        let crates = group.crates(&apis);
        let mut tally = Tally {
            files: group.files.len(),
            crates: crates.len(),
            ..Tally::default()
        };
        let mut shown = Vec::new();
        let mut listed = Vec::new();
        let (mut in_files, mut in_pass, mut in_owned, mut in_fallbacks) = (0, 0, 0, 0);
        let (mut demos, mut demos_pass, mut demos_owned) = (0, 0, 0);
        for krate in &crates {
            let old = check_old(&compiler, krate);
            let mut new = check_new(&apis, &extra, krate);
            if scoped {
                for file in &krate.files {
                    let rel = paths.show(file);
                    if in_scope(group.name, file) {
                        in_files += 1;
                        in_pass += usize::from(new.passes(file));
                        in_owned += usize::from(new.typed_owned(file));
                        in_fallbacks += new.role_lowered.get(file).map_or(0, Vec::len);
                    } else {
                        out_of_scope.push(format!("{}: {}", group.name, rel));
                    }
                }
                if group.demos {
                    demos += 1;
                    demos_pass += usize::from(new.crate_passes());
                    demos_owned += usize::from(new.generated && new.role_lowered.is_empty());
                }
            }
            tally.old_files += krate.files.iter().filter(|f| old.passes(f)).count();
            tally.new_files += krate.files.iter().filter(|f| new.passes(f)).count();
            tally.old_crates += usize::from(old.crate_passes());
            tally.new_crates += usize::from(new.crate_passes());
            if scoped {
                new.by_file.retain(|file, _| in_scope(group.name, file));
                new.role_lowered
                    .retain(|file, _| in_scope(group.name, file));
                new.host.clear();
            }
            let chosen = if new_pipeline { &new } else { &old };
            if new_pipeline {
                let all = chosen.by_file.values().flatten();
                for error in all.chain(&chosen.other).chain(&chosen.host) {
                    *kinds.entry(kind(error)).or_default() += 1;
                }
            } else if let Some(error) = chosen.first() {
                *kinds.entry(kind(error)).or_default() += 1;
            }
            if failures {
                shown.push((krate, chosen.first().cloned()));
            }
            if list {
                for (file, errors) in &new.by_file {
                    let name = paths.show(file);
                    for error in errors {
                        listed.push(format!("{}: {error}", name));
                    }
                }
                for (file, composes) in &new.role_lowered {
                    let name = paths.show(file);
                    for compose in composes {
                        listed.push(format!("{}: role-lowered compose `{compose}`", name));
                    }
                }
                let name = paths.show(&krate.root);
                for error in new.other.iter().chain(&new.host) {
                    listed.push(format!("{} (crate): {error}", name));
                }
            }
        }
        println!(
            "{:<12} {:>6} {:>8} {:>8} {:>7} {:>8} {:>8}",
            group.name,
            tally.files,
            tally.old_files,
            tally.new_files,
            tally.crates,
            tally.old_crates,
            tally.new_crates
        );
        for (krate, error) in shown {
            if let Some(error) = error {
                let name = paths.show(&krate.root);
                println!("  FAIL {} ({} files): {error}", name, krate.files.len());
            }
        }
        for line in listed {
            println!("  {line}");
        }
        if scoped {
            scope_lines.push(format!(
                "{:<12} in scope {in_files:>4}  compiles {in_pass:>4}  typed-owned {in_owned:>4}  \
                 role-lowered composes {in_fallbacks:>4}",
                group.name
            ));
            if group.demos {
                scope_lines.push(format!(
                    "{:<12} demos    {demos:>4}  compile  {demos_pass:>4}  typed-owned {demos_owned:>4}",
                    group.name
                ));
            }
        }
        total.files += tally.files;
        total.crates += tally.crates;
        total.old_files += tally.old_files;
        total.new_files += tally.new_files;
        total.old_crates += tally.old_crates;
        total.new_crates += tally.new_crates;
    }
    println!(
        "{:<12} {:>6} {:>8} {:>8} {:>7} {:>8} {:>8}",
        "total",
        total.files,
        total.old_files,
        total.new_files,
        total.crates,
        total.old_crates,
        total.new_crates
    );
    if scoped {
        println!();
        for line in &scope_lines {
            println!("{line}");
        }
        println!("\nout of scope ({}):", out_of_scope.len());
        for file in &out_of_scope {
            println!("  {file}");
        }
        println!("\nhost-side items, out of scope ({}):", host_items.len());
        for (file, item) in &host_items {
            println!("  {}: {item}", paths.show(file));
        }
    }
    if errors {
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        if new_pipeline {
            println!("\ntyped pipeline, all errors by kind:");
        } else {
            println!("\nold pipeline, first error per crate by kind:");
        }
        for (kind, count) in kinds {
            println!("{count:>5}  {kind}");
        }
    }
    Ok(())
}

impl Group {
    /// The demos of the gallery: the `.rs` files directly inside `dir` but
    /// its `mod.rs` (the gallery's registry and audit helpers, host code);
    /// their submodules load through `mod`.
    fn demos(name: &'static str, dir: &Path) -> Self {
        let mut files = Vec::new();
        let missing = match std::fs::read_dir(dir) {
            Ok(entries) => {
                files.extend(
                    entries
                        .flatten()
                        .map(|entry| entry.path())
                        .filter(|path| is_module_file(path) && !path.ends_with("mod.rs")),
                );
                None
            }
            Err(error) => Some(format!("{}: {error}", dir.display())),
        };
        files.sort();
        Self {
            name,
            files,
            roots: Vec::new(),
            missing,
            demos: true,
        }
    }

    /// Every module file under `dir`, or only those below a directory named
    /// `within` when it is not empty, and every crate root under `dir`.
    fn recursive(name: &'static str, dir: Option<PathBuf>, within: &str) -> Self {
        let missing = |why: String| Self {
            name,
            files: Vec::new(),
            roots: Vec::new(),
            missing: Some(why),
            demos: false,
        };
        let Some(dir) = dir else {
            return missing("no directory given".into());
        };
        if !dir.is_dir() {
            return missing(format!("{} not found", dir.display()));
        }
        let mut files = Vec::new();
        let mut roots = Vec::new();
        collect(&dir, within, within.is_empty(), &mut files, &mut roots);
        files.sort();
        // `lib.rs` before `main.rs` in each directory, so a binary that only
        // uses its library does not claim the library's modules.
        roots.sort_by_key(|p| (p.parent().map(Path::to_path_buf), !p.ends_with("lib.rs")));
        Self {
            name,
            files,
            roots,
            missing: None,
            demos: false,
        }
    }

    /// Split the unit files into crates: each root takes the files it loads
    /// that no earlier root took; files left over are roots of their own,
    /// unless another leftover file loads them.
    fn crates(&self, apis: &[&'static ApiDescription]) -> Vec<Crate> {
        if self.demos {
            return self.demo_crates(apis);
        }
        let units: BTreeSet<PathBuf> = self.files.iter().map(|f| canonical(f)).collect();
        let mut taken = BTreeSet::new();
        let mut crates = Vec::new();
        let claim = |root: &Path, loaded: &BTreeSet<PathBuf>, taken: &mut BTreeSet<PathBuf>| {
            let files: Vec<PathBuf> = loaded
                .iter()
                .filter(|f| units.contains(*f) && !taken.contains(*f))
                .cloned()
                .collect();
            taken.extend(files.iter().cloned());
            Crate {
                root: root.to_path_buf(),
                files,
                text: None,
            }
        };
        let loads = |root: &Path| loaded_files(apis, root, root_text(root).as_deref());
        for root in &self.roots {
            let krate = claim(root, &loads(root), &mut taken);
            if !krate.files.is_empty() {
                crates.push(krate);
            }
        }
        let rest: Vec<PathBuf> = units.difference(&taken).cloned().collect();
        let loads: Vec<BTreeSet<PathBuf>> = rest.iter().map(|f| loads(f)).collect();
        for (file, loaded) in rest.iter().zip(&loads) {
            let loaded_elsewhere = rest
                .iter()
                .zip(&loads)
                .any(|(other, set)| other != file && set.contains(file));
            if !loaded_elsewhere && !taken.contains(file) {
                crates.push(claim(file, loaded, &mut taken));
            }
        }
        crates
    }

    /// One crate per demo, rooted at the gallery's `mod.rs` reduced to the
    /// demo's `mod` declaration, those of the other demos it names
    /// (`super::clock`) and the registry's constants it names; each claims the
    /// files of its own tree.
    fn demo_crates(&self, apis: &[&'static ApiDescription]) -> Vec<Crate> {
        let Some(dir) = self.files.first().and_then(|f| f.parent()) else {
            return Vec::new();
        };
        let registry = dir.join("mod.rs");
        let consts = registry_consts(&registry);
        let stem = |file: &Path| {
            let stem = file.file_stem().unwrap_or_default();
            stem.to_string_lossy().into_owned()
        };
        let stems: Vec<String> = self.files.iter().map(|f| stem(f)).collect();
        let mut crates = Vec::new();
        for file in &self.files {
            let name = stem(file);
            let tree = canonical(&dir.join(&name));
            let mut own = vec![file.clone()];
            collect_rs(&dir.join(&name), &mut own);
            let sources: Vec<String> = own
                .iter()
                .filter_map(|f| std::fs::read_to_string(f).ok())
                .collect();
            let mut text = String::new();
            for (konst, source) in &consts {
                if sources
                    .iter()
                    .any(|s| s.contains(&format!("super::{konst}")))
                {
                    text.push_str(source);
                    text.push('\n');
                }
            }
            text.push_str(&format!("pub mod {name};\n"));
            for other in stems.iter().filter(|s| **s != name) {
                let named = sources.iter().any(|source| {
                    source.contains(&format!("super::{other}"))
                        || source.contains(&format!("demos::{other}"))
                });
                if named {
                    text.push_str(&format!("pub mod {other};\n"));
                }
            }
            let loaded = loaded_files(apis, &registry, Some(&text));
            let mine = canonical(file);
            let files = loaded
                .into_iter()
                .filter(|f| *f == mine || f.starts_with(&tree))
                .collect();
            crates.push(Crate {
                root: registry.clone(),
                files,
                text: Some(text),
            });
        }
        crates
    }
}

/// The `const` items of `path`: name and source.
fn registry_consts(path: &Path) -> Vec<(String, String)> {
    use syn::spanned::Spanned;
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(file) = syn::parse_file(&text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in &file.items {
        if let syn::Item::Const(item) = item
            && let Some(source) = item.span().source_text()
        {
            out.push((item.ident.to_string(), source));
        }
    }
    out
}

/// Every `.rs` file under `dir`.
fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn collect(
    dir: &Path,
    within: &str,
    inside: bool,
    files: &mut Vec<PathBuf>,
    roots: &mut Vec<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        if kind.is_dir() {
            if name == "target" || name == "node_modules" || name.to_string_lossy().starts_with('.')
            {
                continue;
            }
            collect(&path, within, inside || name == within, files, roots);
        } else if kind.is_file() {
            if name == "lib.rs" || name == "main.rs" {
                roots.push(path);
            } else if inside && is_module_file(&path) {
                files.push(path);
            }
        }
    }
}

fn is_module_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    name.ends_with(".rs") && !name.ends_with(".bind.rs") && !HOST_FILES.contains(&name)
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The files the typed front end loads for the crate rooted at `root`.
fn loaded_files(
    apis: &[&'static ApiDescription],
    root: &Path,
    text: Option<&str>,
) -> BTreeSet<PathBuf> {
    let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        new_pipeline::check(&input(root, text), apis)
    }));
    let mut files = BTreeSet::from([canonical(root)]);
    if let Ok(Ok(out)) = checked {
        for id in 0.. {
            match out.sources.path(FileId(id)) {
                "<unknown>" => break,
                path => {
                    files.insert(canonical(Path::new(path)));
                }
            }
        }
    }
    files
}

/// For a `lib.rs` / `main.rs` root, its `mod sub;` declarations whose files
/// are not host files, one per line; `None` for a module file root.
fn root_text(root: &Path) -> Option<String> {
    let name = root.file_name()?.to_str()?;
    if name != "lib.rs" && name != "main.rs" {
        return None;
    }
    let text = std::fs::read_to_string(root).ok()?;
    let dir = root.parent().unwrap_or_else(|| Path::new("."));
    let mut out = String::new();
    for item in syn::parse_file(&text).ok()?.items {
        let syn::Item::Mod(module) = item else {
            continue;
        };
        if module.content.is_some() {
            continue;
        }
        let sub = module.ident.to_string();
        let file = [dir.join(format!("{sub}.rs")), dir.join(&sub).join("mod.rs")]
            .into_iter()
            .find(|p| p.exists());
        if file.is_some_and(|f| f.parent() == Some(dir) && !is_module_file(&f)) {
            continue;
        }
        out.push_str(&format!("pub mod {sub};\n"));
    }
    Some(out)
}

fn input<'a>(root: &'a Path, text: Option<&'a str>) -> Input<'a> {
    match text {
        Some(text) => Input::Text { path: root, text },
        None => Input::File(root),
    }
}

fn check_old(compiler: &mircc::Compiler, krate: &Crate) -> Outcome {
    let result =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match krate.module_text() {
            Some(text) => compiler.check_root_text(&krate.root, &text).map(drop),
            None => compiler.check_file(&krate.root).map(drop),
        }));
    let error = match result {
        Ok(Ok(())) => return Outcome::default(),
        Ok(Err(error)) => one_line(&error.to_string()),
        Err(_) => "mircc panicked".into(),
    };
    Outcome {
        other: vec![error],
        ..Outcome::default()
    }
}

/// Descriptions beyond `mirui`'s own: the audio and persistence namespaces,
/// the sprite-stack extension (written by its `native_api` example) and the
/// given description files.
fn extension_apis(root: &Path, files: &[PathBuf]) -> Result<Vec<&'static ApiDescription>> {
    use mirui::api::NativeApi;
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let sprite_stack = target.join("dyn-corpus").join("mirui_sprite_stack.mrapi");
    std::fs::create_dir_all(sprite_stack.parent().ok_or("no target directory")?)?;
    let out = sprite_stack.to_str().ok_or("target path is not UTF-8")?;
    crate::cargo_capture(&[
        "run",
        "-q",
        "-p",
        "mirui-sprite-stack",
        "--example",
        "native_api",
        "--",
        out,
    ])?;
    let mut apis = vec![
        mirui::api::MiruiAudio::description(),
        mirui::api::MiruiPersistence::description(),
    ];
    for path in std::iter::once(&sprite_stack).chain(files) {
        let bytes =
            std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        let api = mirui::api::wire::decode(&bytes)
            .map_err(|e| format!("invalid API description {}: {e:?}", path.display()))?;
        apis.push(api);
    }
    Ok(apis)
}

fn with_apis(compiler: mircc::Compiler, apis: &[&'static ApiDescription]) -> mircc::Compiler {
    apis.iter().fold(compiler, |c, &api| c.with_api(api))
}

fn check_new(
    apis: &[&'static ApiDescription],
    extra: &[&'static ApiDescription],
    krate: &Crate,
) -> Outcome {
    let units: BTreeSet<&PathBuf> = krate.files.iter().collect();
    let mut outcome = Outcome::default();
    // Front end over the whole crate, host root included, so module files
    // see the items the root defines; each diagnostic counts against its file.
    let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        new_pipeline::check(&input(&krate.root, krate.text.as_deref()), apis)
    }));
    match checked {
        Ok(Ok(out)) => {
            for diag in out.diagnostics.iter() {
                if diag.severity != Severity::Error {
                    continue;
                }
                let file = canonical(Path::new(out.sources.path(diag.span.file)));
                let text = format!(
                    "error[{}]: {} (line {}:{})",
                    diag.code.as_str(),
                    one_line(&diag.message),
                    diag.span.line,
                    diag.span.col
                );
                if units.contains(&file) {
                    outcome.by_file.entry(file).or_default().push(text);
                } else {
                    outcome.host.push(text);
                }
            }
        }
        Ok(Err(error)) => outcome.other.push(one_line(&error.to_string())),
        Err(_) => outcome.other.push("mircc panicked".into()),
    }
    if !outcome.by_file.is_empty() || !outcome.other.is_empty() {
        return outcome;
    }
    // The module files are clean: compile the crate without its host code.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let text = krate.module_text();
        let input = input(&krate.root, text.as_deref());
        let out = new_pipeline::check(&input, apis)?;
        if out.diagnostics.has_errors() {
            return Ok::<_, mircc::CompileError>(Some(out));
        }
        let compiler = with_apis(mircc::Compiler::new().with_new_pipeline(), extra);
        let summary = match &text {
            Some(text) => compiler.check_root_text(&krate.root, text),
            None => compiler.check_file(&krate.root),
        }?;
        // Each compose the role lowering compiled, at the file of its body.
        let program = out.program.as_ref();
        for compose in summary.composes.iter().filter(|c| c.role_lowered) {
            let file = program
                .and_then(|p| p.fns.iter().find(|f| f.compose && f.name == compose.name))
                .map(|f| canonical(Path::new(out.sources.path(f.body.value.span.file))));
            if let Some(file) = file.filter(|f| units.contains(&f)) {
                outcome
                    .role_lowered
                    .entry(file)
                    .or_default()
                    .push(compose.name.clone());
            }
        }
        Ok(None)
    }));
    match result {
        Ok(Ok(None)) => outcome.generated = true,
        Ok(Ok(Some(out))) => {
            // Errors only without the host root: modules use its items.
            for diag in out.diagnostics.iter() {
                if diag.severity == Severity::Error {
                    let text = format!(
                        "needs host items: error[{}]: {}",
                        diag.code.as_str(),
                        one_line(&diag.message)
                    );
                    outcome.other.push(text);
                }
            }
        }
        Ok(Err(error)) => outcome.other.push(one_line(&error.to_string())),
        Err(_) => outcome.other.push("mircc panicked".into()),
    }
    outcome
}

fn one_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An error message with positions, names and literals removed, for grouping.
/// Whether unit `file` of group `group` is in the acceptance scope (see
/// the module docs).
fn in_scope(group: &str, file: &Path) -> bool {
    match group {
        "gallery" | "templates" => true,
        // An archive's resource forks (`__MACOSX/._name.rs`) are no code.
        _ if file.components().any(|c| c.as_os_str() == "__MACOSX")
            || file
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("._")) =>
        {
            false
        }
        "potato-bro" => {
            let parts: Vec<String> = file
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let Some(src) = parts.iter().rposition(|p| p == "src") else {
                return false;
            };
            let first = parts.get(src + 1).map(String::as_str).unwrap_or("");
            let first = first.strip_suffix(".rs").unwrap_or(first);
            [
                "data", "sim", "model", "ui", "i18n", "theme", "input", "systems",
            ]
            .contains(&first)
        }
        _ => false,
    }
}

/// Shows corpus paths relative to the repository, and copies as the
/// files they were made from.
struct Paths {
    root: PathBuf,
    /// `(copy, original)` directories.
    copies: Vec<(PathBuf, PathBuf)>,
}

impl Paths {
    fn show(&self, path: &Path) -> String {
        let original = self
            .copies
            .iter()
            .find_map(|(copy, original)| Some(original.join(path.strip_prefix(copy).ok()?)))
            .unwrap_or_else(|| path.to_path_buf());
        let shown = original.strip_prefix(&self.root).unwrap_or(&original);
        shown.display().to_string()
    }
}

fn scoped_copy_dir(root: &Path) -> Result<PathBuf> {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let dir = target.join("dyn-corpus").join("scoped");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Copy the tree `from` to `to`, Rust files without their host-side items
/// (see [`without_host_items`]), each recorded in `removed` as
/// `(file, item)`; other files are linked.
fn copy_without_host_items(from: &Path, to: &Path, removed: &mut Vec<(PathBuf, String)>) -> Result {
    let mut files = Vec::new();
    copy_tree(from, to, &mut files)?;
    // Imports of a removed function anywhere in the tree go with it.
    let mut names = BTreeSet::new();
    for (source, _) in &files {
        let text = std::fs::read_to_string(source).unwrap_or_default();
        let (_, items) = without_host_items(&text, &BTreeSet::new());
        names.extend(
            items
                .iter()
                .filter_map(|i| i.strip_prefix("fn "))
                .map(String::from),
        );
    }
    for (source, dest) in files {
        let text = std::fs::read_to_string(&source).unwrap_or_default();
        let (text, items) = without_host_items(&text, &names);
        removed.extend(items.into_iter().map(|item| (source.clone(), item)));
        std::fs::write(&dest, text)?;
    }
    Ok(())
}

/// Create the directories of `from` under `to` and link its files but the
/// Rust ones, which are returned as `(source, dest)`.
fn copy_tree(from: &Path, to: &Path, rust: &mut Vec<(PathBuf, PathBuf)>) -> Result {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        let name = entry.file_name();
        let (source, dest) = (entry.path(), to.join(&name));
        if entry.file_type()?.is_dir() {
            if name == "target" || name == ".git" || name == "node_modules" {
                continue;
            }
            copy_tree(&source, &dest, rust)?;
        } else if source.extension().is_some_and(|e| e == "rs") {
            rust.push((source, dest));
        } else {
            std::os::unix::fs::symlink(&source, &dest)?;
        }
    }
    Ok(())
}

/// `text` with its host-side items blanked out (lines kept, so positions
/// stay), and their names. Host-side are the functions and methods whose
/// signature names `App` (`setup_app(app: &mut App)`, which also holds the
/// `with_widget` registrations) and the constants and statics whose type
/// names `DemoSize`: the gallery host builds and sizes the demo with them.
/// A `use` whose every name is one of `removed` (functions removed in
/// other files) is blanked too, unlisted.
fn without_host_items(text: &str, removed: &BTreeSet<String>) -> (String, Vec<String>) {
    use proc_macro2::LineColumn;
    use syn::spanned::Spanned;
    use syn::visit::Visit;

    /// Whether a path in `node` has a segment `name`.
    struct Names<'a>(&'a str, bool);
    impl<'ast> Visit<'ast> for Names<'_> {
        fn visit_path_segment(&mut self, segment: &'ast syn::PathSegment) {
            self.1 |= segment.ident == self.0;
            syn::visit::visit_path_segment(self, segment);
        }
    }
    fn sig_names(sig: &syn::Signature, name: &str) -> bool {
        let mut names = Names(name, false);
        names.visit_signature(sig);
        names.1
    }
    fn type_names(ty: &syn::Type, name: &str) -> bool {
        let mut names = Names(name, false);
        names.visit_type(ty);
        names.1
    }

    fn leaves(tree: &syn::UseTree, out: &mut Vec<String>) {
        match tree {
            syn::UseTree::Path(path) => leaves(&path.tree, out),
            syn::UseTree::Name(name) => out.push(name.ident.to_string()),
            syn::UseTree::Rename(rename) => out.push(rename.ident.to_string()),
            syn::UseTree::Glob(_) => out.push("*".into()),
            syn::UseTree::Group(group) => group.items.iter().for_each(|t| leaves(t, out)),
        }
    }

    struct Find<'a> {
        found: Vec<(LineColumn, LineColumn, Option<String>)>,
        removed: &'a BTreeSet<String>,
    }
    impl Find<'_> {
        fn push(&mut self, attrs: &[syn::Attribute], node: &impl Spanned, name: Option<String>) {
            let start = attrs
                .first()
                .map_or(node.span().start(), |a| a.span().start());
            self.found.push((start, node.span().end(), name));
        }
    }
    impl<'ast> Visit<'ast> for Find<'_> {
        fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
            let mut names = Vec::new();
            leaves(&item.tree, &mut names);
            if !names.is_empty() && names.iter().all(|n| self.removed.contains(n)) {
                self.push(&item.attrs, item, None);
            }
        }
        fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
            if sig_names(&item.sig, "App") {
                self.push(&item.attrs, item, Some(format!("fn {}", item.sig.ident)));
            } else {
                syn::visit::visit_item_fn(self, item);
            }
        }
        fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
            if sig_names(&item.sig, "App") {
                self.push(&item.attrs, item, Some(format!("fn {}", item.sig.ident)));
            } else {
                syn::visit::visit_impl_item_fn(self, item);
            }
        }
        fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
            if type_names(&item.ty, "DemoSize") {
                self.push(&item.attrs, item, Some(format!("const {}", item.ident)));
            }
        }
        fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
            if type_names(&item.ty, "DemoSize") {
                self.push(&item.attrs, item, Some(format!("static {}", item.ident)));
            }
        }
    }

    let Ok(file) = syn::parse_file(text) else {
        return (text.to_string(), Vec::new());
    };
    let mut find = Find {
        found: Vec::new(),
        removed,
    };
    find.visit_file(&file);
    let mut out = String::with_capacity(text.len());
    for (line, content) in text.split_inclusive('\n').enumerate() {
        let line = line + 1;
        for (col, ch) in content.chars().enumerate() {
            let at = LineColumn { line, column: col };
            let blank = find.found.iter().any(|(start, end, _)| {
                (start.line, start.column) <= (at.line, at.column)
                    && (at.line, at.column) < (end.line, end.column)
            });
            out.push(if blank && ch != '\n' { ' ' } else { ch });
        }
    }
    (
        out,
        find.found
            .into_iter()
            .filter_map(|(_, _, name)| name)
            .collect(),
    )
}

fn kind(error: &str) -> String {
    let without_position = error.split(" (line ").next().unwrap_or(error);
    let mut out = String::new();
    let mut quoted = false;
    for ch in without_position.chars() {
        if ch == '`' {
            quoted = !quoted;
            if quoted {
                out.push_str("`_");
            } else {
                out.push('`');
            }
        } else if !quoted {
            out.push(ch);
        }
    }
    out.chars().take(110).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_drop_quoted_names() {
        assert_eq!(
            kind("error[M0101]: unresolved import `x::y`"),
            "error[M0101]: unresolved import `_`"
        );
        assert_eq!(kind("bad thing (line 3)"), "bad thing");
    }

    #[test]
    fn scope_marks_the_module_part_of_the_game() {
        let at = |p: &str| Path::new(p).to_path_buf();
        assert!(in_scope("potato-bro", &at("/g/src/sim/bot.rs")));
        assert!(in_scope("potato-bro", &at("/g/src/model.rs")));
        assert!(in_scope("potato-bro", &at("/g/src/ui/arena.rs")));
        assert!(!in_scope("potato-bro", &at("/g/src/view/mod.rs")));
        assert!(!in_scope("potato-bro", &at("/g/src/audio.rs")));
        assert!(!in_scope(
            "potato-bro",
            &at("/g/__MACOSX/src/data/._wave.rs")
        ));
        assert!(in_scope("gallery", &at("/m/src/gallery/demos/clock.rs")));
        assert!(!in_scope(
            "docs",
            &at("/m/docs/examples/first-app/src/model.rs")
        ));
    }

    #[test]
    fn host_items_are_blanked_in_place() {
        let text = "use crate::prelude::*;\n\
                    pub const DEMO_SIZE: crate::gallery::DemoSize = DemoSize::FULL;\n\
                    #[cfg(feature = \"std\")]\n\
                    pub fn setup_app<B>(app: &mut App<B>, parent: Entity) {\n\
                    \x20   app.with_widget(x());\n\
                    }\n\
                    #[compose]\n\
                    pub fn view() {}\n\
                    impl S {\n\
                    \x20   fn install(app: &mut crate::app::App) {}\n\
                    \x20   fn keep(&self) {}\n\
                    }\n\
                    pub use runtime::{install, setup_app};\n\
                    pub use runtime::{install, kept};\n";
        let names = BTreeSet::from(["setup_app".to_string(), "install".to_string()]);
        let (out, removed) = without_host_items(text, &names);
        assert_eq!(removed, ["const DEMO_SIZE", "fn setup_app", "fn install"]);
        assert_eq!(out.lines().count(), text.lines().count());
        assert!(
            !out.contains("DEMO_SIZE") && !out.contains("setup_app"),
            "{out}"
        );
        assert!(!out.contains("fn install") && !out.contains("cfg"), "{out}");
        assert!(
            out.contains("pub fn view()") && out.contains("fn keep(&self)"),
            "{out}"
        );
        assert!(
            out.lines().nth(7).unwrap().starts_with("pub fn view"),
            "{out}"
        );
        assert!(out.lines().nth(12).unwrap().trim().is_empty(), "{out}");
        assert!(out.contains("{install, kept}"), "{out}");
    }

    /// Each demo is a crate with the demos it names and the registry's
    /// constants, and claims only its own tree.
    #[test]
    fn demos_are_crates_of_their_own() {
        let dir = std::env::temp_dir().join(format!("dyn-corpus-demos-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a")).expect("dirs");
        let write = |path: &str, text: &str| std::fs::write(dir.join(path), text).expect("write");
        write(
            "mod.rs",
            "pub mod a;\npub mod b;\npub const K: i32 = 2;\npub fn audit() -> Missing {}\n",
        );
        write(
            "a.rs",
            "mod part;\npub fn f() -> i32 {\n    part::g() + super::b::h()\n}\n",
        );
        write("a/part.rs", "pub fn g() -> i32 {\n    super::super::K\n}\n");
        write("b.rs", "pub fn h() -> i32 {\n    1\n}\n");
        let group = Group::demos("gallery", &dir);
        let apis = new_pipeline::catalog_apis(&[]);
        let crates = group.crates(&apis);
        let shape: Vec<(Vec<String>, String)> = crates
            .iter()
            .map(|c| {
                let names = c.files.iter().map(|f| f.file_name().unwrap_or_default());
                let names = names.map(|n| n.to_string_lossy().into_owned()).collect();
                (names, c.text.clone().unwrap_or_default())
            })
            .collect();
        let passes: Vec<bool> = crates
            .iter()
            .map(|c| check_new(&apis, &[], c).crate_passes())
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            shape,
            [
                (
                    vec!["part.rs".to_string(), "a.rs".to_string()],
                    "pub const K: i32 = 2;\npub mod a;\npub mod b;\n".to_string()
                ),
                (vec!["b.rs".to_string()], "pub mod b;\n".to_string()),
            ]
        );
        assert_eq!(passes, [true, true]);
    }

    /// A crate root claims the files it loads through `mod`; a file it does
    /// not load is a root of its own; `use super::..` resolves.
    #[test]
    fn files_split_into_crates_by_module_graph() {
        let dir = std::env::temp_dir().join(format!("dyn-corpus-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src/sim")).expect("dirs");
        let write = |path: &str, text: &str| std::fs::write(dir.join(path), text).expect("write");
        write(
            "src/lib.rs",
            "pub mod sim;\n#[cfg(test)]\nmod web;\nfn host<T>(t: T) -> T {\n    t\n}\n",
        );
        write("src/web.rs", "fn host<T>(t: T) -> T {\n    t\n}\n");
        write("src/sim/mod.rs", "pub mod body;\npub const N: i32 = 2;\n");
        write(
            "src/sim/body.rs",
            "use super::N;\npub fn n() -> i32 {\n    N\n}\n",
        );
        write("src/panel.rs", "pub fn f() -> i32 {\n    1\n}\n");
        let group = Group::recursive("t", Some(dir.clone()), "");
        let apis = new_pipeline::catalog_apis(&[]);
        let crates = group.crates(&apis);
        let shape: Vec<(String, usize)> = crates
            .iter()
            .map(|c| {
                let name = c.root.file_name().unwrap_or_default();
                (name.to_string_lossy().into_owned(), c.files.len())
            })
            .collect();
        let new = check_new(&apis, &[], &crates[0]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            shape,
            [("lib.rs".to_string(), 2), ("panel.rs".to_string(), 1)]
        );
        assert!(new.crate_passes(), "{:?} {:?}", new.by_file, new.other);
    }
}

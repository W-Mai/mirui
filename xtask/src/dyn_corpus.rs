//! `cargo xtask dyn-corpus`: run `mircc check` over the dynamic-module corpus.
//!
//! With `--new-pipeline` each file goes through the typed pipeline instead
//! (front end, code generation, encoding and verification), and `--errors`
//! counts every error it reports rather than only the first.
//!
//! Every corpus file is compiled on its own (`mod name;` files next to it are
//! loaded as its submodules) and the counts are printed per group. Host entry
//! points (`lib.rs`, `main.rs`, `web.rs`, `build.rs`, generated `*.bind.rs`)
//! are not modules and are skipped. Corpus files are only parsed and compiled
//! by `mircc`; nothing in them is built or run.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::Result;

const USAGE: &str = "usage: cargo xtask dyn-corpus [--templates <dir>] [--examples <dir>] \
                     [--potato <dir>] [--new-pipeline] [--failures] [--errors]";

const HOST_FILES: &[&str] = &["lib.rs", "main.rs", "web.rs", "build.rs"];

struct Group {
    name: &'static str,
    files: Vec<PathBuf>,
    /// Why the group has no files, when it was not found.
    missing: Option<String>,
}

struct Outcome {
    file: PathBuf,
    /// The first error, on one line.
    error: Option<String>,
    /// Every error, when the checker reports more than the first.
    all: Vec<String>,
}

enum Checker<'a> {
    Old(&'a mircc::Compiler),
    New(&'a [&'static mirui::api::ApiDescription]),
}

pub fn run(args: &[String]) -> Result {
    let mut templates = None;
    let mut examples = None;
    let mut potato = None;
    let mut failures = false;
    let mut errors = false;
    let mut new_pipeline = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--templates" => templates = args.next().map(PathBuf::from),
            "--examples" => examples = args.next().map(PathBuf::from),
            "--potato" => potato = args.next().map(PathBuf::from),
            "--failures" => failures = true,
            "--errors" => errors = true,
            "--new-pipeline" => new_pipeline = true,
            _ => return Err(USAGE.into()),
        }
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("xtask has no parent directory")?
        .to_path_buf();
    let groups = [
        Group::top_level("gallery", &root.join("src/gallery/demos")),
        Group::recursive("docs", Some(root.join("docs/examples")), "src"),
        Group::recursive("templates", templates.map(|dir| dir.join("templates")), ""),
        Group::recursive(
            "examples",
            examples.map(|dir| dir.join("examples")),
            "modules",
        ),
        Group::recursive("potato-bro", potato, ""),
    ];

    let compiler = mircc::Compiler::new();
    let apis = mircc::new_pipeline::catalog_apis(&[]);
    let checker = if new_pipeline {
        Checker::New(&apis)
    } else {
        Checker::Old(&compiler)
    };
    let mut total = (0, 0);
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    println!("{:<12} {:>6} {:>6} {:>6}", "group", "pass", "fail", "total");
    for group in &groups {
        if let Some(reason) = &group.missing {
            println!("{:<12} skipped ({reason})", group.name);
            continue;
        }
        let outcomes: Vec<Outcome> = group
            .files
            .iter()
            .map(|file| {
                let errors = checker.check(file);
                Outcome {
                    file: file.clone(),
                    error: errors.first().cloned(),
                    all: errors,
                }
            })
            .collect();
        let pass = outcomes.iter().filter(|o| o.error.is_none()).count();
        let fail = outcomes.len() - pass;
        total.0 += pass;
        total.1 += fail;
        println!(
            "{:<12} {:>6} {:>6} {:>6}",
            group.name,
            pass,
            fail,
            outcomes.len()
        );
        for outcome in &outcomes {
            let Some(error) = &outcome.error else {
                continue;
            };
            for error in &outcome.all {
                *kinds.entry(kind(error)).or_default() += 1;
            }
            if failures {
                let shown = outcome
                    .file
                    .strip_prefix(&root)
                    .unwrap_or(&outcome.file)
                    .display();
                println!("  FAIL {shown}: {error}");
            }
        }
    }
    println!(
        "{:<12} {:>6} {:>6} {:>6}",
        "total",
        total.0,
        total.1,
        total.0 + total.1
    );
    if errors {
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        if new_pipeline {
            println!("\nall errors by kind:");
        } else {
            println!("\nfirst errors by kind:");
        }
        for (kind, count) in kinds {
            println!("{count:>5}  {kind}");
        }
    }
    Ok(())
}

impl Group {
    /// The `.rs` files directly inside `dir`; their submodules load through `mod`.
    fn top_level(name: &'static str, dir: &Path) -> Self {
        let mut files = Vec::new();
        let missing = match std::fs::read_dir(dir) {
            Ok(entries) => {
                files.extend(
                    entries
                        .flatten()
                        .map(|entry| entry.path())
                        .filter(|path| is_module_file(path)),
                );
                None
            }
            Err(error) => Some(format!("{}: {error}", dir.display())),
        };
        files.sort();
        Self {
            name,
            files,
            missing,
        }
    }

    /// Every module file under `dir`, or only those below a directory named
    /// `within` when it is not empty.
    fn recursive(name: &'static str, dir: Option<PathBuf>, within: &str) -> Self {
        let Some(dir) = dir else {
            return Self {
                name,
                files: Vec::new(),
                missing: Some("no directory given".into()),
            };
        };
        if !dir.is_dir() {
            return Self {
                name,
                files: Vec::new(),
                missing: Some(format!("{} not found", dir.display())),
            };
        }
        let mut files = Vec::new();
        collect(&dir, within, within.is_empty(), &mut files);
        files.sort();
        Self {
            name,
            files,
            missing: None,
        }
    }
}

fn collect(dir: &Path, within: &str, inside: bool, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            let name = entry.file_name();
            if name == "target" || name == "node_modules" || name.to_string_lossy().starts_with('.')
            {
                continue;
            }
            collect(&path, within, inside || name == within, files);
        } else if kind.is_file() && inside && is_module_file(&path) {
            files.push(path);
        }
    }
}

fn is_module_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    name.ends_with(".rs") && !name.ends_with(".bind.rs") && !HOST_FILES.contains(&name)
}

impl Checker<'_> {
    /// The errors reported for `file`, one line each; empty when it compiles.
    fn check(&self, file: &Path) -> Vec<String> {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match self {
            Self::Old(compiler) => compiler.check_file(file).map(drop),
            Self::New(apis) => {
                let input = mircc::new_pipeline::Input::File(file);
                mircc::new_pipeline::compile(&input, "corpus", apis).map(drop)
            }
        }));
        match (self, result) {
            (_, Ok(Ok(()))) => Vec::new(),
            (Self::Old(_), Ok(Err(error))) => vec![one_line(&error.to_string())],
            (Self::New(_), Ok(Err(error))) => diagnostics(&error.to_string()),
            (_, Err(_)) => vec!["mircc panicked".into()],
        }
    }
}

/// The error lines of a typed-pipeline report, each without its leading
/// `path:line:col: ` and with its `help` / `note` lines dropped. A report
/// without positioned errors (code generation, verification) is one line.
fn diagnostics(report: &str) -> Vec<String> {
    let errors: Vec<String> = report
        .lines()
        .filter_map(|line| line.find(": error[").map(|at| one_line(&line[at + 2..])))
        .collect();
    if errors.is_empty() {
        vec![one_line(report)]
    } else {
        errors
    }
}

fn one_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An error message with positions, names and literals removed, for grouping.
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
    fn typed_pipeline_reports_split_into_errors() {
        let report = "a/b.rs:1:1: error[M0101]: unresolved import `x`\n  \
                      = help: something\na/b.rs:2:5: error[M0100]: cannot find value `y`\n\
                      error: aborting due to 2 previous errors\n";
        assert_eq!(
            diagnostics(report),
            [
                "error[M0101]: unresolved import `x`",
                "error[M0100]: cannot find value `y`"
            ]
        );
        assert_eq!(
            kind(&diagnostics(report)[0]),
            "error[M0101]: unresolved import `_`"
        );
        assert_eq!(diagnostics("verify: bad\nstack"), ["verify: bad stack"]);
    }
}

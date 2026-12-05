//! Known gaps of the typed pipeline, one minimal program per file under
//! `tests/fixtures/new_pipeline_gaps/`. Each file states the gap in its
//! header and what conformance requires:
//!
//! - `// expect: N`: compiles and `probe()` returns the `i32` `N` in the VM
//!   (the native result);
//! - `// expect-errors: N`: rejected with exactly `N` errors;
//! - `// help-contains: text` (one line each) / `// help-not: text`: the
//!   diagnostics do / do not contain `text`.
//!
//! Ignored until the gaps are closed; run with
//! `cargo test -p mircc --test new_pipeline_gaps -- --ignored --nocapture`.
//! A fixed gap moves to `tests/fixtures/new_pipeline_closed_gaps/`, which
//! runs as a regular test.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::app::App;
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

fn fixtures(dir: &str) -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(dir);
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .expect("fixture dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    paths.sort();
    paths
}

fn header<'a>(source: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("// {key}:");
    source
        .lines()
        .find_map(|l| l.strip_prefix(prefix.as_str()))
        .map(str::trim)
}

/// Compile and run `probe`, returning its `i32` result.
fn run_probe(path: &Path) -> Result<i32, String> {
    let apis = new_pipeline::catalog_apis(&[]);
    let program = new_pipeline::program(&Input::File(path), &apis).map_err(|e| e.to_string())?;
    let module = new_pipeline::codegen(&program, &apis).map_err(|e| e.to_string())?;
    let index = module
        .functions
        .iter()
        .position(|f| f.name == "probe" || f.name.ends_with("::probe"))
        .ok_or("no function `probe`")?;
    let mut builder = ModuleBuilder::new().with_module_name("gap");
    module.emit_into(&mut builder, 0)?;
    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode()))
        .map_err(|e| format!("load: {e:?}"))?;
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(&mut app.world, id, FnId(index as u16), &[], &mut out)
        .map_err(|e| format!("trap: {e:?}"))?;
    Ok(out[0].data as i32)
}

/// The rendered diagnostics, or `None` when the program is accepted.
fn diagnostics(path: &Path) -> Option<String> {
    let apis = new_pipeline::catalog_apis(&[]);
    new_pipeline::program(&Input::File(path), &apis)
        .err()
        .map(|e| e.to_string())
}

fn check(path: &Path) -> Result<(), String> {
    let source = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    if let Some(want) = header(&source, "expect") {
        let want: i32 = want.parse().map_err(|_| format!("bad expect `{want}`"))?;
        let got = run_probe(path).map_err(|e| {
            let first = e.lines().next().unwrap_or("");
            first.replace(&format!("{}:", path.display()), "")
        })?;
        if got != want {
            return Err(format!("returned {got}, native {want}"));
        }
    }
    let wants_diagnostics = ["expect-errors", "help-contains", "help-not"]
        .iter()
        .any(|k| header(&source, k).is_some());
    if wants_diagnostics {
        let text = diagnostics(path).ok_or("accepted, expected a rejection")?;
        if let Some(want) = header(&source, "expect-errors") {
            let got = text.lines().filter(|l| l.contains(": error[")).count();
            if want.parse() != Ok(got) {
                return Err(format!("{got} errors, expected {want}"));
            }
        }
        for want in source
            .lines()
            .filter_map(|l| l.strip_prefix("// help-contains:"))
            .map(str::trim)
        {
            if !text.contains(want) {
                return Err(format!("diagnostics lack `{want}`"));
            }
        }
        if let Some(bad) = header(&source, "help-not")
            && text.contains(bad)
        {
            return Err(format!("diagnostics contain `{bad}`"));
        }
    }
    Ok(())
}

/// Check every fixture in `dir`, printing each outcome; the number open.
fn run_dir(dir: &str) -> usize {
    let paths = fixtures(dir);
    assert!(!paths.is_empty(), "no fixtures in {dir}");
    let mut open = 0;
    for path in &paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        match std::panic::catch_unwind(|| check(path)) {
            Ok(Ok(())) => println!("closed {name}"),
            Ok(Err(why)) => {
                open += 1;
                println!("OPEN   {name}: {why}");
            }
            Err(_) => {
                open += 1;
                println!("OPEN   {name}: panicked");
            }
        }
    }
    println!("{open}/{} open in {dir}", paths.len());
    open
}

#[test]
#[ignore = "known gaps of the typed pipeline; run with --ignored"]
fn new_pipeline_gaps() {
    let open = run_dir("new_pipeline_gaps");
    assert_eq!(open, 0, "{open} gaps open");
}

/// Closed gaps, kept as regression tests.
#[test]
fn new_pipeline_closed_gaps() {
    let open = run_dir("new_pipeline_closed_gaps");
    assert_eq!(open, 0, "{open} closed gaps reopened");
}

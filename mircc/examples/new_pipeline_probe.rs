//! Conformance helper for the typed pipeline: for each source file, run the
//! front end, code generation and verification, then call one function in
//! the VM and print its result slots.
//!
//! ```text
//! cargo run -p mircc --example new_pipeline_probe -- [--fn probe] <file.rs>...
//! ```
//!
//! One line per file, tab-separated: `path`, stage (`front`, `codegen`,
//! `load`, `trap`, `ok`), then the detail (first diagnostic line, trap, or
//! the result slots as `tag:data` words).

use std::path::Path;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::app::App;
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

fn one_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .replace('\t', " ")
}

fn run(path: &Path, entry: &str) -> (String, String) {
    let apis = new_pipeline::catalog_apis(&[]);
    let program = match new_pipeline::program(&Input::File(path), &apis) {
        Ok(p) => p,
        Err(e) => return ("front".into(), one_line(&e.to_string())),
    };
    let module = match new_pipeline::codegen(&program, &apis) {
        Ok(m) => m,
        Err(e) => return ("codegen".into(), one_line(&e.to_string())),
    };
    let Some(index) = module
        .functions
        .iter()
        .position(|f| f.name == entry || f.name.ends_with(&format!("::{entry}")))
    else {
        return ("codegen".into(), format!("no function `{entry}`"));
    };
    let ret = usize::from(module.functions[index].ret_slots);
    let mut builder = ModuleBuilder::new().with_module_name("probe");
    if let Err(e) = module.emit_into(&mut builder, 0) {
        return ("codegen".into(), one_line(&e));
    }
    let mut app = App::headless(32, 32);
    app.world.insert_resource(VmRuntime::new());
    let id = match VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())) {
        Ok(id) => id,
        Err(e) => return ("load".into(), format!("{e:?}")),
    };
    let mut out = vec![Val::UNIT; ret];
    match VmRuntime::call_slots(&mut app.world, id, FnId(index as u16), &[], &mut out) {
        Ok(_) => {
            let rt = app.world.resource::<VmRuntime>().expect("runtime");
            let words: Vec<String> = out
                .iter()
                .map(
                    |v| match v.as_string_slot().ok().and_then(|s| rt.read_string_slot(s)) {
                        Some(text) => format!("str:{text:?}"),
                        None => format!("{}:{}", v.tag, v.data as i32),
                    },
                )
                .collect();
            ("ok".into(), words.join(" "))
        }
        Err(e) => ("trap".into(), format!("{e:?}")),
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut entry = String::from("probe");
    if let Some(i) = args.iter().position(|a| a == "--fn") {
        entry = args.get(i + 1).cloned().unwrap_or(entry);
        args.drain(i..(i + 2).min(args.len()));
    }
    for path in &args {
        let result = std::panic::catch_unwind(|| run(Path::new(path), &entry));
        let (stage, detail) = result.unwrap_or_else(|_| ("panic".into(), String::new()));
        println!("{path}\t{stage}\t{detail}");
    }
}

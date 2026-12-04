//! Progress of the typed pipeline over the existing `mircc` fixtures.
//!
//! Every fixture goes through the typed front end and code generation; the
//! test prints how many pass and the first diagnostic of each failure, to
//! track progress toward making it the default path.

use std::path::Path;

use mircc::new_pipeline::{self, Input};

#[test]
fn new_pipeline_over_fixtures() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .expect("fixtures dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    paths.sort();
    let apis = new_pipeline::catalog_apis(&[]);
    let mut passed = 0;
    for path in &paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        match new_pipeline::compile(&Input::File(path), "fixture", &apis) {
            Ok(out) => {
                passed += 1;
                println!("pass {name} ({} fns)", out.functions.len());
            }
            Err(err) => {
                let text = err.to_string();
                let first = text.lines().next().unwrap_or_default().to_string();
                println!("FAIL {name}: {first}");
            }
        }
    }
    println!("new pipeline: {passed}/{} fixtures pass", paths.len());
    assert!(!paths.is_empty(), "no fixtures found");
}

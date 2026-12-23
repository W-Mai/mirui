use std::path::PathBuf;

use super::{Result, bench_assets};

pub fn run(args: &[String]) -> Result {
    let root = PathBuf::from(super::project_root());
    match args.first().map(String::as_str) {
        Some("gen-assets") => bench_assets::generate_assets(&root),
        _ => Err("usage: cargo xtask bench <gen-assets|export-assets|import|verify>".into()),
    }
}

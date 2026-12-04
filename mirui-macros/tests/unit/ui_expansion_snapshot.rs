//! Writes the expansion of every `ui!` invocation in the workspace to the file
//! named by `MIRUI_UI_SNAPSHOT`, for comparing code generation across changes:
//!
//! ```sh
//! MIRUI_UI_SNAPSHOT=$PWD/.task/ui-before.txt cargo test -p mirui-macros --lib ui_expansion_snapshot -- --ignored
//! ```
//!
//! Each invocation is expanded on its own, without the bound captures that
//! `#[compose]` adds.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, TokenStream, TokenTree};

const SKIPPED_DIRECTORIES: &[&str] = &["target", "node_modules"];

fn rust_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).expect("readable directory") {
        let path = entry.expect("directory entry").path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            if !name.starts_with('.') && !SKIPPED_DIRECTORIES.contains(&name.as_ref()) {
                rust_files(&path, files);
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

fn invocations(tokens: TokenStream, found: &mut Vec<TokenStream>) {
    let tokens: Vec<_> = tokens.into_iter().collect();
    for (index, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Ident(ident) if ident == "ui" => {
                if let (Some(TokenTree::Punct(bang)), Some(TokenTree::Group(body))) =
                    (tokens.get(index + 1), tokens.get(index + 2))
                    && bang.as_char() == '!'
                    && body.delimiter() != Delimiter::None
                {
                    found.push(body.stream());
                }
            }
            TokenTree::Group(group) => invocations(group.stream(), found),
            _ => {}
        }
    }
}

#[test]
#[ignore = "writes a snapshot; set MIRUI_UI_SNAPSHOT"]
fn ui_expansion_snapshot() {
    let output = std::env::var("MIRUI_UI_SNAPSHOT").expect("MIRUI_UI_SNAPSHOT");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root");
    let mut files = Vec::new();
    rust_files(root, &mut files);
    files.sort();
    let mut snapshot = String::new();
    let mut total = 0;
    for path in files {
        let source = std::fs::read_to_string(&path).expect("source");
        let Ok(tokens) = source.parse::<TokenStream>() else {
            continue;
        };
        let mut found = Vec::new();
        invocations(tokens, &mut found);
        for (index, body) in found.into_iter().enumerate() {
            let name = path.strip_prefix(root).expect("workspace path").display();
            let expansion = crate::ui::expand(body)
                .to_string()
                .replace(" ; ", " ;\n")
                .replace(" { ", " {\n");
            writeln!(snapshot, "=== {name} #{index}\n{expansion}").expect("write");
            total += 1;
        }
    }
    std::fs::write(&output, snapshot).expect("write snapshot");
    println!("{total} ui! invocations written to {output}");
}

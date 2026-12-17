#![cfg(feature = "cli")]

use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn check_is_read_only_and_format_matches_the_library() {
    let root = std::env::temp_dir().join(format!("mircc-fmt-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let files = ["lib.rs", "controls.rs"];
    let sources = [
        r#"fn panel() {ui!{View(width:@width {width/2}) // half width
}}"#,
        r#"fn page() {ui!{View() on Tap {let page = ui!{Icon(icons::PLAY)};}}}"#,
    ];
    for (file, src) in files.into_iter().zip(sources) {
        fs::write(root.join(file), src).unwrap();
    }
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_mircc"))
            .current_dir(&root)
            .arg("fmt")
            .args(args)
            .output()
            .unwrap()
    };
    let check = ["--check", "lib.rs", "controls.rs"];
    let before = run(&check);
    assert!(!before.status.success());
    assert!(!run(&["lib.rs", "--unknown"]).status.success());
    for (file, src) in files.into_iter().zip(sources) {
        assert!(String::from_utf8_lossy(&before.stderr).contains(file));
        assert_eq!(fs::read_to_string(root.join(file)).unwrap(), src);
    }
    assert!(run(&files).status.success());
    assert!(run(&check).status.success());
    for (file, src) in files.into_iter().zip(sources) {
        let actual = fs::read_to_string(root.join(file)).unwrap();
        assert_ne!(actual, src);
        assert_eq!(actual, mircc::format_ui_macros(src));
        fs::remove_file(root.join(file)).unwrap();
    }
    fs::remove_dir(root).unwrap();
}

#[test]
fn formatting_commented_widgets_preserves_the_compiled_module() {
    let source = r#"use mirui::prelude::*;

#[compose(export)]
pub fn panel() -> Entity {
    ui!{Column(){// Title
    Text("Hello") // first
    // Text("hidden")
    Text("World",font_size:14 /* px */)}}
}
"#;
    let formatted = mircc::format_ui_macros(source);
    assert!(formatted.contains(
        r#"        Column () {
            // Title
            Text ("Hello") // first
            // Text("hidden")
            Text ("World", font_size: 14 /* px */)
        }"#
    ));
    assert_eq!(formatted, mircc::format_ui_macros(&formatted));
    let compile = |src| mircc::Compiler::new().compile_str(src).unwrap().mrvm_bytes;
    assert_eq!(compile(source), compile(&formatted));
}

#[test]
fn fmt_supports_stdin_and_directory_traversal() {
    let raw = r#"fn panel() { ui!{ View(width: Dimension::px(10)) } }"#;
    let mut child = Command::new(env!("CARGO_BIN_EXE_mircc"))
        .args(["fmt", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(raw.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        mircc::format_ui_macros(raw)
    );

    let dir = std::env::temp_dir().join(format!("mircc-fmt-dir-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::write(dir.join("sub/card.rs"), raw).unwrap();
    let check_before = Command::new(env!("CARGO_BIN_EXE_mircc"))
        .args(["fmt", "--check"])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(!check_before.status.success());
    let fmt_ok = Command::new(env!("CARGO_BIN_EXE_mircc"))
        .arg("fmt")
        .arg(&dir)
        .output()
        .unwrap();
    assert!(fmt_ok.status.success());
    let check_after = Command::new(env!("CARGO_BIN_EXE_mircc"))
        .args(["fmt", "--check"])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(check_after.status.success());
    let _ = fs::remove_dir_all(&dir);
}

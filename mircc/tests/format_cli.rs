#![cfg(feature = "pack")]

use std::fs;
use std::process::Command;

#[test]
fn check_is_read_only_and_format_matches_the_library() {
    let root = std::env::temp_dir().join(format!("mircc-fmt-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let files = ["lib.rs", "controls.rs"];
    let sources = [
        r#"fn panel() {ui!{View(width:@width {width/2})}}"#,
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

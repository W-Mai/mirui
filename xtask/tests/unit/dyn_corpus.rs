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
fn framework_paths_name_mirui() {
    assert_eq!(
        framework_paths(
            "use crate::types::Fixed;\nuse crate::gallery::play;\n$crate::x; my_crate::y"
        ),
        "use mirui::types::Fixed;\nuse crate::gallery::play;\n$crate::x; my_crate::y"
    );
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
                \x20   fn audit(world: &World) {}\n\
                }\n\
                pub use runtime::{install, setup_app};\n\
                pub use runtime::{install, kept};\n\
                impl crate::app::plugin::Plugin for Workspace {}\n";
    let names = BTreeSet::from(["setup_app".to_string(), "install".to_string()]);
    let (out, removed) = without_host_items(text, &names);
    assert_eq!(
        removed,
        [
            "const DEMO_SIZE",
            "fn setup_app",
            "fn install",
            "fn audit [World]",
            "impl Plugin for Workspace"
        ]
    );
    assert!(!out.contains("Plugin"), "{out}");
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
    assert!(out.lines().nth(13).unwrap().trim().is_empty(), "{out}");
    assert!(out.contains("{install, kept}"), "{out}");
}

/// The shared modules and the registries are a crate; each demo is a
/// crate with the demos it names and claims only its own tree; the
/// registries keep their functions and constants and `crate::gallery`
/// paths resolve.
#[test]
fn gallery_demos_are_crates_of_their_own() {
    let base = mirui_test_support::temp::TempDir::new("dyn-corpus-gallery");
    let (dir, work) = (base.join("gallery"), base.join("work"));
    std::fs::create_dir_all(dir.join("demos/a")).expect("dirs");
    std::fs::create_dir_all(dir.join("play")).expect("dirs");
    let write = |path: &str, text: &str| std::fs::write(dir.join(path), text).expect("write");
    write(
        "mod.rs",
        "pub mod demos;\npub mod play;\npub struct DemoSize;\npub fn twice(n: i32) -> i32 {\n    n * 2\n}\n",
    );
    write(
        "play/mod.rs",
        "pub mod count;\npub mod digits;\npub mod unused;\n",
    );
    write(
        "play/count.rs",
        "pub fn three() -> i32 {\n    super::digits::THREE\n}\n",
    );
    write("play/digits.rs", "pub const THREE: i32 = 3;\n");
    write(
        "play/unused.rs",
        "pub fn broken() -> i32 {\n    missing()\n}\n",
    );
    write(
        "demos/mod.rs",
        "pub mod a;\npub mod b;\npub const K: i32 = 2;\n",
    );
    write(
        "demos/a.rs",
        "mod part;\npub fn f() -> i32 {\n    part::g() + super::b::h() + crate::gallery::play::count::three()\n}\n",
    );
    write(
        "demos/a/part.rs",
        "pub fn g() -> i32 {\n    crate::gallery::twice(super::super::K)\n}\n",
    );
    write("demos/b.rs", "pub fn h() -> i32 {\n    1\n}\n");
    let group = Group::gallery("gallery", &dir, &work);
    let apis = frontend::catalog_apis(&[]);
    let crates = group.crates(&apis);
    let shape: Vec<Vec<String>> = crates
        .iter()
        .map(|c| {
            let names = c.files.iter().map(|f| f.file_name().unwrap_or_default());
            let mut names: Vec<String> = names.map(|n| n.to_string_lossy().into_owned()).collect();
            names.sort();
            names
        })
        .collect();
    let errors: Vec<usize> = crates
        .iter()
        .map(|c| {
            let new = check_crate(&apis, &[], c);
            let files = new.by_file.into_values().flatten();
            files.chain(new.other).chain(new.host).count()
        })
        .collect();
    assert_eq!(
        shape,
        [
            vec![
                "count.rs",
                "digits.rs",
                "mod.rs",
                "mod.rs",
                "mod.rs",
                "unused.rs"
            ],
            vec!["a.rs", "part.rs"],
            vec!["b.rs"],
        ]
    );
    // Only the shared crate has `play::unused`, which does not compile.
    assert_eq!(errors, [1, 0, 0]);
}

/// A crate root claims the files it loads through `mod`; a file it does
/// not load is a root of its own; `use super::..` resolves.
#[test]
fn files_split_into_crates_by_module_graph() {
    let dir = mirui_test_support::temp::TempDir::new("dyn-corpus-test");
    std::fs::create_dir_all(dir.join("src/sim")).expect("dirs");
    let write = |path: &str, text: &str| {
        dir.write(path, text);
    };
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
    let group = Group::recursive("t", Some(dir.path().to_path_buf()), "");
    let apis = frontend::catalog_apis(&[]);
    let crates = group.crates(&apis);
    let shape: Vec<(String, usize)> = crates
        .iter()
        .map(|c| {
            let name = c.root.file_name().unwrap_or_default();
            (name.to_string_lossy().into_owned(), c.files.len())
        })
        .collect();
    let new = check_crate(&apis, &[], &crates[0]);
    assert_eq!(
        shape,
        [("lib.rs".to_string(), 2), ("panel.rs".to_string(), 1)]
    );
    assert!(new.crate_passes(), "{:?} {:?}", new.by_file, new.other);
}

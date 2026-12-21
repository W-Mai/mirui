#[test]
fn source_catalog_covers_split_module_files() {
    use std::collections::BTreeSet;

    let demos = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/gallery/demos");
    fn check_directory(
        demo: &str,
        root: &std::path::Path,
        directory: &std::path::Path,
        parts: &[&str],
        source: &str,
    ) {
        for file in std::fs::read_dir(directory).expect("split demo directory") {
            let path = file.expect("split demo file").path();
            if path.is_dir() {
                check_directory(demo, root, &path, parts, source);
                continue;
            }
            if path.extension().is_none_or(|extension| extension != "rs") {
                continue;
            }
            let relative = path.strip_prefix(root).unwrap();
            let name = relative
                .iter()
                .map(|part| part.to_str().unwrap())
                .collect::<Vec<_>>()
                .join("/");
            assert!(
                parts.contains(&name.as_str()) || name == "lib.rs",
                "{demo} source omits {name}"
            );
            let content = std::fs::read_to_string(&path).expect("split module source");
            assert!(
                source.contains(&content),
                "{demo} source omits {name} content"
            );
        }
    }
    let mut registered = BTreeSet::new();
    for (&(demo, parts, _, source), root) in super::CASES.iter().zip(super::ROOTS) {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(root);
        check_directory(demo, &root, &root, parts, source);
        if root.canonicalize().unwrap().parent() != Some(&demos.canonicalize().unwrap()) {
            continue;
        }
        assert!(
            registered.insert(demo.to_owned()),
            "duplicate source: {demo}"
        );
    }
    let split_directories: BTreeSet<_> = std::fs::read_dir(&demos)
        .expect("demo directory")
        .filter_map(|entry| {
            let path = entry.expect("demo entry").path();
            if !path.is_dir() {
                return None;
            }
            let has_modules = std::fs::read_dir(&path)
                .expect("demo child directory")
                .any(|file| {
                    let path = file.expect("demo child").path();
                    path.is_file() && path.extension().is_some_and(|ext| ext == "rs")
                });
            has_modules.then(|| path.file_name().unwrap().to_str().unwrap().to_owned())
        })
        .collect();
    assert_eq!(
        registered, split_directories,
        "split demo source catalog differs from module directories"
    );
}

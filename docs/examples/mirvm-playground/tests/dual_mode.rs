//! Compiles every Playground preset and dual-mode fixture with both frontends:
//! `rustc` through `mirui-macros` builds the modules below, and `mircc` compiles
//! the same source files at run time.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

macro_rules! preset {
    ($name:ident) => {
        #[allow(unused, clippy::all)]
        mod $name {
            // Each preset carries its own imports, as native Rust.
            include!(concat!("../src/presets/", stringify!($name), ".rs"));
        }
    };
}

macro_rules! sources {
    (presets: [$($preset:ident),+ $(,)?], fixtures: [$($fixture:ident = $path:literal),+ $(,)?]) => {
        $(preset!($preset);)+
        $(
            #[allow(unused, clippy::all)]
            #[path = $path]
            mod $fixture;
        )+

        const PRESETS: &[(&str, &str)] = &[$((
            stringify!($preset),
            include_str!(concat!("../src/presets/", stringify!($preset), ".rs")),
        )),+];
        const FIXTURES: &[(&str, &str)] = &[$((
            $path,
            include_str!($path),
        )),+];
    };
}

sources! {
    presets: [
        telemetry_hud,
        track_hud,
        motion_lab,
        ecs_lab,
        nearby,
        orbit_console,
        tabbar_widgets,
        chimes,
        glass_theme,
        three_body,
    ],
    fixtures: [
        roles = "dual_mode/roles.rs",
        slot_parity = "../../../../mircc/tests/fixtures/slot_parity.rs",
        text_parity = "../../../../mircc/tests/fixtures/text_parity.rs",
        walk_order = "../../../../mircc/tests/fixtures/walk_order.rs",
        compose_args = "../../../../mircc/tests/fixtures/compose_args.rs",
        ecs_systems = "../../../../mircc/tests/fixtures/ecs_systems.rs",
        local_components = "../../../../mircc/tests/fixtures/local_components.rs",
        typed_animate = "../../../../mircc/tests/fixtures/typed_animate.rs",
        typed_animate_modules = "../../../../mircc/tests/fixtures/typed_animate_modules.rs",
        typed_bracket_components = "../../../../mircc/tests/fixtures/typed_bracket_components.rs",
        typed_model_handles = "../../../../mircc/tests/fixtures/typed_model_handles.rs",
        typed_motion_component = "../../../../mircc/tests/fixtures/typed_motion_component.rs",
        typed_system_parity = "../../../../mircc/tests/fixtures/typed_system_parity.rs",
        compose_style_params = "../../../../mircc/tests/fixtures/compose_style_params.rs",
        resolve_parity = "../../../../mircc/tests/fixtures/resolve_parity.rs",
        animate_parity = "../../../../mircc/tests/fixtures/animate_parity.rs",
        install_and_event = "../../../../mircc/tests/fixtures/install_and_event.rs",
        install_style_sheet = "../../../../mircc/tests/fixtures/install_style_sheet.rs",
        scheduled_parity = "../../../../mircc/tests/fixtures/scheduled_parity.rs",
        hot_reload_panel = "../../../../gallery/examples/mirvm_hot_reload/panel.rs",
    ]
}

fn rust_files(directory: &Path) -> BTreeSet<PathBuf> {
    std::fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("read {}: {error}", directory.display()))
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .map(|path| path.canonicalize().expect("canonical source path"))
        .collect()
}

#[test]
fn every_source_file_is_listed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let listed: BTreeSet<_> = PRESETS
        .iter()
        .map(|(name, _)| root.join(format!("src/presets/{name}.rs")))
        .chain(
            FIXTURES
                .iter()
                .map(|(path, _)| root.join("tests").join(path)),
        )
        .map(|path| path.canonicalize().expect("listed source exists"))
        .collect();
    for directory in [
        "src/presets",
        "tests/dual_mode",
        "../../../mircc/tests/fixtures",
        "../../../gallery/examples/mirvm_hot_reload",
    ] {
        for path in rust_files(&root.join(directory)) {
            assert!(
                listed.contains(&path),
                "{} is not compiled by this gate; add it to `sources!`",
                path.display()
            );
        }
    }
}

/// Every Playground preset and shared `mircc` fixture compiles through the
/// typed compiler pipeline and reports a blueprint count matching the emitted
/// `MRVM` wire section.
#[test]
fn mircc_compiles_every_source() {
    let compile = |(name, source): &(&str, &str)| match mircc::Compiler::new().compile_str(source) {
        Ok(out) => match mirvm::Module::from_mrvm(out.mrvm_bytes) {
            Ok(module) => match module.view() {
                Some(view)
                    if out.summary.blueprint_count == usize::from(view.blueprint_count()) =>
                {
                    None
                }
                Some(view) => Some(format!(
                    "{name}: summary blueprint_count {} != wire {}",
                    out.summary.blueprint_count,
                    view.blueprint_count()
                )),
                None => Some(format!("{name}: missing MRVM view")),
            },
            Err(error) => Some(format!("{name}: invalid MRVM: {error:?}")),
        },
        Err(error) => Some(format!("{name}: {error}")),
    };
    let failures: Vec<_> = PRESETS
        .iter()
        .chain(FIXTURES.iter())
        .filter_map(compile)
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

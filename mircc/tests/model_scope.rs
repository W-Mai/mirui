//! A `model!` parameter names a type in scope, as in native code.

use mircc::Compiler;

fn rejection(source: &str) -> String {
    match Compiler::new().compile_str(source) {
        Ok(_) => panic!("accepted: {source}"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn rejects_models_that_are_not_in_scope() {
    let roles = [
        "#[system]\nfn tick(state: model!(Nope)) { }",
        "#[timer(every = 10)]\nfn tick(state: model!(Nope)) { }",
        "#[event]\nfn ping(state: model!(Nope)) { }",
        "#[compose]\nfn view(state: model!(Nope)) { ui! { View() } }",
        "#[install]\nfn setup(app: &mut Setup<'_>, state: model!(Nope)) { }",
    ];
    for role in roles {
        let source = format!("{role}\n#[compose(export)]\npub fn panel() {{ ui! {{ View() }} }}\n");
        let message = rejection(&source);
        assert!(message.contains("undefined model `Nope`"), "{message}");
        assert!(message.contains("line 2"), "{message}");
    }

    let source = "struct Plain { n: i32 }\n#[system]\nfn tick(state: model!(Plain)) { }\n";
    let message = rejection(source);
    assert!(message.contains("`Plain` is not a `#[model]`"), "{message}");
}

#[test]
fn accepts_imported_host_models() {
    for import in [
        "use app::HostAudio;",
        "use crate::audio::{HostAudio};",
        "use app::audio::*;",
    ] {
        let source = format!(
            "{import}\n#[system(export)]\nfn tick(audio: model!(HostAudio)) {{ audio.play(); }}\n"
        );
        Compiler::new()
            .compile_str(&source)
            .unwrap_or_else(|error| panic!("{import}: {error}"));
    }
}

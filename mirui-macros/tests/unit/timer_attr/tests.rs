use super::*;
use quote::quote;

fn expand_ok(attr: TokenStream, item: TokenStream) -> String {
    expand(attr, item)
        .unwrap_or_else(|error| panic!("unexpected expansion error: {error}"))
        .to_string()
}

#[test]
fn lowers_each_schedule_form() {
    let schedules = [
        (quote!(after = 10), "TimerSchedule :: after (10)"),
        (quote!(every = 20), "TimerSchedule :: every (20)"),
        (quote!(repeat = (3, 30)), "TimerSchedule :: repeat (3 , 30)"),
        (
            quote!(until = (deadline(), 40)),
            "TimerSchedule :: until (deadline () , 40)",
        ),
    ];
    for (attr, expected) in schedules {
        let output = expand_ok(
            attr,
            quote!(
                fn tick() {}
            ),
        );
        assert!(
            output.contains(expected),
            "missing `{expected}` in `{output}`"
        );
    }
}

#[test]
fn lowers_model_entity_and_commands_roles() {
    let output = expand_ok(
        quote!(every = 25),
        quote! {
            pub fn cycle(
                game: model!(Game),
                timer: entity!(),
                commands: commands!(),
            ) {
                game.advance();
                commands.remove::<Marker>(timer);
            }
        },
    );
    assert!(output.contains("BindType > :: Shared"));
    assert!(output.contains("bound_timer"));
    assert!(output.contains("let timer = __mirui_entity"));
    assert!(output.contains("let commands = __mirui_commands"));
    assert!(!output.contains("model !"));
    assert!(!output.contains("entity !"));
    assert!(!output.contains("commands !"));
}

#[test]
fn rejects_missing_or_multiple_schedule_forms() {
    let missing = expand(
        TokenStream::new(),
        quote!(
            fn tick() {}
        ),
    )
    .unwrap_err()
    .to_string();
    assert!(missing.contains("requires exactly one schedule"));

    let multiple = expand(
        quote!(after = 1, every = 2),
        quote!(
            fn tick() {}
        ),
    )
    .unwrap_err()
    .to_string();
    assert!(multiple.contains("mutually exclusive"));
}

#[test]
fn rejects_raw_or_context_invalid_parameters() {
    let raw = expand(
        quote!(after = 1),
        quote!(
            fn tick(world: &mut World) {}
        ),
    )
    .unwrap_err()
    .to_string();
    assert!(raw.contains("must use `model!`, `entity!`, `commands!`"));

    let resource = expand(
        quote!(after = 1),
        quote!(
            fn tick(time: res!(Time)) {}
        ),
    )
    .unwrap_err()
    .to_string();
    assert!(resource.contains("not available in `#[timer]`"));
}

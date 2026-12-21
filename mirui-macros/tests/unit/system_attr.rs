use super::*;
use quote::quote;

fn expand_ok(attr: TokenStream, item: TokenStream) -> String {
    expand(attr, item)
        .unwrap_or_else(|error| panic!("unexpected expansion error: {error}"))
        .to_string()
}

#[test]
fn lowers_every_system_role_and_static_access() {
    let output = expand_ok(
        quote!(order = Animation, expect = Active),
        quote! {
            fn tick(
                game: model!(Game),
                time: res!(Time),
                settings: res!(mut Settings),
                metrics: res!(optional Metrics),
                rows: query!(Entity, Transform, mut Velocity, optional Label; with Active; without Hidden;),
                commands: commands!(),
            ) {
                game.advance(time.delta());
                for (entity, transform, velocity, label) in rows {
                    commands.insert(entity, Done);
                }
            }
        },
    );
    assert!(output.contains("SystemSlot :: Animation . priority"));
    assert!(output.contains("BindType > :: Shared"));
    assert!(output.contains("let game = & __mirui_model_game"));
    assert!(output.contains("Res < Time >"));
    assert!(output.contains("ResMut < Settings >"));
    assert!(output.contains("OptionalRes < Metrics >"));
    assert!(output.contains("ComponentDriver < Transform >"));
    assert!(output.contains("Write < Velocity >"));
    assert!(output.contains("OptionalRead < Label >"));
    assert!(output.contains("With < Active >"));
    assert!(output.contains("Without < Hidden >"));
    assert!(output.contains("bound_deferred_system"));
    assert!(output.contains("expect_component :: < Active >"));
    assert!(output.contains("write_component :: < Velocity >"));
    assert!(!output.contains("model !"));
    assert!(!output.contains("query !"));
}

#[test]
fn no_model_system_keeps_a_const_registration_facade() {
    let output = expand_ok(
        TokenStream::new(),
        quote! {
            pub fn tick(time: res!(Time)) {
                let _ = time;
            }
        },
    );
    assert!(output.contains("pub const fn system"));
    assert!(output.contains("static_system"));
    assert!(output.contains("SystemSlot :: Normal . priority"));
}

#[test]
fn rejects_raw_world_and_non_slot_order() {
    let raw = expand(
        TokenStream::new(),
        quote!(
            fn tick(world: &mut World) {}
        ),
    )
    .unwrap_err()
    .to_string();
    assert!(raw.contains("must use `model!`, `res!`, `query!`, `commands!`"));

    let numeric = expand(
        quote!(order = 150),
        quote!(
            fn tick() {}
        ),
    )
    .unwrap_err()
    .to_string();
    assert!(numeric.contains("expects a SystemSlot name"));

    let path = expand(
        quote!(order = SystemSlot::Animation),
        quote!(
            fn tick() {}
        ),
    )
    .unwrap_err()
    .to_string();
    assert!(path.contains("expects a bare SystemSlot name"));
}

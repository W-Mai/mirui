use super::*;
use quote::quote;

fn expand_ok(attr: TokenStream, item: TokenStream) -> String {
    expand(attr, item)
        .unwrap_or_else(|error| panic!("unexpected expansion error: {error}"))
        .to_string()
}

#[test]
fn lowers_typed_capabilities_and_motion_system() {
    let output = expand_ok(
        quote!(component = AnimateThumbX),
        quote! {
            pub(crate) fn apply_thumb(
                game: model!(Game),
                entity: entity!(),
                value: motion!(),
                transform: component!(mut Transform),
                marker: component!(Marker),
                commands: commands!(),
            ) {
                transform.x = value;
                commands.remove::<Marker>(entity);
                game.observe();
            }
        },
    );
    assert!(output.contains("struct AnimateThumbX"));
    assert!(output.contains("impl :: mirui :: ecs :: Component for AnimateThumbX"));
    assert!(
        output.contains("impl :: mirui :: __macro_support :: MotionComponent for AnimateThumbX")
    );
    assert!(output.contains("mut AnimateThumbX"));
    assert!(output.contains("mut Transform"));
    assert!(output.contains("step_motion"));
    assert!(output.contains("remove :: < AnimateThumbX >"));
    assert!(output.contains("BindType > :: Shared"));
    assert!(output.contains("fn system"));
    assert!(!output.contains("& mut World"));
}

#[test]
fn no_model_animation_exposes_const_system_constructor() {
    let output = expand_ok(
        quote!(component = Pulse),
        quote!(
            fn apply(value: motion!()) {
                let _ = value;
            }
        ),
    );
    assert!(output.contains("const fn system"));
}

#[test]
fn rejects_missing_component_name_and_raw_parameters() {
    let missing = expand(
        TokenStream::new(),
        quote!(
            fn apply(value: motion!()) {}
        ),
    )
    .unwrap_err()
    .to_string();
    assert!(missing.contains("requires `component = MotionComponentName`"));

    let raw = expand(
        quote!(component = Pulse),
        quote!(
            fn apply(world: &mut World) {}
        ),
    )
    .unwrap_err()
    .to_string();
    assert!(raw.contains("animate parameters must use"));
}

#[test]
fn rejects_binding_the_generated_motion_component() {
    let error = expand(
        quote!(component = Pulse),
        quote!(
            fn apply(pulse: component!(mut Pulse)) {}
        ),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("generated motion component"));
}

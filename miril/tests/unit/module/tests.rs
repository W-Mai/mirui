use super::*;

fn parse_meta(source: &str) -> syn::Result<ProgramMeta> {
    let file: syn::File = syn::parse_str(source)?;
    let mut meta = ProgramMeta::default();
    for item in &file.items {
        meta.absorb_item("", item)?;
    }
    Ok(meta)
}

fn roles(source: &str) -> syn::Result<crate::compose::ComposeFnIr> {
    crate::compose::parse_compose_fn(&syn::parse_str(source)?, false)
}

#[test]
fn parses_ecs_roles_and_canonical_query_filters() {
    use crate::compose::{ComposeParamKind, QueryItemIr};

    let source = r#"
        fn sample(
            rows: query!(Entity, Spin, mut TransformState, optional UserState;
                with HitTarget; with Focusable; without Hidden;),
            commands: commands!(), entity: entity!(), event: event!(Tap),
            dt: res!(DeltaTimeMs), root: res!(optional WidgetRoot),
            resource: res!(mut Cache), model: model!(Model), prop: prop!(i32),
            canonical: query!(optional Text, mut Style; with Active; without Hidden;),
        ) {}
    "#;
    let params = &roles(source).unwrap().params;
    let ComposeParamKind::Query(query) = &params[0].kind else {
        panic!("missing query")
    };
    assert_eq!(
        (
            query.items.len(),
            query.with_types().count(),
            query.without_types().count(),
        ),
        (4, 2, 1)
    );
    assert!(matches!(query.items[0], QueryItemIr::Entity(_)));
    assert!(matches!(
        query.items[1],
        QueryItemIr::Component {
            mutable: false,
            optional: false,
            ..
        }
    ));
    assert!(matches!(
        query.items[2],
        QueryItemIr::Component {
            mutable: true,
            optional: false,
            ..
        }
    ));
    assert!(matches!(
        query.items[3],
        QueryItemIr::Component {
            mutable: false,
            optional: true,
            ..
        }
    ));
    assert!(matches!(params[1].kind, ComposeParamKind::Commands));
    assert!(matches!(params[2].kind, ComposeParamKind::Entity));
    assert!(
        matches!(&params[3].kind, ComposeParamKind::Event(ty) if quote::quote!(#ty).to_string() == "Tap")
    );
    assert!(
        matches!(&params[4].kind, ComposeParamKind::ResourceRead(ty) if quote::quote!(#ty).to_string() == "DeltaTimeMs")
    );
    assert!(matches!(
        params[5].kind,
        ComposeParamKind::ResourceOptional(_)
    ));
    assert!(matches!(params[6].kind, ComposeParamKind::ResourceMut(_)));
    assert!(matches!(params[7].kind, ComposeParamKind::ModelRead(_)));
    assert!(matches!(params[8].kind, ComposeParamKind::Prop(_)));
    assert!(
        matches!(&params[9].kind, ComposeParamKind::Query(query) if query.with_types().count() == 1 && query.without_types().count() == 1)
    );
}

#[test]
fn rejects_queries_without_drivers_conflicting_filters_and_non_canonical_dialects() {
    for params in [
        "q: query!(Entity, optional Text)",
        "q: query!(Style; with Active; without Active;)",
        "q: query!(Entity, Entity, Style)",
        "q: query!(Style, with = Active)",
        "q: query!(Entity, optional mut Text; with Active;)",
        "c: commands!(Text)",
        "e: entity!(Entity)",
    ] {
        let src = format!("fn invalid({params}) {{}}");
        assert!(roles(&src).is_err(), "{src}");
    }
}

#[test]
fn parses_dual_mode_module_file_with_exports() {
    let meta = parse_meta(
        r#"
        #[model(export)]
        pub struct Counter {
            #[observe]
            pub count: i32,
            #[export(skip)]
            internal: u8,
        }

        #[model]
        impl Counter {
            pub fn inc(&mut self) { self.count += 1; }
        }

        #[compose(export)]
        pub fn panel(state: model!(Counter), title: prop!(String)) {
            ui! {
                Column () {
                    Text ("hi")
                }
            }
        }
        "#,
    )
    .unwrap();
    assert_eq!(meta.models.len(), 1);
    assert!(meta.models[0].exported);
    assert!(meta.models[0].fields[0].observed);
    assert!(meta.models[0].fields[1].export_skipped);
    assert_eq!(meta.model_impls.len(), 1);
    assert_eq!(meta.composes.len(), 1);
    assert!(meta.composes[0].1.exported);
    assert_eq!(meta.composes[0].1.params.len(), 2);
}

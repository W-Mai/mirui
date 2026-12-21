use super::expand;
use quote::quote;

fn expand_ok(attr: proc_macro2::TokenStream, item: proc_macro2::TokenStream) -> String {
    expand(attr, item)
        .unwrap_or_else(|error| panic!("unexpected expansion error: {error}"))
        .to_string()
}

#[test]
fn empty_body_keeps_widget_capabilities_without_paint_or_parameter_fetches() {
    let expanded = expand_ok(
        quote!(
            component = Board,
            name = "Behavior",
            priority = 42,
            attach = attach::callback(),
            input = gesture::callback(),
            systems = [update::system()]
        ),
        quote! {
            pub fn behavior(
                game: model!(component.game, watch(value)),
                theme: res!(Theme),
                paint: paint!(),
            ) {}
        },
    );
    assert!(expanded.contains("__macro_support :: assemble_view :: < Board >"));
    assert!(expanded.contains("__macro_support :: ViewDescriptor"));
    assert!(expanded.contains("paint : :: core :: option :: Option :: None"));
    assert!(expanded.contains("systems : SYSTEMS"));
    assert!(expanded.contains("prepare_attach (world , attach :: callback ())"));
    assert!(expanded.contains("prepare_inputs"));
    assert!(
        expanded.contains("observation : :: core :: option :: Option :: Some ((observe , 1usize))")
    );
    assert!(expanded.contains("__macro_support :: ViewObservationBindings"));
    assert!(!expanded.contains("fn render"));
    assert!(!expanded.contains("fn __mirui_view_body"));
    assert!(!expanded.contains("read_for_view"));
    assert!(!expanded.contains("with_model_read_only"));
    assert!(expanded.contains("query_dependencies : const { & [] }"));
}

#[test]
fn query_parameters_use_shared_lowering_and_fetch_the_complete_current_row() {
    let expanded = expand_ok(
        quote!(component = Switch),
        quote! {
            fn paint(rows: query!(Switch, optional Background, optional Position), node: entity!()) {
                let Some((switch, background, position)) = rows.get(node) else {
                    return;
                };
                let _ = (switch, background, position);
            }
        },
    );
    assert!(expanded.contains("rows : < :: mirui :: __macro_support :: QueryParam"));
    assert!(expanded.contains("ComponentDriver < Switch >"));
    assert!(expanded.contains("Read < Switch >"));
    assert!(expanded.contains("OptionalRead < Background >"));
    assert!(expanded.contains("OptionalRead < Position >"));
    assert!(expanded.contains("as :: mirui :: __macro_support :: SystemParam > :: Item < '_ >"));
    assert_eq!(
        expanded
            .matches("read_for_view (__mirui_world , & __mirui_query_reads)")
            .count(),
        1
    );
    assert!(expanded.contains("report_query_reads"));
    assert!(!expanded.contains("with_model_read_only"));
    assert!(expanded.contains("rows . get (node)"));
    assert!(!expanded.contains("__mirui_world . get :: < Switch >"));
    assert!(expanded.contains("query_dependencies : const {"));
    for ty in ["Switch", "Background", "Position"] {
        assert!(expanded.contains(&format!("TypeId :: of :: < {ty} > as fn ()")));
    }
    assert_eq!(expanded.matches("TypeId :: of").count(), 3);
    for forbidden in [
        "SystemWorldCell",
        "new_unchecked",
        "SystemAccess",
        "Vec",
        "Box",
    ] {
        assert!(!expanded.contains(forbidden));
    }
}

#[test]
fn query_dependency_metadata_includes_optional_and_presence_filter_types_not_entity() {
    let expanded = expand_ok(
        quote!(component = Board),
        quote! {
            fn paint(rows: query!(Entity, optional Motion; with Active; without Hidden;), node: entity!()) {
                let _ = rows.get(node);
            }
        },
    );
    assert!(expanded.contains("ComponentDriver < Active >"));
    assert!(expanded.contains("EntityItem"));
    assert!(expanded.contains("With < Active >"));
    assert!(expanded.contains("Without < Hidden >"));
    for ty in ["Motion", "Active", "Hidden"] {
        assert!(expanded.contains(&format!("TypeId :: of :: < {ty} > as fn ()")));
    }
    assert_eq!(expanded.matches("TypeId :: of").count(), 3);
    assert!(!expanded.contains("TypeId :: of :: < Entity >"));
    assert!(!expanded.contains("TypeId :: of :: < Board >"));
}

#[test]
fn query_roles_reject_writes_and_keep_the_shared_positive_driver_rule() {
    for role in [quote!(mut Switch), quote!(Switch, mut Position)] {
        let error = expand(
            quote!(component = Switch),
            quote!(
                fn paint(rows: query!(#role)) {}
            ),
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("mutably borrow query components")
        );
    }
    for role in [
        quote!(Entity),
        quote!(Entity, optional Position; without Hidden;),
    ] {
        let error = expand(
            quote!(component = Switch),
            quote!(
                fn paint(rows: query!(#role)) {}
            ),
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("needs a required component item or `with` filter")
        );
    }
    let error = expand(
        quote!(component = Switch),
        quote!(
            fn paint(rows: query!(Switch, optional mut Position)) {}
        ),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("optional mutable query items are not supported")
    );
}

#[test]
fn empty_query_view_checks_types_and_dependencies_without_a_render_fetch() {
    let expanded = expand_ok(
        quote!(component = Board, systems = [update::system()]),
        quote!(
            fn behavior(rows: query!(Entity, optional Motion; with Active;)) {}
        ),
    );
    assert!(expanded.contains("__macro_support :: assemble_view :: < Board >"));
    assert!(expanded.contains("paint : :: core :: option :: Option :: None"));
    assert!(expanded.contains("QueryParam"));
    assert!(expanded.contains("OptionalRead < Motion >"));
    assert!(expanded.contains("query_dependencies : const {"));
    assert_eq!(expanded.matches("TypeId :: of").count(), 2);
    assert!(!expanded.contains("fn render"));
    assert!(!expanded.contains("fn __mirui_view_body"));
    assert!(!expanded.contains("read_for_view"));
}

#[test]
fn generic_query_markers_and_static_dependencies_keep_relative_author_paths() {
    let expanded = expand_ok(
        quote!(component = self::Board<T>),
        quote! {
            fn paint<T>(
                rows: query!(self::Item<T>, optional super::Extra<T>; with super::Active<T>; without super::Hidden<T>;),
                node: entity!(),
            ) where T: self::Tag + 'static {
                let _ = rows.get(node);
            }
        },
    );
    assert!(expanded.contains("Read < self :: Item < T > >"));
    assert!(expanded.contains("ComponentDriver < super :: Item < T > >"));
    assert!(expanded.contains("OptionalRead < super :: super :: Extra < T > >"));
    assert!(expanded.contains("With < super :: super :: Active < T > >"));
    assert!(expanded.contains("Without < super :: super :: Hidden < T > >"));
    assert!(expanded.contains("TypeId :: of :: < super :: Item < T > > as fn ()"));
    assert!(expanded.contains("TypeId :: of :: < super :: super :: Extra < T > > as fn ()"));
    assert!(expanded.contains("where T : super :: Tag + 'static"));
    assert!(expanded.contains("query_dependencies : const {"));
    assert!(expanded.contains("assemble_view :: < super :: Board < T > >"));
    assert!(expanded.contains("Some ((60u8 , render :: < T >))"));
}

#[test]
fn nonempty_body_remains_paint_even_without_drawing() {
    for body in [
        quote!({
            let _ = 1;
        }),
        quote!({ () }),
        quote!({
            return;
        }),
    ] {
        let expanded = expand_ok(quote!(component = Board), quote!(fn behavior() #body));
        assert!(expanded.contains("__macro_support :: assemble_view :: < Board >"));
        assert!(expanded.contains("paint : :: core :: option :: Option :: Some ((60u8 , render))"));
        assert!(expanded.contains("fn render"));
        assert!(expanded.contains("fn __mirui_view_body"));
        assert!(!expanded.contains("paint : :: core :: option :: Option :: None"));
        assert_eq!(expanded.matches("assemble_view").count(), 1);
        assert!(expanded.contains("attach : :: core :: option :: Option :: None"));
        assert!(expanded.contains("input : :: core :: option :: Option :: None"));
        assert!(expanded.contains("observation : :: core :: option :: Option :: None"));
        assert!(expanded.contains("systems : & []"));
        // BoundView::new builds the recipe. Only direct View constructors bypass assembly.
        let tokens: Vec<_> = expanded.split_whitespace().collect();
        for path in tokens.windows(3) {
            assert!(!matches!(path, ["View", "::", "new" | "systems_only"]));
        }
    }
}

#[test]
fn lowers_explicit_roles_without_repeating_the_raw_model_type() {
    let expanded = expand_ok(
        quote!(
            component = Board,
            name = "board",
            priority = 61,
            invalidation = Layout,
            attach = attach_board::callback(),
            input = board_gesture::callback(),
            systems = [tick::system()]
        ),
        quote! {
            pub fn paint_board(
                board: component!(),
                game: model!(component.game, watch(positions, selection)),
                theme: res!(Theme),
                entity: entity!(),
                paint: paint!(),
            ) {
                self::paint(game, theme, entity, paint);
            }
        },
    );
    assert!(expanded.contains("fn __mirui_view_body_paint_board"));
    assert!(expanded.contains("game |"));
    assert!(expanded.contains("ModelHandle :: read (& __mirui_component . game"));
    assert!(expanded.contains("__mirui_subscribe_positions"));
    assert!(expanded.contains("__mirui_subscribe_selection"));
    assert!(
        expanded.contains("observation : :: core :: option :: Option :: Some ((observe , 2usize))")
    );
    assert!(expanded.contains("ViewInvalidation :: Layout"));
    assert!(expanded.contains("__macro_support :: assemble_view :: < Board >"));
    assert!(expanded.contains("paint : :: core :: option :: Option :: Some ((61 , render))"));
    assert!(expanded.contains("prepare_attach (world , attach_board :: callback ())"));
    assert!(expanded.contains("board_gesture :: callback"));
    assert!(expanded.contains("self :: paint"));
    assert!(expanded.contains("& mut :: mirui :: ui :: view :: PaintCtx < '_ >"));
    assert!(!expanded.contains("__mirui_renderer"));
    assert!(!expanded.contains("__mirui_rect"));
    assert!(!expanded.contains("__mirui_ctx"));
}

#[test]
fn lowers_optional_model_projection_to_one_static_observation_slot() {
    let expanded = expand_ok(
        quote!(component = Board),
        quote! {
            fn paint_board(
                game: model!(optional component.game, watch(value)),
            ) {
                let _ = game.map(|game| game.value);
            }
        },
    );
    assert!(expanded.contains("OptionalModelHandle :: read_optional (& __mirui_component . game"));
    assert!(expanded.contains("ModelSubscription :: inert"));
    assert!(
        expanded.contains("observation : :: core :: option :: Option :: Some ((observe , 1usize))")
    );
}

#[test]
fn rejects_duplicate_watch_across_projection_bindings() {
    let duplicate = expand(
        quote!(component = Board),
        quote! {
            fn paint_board(
                first: model!(component.game, watch(value)),
                second: model!(component.game, watch(value)),
            ) {}
        },
    )
    .unwrap_err();
    assert!(duplicate.to_string().contains("declared more than once"));
}

#[test]
fn view_requires_component_metadata_and_projection_from_that_component() {
    let missing = expand(
        quote!(),
        quote! {
            fn paint(paint: paint!()) {}
        },
    )
    .unwrap_err();
    assert!(missing.to_string().contains("requires `component = T`"));

    let wrong_projection = expand(
        quote!(component = Board),
        quote! {
            fn paint(game: model!(other.game)) {}
        },
    )
    .unwrap_err();
    assert!(
        wrong_projection
            .to_string()
            .contains("use the reserved source `component.field`")
    );
}

#[test]
fn component_data_binding_is_optional_and_does_not_repeat_the_type() {
    let marker = expand_ok(
        quote!(component = Board),
        quote! {
            fn paint(paint: paint!()) {
                paint.set_background_handled(true);
            }
        },
    );
    assert!(marker.contains("__macro_support :: assemble_view :: < Board >"));
    assert!(!marker.contains("get :: < Board >"));

    let component = expand_ok(
        quote!(component = Board),
        quote! {
            fn paint(board: component!()) {
                let _ = board;
            }
        },
    );
    assert!(component.contains("get :: < Board >"));

    let typed = expand(
        quote!(component = Board),
        quote! {
            fn paint(board: component!(Board)) {
                let _ = board;
            }
        },
    )
    .unwrap_err();
    assert!(typed.to_string().contains("does not accept a type"));

    let duplicate = expand(
        quote!(component = Board, component = OtherBoard),
        quote! {
            fn paint() {}
        },
    )
    .unwrap_err();
    assert!(duplicate.to_string().contains("duplicate `component`"));
}

#[test]
fn rejects_raw_parameters_and_mutable_resources() {
    let raw = expand(
        quote!(component = Board),
        quote! {
            fn paint(board: &Board) {}
        },
    )
    .unwrap_err();
    assert!(raw.to_string().contains("View parameters must use"));

    let mutable = expand(
        quote!(component = Board),
        quote! {
            fn paint(theme: res!(mut Theme)) {}
        },
    )
    .unwrap_err();
    assert!(mutable.to_string().contains("mutably borrow a resource"));
}

#[test]
fn optional_resources_keep_the_shared_read_only_role_contract() {
    let expanded = expand_ok(
        quote!(component = Board),
        quote! {
            fn paint(clock: res!(optional super::Clock), theme: res!(Theme)) {
                let _ = (clock, theme);
            }
        },
    );
    assert!(expanded.contains(&quote!(clock: ::core::option::Option<::mirui::ecs::resource::ResourceRef<'_, super::Clock>>).to_string()));
    assert!(expanded.contains("let __mirui_resource_clock = :: mirui :: __macro_support :: OptionalRes :: < super :: super :: Clock > :: read_for_view (__mirui_world) ;"));
    assert!(
        expanded
            .contains(&quote!(theme: ::mirui::ecs::resource::ResourceRef<'_, Theme>).to_string())
    );
    assert!(expanded.contains("requires resource"));
    for role in [quote!(optional mut Theme), quote!(mut optional Theme)] {
        let error = expand(
            quote!(component = Board),
            quote!(
                fn paint(theme: res!(#role)) {}
            ),
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("optional mutable resources are not supported")
        );
    }
}

#[test]
fn rejects_duplicate_capabilities_and_parameter_attributes() {
    let duplicate = expand(
        quote!(component = Board),
        quote! {
            fn paint(first: paint!(), second: paint!()) {}
        },
    )
    .unwrap_err();
    assert!(duplicate.to_string().contains("at most one `paint!()`"));

    let attributed = expand(
        quote!(component = Board),
        quote! {
            fn paint(#[cfg(all())] board: component!()) {}
        },
    )
    .unwrap_err();
    assert!(
        attributed
            .to_string()
            .contains("binding parameters do not accept attributes")
    );
}

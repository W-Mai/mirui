use super::*;

fn parameters(source: &str) -> Punctuated<FnArg, syn::Token![,]> {
    syn::parse_str::<syn::ItemFn>(&format!("fn system({source}) {{}}"))
        .unwrap_or_else(|error| panic!("invalid test parameters `{source}`: {error}"))
        .sig
        .inputs
}

fn parameter(source: &str) -> FnArg {
    parameters(source).into_iter().next().unwrap()
}

fn parse(source: &str) -> BindingSpec {
    BindingSpec::parse_system_parameter(&parameter(source))
        .unwrap_or_else(|error| panic!("failed to parse `{source}`: {error}"))
}

fn animate(source: &str) -> Vec<BindingSpec> {
    BindingSpec::parse_animate_parameters(&parameters(source))
        .unwrap_or_else(|error| panic!("failed to parse animate bindings `{source}`: {error}"))
}

fn animate_error(source: &str) -> String {
    match BindingSpec::parse_animate_parameters(&parameters(source)) {
        Ok(_) => panic!("expected animate bindings `{source}` to fail"),
        Err(error) => error.to_string(),
    }
}

fn diagnostic(source: &str) -> syn::Error {
    match BindingSpec::parse_system_parameter(&parameter(source)) {
        Ok(_) => panic!("expected `{source}` to fail"),
        Err(error) => error,
    }
}

fn error(source: &str) -> String {
    diagnostic(source).to_string()
}

fn tokens<T: ToTokens>(value: &T) -> String {
    value.to_token_stream().to_string()
}

fn syntax_tokens(syntax: &BindingSyntax) -> String {
    match syntax {
        BindingSyntax::TypeRole(role) => tokens(role),
        BindingSyntax::ExprRole(role) => tokens(role),
    }
}

fn compose_resource(source: &str) -> syn::Result<Option<ComposeResourceExpression>> {
    let syn::Expr::Macro(expression) = syn::parse_str::<syn::Expr>(source)? else {
        panic!("expected resource role expression");
    };
    BindingSpec::parse_compose_resource_expression(expression)
}

#[test]
fn compose_resource_expressions_share_parameter_resource_ir() {
    for role in ["res!(Time)", "res!(optional Time)", "res!(mut Time)"] {
        let parameter = parse(&format!("value: {role}"));
        let Some(ComposeResourceExpression::Resource(expression)) = compose_resource(role).unwrap()
        else {
            panic!("expected typed Compose resource");
        };
        let (BindingSource::Resource(parameter_source), BindingSource::Resource(source)) =
            (&parameter.source, &expression.source)
        else {
            panic!("expected common resource sources");
        };
        assert_eq!(tokens(&parameter_source.ty), tokens(&source.ty));
        assert_eq!(parameter.access, expression.access);
        assert_eq!(parameter.cardinality, expression.cardinality);
        assert!(matches!(&expression.syntax, BindingSyntax::ExprRole(_)));
        assert_eq!(syntax_tokens(&expression.syntax), role.replace('!', " ! "));
        assert!(matches!(
            &expression.logical_type,
            LogicalType::Explicit(ty) if tokens(ty) == "Time"
        ));
    }
}

#[test]
fn empty_compose_resource_is_a_gateway_not_a_parameter_role() {
    let Some(ComposeResourceExpression::Gateway(expression)) = compose_resource("res!()").unwrap()
    else {
        panic!("expected empty Compose resource gateway");
    };
    assert_eq!(tokens(&expression), "res ! ()");
    assert!(error("value: res!()").contains("expects a resource type"));
}

#[test]
fn compose_resource_expression_validation_uses_existing_resource_grammar() {
    for role in [
        "res!(optional mut Time)",
        "res!(mut optional Time)",
        "res!(Time, Other)",
    ] {
        let expression_error = match compose_resource(role) {
            Err(error) => error.to_string(),
            Ok(_) => panic!("expected malformed Compose resource to fail"),
        };
        assert_eq!(expression_error, error(&format!("value: {role}")));
    }
    assert!(compose_resource("res![Time]").is_err());
    assert!(compose_resource("res!{}").is_err());
    assert!(compose_resource("foreign::res!(Time)").unwrap().is_none());
}

#[test]
fn parses_all_system_roles_into_shared_ir() {
    let model = parse("game: model!(GameModel)");
    assert_eq!(model.name, "game");
    assert!(matches!(
        &model.source,
        BindingSource::Model(ModelSource::Registered { ty }) if tokens(ty) == "GameModel"
    ));
    assert!(matches!(
        model.logical_type,
        LogicalType::Explicit(ref ty) if tokens(ty) == "GameModel"
    ));
    assert_eq!(model.access, BindingAccess::Read);
    assert_eq!(model.cardinality, BindingCardinality::Required);
    assert_eq!(syntax_tokens(&model.syntax), "model ! (GameModel)");
    assert!(model.watch_selectors.is_empty());
    assert_eq!(model.invalidation, None);

    let read = parse("time: res!(Time)");
    assert!(matches!(
        &read.source,
        BindingSource::Resource(ResourceSource { ty }) if tokens(ty) == "Time"
    ));
    assert_eq!(read.access, BindingAccess::Read);
    assert_eq!(read.cardinality, BindingCardinality::Required);

    let write = parse("settings: res!(mut Settings)");
    assert_eq!(write.access, BindingAccess::Write);
    assert_eq!(write.cardinality, BindingCardinality::Required);

    let optional = parse("metrics: res!(optional Metrics)");
    assert_eq!(optional.access, BindingAccess::Read);
    assert_eq!(optional.cardinality, BindingCardinality::Optional);

    let commands = parse("commands: commands!()");
    assert!(matches!(
        commands.source,
        BindingSource::Capability(BindingCapability::Commands)
    ));
    assert!(matches!(commands.logical_type, LogicalType::SourceDefined));
    assert_eq!(commands.access, BindingAccess::Command);
}

#[test]
fn parses_all_animate_roles_into_shared_ir() {
    let bindings = animate(
        "game: model!(Game), entity: entity!(), value: motion!(), style: component!(mut Style), marker: component!(Marker), commands: commands!()",
    );
    assert!(matches!(
        bindings[0].source,
        BindingSource::Model(ModelSource::Registered { .. })
    ));
    assert!(matches!(
        bindings[1].source,
        BindingSource::Capability(BindingCapability::Entity)
    ));
    assert!(matches!(
        bindings[2].source,
        BindingSource::Capability(BindingCapability::Motion)
    ));
    assert!(matches!(bindings[3].source, BindingSource::Component(_)));
    assert_eq!(bindings[3].access, BindingAccess::Write);
    assert!(matches!(bindings[4].source, BindingSource::Component(_)));
    assert_eq!(bindings[4].access, BindingAccess::Read);
    assert!(matches!(
        bindings[5].source,
        BindingSource::Capability(BindingCapability::Commands)
    ));
}

#[test]
fn animate_roles_reject_ambiguous_or_unsupported_access() {
    assert!(
        animate_error("first: motion!(), second: motion!()").contains("at most one `motion!()`")
    );
    assert!(
        animate_error("first: component!(Style), second: component!(Style)")
            .contains("can only be bound once")
    );
    assert!(
        animate_error("style: component!(optional Style)")
            .contains("component bindings are required")
    );
    assert!(animate_error("game: model!(optional Game)").contains("use `model!(T)`"));
    assert!(animate_error("time: res!(Time)").contains("not available in `#[animate]`"));
}

#[test]
fn model_ir_preserves_projection_watches_and_invalidation_separately() {
    let ty = syn::parse_str::<Type>("model!(component.game, watch(positions, selection))").unwrap();
    let Type::Macro(type_role) = ty else {
        panic!("expected role macro");
    };
    let mut binding =
        parse_model_binding(Ident::new("game", Span::call_site()), type_role).unwrap();
    binding.invalidation = Some(BindingInvalidation::Layout);

    assert!(matches!(binding.logical_type, LogicalType::SourceDefined));
    assert!(matches!(
        &binding.source,
        BindingSource::Model(ModelSource::ViewComponentField {
            field: Member::Named(field),
        }) if field == "game"
    ));
    assert_eq!(
        binding
            .watch_selectors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["positions", "selection"]
    );
    assert_eq!(binding.invalidation, Some(BindingInvalidation::Layout));
}

#[test]
fn parses_query_items_filters_and_driver() {
    let binding = parse(
        "bars: query!(Entity, Transform, mut BouncingBar, optional Velocity; with Active; without Hidden;)",
    );
    assert_eq!(binding.access, BindingAccess::Write);
    assert_eq!(binding.cardinality, BindingCardinality::Many);
    let BindingSource::Query(query) = binding.source else {
        panic!("expected query source");
    };
    assert_eq!(query.items.len(), 4);
    assert_eq!(query.filters.len(), 2);
    assert_eq!(query.driver, QueryDriver::Item(1));
    assert!(matches!(query.items[0], QueryItemSpec::Entity(_)));
    assert!(matches!(
        &query.items[1],
        QueryItemSpec::Component {
            ty,
            access: BindingAccess::Read,
            cardinality: BindingCardinality::Required,
        } if tokens(ty) == "Transform"
    ));
    assert!(matches!(
        &query.items[2],
        QueryItemSpec::Component {
            ty,
            access: BindingAccess::Write,
            cardinality: BindingCardinality::Required,
        } if tokens(ty) == "BouncingBar"
    ));
    assert!(matches!(
        &query.items[3],
        QueryItemSpec::Component {
            ty,
            access: BindingAccess::Read,
            cardinality: BindingCardinality::Optional,
        } if tokens(ty) == "Velocity"
    ));
    assert_eq!(query.filters[0].kind, QueryFilterKind::With);
    assert_eq!(tokens(&query.filters[0].ty), "Active");
    assert_eq!(query.filters[1].kind, QueryFilterKind::Without);
    assert_eq!(tokens(&query.filters[1].ty), "Hidden");
}

#[test]
fn with_filter_can_drive_entity_and_optional_items() {
    let binding = parse("rows: query!(Entity, optional Label; with Active;)");
    let BindingSource::Query(query) = binding.source else {
        panic!("expected query source");
    };
    assert_eq!(query.driver, QueryDriver::WithFilter(0));
    assert_eq!(query.items.len(), 2);
}

#[test]
fn preserves_a_single_query_item() {
    let binding = parse("positions: query!(Position)");
    let BindingSource::Query(query) = binding.source else {
        panic!("expected query source");
    };
    assert_eq!(query.items.len(), 1);
    assert!(matches!(
        &query.items[0],
        QueryItemSpec::Component {
            ty,
            access: BindingAccess::Read,
            cardinality: BindingCardinality::Required,
        } if tokens(ty) == "Position"
    ));
}

#[test]
fn rejects_query_without_positive_driver() {
    let message = error("rows: query!(optional Label)");
    assert!(message.contains("needs a required component item or `with` filter"));
}

#[test]
fn rejects_duplicate_and_conflicting_filters() {
    let duplicate = error("rows: query!(Entity; with Active; with Active;)");
    assert!(duplicate.contains("duplicate `with` filter for `Active`"));

    let conflict = error("rows: query!(Entity; with Active; without Active;)");
    assert!(conflict.contains("cannot appear in both `with` and `without`"));
}

#[test]
fn rejects_optional_mut_access() {
    let resource = error("value: res!(optional mut Value)");
    assert!(resource.contains("optional mutable resources are not supported"));
    let reverse_resource = error("value: res!(mut optional Value)");
    assert!(reverse_resource.contains("optional mutable resources are not supported"));

    let query = error("rows: query!(optional mut Value; with Active;)");
    assert!(query.contains("optional mutable query items are not supported"));
    let reverse_query = error("rows: query!(mut optional Value; with Active;)");
    assert!(reverse_query.contains("optional mutable query items are not supported"));

    let pattern = error("mut value: res!(mut Value)");
    assert!(pattern.contains("binding parameters must use a plain identifier"));
}

#[test]
fn rejects_query_item_and_filter_arity_above_eight() {
    let items = error("rows: query!(A, B, C, D, E, F, G, H, I)");
    assert!(items.contains("supports at most 8 returned items"));

    let filters = error(
        "rows: query!(Entity; with A; with B; with C; with D; with E; with F; with G; with H; with I;)",
    );
    assert!(filters.contains("supports at most 8 filters"));
}

#[test]
fn rejects_empty_or_duplicate_entity_query_items() {
    assert!(error("rows: query!()").contains("requires at least one returned item"));
    assert!(
        error("rows: query!(Entity, Entity; with Active;)").contains("may appear at most once")
    );
}

#[test]
fn rejects_unknown_or_context_invalid_roles() {
    let unknown = error("value: mystery!(Value)");
    assert!(unknown.contains("unknown binding role `mystery!` in `#[system]`"));

    let context = error("value: component!(Value)");
    assert!(context.contains("binding role `component!` is not available in `#[system]`"));

    let qualified = error("value: crate::res!(Value)");
    assert!(qualified.contains("unknown binding role `crate :: res!` in `#[system]`"));

    let wrapped = error("value: Option<model!(Value)>");
    assert!(wrapped.contains("system parameters must use"));
}

#[test]
fn preserves_nested_authored_types_without_normalizing_option() {
    let binding = parse("game: model!(Option<Option<GameModel>>)");
    assert_eq!(
        syntax_tokens(&binding.syntax),
        "model ! (Option < Option < GameModel >>)"
    );
    assert!(matches!(
        binding.logical_type,
        LogicalType::Explicit(ref ty) if tokens(ty) == "Option < Option < GameModel > >"
    ));
}

#[test]
fn commands_rejects_arguments_and_roles_require_parentheses() {
    let arguments = error("commands: commands!(World)");
    assert!(arguments.contains("does not accept arguments"));

    let delimiters = error("time: res![Time]");
    assert!(delimiters.contains("binding roles use parentheses"));
}

#[test]
fn system_parameter_set_enforces_runtime_tuple_boundaries() {
    let too_many = parameters(
        "a: res!(A), b: res!(B), c: res!(C), d: res!(D), e: res!(E), f: res!(F), g: res!(G), h: res!(H), i: res!(I)",
    );
    let error = match BindingSpec::parse_system_parameters(&too_many) {
        Ok(_) => panic!("expected system fetch arity to fail"),
        Err(error) => error,
    };
    assert!(
        error
            .to_string()
            .contains("at most 8 resource/query parameters")
    );

    let duplicate_commands = parameters("a: commands!(), b: commands!()");
    let error = match BindingSpec::parse_system_parameters(&duplicate_commands) {
        Ok(_) => panic!("expected duplicate commands binding to fail"),
        Err(error) => error,
    };
    assert!(error.to_string().contains("at most one `commands!()`"));

    let valid = parameters(
        "game: model!(Game), a: res!(A), b: res!(B), c: res!(C), d: res!(D), e: res!(E), f: res!(F), g: res!(G), h: query!(H), commands: commands!()",
    );
    assert_eq!(
        BindingSpec::parse_system_parameters(&valid).unwrap().len(),
        10
    );
}

#[test]
fn diagnostics_point_at_the_offending_parser_token() {
    let cases = [
        ("value: mystery!(Value)", "mystery"),
        ("value: res!(optional mut Value)", "mut"),
        ("rows: query!(Entity; with Active; with Active;)", "Active"),
        ("rows: query!(A, B, C, D, E, F, G, H, I)", "I"),
    ];
    for (source, expected) in cases {
        let error = diagnostic(source);
        if let Some(actual) = error.span().source_text() {
            assert_eq!(actual, expected, "wrong diagnostic span for `{source}`");
        } else {
            // proc-macro2 omits source locations unless its optional
            // span-locations feature is enabled. The emitted diagnostic
            // must still retain the parser-selected span.
            assert!(
                error
                    .to_compile_error()
                    .into_iter()
                    .all(|token| token.span().source_text().is_none())
            );
        }
    }
}

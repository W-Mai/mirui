use super::*;

fn parse(fields: &str) -> syn::Result<Vec<Member>> {
    members(&syn::parse_str(fields)?)
}

#[test]
fn extracts_members_without_reordering_function_arguments() {
    let fields = parse(
        "{
        #[property] max: i32,
        #[property(layout, constrain = Self::limit(min, value, max))] value: i32,
        #[property] min: i32,
        #[property(Custom)] other: u32
    }",
    )
    .unwrap();
    assert_eq!(fields.len(), 3);
    assert_eq!(fields[1].change, "Layout");
    let call = fields[1].constraint.as_ref().unwrap();
    assert_eq!(
        call.arguments
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["min", "value", "max"]
    );
}

#[test]
fn shared_outputs_precede_consumers_and_cycles_point_to_the_edge() {
    let fields = parse(
        "{
        #[property(constrain = f(total, left, right))] total: i32,
        #[property(constrain = g(left, cap))] left: i32,
        #[property(constrain = g(right, cap))] right: i32,
        #[property(constrain = h(cap))] cap: i32
    }",
    )
    .unwrap();
    let order: Vec<_> = fields.iter().map(|f| f.name.to_string()).collect();
    assert_eq!(order, ["cap", "left", "right", "total"]);
    let err = parse(
        "{
        #[property(constrain = f(a, b))] a: i32,
        #[property(constrain = f(b, c))] b: i32,
        #[property(constrain = f(c, a))] c: i32
    }",
    )
    .err()
    .unwrap();
    assert!(err.to_string().contains("a -> b -> c -> a"), "{err}");
}

#[test]
fn rejects_ambiguous_targets_non_fields_and_expressions() {
    for attr in [
        "constrain = Self::limit(max)",
        "constrain = Self::limit(value, max, max)",
        "constrain = Self::limit(value, other)",
        "constrain = Self::limit(value, missing)",
        "constrain = Self::limit(value + 1, max)",
        "constrain = Self::limit(value, Self::max())",
        "Custom, constrain = Self::limit(value, max)",
        "constrain = f(value), constrain = g(value)",
    ] {
        let fields =
            format!("{{ #[property({attr})] value: i32, #[property] max: i32, other: i32 }}");
        assert!(parse(&fields).is_err(), "{attr}");
    }
    assert!(
        parse(
            "{
        #[property(constrain = f(a, b))] a: i32,
        #[property(constrain = g(b, a))] b: i32
    }"
        )
        .is_err()
    );
}

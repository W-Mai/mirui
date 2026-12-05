//! `#[compose]` functions the typed pipeline owns: the `ui!` tree resolves
//! each widget and prop through the API catalog and checks each value
//! against the prop's type.

use std::collections::BTreeMap;

use mircc::new_pipeline::{self, Input};
use miril::thir::{Callee, ExprKind, Program, PropApply, UiNode, WidgetNode};
use mirui_schema::api::CallableRef;

const SOURCE: &str = r#"
use mirui::types::transform::Transform;

#[model]
struct Counter {
    count: i32,
}

#[compose(export)]
fn card(shift: i32, counter: model!(Counter)) -> Entity {
    ui! {
        Column () {
            View (transform: Transform::translate(Fixed::from_int(shift), Fixed::from_int(4)))
            Scroll (transform: Transform::scale(Fixed::ONE, Fixed::from_int(2))) {
                Row ()
            }
        }
    }
}

#[compose]
fn bound(counter: model!(Counter)) {
    ui! { Column (width: $ counter.count) }
}

#[compose]
fn styled() {
    ui! { Spacer (width: 10) }
}

#[compose]
fn text() {
    ui! { Text ("hi") }
}

#[compose]
fn binding(counter: model!(Counter), a: i32, b: i32, c: i32, d: i32) {
    ui! {
        match $ counter.count {
            0 => { Row }
            n => { Column (width: n) on Pressed(|_e| {}) }
        }
    }
}

#[compose]
fn staging() {
    ui! { Column on Pressed { commands!().despawn(entity!()); } }
}
"#;

fn program() -> Program {
    let empty = BTreeMap::new();
    let input = Input::Virtual {
        root: SOURCE,
        submodules: &empty,
    };
    let apis = new_pipeline::catalog_apis(&[]);
    new_pipeline::program(&input, &apis).expect("front end")
}

fn widget(node: &UiNode) -> &WidgetNode {
    match node {
        UiNode::Widget(w) => w,
        UiNode::Branches(_) => panic!("not a widget"),
    }
}

fn spawned(w: &WidgetNode) -> &str {
    &w.name
}

/// The prop names and whether each is the widget's own.
fn props(w: &WidgetNode) -> Vec<(&'static str, bool)> {
    w.props
        .iter()
        .map(|p| match &p.apply {
            PropApply::Prop(apply) => match apply.item {
                CallableRef::PropApply { prop, .. } => (prop.name, true),
                CallableRef::CommonPropApply(prop) => (prop.name, false),
                _ => panic!("not a prop apply"),
            },
            PropApply::Call(_) => panic!("not a prop apply"),
        })
        .collect()
}

#[test]
fn the_tree_resolves_through_the_catalog() {
    let program = program();
    let card = program
        .fns
        .iter()
        .find(|f| f.name == "card")
        .expect("card is typed");
    assert!(card.compose);
    assert_eq!(card.params.len(), 2);
    let ExprKind::Ui(tree) = &card.body.value.kind else {
        panic!("the body is a ui! tree");
    };
    assert_eq!(tree.nodes.len(), 1);
    let column = widget(&tree.nodes[0]);
    assert_eq!(spawned(column), "Column");
    assert!(column.props.is_empty());
    let kids: Vec<&WidgetNode> = column.children.iter().map(widget).collect();
    assert_eq!(
        kids.iter().map(|w| spawned(w)).collect::<Vec<_>>(),
        ["View", "Scroll"]
    );
    assert_eq!(props(kids[0]), [("transform", false)]);
    assert_eq!(props(kids[1]), [("transform", false)]);
    assert_eq!(spawned(widget(&kids[1].children[0])), "Row");
    assert_eq!(kids[0].props[0].value.ty.to_string(), "Transform");
    assert!(!kids[0].props[0].reactive);
}

#[test]
fn a_bound_value_applies_through_its_reactive_prop() {
    let program = program();
    let bound = program
        .fns
        .iter()
        .find(|f| f.name == "bound")
        .expect("bound is typed");
    let ExprKind::Ui(tree) = &bound.body.value.kind else {
        panic!("the body is a ui! tree");
    };
    let column = widget(&tree.nodes[0]);
    assert_eq!(props(column), [("width", false)]);
    assert!(column.props[0].reactive);
}

#[test]
fn static_styles_are_built_by_described_calls() {
    let program = program();
    let styled = program
        .fns
        .iter()
        .find(|f| f.name == "styled")
        .expect("styled is typed");
    let ExprKind::Ui(tree) = &styled.body.value.kind else {
        panic!("the body is a ui! tree");
    };
    let column = widget(&tree.nodes[0]);
    assert!(column.props.is_empty());
    let callees: Vec<&str> = column
        .build
        .iter()
        .map(|step| {
            let call = match &step.kind {
                ExprKind::Assign(_, call) => call,
                _ => step,
            };
            match &call.kind {
                ExprKind::Call {
                    callee: Callee::Native { item, .. },
                    ..
                } => match item {
                    CallableRef::Fn { item, .. } => item.name,
                    CallableRef::ComponentAttach(c) => c.name,
                    _ => panic!("not a construction step"),
                },
                _ => panic!("not a call"),
            }
        })
        .collect();
    assert_eq!(
        callees,
        ["spawn", "layout", "IgnoreHitTest", "finish_widget_static"]
    );
}

/// What typed code does not lower yet (an inline handler staging
/// commands) keeps the compose with the role lowering.
#[test]
fn undescribed_lowerings_stay_with_the_role_lowering() {
    let program = program();
    assert!(program.fns.iter().all(|f| f.name != "staging"));
}

/// A text widget's static text is typed: its `Text` is inserted through
/// the described construction step.
#[test]
fn a_text_widget_is_typed() {
    let program = program();
    assert!(program.fns.iter().any(|f| f.name == "text"));
}

/// An inline handler keeping more than four values (four parameters and
/// the binding of its arm) is typed: they go into a capture record.
#[test]
fn an_inline_handler_keeping_many_values_is_typed() {
    let program = program();
    assert!(program.fns.iter().any(|f| f.name == "binding"));
}

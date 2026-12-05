//! `#[compose]` functions the typed pipeline owns: the `ui!` tree resolves
//! each widget and prop through the API catalog and checks each value
//! against the prop's type.

use std::collections::BTreeMap;

use mircc::new_pipeline::{self, Input};
use miril::thir::{ExprKind, Lit, Program, UiNode, WidgetNode};
use mirui_schema::api::CallableRef;

const SOURCE: &str = r#"
#[model]
struct Counter {
    count: i32,
}

#[compose(export)]
fn card(on: bool, rank: i32, counter: model!(Counter)) -> Entity {
    ui! {
        Column (id: "card") {
            Text ("hello")
            Switch (on: on, visible: true)
            TabBar (count: 3, selected: 1)
        }
    }
}

#[compose]
fn bound(counter: model!(Counter)) {
    ui! { Text (text: $ format!("{}", counter.count)) }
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
    }
}

fn spawned(w: &WidgetNode) -> &'static str {
    match w.spawn.item {
        CallableRef::WidgetSpawn(d) => d.name,
        _ => panic!("not a widget spawn"),
    }
}

/// The prop names and whether each is the widget's own.
fn props(w: &WidgetNode) -> Vec<(&'static str, bool)> {
    w.props
        .iter()
        .map(|p| match p.apply.item {
            CallableRef::PropApply { prop, .. } => (prop.name, true),
            CallableRef::CommonPropApply(prop) => (prop.name, false),
            _ => panic!("not a prop apply"),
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
    assert_eq!(card.params.len(), 3);
    let ExprKind::Ui(tree) = &card.body.value.kind else {
        panic!("the body is a ui! tree");
    };
    assert_eq!(tree.nodes.len(), 1);
    let column = widget(&tree.nodes[0]);
    assert_eq!(spawned(column), "Column");
    assert_eq!(column.id.as_deref(), Some("card"));
    assert!(column.props.is_empty());
    let kids: Vec<&WidgetNode> = column.children.iter().map(widget).collect();
    assert_eq!(
        kids.iter().map(|w| spawned(w)).collect::<Vec<_>>(),
        ["Text", "Switch", "TabBar"]
    );
    // The positional argument sets the primary prop, a common one.
    assert_eq!(props(kids[0]), [("text", false)]);
    assert_eq!(props(kids[1]), [("on", true), ("visible", false)]);
    assert_eq!(props(kids[2]), [("count", true), ("selected", true)]);
    let ExprKind::Lit(Lit::Int(3)) = kids[2].props[0].value.kind else {
        panic!("count is the literal 3");
    };
    assert_eq!(kids[2].props[0].value.ty.to_string(), "u8");
}

#[test]
fn bound_values_stay_with_the_role_lowering() {
    let program = program();
    assert!(program.fns.iter().all(|f| f.name != "bound"));
}

use mirui::input::event::gesture::GestureEvent;
use mirui::{
    prelude::*,
    ui::{
        InteractionFeedback, UiScope, ViewRegistry,
        widgets::{Button, Checkbox, TabBar, TextEditing, TextInput},
    },
};

fn bare_app(
    width: u16,
    height: u16,
) -> App<mirui::surface::framebuf::FramebufSurface<mirui::app::HeadlessFlush>> {
    App::builder(mirui::surface::framebuf::FramebufSurface::headless(
        width, height,
    ))
    .without_default_systems()
    .without_clock()
    .build()
}

fn names(w: &mirui::ecs::World) -> Vec<&'static str> {
    w.resource::<ViewRegistry>()
        .unwrap()
        .iter()
        .map(|v| v.name())
        .collect()
}
struct Plain;
impl Component for Plain {}
fn generic<T: Component>(tree: &mut UiScope<'_>, t: T) -> Entity {
    tree.spawn(t)
}

#[test]
fn arbitrary_data_stays_plain() {
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let e = app.compose(root, |tree| generic(tree, Plain));
    assert!(app.world.has::<Plain>(e));
    assert_eq!(names(&app.world), ["Children", "Style"]);
}

#[test]
fn checkbox_receives_first_tap_for_all_paths() {
    for n in 0..4 {
        let mut app = App::headless(64, 40);
        let root = app.spawn_root().id();
        let target = app.compose(root, |cx| match n {
            0 => cx.spawn(Checkbox::build()),
            1 => generic(cx, Checkbox::default()),
            2 => ui! {Checkbox()},
            _ => cx.spawn((Plain, Checkbox::new())),
        });
        assert_eq!(names(&app.world), ["Children", "Style", "Checkbox"]);
        let tap = GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target,
        };
        assert!(!app.world.get::<Checkbox>(target).unwrap().checked);
        mirui::__macro_support::dispatch_entity_gesture(&mut app.world, &tap, 100).unwrap();
        assert!(app.world.get::<Checkbox>(target).unwrap().checked);
    }
}

#[test]
fn input_and_implicit_editor() {
    for n in 0..3 {
        let mut app = App::headless(64, 40);
        let root = app.spawn_root().id();
        let id = app.compose(root, |cx| match n {
            0 => ui! {TextInput()},
            1 => generic(cx, TextInput::new()),
            _ => cx.spawn(TextInput::build()),
        });
        assert_eq!(
            names(&app.world),
            ["Children", "Style", "TextInput", "TextEditing"]
        );
        assert!(app.world.has::<TextEditing>(id));
    }
}

#[test]
fn tab_bar_starts_indicator_without_tab_content() {
    let mut app = bare_app(64, 40);
    let root = app.spawn_root().id();
    let id = app.compose(root, |cx| cx.spawn(TabBar::build(3)));
    app.step();
    assert!(!app.world.has::<mirui::ui::widgets::TabContent>(id));
    assert_eq!(app.systems.iter().count(), 1);
    app.world.get_mut::<TabBar>(id).unwrap().selected = 2;
    for _ in 0..25 {
        app.step();
    }
    assert_eq!(
        app.world.get::<TabBar>(id).unwrap().indicator_offset,
        Fixed::from_int(2)
    );
}

#[mirui::view(component=Button,name="Button",priority=81)]
fn third_party() {}

#[mirui::view(component=Button,name="Button",priority=81)]
fn extra() {}

#[test]
fn same_foreign_component_same_view_name_different_declarations() {
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let id = app.compose(root, |cx| cx.spawn(third_party::bind(Button::default())));
    assert!(app.world.has::<InteractionFeedback>(id));
    app.compose(root, |cx| {
        cx.spawn(third_party::bind(Button::default()));
        cx.spawn(extra::bind(Button::default()));
    });
    assert_eq!(
        names(&app.world),
        ["Children", "Style", "Button", "Button", "Button"]
    );
}

fn mixed(reversed: bool) -> Vec<u8> {
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    if reversed {
        let id = app.world.spawn_empty();
        mirui::ui::view::insert_component(&mut app.world, id, Checkbox::default());
        app.world.despawn(id);
    }
    app.compose(
        root,
        |cx| ui! {Button(width:64,height:40) [Checkbox{checked:true,..Checkbox::default()}]},
    );
    let image = app.snapshot().unwrap().unwrap();
    image.pixels().unwrap().unwrap().bytes().to_vec()
}

#[test]
fn paint_ties_survive_different_first_use() {
    let a = mixed(false);
    let b = mixed(true);
    assert_eq!(a.len(), 64 * 40 * 4);
    assert_eq!(a.iter().zip(b).filter(|(x, y)| **x != *y).count(), 0);
}

#[test]
fn typed_recipe_uses_no_extra_payload() {
    let r = third_party::bind(Button::default());
    assert_eq!(std::mem::size_of_val(&r), std::mem::size_of::<Button>());
}

#[test]
fn generic_page_data_alone_is_outside_the_catalog() {
    use mirui::ui::widgets::PageView;
    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let e = app.compose(root, |tree| generic(tree, PageView::new(1u8)));
    assert!(app.world.has::<PageView<u8>>(e));
    assert_eq!(names(&app.world), ["Children", "Style"]);
}

#[test]
fn explicitly_installed_view_keeps_its_replacement_systems() {
    let mut app = bare_app(64, 40);
    app.with_widget(
        mirui::ui::widgets::tab_pages::view().with_systems([] as [mirui::ecs::System; 0]),
    );
    let root = app.spawn_root().id();
    app.compose(root, |cx| cx.spawn(TabBar::build(2)));
    app.step();
    assert_eq!(
        names(&app.world)
            .iter()
            .filter(|&&n| n == "TabPages")
            .count(),
        1
    );
    assert_eq!(app.systems.iter().count(), 0);
}

#[test]
fn an_editor_first_used_in_a_dynamic_branch_attaches_before_the_first_paint() {
    let mut app = bare_app(128, 64);
    let root = app.spawn_root().id();
    let visible = mirui::core::reactive::Signal::new(None::<i32>);
    let read = visible.clone();
    app.compose(root, move |cx| {
        ui! {
            Column () {
                match ${ read.get() } {
                    Some (width) => {
                        TextInput(id: "editor", width: width, height: 32)
                    }
                    None => {}
                }
            }
        }
    });
    app.render().unwrap();
    assert!(!names(&app.world).contains(&"TextInput"));
    for _ in 0..2 {
        visible.set(Some(96));
        app.render().unwrap();
        let editor = app.world.find_by_id("editor").unwrap();
        assert!(app.world.has::<TextEditing>(editor));
        assert!(app.world.has::<mirui::ui::ComputedRect>(editor));
        app.step();
        assert_eq!(app.systems.iter().count(), 2);
        visible.set(None);
        app.step();
    }
    for name in ["TextInput", "TextEditing"] {
        assert_eq!(names(&app.world).iter().filter(|&&n| n == name).count(), 1);
    }
}

#[test]
fn repeated_default_setup_preserves_the_schedule_before_and_after_scrolling() {
    use mirui::input::event::scroll::ScrollOffset;

    let mut app = bare_app(64, 40);
    let root = app.spawn_root().id();
    app.enable_default_systems();
    for scrolling in [false, true] {
        if scrolling {
            app.compose(root, |cx| cx.spawn(ScrollOffset::default()));
            app.step();
        }
        let before: Vec<_> = app.systems.iter().map(|s| s.name).collect();
        assert!(!before.is_empty());
        app.enable_default_systems();
        let after: Vec<_> = app.systems.iter().map(|s| s.name).collect();
        assert_eq!(after, before);
    }
}

#[test]
fn scrolling_installs_on_first_use_in_either_order_with_defaults() {
    use mirui::input::event::scroll::{
        ScrollDragState, ScrollMotion, ScrollOffset, scroll_inertia_system,
    };
    let inertia = scroll_inertia_system::system().name;
    for defaults_first in [false, true] {
        let mut app = bare_app(64, 40);
        let root = app.spawn_root().id();
        if defaults_first {
            app.enable_default_systems();
        }
        app.compose(root, |cx| cx.spawn(Button::build()));
        app.step();
        assert!(app.world.resource::<ScrollDragState>().is_none());
        assert!(app.world.resource::<ScrollMotion>().is_none());
        assert!(app.systems.iter().all(|s| s.name != inertia));

        let id = app.compose(root, |cx| cx.spawn(ScrollOffset::default()));
        assert!(app.world.resource::<ScrollMotion>().is_some());
        app.world
            .resource_mut::<ScrollDragState>()
            .unwrap()
            .last_resolved_target = Some(id);
        if !defaults_first {
            assert!(app.systems.iter().all(|s| s.name != inertia));
            app.enable_default_systems();
        }
        app.compose(root, |cx| ui! { View () [ScrollOffset::default()] });
        assert_eq!(
            app.world
                .resource::<ScrollDragState>()
                .unwrap()
                .last_resolved_target,
            Some(id)
        );
        app.step();
        assert_eq!(app.systems.iter().filter(|s| s.name == inertia).count(), 1);
    }
}

#[test]
fn explicit_scroll_view_keeps_its_resources_when_systems_are_replaced() {
    use mirui::input::event::scroll::{self, ScrollDragState, ScrollMotion, scroll_inertia_system};
    let mut app = bare_app(64, 40);
    let root = app.spawn_root().id();
    let mut drag = ScrollDragState::default();
    drag.last_resolved_target = Some(root);
    app.add_resource(drag);
    app.with_widget(scroll::view().with_systems([] as [mirui::ecs::System; 0]));
    assert_eq!(
        app.world
            .resource::<ScrollDragState>()
            .unwrap()
            .last_resolved_target,
        Some(root)
    );
    assert!(app.world.resource::<ScrollMotion>().is_some());
    assert_eq!(app.systems.iter().count(), 0);
    app.enable_default_systems();
    app.with_widget(scroll::view().with_systems([] as [mirui::ecs::System; 0]));
    let name = scroll_inertia_system::system().name;
    assert_eq!(app.systems.iter().filter(|s| s.name == name).count(), 1);
}

#[test]
fn an_initially_hidden_list_installs_scrolling_before_the_first_snapshot() {
    use mirui::input::event::scroll::{ScrollDragState, ScrollMotion, scroll_inertia_system};

    let mut app = App::headless(64, 40);
    let root = app.spawn_root().id();
    let visible = mirui::core::reactive::Signal::new(None::<i32>);
    let read = visible.clone();
    app.compose(root, move |cx| {
        ui! {
            Column () {
                match ${ read.get() } {
                    Some (width) => { LazyList (width: width, height: 30, items: 0_u32, item_extent: 10) }
                    None => {}
                }
            }
        }
    });
    app.render().unwrap();
    assert!(app.world.resource::<ScrollMotion>().is_none());
    for _ in 0..2 {
        visible.set(Some(60));
        app.snapshot().unwrap();
        assert!(app.world.resource::<ScrollMotion>().is_some());
        assert!(app.world.resource::<ScrollDragState>().is_some());
        app.tick();
        let name = scroll_inertia_system::system().name;
        assert_eq!(app.systems.iter().filter(|s| s.name == name).count(), 1);
        visible.set(None);
        app.step();
    }
}

#[test]
fn an_unconfigured_input_builder_keeps_an_explicit_editor_in_either_order() {
    use mirui::ui::widgets::{TextDocument, TextSelection};
    let mut app = App::headless(80, 48);
    let root = app.spawn_root().id();
    let document = app.add_model(TextDocument::new()).finish();
    document.set_text("shared").unwrap();
    let selection = TextSelection {
        anchor: 1,
        cursor: 4,
    };
    let make_editor = || {
        let mut editor = TextEditing::new(document.clone())
            .with_preedit_capacity(97)
            .unwrap();
        editor.set_selection(selection).unwrap();
        editor
    };
    let nodes = app.compose(root, |cx| {
        [
            cx.spawn((make_editor(), TextInput::build())),
            cx.spawn((TextInput::build(), make_editor())),
            ui! { TextInput () [make_editor()] },
        ]
    });
    for node in nodes {
        let editor = app.world.get::<TextEditing>(node).unwrap();
        assert_eq!(editor.selection(), selection);
        assert_eq!(editor.preedit_capacity(), 97);
        editor.read(|text| assert_eq!(text, "shared"));
    }
    document.set_text("updated").unwrap();
    for node in nodes {
        app.world
            .get::<TextEditing>(node)
            .unwrap()
            .read(|text| assert_eq!(text, "updated"));
    }
}

#[test]
fn only_the_editing_view_is_needed_for_editor_behavior_and_explicit_limits_survive() {
    use mirui::input::event::focus::Focusable;
    let mut app = App::headless(80, 48);
    let root = app.spawn_root().id();
    let explicit = app.compose(root, |cx| {
        [
            cx.spawn(
                TextInput::build()
                    .capacity(85)
                    .unwrap()
                    .preedit_capacity(104)
                    .unwrap(),
            ),
            ui! { TextInput (capacity: 85, preedit_capacity: 104) },
        ]
    });
    for node in explicit {
        let editor = app.world.get::<TextEditing>(node).unwrap();
        assert_eq!(editor.capacity(), Some(85));
        assert_eq!(editor.preedit_capacity(), 104);
        assert!(app.world.has::<Focusable>(node));
    }
    let builtin = mirui::ui::widgets::builtin::spawn_text_input(&mut app.world, root);
    assert!(app.world.has::<TextEditing>(builtin));
    assert!(app.world.has::<Focusable>(builtin));
    app.compose(root, |cx| {
        cx.detach::<TextEditing>(builtin).unwrap();
    });
    app.step();
    assert!(!app.world.has::<TextEditing>(builtin));
    app.compose(root, |cx| cx.attach(builtin, TextInput::default()));
    assert!(app.world.has::<TextEditing>(builtin));
}

//! Widget defaults and values implied by attributes match native builds.

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::World;
use mirui::input::event::scroll::{ScrollConfig, ScrollOffset};
use mirui::types::{Dimension, Fixed};
use mirui::ui::layout::{FlexDirection, Position};
use mirui::ui::widgets::{
    Button, Checkbox, ProgressBar, Slider, Switch, TabBar, Text, TextInput, WidgetTransform,
};
use mirui::ui::{IgnoreHitTest, Style};
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[allow(unused)]
#[path = "fixtures/resolve_parity.rs"]
mod native;

const NAMES: &[&str] = &[
    "root",
    "view",
    "row",
    "stack",
    "column_as_row",
    "scroll",
    "scroll_authored",
    "spacer",
    "spacer_tapped",
    "spacer_key",
    "explicit_ignore",
    "left",
    "top_with_class",
    "bound_left_with_class",
    "relative",
    "bordered",
    "bordered_width",
    "bordered_pair",
    "bordered_class",
    "bordered_preset",
];

fn state(world: &World, name: &str) -> String {
    let widget = world.find_by_id(name).unwrap();
    let style = world.get::<Style>(widget).unwrap();
    format!(
        "{name}: {:?} clip={} border={:?}/{:?} scroll={:?}/{:?} hit_transparent={}",
        style.layout,
        style.clip_children,
        style.border_color,
        style.border_width,
        world.get::<ScrollOffset>(widget).is_some(),
        world
            .get::<ScrollConfig>(widget)
            .map(|config| config.elastic),
        world.has::<IgnoreHitTest>(widget),
    )
}

fn text_and_button(world: &World) -> String {
    let widget = |name| world.find_by_id(name).unwrap();
    let text = |name| {
        let text = world.get::<Text>(widget(name)).unwrap();
        (
            text.resolve(world.resource()).to_string(),
            text.paragraph().clone(),
        )
    };
    let key = world.get::<Button>(widget("key")).unwrap();
    let shorthands = world.get::<Style>(widget("shorthands")).unwrap();
    format!(
        "{:?} {:?} {:?} / {:?} {:?} {:?} / {:?} {:?}",
        text("caption"),
        text("key"),
        text("bound_key"),
        key.normal_color,
        key.pressed_color,
        key.pressed_text_color,
        shorthands.layout,
        world
            .get::<WidgetTransform>(widget("shorthands"))
            .map(|moved| moved.0),
    )
}

fn text_inputs(world: &World) -> Vec<String> {
    [
        "input_default",
        "input_styled",
        "input_zero_lines",
        "input_const_lines",
        "input_params",
    ]
    .map(|name| {
        let input = world
            .get::<TextInput>(world.find_by_id(name).unwrap())
            .unwrap();
        format!(
            "{name}: {} {:?} {:?} {:?}",
            input.lines, input.placeholder_color, input.cursor_color, input.focus_border_color
        )
    })
    .to_vec()
}

fn properties(world: &World) -> String {
    let widget = |name| world.find_by_id(name).unwrap();
    let slider = world.get::<Slider>(widget("slider")).unwrap();
    let switch = world.get::<Switch>(widget("switch")).unwrap();
    let checkbox = world.get::<Checkbox>(widget("checkbox")).unwrap();
    let progress = world.get::<ProgressBar>(widget("progress")).unwrap();
    let tabs = world.get::<TabBar>(widget("tabs")).unwrap();
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} / {:?} {:?} {:?} / {:?} {:?} {:?} / {:?} / {:?} {:?} {:?} {:?} / {:?}",
        slider.value,
        slider.min,
        slider.max,
        slider.track_color,
        slider.fill_color,
        slider.thumb_color,
        switch.on,
        switch.on_color,
        switch.off_color,
        checkbox.checked,
        checkbox.checked_color,
        checkbox.unchecked_color,
        progress.value,
        tabs.selected,
        tabs.count,
        tabs.indicator_color,
        tabs.indicator_height,
        world
            .get::<WidgetTransform>(widget("moved"))
            .map(|moved| moved.0),
    )
}

#[test]
fn widgets_start_in_the_same_state_in_both_builds() {
    let source = include_str!("fixtures/resolve_parity.rs");
    let compiled = Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();

    let mut aot = App::headless(320, 480);
    aot.with_default_widgets().with_default_systems();
    aot.install(native::setup);
    let root = aot.spawn_root().id();
    aot.compose(root, native::panel());

    let mut vm = App::headless(320, 480);
    vm.with_default_widgets().with_default_systems();
    let id = vm.load_module(&module).unwrap().id();
    vm.install_module((id, "setup")).unwrap();
    let root = vm.spawn_root().id();
    VmRuntime::mount(&mut vm.world, root, id, "panel", &[]).unwrap();

    for _ in 0..2 {
        aot.step();
        vm.step();
    }
    for name in NAMES {
        assert_eq!(state(&vm.world, name), state(&aot.world, name));
    }
    assert_eq!(properties(&vm.world), properties(&aot.world));
    assert_eq!(text_and_button(&vm.world), text_and_button(&aot.world));
    assert_eq!(text_inputs(&vm.world), text_inputs(&aot.world));

    let widget = |name| aot.world.find_by_id(name).unwrap();
    let style = |name| aot.world.get::<Style>(widget(name)).unwrap();
    assert_eq!(style("scroll").layout.direction, FlexDirection::Column);
    assert_eq!(style("scroll").layout.grow, Fixed::ONE);
    assert_eq!(style("scroll").layout.min_height, Dimension::ZERO);
    assert!(style("scroll").clip_children);
    assert!(!style("scroll_authored").clip_children);
    assert!(aot.world.has::<IgnoreHitTest>(widget("spacer")));
    assert!(!aot.world.has::<IgnoreHitTest>(widget("spacer_tapped")));
    assert!(!aot.world.has::<IgnoreHitTest>(widget("spacer_key")));
    assert!(aot.world.has::<IgnoreHitTest>(widget("explicit_ignore")));
    for name in ["left", "top_with_class", "bound_left_with_class"] {
        assert_eq!(style(name).layout.position, Position::Absolute, "{name}");
    }
    assert_eq!(style("relative").layout.position, Position::Flex);
    for (name, width) in [
        ("bordered", 1),
        ("bordered_width", 3),
        ("bordered_pair", 2),
        ("bordered_class", 5),
        ("bordered_preset", 4),
    ] {
        assert_eq!(style(name).border_width, Fixed::from_int(width), "{name}");
    }
}

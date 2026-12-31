use std::any::TypeId;
use std::collections::BTreeSet;
use std::fmt::Write;

use miril::ui::{UiNodeIr, parse_ui};
use mirui::anim::Transition;
use mirui_schema::{
    anim::{ANIM_SLOTS, AnimSlot, AnimTransitionSpec},
    binding::{BUILTIN_BINDING_ROLES, BindingRole},
    color::{BUILTIN_COLOR_TOKENS, ColorTokenId, color_token_by_name},
    ease::{BUILTIN_EASES, EaseId, ease_by_name},
    ecs::{BUILTIN_ECS_COMPS, BUILTIN_ECS_RESOURCES, BuiltinCompId, BuiltinResId},
    enchant::{BUILTIN_ENCHANTS, EnchantId},
    event::{BUILTIN_EVENTS, EventId},
    key::PhysicalKey,
    prop::{BUILTIN_PROPS, PropId},
    style::{STYLE_FIELDS, StyleFieldId},
    widget::{BUILTIN_WIDGETS, WidgetId},
};
use mirvm::VmRuntime;
use quote::{format_ident, quote};

#[test]
fn schema_preserves_wire_fingerprint() {
    assert_eq!(
        mirui_schema::schema_abi_fingerprint(),
        0x9b22_5add_5d34_c1b7
    );
}

fn assert_table<'a>(count: usize, entries: impl IntoIterator<Item = (usize, &'a str)>) {
    let mut seen = BTreeSet::new();
    for (index, (raw, name)) in entries.into_iter().enumerate() {
        assert_eq!(raw, index, "{name}");
        assert!(seen.insert(name), "duplicate schema name {name}");
    }
    assert_eq!(seen.len(), count);
}

#[test]
fn ids_are_contiguous_and_names_unique() {
    macro_rules! check_table {
        ($id:ident, $decode:ident, $table:expr, $row:pat => ($raw:expr, $name:expr)) => {{
            assert_table(
                $id::COUNT,
                $table.iter().map(|$row| {
                    let raw = $raw as usize;
                    assert_eq!(
                        $id::$decode(raw.try_into().unwrap()).map(|id| id as usize),
                        Some(raw)
                    );
                    (raw, $name)
                }),
            );
            assert_eq!($id::$decode($id::COUNT.try_into().unwrap()), None);
        }};
    }
    check_table!(WidgetId, from_u16, BUILTIN_WIDGETS, row => (row.id, row.name));
    check_table!(EnchantId, from_u16, BUILTIN_ENCHANTS, row => (row.id, row.name));
    check_table!(EventId, from_u16, BUILTIN_EVENTS, row => (row.id, row.name));
    check_table!(PropId, from_u16, BUILTIN_PROPS, row => (row.id, row.rust_name));
    check_table!(StyleFieldId, from_u8, STYLE_FIELDS, row => (row.id, row.key));
    check_table!(AnimSlot, from_u8, ANIM_SLOTS, &(id, name, _) => (id, name));
    check_table!(EaseId, from_u8, BUILTIN_EASES, &(id, name) => (id, name));
    check_table!(ColorTokenId, from_u16, BUILTIN_COLOR_TOKENS, &(id, name) => (id, name));
    check_table!(BindingRole, from_u8, BUILTIN_BINDING_ROLES, &(id, name) => (id, name));
    check_table!(BuiltinCompId, from_u16, BUILTIN_ECS_COMPS, row => (row.id, row.name));
    check_table!(BuiltinResId, from_u16, BUILTIN_ECS_RESOURCES, &(id, name) => (id, name));
}

#[test]
fn ecs_component_ids_map_to_core_types_and_fields() {
    use mirui::{
        anim::TransformState,
        input::event::{InputBlocked, focus::Focusable, scroll::ScrollOffset},
        ui::{self, dirty::Dirty, widgets::*},
    };
    use mirvm::runtime::component_type_id;

    let mut types = BTreeSet::new();
    for desc in BUILTIN_ECS_COMPS {
        let id = desc.id;
        assert_eq!(BuiltinCompId::named(desc.name), Some(id));
        assert_eq!(BuiltinCompId::from_wire(id.wire()), Some(id));
        assert_eq!(BuiltinCompId::from_wire(id as u16), None);
        assert_eq!(id.name(), desc.name);
        assert!(types.insert(component_type_id(id)));
        let (ty, count) = match id {
            BuiltinCompId::Style => (TypeId::of::<ui::Style>(), 22),
            BuiltinCompId::TransformState => (TypeId::of::<TransformState>(), 5),
            BuiltinCompId::NodeOpacity => (TypeId::of::<ui::NodeOpacity>(), 1),
            BuiltinCompId::Outline => (TypeId::of::<ui::Outline>(), 2),
            BuiltinCompId::AspectRatio => (TypeId::of::<ui::AspectRatio>(), 1),
            BuiltinCompId::OffscreenRender => (TypeId::of::<ui::OffscreenRender>(), 1),
            BuiltinCompId::ComputedRect => (TypeId::of::<ui::ComputedRect>(), 4),
            BuiltinCompId::Text => (TypeId::of::<Text>(), 1),
            BuiltinCompId::InteractionState => (TypeId::of::<ui::InteractionState>(), 1),
            BuiltinCompId::UserState => (TypeId::of::<ui::UserState>(), 1),
            BuiltinCompId::Hidden => (TypeId::of::<ui::Hidden>(), 0),
            BuiltinCompId::IgnoreHitTest => (TypeId::of::<ui::IgnoreHitTest>(), 0),
            BuiltinCompId::HitTarget => (TypeId::of::<ui::HitTarget>(), 0),
            BuiltinCompId::Focusable => (TypeId::of::<Focusable>(), 0),
            BuiltinCompId::InteractionFeedback => (TypeId::of::<ui::InteractionFeedback>(), 0),
            BuiltinCompId::InputBlocked => (TypeId::of::<InputBlocked>(), 0),
            BuiltinCompId::DropShadow => (TypeId::of::<DropShadow>(), 5),
            BuiltinCompId::DropGlow => (TypeId::of::<DropGlow>(), 3),
            BuiltinCompId::BackgroundBlur => (TypeId::of::<BackgroundBlur>(), 2),
            BuiltinCompId::FollowBounds => (TypeId::of::<FollowBounds>(), 4),
            BuiltinCompId::WidgetTransform => (TypeId::of::<WidgetTransform>(), 1),
            BuiltinCompId::WidgetTransform3D => (TypeId::of::<WidgetTransform3D>(), 1),
            BuiltinCompId::TransformOrigin => (TypeId::of::<TransformOrigin>(), 2),
            BuiltinCompId::ScrollOffset => (TypeId::of::<ScrollOffset>(), 2),
            BuiltinCompId::TabBar => (TypeId::of::<TabBar>(), 2),
            BuiltinCompId::Canvas => (TypeId::of::<Canvas>(), 0),
            BuiltinCompId::Parent => (TypeId::of::<ui::Parent>(), 1),
            BuiltinCompId::Dirty => (TypeId::of::<Dirty>(), 0),
            BuiltinCompId::TextEditing => (TypeId::of::<text_editing::TextEditing>(), 0),
        };
        assert_eq!(component_type_id(id), ty, "{}", id.name());
        assert_eq!(id.fields(), desc.fields);
        assert_eq!(id.fields().len(), count, "{}", id.name());
        let names: BTreeSet<_> = id.fields().iter().map(|field| field.name).collect();
        assert_eq!(names.len(), count, "{}", id.name());
    }
}

#[test]
fn ecs_resource_ids_match_schema_names() {
    for &(id, name) in BUILTIN_ECS_RESOURCES {
        assert_eq!(BuiltinResId::named(name), Some(id));
        assert_eq!(id.name(), name);
    }
}

#[test]
fn vm_registers_each_builtin() {
    use mirui::api::NativeApi;
    use mirui_schema::api::ApiCatalog;

    let rt = VmRuntime::new();
    let natives = rt.registry.natives();
    let api = mirui::api::Mirui::description();

    for desc in BUILTIN_WIDGETS {
        assert!(
            natives.find_widget("mirui", desc.name).is_some(),
            "{}",
            desc.name
        );
    }
    for desc in BUILTIN_ENCHANTS {
        assert!(
            api.components.iter().any(|c| c.name == desc.name),
            "{}",
            desc.name
        );
        assert!(
            !(desc.run_before_props && desc.supports_id_ref),
            "{}",
            desc.name
        );
    }
    for desc in BUILTIN_EVENTS {
        let described_names: &[&str] = match desc.id {
            EventId::SingleTap | EventId::DoubleTap => &["Tap"],
            EventId::Quitting => &["Quit"],
            EventId::ValueChanged => &["SliderValueChanged", "ProgressBarValueChanged"],
            EventId::Toggled => &["SwitchToggled", "CheckboxToggled"],
            EventId::Submitted => &["TextEditingSubmitted"],
            EventId::TextChanged => &["TextEditingChanged", "CodeEditorChanged"],
            EventId::CursorMoved => &["CodeEditorCursorMoved"],
            EventId::SelectionChanged => &["TabBarSelectionChanged", "ListSelectionChanged"],
            EventId::ActiveChanged => &["ListActiveChanged"],
            EventId::Activated => &["ListActivated"],
            EventId::SortChanged => &["TableSortChanged"],
            EventId::Dismissed => &["PopoverDismissed"],
            EventId::RatioChanged => &["SplitPaneRatioChanged"],
            EventId::DragStarted => &["SliderDragStarted"],
            EventId::DragEnded => &["SliderDragEnded"],
            // Generic `PageView<Route>` / `NavigationStack<Route>` page factory is
            // bound directly by `VmRuntime` via `EventId::CreatePage`.
            EventId::CreatePage => continue,
            _ => &[desc.name],
        };
        for &name in described_names {
            assert!(
                api.events.iter().any(|e| e.name == name),
                "{} -> {name}",
                desc.name
            );
        }
    }
}

#[test]
fn easing_and_theme_names_match_core() {
    for &(id, name) in BUILTIN_EASES {
        assert_eq!(ease_by_name(name), Some(id));
        let spec = AnimTransitionSpec {
            kind_or_ease: id as u8,
            pad: 0,
            duration_ms: 123,
            param_raw: 0,
        };
        let transition =
            Transition::try_from(spec).unwrap_or_else(|_| panic!("missing core easing {name}"));
        assert_eq!(AnimTransitionSpec::try_from(transition), Ok(spec), "{name}");
    }
    for &(id, name) in BUILTIN_COLOR_TOKENS {
        assert_eq!(color_token_by_name(name), Some(id));
        let token = mirui::ui::ColorToken::from(id);
        assert_eq!(format!("{token:?}"), name);
    }
}

#[test]
fn every_builtin_theme_token_reaches_the_style() {
    use mirui::app::App;
    use mirui::ui::{ColorToken, ThemedColor};
    use mirvm::{MirvmAppExt, VmRuntime};

    let mut source = String::from("#[compose(export)] pub fn palette() { ui! { Column {\n");
    for &(_, name) in BUILTIN_COLOR_TOKENS {
        writeln!(source, "View(bg_color: ColorToken::{name})").unwrap();
    }
    source.push_str("} } }");

    let output = mircc::Compiler::new().compile_str(&source).unwrap();
    let module = mirvm::Module::from_mrvm(output.mrvm_bytes).unwrap();
    let mut app = App::headless(32, 32);
    let root = app.spawn_root().id();
    let id = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, id, "palette", &[]).unwrap();
    let column = app.world.get::<mirui::ui::Children>(root).unwrap().0[0];
    let views = app
        .world
        .get::<mirui::ui::Children>(column)
        .unwrap()
        .0
        .clone();
    assert_eq!(views.len(), BUILTIN_COLOR_TOKENS.len());
    for (&(id, name), view) in BUILTIN_COLOR_TOKENS.iter().zip(views) {
        let style = app.world.get::<mirui::ui::Style>(view).unwrap();
        assert_eq!(
            style.bg_color,
            Some(ThemedColor::Token(ColorToken::from(id))),
            "ColorToken::{name}"
        );
    }
}

#[test]
fn compiler_accepts_every_physical_key() {
    let source: String = PhysicalKey::NAMES
        .iter()
        .map(|name| {
            format!(
                "const {}_KEY: PhysicalKey = PhysicalKey::{name};\n",
                name.to_uppercase()
            )
        })
        .collect();
    mircc::Compiler::new().compile_str(&source).unwrap();
}

#[test]
fn compiler_accepts_every_easing_constant() {
    for &(_, name) in BUILTIN_EASES {
        let constant = name.strip_prefix("ease_").unwrap_or(name).to_uppercase();
        let source = format!(
            "use mirui::anim::ease;\nconst T: Transition = Transition::tween(100, &ease::{constant});"
        );
        mircc::Compiler::new()
            .compile_str(&source)
            .unwrap_or_else(|err| panic!("{constant}: {err}"));
    }
}

#[test]
fn ir_recognizes_every_widget_and_event() {
    for desc in BUILTIN_WIDGETS {
        let name = format_ident!("{}", desc.name);
        let args = desc.required_input().map(|key| {
            let key = format_ident!("{key}");
            quote!(#key: id(target))
        });
        let tree = parse_ui(quote!(#name(#args))).unwrap_or_else(|err| panic!("{name}: {err}"));
        let [UiNodeIr::Widget(widget)] = &tree.nodes[..] else {
            panic!("expected one widget for {name}");
        };
        assert_eq!(widget.widget_id, Some(desc.id));
    }
    for desc in BUILTIN_EVENTS {
        // Wire names that differ from the native selector. `SingleTap` is `Tap(1)`
        // and `DoubleTap` is `Tap(2)`.
        let (spelling, expected) = match desc.name {
            "SingleTap" | "DoubleTap" => (desc.name, None),
            "Quitting" => ("Quit", Some(desc.id)),
            "TextChanged" => ("Changed", Some(desc.id)),
            name => (name, Some(desc.id)),
        };
        let name = format_ident!("{}", spelling);
        let tree = parse_ui(quote!(View on #name {})).unwrap_or_else(|err| panic!("{name}: {err}"));
        let [UiNodeIr::Widget(widget)] = &tree.nodes[..] else {
            panic!("expected one widget for {name}");
        };
        assert_eq!(widget.events.len(), 1, "{name}");
        assert_eq!(widget.events[0].event_id, expected, "{name}");
    }
}

#[test]
fn style_field_bits_match_miril_style_bits() {
    use mirui::ui::style::StyleField;

    let pairs: &[(&str, StyleField)] = &[
        ("bg_color", StyleField::bg_color),
        ("border_color", StyleField::border_color),
        ("border_width", StyleField::border_width),
        ("border_radius", StyleField::border_radius),
        ("text_color", StyleField::text_color),
        ("font", StyleField::font_stack),
        ("font_size", StyleField::font_size),
        ("clip_children", StyleField::clip_children),
        ("direction", StyleField::direction),
        ("wrap", StyleField::wrap),
        ("justify", StyleField::justify),
        ("align", StyleField::align),
        ("align_self", StyleField::align_self),
        ("padding", StyleField::padding),
        ("row_gap", StyleField::row_gap),
        ("column_gap", StyleField::column_gap),
        ("width", StyleField::width),
        ("min_width", StyleField::min_width),
        ("max_width", StyleField::max_width),
        ("height", StyleField::height),
        ("min_height", StyleField::min_height),
        ("max_height", StyleField::max_height),
        ("grow", StyleField::grow),
        ("shrink", StyleField::shrink),
        ("position", StyleField::position),
        ("left", StyleField::left),
        ("right", StyleField::right),
        ("top", StyleField::top),
        ("bottom", StyleField::bottom),
        ("paragraph", StyleField::paragraph),
        ("normal_color", StyleField::normal_color),
        ("pressed_color", StyleField::pressed_color),
        ("pressed_text_color", StyleField::pressed_text_color),
        ("translate_x", StyleField::translate_x),
        ("translate_y", StyleField::translate_y),
        ("scale_x", StyleField::scale_x),
        ("scale_y", StyleField::scale_y),
        ("rotate_deg", StyleField::rotate_deg),
        ("origin", StyleField::origin),
        ("opacity", StyleField::opacity),
        ("outline_color", StyleField::outline_color),
        ("outline_width", StyleField::outline_width),
        ("aspect_ratio", StyleField::aspect_ratio),
    ];
    assert_eq!(
        pairs.len(),
        StyleField::aspect_ratio as usize + 1,
        "every StyleField variant must be checked"
    );
    let mut union = 0u64;
    for &(name, field) in pairs {
        let bit = miril::resolve::style_bits(name);
        assert_eq!(bit, field.bit(), "bit mismatch for `{name}`");
        assert_eq!(union & bit, 0, "duplicate bit for `{name}`");
        union |= bit;
    }
    assert_eq!(
        miril::resolve::style_bits("outline"),
        StyleField::outline_color.bit() | StyleField::outline_width.bit()
    );
    assert_eq!(
        miril::resolve::style_bits("inset"),
        StyleField::left.bit()
            | StyleField::right.bit()
            | StyleField::top.bit()
            | StyleField::bottom.bit()
    );
    assert_eq!(core::mem::size_of::<mirui::ui::Widget>(), 13);
    assert_eq!(core::mem::size_of::<mirui::ui::layout::LayoutStyle>(), 144);
}

#[test]
fn outline_authoring_works_in_dynamic_modules() {
    use mirui::app::App;
    use mirui::types::Fixed;
    use mirui::ui::{ColorToken, Outline, ThemedColor};
    use mirvm::{MirvmAppExt, VmRuntime};

    let source = r#"
        use mirui::core::reactive::Signal;
        use mirui::ui::{ColorToken, StylePreset};
        const RING: StylePreset = style! {
            outline: (ColorToken::Primary, 2)
        };
        #[compose(export)]
        pub fn outlined() {
            let active = Signal::new(true);
            ui! {
                Column {
                    View(outline: (ColorToken::Primary, 2))
                    View(style: RING)
                    View(
                        outline_color: ${ if active.get() { ColorToken::Secondary } else { ColorToken::Outline } },
                        outline_width: ${ if active.get() { 3 } else { 0 } }
                    )
                }
            }
        }
    "#;

    let output = mircc::Compiler::new().compile_str(source).unwrap();
    let module = mirvm::Module::from_mrvm(output.mrvm_bytes).unwrap();
    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let id = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, id, "outlined", &[]).unwrap();

    let column = app.world.get::<mirui::ui::Children>(root).unwrap().0[0];
    let views = app
        .world
        .get::<mirui::ui::Children>(column)
        .unwrap()
        .0
        .clone();
    assert_eq!(views.len(), 3);
    assert_eq!(
        app.world.get::<Outline>(views[0]),
        Some(&Outline::new(ColorToken::Primary, 2))
    );
    assert_eq!(
        app.world.get::<Outline>(views[1]),
        Some(&Outline::new(ColorToken::Primary, 2))
    );
    assert_eq!(
        app.world.get::<Outline>(views[2]),
        Some(&Outline {
            color: Some(ThemedColor::Token(ColorToken::Secondary)),
            width: Fixed::from_int(3),
        })
    );
}

#[test]
fn cross_backend_widgets_compile_and_mount_in_dynamic_modules() {
    use mirui::app::App;
    use mirui::ui::widgets::{
        CodeEditor, Divider, HelpBar, Scrollbar, ScrollbarVisibility, Spinner, SplitPane, Table,
        TextInput, TreeGuides,
    };
    use mirvm::{MirvmAppExt, VmRuntime};

    let source = r#"
        use mirui::core::reactive::Signal;
        use mirui::ui::widgets::{Scrollbar, ScrollbarVisibility};
        #[compose(export)]
        pub fn workbench() {
            let always = Signal::new(true);
            ui! {
                Column (width: 120, height: 120) {
                    Spinner ()
                    Divider ()
                    SplitPane (width: 100, height: 40) {
                        View ()
                        View ()
                    }
                    Table (width: 100, height: 30)
                    TreeGuides ()
                    TextInput (width: 80, lines: 1, max_rows: 4)
                    Scroll (
                        width: 80,
                        height: 20,
                        scrollbar_visibility: ${
                            if always.get() {
                                ScrollbarVisibility::Always
                            } else {
                                ScrollbarVisibility::Hidden
                            }
                        },
                    ) [Scrollbar::default()] {
                        View (width: 40, height: 40)
                    }
                    HelpBar ()
                    CodeEditor (width: 100, height: 30)
                }
            }
        }
    "#;

    let output = mircc::Compiler::new().compile_str(source).unwrap();
    let module = mirvm::Module::from_mrvm(output.mrvm_bytes).unwrap();
    let mut app = App::headless(160, 160);
    let root = app.spawn_root().id();
    let id = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, id, "workbench", &[]).unwrap();
    app.render().unwrap();

    let column = app.world.get::<mirui::ui::Children>(root).unwrap().0[0];
    let kids = app
        .world
        .get::<mirui::ui::Children>(column)
        .unwrap()
        .0
        .clone();
    assert_eq!(kids.len(), 9);
    assert!(app.world.has::<Spinner>(kids[0]));
    assert!(app.world.has::<Divider>(kids[1]));
    assert!(app.world.has::<SplitPane>(kids[2]));
    assert!(app.world.has::<Table>(kids[3]));
    assert!(app.world.has::<TreeGuides>(kids[4]));
    let input = app.world.get::<TextInput>(kids[5]).unwrap();
    assert_eq!(input.lines, 1);
    assert_eq!(input.max_rows, 4);
    assert_eq!(
        app.world.get::<Scrollbar>(kids[6]).unwrap().visibility,
        ScrollbarVisibility::Always
    );
    assert!(app.world.has::<HelpBar>(kids[7]));
    assert!(app.world.has::<CodeEditor>(kids[8]));
}

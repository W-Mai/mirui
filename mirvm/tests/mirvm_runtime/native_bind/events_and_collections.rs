use super::*;

/// The plain construction callables `ui!` output calls run the native
/// functions: scroll container state, greedy-viewport defaults, button
/// layout marks, class installation and the preset applications.
#[test]
fn construction_callables_run_like_native() {
    use mirui::prelude::*;

    use mirui::ui::style::{
        ButtonStyleFields, StyleFields, StylePreset, apply_preset, initialize_style,
        install_classes,
    };
    use mirui::ui::widgets::{Button, ParagraphStyle, Text};
    use mirui::ui::{ClassList, Style};

    let r = registry();
    let ns = "mirui";
    let f = |path: &str| {
        let entry = r.find_fn(ns, path).unwrap_or_else(|| panic!("{path}"));
        link(&r, ns, entry.id.unwrap())
    };

    let common = StylePreset::FILL;
    let text = StylePreset::<Text>::from_text(StyleFields::EMPTY, ParagraphStyle::label());
    let button = StylePreset::<Button>::from_button(
        StyleFields::EMPTY,
        ButtonStyleFields {
            pressed_color: Some(Color::rgb(1, 2, 3).into()),
            ..ButtonStyleFields::EMPTY
        },
    );
    let explicit = mirui::ui::style::StyleField::width.bit();

    let mut app = App::headless(16, 16);
    let widgets = |world: &mut World| {
        let [a, b, c] = [(); 3].map(|_| mirui::__macro_support::WidgetBuilder::new(world).id());
        world.insert(b, Text::new("x"));
        world.insert(c, Button::default());
        [a, b, c]
    };
    let native = widgets(&mut app.world);
    let dynamic = widgets(&mut app.world);

    // Native: the calls `ui!` output makes.
    {
        let w = &mut app.world;
        mirui::__macro_support::init_scroll_container(w, native[0]);
        initialize_style(
            w,
            native[0],
            mirui_schema::widget::DefaultStyle::Scroll as u8,
            explicit,
            explicit,
            false,
        );
        initialize_style(
            w,
            native[2],
            mirui_schema::widget::DefaultStyle::Button as u8,
            explicit,
            explicit,
            false,
        );
        install_classes(w, native[0], "card", explicit);
    }
    let native_applied = [
        apply_preset::<(), _>(&mut app.world, native[0], common.clone(), explicit),
        apply_preset::<Text, _>(&mut app.world, native[1], text.clone(), explicit),
        apply_preset::<Button, _>(&mut app.world, native[2], button.clone(), explicit),
    ];

    let mut handles = HandleTable::new();
    let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
    let e = dynamic.map(Val::from_entity);
    let bits = [
        Val::word(explicit as u32),
        Val::word((explicit >> 32) as u32),
    ];
    let run = |cx: &mut NativeCx, path: &str, args: Vec<Val>, out: usize| {
        let mut o = vec![Val::UNIT; out];
        r.call(f(path), cx, &args, &mut o).unwrap();
        o
    };
    run(
        &mut cx,
        "__macro_support::init_scroll_container",
        vec![e[0]],
        0,
    );
    for (node, rule) in [
        (e[0], mirui_schema::widget::DefaultStyle::Scroll),
        (e[2], mirui_schema::widget::DefaultStyle::Button),
    ] {
        run(
            &mut cx,
            "ui::style::initialize_style",
            [
                &[node, Val::u32(rule as u32)][..],
                &bits,
                &bits,
                &[Val::bool(false)],
            ]
            .concat(),
            0,
        );
    }
    let classes = cx
        .handles()
        .unwrap()
        .put(std::rc::Rc::new(ClassList::from(String::from("card"))))
        .unwrap();

    run(
        &mut cx,
        "ui::style::install_classes",
        [&[e[0], classes][..], &bits].concat(),
        0,
    );
    let mut dynamic_applied = Vec::new();
    for (i, (path, preset)) in [
        (
            "ui::style::apply_preset_common",
            std::rc::Rc::new(common) as std::rc::Rc<_>,
        ),
        (
            "ui::style::apply_preset_text",
            std::rc::Rc::new(text) as std::rc::Rc<_>,
        ),
        (
            "ui::style::apply_preset_button",
            std::rc::Rc::new(button) as std::rc::Rc<_>,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let preset: std::rc::Rc<dyn core::any::Any> = preset;
        let handle = cx.handles().unwrap().put(preset).unwrap();
        let out = run(&mut cx, path, [&[e[i], handle][..], &bits].concat(), 2);
        dynamic_applied.push(u64::from(out[0].data) | (u64::from(out[1].data) << 32));
    }
    assert_eq!(dynamic_applied, native_applied);

    app.step();
    let world = &app.world;
    let show = |e: Entity| {
        format!(
            "{:?} {:?} {:?} {:?}",
            world.get::<Style>(e),
            world.get::<Text>(e).map(|t| t.paragraph().clone()),
            world
                .get::<Button>(e)
                .map(|b| (b.normal_color, b.pressed_color)),
            world.get::<mirui::input::event::scroll::ScrollOffset>(e),
        )
    };
    for i in 0..3 {
        assert_eq!(show(dynamic[i]), show(native[i]), "widget {i}");
    }
}
/// The callables a reactive binding of typed code runs on each change run
/// the native binding steps: a `style:` preset per widget type, a `class:`
/// list and bounded text.
#[test]
fn binding_callables_run_like_native() {
    use mirui::prelude::*;

    use mirui::ui::style::{
        ButtonStyleFields, StyleFields, StylePreset, apply_style_binding, install_classes,
    };
    use mirui::ui::widgets::{Button, ParagraphStyle, Text};
    use mirui::ui::{ClassList, Style};
    use mirvm::native::VmAbi;

    let r = registry();
    let ns = "mirui";
    let f = |path: &str| {
        let entry = r.find_fn(ns, path).unwrap_or_else(|| panic!("{path}"));
        link(&r, ns, entry.id.unwrap())
    };

    let commons = [StylePreset::FILL, StylePreset::default()];
    let text = StylePreset::<Text>::from_text(StyleFields::EMPTY, ParagraphStyle::label());
    let button = StylePreset::<Button>::from_button(
        StyleFields::EMPTY,
        ButtonStyleFields {
            pressed_color: Some(Color::rgb(1, 2, 3).into()),
            ..ButtonStyleFields::EMPTY
        },
    );
    let explicit = mirui::ui::style::StyleField::width.bit();
    let texts = ["hello", "far too long", "bye"];

    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(mirui::ui::style::StyleSheet::new().class("hero", StylePreset::FILL));
    let widgets = |world: &mut World| {
        let [a, b, c] = [(); 3].map(|_| mirui::__macro_support::WidgetBuilder::new(world).id());
        world.insert(a, Text::new_bounded(8).unwrap());
        world.insert(b, Text::new("x"));
        world.insert(c, Button::default());
        install_classes(world, a, "card", explicit);
        [a, b, c]
    };
    let native = widgets(&mut app.world);
    let dynamic = widgets(&mut app.world);

    // Native: the steps the `ui!` bindings run.
    let mut native_applied = Vec::new();
    {
        let w = &mut app.world;
        let mut applied = 0;
        for (i, preset) in commons.iter().enumerate() {
            applied = apply_style_binding::<(), _>(
                w,
                native[0],
                preset.clone(),
                explicit,
                applied,
                i == 0,
            );
            native_applied.push(applied);
        }
        native_applied.push(apply_style_binding::<Text, _>(
            w,
            native[1],
            text.clone(),
            explicit,
            0,
            true,
        ));
        native_applied.push(apply_style_binding::<Button, _>(
            w,
            native[2],
            button.clone(),
            explicit,
            0,
            true,
        ));
        mirui::ui::style::replace_classes(w, native[0], ClassList::from(String::from("hero")));
        for value in texts {
            mirui::__macro_support::with_world_scope(w, || {
                mirui::ui::property::apply_bounded_text::<8>(native[0], format_args!("{}", value));
            });
        }
    }

    let mut handles = HandleTable::new();
    let mut strings = Strings::default();
    let mut cx = NativeCx::new(&mut app.world, Caps::ALL)
        .with_handles(&mut handles)
        .with_strings(&mut strings);
    let e = dynamic.map(Val::from_entity);
    let bits = |v: u64| [Val::word(v as u32), Val::word((v >> 32) as u32)];
    let run = |cx: &mut NativeCx, path: &str, args: Vec<Val>, out: usize| {
        let mut o = vec![Val::UNIT; out];
        r.call(f(path), cx, &args, &mut o)
            .unwrap_or_else(|e| panic!("{path}: {e:?}"));
        o
    };

    let mut dynamic_applied = Vec::new();
    let mut style = |cx: &mut NativeCx,
                     path: &str,
                     entity: Val,
                     preset: std::rc::Rc<dyn core::any::Any>,
                     applied: u64,
                     initial: bool| {
        let handle = cx.handles().unwrap().put(preset).unwrap();
        let args = [
            &[entity, handle][..],
            &bits(explicit),
            &bits(applied),
            &[Val::bool(initial)],
        ]
        .concat();
        let out = run(cx, path, args, 2);
        let applied = u64::from(out[0].data) | (u64::from(out[1].data) << 32);
        dynamic_applied.push(applied);
        applied
    };
    let mut applied = 0;
    for (i, preset) in commons.into_iter().enumerate() {
        applied = style(
            &mut cx,
            "ui::style::apply_style_binding_common",
            e[0],
            std::rc::Rc::new(preset),
            applied,
            i == 0,
        );
    }
    style(
        &mut cx,
        "ui::style::apply_style_binding_text",
        e[1],
        std::rc::Rc::new(text),
        0,
        true,
    );
    style(
        &mut cx,
        "ui::style::apply_style_binding_button",
        e[2],
        std::rc::Rc::new(button),
        0,
        true,
    );
    assert_eq!(dynamic_applied, native_applied);
    let hero = cx
        .handles()
        .unwrap()
        .put(std::rc::Rc::new(ClassList::from(String::from("hero"))))
        .unwrap();
    run(&mut cx, "ui::style::replace_classes", vec![e[0], hero], 0);
    for value in texts {
        let value = <VmAbi as mirui::api::NativeAbi>::put_str(&mut cx, value).unwrap();
        run(
            &mut cx,
            "ui::property::set_bounded_text",
            vec![e[0], Val::u32(8), value],
            0,
        );
    }
    drop(cx);

    app.step();
    let world = &app.world;
    let show = |e: Entity| {
        format!(
            "{:?} {:?} {:?}",
            world.get::<Style>(e),
            world
                .get::<Text>(e)
                .map(|t| (t.paragraph().clone(), t.resolve(None).into_owned())),
            world
                .get::<Button>(e)
                .map(|b| (b.normal_color, b.pressed_color)),
        )
    };
    for i in 0..3 {
        assert_eq!(show(dynamic[i]), show(native[i]), "widget {i}");
    }
}
/// A method receiver of an opaque type is borrowed where it lives: in its
/// handle, or as the component on a query row's entity.
#[test]
fn receivers_borrow_in_place() {
    use mirui::api::NativeAbi;
    use mirui::ui::Style;
    use mirvm::native::VmAbi;

    let mut app = mirui::app::App::headless(16, 16);
    let e = app.world.spawn_empty();
    app.world.insert(e, Style::default());
    let bare = app.world.spawn_empty();
    let mut handles = HandleTable::new();
    let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
    let handle = VmAbi::put_handle(&mut cx, Style::default()).unwrap();
    VmAbi::with_receiver_mut::<Style, _>(&mut cx, handle, |s| s.border_width = Fixed::ONE).unwrap();
    let row = Val::from_entity(e);
    VmAbi::with_receiver_mut::<Style, _>(&mut cx, row, |s| s.clip_children = true).unwrap();
    let width = VmAbi::with_receiver::<Style, _>(&mut cx, handle, |s| s.border_width).unwrap();
    assert_eq!(width, Fixed::ONE);
    assert!(VmAbi::with_receiver::<Style, _>(&mut cx, row, |s| s.clip_children).unwrap());
    assert_eq!(
        VmAbi::with_receiver::<Style, _>(&mut cx, Val::from_entity(bare), |_| ()),
        Err(Trap::MissingComponent)
    );
    drop(cx);
    // The change landed in place; no handle was added.
    assert!(app.world.get::<Style>(e).unwrap().clip_children);
    assert_eq!(handles.len(), 1);

    // A row receiver changes the World only with write access to it.
    let mut cx = NativeCx::new(&mut app.world, Caps::READ_WORLD).with_handles(&mut handles);
    assert!(VmAbi::with_receiver::<Style, _>(&mut cx, row, |s| s.clip_children).unwrap());
    assert!(
        VmAbi::with_receiver_mut::<Style, _>(&mut cx, row, |s| s.clip_children = false).is_err()
    );
}
/// An `opaque(owned)` object is moved, not cloned, into a by-value
/// argument: the handle then traps, while `&T` arguments, `&self`
/// receivers and field getters borrow it and leave it in place.
#[test]
fn owned_opaque_values_move_into_by_value_arguments() {
    use mirui::api::ApiType;

    let r = registry();
    let ns = "ext_a";
    let f = |name: &str| {
        let entry = r
            .find_callable(
                ns,
                &mut |c| matches!(c, CallableRef::Fn { item, .. } if item.name == name),
            )
            .unwrap_or_else(|| panic!("{name}"));
        link(&r, ns, entry.id.unwrap())
    };
    let new = method(&r, ns, "Ticket", "new");
    let id = method_of(&r, <ext_a::Ticket as ApiType>::TY, "id", None);

    let mut handles = HandleTable::new();
    let mut world = World::new();
    let mut cx = NativeCx::new(&mut world, Caps::ALL).with_handles(&mut handles);
    let mut out = [Val::UNIT];
    r.call(new, &mut cx, &[Val::u32(7)], &mut out).unwrap();
    let ticket = out[0];
    // Aliasing both operands must neither move the ticket nor leave it shared.
    let eq = method(&r, ns, "Ticket", "eq");
    let allocations = tracking_allocator::tracked_allocations(|| {
        r.call(eq, &mut cx, &[ticket, ticket], &mut out).unwrap();
    });
    assert_eq!(allocations, 0);
    assert!(out[0].as_bool().unwrap());
    for _ in 0..2 {
        r.call(f("peek"), &mut cx, &[ticket], &mut out).unwrap();
        assert_eq!(out[0].as_u32().unwrap(), 7);
        r.call(id, &mut cx, &[ticket], &mut out).unwrap();
        assert_eq!(out[0].as_u32().unwrap(), 7);
    }
    assert_eq!(
        cx.handles().unwrap().get(ticket).unwrap().downcast_ref(),
        Some(&ext_a::Ticket::new(7))
    );
    // Even a by-value argument must remain available after either count fails.
    let redeem = f("redeem");
    for (args, got) in [(&[ticket, ticket][..], 2), (&[ticket][..], 0)] {
        assert_eq!(
            r.call(redeem, &mut cx, args, &mut []),
            Err(Trap::SlotCount { expected: 1, got }),
        );
    }
    r.call(redeem, &mut cx, &[ticket], &mut out).unwrap();
    assert_eq!(out[0].as_u32().unwrap(), 70, "redeem(Ticket::new(7))");
    // Moved: every later use traps.
    for call in [f("redeem"), f("peek"), id] {
        assert_eq!(
            r.call(call, &mut cx, &[ticket], &mut out),
            Err(Trap::InvalidHandle)
        );
    }
}
/// Button, TextInput and MirrorOf are described components: a module
/// builds them through the same constructors and `with_*` setters native
/// `ui!` output uses and attaches them, with the same result.
#[test]
fn widget_components_build_through_their_native_setters() {
    use mirui::api::ApiType;
    use mirui::prelude::*;
    use mirui::ui::theme::ThemedColor;
    use mirui::ui::widgets::{Button, MirrorOf, TextInput};

    let r = registry();
    let ns = "mirui";
    let attach = |name: &str| {
        let entry = r
            .find_callable(
                ns,
                &mut |c| matches!(c, CallableRef::ComponentAttach(c) if c.name == name),
            )
            .unwrap_or_else(|| panic!("{name}"));
        link(&r, ns, entry.id.unwrap())
    };
    let red = ThemedColor::from(Color::rgb(200, 10, 10));

    let mut app = App::headless(16, 16);
    let source = app.world.spawn_empty();
    let native = app.world.spawn_empty();
    let dynamic = app.world.spawn_empty();
    app.world
        .insert(native, Button::default().with_pressed_color(red));
    app.world.insert(
        native,
        TextInput::new().with_lines(0).with_cursor_color(red),
    );
    app.world
        .insert(native, MirrorOf::new(source).with_fade(160));

    let mut cx = NativeCx::new(&mut app.world, Caps::ALL);
    let mut color = vec![Val::UNIT; <ThemedColor as ApiType>::SLOTS];
    mirui::api::ApiValue::write::<mirvm::native::VmAbi>(red, &mut cx, &mut color).unwrap();
    let e = Val::from_entity(dynamic);
    let mut chain = |ty: &str, start: (&str, Vec<Val>), steps: &[(&str, Vec<Val>)], slots| {
        let mut value = vec![Val::UNIT; slots];
        r.call(method(&r, ns, ty, start.0), &mut cx, &start.1, &mut value)
            .unwrap();
        for (name, args) in steps {
            let mut next = vec![Val::UNIT; slots];
            r.call(
                method(&r, ns, ty, name),
                &mut cx,
                &[&value[..], args].concat(),
                &mut next,
            )
            .unwrap();
            value = next;
        }
        r.call(attach(ty), &mut cx, &[&[e][..], &value].concat(), &mut [])
            .unwrap();
    };
    chain(
        "Button",
        ("default", vec![]),
        &[("with_pressed_color", color.clone())],
        <Button as ApiType>::SLOTS,
    );
    chain(
        "TextInput",
        ("new", vec![]),
        &[
            ("with_lines", vec![Val::u32(0)]),
            ("with_cursor_color", color.clone()),
        ],
        <TextInput as ApiType>::SLOTS,
    );
    chain(
        "MirrorOf",
        ("new", vec![Val::from_entity(source)]),
        &[("with_fade", vec![Val::u32(160)])],
        <MirrorOf as ApiType>::SLOTS,
    );

    let world = &app.world;
    let button = |e| {
        let b = world.get::<Button>(e).unwrap();
        (
            b.size,
            b.normal_color,
            b.pressed_color,
            b.pressed_text_color,
        )
    };
    assert_eq!(button(dynamic), button(native));
    let input = |e| {
        let t = world.get::<TextInput>(e).unwrap();
        (
            t.placeholder_color,
            t.cursor_color,
            t.focus_border_color,
            t.lines,
        )
    };
    assert_eq!(input(dynamic), input(native));
    assert_eq!(input(dynamic).3, 1, "with_lines keeps at least one line");
    let mirror = |e| {
        let m = world.get::<MirrorOf>(e).unwrap();
        (m.source, m.fade)
    };
    assert_eq!(mirror(dynamic), mirror(native));
}
#[test]
fn padding_constructors_through_thunks() {
    use mirui::api::{ApiType, ApiValue};
    use mirui::types::dimension::Dimension;
    use mirui::ui::layout::node::Padding;
    use mirvm::native::VmAbi;

    let r = registry();
    let mut handles = HandleTable::new();
    let mut cx = NativeCx::pure().with_handles(&mut handles);
    let slots = <Padding as ApiType>::SLOTS;
    let read = |cx: &mut NativeCx, index: u32, args: &[Val]| -> Padding {
        let mut out = vec![Val::UNIT; slots];
        r.call(index, cx, args, &mut out).unwrap();
        ApiValue::read::<VmAbi>(cx, &out, 0).unwrap()
    };
    let px = method(&r, "mirui", "Padding", "px");
    assert_eq!(read(&mut cx, px, &[Val::i32(12)]), Padding::px(12));
    let hv = method(&r, "mirui", "Padding", "hv_px");
    assert_eq!(
        read(&mut cx, hv, &[Val::i32(4), Val::i32(8)]),
        Padding::hv_px(4, 8)
    );
    let mut dim = vec![Val::UNIT; <Dimension as ApiType>::SLOTS];
    ApiValue::write::<VmAbi>(Dimension::percent(5), &mut cx, &mut dim).unwrap();
    let all = method(&r, "mirui", "Padding", "all");
    assert_eq!(
        read(&mut cx, all, &dim),
        Padding::all(Dimension::percent(5))
    );
}
#[test]
fn clock_and_storage_errors_through_thunks() {
    use mirui::api::{ApiType, ApiValue};
    use mirui::core::storage::StorageError;
    use mirvm::native::VmAbi;

    let r = registry();
    let mut handles = HandleTable::new();
    let mut cx = NativeCx::pure().with_handles(&mut handles);

    // `clock_now_ns` is a pure free function reading the host clock.
    let clock = r
        .find_callable(
            "mirui",
            &mut |c| matches!(c, CallableRef::Fn { item, .. } if item.name == "clock_now_ns"),
        )
        .unwrap();
    let CallableRef::Fn { item, .. } = clock.item else {
        unreachable!()
    };
    assert!(item.caps.is_pure() && !item.is_const);
    let clock = link(&r, "mirui", clock.id.unwrap());
    let mut out = vec![Val::UNIT; <u64 as ApiType>::SLOTS];
    r.call(clock, &mut cx, &[], &mut out).unwrap();
    let now: u64 = ApiValue::read::<VmAbi>(&mut cx, &out, 0).unwrap();
    assert!(now <= mirui::core::time::clock_now_ns());

    // `StorageError` crosses as a value.
    for e in [
        StorageError::Unavailable,
        StorageError::Io,
        StorageError::InvalidData,
        StorageError::Capacity,
        StorageError::UnexpectedEof,
    ] {
        let mut slots = vec![Val::UNIT; <StorageError as ApiType>::SLOTS];
        ApiValue::write::<VmAbi>(e, &mut cx, &mut slots).unwrap();
        let back: StorageError = ApiValue::read::<VmAbi>(&mut cx, &slots, 0).unwrap();
        assert_eq!(back, e);
    }
}
/// A `&[T]` argument crosses as a reference and a length: the thunk reads
/// the elements through the VM, and writes those of a `&mut [T]` back.
#[test]
fn slice_arguments_read_and_write_through_the_reference() {
    use mirui::api::{ApiType, TyRef};
    use mirvm::val::RefRegion;

    let r = registry();
    let ns = "ext_a";
    let f = |name: &str| {
        r.find_callable(
            ns,
            &mut |c| matches!(c, CallableRef::Fn { item, .. } if item.name == name),
        )
        .unwrap_or_else(|| panic!("{name}"))
    };
    let (total, scale) = (f("total_x"), f("scale_all"));
    const VEC2: TyRef = <ext_a::Vec2 as ApiType>::TY;
    const SLICE: TyRef = TyRef::Slice(&VEC2);
    let CallableRef::Fn { item, .. } = total.item else {
        unreachable!()
    };
    assert_eq!(item.params[0].ty, TyRef::Ref(&SLICE));
    let CallableRef::Fn { item, .. } = scale.item else {
        unreachable!()
    };
    assert_eq!(item.params[0].ty, TyRef::RefMut(&SLICE));
    let (total, scale) = (
        link(&r, ns, total.id.unwrap()),
        link(&r, ns, scale.id.unwrap()),
    );

    let mut points = [ext_a::Vec2::new(1, 2), ext_a::Vec2::new(3, -4)];
    // The caller's locals: one unrelated slot, then the two points.
    let mut vm = Closures {
        stack: vec![
            Val::i32(99),
            Val::i32(1),
            Val::i32(2),
            Val::i32(3),
            Val::i32(-4),
        ],
        ..Closures::default()
    };
    let slice = [Val::reference(RefRegion::Stack, 0, 1), Val::u32(2)];
    let mut world = World::new();
    let mut out = [Val::UNIT];
    let mut cx = NativeCx::new(&mut world, Caps::ALL).with_vm(&mut vm);
    r.call(
        total,
        &mut cx,
        &[slice[0], slice[1], Val::i32(10)],
        &mut out,
    )
    .unwrap();
    assert_eq!(
        out[0].as_i32().unwrap(),
        ext_a::total_x(&points, 10),
        "total_x"
    );
    r.call(scale, &mut cx, &[slice[0], slice[1], Val::i32(3)], &mut out)
        .unwrap();
    assert_eq!(
        out[0].as_u32().unwrap() as usize,
        ext_a::scale_all(&mut points, 3)
    );
    drop(cx);
    let written: Vec<i32> = vm.stack.iter().map(|v| v.as_i32().unwrap()).collect();
    assert_eq!(
        written,
        [99, points[0].x, points[0].y, points[1].x, points[1].y]
    );
    // A length past the referenced slots traps instead of reading on.
    let mut cx = NativeCx::new(&mut world, Caps::ALL).with_vm(&mut vm);
    assert_eq!(
        r.call(
            total,
            &mut cx,
            &[slice[0], Val::u32(3), Val::i32(0)],
            &mut out
        ),
        Err(Trap::OutOfBounds)
    );
    // Without a VM there is nothing to read through.
    let mut cx = NativeCx::new(&mut world, Caps::ALL);
    assert_eq!(
        r.call(total, &mut cx, &[slice[0], slice[1], Val::i32(0)], &mut out),
        Err(Trap::NoVm)
    );
}
/// A described `Fixed` or `Fixed64` call whose native arithmetic would
/// overflow (and so panic in a debug build) traps instead, before the body
/// runs; values in range compute as native.
#[test]
fn fixed_arithmetic_that_would_overflow_traps() {
    use mirui::api::{ApiType, TyRef};
    use mirui::types::Fixed64;
    const FIXED: TyRef = <Fixed as ApiType>::TY;
    let r = registry();
    let fail = |index: u32, args: &[Val], out_len: usize| {
        let mut out = vec![Val::UNIT; out_len];
        r.call(index, &mut NativeCx::pure(), args, &mut out)
            .unwrap_err()
    };
    let min = Val::fixed(Fixed::MIN);
    let max = Val::fixed(Fixed::MAX);
    for (name, arg) in [
        ("abs", min),
        ("trunc_to_int", min),
        ("round", max),
        ("ceil", max),
    ] {
        let f = method(&r, "mirui", "Fixed", name);
        assert_eq!(fail(f, &[arg], 1), Trap::Overflow, "{name}");
    }
    let atan2 = method(&r, "mirui", "Fixed", "atan2");
    assert_eq!(
        fail(atan2, &[min, Val::fixed(Fixed::ONE)], 1),
        Trap::Overflow
    );
    let add = method_of(&r, FIXED, "add", Some(FIXED));
    let sub = method_of(&r, FIXED, "sub", Some(FIXED));
    let neg = method_of(&r, FIXED, "neg", None);
    let mul = method_of(&r, FIXED, "mul", Some(TyRef::I32));
    assert_eq!(fail(add, &[max, Val::fixed(Fixed::ONE)], 1), Trap::Overflow);
    assert_eq!(fail(sub, &[min, Val::fixed(Fixed::ONE)], 1), Trap::Overflow);
    assert_eq!(fail(neg, &[min], 1), Trap::Overflow);
    assert_eq!(fail(mul, &[max, Val::i32(2)], 1), Trap::Overflow);

    // In range, the same calls compute as native.
    let near = Fixed::MAX - Fixed::ONE;
    let one = Val::fixed(Fixed::ONE);
    let abs = method(&r, "mirui", "Fixed", "abs");
    let round = method(&r, "mirui", "Fixed", "round");
    let value = |v: Val| v.as_fixed().unwrap();
    assert_eq!(
        value(call(&r, abs, &[Val::fixed(Fixed::MIN + Fixed::from_bits(1))], 1)[0]),
        Fixed::MAX
    );
    assert_eq!(
        value(call(&r, round, &[Val::fixed(near)], 1)[0]),
        near.round()
    );
    assert_eq!(
        value(call(&r, add, &[Val::fixed(near), one], 1)[0]),
        Fixed::MAX
    );

    let slots = <Fixed64 as ApiType>::SLOTS;
    let wide = |bits: i64| [Val::u32(bits as u32), Val::u32((bits >> 32) as u32)];
    let abs64 = method(&r, "mirui", "Fixed64", "abs");
    assert_eq!(fail(abs64, &wide(i64::MIN), slots), Trap::Overflow);
    let add64 = method(&r, "mirui", "Fixed64", "add");
    let sum = [wide(i64::MAX), wide(1)].concat();
    assert_eq!(fail(add64, &sum, slots), Trap::Overflow);
}
/// mirui's re-exports of `mirx` types are described as aliases into the
/// `mirx` description, whose types they name.
#[test]
fn mirx_re_exports_alias_into_the_mirx_description() {
    let mirui = mirui::api::Mirui::description();
    let mirx = mirui::api::Mirx::description();
    let alias = |path: &str| {
        mirui
            .aliases
            .iter()
            .find(|a| a.path == path)
            .unwrap_or_else(|| panic!("{path}"))
    };
    for (path, target) in [
        ("render::texture::Region", "image::Region"),
        ("render::scene::CodecError", "scene::CodecError"),
        ("render::scene::VectorReadError", "scene::VectorReadError"),
        (
            "render::scene::VectorEncodeError",
            "scene::VectorEncodeError",
        ),
    ] {
        let a = alias(path);
        assert_eq!((a.namespace, a.target), (Some("mirx"), target), "{path}");
        let name = target.rsplit("::").next().unwrap();
        assert!(mirx.find_type(name).is_some(), "{target}");
    }
    assert_eq!(alias("render::Paint").namespace, None);
    assert_eq!(alias("render::Paint").target, "render::paint::Paint");
    assert_eq!(alias("render::scene::LineCap").namespace, None);
    assert_eq!(
        alias("render::scene::LineCap").target,
        "render::raster::LineCap"
    );
    assert_eq!(alias("prelude::SMOOTH").namespace, None);
}
/// Every built-in `ICON_*` constant in `mirui::ui::icons` is described from
/// `mirui_schema::icon::IconId` and converts into borrowed `Path` and
/// `ImageSource` values matching native `IconAsset`.
#[test]
fn builtin_icons_constants_and_conversions_match_native() {
    use mirui::api::ApiType;
    use mirui::render::path::Path;
    use mirui::ui::icons::IconAsset;
    use mirui::ui::widgets::{Icon, ImageSource};
    use mirui_schema::icon::IconId;
    use mirvm::native::NativeHandles;

    let r = registry();
    let mut handles = HandleTable::new();
    let call_h =
        |handles: &mut HandleTable, thunk: u32, args: &[Val], out_len: usize| -> Vec<Val> {
            let mut out = vec![Val::UNIT; out_len];
            let mut cx = NativeCx::pure().with_handles(handles);
            r.call(thunk, &mut cx, args, &mut out).unwrap();
            out
        };

    let viewbox = r
        .find_const("mirui", "IconAsset", "VIEWBOX")
        .expect("IconAsset::VIEWBOX");
    let viewbox_thunk = link(&r, viewbox.namespace, viewbox.id.unwrap());
    assert_eq!(
        call_h(&mut handles, viewbox_thunk, &[], 1)[0].as_i32(),
        Ok(IconAsset::VIEWBOX)
    );

    let asset_ty = <IconAsset as ApiType>::TY;
    let path_ty = <Path as ApiType>::TY;
    let image_src_ty = <ImageSource as ApiType>::TY;

    let from_asset_path = method_of(&r, path_ty, "from", Some(asset_ty));
    let from_asset_image = method_of(&r, image_src_ty, "from", Some(asset_ty));
    let asset_path = method(&r, "mirui", "IconAsset", "path");
    let icon_new = method(&r, "mirui", "Icon", "new");

    assert!(r.has_module("mirui", "ui::icons"));
    for &id in IconId::ALL {
        let full_path = format!("ui::icons::{}", id.const_name());
        let entry = r
            .find_module_const("mirui", &full_path)
            .unwrap_or_else(|| panic!("missing {full_path}"));
        let CallableRef::ModuleConst { item, .. } = entry.item else {
            panic!("expected ModuleConst for {full_path}");
        };
        assert_eq!(item.ty, asset_ty);
        assert!(!item.is_static);

        let thunk = link(&r, entry.namespace, entry.id.unwrap());
        let slot = call_h(&mut handles, thunk, &[], 1)[0];
        assert_eq!(slot.as_u32(), Ok(u32::from(id as u8)));

        let expected_path = Path::from(IconAsset::from(id));
        let path_slot = call_h(&mut handles, from_asset_path, &[slot], 1)[0];
        let got_path = handles
            .get(path_slot)
            .unwrap()
            .downcast_ref::<Path>()
            .unwrap();
        assert_eq!(
            *got_path,
            expected_path,
            "From Path for {}",
            id.const_name()
        );
        assert!(
            got_path.is_borrowed(),
            "borrowed path for {}",
            id.const_name()
        );

        let method_path_slot = call_h(&mut handles, asset_path, &[slot], 1)[0];
        let got_method_path = handles
            .get(method_path_slot)
            .unwrap()
            .downcast_ref::<Path>()
            .unwrap();
        assert_eq!(*got_method_path, expected_path);
        assert!(got_method_path.is_borrowed());

        let img_slot = call_h(&mut handles, from_asset_image, &[slot], 1)[0];
        let got_img = handles
            .get(img_slot)
            .unwrap()
            .downcast_ref::<ImageSource>()
            .unwrap();
        assert_eq!(*got_img, ImageSource::from(IconAsset::from(id)));
    }

    // `Icon::new(Path::from(ICON_HOME))` produces a valid Icon value.
    let home = r
        .find_module_const("mirui", "ui::icons::ICON_HOME")
        .unwrap();
    let home_slot = call_h(
        &mut handles,
        link(&r, home.namespace, home.id.unwrap()),
        &[],
        1,
    )[0];
    let home_path = call_h(&mut handles, from_asset_path, &[home_slot], 1)[0];
    let icon_slots = <Icon as ApiType>::SLOTS;
    let out = call_h(&mut handles, icon_new, &[home_path], icon_slots);
    assert_eq!(out.len(), icon_slots);
    assert_eq!(
        *handles.get(out[0]).unwrap().downcast_ref::<Path>().unwrap(),
        Path::from(mirui::ui::icons::ICON_HOME)
    );
}
/// `TextLayoutCapacity`, `WorkspaceCapacity`, `TextLayoutLimits`,
/// `TextLayoutBuffer`, and all `clipboard`/`selection`/`text_input` command
/// builder methods (including `text_input().preedit`) are described.
#[test]
fn text_layout_capacity_limits_and_command_builders_are_described() {
    use mirui::api::{ApiType, TyRef, TypeKind};
    use mirui::text::{TextLayoutCapacity, TextLayoutLimits, WorkspaceCapacity};

    let r = registry();
    let desc = mirui::api::Mirui::description();

    let ws_ty = desc
        .find_type("WorkspaceCapacity")
        .expect("WorkspaceCapacity");
    let TypeKind::Struct {
        fields: ws_fields, ..
    } = ws_ty.kind
    else {
        panic!("WorkspaceCapacity should be a struct");
    };
    assert_eq!(
        ws_fields.iter().map(|f| f.name).collect::<Vec<_>>(),
        vec!["runs", "glyphs", "scratch_glyphs", "lines"]
    );
    assert_eq!(<WorkspaceCapacity as ApiType>::SLOTS, 4);

    let cap_ty = desc
        .find_type("TextLayoutCapacity")
        .expect("TextLayoutCapacity");
    let TypeKind::Struct {
        fields: cap_fields, ..
    } = cap_ty.kind
    else {
        panic!("TextLayoutCapacity should be a struct");
    };
    assert_eq!(
        cap_fields.iter().map(|f| f.name).collect::<Vec<_>>(),
        vec![
            "layout_slots",
            "measurements",
            "lines",
            "runs",
            "glyphs",
            "carets",
            "workspace",
        ]
    );
    assert_eq!(<TextLayoutCapacity as ApiType>::SLOTS, 6 + 4);

    let buf_ty = desc
        .find_type("TextLayoutBuffer")
        .expect("TextLayoutBuffer");
    assert!(matches!(buf_ty.kind, TypeKind::Enum { variants } if variants.len() == 10));

    let limits_slots = <TextLayoutLimits as ApiType>::SLOTS;
    let embedded = r
        .find_const("mirui", "TextLayoutLimits", "EMBEDDED")
        .expect("TextLayoutLimits::EMBEDDED");
    let embedded_vals = call(
        &r,
        link(&r, embedded.namespace, embedded.id.unwrap()),
        &[],
        limits_slots,
    );
    assert_eq!(
        embedded_vals[0].as_u32(),
        Ok(TextLayoutLimits::EMBEDDED.text_bytes as u32)
    );
    assert_eq!(
        embedded_vals[5].as_u32(),
        Ok(TextLayoutLimits::EMBEDDED.cache_bytes as u32)
    );

    let with_cache = method(&r, "mirui", "TextLayoutLimits", "with_cache_bytes");
    let mut args = embedded_vals;
    args.push(Val::u32(65_536));
    let updated = call(&r, with_cache, &args, limits_slots);
    assert_eq!(updated[5].as_u32(), Ok(65_536));

    // Verify all clipboard / selection / text_input command builders are described.
    for cmd_name in [
        "clipboard.copy",
        "clipboard.cut",
        "clipboard.paste",
        "selection.select_all",
        "text_input.preedit",
        "text_input.commit",
        "text_input.cancel",
        "text_input.key",
        "text_input.set_mode",
    ] {
        let entry = r
            .find_command("mirui", cmd_name)
            .unwrap_or_else(|| panic!("missing command `{cmd_name}`"));
        assert!(matches!(entry.item, CallableRef::Command(f) if f.name == cmd_name));
    }
    let preedit = r
        .find_command("mirui", "text_input.preedit")
        .expect("text_input.preedit");
    let CallableRef::Command(preedit_fn) = preedit.item else {
        panic!("expected Command callable");
    };
    assert_eq!(preedit_fn.params.len(), 3);
    assert!(matches!(preedit_fn.params[2].ty, TyRef::Option(_)));
}
/// Entity-installable `InputFallback` (`Key`, `TextCommitted`, `Pointer*`,
/// `Wheel`, `Magnify`) and `LayoutNotification` (`SizeChanged`) events install
/// via `EventBind`, while `AppSource`-only events (`Rotary`) still trap
/// `Unsupported`.
#[test]
fn input_fallback_and_layout_notification_events_bind_like_native() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use mirui::app::App;
    use mirui::input::event::dispatch_input;
    use mirui::input::event::focus::FocusState;
    use mirui::input::event::input::{InputEvent, Key, TextCommitted};
    use mirui::ui::{HitTarget, Widget, WidgetRoot};
    use mirvm::native::NativeHandles;

    let r = registry();
    let all = Caps::READ_WORLD.union(Caps::WRITE_WORLD);
    let bind_id = |name: &str| {
        let ev = r
            .find_event("mirui", name)
            .unwrap_or_else(|| panic!("{name}"));
        let id = ev.id.unwrap() + 1;
        assert!(matches!(
            r.callable("mirui", id),
            Some(CallableRef::EventBind(_))
        ));
        link(&r, "mirui", id)
    };

    let mut app = App::headless(64, 48);
    let target = app.world.spawn_empty();
    app.world.insert(target, Widget::default());

    let log = Rc::new(RefCell::new(Vec::<String>::new()));
    let make_handler = |tag: &'static str, consume: bool| {
        let log = Rc::clone(&log);
        mirui::api::EventHandler {
            name: tag,
            capacity: None,
            run: Rc::new(move |_, _, ev, _| {
                if let Some(k) = ev.downcast_ref::<Key>() {
                    log.borrow_mut().push(format!("{tag}:key:{}", k.code));
                } else if let Some(t) = ev.downcast_ref::<TextCommitted>() {
                    log.borrow_mut().push(format!("{tag}:text:{}", t.text()));
                } else {
                    log.borrow_mut().push(tag.to_string());
                }
                consume
            }),
            construct: None,
        }
    };

    // Key, TextCommitted, and SizeChanged install cleanly without adding HitTarget.
    for (name, consume) in [
        ("Key", true),
        ("TextCommitted", true),
        ("SizeChanged", true),
    ] {
        let mut cx = NativeCx::new(&mut app.world, all).with_handler(make_handler(name, consume));
        r.call(bind_id(name), &mut cx, &[Val::from_entity(target)], &mut [])
            .unwrap_or_else(|e| panic!("bind {name} failed: {e:?}"));
    }
    assert!(!app.world.has::<HitTarget>(target));

    // Spatial InputFallback events install on entities and auto-insert HitTarget.
    for name in [
        "PointerDown",
        "PointerMove",
        "PointerUp",
        "PointerCancel",
        "Wheel",
        "Magnify",
    ] {
        let spatial_node = app.world.spawn_empty();
        app.world.insert(spatial_node, Widget::default());
        let mut cx = NativeCx::new(&mut app.world, all).with_handler(make_handler(name, true));
        r.call(
            bind_id(name),
            &mut cx,
            &[Val::from_entity(spatial_node)],
            &mut [],
        )
        .unwrap_or_else(|e| panic!("bind {name} failed: {e:?}"));
        assert!(
            app.world.has::<HitTarget>(spatial_node),
            "{name} must auto-insert HitTarget"
        );
    }

    // AppSource-only input events cannot bind on an entity.
    for name in ["Rotary"] {
        let mut cx = NativeCx::new(&mut app.world, all).with_handler(make_handler(name, true));
        assert_eq!(
            r.call(bind_id(name), &mut cx, &[Val::from_entity(target)], &mut []),
            Err(Trap::Unsupported),
            "{name} is AppSource-only"
        );
    }

    // Focus target and dispatch Key + TextCommitted.
    app.world.insert_resource(FocusState {
        focused: Some(target),
    });
    let root = app.world.resource::<WidgetRoot>().map(|r| r.0);
    dispatch_input(
        &mut app.world,
        root,
        &InputEvent::Key {
            code: 65,
            physical: None,
            pressed: true,
            modifiers: None,
            repeat: None,
        },
        1,
        64,
        48,
    );
    dispatch_input(
        &mut app.world,
        root,
        &InputEvent::TextCommitted(TextCommitted::new("hi")),
        2,
        64,
        48,
    );
    assert_eq!(*log.borrow(), vec!["Key:key:65", "TextCommitted:text:hi"]);

    // TextCommitted::new and TextCommitted::text work through the native API.
    let mut handles = HandleTable::new();
    let mut strings = Strings::default();
    let s = strings.alloc("hello").unwrap();
    let new_tc = method(&r, "mirui", "TextCommitted", "new");
    let text_tc = method(&r, "mirui", "TextCommitted", "text");
    let mut tc_out = [Val::UNIT];
    {
        let mut cx = NativeCx::pure()
            .with_handles(&mut handles)
            .with_strings(&mut strings);
        r.call(new_tc, &mut cx, &[s], &mut tc_out).unwrap();
    }
    assert_eq!(
        handles
            .get(tc_out[0])
            .unwrap()
            .downcast_ref::<TextCommitted>()
            .unwrap()
            .text(),
        "hello"
    );
    let mut txt_out = [Val::UNIT];
    {
        let mut cx = NativeCx::pure()
            .with_handles(&mut handles)
            .with_strings(&mut strings);
        r.call(text_tc, &mut cx, &tc_out, &mut txt_out).unwrap();
    }
    assert_eq!(strings.read(txt_out[0]), Ok("hello"));
}

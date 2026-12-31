use super::*;

#[test]
fn debug_and_display_format_through_the_native_impls() {
    let r = registry();
    let mut strings = Strings::default();
    let mut fmt = |index: u32, args: &[Val]| {
        let mut out = [Val::UNIT];
        let mut cx = NativeCx::pure().with_strings(&mut strings);
        r.call(index, &mut cx, args, &mut out).unwrap();
        out[0]
    };
    // Placeholder options as the language `fmt::<ty>` intrinsics take them.
    const NONE: u32 = u32::MAX;
    const RIGHT: u32 = 3;
    const CENTER: u32 = 2;
    const ALT: u32 = 1 << 3;
    const DEBUG: u32 = 1 << 5;
    let spec = |fill: char, flags: u32, width: u32, precision: u32| {
        [
            Val::u32(fill as u32),
            Val::u32(flags),
            Val::u32(width),
            Val::u32(precision),
        ]
    };
    let x = Fixed::from_ratio(5, 2);
    let debug = trait_method(&r, "mirui", "Fixed", "Debug", "fmt");
    let display = trait_method(&r, "mirui", "Fixed", "Display", "fmt");
    let d0 = fmt(
        debug,
        &[&[Val::fixed(x)][..], &spec(' ', DEBUG, NONE, NONE)].concat(),
    );
    let d1 = fmt(
        display,
        &[&[Val::fixed(x)][..], &spec(' ', 0, NONE, NONE)].concat(),
    );
    let d2 = fmt(
        display,
        &[&[Val::fixed(x)][..], &spec('*', RIGHT, 8, 2)].concat(),
    );
    // Derived `Debug` on an extension type: the options reach every field.
    let v = ext_a::Vec2::new(2, -5);
    let vec_debug = trait_method(&r, "ext_a", "Vec2", "Debug", "fmt");
    let vs = [Val::i32(2), Val::i32(-5)];
    let plain = fmt(
        vec_debug,
        &[&vs[..], &spec(' ', DEBUG, NONE, NONE)].concat(),
    );
    let pretty = fmt(
        vec_debug,
        &[&vs[..], &spec(' ', DEBUG | ALT, NONE, NONE)].concat(),
    );
    let padded = fmt(
        vec_debug,
        &[&vs[..], &spec('.', DEBUG | CENTER, 4, NONE)].concat(),
    );
    assert_eq!(strings.read(d0).unwrap(), format!("{x:?}"));
    assert_eq!(strings.read(d1).unwrap(), format!("{x}"));
    assert_eq!(strings.read(d2).unwrap(), format!("{x:*>8.2}"));
    assert_eq!(strings.read(plain).unwrap(), format!("{v:?}"));
    assert_eq!(strings.read(pretty).unwrap(), format!("{v:#?}"));
    assert_eq!(strings.read(padded).unwrap(), format!("{v:.^4?}"));
    // A Display kind on the Debug impl is not a native placeholder.
    let mut out = [Val::UNIT];
    let mut cx = NativeCx::pure().with_strings(&mut strings);
    let mut args = [&vs[..], &spec(' ', 0, NONE, NONE)].concat();
    assert_eq!(
        r.call(vec_debug, &mut cx, &args, &mut out),
        Err(Trap::BadSlot { index: 3 }),
    );
    // The diagnostic indices include both receiver slots.
    args[3] = Val::u32(DEBUG);
    for (index, invalid) in [
        (2, Val::u32(0xd800)),
        (3, Val::UNIT),
        (4, Val::UNIT),
        (5, Val::UNIT),
    ] {
        let original = core::mem::replace(&mut args[index], invalid);
        assert_eq!(
            r.call(vec_debug, &mut cx, &args, &mut out),
            Err(Trap::BadSlot {
                index: index as u16
            }),
        );
        args[index] = original;
    }
    assert_eq!(
        r.call(vec_debug, &mut cx, &args[..5], &mut out),
        Err(Trap::SlotCount {
            expected: 6,
            got: 5
        })
    );
    assert_eq!(
        r.call(vec_debug, &mut cx, &args, &mut []),
        Err(Trap::SlotCount {
            expected: 1,
            got: 0
        })
    );
    assert_eq!(out, [Val::UNIT]);
}
#[test]
fn mirui_events_carry_routes_and_unique_names() {
    use mirui::api::RouteKind;
    let desc = mirui::api::Mirui::description();
    let mut names: Vec<_> = desc.types.iter().map(|t| t.name).collect();
    names.sort_unstable();
    let len = names.len();
    names.dedup();
    assert_eq!(names.len(), len, "type names are unique");
    let event = |name: &str| {
        desc.events
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert_eq!(event("Tap").route, RouteKind::Bubble);
    assert_eq!(event("Tap").options.len(), 1);
    assert!(!event("Tap").emittable);
    assert_eq!(event("Started").route, RouteKind::App);
    assert_eq!(event("SizeChanged").route, RouteKind::Layout);
    assert_eq!(event("Key").route, RouteKind::InputFallback);
    assert_eq!(event("SelectAll").route, RouteKind::Request);
    assert_eq!(event("SliderValueChanged").route, RouteKind::Notification);
    assert!(event("SliderValueChanged").emittable);
    assert!(event("SwitchToggled").emittable);
    assert_eq!(event("CreateCell").route, RouteKind::WidgetConstruction);
    assert!(!event("CreateCell").emittable);
    assert_eq!(
        event("CreateCell").source,
        mirui::api::EventSourceDesc::Widget("LazyList")
    );
    let list_item = desc
        .models
        .iter()
        .find(|m| m.name == "ListItem")
        .expect("ListItem model");
    assert!(!list_item.adoptable());
    let methods: Vec<&str> = list_item.methods.iter().map(|m| m.name).collect();
    assert_eq!(methods, vec!["index", "id", "is_active", "is_selected"]);
}
#[test]
fn navigation_path_and_stack_are_described_and_run_through_thunks() {
    use mirui::api::{DynValue, ParamKind};
    use mirui::ui::widgets::{NavigationPath, NavigationStack};

    let r = registry();
    let path_model = r
        .find_model("mirui", "NavigationPath")
        .expect("NavigationPath model");
    assert_eq!(path_model.generics.len(), 1);
    assert_eq!(path_model.generics[0].name, "R");
    assert_eq!(
        path_model.generics[0].kind,
        ParamKind::Value {
            eq: false,
            ord: false,
        }
    );
    assert!(path_model.adoptable());
    let expected = [
        "len", "is_empty", "capacity", "revision", "top", "push", "pop", "clear",
    ];
    let methods: Vec<&str> = path_model.methods.iter().map(|m| m.name).collect();
    let prepared: Vec<&str> = path_model.prepared.iter().map(|m| m.name).collect();
    assert_eq!(methods, expected);
    assert_eq!(prepared, expected);
    assert_eq!(
        path_model
            .constructors
            .iter()
            .map(|c| c.name)
            .collect::<Vec<_>>(),
        vec!["with_capacity"]
    );

    let find = |pred: &mut dyn FnMut(CallableRef) -> bool| -> u32 {
        let local = mirui::api::Mirui::description()
            .callables()
            .find_map(|(id, c)| pred(c).then_some(id))
            .expect("callable");
        link(&r, "mirui", local)
    };
    let ctor = find(
        &mut |c| matches!(c, CallableRef::ModelNew { model, item } if model.name == "NavigationPath" && item.name == "with_capacity"),
    );
    let adopt = find(
        &mut |c| matches!(c, CallableRef::ModelAdopt(model) if model.name == "NavigationPath"),
    );
    let m_id = |name: &str| {
        find(
            &mut |c| matches!(c, CallableRef::ModelMethod { model, item } if model.name == "NavigationPath" && item.name == name),
        )
    };
    let p_id = |name: &str| {
        find(
            &mut |c| matches!(c, CallableRef::ModelPrepared { model, item } if model.name == "NavigationPath" && item.name == name),
        )
    };
    let insert_stack = find(
        &mut |c| matches!(c, CallableRef::Fn { module, item } if module.path == "ui::widgets" && item.name == "insert_navigation_stack"),
    );
    let set_path = find(
        &mut |c| matches!(c, CallableRef::Fn { module, item } if module.path == "ui::widgets" && item.name == "set_stack_path"),
    );

    let route_slots = |v: u32| -> [Val; 8] {
        let mut s = [Val::from_bits(0); 8];
        s[0] = Val::u32(v);
        s
    };

    let mut handles = HandleTable::default();
    let mut app = mirui::app::App::headless(32, 32);
    let all = Caps::READ_WORLD.union(Caps::WRITE_WORLD);

    // Prepared local: with_capacity(2) -> push(7) -> top == Some(7) -> adopt.
    let mut prep = [Val::UNIT];
    {
        let mut cx = NativeCx::pure().with_handles(&mut handles);
        r.call(ctor, &mut cx, &[Val::u32(2)], &mut prep).unwrap();
    }
    let mut push_args = [Val::UNIT; 9];
    push_args[0] = prep[0];
    push_args[1..].copy_from_slice(&route_slots(7));
    let mut prep_push_out = [Val::UNIT; 4]; // updated handle + Result<(), NavigationError> (3 slots)
    {
        let mut cx = NativeCx::pure().with_handles(&mut handles);
        r.call(p_id("push"), &mut cx, &push_args, &mut prep_push_out)
            .unwrap();
    }
    assert_eq!(prep_push_out[1], Val::u32(0), "Ok(())");
    let mut top_out = [Val::UNIT; 9];
    {
        let mut cx = NativeCx::pure().with_handles(&mut handles);
        r.call(p_id("top"), &mut cx, &[prep_push_out[0]], &mut top_out)
            .unwrap();
    }
    assert_eq!(top_out[0], Val::u32(1), "Some");
    assert_eq!(top_out[1], Val::u32(7));

    // Adopt into World as a registered NavigationPath<DynValue<0>> model.
    let mut handle = [Val::UNIT];
    {
        let mut cx = NativeCx::new(&mut app.world, all).with_handles(&mut handles);
        r.call(adopt, &mut cx, &[prep_push_out[0]], &mut handle)
            .unwrap();
    }

    // Handle methods: len == 1, is_empty == false, push(9) -> Ok, push(11) -> Err(Capacity(2)).
    let mut one = [Val::UNIT];
    {
        let mut cx = NativeCx::new(&mut app.world, all).with_handles(&mut handles);
        r.call(m_id("len"), &mut cx, &handle, &mut one).unwrap();
        assert_eq!(one[0], Val::u32(1));
        r.call(m_id("is_empty"), &mut cx, &handle, &mut one)
            .unwrap();
        assert_eq!(one[0], Val::bool(false));

        let mut args = [Val::UNIT; 9];
        args[0] = handle[0];
        args[1..].copy_from_slice(&route_slots(9));
        let mut res = [Val::UNIT; 3];
        r.call(m_id("push"), &mut cx, &args, &mut res).unwrap();
        assert_eq!(res[0], Val::u32(0), "second push Ok");

        args[1..].copy_from_slice(&route_slots(11));
        r.call(m_id("push"), &mut cx, &args, &mut res).unwrap();
        assert_eq!(res[0], Val::u32(1), "third push Err");
        assert_eq!(res[1], Val::u32(0), "NavigationError::Capacity tag");
        assert_eq!(res[2], Val::u32(2), "NavigationError::Capacity(2)");

        r.call(m_id("top"), &mut cx, &handle, &mut top_out).unwrap();
        assert_eq!((top_out[0], top_out[1]), (Val::u32(1), Val::u32(9)));

        r.call(m_id("pop"), &mut cx, &handle, &mut res).unwrap();
        assert_eq!(res[0], Val::u32(0));
        r.call(m_id("top"), &mut cx, &handle, &mut top_out).unwrap();
        assert_eq!((top_out[0], top_out[1]), (Val::u32(1), Val::u32(7)));

        r.call(m_id("clear"), &mut cx, &handle, &mut res).unwrap();
        assert_eq!(res[0], Val::u32(0));
        r.call(m_id("top"), &mut cx, &handle, &mut top_out).unwrap();
        assert_eq!(top_out[0], Val::u32(0), "None after clear");
    }

    // Bind handle onto a NavigationStack<DynValue<0>> via set_stack_path.
    let stack = app.world.spawn_empty();
    {
        let mut cx = NativeCx::new(&mut app.world, all).with_handles(&mut handles);
        r.call(insert_stack, &mut cx, &[Val::from_entity(stack)], &mut [])
            .unwrap();
        r.call(
            set_path,
            &mut cx,
            &[Val::from_entity(stack), Val::u32(1), handle[0]],
            &mut [],
        )
        .unwrap();
    }
    let bound = app
        .world
        .get::<NavigationStack<DynValue<0>>>(stack)
        .expect("NavigationStack");
    assert!(bound.path.is_some());
    let _ = NavigationPath::<u32>::with_capacity(1);
}
#[test]
fn fixed_color_point_rect_dimension_through_thunks() {
    let r = registry();
    let half = call(
        &r,
        method(&r, "mirui", "Fixed", "from_ratio"),
        &[Val::i32(1), Val::i32(2)],
        1,
    );
    assert_eq!(half[0].as_fixed().unwrap(), Fixed::from_ratio(1, 2));

    let pi = r.find_const("mirui", "Fixed", "PI").unwrap();
    let pi = call(&r, link(&r, "mirui", pi.id.unwrap()), &[], 1);
    assert_eq!(pi[0].as_fixed().unwrap(), Fixed::PI);

    let sin = call(
        &r,
        method(&r, "mirui", "Fixed", "sin_deg"),
        &[Val::fixed(Fixed::from_int(30))],
        1,
    );
    assert_eq!(
        sin[0].as_fixed().unwrap(),
        Fixed::sin_deg(Fixed::from_int(30))
    );

    let sum = call(
        &r,
        method(&r, "mirui", "Fixed", "add"),
        &[Val::fixed(Fixed::ONE), Val::fixed(Fixed::HALF)],
        1,
    );
    assert_eq!(sum[0].as_fixed().unwrap(), Fixed::ONE + Fixed::HALF);

    let lerp = call(
        &r,
        method(&r, "mirui", "Color", "lerp"),
        &[
            Val::color(Color::rgb(0, 0, 0)),
            Val::color(Color::rgb(200, 100, 50)),
            Val::fixed(Fixed::HALF),
        ],
        1,
    );
    assert_eq!(
        lerp[0].as_color().unwrap(),
        Color::lerp(Color::rgb(0, 0, 0), Color::rgb(200, 100, 50), Fixed::HALF)
    );

    let red = call(
        &r,
        method(&r, "mirui", "Color", "r"),
        &[Val::color(Color::rgb(7, 8, 9))],
        1,
    );
    assert_eq!(red[0].as_u32().unwrap(), 7);
    let set = call(
        &r,
        method(&r, "mirui", "Color", "set_g"),
        &[Val::color(Color::rgb(7, 8, 9)), Val::u32(99)],
        1,
    );
    assert_eq!(set[0].as_color().unwrap(), Color::rgb(7, 99, 9));

    let point = call(
        &r,
        method(&r, "mirui", "Point", "new"),
        &[Val::fixed(Fixed::ONE), Val::fixed(Fixed::HALF)],
        2,
    );
    assert_eq!(point[1].as_fixed().unwrap(), Fixed::HALF);

    let a = [
        Val::fixed(Fixed::ZERO),
        Val::fixed(Fixed::ZERO),
        Val::fixed(Fixed::from_int(4)),
        Val::fixed(Fixed::from_int(4)),
    ];
    let b = [
        Val::fixed(Fixed::from_int(2)),
        Val::fixed(Fixed::from_int(2)),
        Val::fixed(Fixed::from_int(4)),
        Val::fixed(Fixed::from_int(4)),
    ];
    let inter = call(
        &r,
        method(&r, "mirui", "Rect", "intersect"),
        &[a, b].concat(),
        5,
    );
    assert_eq!(inter[0].as_u32().unwrap(), 1, "Some");
    assert_eq!(inter[3].as_fixed().unwrap(), Fixed::from_int(2));

    let pct = call(
        &r,
        method(&r, "mirui", "Dimension", "percent"),
        &[Val::i32(50)],
        2,
    );
    assert_eq!(pct[0].as_u32().unwrap(), 1, "Percent is the second variant");
    assert_eq!(pct[1].as_fixed().unwrap(), Fixed::from_int(50));
}
#[test]
fn signal_get_set_through_handles() {
    let r = registry();
    let mut handles = HandleTable::new();
    let signal = mirui::core::reactive::Signal::new(5i32);
    let slot =
        mirvm::native::NativeHandles::put(&mut handles, std::rc::Rc::new(signal.clone())).unwrap();
    let set = r
        .find_callable("mirui", &mut |c| {
            matches!(c, CallableRef::Method { owner, item }
                if item.name == "set"
                    && matches!(owner.self_ty, mirui::api::TyRef::Named(p)
                        if p.name == "Signal" && p.args == [mirui::api::TyRef::I32]))
        })
        .unwrap();
    let set = link(&r, "mirui", set.id.unwrap());
    let mut cx = NativeCx::pure().with_handles(&mut handles);
    r.call(set, &mut cx, &[slot, Val::i32(9)], &mut []).unwrap();
    assert_eq!(signal.get_untracked(), 9);

    // `Signal<String>` takes and gives its text through string slots.
    use mirui::api::ApiType;
    use mirui::core::reactive::Signal;
    let text = Signal::new(String::from("old"));
    let mut strings = Strings::default();
    let slot =
        mirvm::native::NativeHandles::put(&mut handles, std::rc::Rc::new(text.clone())).unwrap();
    let ty = <Signal<String> as ApiType>::TY;
    let set = r.find_method_of(&ty, "set", &mut |_| true).unwrap();
    let get = r.find_method_of(&ty, "get", &mut |_| true).unwrap();
    let (set, get) = (
        link(&r, "mirui", set.id.unwrap()),
        link(&r, "mirui", get.id.unwrap()),
    );
    let new = strings.alloc("new").unwrap();
    let mut cx = NativeCx::pure()
        .with_handles(&mut handles)
        .with_strings(&mut strings);
    r.call(set, &mut cx, &[slot, new], &mut []).unwrap();
    let mut out = [Val::UNIT];
    r.call(get, &mut cx, &[slot], &mut out).unwrap();
    assert_eq!(text.get_untracked(), "new");
    assert_eq!(strings.read(out[0]).unwrap(), "new");

    // `clone` shares the signal, as native's does.
    let ty = <Signal<i32> as ApiType>::TY;
    let clone = r.find_method_of(&ty, "clone", &mut |_| true).unwrap();
    let clone = link(&r, "mirui", clone.id.unwrap());
    let original =
        mirvm::native::NativeHandles::put(&mut handles, std::rc::Rc::new(signal.clone())).unwrap();
    let mut cx = NativeCx::pure().with_handles(&mut handles);
    let mut shared = [Val::UNIT];
    r.call(clone, &mut cx, &[original], &mut shared).unwrap();
    assert_ne!(shared[0], original);
    let set_i32 = r
        .find_method_of(&ty, "set", &mut |_| true)
        .map(|e| link(&r, "mirui", e.id.unwrap()))
        .unwrap();
    r.call(set_i32, &mut cx, &[shared[0], Val::i32(4)], &mut [])
        .unwrap();
    assert_eq!(signal.get_untracked(), 4);
}
#[test]
fn extension_value_types_methods_and_functions() {
    let r = registry();
    let v = call(
        &r,
        method(&r, "ext_a", "Vec2", "new"),
        &[Val::i32(3), Val::i32(4)],
        2,
    );
    let len2 = call(&r, method(&r, "ext_a", "Vec2", "len2"), &v, 2);
    assert_eq!(len2, [Val::word(25), Val::word(0)]);

    // `&mut self`: the updated receiver comes first, then the return value.
    let scaled = call(
        &r,
        method(&r, "ext_a", "Vec2", "scale"),
        &[v[0], v[1], Val::i32(2)],
        3,
    );
    assert_eq!(scaled[0].as_i32().unwrap(), 6);
    assert!(scaled[2].as_bool().unwrap());

    let unit = r.find_const("ext_a", "Vec2", "UNIT").unwrap();
    let unit = call(&r, link(&r, "ext_a", unit.id.unwrap()), &[], 2);
    let sum = call(
        &r,
        method(&r, "ext_a", "Vec2", "add"),
        &[v[0], v[1], unit[0], unit[1]],
        2,
    );
    assert_eq!(sum[1].as_i32().unwrap(), 5);

    // Box { w: 2, h: 5 }: tag 2, then the payload.
    let area = call(
        &r,
        method(&r, "ext_a", "Shape", "area"),
        &[Val::u32(2), Val::i32(2), Val::i32(5)],
        2,
    );
    assert_eq!(area[1].as_i32().unwrap(), 10);
    let none = call(
        &r,
        method(&r, "ext_a", "Shape", "area"),
        &[Val::u32(0), Val::UNIT, Val::UNIT],
        2,
    );
    assert_eq!(none[0].as_u32().unwrap(), 0);

    let f = r.find_fn("ext_a", "native_bind::ext_a::dot").unwrap();
    assert_eq!(f.id.map(|_| ()), Some(()));
    let dot = call(
        &r,
        link(&r, "ext_a", f.id.unwrap()),
        &[Val::i32(1), Val::i32(2), Val::i32(3), Val::i32(4)],
        1,
    );
    assert_eq!(dot[0].as_i32().unwrap(), 11);

    let mut strings = Strings::default();
    let name = strings.alloc("dyn").unwrap();
    let greet = link(
        &r,
        "ext_a",
        r.find_fn("ext_a", "native_bind::ext_a::greet")
            .unwrap()
            .id
            .unwrap(),
    );
    let mut out = [Val::UNIT];
    let mut cx = NativeCx::pure().with_strings(&mut strings);
    r.call(greet, &mut cx, &[name], &mut out).unwrap();
    assert_eq!(strings.read(out[0]).unwrap(), "hello dyn");
}
#[test]
fn capability_bits_gate_world_and_io() {
    let r = registry();
    let count = r
        .find_fn("ext_a", "native_bind::ext_a::score_value")
        .unwrap();
    let CallableRef::Fn { item: desc, .. } = count.item else {
        panic!()
    };
    assert_eq!(desc.caps, Caps::READ_WORLD);
    let sensor = r
        .find_fn("ext_a", "native_bind::ext_a::read_sensor")
        .unwrap();
    let CallableRef::Fn { item: desc, .. } = sensor.item else {
        panic!()
    };
    assert_eq!(desc.caps, Caps::IO);

    let index = link(&r, "ext_a", count.id.unwrap());
    let mut world = World::new();
    world.insert_resource(ext_a::Score(17));
    let mut out = [Val::UNIT];
    let denied = r.call(
        index,
        &mut NativeCx::new(&mut world, Caps::PURE),
        &[],
        &mut out,
    );
    assert_eq!(
        denied,
        Err(Trap::CapabilityDenied {
            required: Caps::READ_WORLD.0
        })
    );
    r.call(
        index,
        &mut NativeCx::new(&mut world, Caps::READ_WORLD),
        &[],
        &mut out,
    )
    .unwrap();
    assert_eq!(out[0].as_i32().unwrap(), 17);
}
#[test]
fn resources_commands_events_components_widgets() {
    let r = registry();
    let mut world = World::new();
    world.insert_resource(ext_a::Score(1));
    let all = Caps::ALL;

    // Resource read / write.
    let get = r.find_resource("ext_a", "Score").unwrap().id.unwrap();
    let mut out = [Val::UNIT];
    r.call(
        link(&r, "ext_a", get),
        &mut NativeCx::new(&mut world, all),
        &[],
        &mut out,
    )
    .unwrap();
    assert_eq!(out[0].as_i32().unwrap(), 1);
    r.call(
        link(&r, "ext_a", get + 1),
        &mut NativeCx::new(&mut world, all),
        &[Val::i32(4)],
        &mut [],
    )
    .unwrap();
    assert_eq!(world.resource::<ext_a::Score>(), Some(&ext_a::Score(4)));

    // Extension command: staged, applied after the callback.
    let bump = link(
        &r,
        "ext_a",
        r.find_command("ext_a", "bump_score").unwrap().id.unwrap(),
    );
    mirui::api::__private::run_with_commands(&mut world, |world, commands| {
        let mut cx = NativeCx::new(world, all).with_commands(commands);
        r.call(bump, &mut cx, &[Val::i32(10)], &mut []).unwrap();
        assert_eq!(
            cx.world().unwrap().resource::<ext_a::Score>(),
            Some(&ext_a::Score(4))
        );
    })
    .unwrap();
    assert_eq!(world.resource::<ext_a::Score>(), Some(&ext_a::Score(14)));

    // Event payload of the event being dispatched.
    let payload = r.find_event("ext_a", "Pinged").unwrap().id.unwrap();
    let event = ext_a::Pinged {
        count: 2,
        at: ext_a::Vec2::new(5, 6),
    };
    let mut out = [Val::UNIT; 3];
    r.call(
        link(&r, "ext_a", payload),
        &mut NativeCx::pure().with_event(&event),
        &[],
        &mut out,
    )
    .unwrap();
    assert_eq!(out[2].as_i32().unwrap(), 6);

    // Widget spawn + prop apply.
    let parent = world.spawn_empty();
    let spawn = r.find_widget("ext_a", "Gauge").unwrap();
    assert_eq!(
        spawn.item.default_style,
        mirui_schema::widget::DefaultStyle::FillW
    );
    let mut out = [Val::UNIT];
    r.call(
        link(&r, "ext_a", spawn.id.unwrap()),
        &mut NativeCx::new(&mut world, all),
        &[Val::from_entity(parent)],
        &mut out,
    )
    .unwrap();
    let gauge = out[0].as_entity().unwrap();
    let tint = Color::rgb(1, 2, 3);
    r.call(
        link(&r, "ext_a", spawn.id.unwrap() + 2),
        &mut NativeCx::new(&mut world, all),
        &[
            Val::from_entity(gauge),
            Val::u32(1),
            Val::color(tint),
            Val::u32(0),
        ],
        &mut [],
    )
    .unwrap();
    assert_eq!(world.get::<ext_a::Gauge>(gauge).unwrap().tint, Some(tint));

    // Component: build the value, insert it through the command queue.
    let speed = r.find_component("ext_a", "Speed").unwrap().id.unwrap();
    let mut value = [Val::UNIT; 4];
    r.call(
        link(&r, "ext_a", speed),
        &mut NativeCx::pure(),
        &[Val::fixed(Fixed::ONE), Val::u32(1), Val::i32(2), Val::UNIT],
        &mut value,
    )
    .unwrap();
    let insert = link(&r, "ext_a", speed + 1);
    let args = [&[Val::from_entity(gauge)][..], &value[..]].concat();
    mirui::api::__private::run_with_commands(&mut world, |world, commands| {
        let mut cx = NativeCx::new(world, all).with_commands(commands);
        r.call(insert, &mut cx, &args, &mut []).unwrap();
    })
    .unwrap();
    assert_eq!(
        world.get::<ext_a::Speed>(gauge),
        Some(&ext_a::Speed {
            v: Fixed::ONE,
            shape: ext_a::Shape::Circle(2)
        })
    );
}
#[test]
fn marker_props_apply_like_native_property_writes() {
    use mirui::api::PropMode;
    use mirui::ui::property::{apply_to_world, prop};
    let r = registry();
    let all = Caps::ALL;
    let mut world = World::new();
    let parent = world.spawn_empty();
    let spawn = r.find_widget("ext_a", "Dial").unwrap();
    let mut out = [Val::UNIT];
    r.call(
        link(&r, "ext_a", spawn.id.unwrap()),
        &mut NativeCx::new(&mut world, all),
        &[Val::from_entity(parent)],
        &mut out,
    )
    .unwrap();
    let dial = out[0].as_entity().unwrap();
    // The custom spawn function ran.
    assert_eq!(world.get::<ext_a::Dial>(dial).unwrap().level, 7);

    let apply = |world: &mut World, widget: &str, name: &str, e, value: Val, mode: PropMode| {
        let entry = r.find_prop("ext_a", widget, name).unwrap();
        r.call(
            link(&r, "ext_a", entry.id.unwrap()),
            &mut NativeCx::new(world, all),
            &[Val::from_entity(e), value, Val::u32(mode as u32)],
            &mut [],
        )
        .unwrap();
        entry.item
    };
    let level = apply(
        &mut world,
        "Dial",
        "level",
        dial,
        Val::i32(3),
        PropMode::Set,
    );
    assert!(level.reactive && !level.responsive);
    assert_eq!(world.get::<ext_a::Dial>(dial).unwrap().level, 3);
    apply(
        &mut world,
        "Dial",
        "level",
        dial,
        Val::i32(4),
        PropMode::BindInitial,
    );
    assert_eq!(
        world.get::<ext_a::Dial>(dial).unwrap().bound,
        Some((4, true))
    );
    apply(
        &mut world,
        "Dial",
        "level",
        dial,
        Val::i32(5),
        PropMode::BindUpdate,
    );
    assert_eq!(
        world.get::<ext_a::Dial>(dial).unwrap().bound,
        Some((5, false))
    );

    // A mirui marker, own and common: the same state as the native write.
    let twin = mirui::api::__private::spawn_widget::<ext_a::Dial>(&mut world, parent);
    apply(
        &mut world,
        "Dial",
        "opacity",
        dial,
        Val::u32(128),
        PropMode::Set,
    );
    apply_to_world::<prop::Opacity>(&mut world, twin, 128);
    let rot = Fixed::from_int(30);
    // `rotate_deg` is common: found for every widget of the namespace.
    let common = apply(
        &mut world,
        "Gauge",
        "rotate_deg",
        dial,
        Val::fixed(rot),
        PropMode::Set,
    );
    assert!(common.responsive);
    apply_to_world::<prop::RotateDeg>(&mut world, twin, rot);
    let style = |e| format!("{:?}", world.get::<mirui::ui::Style>(e).unwrap());
    assert_eq!(style(dial), style(twin));
    assert!(r.find_prop("ext_a", "Nope", "rotate_deg").is_none());
    // A bad mode traps instead of guessing.
    let entry = r.find_prop("ext_a", "Dial", "level").unwrap();
    assert!(
        r.call(
            link(&r, "ext_a", entry.id.unwrap()),
            &mut NativeCx::new(&mut world, all),
            &[Val::from_entity(dial), Val::i32(1), Val::u32(9)],
            &mut [],
        )
        .is_err()
    );
}
#[test]
fn builtin_widgets_spawn_and_apply_props_like_native() {
    use mirui::api::PropMode;
    use mirui::ui::property::{apply_to_world, prop};
    use mirui::ui::widgets::Slider;
    use mirui_schema::prop::BUILTIN_PROPS;
    use mirui_schema::widget::{BUILTIN_WIDGETS, WidgetId};
    let r = registry();
    let desc = mirui::api::Mirui::description();

    // Every built-in widget: same layout defaults as the schema table, and
    // the spawned entity matches the canonical widget scaffolding.
    assert_eq!(desc.widgets.len(), BUILTIN_WIDGETS.len());
    for schema in BUILTIN_WIDGETS {
        let w = r.find_widget("mirui", schema.name).unwrap();
        assert_eq!(w.item.default_style, schema.default_style);
        assert_eq!(w.id.is_some(), schema.required_input().is_none());
        assert!(!w.item.can_insert);
        if schema.required_input().is_some() {
            continue;
        }
        let mut world = World::new();
        let parent = world.spawn_empty();
        let mut out = [Val::UNIT];
        r.call(
            link(&r, "mirui", w.id.unwrap()),
            &mut NativeCx::new(&mut world, Caps::ALL),
            &[Val::from_entity(parent)],
            &mut out,
        )
        .unwrap();
        let dynamic = out[0].as_entity().unwrap();
        let native =
            mirvm::linker::spawn_widget_entity(&mut world, parent, schema.default_style, |w, e| {
                if schema.scroll_container {
                    mirui::__macro_support::init_scroll_container(w, e);
                }
                if schema.is_grid_container() {
                    mirui::__macro_support::init_grid_container(w, e);
                }
                if schema.id == WidgetId::Button {
                    w.insert(e, mirui::ui::widgets::Button::default());
                }
                if matches!(
                    schema.id,
                    WidgetId::Button
                        | WidgetId::Switch
                        | WidgetId::Checkbox
                        | WidgetId::Slider
                        | WidgetId::TextInput
                ) {
                    w.insert(e, mirui::ui::HitTarget);
                }
            });
        let style = |e| format!("{:?}", world.get::<mirui::ui::Style>(e).unwrap());
        assert_eq!(style(dynamic), style(native), "{}", schema.name);
        assert_eq!(
            world.has::<mirui::ui::HitTarget>(dynamic),
            world.has::<mirui::ui::HitTarget>(native),
            "{}",
            schema.name
        );
    }

    // Described props carry the schema table's flags.
    for p in BUILTIN_PROPS {
        let found: Vec<_> = if p.widgets.is_empty() {
            desc.common_props
                .iter()
                .filter(|d| d.name == p.attr_name)
                .collect()
        } else {
            p.widgets
                .iter()
                .filter_map(|w| r.find_prop("mirui", w, p.attr_name))
                .map(|e| e.item)
                .collect()
        };
        for d in found {
            assert_eq!(d.responsive, p.supports_responsive, "{}", p.attr_name);
            assert_eq!(d.reactive, p.supports_reactive, "{}", p.attr_name);
        }
    }

    // Slider range, value and a common prop: the thunk writes leave the
    // same state as native `apply_to_world`.
    let mut world = World::new();
    let parent = world.spawn_empty();
    let spawn = r.find_widget("mirui", "Slider").unwrap();
    let mut out = [Val::UNIT];
    r.call(
        link(&r, "mirui", spawn.id.unwrap()),
        &mut NativeCx::new(&mut world, Caps::ALL),
        &[Val::from_entity(parent)],
        &mut out,
    )
    .unwrap();
    let dynamic = out[0].as_entity().unwrap();
    let native = mirui::ui::widgets::builtin::spawn_slider(&mut world, parent);
    let mut set = |name: &str, value: Val| {
        let p = r.find_prop("mirui", "Slider", name).unwrap();
        r.call(
            link(&r, "mirui", p.id.unwrap()),
            &mut NativeCx::new(&mut world, Caps::ALL),
            &[
                Val::from_entity(dynamic),
                value,
                Val::u32(PropMode::Set as u32),
            ],
            &mut [],
        )
        .unwrap();
    };
    let (lo, hi, v) = (
        Fixed::from_int(10),
        Fixed::from_int(20),
        Fixed::from_int(15),
    );
    set("min", Val::fixed(lo));
    set("max", Val::fixed(hi));
    set("value", Val::fixed(v));
    set("opacity", Val::u32(100));
    set("rotate_deg", Val::fixed(Fixed::from_int(45)));
    apply_to_world::<prop::SliderMin>(&mut world, native, lo);
    apply_to_world::<prop::SliderMax>(&mut world, native, hi);
    apply_to_world::<prop::SliderValue>(&mut world, native, v);
    apply_to_world::<prop::Opacity>(&mut world, native, 100);
    apply_to_world::<prop::RotateDeg>(&mut world, native, Fixed::from_int(45));
    let slider = |e| {
        let s = world.get::<Slider>(e).unwrap();
        (s.min, s.max, s.value)
    };
    assert_eq!(slider(dynamic), slider(native));
    assert_eq!(slider(dynamic), (lo, hi, v));
    let style = |e| format!("{:?}", world.get::<mirui::ui::Style>(e).unwrap());
    assert_eq!(style(dynamic), style(native));
    for name in [
        "SliderValueChanged",
        "SliderDragStarted",
        "SliderDragEnded",
        "SliderDragCancelled",
    ] {
        assert_eq!(
            r.find_event("mirui", name).unwrap().item.source,
            mirui::api::EventSourceDesc::Widget("Slider")
        );
    }
}
#[test]
fn builtin_opaque_prop_values_apply_like_native() {
    use mirui::api::PropMode;
    use mirui::ui::property::{apply_to_world, prop};
    use mirui::ui::widgets::{ParagraphStyle, Text, TextWrap};
    use mirvm::native::NativeHandles;
    let r = registry();
    let mut world = World::new();
    let parent = world.spawn_empty();
    let dynamic = mirui::ui::widgets::builtin::spawn_text(&mut world, parent);
    let native = mirui::ui::widgets::builtin::spawn_text(&mut world, parent);
    let style = ParagraphStyle::label_end().with_wrap(TextWrap::NoWrap);
    let mut handles = HandleTable::new();
    let handle = handles.put(std::rc::Rc::new(style.clone())).unwrap();
    let p = r.find_prop("mirui", "Text", "paragraph").unwrap();
    assert!(p.item.responsive);
    r.call(
        link(&r, "mirui", p.id.unwrap()),
        &mut NativeCx::new(&mut world, Caps::ALL).with_handles(&mut handles),
        &[
            Val::from_entity(dynamic),
            handle,
            Val::u32(PropMode::Set as u32),
        ],
        &mut [],
    )
    .unwrap();
    apply_to_world::<prop::Paragraph>(&mut world, native, style);
    let para = |e| world.get::<Text>(e).unwrap().paragraph().clone();
    assert_eq!(para(dynamic), para(native));
}
#[test]
fn style_presets_are_values_with_native_consts_and_merges() {
    use mirui::api::TyRef;
    use mirui::ui::StylePreset;
    use mirui::ui::style::StyleInput;
    use mirui::ui::widgets::Text;
    use mirvm::native::NativeHandles;
    let r = registry();
    let desc = mirui::api::Mirui::description();
    let preset = desc.find_type("StylePreset").unwrap();
    assert_eq!(
        preset.generics.iter().map(|g| g.name).collect::<Vec<_>>(),
        ["W"]
    );
    let mut handles = HandleTable::new();
    let get = |name: &str, handles: &mut HandleTable| {
        let c = r.find_const("mirui", "StylePreset", name).unwrap();
        let mut out = [Val::UNIT];
        let mut cx = NativeCx::pure().with_handles(handles);
        r.call(link(&r, "mirui", c.id.unwrap()), &mut cx, &[], &mut out)
            .unwrap();
        out[0]
    };
    let fill = get("FILL", &mut handles);
    let center = get("CENTER", &mut handles);
    // `<StylePreset as StyleMerge<StylePreset<W>>>::merge_preset`, the impl
    // `with` calls, picked by the argument's type.
    const PRESET: TyRef = <StylePreset as mirui::api::ApiType>::TY;
    let merge = |other: TyRef| method_of(&r, PRESET, "merge_preset", Some(other));
    let mut out = [Val::UNIT];
    let mut cx = NativeCx::pure().with_handles(&mut handles);
    r.call(merge(PRESET), &mut cx, &[fill, center], &mut out)
        .unwrap();
    let merged = handles
        .get(out[0])
        .unwrap()
        .downcast_ref::<StylePreset>()
        .unwrap()
        .clone();
    let fields = |p: StylePreset| <StylePreset as StyleInput<Text>>::fields(p);
    assert_eq!(
        fields(merged),
        fields(StylePreset::FILL.with(StylePreset::CENTER))
    );
    for name in [
        "FILL", "FILL_W", "FILL_H", "EXPAND", "OVERLAY", "CENTER", "FIXED",
    ] {
        assert!(
            r.find_const("mirui", "StylePreset", name).is_some(),
            "{name}"
        );
    }
    assert!(
        r.find_method("mirui", "StylePreset", "with_enter")
            .is_some()
    );
}
#[test]
fn opaque_fields_get_and_set_like_native_field_access() {
    use mirui::ui::layout::{AlignItems, Position};
    use mirui::ui::style::{StyleFields, TransformStyleFields};
    use mirvm::native::NativeHandles;
    let r = registry();
    let mut handles = HandleTable::new();
    let mut call_h = |index: u32, args: &[Val], out_len: usize| {
        let mut out = vec![Val::UNIT; out_len];
        let mut cx = NativeCx::pure().with_handles(&mut handles);
        r.call(index, &mut cx, args, &mut out).unwrap();
        out
    };
    let empty = |ty: &str| {
        link(
            &r,
            "mirui",
            r.find_const("mirui", ty, "EMPTY").unwrap().id.unwrap(),
        )
    };
    let fields = call_h(empty("StyleFields"), &[], 1)[0];
    let transform = call_h(empty("TransformStyleFields"), &[], 1)[0];

    // `fields.align = Some(AlignItems::Center)`: the setter hands back the
    // updated handle for the receiver.
    let set = |name: &str| method(&r, "mirui", "StyleFields", name);
    let fields = call_h(
        set("set_align"),
        &[fields, Val::u32(1), Val::u32(AlignItems::Center as u32)],
        1,
    )[0];
    let fields = call_h(
        set("set_position"),
        &[fields, Val::u32(1), Val::u32(Position::Absolute as u32)],
        1,
    )[0];
    let transform = call_h(
        method(&r, "mirui", "TransformStyleFields", "set_opacity"),
        &[transform, Val::u32(1), Val::u32(128)],
        1,
    )[0];
    let fields = call_h(set("set_transform"), &[fields, transform], 1)[0];
    // Setters change the object in place and hand back the same handle.
    for _ in 0..300 {
        let again = call_h(
            set("set_align"),
            &[fields, Val::u32(1), Val::u32(AlignItems::Center as u32)],
            1,
        )[0];
        assert_eq!(again, fields);
    }
    let align = call_h(method(&r, "mirui", "StyleFields", "align"), &[fields], 2);
    assert_eq!(align, [Val::u32(1), Val::u32(AlignItems::Center as u32)]);
    let clip = call_h(
        method(&r, "mirui", "StyleFields", "clip_children"),
        &[fields],
        2,
    );
    assert_eq!(clip[0], Val::u32(0));

    let mut native = StyleFields::EMPTY;
    native.align = Some(AlignItems::Center);
    native.position = Some(Position::Absolute);
    native.transform = TransformStyleFields {
        opacity: Some(128),
        ..TransformStyleFields::EMPTY
    };
    // `EMPTY` twice; no setter added a handle.
    assert_eq!(handles.len(), 2);
    let thunk = handles
        .get(fields)
        .unwrap()
        .downcast_ref::<StyleFields>()
        .unwrap()
        .clone();
    assert_eq!(thunk, native);
}
#[test]
fn style_presets_build_from_fields_transitions_and_presence() {
    use mirui::anim::{AnimSlot, Presence, PresencePhase, SNAPPY, Transition};
    use mirui::api::{ApiValue, TyRef};
    use mirui::types::Dimension;
    use mirui::ui::StylePreset;
    use mirui::ui::style::StyleFields;
    use mirui::ui::widgets::{ParagraphStyle, Text};
    use mirvm::native::{NativeHandles, VmAbi};

    let r = registry();
    let d = r
        .descriptions()
        .iter()
        .find(|d| d.namespace == "mirui")
        .unwrap();
    // The method `name` on `StylePreset<target>` (`()` for the plain one).
    let on = |target: &str, name: &str| {
        d.callables()
            .find_map(|(id, c)| match c {
                CallableRef::Method { owner, item }
                    if item.name == name
                        && matches!(owner.self_ty, TyRef::Named(p) if p.name == "StylePreset"
                        && p.args.first().is_some_and(|a| match a {
                            TyRef::Named(t) => t.name == target,
                            TyRef::Unit => target == "()",
                            _ => false,
                        })) =>
                {
                    Some(link(&r, "mirui", id))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("StylePreset<{target}>::{name}"))
    };
    let from_common = method(&r, "mirui", "StylePreset", "from_common");

    let mut common = StyleFields::EMPTY;
    common.width = Some(Dimension::px(40));
    let transition = SNAPPY;
    let presence = Presence::new(SNAPPY).fade();
    let paragraph = ParagraphStyle::new();

    let mut handles = HandleTable::new();
    let mut cx = NativeCx::pure().with_handles(&mut handles);
    fn encode<T: ApiValue>(cx: &mut NativeCx, value: T) -> Vec<Val> {
        let mut out = vec![Val::UNIT; T::SLOTS];
        value.write::<VmAbi>(cx, &mut out).unwrap();
        out
    }
    let fields = encode(&mut cx, common.clone())[0];
    let t = encode(&mut cx, transition);
    let p = encode(&mut cx, presence)[0];
    let build = |cx: &mut NativeCx, target: &str, start: Val| {
        let mut args = vec![start, Val::u32(AnimSlot::Width as u32)];
        args.extend_from_slice(&t);
        let mut out = [Val::UNIT];
        r.call(on(target, "with_transition"), cx, &args, &mut out)
            .unwrap();
        let mut next = [Val::UNIT];
        r.call(on(target, "with_enter"), cx, &[out[0], p], &mut next)
            .unwrap();
        next[0]
    };

    // style!(width: 40, animate: (width = SNAPPY), enter: ..)
    let mut start = [Val::UNIT];
    r.call(from_common, &mut cx, &[fields], &mut start).unwrap();
    let plain = build(&mut cx, "()", start[0]);
    // The same with a Text paragraph.
    let para = encode(&mut cx, paragraph.clone())[0];
    let mut start = [Val::UNIT];
    r.call(
        on("Text", "from_text"),
        &mut cx,
        &[fields, para],
        &mut start,
    )
    .unwrap();
    let text = build(&mut cx, "Text", start[0]);

    let transitions: &'static [(AnimSlot, Transition)] = &[(AnimSlot::Width, SNAPPY)];
    let poses: &'static [(PresencePhase, Presence)] =
        const { &[(PresencePhase::Enter, Presence::new(SNAPPY).fade())] };
    let native_plain = StylePreset::from_common_parts(common.clone(), transitions, poses);
    let native_text = StylePreset::<Text>::from_text_parts(common, paragraph, transitions, poses);
    let held = |v: Val| handles.get(v).unwrap();
    assert_eq!(
        held(plain).downcast_ref::<StylePreset>().unwrap(),
        &native_plain
    );
    assert_eq!(
        held(text).downcast_ref::<StylePreset<Text>>().unwrap(),
        &native_text
    );
}
#[test]
fn same_local_ids_in_two_namespaces_do_not_collide() {
    let r = registry();
    let a = r.find_fn("ext_a", "native_bind::ext_a::dot").unwrap();
    let b = r.find_fn("ext_b", "native_bind::ext_b::dot").unwrap();
    let deps = [
        r.dependency("ext_a").unwrap(),
        r.dependency("ext_b").unwrap(),
    ];
    let linked = r
        .link(
            &deps,
            &[
                NativeImport {
                    dependency: 0,
                    local_id: a.id.unwrap(),
                },
                NativeImport {
                    dependency: 1,
                    local_id: b.id.unwrap(),
                },
            ],
        )
        .unwrap();
    assert_ne!(linked[0], linked[1]);
    let args = [Val::i32(1), Val::i32(2), Val::i32(3), Val::i32(4)];
    assert_eq!(call(&r, linked[0], &args, 1)[0].as_i32().unwrap(), 11);
    assert_eq!(call(&r, linked[1], &args, 1)[0].as_i32().unwrap(), -2);
    // Both describe `Vec2`; each type stays in its own namespace.
    assert!(r.find_type("ext_a", "Vec2").is_some());
    assert!(r.find_type("ext_b", "Vec2").is_some());

    let mut dup = NativeRegistry::new();
    dup.register::<ext_a::ExtA>().unwrap();
    assert_eq!(
        dup.register::<ext_a::ExtA>(),
        Err(NativeLinkError::DuplicateNamespace("ext_a".into()))
    );
}

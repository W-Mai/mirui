use super::*;

#[test]
fn fingerprint_mismatch_and_missing_namespace_rejected_at_load() {
    let r = registry();
    let good = r.dependency("ext_a").unwrap();
    let stale = NativeDependency {
        fingerprint: good.fingerprint ^ 1,
        ..good
    };
    let import = [NativeImport {
        dependency: 0,
        local_id: 0,
    }];
    assert!(matches!(
        r.link(&[stale], &import),
        Err(NativeLinkError::FingerprintMismatch { .. })
    ));
    let missing = NativeDependency {
        namespace: "ext_c",
        ..good
    };
    assert_eq!(
        r.link(&[missing], &import),
        Err(NativeLinkError::MissingNamespace("ext_c".into()))
    );
    let out_of_range = [NativeImport {
        dependency: 0,
        local_id: u16::MAX,
    }];
    assert!(matches!(
        r.link(&[good], &out_of_range),
        Err(NativeLinkError::BadImport(_))
    ));
    // The extension's description differs from the other one.
    assert_ne!(good.fingerprint, r.dependency("ext_b").unwrap().fingerprint);
}
#[test]
fn description_files_round_trip_losslessly() {
    use mirui_schema::api::wire;
    for desc in [mirui::api::Mirui::description(), ext_a::ExtA::description()] {
        let bytes = wire::encode(desc);
        let decoded = wire::decode(&bytes).unwrap();
        assert_eq!(decoded, desc);
        assert_eq!(wire::encode(decoded), bytes);
    }
    let mut bytes = wire::encode(ext_a::ExtA::description());
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    assert!(wire::decode(&bytes).is_err());
    assert_eq!(wire::decode(b"nope"), Err(wire::WireError::Truncated));
}
#[test]
fn bounded_vec_methods_through_thunks() {
    let r = registry();
    let find = |name: &str| {
        let entry = r
            .find_callable("ext_a", &mut |c| {
                matches!(c, CallableRef::Method { owner, item }
                    if item.name == name
                        && matches!(owner.self_ty, mirui::api::TyRef::BoundedVec(_, 3)))
            })
            .unwrap();
        link(&r, "ext_a", entry.id.unwrap())
    };
    // Layout: length slot, then three element slots.
    let empty = call(&r, find("new"), &[], 4);
    assert_eq!(empty[0].as_u32().unwrap(), 0);
    // `push(&mut self, 7)`: updated receiver (4 slots), then Result<(), i32> (2 slots).
    let pushed = call(
        &r,
        find("push"),
        &[empty[0], empty[1], empty[2], empty[3], Val::i32(7)],
        6,
    );
    assert_eq!(pushed[0].as_u32().unwrap(), 1);
    assert_eq!(pushed[1].as_i32().unwrap(), 7);
    assert_eq!(pushed[4].as_u32().unwrap(), 0, "Ok");
    let full = [
        Val::u32(3),
        Val::i32(1),
        Val::i32(2),
        Val::i32(3),
        Val::i32(9),
    ];
    let rejected = call(&r, find("push"), &full, 6);
    assert_eq!(rejected[4].as_u32().unwrap(), 1, "Err");
    assert_eq!(rejected[5].as_i32().unwrap(), 9);
    let removed = call(
        &r,
        find("remove"),
        &[full[0], full[1], full[2], full[3], Val::u32(0)],
        5,
    );
    assert_eq!(removed[0].as_u32().unwrap(), 2);
    assert_eq!(removed[1].as_i32().unwrap(), 2);
    assert_eq!(removed[4].as_i32().unwrap(), 1);
}
#[test]
fn native_slot_counts_are_checked_before_decoding_or_writing() {
    let r = registry();
    let ratio = method(&r, "mirui", "Fixed", "from_ratio");
    let mut cx = NativeCx::pure();
    let sentinel = Val::u32(123);
    let mut output = [sentinel; 2];

    // Invalid slot tags would trap during decoding. Both counts take priority,
    // with the input count reported first when both are wrong.
    let inputs = [Val::UNIT; 3];
    for (argc, outc, expected, got) in [
        (0, 0, 2, 0),
        (1, 1, 2, 1),
        (3, 2, 2, 3),
        (2, 0, 1, 0),
        (2, 2, 1, 2),
    ] {
        assert_eq!(
            r.call(ratio, &mut cx, &inputs[..argc], &mut output[..outc]),
            Err(Trap::SlotCount { expected, got }),
        );
        assert_eq!(output, [sentinel; 2]);
    }
    assert_eq!(
        r.call(ratio, &mut cx, &inputs[..2], &mut output[..1]),
        Err(Trap::BadSlot { index: 0 }),
    );
    assert_eq!(output, [sentinel; 2]);
    r.call(
        ratio,
        &mut cx,
        &[Val::i32(1), Val::i32(2)],
        &mut output[..1],
    )
    .unwrap();
    assert_eq!(output, [Val::fixed(Fixed::from_ratio(1, 2)), sentinel]);
}
#[test]
fn checked_preconditions_trap_instead_of_panicking() {
    let r = registry();
    let fail = |index: u32, args: &[Val], out_len: usize| {
        let mut out = vec![Val::UNIT; out_len];
        r.call(index, &mut NativeCx::pure(), args, &mut out)
            .unwrap_err()
    };
    let zero = Val::fixed(Fixed::ZERO);
    assert_eq!(
        fail(
            method(&r, "mirui", "Fixed", "div"),
            &[Val::fixed(Fixed::ONE), zero],
            1
        ),
        Trap::DivideByZero
    );
    assert_eq!(
        fail(
            method(&r, "mirui", "Fixed", "from_ratio"),
            &[Val::i32(1), Val::i32(0)],
            1
        ),
        Trap::DivideByZero
    );
    assert_eq!(
        fail(
            method(&r, "mirui", "Fixed", "from_ratio"),
            &[Val::i32(i32::MAX), Val::i32(1)],
            1
        ),
        Trap::OutOfBounds
    );
    let unit = Val::fixed(Fixed::ONE);
    assert_eq!(
        fail(
            method(&r, "mirui", "Fixed", "map_range"),
            &[unit, unit, unit, zero, unit],
            1
        ),
        Trap::DivideByZero
    );

    let find = |name: &str| {
        let entry = r
            .find_callable("ext_a", &mut |c| {
                matches!(c, CallableRef::Method { owner, item }
                    if item.name == name
                        && matches!(owner.self_ty, mirui::api::TyRef::BoundedVec(_, 3)))
            })
            .unwrap();
        link(&r, "ext_a", entry.id.unwrap())
    };
    let two = [Val::u32(2), Val::i32(1), Val::i32(2), Val::i32(0)];
    let at = |i: u32| [two[0], two[1], two[2], two[3], Val::u32(i)];
    assert_eq!(fail(find("remove"), &at(2), 5), Trap::OutOfBounds);
    assert_eq!(fail(find("swap_remove"), &at(5), 5), Trap::OutOfBounds);
    let insert = [two[0], two[1], two[2], two[3], Val::u32(3), Val::i32(9)];
    assert_eq!(fail(find("insert"), &insert, 6), Trap::OutOfBounds);
}
#[test]
fn event_routes_options_and_component_builders() {
    use mirui::api::{RouteKind, TyRef};
    let r = registry();
    let pinged = r.find_event("ext_a", "Pinged").unwrap();
    assert_eq!(pinged.item.route, RouteKind::Notification);
    assert_eq!(pinged.item.result, TyRef::Unit);
    assert!(pinged.item.emittable);
    let poked = r.find_event("ext_a", "Poked").unwrap();
    assert_eq!(poked.item.route, RouteKind::Bubble);
    assert_eq!(poked.item.result, TyRef::Bool);
    assert!(!poked.item.emittable);
    assert_eq!(poked.item.options.len(), 1);
    assert_eq!(poked.item.options[0].name, "min");
    let options: ext_a::PokeOptions =
        mirui::input::event::contract::EventOptions::from_arguments((3,)).unwrap();
    assert_eq!(options.min, 3);
    // A host-emitted event has its payload reader and its binding callable.
    assert!(matches!(
        r.callable("ext_a", poked.id.unwrap() + 1),
        Some(CallableRef::EventBind(_))
    ));
    assert!(matches!(
        r.callable("ext_a", poked.id.unwrap() + 2),
        Some(CallableRef::WidgetSpawn(_))
    ));

    let trail = r.find_component("ext_a", "Trail").unwrap();
    assert_eq!(trail.item.params.len(), 1);
    assert_eq!(trail.item.params[0].name, "target");
    assert_eq!(trail.item.builders.len(), 1);
    assert_eq!(trail.item.builders[0].name, "with_fade");
    assert!(trail.item.supports_id_ref && trail.item.run_before_props);
    let id = trail.id.unwrap();
    let mut world = World::new();
    let target = world.spawn_empty();
    let host = world.spawn_empty();
    let mut built = [Val::UNIT; 2];
    r.call(
        link(&r, "ext_a", id),
        &mut NativeCx::pure(),
        &[Val::from_entity(target)],
        &mut built,
    )
    .unwrap();
    let mut faded = [Val::UNIT; 2];
    r.call(
        link(&r, "ext_a", id + 1),
        &mut NativeCx::pure(),
        &[built[0], built[1], Val::fixed(Fixed::HALF)],
        &mut faded,
    )
    .unwrap();
    let insert = link(&r, "ext_a", id + 2);
    mirui::api::__private::run_with_commands(&mut world, |world, commands| {
        let mut cx = NativeCx::new(world, Caps::ALL).with_commands(commands);
        let args = [Val::from_entity(host), faded[0], faded[1]];
        r.call(insert, &mut cx, &args, &mut []).unwrap();
    })
    .unwrap();
    assert_eq!(
        world.get::<ext_a::Trail>(host).map(ext_a::Trail::fade),
        Some(Fixed::HALF)
    );
}
#[test]
fn exported_models_and_composes_share_the_export_annotations() {
    use mirui::api::TyRef;
    use mirui::prelude::*;

    let mut r = Bindings::with_mirui();
    r.register::<ext_m::ExtM>().unwrap();
    let ns = "mirvm_runtime";
    let model = r.find_model(ns, "Counter").unwrap();
    let fields: Vec<_> = model.fields.iter().map(|f| f.name).collect();
    assert_eq!(fields, ["count", "step"]);
    let methods: Vec<_> = model.methods.iter().map(|m| m.name).collect();
    assert_eq!(methods, ["bump", "at"]);
    let handle_ty = TyRef::Named(mirui::api::TypePath::new(ns, "Counter"));
    let badge = r.find_compose(ns, "badge").unwrap();
    assert_eq!(badge.item.params[0].ty, handle_ty);
    assert_eq!(badge.item.params[1].ty, TyRef::I32);

    let mut app = App::headless(64, 64);
    let root = app.spawn_root().id();
    let counter = app
        .add_model(ext_m::Counter {
            count: 0,
            step: 3,
            history: Vec::new(),
        })
        .finish();
    let mut handles = HandleTable::new();
    let handle =
        mirvm::native::NativeHandles::put(&mut handles, std::rc::Rc::new(counter.clone())).unwrap();
    let method = |name: &str| {
        let entry = r
            .find_callable(
                ns,
                &mut |c| matches!(c, CallableRef::ModelMethod { item, .. } if item.name == name),
            )
            .unwrap();
        link(&r, ns, entry.id.unwrap())
    };
    let mut out = [Val::UNIT];
    for _ in 0..2 {
        let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
        r.call(method("bump"), &mut cx, &[handle], &mut []).unwrap();
    }
    assert_eq!(counter.count(), 6);
    assert_eq!(counter.history(), [3, 6]);
    let get = r.find_callable(
        ns,
        &mut |c| matches!(c, CallableRef::ModelGet { field, .. } if field.name == "count"),
    );
    let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
    r.call(
        link(&r, ns, get.unwrap().id.unwrap()),
        &mut cx,
        &[handle],
        &mut out,
    )
    .unwrap();
    assert_eq!(out[0].as_i32().unwrap(), 6);
    let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
    r.call(method("at"), &mut cx, &[handle, Val::u32(1)], &mut out)
        .unwrap();
    assert_eq!(out[0].as_i32().unwrap(), 6);
    let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
    assert_eq!(
        r.call(method("at"), &mut cx, &[handle, Val::u32(2)], &mut out),
        Err(Trap::OutOfBounds)
    );

    let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
    r.call(
        link(&r, ns, badge.id.unwrap()),
        &mut cx,
        &[Val::from_entity(root), handle, Val::i32(2)],
        &mut out,
    )
    .unwrap();
    let column = out[0].as_entity().unwrap();
    assert!(app.world.is_alive(column));
    assert_ne!(column, root);
}
/// 64-bit values cross a thunk as two `Word` halves, low first, the slots
/// typed code produces for `i64`, `u64` and `f64`.
#[test]
fn wide_values_cross_thunks_as_word_halves() {
    let r = registry();
    let find = |name: &str| {
        let entry = r
            .find_callable(
                "ext_a",
                &mut |c| matches!(c, CallableRef::Fn { item, .. } if item.name == name),
            )
            .unwrap();
        link(&r, "ext_a", entry.id.unwrap())
    };
    let halves = |bits: u64| [Val::word(bits as u32), Val::word((bits >> 32) as u32)];
    let bits = |out: &[Val]| {
        assert!(
            out.iter()
                .all(|slot| slot.tag == mirvm::val::ValTag::Word as u8)
        );
        u64::from(out[0].data) | (u64::from(out[1].data) << 32)
    };

    let mut args = Vec::new();
    args.extend(halves(-(1_i64 << 40) as u64));
    args.extend(halves(1 << 33));
    args.extend(halves(2.75_f64.to_bits()));
    let stepped = call(&r, find("wide_step"), &args, 2);
    assert_eq!(bits(&stepped) as i64, -(1_i64 << 40) - (1 << 33) + 2);

    let tripled = call(&r, find("wide_u64"), &halves(u64::MAX / 2), 2);
    assert_eq!(bits(&tripled), (u64::MAX / 2).wrapping_mul(3));

    let halved = call(&r, find("wide_f64"), &halves((-9.0_f64).to_bits()), 2);
    assert_eq!(f64::from_bits(bits(&halved)), -4.5);
}
#[test]
fn closure_arguments_call_back_like_native_closures() {
    use mirui::core::bounded_vec::BoundedVec;
    use mirui::core::reactive::Signal;

    let r = registry();
    let mut world = World::new();
    let retain = r
        .find_callable("ext_a", &mut |c| {
            matches!(c, CallableRef::Method { owner, item }
                if item.name == "retain"
                    && matches!(owner.self_ty, mirui::api::TyRef::BoundedVec(_, 3)))
        })
        .unwrap();
    assert!(matches!(
        retain.item,
        CallableRef::Method { item, .. } if matches!(
            item.params[0].ty,
            mirui::api::TyRef::Closure([mirui::api::TyRef::Ref(mirui::api::TyRef::I32)], mirui::api::TyRef::Bool)
        )
    ));
    let retain = link(&r, "ext_a", retain.id.unwrap());

    // Native: `retain(|x| x % 2 != 0)` on [1, 2, 3].
    let mut native = BoundedVec::<i32, 3>::new();
    for v in [1, 2, 3] {
        native.push(v).unwrap();
    }
    native.retain(|x| x % 2 != 0);

    let mut vm = Closures::default();
    let list = [Val::u32(3), Val::i32(1), Val::i32(2), Val::i32(3)];
    let [f, env] = callable(1);
    let mut out = vec![Val::UNIT; 4];
    {
        let mut cx = NativeCx::new(&mut world, Caps::PURE).with_vm(&mut vm);
        r.call(
            retain,
            &mut cx,
            &[list[0], list[1], list[2], list[3], f, env],
            &mut out,
        )
        .unwrap();
    }
    assert_eq!(out[0].as_u32().unwrap() as usize, native.len());
    let kept: Vec<i32> = out[1..1 + native.len()]
        .iter()
        .map(|v| v.as_i32().unwrap())
        .collect();
    assert_eq!(kept, native.as_slice());
    // One call per element, in order, each with a copy of the element.
    let seen: Vec<i32> = vm
        .calls
        .iter()
        .map(|(_, a)| a[0].as_i32().unwrap())
        .collect();
    assert_eq!(seen, [1, 2, 3]);

    // `Signal::with` returns what the closure returns, in the slots the call
    // site sized for it.
    let with = r
        .find_callable("mirui", &mut |c| {
            matches!(c, CallableRef::Method { owner, item }
                if item.name == "with"
                    && matches!(owner.self_ty, mirui::api::TyRef::Named(p)
                        if p.name == "Signal" && p.args == [mirui::api::TyRef::I32]))
        })
        .unwrap();
    assert!(matches!(
        with.item,
        CallableRef::Method { item, .. } if item.ret == mirui::api::TyRef::Generic(0)
    ));
    let with = link(&r, "mirui", with.id.unwrap());
    let signal = Signal::new(21i32);
    let native = signal.with(|x| x * 2);
    let mut vm = Closures::default();
    let slot = mirvm::native::NativeHandles::put(&mut vm.handles, std::rc::Rc::new(signal.clone()))
        .unwrap();
    let [f, env] = callable(2);
    let mut out = [Val::UNIT];
    {
        let mut cx = NativeCx::new(&mut world, Caps::PURE).with_vm(&mut vm);
        r.call(with, &mut cx, &[slot, f, env], &mut out).unwrap();
    }
    assert_eq!(out[0].as_i32().unwrap(), native);

    // A free function with a closure and no arguments.
    let without = r.find_callable(
        "mirui",
        &mut |c| matches!(c, CallableRef::Fn { item, .. } if item.name == "without_animation"),
    );
    let without = link(&r, "mirui", without.unwrap().id.unwrap());
    let mut vm = Closures::default();
    let [f, env] = callable(4);
    let mut out = [Val::UNIT];
    {
        let mut cx = NativeCx::new(&mut world, Caps::PURE).with_vm(&mut vm);
        r.call(without, &mut cx, &[f, env], &mut out).unwrap();
    }
    assert_eq!(
        out[0].as_i32().unwrap(),
        mirui::anim::without_animation(|| 7)
    );

    // A trap in the closure stops the native call and is returned; later
    // calls of the closure are skipped.
    let mut vm = Closures::default();
    let [f, env] = callable(5);
    let mut out = vec![Val::UNIT; 4];
    let error = {
        let mut cx = NativeCx::new(&mut world, Caps::PURE).with_vm(&mut vm);
        r.call(
            retain,
            &mut cx,
            &[list[0], list[1], list[2], list[3], f, env],
            &mut out,
        )
        .unwrap_err()
    };
    assert_eq!(error, Trap::Callback);
    assert_eq!(vm.calls.len(), 1);

    // Without a VM there is nothing to call back.
    let error = r
        .call(
            retain,
            &mut NativeCx::new(&mut world, Caps::PURE),
            &[list[0], list[1], list[2], list[3], f, env],
            &mut out,
        )
        .unwrap_err();
    assert_eq!(error, Trap::NoVm);
}
/// The binding callable of a described event installs the handler the VM
/// supplies where native `on Event` would, and runs it for each emitted
/// event in order; events native code cannot install a handler for trap.
#[test]
fn event_binding_installs_the_supplied_handler() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use mirui::app::App;

    let r = registry();
    let pinged = r.find_event("ext_a", "Pinged").unwrap();
    let bind = link(&r, "ext_a", pinged.id.unwrap() + 2);
    assert!(matches!(
        r.callable("ext_a", pinged.id.unwrap() + 2),
        Some(CallableRef::EventBind(_))
    ));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let handler = |tag: i32| {
        let seen = seen.clone();
        mirui::api::EventHandler {
            name: "test",
            capacity: None,
            run: Rc::new(move |_world, _target, event, _commands| {
                let event = event.downcast_ref::<ext_a::Pinged>().unwrap();
                seen.borrow_mut().push((tag, event.count));
                true
            }),
            construct: None,
        }
    };

    let mut app = App::headless(16, 16);
    let target = app.world.spawn_empty();
    let all = Caps::READ_WORLD.union(Caps::WRITE_WORLD);
    for tag in [1, 2] {
        let mut cx = NativeCx::new(&mut app.world, all).with_handler(handler(tag));
        r.call(bind, &mut cx, &[Val::from_entity(target)], &mut [])
            .unwrap();
    }
    // Without a handler, or without World write access, nothing is installed.
    assert_eq!(
        r.call(
            bind,
            &mut NativeCx::new(&mut app.world, all),
            &[Val::from_entity(target)],
            &mut []
        ),
        Err(Trap::Unsupported)
    );
    assert!(matches!(
        r.call(
            bind,
            &mut NativeCx::new(&mut app.world, Caps::READ_WORLD).with_handler(handler(9)),
            &[Val::from_entity(target)],
            &mut []
        ),
        Err(Trap::CapabilityDenied { .. })
    ));
    mirui::api::__private::run_with_commands(&mut app.world, |_world, mut commands| {
        for count in [7, 8] {
            commands.emit(
                target,
                ext_a::Pinged {
                    count,
                    at: ext_a::Vec2::new(0, 0),
                },
            );
        }
    })
    .unwrap();
    app.step();
    assert_eq!(*seen.borrow(), [(1, 7), (2, 7), (1, 8), (2, 8)]);

    // Native code installs a consumable event only for a gesture payload.
    let poked = r.find_event("ext_a", "Poked").unwrap();
    let mut cx = NativeCx::new(&mut app.world, all).with_handler(handler(3));
    assert_eq!(
        r.call(
            link(&r, "ext_a", poked.id.unwrap() + 1),
            &mut cx,
            &[Val::from_entity(target)],
            &mut []
        ),
        Err(Trap::Unsupported)
    );
}
#[test]
fn exact_owner_queries_tell_instantiations_and_overloads_apart() {
    use mirui::api::{ApiType, TyRef};
    use mirui::core::reactive::Signal;
    let r = registry();
    for ty in [
        <Signal<i32> as ApiType>::TY,
        <Signal<u32> as ApiType>::TY,
        <Signal<String> as ApiType>::TY,
        <Signal<u8> as ApiType>::TY,
        <Signal<u64> as ApiType>::TY,
        <Signal<()> as ApiType>::TY,
        <Signal<mirui::core::i18n::Locale> as ApiType>::TY,
    ] {
        let entry = r.find_method_of(&ty, "get", &mut |_| true).unwrap();
        let CallableRef::Method { owner, .. } = entry.item else {
            panic!("{ty:?}");
        };
        assert_eq!(owner.self_ty, ty);
    }
    assert!(
        r.find_method_of(&<Signal<i32> as ApiType>::TY, "get", &mut |_| false)
            .is_none()
    );
    const FIXED: TyRef = <Fixed as ApiType>::TY;
    let zero = r.find_const_of(&FIXED, "ZERO").unwrap();
    assert_eq!(zero.id, r.find_const("mirui", "Fixed", "ZERO").unwrap().id);
    assert!(r.find_const_of(&TyRef::I32, "ZERO").is_none());
}
#[test]
fn paragraph_style_builds_through_its_described_builders() {
    use mirui::ui::widgets::text::{ParagraphStyle, TextAlign, TextOverflow, TextWrap};
    use mirvm::native::NativeHandles;
    let r = registry();
    let mut handles = HandleTable::new();
    let mut cx = NativeCx::pure().with_handles(&mut handles);
    let mut style = [Val::UNIT];
    r.call(
        method(&r, "mirui", "ParagraphStyle", "new"),
        &mut cx,
        &[],
        &mut style,
    )
    .unwrap();
    let enum_val = |v: u32| Val::u32(v);
    for (name, arg) in [
        ("with_wrap", vec![enum_val(TextWrap::NoWrap as u32)]),
        ("with_align", vec![enum_val(TextAlign::Center as u32)]),
        (
            "with_overflow",
            vec![enum_val(TextOverflow::Ellipsis as u32)],
        ),
        ("with_max_lines", vec![Val::u32(2)]),
        ("with_line_height", vec![Val::fixed(Fixed::from_int(18))]),
    ] {
        let mut out = [Val::UNIT];
        let args = [&[style[0]][..], &arg[..]].concat();
        r.call(
            method(&r, "mirui", "ParagraphStyle", name),
            &mut cx,
            &args,
            &mut out,
        )
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        style = out;
    }
    let built = handles
        .get(style[0])
        .unwrap()
        .downcast_ref::<ParagraphStyle>()
        .unwrap()
        .clone();
    assert_eq!(
        built,
        ParagraphStyle::new()
            .with_wrap(TextWrap::NoWrap)
            .with_align(TextAlign::Center)
            .with_overflow(TextOverflow::Ellipsis)
            .with_max_lines(2)
            .with_line_height(18)
    );
}
#[test]
fn paragraph_style_fields_get_and_set_through_thunks() {
    use mirui::ui::widgets::text::{
        ParagraphStyle, ShapingPolicy, TextAlign, TextDirection, TextOverflow, TextVerticalAlign,
        TextWrap,
    };
    use mirvm::native::NativeHandles;

    let r = registry();
    let mut handles = HandleTable::new();
    let mut call_h = |index: u32, args: &[Val], out_len: usize| {
        let mut out = vec![Val::UNIT; out_len];
        let mut cx = NativeCx::pure().with_handles(&mut handles);
        r.call(index, &mut cx, args, &mut out).unwrap();
        out
    };
    let ps = |name: &str| method(&r, "mirui", "ParagraphStyle", name);
    let style = call_h(ps("new"), &[], 1)[0];

    let style = call_h(
        ps("set_wrap"),
        &[style, Val::u32(TextWrap::NoWrap as u32)],
        1,
    )[0];
    let style = call_h(
        ps("set_align"),
        &[style, Val::u32(TextAlign::End as u32)],
        1,
    )[0];
    let style = call_h(
        ps("set_vertical_align"),
        &[style, Val::u32(TextVerticalAlign::Center as u32)],
        1,
    )[0];
    let style = call_h(
        ps("set_overflow"),
        &[style, Val::u32(TextOverflow::Ellipsis as u32)],
        1,
    )[0];
    let style = call_h(ps("set_max_lines"), &[style, Val::u32(1), Val::u32(3)], 1)[0];
    let style = call_h(
        ps("set_line_height"),
        &[style, Val::u32(1), Val::fixed(Fixed::from_int(22))],
        1,
    )[0];
    let style = call_h(
        ps("set_letter_spacing"),
        &[style, Val::fixed(Fixed::HALF)],
        1,
    )[0];
    let style = call_h(
        ps("set_word_spacing"),
        &[style, Val::fixed(Fixed::from_int(2))],
        1,
    )[0];
    let style = call_h(
        ps("set_direction"),
        &[style, Val::u32(TextDirection::RightToLeft as u32)],
        1,
    )[0];
    let style = call_h(
        ps("set_shaping"),
        &[style, Val::u32(ShapingPolicy::Required as u32)],
        1,
    )[0];

    assert_eq!(
        call_h(ps("wrap"), &[style], 1),
        [Val::u32(TextWrap::NoWrap as u32)]
    );
    assert_eq!(
        call_h(ps("align"), &[style], 1),
        [Val::u32(TextAlign::End as u32)]
    );
    assert_eq!(
        call_h(ps("vertical_align"), &[style], 1),
        [Val::u32(TextVerticalAlign::Center as u32)]
    );
    assert_eq!(
        call_h(ps("overflow"), &[style], 1),
        [Val::u32(TextOverflow::Ellipsis as u32)]
    );
    assert_eq!(
        call_h(ps("max_lines"), &[style], 2),
        [Val::u32(1), Val::u32(3)]
    );
    assert_eq!(
        call_h(ps("line_height"), &[style], 2),
        [Val::u32(1), Val::fixed(Fixed::from_int(22))]
    );
    assert_eq!(
        call_h(ps("letter_spacing"), &[style], 1),
        [Val::fixed(Fixed::HALF)]
    );
    assert_eq!(
        call_h(ps("word_spacing"), &[style], 1),
        [Val::fixed(Fixed::from_int(2))]
    );
    assert_eq!(
        call_h(ps("direction"), &[style], 1),
        [Val::u32(TextDirection::RightToLeft as u32)]
    );
    assert_eq!(
        call_h(ps("shaping"), &[style], 1),
        [Val::u32(ShapingPolicy::Required as u32)]
    );

    let got = handles
        .get(style)
        .unwrap()
        .downcast_ref::<ParagraphStyle>()
        .unwrap()
        .clone();
    assert_eq!(got.wrap, TextWrap::NoWrap);
    assert_eq!(got.align, TextAlign::End);
    assert_eq!(got.vertical_align, TextVerticalAlign::Center);
    assert_eq!(got.overflow, TextOverflow::Ellipsis);
    assert_eq!(got.max_lines, Some(3));
    assert_eq!(got.line_height, Some(Fixed::from_int(22)));
    assert_eq!(got.letter_spacing, Fixed::HALF);
    assert_eq!(got.word_spacing, Fixed::from_int(2));
    assert_eq!(got.direction, TextDirection::RightToLeft);
    assert_eq!(got.shaping, ShapingPolicy::Required);
}
#[test]
fn theme_identity_and_metadata_accessors_run_through_thunks() {
    use mirui::ui::theme::{Theme, ThemeId, ThemeInfo};
    use mirvm::native::NativeHandles;

    let r = registry();
    let mut handles = HandleTable::new();
    let mut strings = Strings(Vec::new());

    let dark_id = method(&r, "mirui", "Theme", "dark");
    let light_id = method(&r, "mirui", "Theme", "light");
    let theme_id = method(&r, "mirui", "Theme", "id");
    let theme_info = method(&r, "mirui", "Theme", "info");
    let theme_name = method(&r, "mirui", "Theme", "name");
    let theme_desc = method(&r, "mirui", "Theme", "description");
    let with_info = method(&r, "mirui", "Theme", "with_info");
    let id_as_str = method(&r, "mirui", "ThemeId", "as_str");
    let id_from_owned = method(&r, "mirui", "ThemeId", "from_owned");
    let info_from_owned = method(&r, "mirui", "ThemeInfo", "from_owned");
    assert!(
        r.find_method("mirui", "ThemeId", "new").is_some(),
        "ThemeId::new should be described"
    );

    let run = |handles: &mut HandleTable,
               strings: &mut Strings,
               idx: u32,
               args: &[Val],
               out_len: usize| {
        let mut out = vec![Val::UNIT; out_len];
        let mut cx = NativeCx::pure().with_handles(handles).with_strings(strings);
        r.call(idx, &mut cx, args, &mut out).unwrap();
        out
    };

    for (ctor, expected) in [(dark_id, Theme::dark()), (light_id, Theme::light())] {
        let theme = run(&mut handles, &mut strings, ctor, &[], 1)[0];
        let id = run(&mut handles, &mut strings, theme_id, &[theme], 1)[0];
        let id_str = run(&mut handles, &mut strings, id_as_str, &[id], 1)[0];
        let name_str = run(&mut handles, &mut strings, theme_name, &[theme], 1)[0];
        let desc_str = run(&mut handles, &mut strings, theme_desc, &[theme], 1)[0];
        let info = run(&mut handles, &mut strings, theme_info, &[theme], 3);
        let info_id_str = run(&mut handles, &mut strings, id_as_str, &[info[0]], 1)[0];

        assert_eq!(strings.read(id_str).unwrap(), expected.id().as_str());
        assert_eq!(strings.read(name_str).unwrap(), expected.name());
        assert_eq!(strings.read(desc_str).unwrap(), expected.description());
        assert_eq!(
            strings.read(info_id_str).unwrap(),
            expected.info().id.as_str()
        );
        assert_eq!(
            strings.read(info[1]).unwrap(),
            expected.info().name.as_ref()
        );
        assert_eq!(
            strings.read(info[2]).unwrap(),
            expected.info().description.as_ref()
        );
    }

    // Custom owned ThemeInfo round-trip through Theme::with_info -> id/name/description.
    let s_id = strings.alloc("glass").unwrap();
    let s_name = strings.alloc("Glass").unwrap();
    let s_desc = strings.alloc("Frosted surface palette").unwrap();
    let custom_id = run(&mut handles, &mut strings, id_from_owned, &[s_id], 1)[0];
    let custom_info = run(
        &mut handles,
        &mut strings,
        info_from_owned,
        &[custom_id, s_name, s_desc],
        3,
    );
    let dark = run(&mut handles, &mut strings, dark_id, &[], 1)[0];
    let custom_theme = run(
        &mut handles,
        &mut strings,
        with_info,
        &[dark, custom_info[0], custom_info[1], custom_info[2]],
        1,
    )[0];
    let got_id = run(&mut handles, &mut strings, theme_id, &[custom_theme], 1)[0];
    let got_id_str = run(&mut handles, &mut strings, id_as_str, &[got_id], 1)[0];
    let got_name = run(&mut handles, &mut strings, theme_name, &[custom_theme], 1)[0];
    let got_desc = run(&mut handles, &mut strings, theme_desc, &[custom_theme], 1)[0];
    assert_eq!(strings.read(got_id_str).unwrap(), "glass");
    assert_eq!(strings.read(got_name).unwrap(), "Glass");
    assert_eq!(strings.read(got_desc).unwrap(), "Frosted surface palette");
    assert_eq!(
        *handles
            .get(got_id)
            .unwrap()
            .downcast_ref::<ThemeId>()
            .unwrap(),
        ThemeId::from_owned("glass")
    );
    let got_theme = handles
        .get(custom_theme)
        .unwrap()
        .downcast_ref::<Theme>()
        .unwrap();
    assert_eq!(
        *got_theme.info(),
        ThemeInfo::from_owned("glass", "Glass", "Frosted surface palette")
    );
}
#[test]
fn enums_with_payload_compare_through_derived_eq() {
    use mirui::api::{ApiType, ApiValue, TyRef};
    use mirui::ui::theme::{ColorToken, ColorTokenKey};
    const TOKEN: TyRef = <ColorToken as ApiType>::TY;
    let r = registry();
    let eq = method_of(&r, TOKEN, "eq", Some(TyRef::Ref(&TOKEN)));
    let ne = method_of(&r, TOKEN, "ne", Some(TyRef::Ref(&TOKEN)));
    let mut handles = HandleTable::new();
    let mut cx = NativeCx::pure().with_handles(&mut handles);
    let slots = <ColorToken as ApiType>::SLOTS;
    let enc = |t: ColorToken, cx: &mut NativeCx| {
        let mut v = vec![Val::UNIT; slots];
        t.write::<mirvm::native::VmAbi>(cx, &mut v).unwrap();
        v
    };
    let accent = ColorToken::Custom(ColorTokenKey::from_str("accent"));
    let other = ColorToken::Custom(ColorTokenKey::from_str("other"));
    let cases = [
        (accent, accent),
        (accent, other),
        (ColorToken::Primary, accent),
        (ColorToken::Primary, ColorToken::Primary),
    ];
    for (a, b) in cases {
        let args = [enc(a, &mut cx), enc(b, &mut cx)].concat();
        let mut out = [Val::UNIT];
        r.call(eq, &mut cx, &args, &mut out).unwrap();
        assert_eq!(out[0].as_bool().unwrap(), a == b, "{a:?} == {b:?}");
        r.call(ne, &mut cx, &args, &mut out).unwrap();
        assert_eq!(out[0].as_bool().unwrap(), a != b, "{a:?} != {b:?}");
    }
}
#[test]
fn type_aliases_describe_their_targets() {
    use mirui::api::{ApiType, TyRef, TypePath};
    let r = registry();
    const VEC2: TyRef = TyRef::Named(TypePath::new("ext_a", "Vec2"));
    let pair = r
        .find_type_alias("ext_a", "native_bind::ext_a::Pair")
        .unwrap();
    assert_eq!(pair.params, &["T"]);
    assert_eq!(
        pair.target,
        TyRef::Tuple(&[TyRef::Generic(0), TyRef::Generic(0)])
    );
    let path = r
        .find_type_alias("ext_a", "native_bind::ext_a::Path2")
        .unwrap();
    assert!(path.params.is_empty());
    assert_eq!(path.target, TyRef::Option(&VEC2));

    assert_eq!(
        r.find_type_alias("mirui", "types::Opa").unwrap().target,
        <u8 as ApiType>::TY
    );
    assert_eq!(
        r.find_type_alias("mirui", "core::cache::lookup::NodeId")
            .unwrap()
            .target,
        TyRef::Usize
    );
    assert_eq!(
        r.find_type_alias("mirui", "core::i18n::Translation")
            .unwrap()
            .target,
        <(mirui::core::i18n::Locale, &'static str, &'static str) as ApiType>::TY
    );
}
#[test]
fn props_carry_the_effect_role_native_bindings_order_by() {
    use mirui_schema::prop::{BUILTIN_PROPS, PropertyEffectRole, effect_role_for_marker};
    let r = registry();
    let desc = mirui::api::Mirui::description();
    let pairs = desc
        .widgets
        .iter()
        .flat_map(|w| w.props.iter().map(move |p| (Some(w.name), p)))
        .chain(desc.common_props.iter().map(|p| (None, p)));
    let mut checked = 0;
    for (widget, prop) in pairs {
        // The native attribute of the same name on that widget.
        let Some(native) = BUILTIN_PROPS.iter().find(|n| {
            n.attr_name == prop.name
                && (n.widgets.is_empty() || widget.is_some_and(|w| n.widgets.contains(&w)))
        }) else {
            continue;
        };
        assert_eq!(
            prop.effect_role,
            effect_role_for_marker(native.rust_name),
            "{widget:?}.{}",
            prop.name
        );
        checked += 1;
    }
    assert!(checked > 30, "{checked}");
    let visible = r.find_prop("mirui", "Text", "visible").unwrap().item;
    assert_eq!(visible.effect_role, PropertyEffectRole::Maintenance);
    let text = r.find_prop("mirui", "Text", "text").unwrap().item;
    assert_eq!(text.effect_role, PropertyEffectRole::Display);
    // Field props of an extension widget bind as ordinary effects.
    let level = r.find_prop("ext_a", "Gauge", "level").unwrap().item;
    assert_eq!(level.effect_role, PropertyEffectRole::Ordinary);
}
#[test]
fn native_traps_do_not_consume_a_result_tag_or_a_return_slot() {
    use mirui::api::{ApiValue, NativeTrap};
    use mirvm::native::VmAbi;

    let mut out = [Val::UNIT];
    let failed: Result<u32, NativeTrap> = Err(NativeTrap::HeapBudget);
    assert_eq!(
        failed.write::<VmAbi>(&mut NativeCx::pure(), &mut out),
        Err(Trap::HeapBudget)
    );
    assert_eq!(out, [Val::UNIT]);

    let r = registry();
    let build = r
        .find_fn("mirui", "__macro_support::widget::build_reserved")
        .unwrap();
    let mut world = World::new();
    let stale = world.spawn_empty();
    assert!(world.despawn(stale));
    let mut cx = NativeCx::new(&mut world, Caps::ALL);
    assert_eq!(
        r.call(
            link(&r, "mirui", build.id.unwrap()),
            &mut cx,
            &[Val::from_entity(stale)],
            &mut []
        ),
        Err(Trap::InvalidHandle)
    );
}
#[test]
fn widget_steps_build_like_the_native_builder() {
    use mirui::prelude::*;
    use mirui::ui::id::NamedId;
    use mirui::ui::layout::{FlexDirection, LayoutStyle};
    use mirui::ui::theme::ThemedColor;
    use mirui::ui::{Children, Parent, Style};

    let r = registry();
    let step = |name: &str| {
        let f = r
            .find_fn("mirui", &format!("__macro_support::widget::{name}"))
            .unwrap_or_else(|| panic!("{name}"));
        link(&r, "mirui", f.id.unwrap())
    };
    let finish = link(
        &r,
        "mirui",
        r.find_fn("mirui", "__macro_support::finish_widget_static")
            .unwrap()
            .id
            .unwrap(),
    );
    let layout_style = LayoutStyle {
        direction: FlexDirection::Column,
        width: Dimension::px(40),
        ..Default::default()
    };
    let red = ThemedColor::from(Color::rgb(200, 10, 10));

    let mut app = App::headless(16, 16);
    let root = app.world.spawn_empty();
    // Native: what `ui!` emits.
    let native = mirui::__macro_support::WidgetBuilder::new(&mut app.world)
        .bg_color(red)
        .border(red, 2)
        .border_radius(3)
        .clip_children(true)
        .font_size(14)
        .layout(layout_style)
        .id();
    app.world.insert(native, NamedId::new("native"));
    mirui::__macro_support::finish_widget_static(&mut app.world, root, native);

    // Dynamic: the described steps.
    let mut handles = HandleTable::new();
    let mut strings = Strings::default();
    let name = strings.alloc("dynamic").unwrap();
    let mut cx = NativeCx::new(&mut app.world, Caps::ALL)
        .with_handles(&mut handles)
        .with_strings(&mut strings);
    let mut e = [Val::UNIT];
    r.call(step("spawn"), &mut cx, &[], &mut e).unwrap();
    let e = e[0];
    let enc = |v: ThemedColor, cx: &mut NativeCx| {
        let mut out = vec![Val::UNIT; <ThemedColor as mirui::api::ApiType>::SLOTS];
        mirui::api::ApiValue::write::<mirvm::native::VmAbi>(v, cx, &mut out).unwrap();
        out
    };
    let color = enc(red, &mut cx);
    let run = |f: u32, args: Vec<Val>, cx: &mut NativeCx| {
        r.call(f, cx, &args, &mut []).unwrap();
    };
    run(step("bg_color"), [&[e][..], &color].concat(), &mut cx);
    run(
        step("border"),
        [&[e][..], &color, &[Val::fixed(Fixed::from_int(2))]].concat(),
        &mut cx,
    );
    run(
        step("border_radius"),
        vec![e, Val::fixed(Fixed::from_int(3))],
        &mut cx,
    );
    run(step("clip_children"), vec![e, Val::bool(true)], &mut cx);
    let mut size = vec![Val::UNIT; <mirui::ui::FontSize as mirui::api::ApiType>::SLOTS];
    mirui::api::ApiValue::write::<mirvm::native::VmAbi>(
        mirui::ui::FontSize::from(14u16),
        &mut cx,
        &mut size,
    )
    .unwrap();
    run(step("font_size"), [&[e][..], &size].concat(), &mut cx);
    let mut style = vec![Val::UNIT; <LayoutStyle as mirui::api::ApiType>::SLOTS];
    mirui::api::ApiValue::write::<mirvm::native::VmAbi>(layout_style, &mut cx, &mut style).unwrap();
    run(step("layout"), [&[e][..], &style].concat(), &mut cx);
    let named = r.find_component("mirui", "NamedId").unwrap().id.unwrap();
    let mut id = [Val::UNIT; 1];
    r.call(link(&r, "mirui", named), &mut cx, &[name], &mut id)
        .unwrap();
    let attach = r
        .find_callable(
            "mirui",
            &mut |c| matches!(c, CallableRef::ComponentAttach(c) if c.name == "NamedId"),
        )
        .unwrap()
        .id
        .unwrap();
    r.call(link(&r, "mirui", attach), &mut cx, &[e, id[0]], &mut [])
        .unwrap();
    run(finish, vec![Val::from_entity(root), e], &mut cx);
    let slots = <Option<Entity> as mirui::api::ApiType>::SLOTS;
    let mut found = vec![Val::UNIT; slots];
    r.call(step("find_by_id"), &mut cx, &[name], &mut found)
        .unwrap();
    let found: Option<Entity> =
        mirui::api::ApiValue::read::<mirvm::native::VmAbi>(&mut cx, &found, 0).unwrap();
    let dynamic = e.as_entity().unwrap();

    let world = &app.world;
    let style = |e| format!("{:?}", world.get::<Style>(e).unwrap());
    assert_eq!(style(native), style(dynamic));
    assert_eq!(world.get::<Parent>(dynamic).unwrap().0, root);
    assert_eq!(
        world.get::<Children>(root).unwrap().0,
        vec![native, dynamic]
    );
    assert_eq!(world.get::<NamedId>(dynamic).unwrap().as_str(), "dynamic");
    assert_eq!(found, Some(dynamic));
    assert_eq!(world.find_by_id("native"), Some(native));
}
/// `translate` and `scale` apply through the same `Property` native `ui!`
/// output applies, with the pair built by the described constructor and
/// `From` impl.
#[test]
fn paired_transform_props_apply_like_native() {
    use mirui::prelude::*;
    use mirui::ui::property::prop::{self, TransformPair};
    use mirui::ui::widgets::WidgetTransform;

    let r = registry();
    let ns = "mirui";
    let prop_apply = |name: &str| {
        let entry = r
            .find_callable(
                ns,
                &mut |c| matches!(c, CallableRef::CommonPropApply(p) if p.name == name),
            )
            .unwrap_or_else(|| panic!("{name}"));
        link(&r, ns, entry.id.unwrap())
    };
    let new = method(&r, ns, "TransformPair", "new");
    use mirui::api::ApiType;
    let uniform = method_of(
        &r,
        <TransformPair as ApiType>::TY,
        "from",
        Some(<Fixed as ApiType>::TY),
    );

    let mut app = App::headless(16, 16);
    let native = mirui::__macro_support::WidgetBuilder::new(&mut app.world).id();
    let dynamic = mirui::__macro_support::WidgetBuilder::new(&mut app.world).id();
    mirui::ui::property::apply_to_world::<prop::Translate>(
        &mut app.world,
        native,
        (3, Fixed::HALF).into(),
    );
    mirui::ui::property::apply_to_world::<prop::Scale>(&mut app.world, native, 2.into());

    let mut cx = NativeCx::new(&mut app.world, Caps::ALL);
    let mut pair = [Val::UNIT; 2];
    r.call(
        new,
        &mut cx,
        &[Val::fixed(Fixed::from_int(3)), Val::fixed(Fixed::HALF)],
        &mut pair,
    )
    .unwrap();
    let e = Val::from_entity(dynamic);
    let set = Val::u32(mirui::api::PropMode::Set as u32);
    r.call(
        prop_apply("translate"),
        &mut cx,
        &[e, pair[0], pair[1], set],
        &mut [],
    )
    .unwrap();
    r.call(
        uniform,
        &mut cx,
        &[Val::fixed(Fixed::from_int(2))],
        &mut pair,
    )
    .unwrap();
    r.call(
        prop_apply("scale"),
        &mut cx,
        &[e, pair[0], pair[1], set],
        &mut [],
    )
    .unwrap();

    let world = &app.world;
    let transform = |e| format!("{:?}", world.get::<WidgetTransform>(e));
    assert!(world.get::<WidgetTransform>(native).is_some());
    assert_eq!(transform(dynamic), transform(native));
    assert_eq!(
        TransformPair::from(2),
        TransformPair {
            x: Fixed::from_int(2),
            y: Fixed::from_int(2)
        }
    );
}

#[test]
fn host_singleton_model_with_owned_child_and_observed_fields() {
    use mirui::api::{CallableRef, FieldFlags, ModelFlags};
    use mirui::prelude::*;

    mod ext_singleton {
        use mirui::prelude::*;

        #[model(export)]
        pub struct SubPanel {
            #[observe]
            pub brightness: u8,
            pub tag: u32,
        }

        #[model]
        impl SubPanel {
            pub fn set_brightness(&mut self, value: u8) {
                self.brightness = value;
            }
        }

        #[model(export, singleton)]
        pub struct DeviceRoot {
            #[observe]
            pub ready: bool,
            pub panel: model!(owned SubPanel),
        }

        #[model]
        impl DeviceRoot {}

        mirui::native_manifest! {
            pub ExtSingleton;
            namespace = "ext_singleton";
            version = 1;
            models: [SubPanel, DeviceRoot];
        }
    }

    let mut r = Bindings::with_mirui();
    r.register::<ext_singleton::ExtSingleton>().unwrap();
    let ns = "ext_singleton";

    let root_desc = r.find_model(ns, "DeviceRoot").unwrap();
    assert!(root_desc.is_host_singleton());
    assert_eq!(root_desc.flags, ModelFlags::HOST_SINGLETON);
    assert_eq!(root_desc.fields[0].name, "ready");
    assert_eq!(root_desc.fields[0].flags, FieldFlags::OBSERVED);
    assert_eq!(root_desc.fields[1].name, "panel");
    assert_eq!(root_desc.fields[1].flags, FieldFlags::OWNED_CHILD);

    let sub_desc = r.find_model(ns, "SubPanel").unwrap();
    assert!(!sub_desc.is_host_singleton());
    assert_eq!(sub_desc.fields[0].name, "brightness");
    assert_eq!(sub_desc.fields[0].flags, FieldFlags::OBSERVED);
    assert_eq!(sub_desc.fields[1].name, "tag");
    assert_eq!(sub_desc.fields[1].flags, FieldFlags::NONE);

    let singleton_entry = r.find_model_singleton(ns, "DeviceRoot").unwrap();
    let singleton_idx = link(&r, ns, singleton_entry.id.unwrap());
    let panel_get_idx = link(
        &r,
        ns,
        r.find_callable(
            ns,
            &mut |c| matches!(c, CallableRef::ModelGet { model, field } if model.name == "DeviceRoot" && field.name == "panel"),
        )
        .unwrap()
        .id
        .unwrap(),
    );
    let brightness_get_idx = link(
        &r,
        ns,
        r.find_callable(
            ns,
            &mut |c| matches!(c, CallableRef::ModelGet { model, field } if model.name == "SubPanel" && field.name == "brightness"),
        )
        .unwrap()
        .id
        .unwrap(),
    );
    let set_brightness_idx = link(
        &r,
        ns,
        r.find_callable(
            ns,
            &mut |c| matches!(c, CallableRef::ModelMethod { model, item } if model.name == "SubPanel" && item.name == "set_brightness"),
        )
        .unwrap()
        .id
        .unwrap(),
    );

    let mut app = App::headless(32, 32);
    let mut handles = HandleTable::new();
    let mut out = [Val::UNIT];

    // Before host registration, ModelSingleton traps cleanly with MissingResource.
    {
        let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
        assert_eq!(
            r.call(singleton_idx, &mut cx, &[], &mut out),
            Err(mirvm::native::Trap::MissingResource)
        );
    }

    // Standard `app.add_model(...).finish()` automatically publishes the singleton handle.
    let host_root = app
        .add_model(ext_singleton::DeviceRoot {
            ready: true,
            panel: ext_singleton::SubPanel {
                brightness: 120,
                tag: 7,
            }
            .into(),
        })
        .finish();
    assert!(app.singleton_model::<ext_singleton::DeviceRoot>().is_some());

    // Fetch singleton handle -> traverse owned child -> read observed field -> mutate via method.
    let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
    r.call(singleton_idx, &mut cx, &[], &mut out).unwrap();
    let root_slot = out[0];

    r.call(panel_get_idx, &mut cx, &[root_slot], &mut out)
        .unwrap();
    let panel_slot = out[0];

    r.call(brightness_get_idx, &mut cx, &[panel_slot], &mut out)
        .unwrap();
    assert_eq!(out[0], Val::u32(120));

    r.call(
        set_brightness_idx,
        &mut cx,
        &[panel_slot, Val::u32(200)],
        &mut [],
    )
    .unwrap();
    assert_eq!(host_root.panel().brightness(), 200);
}

#[test]
fn dynamic_native_handler_dispatches_statefully_and_respects_policies() {
    use mirui::api::{ApiDescription, FnDesc, ModuleDesc, ParamDesc, Receiver, TyRef};
    use mirui::prelude::App;
    use mirvm::native::{DynamicNativeHandler, NativeRegistry, Trap};

    const DYN_API: ApiDescription = ApiDescription {
        namespace: "dyn_counter",
        mount: "",
        version: 1,
        modules: &[ModuleDesc {
            path: "",
            consts: &[],
            fns: &[
                FnDesc {
                    name: "add",
                    receiver: Receiver::None,
                    params: &[ParamDesc {
                        name: "delta",
                        ty: TyRef::I32,
                    }],
                    ret: TyRef::I32,
                    caps: Caps::PURE,
                    is_const: false,
                    erased: &[],
                },
                FnDesc {
                    name: "io_read",
                    receiver: Receiver::None,
                    params: &[],
                    ret: TyRef::I32,
                    caps: Caps::IO,
                    is_const: false,
                    erased: &[],
                },
            ],
        }],
        ..ApiDescription::EMPTY
    }
    .sealed();

    struct CounterHandler(i32);
    impl DynamicNativeHandler for CounterHandler {
        fn call(
            &mut self,
            local_id: u16,
            _cx: &mut NativeCx<'_>,
            args: &[Val],
            out: &mut [Val],
        ) -> Result<(), Trap> {
            match local_id {
                0 => {
                    let delta = args[0].as_i32().map_err(|_| Trap::BadSlot { index: 0 })?;
                    self.0 += delta;
                    out[0] = Val::i32(self.0);
                    Ok(())
                }
                1 => {
                    out[0] = Val::i32(self.0);
                    Ok(())
                }
                _ => Err(Trap::Unlinked),
            }
        }
    }

    let mut reg = NativeRegistry::new();
    reg.register_dynamic_api(&DYN_API, Box::new(CounterHandler(10)))
        .unwrap();
    let linked = reg
        .link(
            &[mirvm::native::NativeDependency {
                namespace: "dyn_counter",
                version: 1,
                fingerprint: DYN_API.fingerprint,
            }],
            &[
                mirvm::native::NativeImport {
                    dependency: 0,
                    local_id: 0,
                },
                mirvm::native::NativeImport {
                    dependency: 0,
                    local_id: 1,
                },
            ],
        )
        .unwrap();

    // Dynamic APIs intentionally return None from static `thunk()`.
    assert!(reg.thunk(linked[0]).is_none());

    let mut out = [Val::UNIT];
    let mut pure_cx = NativeCx::pure();
    reg.call(linked[0], &mut pure_cx, &[Val::i32(5)], &mut out)
        .unwrap();
    assert_eq!(out[0], Val::i32(15));
    reg.call(linked[0], &mut pure_cx, &[Val::i32(7)], &mut out)
        .unwrap();
    assert_eq!(out[0], Val::i32(22));

    // CallPolicy IO gate is still enforced for dynamic handlers.
    assert_eq!(
        reg.call(linked[1], &mut pure_cx, &[], &mut out),
        Err(Trap::CapabilityDenied {
            required: Caps::IO.0
        })
    );
    let mut app = App::headless(16, 16);
    let mut io_cx = NativeCx::new(&mut app.world, Caps::IO);
    reg.call(linked[1], &mut io_cx, &[], &mut out).unwrap();
    assert_eq!(out[0], Val::i32(22));
}

#[test]
fn mirui_full_manifest_roundtrips_checked_wire_and_encode_window() {
    use mirui::api::{Mirui, NativeApi, wire};

    let desc = Mirui::BINDING.description;
    let encoded = wire::encode(desc);
    let decoded = wire::decode_checked(&encoded, wire::DecodeLimits::DEFAULT)
        .expect("full Mirui manifest fits within default DecodeLimits");
    assert_eq!(*decoded, *desc);

    let mut buf = [0u8; 2048];
    let mut reassembled = Vec::with_capacity(encoded.len());
    let mut offset = 0u32;
    let mut expected_crc = None;
    while (offset as usize) < encoded.len() {
        let win = wire::encode_window(desc, offset, &mut buf);
        assert_eq!(win.total_len as usize, encoded.len());
        if let Some(prev) = expected_crc {
            assert_eq!(win.crc32, prev);
        } else {
            expected_crc = Some(win.crc32);
        }
        reassembled.extend_from_slice(&buf[..win.written]);
        offset += win.written as u32;
    }
    assert_eq!(reassembled, encoded);
}

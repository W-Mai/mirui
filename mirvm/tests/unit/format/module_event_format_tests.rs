use super::*;
use alloc::vec;
use mirui_schema::api::RouteKind;

fn with_event(builder: &mut ModuleBuilder, name: &str, slots: u8) -> u16 {
    let name_str_idx = builder.add_str(name);
    builder.add_module_event(ModuleEventSchema {
        name_str_idx,
        route: RouteKind::Notification,
        payload_slots: slots,
    })
}

#[test]
fn declared_events_round_trip_and_bound_their_ops() {
    let limits = VerifyLimits::default();
    let emit = |slots: u8, index: u16| {
        let mut code = vec![Inst::op(Op::ReadSelfEntity)];
        code.extend((0..slots).map(|_| Inst::op(Op::PushTrue)));
        code.push(Inst::new(Op::CmdEmit, slots, index));
        code.push(Inst::new(Op::LoadEventSlot, 0, 9));
        code.push(Inst::op(Op::Pop));
        code.push(Inst::op(Op::Return));
        code
    };
    let encode = |code| {
        let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::ECS_SYSTEMS);
        assert_eq!(with_event(&mut builder, "Ping", 0), 0);
        assert_eq!(with_event(&mut builder, "Wide", 6), 1);
        builder.add_function("fire", FunctionFlags::NONE, 0, 0, 8, code);
        builder.encode()
    };
    let bytes = encode(emit(6, 1));
    let view = verify_module(&bytes, &limits).unwrap();
    let events: Vec<_> = view.iter_module_events().map(Option::unwrap).collect();
    assert_eq!(events.len(), 2);
    assert_eq!(view.get_str(events[1].name_str_idx), Some("Wide"));
    assert_eq!(events[1].payload_slots, 6);
    // The payload width must match the declaration, the index must exist.
    for bad in [emit(5, 1), emit(0, 2)] {
        assert!(verify_module(&encode(bad), &limits).is_err());
    }

    let mut twice = ModuleBuilder::new();
    with_event(&mut twice, "Ping", 1);
    with_event(&mut twice, "Ping", 1);
    assert_eq!(
        verify_module(&twice.encode(), &limits).err(),
        Some(VerifyError::InvalidModuleEvent { index: 1 })
    );
}

#[test]
fn declared_views_round_trip_and_are_checked() {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let encode = |edit: &dyn Fn(&mut ViewSchema), params: u16| {
        let mut builder = ModuleBuilder::new().with_capabilities(
            CapabilityMask::UI_TREE
                .union(CapabilityMask::MODELS)
                .union(CapabilityMask::ECS_SYSTEMS),
        );
        let m = builder.add_model(
            "Counter",
            true,
            &[("value", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0))],
        );
        let field_name = builder.add_str("counter");
        let component = builder.add_component(
            "Mark",
            vec![ComponentFieldSchema {
                name_str_idx: field_name,
                ty_tag: PLAIN_COMPONENT_FIELD,
                default_val: Val::UNIT,
                enum_hash: 0,
            }],
        );
        let slots = FunctionSlots {
            param_slots: params,
            ret_slots: 0,
            local_slots: params,
            max_stack: 1,
        };
        let paint = builder.add_function_slots(
            "mark",
            FunctionFlags::NONE,
            slots,
            vec![Inst::op(Op::Return)],
        );
        let name_str_idx = builder.add_str("Mark");
        let mut view = ViewSchema {
            name_str_idx,
            component,
            fn_idx: paint,
            priority: 70,
            invalidation: ViewSchema::LAYOUT,
            query_deps: vec![component],
            watches: vec![ViewModelWatch {
                flags: 0,
                source: 0,
                model: m,
                field: 0,
            }],
        };
        edit(&mut view);
        builder.add_view(view);
        builder.encode()
    };
    let bytes = encode(&|_| {}, 2);
    let view = verify_module(&bytes, &limits).unwrap();
    let views: Vec<_> = view.iter_views().map(Option::unwrap).collect();
    assert_eq!(views.len(), 1);
    assert_eq!(view.get_str(views[0].name_str_idx), Some("Mark"));
    assert_eq!(
        (views[0].priority, views[0].invalidation),
        (70, ViewSchema::LAYOUT)
    );
    assert_eq!(views[0].query_deps().collect::<Vec<_>>(), vec![0]);
    assert_eq!(
        views[0].watches().collect::<Vec<_>>(),
        vec![ViewModelWatch {
            flags: 0,
            source: 0,
            model: 0,
            field: 0,
        }]
    );
    // Replacing them keeps the rest.
    let none = replace_views(&bytes, &[]).unwrap();
    assert_eq!(
        verify_module(&none, &limits).unwrap().iter_views().count(),
        0
    );
    let schemas: Vec<_> = views.iter().map(|entry| entry.to_schema()).collect();
    assert_eq!(replace_views(&none, &schemas).unwrap(), bytes);

    let invalid = Some(VerifyError::InvalidView { index: 0 });
    // The function takes the context and the entity.
    assert_eq!(verify_module(&encode(&|_| {}, 1), &limits).err(), invalid);
    for bad in [
        &(|view: &mut ViewSchema| view.component = 1) as &dyn Fn(&mut ViewSchema),
        &|view| view.fn_idx = 1,
        &|view| view.invalidation = 2,
        &|view| view.name_str_idx = 900,
        &|view| view.query_deps.push(1),
        &|view| view.watches[0].flags = 1 << 7,
        &|view| view.watches[0].source = 1,
        &|view| view.watches[0].flags = ViewModelWatch::OPTIONAL,
        &|view| view.watches[0].model = 1,
        &|view| view.watches[0].field = 1,
        &|view| {
            view.watches[0].flags = ViewModelWatch::MODULE_MODEL | ViewModelWatch::OPTIONAL;
        },
    ] {
        assert_eq!(verify_module(&encode(bad, 2), &limits).err(), invalid);
    }
}

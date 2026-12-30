use mirui_schema::api::*;
use mirui_schema::widget::DefaultStyle;

const POINT: TyRef = TyRef::Named(TypePath::new("demo", "Point"));

const DESC: ApiDescription = ApiDescription {
    namespace: "demo",
    mount: "",
    version: 1,
    types: &[TypeDesc {
        name: "Point",
        generics: &[],
        kind: TypeKind::Struct {
            shape: Shape::Named,
            fields: &[
                FieldDesc::new("x", TyRef::I32),
                FieldDesc::new("y", TyRef::I32),
            ],
        },
        derives: Derives::COPY,
    }],
    impls: &[ImplDesc {
        self_ty: POINT,
        trait_name: None,
        consts: &[ConstDesc {
            name: "ORIGIN",
            ty: POINT,
            is_static: false,
        }],
        fns: &[FnDesc {
            name: "len",
            receiver: Receiver::Ref,
            params: &[],
            ret: TyRef::I32,
            caps: Caps::PURE,
            is_const: false,
            erased: &[],
        }],
    }],
    modules: &[ModuleDesc {
        path: "geo",
        consts: &[ConstDesc {
            name: "UNIT",
            ty: TyRef::I32,
            is_static: false,
        }],
        fns: &[FnDesc {
            name: "dist",
            receiver: Receiver::None,
            params: &[],
            ret: TyRef::I32,
            caps: Caps::PURE,
            is_const: false,
            erased: &[],
        }],
    }],
    aliases: &[
        AliasDesc {
            path: "prelude::dist",
            namespace: None,
            target: "geo::dist",
        },
        AliasDesc {
            path: "shapes",
            namespace: None,
            target: "geo",
        },
        AliasDesc {
            path: "prelude::Ink",
            namespace: Some("paint"),
            target: "types::Ink",
        },
    ],
    type_aliases: &[
        TypeAliasDesc {
            module: "geo",
            name: "Coord",
            params: &[],
            target: TyRef::I32,
        },
        TypeAliasDesc {
            module: "",
            name: "Pair",
            params: &["T"],
            target: TyRef::Tuple(&[TyRef::Generic(0), TyRef::Generic(0)]),
        },
    ],
    resources: &[ResourceDesc {
        ty: POINT,
        writable: true,
        notify: true,
    }],
    events: &[EventDesc {
        name: "Moved",
        payload: POINT,
        route: RouteKind::Bubble,
        result: TyRef::Bool,
        options: &[ParamDesc {
            name: "count",
            ty: TyRef::U32,
        }],
        emittable: false,
        source: EventSourceDesc::Widget("Dot"),
        gesture: false,
    }],
    widgets: &[WidgetDesc {
        name: "Dot",
        default_style: DefaultStyle::Plain,
        can_spawn: true,
        can_insert: true,
        props: &[PropDesc {
            name: "at",
            ty: POINT,
            reactive: true,
            responsive: false,
            effect_role: mirui_schema::prop::PropertyEffectRole::Display,
        }],
    }],
    common_props: &[PropDesc {
        name: "tint",
        ty: TyRef::U32,
        reactive: true,
        responsive: true,
        effect_role: mirui_schema::prop::PropertyEffectRole::Ordinary,
    }],
    ..ApiDescription::EMPTY
}
.sealed();

#[test]
fn constant_and_runtime_ids_skip_empty_rows_and_non_prop_parameters() {
    use CallableRef::*;
    const API: ApiDescription = ApiDescription {
        impls: &[ImplDesc {
            consts: &[],
            fns: &[],
            ..DESC.impls[0]
        }],
        resources: &[ResourceDesc {
            writable: false,
            ..DESC.resources[0]
        }],
        commands: DESC.modules[0].fns,
        events: &[EventDesc {
            emittable: true,
            ..DESC.events[0]
        }],
        components: &[ComponentDesc {
            name: "Marker",
            kind: ComponentKind::Component,
            params: &[],
            builders: DESC.impls[0].fns,
            fields: &[FieldDesc::new("x", TyRef::I32)],
            supports_id_ref: false,
            run_before_props: false,
        }],
        models: &[ModelDesc {
            name: "Point",
            generics: &[],
            fields: &[FieldDesc {
                name: "x",
                ty: TyRef::I32,
                flags: FieldFlags::OBSERVED,
            }],
            methods: DESC.impls[0].fns,
            constructors: DESC.modules[0].fns,
            prepared: DESC.impls[0].fns,
            flags: ModelFlags::HOST_SINGLETON,
        }],
        composes: &[ComposeDesc {
            name: "Row",
            params: &[
                ParamDesc {
                    name: "key",
                    ty: TyRef::U32,
                },
                ParamDesc {
                    name: "x",
                    ty: TyRef::Named(TypePath {
                        namespace: "mirui",
                        name: "Prop",
                        args: &[TyRef::I32],
                    }),
                },
                ParamDesc {
                    name: "count",
                    ty: TyRef::U32,
                },
            ],
        }],
        ..ApiDescription::EMPTY
    };
    const COUNT: usize = API.callable_count();
    const TABLE: [Option<(u16, CallableRef)>; COUNT] = {
        let mut entries = [None; COUNT];
        let mut cursor = API.callables();
        let mut i = 0;
        while i < COUNT {
            entries[i] = cursor.next_entry();
            i += 1;
        }
        assert!(cursor.next_entry().is_none());
        entries
    };
    assert!(matches!(
        TABLE.map(|entry| entry.unwrap().1),
        [
            ResourceGet(_),
            ResourceTryGet(_),
            Command(_),
            EventPayload(_),
            EventEmit(_),
            EventBind(_),
            ComponentNew(_),
            ComponentBuilder { .. },
            ComponentInsert(_),
            ComponentRemove(_),
            ComponentGet(_),
            ComponentWrite(_),
            ComponentQuery(_),
            ComponentAttach(_),
            ComponentField { write: false, .. },
            ComponentField { write: true, .. },
            ModelGet { .. },
            ModelSingleton(_),
            ModelMethod { .. },
            ModelNew { .. },
            ModelPrepared { .. },
            ModelAdopt(_),
            ComposeMount(_),
            ComposePropSet {
                param: ParamDesc { name: "x", .. },
                ..
            }
        ]
    ));
    const CHECKS: [CallPolicy; COUNT] = API.call_policies();
    let mut runtime = API.callables();
    for (id, entry) in TABLE.into_iter().enumerate() {
        assert_eq!(entry.unwrap().0, id as u16);
        assert_eq!(runtime.next(), entry);
        let call = entry.unwrap().1;
        let policy = CHECKS[id];
        assert_eq!(
            policy.is_component_query(),
            matches!(call, ComponentQuery(_))
        );
        assert_eq!(
            policy.reads_entity_arg(),
            matches!(call, ComponentGet(_) | ComponentField { write: false, .. })
        );
        if matches!(call, ModelAdopt(_)) {
            assert_eq!(policy.access(), Access::Model);
        }
    }
    assert!(runtime.next().is_none());
    assert!(runtime.next().is_none());
}

#[test]
fn callable_ids_follow_section_order() {
    let ids: Vec<_> = DESC
        .callables()
        .map(|(id, c)| (id, core::mem::discriminant(&c)))
        .collect();
    // The event is host-emitted, so it has a payload reader and a binding
    // callable, and no emit.
    assert_eq!(ids.len(), 13);
    let catalog = SliceCatalog(&[&DESC]);
    assert_eq!(
        catalog.find_const("demo", "Point", "ORIGIN").unwrap().id,
        Some(0)
    );
    assert_eq!(
        catalog.find_method("demo", "Point", "len").unwrap().id,
        Some(1)
    );
    assert_eq!(
        catalog.find_module_const("demo", "geo::UNIT").unwrap().id,
        Some(2)
    );
    assert_eq!(catalog.find_fn("demo", "geo::dist").unwrap().id, Some(3));
    assert!(catalog.find_fn("demo", "dist").is_none());
    assert!(catalog.has_module("demo", "geo"));
    assert!(!catalog.has_module("demo", "ge"));
    // Re-export paths resolve to the defining path.
    assert_eq!(
        catalog.find_fn("demo", "prelude::dist").unwrap().id,
        Some(3)
    );
    assert_eq!(catalog.find_fn("demo", "shapes::dist").unwrap().id, Some(3));
    assert_eq!(
        catalog
            .find_module_const("demo", "shapes::UNIT")
            .unwrap()
            .id,
        Some(2)
    );
    assert!(catalog.has_module("demo", "shapes"));
    assert!(catalog.find_fn("demo", "prelude::UNIT").is_none());
    assert_eq!(catalog.find_resource("demo", "Point").unwrap().id, Some(4));
    // A resource's reader, its writer, then its optional reader.
    assert!(matches!(
        catalog.callable("demo", 6),
        Some(CallableRef::ResourceTryGet(_))
    ));
    assert_eq!(catalog.find_event("demo", "Moved").unwrap().id, Some(7));
    assert!(matches!(
        catalog.callable("demo", 8),
        Some(CallableRef::EventBind(_))
    ));
    assert_eq!(catalog.find_widget("demo", "Dot").unwrap().id, Some(9));
    assert!(matches!(
        catalog.callable("demo", 10),
        Some(CallableRef::PropApply { .. })
    ));
    // Widget props, the widget's component insert, then the namespace's
    // common props.
    assert_eq!(catalog.find_prop("demo", "Dot", "at").unwrap().id, Some(10));
    assert!(matches!(
        catalog.callable("demo", 11),
        Some(CallableRef::WidgetInsert(w)) if w.name == "Dot"
    ));
    assert_eq!(
        catalog.find_prop("demo", "Dot", "tint").unwrap().id,
        Some(12)
    );
    assert!(catalog.find_prop("demo", "Nope", "tint").is_none());
    assert_eq!(
        catalog
            .find_type_alias("demo", "geo::Coord")
            .unwrap()
            .target,
        TyRef::I32
    );
    assert_eq!(
        catalog.find_type_alias("demo", "Pair").unwrap().params,
        &["T"]
    );
    assert!(catalog.find_type_alias("demo", "Coord").is_none());
}

#[test]
fn call_policies_preserve_world_access_io_and_nested_closures() {
    use CallableRef::*;
    const NESTED: TyRef = TyRef::Option(&TyRef::Tuple(&[
        TyRef::I32,
        TyRef::Result(&TyRef::U32, &TyRef::Closure(&[], &TyRef::I32)),
    ]));
    const F: FnDesc = DESC.modules[0].fns[0];
    const MODULE: ModuleDesc = ModuleDesc {
        consts: &[],
        fns: &[
            F,
            FnDesc {
                params: &[ParamDesc {
                    name: "nested",
                    ty: NESTED,
                }],
                ..F
            },
            FnDesc {
                caps: Caps::READ_WORLD,
                ..F
            },
            FnDesc {
                caps: Caps::COMMANDS.union(Caps::IO),
                ..F
            },
            FnDesc {
                caps: Caps::WRITE_WORLD.union(Caps::COMMANDS),
                ..F
            },
        ],
        ..DESC.modules[0]
    };
    const API: ApiDescription = ApiDescription {
        modules: &[MODULE],
        commands: &[FnDesc {
            caps: Caps::WRITE_WORLD.union(Caps::IO),
            ..F
        }],
        ..ApiDescription::EMPTY
    }
    .sealed();
    const BINDING: NativeBinding = NativeBinding {
        description: &API,
        policies: &API.call_policies::<{ API.callable_count() }>(),
    };
    const { assert!(BINDING.is_sealed()) };
    assert_eq!(core::mem::size_of::<CallPolicy>(), 1);
    use Access::*;
    let expected = [
        (Read, Caps::PURE, true),
        (Read, Caps::PURE, false),
        (Read, Caps::PURE, false),
        (Stage, Caps::IO, false),
        (World, Caps::PURE, false),
        (Stage, Caps::IO, false),
    ];
    assert_eq!(BINDING.policies.len(), expected.len());
    for (policy, (access, caps, ambient)) in BINDING.policies.iter().zip(expected) {
        assert_eq!(policy.access(), access);
        assert_eq!(policy.required_caps(), caps);
        assert_eq!(policy.ambient_world(), ambient);
    }
    // A correct fingerprint alone cannot authorize a different call policy.
    const WRONG: NativeBinding = NativeBinding {
        description: &API,
        policies: &[CallPolicy::for_call(Fn {
            module: &MODULE,
            item: &F,
        }); 6],
    };
    assert!(!WRONG.is_sealed());
    assert!(
        !NativeBinding {
            description: &API,
            policies: &[]
        }
        .is_sealed()
    );
}

#[test]
fn fingerprint_tracks_contents() {
    assert!(DESC.is_sealed());
    let mut changed = DESC;
    changed.version = 2;
    assert!(!changed.is_sealed());
    assert_ne!(changed.sealed().fingerprint, DESC.fingerprint);

    // Which namespace an alias's target is in counts.
    let mut aliases = DESC.aliases.to_vec();
    aliases[2].namespace = None;
    let mut local = DESC;
    local.aliases = aliases.leak();
    assert_ne!(local.sealed().fingerprint, DESC.fingerprint);
}

#[cfg(feature = "alloc")]
#[test]
fn widget_operations_and_defaults_round_trip_and_participate_in_identity() {
    let dot = DESC.widgets[0];
    for widget in [
        WidgetDesc {
            default_style: DefaultStyle::Column,
            ..dot
        },
        WidgetDesc {
            can_spawn: false,
            ..dot
        },
        WidgetDesc {
            can_insert: false,
            ..dot
        },
    ] {
        let mut api = DESC;
        api.widgets = Box::leak(Box::new([widget]));
        let api = api.sealed();
        assert_ne!(api.fingerprint, DESC.fingerprint);
        assert_eq!(
            wire::decode(&wire::encode(&api)).unwrap().widgets,
            api.widgets
        );
    }
    let mut invalid = DESC;
    invalid.widgets = Box::leak(Box::new([dot, dot]));
    assert!(!invalid.sealed().is_sealed());
    assert!(wire::decode(&wire::encode(&invalid.sealed())).is_err());
}

#[cfg(feature = "alloc")]
#[test]
fn wire_form_keeps_type_aliases() {
    let decoded = wire::decode(&wire::encode(&DESC)).unwrap();
    assert_eq!(decoded.aliases, DESC.aliases);
    assert_eq!(decoded.type_aliases, DESC.type_aliases);
    assert_eq!(*decoded, DESC);
}

#[test]
fn has_host_singletons_evaluates_in_const() {
    const EMPTY_HAS_HOST: bool = ApiDescription::EMPTY.has_host_singletons();
    const DESC_HAS_HOST: bool = DESC.has_host_singletons();
    assert!(!EMPTY_HAS_HOST);
    assert!(!DESC_HAS_HOST);

    const WITH_NORMAL_MODEL: ApiDescription = ApiDescription {
        models: &[ModelDesc {
            name: "LocalState",
            generics: &[],
            fields: &[],
            methods: &[],
            constructors: &[],
            prepared: &[],
            flags: ModelFlags::NONE,
        }],
        ..ApiDescription::EMPTY
    };
    const NORMAL_HAS_HOST: bool = WITH_NORMAL_MODEL.has_host_singletons();
    assert!(!NORMAL_HAS_HOST);

    const WITH_HOST_SINGLETON: ApiDescription = ApiDescription {
        models: &[
            ModelDesc {
                name: "LocalState",
                generics: &[],
                fields: &[],
                methods: &[],
                constructors: &[],
                prepared: &[],
                flags: ModelFlags::NONE,
            },
            ModelDesc {
                name: "HostPanel",
                generics: &[],
                fields: &[],
                methods: &[],
                constructors: &[],
                prepared: &[],
                flags: ModelFlags::HOST_SINGLETON,
            },
        ],
        ..ApiDescription::EMPTY
    };
    const HOST_HAS_HOST: bool = WITH_HOST_SINGLETON.has_host_singletons();
    assert!(HOST_HAS_HOST);
}

use super::*;

/// A gesture's binding callable makes the entity a hit target and takes
/// the options as native `.configure(..)` does: none for the default, the
/// declared slots otherwise; options native code rejects skip the binding.
#[test]
fn gesture_binding_takes_options_like_native() {
    use std::rc::Rc;

    use mirui::app::App;
    use mirui::ui::HitTarget;

    let r = registry();
    let tap = r.find_event("mirui", "Tap").unwrap();
    assert_eq!(tap.item.options.len(), 1);
    let bind = link(&r, "mirui", tap.id.unwrap() + 1);
    assert!(matches!(
        r.callable("mirui", tap.id.unwrap() + 1),
        Some(CallableRef::EventBind(_))
    ));
    let handler = || mirui::api::EventHandler {
        name: "test",
        capacity: None,
        run: Rc::new(|_, _, _, _| true),
        construct: None,
    };
    let all = Caps::READ_WORLD.union(Caps::WRITE_WORLD);
    let mut app = App::headless(16, 16);
    let mut bind_with = |args: &[Val]| {
        let target = app.world.spawn_empty();
        let mut full = vec![Val::from_entity(target)];
        full.extend_from_slice(args);
        let mut cx = NativeCx::new(&mut app.world, all).with_handler(handler());
        let result = r.call(bind, &mut cx, &full, &mut []);
        (result, app.world.has::<HitTarget>(target))
    };
    assert_eq!(bind_with(&[]), (Ok(()), true));
    assert_eq!(bind_with(&[Val::u32(2)]), (Ok(()), true));
    // `Tap(0)`: native warns and skips the binding.
    assert_eq!(bind_with(&[Val::u32(0)]), (Ok(()), false));
    assert!(!bind_with(&[Val::bool(true)]).1);
    assert!(matches!(
        bind_with(&[Val::u32(2), Val::u32(3)]).0,
        Err(Trap::SlotCount { .. })
    ));
}
/// Each event says which hosts accept it, as native `EntitySourceFor`.
#[test]
fn events_describe_their_source() {
    use mirui::api::EventSourceDesc;

    let r = registry();
    let source = |name| r.find_event("mirui", name).unwrap().item.source;
    assert_eq!(source("Tap"), EventSourceDesc::Entity);
    assert_eq!(source("Pressed"), EventSourceDesc::Entity);
    assert_eq!(source("SizeChanged"), EventSourceDesc::Layout);
    assert_eq!(source("ScrollChanged"), EventSourceDesc::Scroll);
    assert_eq!(source("Key"), EventSourceDesc::Input);
    assert_eq!(source("Started"), EventSourceDesc::App);
    let slider = source("SliderValueChanged");
    assert_eq!(slider, EventSourceDesc::Widget("Slider"));
    assert!(slider.accepts("Slider") && !slider.accepts("Column"));
    assert!(!EventSourceDesc::App.accepts("Column"));
    assert!(EventSourceDesc::Entity.accepts("Column"));
    assert_eq!(
        source("TextEditingSubmitted"),
        EventSourceDesc::Widget("TextEditing")
    );
}
#[test]
fn generated_thunk_tables_need_no_heap_and_share_indices_with_owned_tables() {
    use mirui::api::__private::NativeThunks;
    use mirvm::native::{NativeThunk, VmAbi};

    const STATIC: &[NativeThunk] = <ext_b::ExtB as NativeThunks<VmAbi>>::THUNKS;
    const EMPTY: &[NativeThunk] = <Empty as NativeThunks<VmAbi>>::THUNKS;
    assert_eq!(STATIC.len(), ext_b::ExtB::description().callable_count());

    let allocations = tracking_allocator::tracked_allocations(|| {
        std::hint::black_box(mirui::api::Mirui::thunks::<VmAbi>());
        std::hint::black_box(ext_a::ExtA::thunks::<VmAbi>());
        assert!(std::hint::black_box(EMPTY).is_empty());
        assert!(Empty::thunks::<VmAbi>().is_empty());
    });
    assert_eq!(allocations, 0);

    let mut registry = NativeRegistry::new();
    registry.register::<ext_a::ExtA>().unwrap();
    registry.register::<Empty>().unwrap();
    let owned = ext_b::ExtB::thunks::<VmAbi>().to_vec();
    registry
        .register_parts(ext_b::ExtB::description(), owned)
        .unwrap();
    registry.register::<mirui::api::Mirui>().unwrap();
    let first = ext_a::ExtA::description().callable_count() as u32;
    let second = first + ext_b::ExtB::description().callable_count() as u32;
    let end = second + mirui::api::Mirui::description().callable_count() as u32;
    assert_eq!(link(&registry, "ext_b", 0), first);
    assert_eq!(link(&registry, "mirui", 0), second);
    assert!(registry.thunk(end - 1).is_some());
    assert!(registry.thunk(end).is_none());
    assert!(registry.thunk(u32::MAX).is_none());
    let dot = mirui::api::SliceCatalog(&[ext_b::ExtB::description()])
        .find_fn("ext_b", "native_bind::ext_b::dot")
        .unwrap()
        .id
        .unwrap();
    let inputs = [Val::i32(3), Val::i32(5), Val::i32(2), Val::i32(7)];
    let mut result = [Val::UNIT];
    STATIC[usize::from(dot)](&mut NativeCx::pure(), &inputs, &mut result).unwrap();
    assert_eq!(result, [Val::i32(11)]);
    assert_eq!(
        call(&registry, link(&registry, "ext_b", dot), &inputs, 1),
        [Val::i32(11)]
    );
}
#[test]
fn selected_thunks_keep_original_ids_policies_and_queries_across_namespaces() {
    const A: &mirui::api::ApiDescription = ext_a::ExtA::BINDING.description;
    const B: &mirui::api::ApiDescription = ext_b::ExtB::BINDING.description;
    const E: &mirui::api::ApiDescription = Empty::BINDING.description;
    const fn first_function(api: &mirui::api::ApiDescription) -> u16 {
        let mut entries = api.callables();
        while let Some((id, call)) = entries.next_entry() {
            if let CallableRef::Fn { .. } = call {
                return id;
            }
        }
        panic!("no free function")
    }
    const QUERY: u16 = {
        let mut entries = A.callables();
        loop {
            match entries.next_entry() {
                Some((i, CallableRef::ComponentQuery(_))) => break i,
                None => panic!("no query"),
                _ => {}
            }
        }
    };
    const IDS: [u16; 3] = [first_function(A), first_function(A) + 2, QUERY];
    const DOT_B: u16 = first_function(B);
    const PROFILE: mirvm::NativeProfile = mirvm::native_profile! {
        ext_a::ExtA => ("ext_a", 1, A.fingerprint, IDS),
        Empty => ("empty", E.version, E.fingerprint, []),
        ext_b::ExtB => ("ext_b", 1, B.fingerprint, [DOT_B]),
    };
    let full = registry();
    let modules = mirvm::ModuleRegistry::from_profile(PROFILE);
    let subset = modules.natives();
    use mirvm::native::NativeCalls;
    let allocations = tracking_allocator::tracked_allocations(|| {
        let mut installed = subset.installed();
        assert_eq!(installed.len(), 4);
        let lang = installed.next().unwrap();
        assert_eq!(lang.dependency().namespace, "lang");
        assert_eq!(
            lang.calls(),
            NativeCalls::Dense(mirvm::lang::INTRINSICS.len() as u32)
        );
        assert_eq!(lang.component_ids().len(), 0);
        let selected = installed.next().unwrap();
        assert_eq!(selected.dependency(), full.dependency("ext_a").unwrap());
        assert_eq!(selected.calls(), NativeCalls::Selected(&IDS));
        assert!(selected.component_ids().eq([QUERY]));
        assert!(!selected.calls().contains(IDS[0] + 1));
        let empty = installed.next().unwrap();
        assert_eq!(empty.calls(), NativeCalls::Dense(0));
        assert!(!empty.calls().contains(0));
        assert_eq!(empty.component_ids().len(), 0);
        let other = installed.next().unwrap();
        assert_eq!(other.calls(), NativeCalls::Selected(&[DOT_B]));
        assert_eq!(other.component_ids().len(), 0);
        let dense = full
            .installed()
            .find(|api| api.dependency().namespace == "ext_a")
            .unwrap();
        assert_eq!(dense.calls(), NativeCalls::Dense(A.callable_count() as u32));
        assert!(dense.component_ids().any(|id| id == QUERY));
    });
    assert_eq!(allocations, 0);
    let dep = full.dependency("ext_a").unwrap();
    assert_eq!(subset.dependency("ext_a"), Some(dep));
    assert!(subset.dependency("mirui").is_none());
    assert!(subset.dependency("empty").is_some());
    assert_eq!(
        full.find_fn("ext_a", "native_bind::ext_a::dot").unwrap().id,
        Some(IDS[0])
    );
    assert_eq!(
        full.find_fn("ext_a", "native_bind::ext_a::read_sensor")
            .unwrap()
            .id,
        Some(IDS[1])
    );
    for (i, id) in IDS.into_iter().enumerate() {
        let original = link(&full, "ext_a", id);
        let at = link(subset, "ext_a", id);
        assert_eq!(at, i as u32);
        assert_eq!(subset.access(at), full.access(original));
        assert_eq!(subset.component_type(at), full.component_type(original));
    }
    assert!(subset.component_type(2).is_some());
    for id in [0, IDS[0] + 1, IDS[2] + 1, u16::MAX] {
        let missing = NativeImport {
            dependency: 0,
            local_id: id,
        };
        assert_eq!(
            subset.link(&[dep], &[missing]),
            Err(NativeLinkError::BadImport(missing))
        );
    }
    assert_eq!(link(subset, "ext_b", DOT_B), 3);
    assert!(subset.thunk(4).is_none());
    let args = [Val::i32(3), Val::i32(5), Val::i32(2), Val::i32(7)];
    assert_eq!(call(subset, 0, &args, 1), [Val::i32(41)]);
    assert_eq!(call(subset, 3, &args, 1), [Val::i32(11)]);
    let mut out = [Val::UNIT];
    assert_eq!(
        subset.call(1, &mut NativeCx::pure(), &[], &mut out),
        Err(Trap::CapabilityDenied {
            required: Caps::IO.0
        })
    );
    subset
        .call(
            1,
            &mut NativeCx::new(&mut World::new(), Caps::IO),
            &[],
            &mut out,
        )
        .unwrap();
    assert_eq!(out, [Val::u32(42)]);
}
#[test]
fn namespace_without_calls_retains_its_asset_decoder_and_no_slots() {
    struct IconSet;
    impl mirui::api::ModuleAsset for IconSet {
        const KIND: &'static str = "test-icons";
        fn decode(
            _: mirui::core::resource::SharedBytes,
            _: &mut mirui::api::AssetBudget,
        ) -> Result<Self, String> {
            Ok(Self)
        }
        fn install(_: &mut World, _: mirui::api::ModuleAssetId, _: &str, _: Self) {}
        fn unload(_: &mut World, _: mirui::api::ModuleAssetId, _: &str) {}
    }
    mirui::native_manifest! {
        Icons;
        namespace = "icons";
        version = 3;
        assets: [IconSet];
    }
    let profile = mirvm::native_profile! {
        Icons => ("icons", 3, Icons::BINDING.description.fingerprint, []),
    };
    let mut registry = mirvm::ModuleRegistry::from_profile(profile);
    let decoder = registry.find_asset_vtable("test-icons").unwrap();
    assert!(
        (decoder.decode)(
            mirui::core::resource::SharedBytes::from_static(&[]),
            &mut mirui::api::AssetBudget::new(128)
        )
        .unwrap()
        .is::<IconSet>()
    );
    assert!(registry.natives().thunk(0).is_none());
    assert_eq!(
        registry.register_native::<Icons>(),
        Err(NativeLinkError::DuplicateNamespace("icons".into()))
    );
    let dep = registry.natives().dependency("icons").unwrap();
    assert!(registry.natives().link(&[dep], &[]).unwrap().is_empty());
    let bad = NativeImport {
        dependency: 0,
        local_id: 0,
    };
    assert_eq!(
        registry.natives().link(&[dep], &[bad]),
        Err(NativeLinkError::BadImport(bad))
    );
}
#[test]
fn native_profile_rejects_ambiguous_ids_and_stale_manifests() {
    use mirvm::native::profile::Selection;
    use std::panic::catch_unwind;
    const B: &mirui::api::ApiDescription = ext_b::ExtB::BINDING.description;
    for (name, version, fingerprint, ids) in [
        ("ext_a", 1, B.fingerprint, [0, 1]),
        ("ext_b", 2, B.fingerprint, [0, 1]),
        ("ext_b", 1, B.fingerprint ^ 1, [0, 1]),
        ("ext_b", 1, B.fingerprint, [0, 0]),
        ("ext_b", 1, B.fingerprint, [1, 0]),
        ("ext_b", 1, B.fingerprint, [1, u16::MAX]),
    ] {
        assert!(
            catch_unwind(|| Selection::new::<ext_b::ExtB>(name, version, fingerprint, ids))
                .is_err()
        );
    }
    const TABLE: &Selection<1> = &Selection::new::<ext_b::ExtB>("ext_b", 1, B.fingerprint, [0]);
    const DUPLICATE: &[mirvm::native::profile::SelectedApi] = &[TABLE.as_api(), TABLE.as_api()];
    assert!(catch_unwind(|| mirvm::NativeProfile::selected(DUPLICATE)).is_err());
}
#[test]
fn mirui_description_is_sealed_and_fully_linked() {
    let desc = mirui::api::Mirui::description();
    assert_eq!(desc.namespace, "mirui");
    assert!(desc.is_sealed());
    assert_eq!(
        desc.callable_count(),
        mirui::api::Mirui::thunks::<mirvm::native::VmAbi>().len()
    );
    for name in [
        "Fixed",
        "Color",
        "Point",
        "Rect",
        "Dimension",
        "Signal",
        "Theme",
    ] {
        assert!(desc.find_type(name).is_some(), "{name}");
    }
}
#[test]
fn standard_profile_installs_enabled_feature_namespaces_once() {
    let modules = mirvm::ModuleRegistry::from_profile(mirvm::NativeProfile::default());
    for desc in [
        mirui::api::MiruiAudio::description(),
        mirui::api::MiruiPersistence::description(),
    ] {
        let mut matches = modules
            .natives()
            .installed()
            .filter(|api| api.dependency().namespace == desc.namespace);
        let api = matches.next().expect(desc.namespace);
        assert_eq!(api.dependency().fingerprint, desc.fingerprint);
        assert_eq!(
            api.calls(),
            mirvm::native::NativeCalls::Dense(desc.callable_count() as u32)
        );
        assert!(matches.next().is_none());
    }
}
#[test]
fn wrapper_commands_and_feature_namespaces_link() {
    let desc = mirui::api::Mirui::description();
    for name in [
        "clipboard.copy",
        "clipboard.cut",
        "clipboard.paste",
        "selection.select_all",
        "text_input.commit",
        "text_input.set_mode",
    ] {
        assert!(desc.commands.iter().any(|c| c.name == name), "{name}");
    }

    let mut r = Bindings::with_mirui();
    r.register::<mirui::api::MiruiAudio>().unwrap();
    r.register::<mirui::api::MiruiPersistence>().unwrap();
    for (desc, count) in [
        (
            mirui::api::MiruiAudio::description(),
            mirui::api::MiruiAudio::thunks::<mirvm::native::VmAbi>().len(),
        ),
        (
            mirui::api::MiruiPersistence::description(),
            mirui::api::MiruiPersistence::thunks::<mirvm::native::VmAbi>().len(),
        ),
    ] {
        assert!(desc.is_sealed());
        assert_eq!(desc.callable_count(), count);
    }
    assert!(
        r.find_command("mirui_persistence", "persistence.save_all")
            .is_some()
    );
    assert!(
        r.find_method("mirui_audio", "AudioHandle", "play")
            .is_some()
    );
    assert!(r.find_resource("mirui_audio", "AudioHandle").is_some());

    // AudioTone::new(60, Square, 120, 200).with_delay_ms(30)
    let tone = call(
        &r,
        method(&r, "mirui_audio", "AudioTone", "new"),
        &[Val::u32(60), Val::u32(2), Val::u32(120), Val::u32(200)],
        5,
    );
    let delayed = call(
        &r,
        method(&r, "mirui_audio", "AudioTone", "with_delay_ms"),
        &[tone[0], tone[1], tone[2], tone[3], tone[4], Val::u32(30)],
        5,
    );
    let fields: Vec<u32> = delayed.iter().map(|v| v.as_u32().unwrap()).collect();
    assert_eq!(fields, [60, 2, 120, 200, 30]);

    // NoteEvent::new(0, 4, 64, 100, Triangle)
    let note = call(
        &r,
        method(&r, "mirui_audio", "NoteEvent", "new"),
        &[
            Val::u32(0),
            Val::u32(4),
            Val::u32(64),
            Val::u32(100),
            Val::u32(1),
        ],
        5,
    );
    let fields: Vec<u32> = note.iter().map(|v| v.as_u32().unwrap()).collect();
    assert_eq!(fields, [0, 4, 64, 100, 1]);
}
#[test]
fn animation_and_theme_values_through_thunks() {
    let r = registry();
    // Transition::spring(300, 0): tag 1, then the SpringConfig payload.
    let spring = call(
        &r,
        method(&r, "mirui", "Transition", "spring"),
        &[Val::u32(300), Val::fixed(Fixed::ZERO)],
        3,
    );
    assert_eq!(spring[0].as_u32().unwrap(), 1);
    let duration = call(
        &r,
        method(&r, "mirui", "Transition", "duration_ms"),
        &spring,
        1,
    );
    assert_eq!(duration[0].as_u32().unwrap(), 300);

    // Tween::ease_to(0, 10, 100), ticked halfway, reads between the ends.
    // The easing curve crosses as a handle.
    let mut handles = HandleTable::new();
    let mut cx = NativeCx::pure().with_handles(&mut handles);
    let ease_to = method(&r, "mirui", "Tween", "ease_to");
    let tick = method(&r, "mirui", "Tween", "tick");
    let value = method(&r, "mirui", "Tween", "value");
    let mut tween = vec![Val::UNIT; 6];
    r.call(
        ease_to,
        &mut cx,
        &[
            Val::fixed(Fixed::ZERO),
            Val::fixed(Fixed::from_int(10)),
            Val::u32(100),
        ],
        &mut tween,
    )
    .unwrap();
    let mut args = tween.clone();
    args.push(Val::u32(50));
    let mut ticked = vec![Val::UNIT; 6];
    r.call(tick, &mut cx, &args, &mut ticked).unwrap();
    let mut out = [Val::UNIT];
    r.call(value, &mut cx, &ticked, &mut out).unwrap();
    let v = out[0].as_fixed().unwrap();
    assert!(v > Fixed::ZERO && v < Fixed::from_int(10), "{v:?}");

    let desc = mirui::api::Mirui::description();
    for name in [
        "ThemedColor",
        "ColorToken",
        "ThemeCatalog",
        "Locale",
        "Easing",
    ] {
        assert!(desc.find_type(name).is_some(), "{name}");
    }
    assert!(r.find_resource("mirui", "ThemeCatalog").is_some());
    assert!(r.find_fn("mirui", "core::i18n::locale").is_some());
    assert!(r.find_method("mirui", "Theme", "with").is_some());
}
#[test]
fn typed_pipeline_priority_descriptions() {
    let r = registry();
    let fail = |index: u32, args: &[Val], out_len: usize| {
        let mut out = vec![Val::UNIT; out_len];
        r.call(index, &mut NativeCx::pure(), args, &mut out)
            .unwrap_err()
    };
    let by_i32 = |name: &str| {
        let entry = r
            .find_callable("mirui", &mut |c| {
                matches!(c, CallableRef::Method { owner, item }
                    if item.name == name
                        && owner.trait_name.is_some()
                        && matches!(owner.self_ty, mirui::api::TyRef::Named(p) if p.name == "Fixed")
                        && item.params.first().is_some_and(|p| p.ty == mirui::api::TyRef::I32))
            })
            .unwrap_or_else(|| panic!("Fixed {name} i32"));
        link(&r, "mirui", entry.id.unwrap())
    };
    let six = call(
        &r,
        by_i32("mul"),
        &[Val::fixed(Fixed::from_int(2)), Val::i32(3)],
        1,
    );
    assert_eq!(six[0].as_fixed().unwrap(), Fixed::from_int(6));
    let half = call(&r, by_i32("div"), &[Val::fixed(Fixed::ONE), Val::i32(2)], 1);
    assert_eq!(half[0].as_fixed().unwrap(), Fixed::from_ratio(1, 2));
    assert_eq!(
        fail(by_i32("div"), &[Val::fixed(Fixed::ONE), Val::i32(0)], 1),
        Trap::DivideByZero
    );
    assert_eq!(
        fail(by_i32("div"), &[Val::fixed(Fixed::MIN), Val::i32(-1)], 1),
        Trap::Overflow
    );

    let skew = method(&r, "mirui", "Transform", "skew_deg");
    let sheared = call(
        &r,
        skew,
        &[Val::fixed(Fixed::from_int(45)), Val::fixed(Fixed::ZERO)],
        6,
    );
    assert!(sheared[1].as_fixed().unwrap() > Fixed::ZERO);
    assert_eq!(
        fail(
            skew,
            &[Val::fixed(Fixed::from_int(90)), Val::fixed(Fixed::ZERO)],
            6
        ),
        Trap::DivideByZero
    );

    assert!(r.find_const("mirui", "Transform", "IDENTITY").is_some());
    for path in [
        "anim::ease::LINEAR",
        "anim::ease::OUT_BOUNCE",
        "anim::SMOOTH",
    ] {
        assert!(r.find_module_const("mirui", path).is_some(), "{path}");
    }
    for (ty, name) in [
        ("Transition", "tween"),
        ("Transition", "fade"),
        ("Presence", "new"),
        ("Presence", "slide_px"),
        ("Transform", "compose"),
        ("Transform", "inverse"),
    ] {
        assert!(r.find_method("mirui", ty, name).is_some(), "{ty}::{name}");
    }
    let doc = r.find_model("mirui", "TextDocument").unwrap();
    assert!(doc.fields.is_empty());
    let methods: Vec<_> = doc.methods.iter().map(|m| m.name).collect();
    for name in ["set_capacity", "set_text", "replace", "len", "revision"] {
        assert!(methods.contains(&name), "TextDocument::{name}");
    }
}
#[test]
fn module_items_resolve_at_their_real_and_reexported_paths() {
    use mirui::anim::{SNAPPY, ease};
    let r = registry();
    let read = |path: &str, handles: &mut HandleTable, out_len: usize| {
        let entry = r
            .find_module_const("mirui", path)
            .unwrap_or_else(|| panic!("{path}"));
        let mut out = vec![Val::UNIT; out_len];
        let mut cx = NativeCx::pure().with_handles(handles);
        r.call(link(&r, "mirui", entry.id.unwrap()), &mut cx, &[], &mut out)
            .unwrap();
        (entry.item, out)
    };
    let mut handles = HandleTable::new();

    // A `static` reads as its address: a built-in curve crosses as a plain
    // word naming it, which reads back as `&ease::OUT` itself.
    let (item, out) = read("anim::ease::OUT", &mut handles, 1);
    let CallableRef::ModuleConst { module, item } = item else {
        panic!()
    };
    assert_eq!(module.path, "anim::ease");
    assert!(item.is_static);
    assert!(mirvm::native::NativeHandles::get(&handles, out[0]).is_err());
    let curve =
        <&'static mirui::anim::Easing as mirui::api::ApiValue>::read::<mirvm::native::VmAbi>(
            &mut NativeCx::pure().with_handles(&mut handles),
            &out,
            0,
        )
        .unwrap();
    assert!(core::ptr::eq(curve, &ease::OUT));

    // A `const` reads as its value, by its defining path or the prelude's.
    let native = mirui::api::ApiValue::write::<mirvm::native::VmAbi>;
    let mut expected = vec![Val::UNIT; 3];
    native(SNAPPY, &mut NativeCx::pure(), &mut expected).unwrap();
    for path in ["anim::SNAPPY", "prelude::SNAPPY"] {
        let (_, out) = read(path, &mut handles, 3);
        assert_eq!(out, expected, "{path}");
    }
    assert!(r.find_module_const("mirui", "SNAPPY").is_none());
    assert!(r.has_module("mirui", "anim::ease"));
    assert!(r.has_module("mirui", "prelude"));
    assert!(r.find_fn("mirui", "core::i18n::locale").is_some());
    // Feature namespaces sit at their native module paths.
    let mut r = r;
    r.register::<mirui::api::MiruiAudio>().unwrap();
    r.register::<mirui::api::MiruiPersistence>().unwrap();
    assert_eq!(r.mounted_at("mirui", "audio"), Some("mirui_audio"));
    assert_eq!(
        r.mounted_at("mirui", "core::persistence"),
        Some("mirui_persistence")
    );
}
#[test]
fn framework_model_constructors_prepare_locals_and_adopt_them() {
    use mirui::prelude::*;
    use mirui::ui::widgets::TextDocument;

    let r = registry();
    let doc = r.find_model("mirui", "TextDocument").unwrap();
    let names = |list: &[mirui::api::FnDesc]| list.iter().map(|f| f.name).collect::<Vec<_>>();
    assert_eq!(names(doc.constructors), ["new"]);
    assert!(names(doc.prepared).contains(&"set_text"));
    assert!(doc.adoptable());
    let id = |pred: &mut dyn FnMut(&CallableRef) -> bool| {
        link(
            &r,
            "mirui",
            r.find_callable("mirui", pred).unwrap().id.unwrap(),
        )
    };
    let new = id(
        &mut |c| matches!(c, CallableRef::ModelNew { model, .. } if model.name == "TextDocument"),
    );
    let prepared = |name: &'static str| {
        id(&mut move |c| {
            matches!(c, CallableRef::ModelPrepared { model, item }
                if model.name == "TextDocument" && item.name == name)
        })
    };
    let adopt = id(&mut |c| matches!(c, CallableRef::ModelAdopt(m) if m.name == "TextDocument"));
    let len = id(&mut |c| {
        matches!(c, CallableRef::ModelMethod { model, item }
            if model.name == "TextDocument" && item.name == "len")
    });

    // let mut d = TextDocument::new(); d.set_capacity(64); d.set_text("Draft");
    let mut native = TextDocument::new();
    native.set_capacity(64).unwrap();
    native.set_text("Draft").unwrap();

    let mut app = App::headless(16, 16);
    let mut handles = HandleTable::new();
    let mut strings = Strings::default();
    let text = strings.alloc("Draft").unwrap();
    let mut local = [Val::UNIT];
    let mut cx = NativeCx::new(&mut app.world, Caps::ALL)
        .with_handles(&mut handles)
        .with_strings(&mut strings);
    r.call(new, &mut cx, &[], &mut local).unwrap();
    let mut out = [Val::UNIT; 5];
    r.call(
        prepared("set_capacity"),
        &mut cx,
        &[local[0], Val::u32(64)],
        &mut out,
    )
    .unwrap();
    assert_eq!(out[1].as_u32().unwrap(), 0, "Ok");
    r.call(prepared("set_text"), &mut cx, &[out[0], text], &mut out)
        .unwrap();
    assert_eq!(out[1].as_u32().unwrap(), 0, "Ok");
    let prepared_local = out[0];
    let held = mirvm::native::NativeHandles::get(&handles, prepared_local).unwrap();
    let value = held.downcast_ref::<TextDocument>().unwrap();
    assert_eq!(value.len(), native.len());
    assert_eq!(value.capacity(), native.capacity());

    // field: d.into()
    let mut model = [Val::UNIT];
    let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
    r.call(adopt, &mut cx, &[prepared_local], &mut model)
        .unwrap();
    let mut n = [Val::UNIT];
    r.call(len, &mut cx, &[model[0]], &mut n).unwrap();
    assert_eq!(n[0].as_u32().unwrap() as usize, native.len());
}
#[test]
fn text_editing_binds_the_framework_document_handle_like_native() {
    use mirui::prelude::*;
    use mirui::ui::widgets::{TextDocument, TextEditing, TextSelection};
    use mirvm::native::NativeHandles;

    let r = registry();
    let editing = r.find_component("mirui", "TextEditing").unwrap();
    assert_eq!(editing.item.params.len(), 1);
    assert_eq!(editing.item.params[0].name, "document");
    let new = link(&r, "mirui", editing.id.unwrap());
    let insert = link(&r, "mirui", editing.id.unwrap() + 1);
    let default = method(&r, "mirui", "TextEditing", "default");
    let adopt = link(
        &r,
        "mirui",
        r.find_callable(
            "mirui",
            &mut |c| matches!(c, CallableRef::ModelAdopt(m) if m.name == "TextDocument"),
        )
        .unwrap()
        .id
        .unwrap(),
    );
    let model_new = link(
        &r,
        "mirui",
        r.find_callable(
            "mirui",
            &mut |c| matches!(c, CallableRef::ModelNew { model, .. } if model.name == "TextDocument"),
        )
        .unwrap()
        .id
        .unwrap(),
    );

    let mut app = App::headless(16, 16);
    let mut handles = HandleTable::new();
    let mut strings = Strings::default();
    let draft = strings.alloc("Draft").unwrap();

    // field: TextDocument::new().into(); [TextEditing::new(field)] on two
    // editors, then the second editor sets the text.
    let (a, b) = {
        let mut cx = NativeCx::new(&mut app.world, Caps::ALL)
            .with_handles(&mut handles)
            .with_strings(&mut strings);
        let mut local = [Val::UNIT];
        r.call(model_new, &mut cx, &[], &mut local).unwrap();
        let mut doc = [Val::UNIT];
        r.call(adopt, &mut cx, &local, &mut doc).unwrap();
        let mut a = [Val::UNIT];
        r.call(new, &mut cx, &doc, &mut a).unwrap();
        let mut b = [Val::UNIT];
        r.call(new, &mut cx, &doc, &mut b).unwrap();
        let mut out = [Val::UNIT; 5];
        r.call(
            method(&r, "mirui", "TextEditing", "set_text"),
            &mut cx,
            &[b[0], draft],
            &mut out,
        )
        .unwrap();
        assert_eq!(out[1].as_u32().unwrap(), 0, "Ok");
        (a[0], out[0])
    };
    let editor = |v: Val| {
        handles
            .get(v)
            .unwrap()
            .downcast_ref::<TextEditing>()
            .unwrap()
            .clone()
    };
    let (a, b) = (editor(a), editor(b));
    assert_eq!(a.len(), "Draft".len(), "shared document");
    assert_eq!(b.cursor(), "Draft".len(), "the writer's caret moves");
    assert_eq!(a.cursor(), 0, "the other editor keeps its selection");

    // The same through native code.
    let native_doc = app.add_model(TextDocument::new()).finish();
    let native_a = TextEditing::new(native_doc.clone());
    let mut native_b = TextEditing::new(native_doc);
    native_b.set_text("Draft").unwrap();
    assert_eq!(native_a.len(), a.len());
    assert_eq!(native_b.selection(), b.selection());
    assert_eq!(
        b.selection(),
        TextSelection {
            anchor: 5,
            cursor: 5
        }
    );

    // `[TextEditing::default()]` and the component insert.
    let host = app.world.spawn_empty();
    {
        let mut cx = NativeCx::new(&mut app.world, Caps::ALL).with_handles(&mut handles);
        let mut local = [Val::UNIT];
        r.call(default, &mut cx, &[], &mut local).unwrap();
        let mut n = [Val::UNIT; 2];
        r.call(
            method(&r, "mirui", "TextEditing", "capacity"),
            &mut cx,
            &local,
            &mut n,
        )
        .unwrap();
        let got = match n[0].as_u32().unwrap() {
            0 => None,
            1 => Some(n[1].as_u32().unwrap() as usize),
            tag => panic!("unexpected Option tag {tag}"),
        };
        assert_eq!(got, TextEditing::default().capacity());
        let held = local[0];
        mirui::api::__private::run_with_commands(&mut app.world, |world, commands| {
            let mut cx = NativeCx::new(world, Caps::ALL)
                .with_commands(commands)
                .with_handles(&mut handles);
            r.call(insert, &mut cx, &[Val::from_entity(host), held], &mut [])
                .unwrap();
        })
        .unwrap();
    }
    assert!(app.world.get::<TextEditing>(host).is_some());
}
#[test]
fn refmut_calls_on_a_component_write_back_like_native_mutation() {
    use mirui::prelude::*;
    use mirui::ui::widgets::{TextDocument, TextEditing, TextSelection};

    let r = registry();
    let editing = r.find_component("mirui", "TextEditing").unwrap();
    let id = editing.id.unwrap();
    assert!(matches!(
        r.callable("mirui", id + 3),
        Some(CallableRef::ComponentGet(c)) if c.name == "TextEditing"
    ));
    assert!(matches!(
        r.callable("mirui", id + 4),
        Some(CallableRef::ComponentWrite(c)) if c.name == "TextEditing"
    ));
    let (get, write) = (link(&r, "mirui", id + 3), link(&r, "mirui", id + 4));
    let set_text = method(&r, "mirui", "TextEditing", "set_text");
    let set_selection = method(&r, "mirui", "TextEditing", "set_selection");

    // Two worlds with the same editor; one is mutated in place natively,
    // the other through query get -> RefMut method -> write.
    let mut native = App::headless(16, 16);
    let mut thunk = App::headless(16, 16);
    let mut entities = Vec::new();
    for app in [&mut native, &mut thunk] {
        let doc = app.add_model(TextDocument::new()).finish();
        let e = app.world.spawn_empty();
        app.world.insert(e, TextEditing::new(doc));
        entities.push(e);
    }
    {
        let editor = native.world.get_mut::<TextEditing>(entities[0]).unwrap();
        editor.set_text("Draft").unwrap();
        editor
            .set_selection(TextSelection {
                anchor: 1,
                cursor: 3,
            })
            .unwrap();
    }

    let e = entities[1];
    let bare = Val::from_entity(thunk.world.spawn_empty());
    let mut handles = HandleTable::new();
    let mut strings = Strings::default();
    let draft = strings.alloc("Draft").unwrap();
    let mut cx = NativeCx::new(&mut thunk.world, Caps::ALL)
        .with_handles(&mut handles)
        .with_strings(&mut strings);
    let mut recv = [Val::UNIT];
    r.call(get, &mut cx, &[Val::from_entity(e)], &mut recv)
        .unwrap();
    let mut out = [Val::UNIT; 5];
    r.call(set_text, &mut cx, &[recv[0], draft], &mut out)
        .unwrap();
    r.call(write, &mut cx, &[Val::from_entity(e), out[0]], &mut [])
        .unwrap();
    r.call(get, &mut cx, &[Val::from_entity(e)], &mut recv)
        .unwrap();
    use mirui::ui::widgets::text_document::TextEditError;
    let slots = <Result<bool, TextEditError> as mirui::api::ApiType>::SLOTS;
    let mut out = vec![Val::UNIT; 1 + slots];
    r.call(
        set_selection,
        &mut cx,
        &[recv[0], Val::u32(1), Val::u32(3)],
        &mut out,
    )
    .unwrap();
    r.call(write, &mut cx, &[Val::from_entity(e), out[0]], &mut [])
        .unwrap();
    // No component on the entity: get and write trap.
    assert!(r.call(get, &mut cx, &[bare], &mut recv).is_err());
    assert!(r.call(write, &mut cx, &[bare, out[0]], &mut []).is_err());

    let a = native.world.get::<TextEditing>(entities[0]).unwrap();
    let b = thunk.world.get::<TextEditing>(e).unwrap();
    assert_eq!(b.selection(), a.selection());
    assert_eq!(b.len(), a.len());
    assert_eq!(b.read(|t| t.to_string()), a.read(|t| t.to_string()));
}
/// The attach callable inserts at once, with no command queue, as a native
/// `world.insert` does.
#[test]
fn component_attach_inserts_like_a_native_insert() {
    use mirui::prelude::*;
    use mirui::ui::widgets::TextEditing;

    let r = registry();
    let ns = "mirui";
    let attach = r
        .find_callable(
            ns,
            &mut |c| matches!(c, CallableRef::ComponentAttach(c) if c.name == "TextEditing"),
        )
        .unwrap();
    let attach = link(&r, ns, attach.id.unwrap());
    let default = method(&r, ns, "TextEditing", "default");

    let mut native = App::headless(16, 16);
    let mut thunk = App::headless(16, 16);
    let a = native.world.spawn_empty();
    native.world.insert(a, TextEditing::default());

    let b = thunk.world.spawn_empty();
    let mut handles = HandleTable::new();
    let mut cx = NativeCx::new(&mut thunk.world, Caps::ALL).with_handles(&mut handles);
    let mut value = [Val::UNIT];
    r.call(default, &mut cx, &[], &mut value).unwrap();
    r.call(attach, &mut cx, &[Val::from_entity(b), value[0]], &mut [])
        .unwrap();
    let (x, y) = (
        native.world.get::<TextEditing>(a).unwrap(),
        thunk.world.get::<TextEditing>(b).unwrap(),
    );
    assert_eq!(y.capacity(), x.capacity());
    assert_eq!(y.selection(), x.selection());
}
/// `id: "name"` in a typed compose: `NamedId::new` returns a described
/// value, which attaches as native code inserts `NamedId::new(lit)`.
#[test]
fn a_named_id_is_a_typed_value_attached_like_native() {
    use mirui::prelude::*;
    use mirui::ui::NamedId;

    let r = registry();
    let ns = "mirui";
    assert!(r.find_type(ns, "NamedId").is_some());
    let named = r.find_component(ns, "NamedId").unwrap();
    assert_eq!(named.item.params.len(), 1);
    let new = link(&r, ns, named.id.unwrap());
    let attach = r
        .find_callable(
            ns,
            &mut |c| matches!(c, CallableRef::ComponentAttach(c) if c.name == "NamedId"),
        )
        .unwrap();
    let attach = link(&r, ns, attach.id.unwrap());

    let mut native = App::headless(16, 16);
    let a = native.world.spawn_empty();
    native.world.insert(a, NamedId::new("panel"));

    let mut thunk = App::headless(16, 16);
    let b = thunk.world.spawn_empty();
    let mut handles = HandleTable::new();
    let mut strings = Strings::default();
    let panel = strings.alloc("panel").unwrap();
    let mut cx = NativeCx::new(&mut thunk.world, Caps::ALL)
        .with_handles(&mut handles)
        .with_strings(&mut strings);
    let mut value = [Val::UNIT];
    r.call(new, &mut cx, &[panel], &mut value).unwrap();
    r.call(attach, &mut cx, &[Val::from_entity(b), value[0]], &mut [])
        .unwrap();
    assert_eq!(
        thunk.world.get::<NamedId>(b),
        native.world.get::<NamedId>(a)
    );
}
#[test]
fn derived_trait_methods_call_the_native_impls() {
    let r = registry();
    let (a, b) = (Fixed::from_int(3), Fixed::HALF);
    use mirui::api::{ApiType, TyRef};
    const FIXED: TyRef = <Fixed as ApiType>::TY;
    // `Fixed` also compares with `i32`; pick the `Self` overloads.
    let fx = |name: &str, args: &[Fixed]| {
        let index = match name {
            "eq" | "ne" | "lt" | "le" | "gt" | "ge" => {
                method_of(&r, FIXED, name, Some(TyRef::Ref(&FIXED)))
            }
            _ => method(&r, "mirui", "Fixed", name),
        };
        let args: Vec<Val> = args.iter().map(|v| Val::fixed(*v)).collect();
        call(&r, index, &args, 1)[0]
    };
    assert_eq!(fx("max", &[a, b]).as_fixed().unwrap(), a.max(b));
    assert_eq!(fx("min", &[a, b]).as_fixed().unwrap(), a.min(b));
    assert_eq!(
        fx("clamp", &[a, b, Fixed::ONE]).as_fixed().unwrap(),
        a.clamp(b, Fixed::ONE)
    );
    assert_eq!(fx("lt", &[a, b]).as_bool().unwrap(), a < b);
    assert_eq!(fx("le", &[a, a]).as_bool().unwrap(), a <= a);
    assert_eq!(fx("gt", &[a, b]).as_bool().unwrap(), a > b);
    assert_eq!(fx("ge", &[a, b]).as_bool().unwrap(), a >= b);
    assert_eq!(fx("eq", &[a, a]).as_bool().unwrap(), a == a);
    assert_eq!(fx("ne", &[a, b]).as_bool().unwrap(), a != b);
    assert_eq!(fx("clone", &[a]).as_fixed().unwrap(), a);
    assert_eq!(fx("default", &[]).as_fixed().unwrap(), Fixed::default());
    // `Ord::clamp` panics on `min > max`; the thunk traps instead.
    let mut out = [Val::UNIT];
    assert_eq!(
        r.call(
            method(&r, "mirui", "Fixed", "clamp"),
            &mut NativeCx::pure(),
            &[Val::fixed(a), Val::fixed(Fixed::ONE), Val::fixed(b)],
            &mut out,
        )
        .unwrap_err(),
        Trap::OutOfBounds
    );

    // Derived on an extension type: `Vec2` derives Clone, PartialEq, Default.
    let v = [Val::i32(2), Val::i32(5)];
    let w = [Val::i32(2), Val::i32(6)];
    let eq = method(&r, "ext_a", "Vec2", "eq");
    assert!(call(&r, eq, &[v, v].concat(), 1)[0].as_bool().unwrap());
    assert!(!call(&r, eq, &[v, w].concat(), 1)[0].as_bool().unwrap());
    let d = call(&r, method(&r, "ext_a", "Vec2", "default"), &[], 2);
    assert_eq!((d[0].as_i32().unwrap(), d[1].as_i32().unwrap()), (0, 0));
    let c = call(&r, method(&r, "ext_a", "Vec2", "clone"), &v, 2);
    assert_eq!((c[0].as_i32().unwrap(), c[1].as_i32().unwrap()), (2, 5));
    // No derived `Ord` on `Vec2`, so no `max`.
    assert!(r.find_method("ext_a", "Vec2", "max").is_none());

    // Hand-written `Default` impls are described the same way.
    let t = r.find_method("mirui", "Transform", "default").unwrap();
    let identity = r.find_const("mirui", "Transform", "IDENTITY").unwrap();
    let slots = <mirui::types::Transform as mirui::api::ApiType>::SLOTS;
    assert_eq!(
        call(&r, link(&r, "mirui", t.id.unwrap()), &[], slots),
        call(&r, link(&r, "mirui", identity.id.unwrap()), &[], slots)
    );
    for ty in ["Theme", "ThemeCatalog"] {
        assert!(r.find_method("mirui", ty, "default").is_some(), "{ty}");
    }
}
#[test]
fn derived_comparisons_validate_both_operands_before_writing() {
    let r = registry();
    let mut cx = NativeCx::pure();
    let mut out = [Val::u32(81)];
    let ok = Val::i32(3);
    let bad = Val::UNIT;
    for name in ["eq", "ne"] {
        let op = method(&r, "ext_a", "Vec2", name);
        let args = [bad, ok, ok, bad];
        assert_eq!(
            r.call(op, &mut cx, &args[..3], &mut []),
            Err(Trap::SlotCount {
                expected: 4,
                got: 3
            })
        );
        assert_eq!(
            r.call(op, &mut cx, &args, &mut []),
            Err(Trap::SlotCount {
                expected: 1,
                got: 0
            })
        );
        // The argument is borrowed before the receiver, as in other &self calls.
        assert_eq!(
            r.call(op, &mut cx, &args, &mut out),
            Err(Trap::BadSlot { index: 3 })
        );
        assert_eq!(
            r.call(op, &mut cx, &[ok, bad, ok, ok], &mut out),
            Err(Trap::BadSlot { index: 1 })
        );
        assert_eq!(out, [Val::u32(81)]);
    }
}
#[test]
fn trait_impls_between_described_types_call_the_native_impls() {
    use mirui::api::{ApiType, TyRef};
    use mirui::input::event::scroll::ScrollTarget;
    use mirui::types::Dimension;
    use mirui::ui::theme::ThemeId;
    let r = registry();
    let fixed = <Fixed as ApiType>::TY;
    let dim = <Dimension as ApiType>::TY;

    // Fixed::from(7), Fixed::from(3u16) and the comparisons with i32 both ways.
    let from_i32 = method_of(&r, fixed, "from", Some(TyRef::I32));
    assert_eq!(
        call(&r, from_i32, &[Val::i32(7)], 1)[0].as_fixed().unwrap(),
        Fixed::from(7)
    );
    let from_u16 = method_of(&r, fixed, "from", Some(TyRef::U16));
    assert_eq!(
        call(&r, from_u16, &[Val::u32(3)], 1)[0].as_fixed().unwrap(),
        Fixed::from(3u16)
    );
    let half = Fixed::HALF;
    let lt = method_of(&r, fixed, "lt", Some(TyRef::Ref(&TyRef::I32)));
    assert_eq!(
        call(&r, lt, &[Val::fixed(half), Val::i32(1)], 1)[0]
            .as_bool()
            .unwrap(),
        half < 1
    );
    const FIXED: TyRef = <Fixed as ApiType>::TY;
    let ge = method_of(&r, TyRef::I32, "ge", Some(TyRef::Ref(&FIXED)));
    assert_eq!(
        call(&r, ge, &[Val::i32(1), Val::fixed(half)], 1)[0]
            .as_bool()
            .unwrap(),
        1 >= half
    );
    let eq = method_of(&r, fixed, "eq", Some(TyRef::Ref(&TyRef::I32)));
    assert!(
        call(&r, eq, &[Val::fixed(Fixed::from_int(2)), Val::i32(2)], 1)[0]
            .as_bool()
            .unwrap()
    );

    // Dimension arithmetic: px(10) * 1.5 and / 0 trapping like a checked divide.
    let slots = <Dimension as ApiType>::SLOTS;
    let mut handles = HandleTable::new();
    let mut cx = NativeCx::pure().with_handles(&mut handles);
    let mut px = vec![Val::UNIT; slots];
    mirui::api::ApiValue::write::<mirvm::native::VmAbi>(Dimension::px(10), &mut cx, &mut px)
        .unwrap();
    let mul = method_of(&r, dim, "mul", Some(fixed));
    let mut out = vec![Val::UNIT; slots];
    let args = [px.clone(), vec![Val::fixed(Fixed::from_f32(1.5))]].concat();
    r.call(mul, &mut cx, &args, &mut out).unwrap();
    let got: Dimension =
        mirui::api::ApiValue::read::<mirvm::native::VmAbi>(&mut cx, &out, 0).unwrap();
    assert_eq!(got, Dimension::px(10) * Fixed::from_f32(1.5));
    let div = method_of(&r, dim, "div", Some(fixed));
    let args = [px, vec![Val::fixed(Fixed::ZERO)]].concat();
    assert!(r.call(div, &mut cx, &args, &mut out).is_err());

    // ScrollTarget::from((entity, 3)) and ThemeId == "dark".
    let mut world = World::new();
    let e = world.spawn_empty();
    let target = <ScrollTarget as ApiType>::TY;
    let tuple = <(mirui::ecs::Entity, u32) as ApiType>::TY;
    let from_tuple = method_of(&r, target, "from", Some(tuple));
    let mut out = vec![Val::UNIT; <ScrollTarget as ApiType>::SLOTS];
    r.call(
        from_tuple,
        &mut cx,
        &[Val::from_entity(e), Val::u32(3)],
        &mut out,
    )
    .unwrap();
    let mut native = vec![Val::UNIT; out.len()];
    mirui::api::ApiValue::write::<mirvm::native::VmAbi>(
        ScrollTarget::from((e, 3u32)),
        &mut cx,
        &mut native,
    )
    .unwrap();
    assert_eq!(out, native);

    let mut strings = Strings::default();
    let dark = strings.alloc("dark").unwrap();
    let mut cx = NativeCx::pure()
        .with_handles(&mut handles)
        .with_strings(&mut strings);
    let mut id = [Val::UNIT];
    mirui::api::ApiValue::write::<mirvm::native::VmAbi>(
        ThemeId::from_owned("dark"),
        &mut cx,
        &mut id,
    )
    .unwrap();
    let eq = method_of(&r, <ThemeId as ApiType>::TY, "eq", Some(TyRef::Str));
    let mut out = [Val::UNIT];
    r.call(eq, &mut cx, &[id[0], dark], &mut out).unwrap();
    assert!(out[0].as_bool().unwrap());
}
#[test]
fn fixed64_api_through_thunks() {
    use mirui::types::Fixed64;
    let r = registry();
    let slots = <Fixed64 as mirui::api::ApiType>::SLOTS;
    let from_fixed = call(
        &r,
        method(&r, "mirui", "Fixed64", "from_fixed"),
        &[Val::fixed(Fixed::from_int(2))],
        slots,
    );
    let from_int = call(
        &r,
        method(&r, "mirui", "Fixed64", "from_int"),
        &[Val::u32(3), Val::u32(0)],
        slots,
    );
    let zero = r.find_const("mirui", "Fixed64", "ZERO").unwrap();
    let zero = call(&r, link(&r, "mirui", zero.id.unwrap()), &[], slots);
    let add = method(&r, "mirui", "Fixed64", "add");
    let sum = call(
        &r,
        add,
        &[from_fixed.clone(), from_int.clone()].concat(),
        slots,
    );
    let sum = call(&r, add, &[sum, zero].concat(), slots);
    let diff = call(
        &r,
        method(&r, "mirui", "Fixed64", "sub"),
        &[sum.clone(), from_fixed.clone()].concat(),
        slots,
    );
    let diff_fixed = call(&r, method(&r, "mirui", "Fixed64", "to_fixed"), &diff, 1);
    assert_eq!(diff_fixed[0].as_fixed().unwrap().to_int(), 3);
    let fixed = call(&r, method(&r, "mirui", "Fixed64", "to_fixed"), &sum, 1);
    let native = Fixed64::from_fixed(Fixed::from_int(2)) + Fixed64::from_int(3) + Fixed64::ZERO;
    assert_eq!(fixed[0].as_fixed().unwrap(), native.to_fixed());
    assert_eq!(fixed[0].as_fixed().unwrap().to_int(), 5);

    // `a += b; a -= c`: the receiver comes back first.
    let add_assign = method(&r, "mirui", "Fixed64", "add_assign");
    let sub_assign = method(&r, "mirui", "Fixed64", "sub_assign");
    let a = call(
        &r,
        add_assign,
        &[sum.clone(), from_int.clone()].concat(),
        slots,
    );
    let a = call(&r, sub_assign, &[a, from_fixed.clone()].concat(), slots);
    let mut native_a = native;
    native_a += Fixed64::from_int(3);
    native_a -= Fixed64::from_fixed(Fixed::from_int(2));
    let a = call(&r, method(&r, "mirui", "Fixed64", "to_fixed"), &a, 1);
    assert_eq!(a[0].as_fixed().unwrap(), native_a.to_fixed());
    let mut f = Fixed::from_int(1);
    f += Fixed::HALF;
    let fa = call(
        &r,
        method(&r, "mirui", "Fixed", "add_assign"),
        &[Val::fixed(Fixed::ONE), Val::fixed(Fixed::HALF)],
        1,
    );
    assert_eq!(fa[0].as_fixed().unwrap(), f);

    let max = call(
        &r,
        method(&r, "mirui", "Fixed64", "max"),
        &[sum.clone(), from_fixed.clone()].concat(),
        slots,
    );
    assert_eq!(max, sum);
    let mut out = vec![Val::UNIT; slots];
    let zero64 = call(&r, method(&r, "mirui", "Fixed64", "default"), &[], slots);
    assert_eq!(
        r.call(
            method(&r, "mirui", "Fixed64", "div"),
            &mut NativeCx::pure(),
            &[sum, zero64].concat(),
            &mut out,
        )
        .unwrap_err(),
        Trap::DivideByZero
    );
}

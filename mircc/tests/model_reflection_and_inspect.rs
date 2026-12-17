use mircc::Compiler;
use mirui::prelude::*;
use mirvm::format::{CapabilityMask, SectionKind, VerifyLimits, verify_module};
use mirvm::inspect::{
    DimensionKind, FieldPathSeg, FloatWidth, InspectedChild, InspectedValue, IntWidth, ModelEditOp,
    ModelEditTarget, ScalarInput,
};
use mirvm::{MirvmAppExt, Module, inspect_mrvm};

fn all_caps_limits() -> VerifyLimits {
    VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    }
}

fn load_compiled(
    source: &str,
    strip_reflection: bool,
) -> (impl MirvmAppExt, mirvm::ModuleId, Vec<u8>) {
    let out = Compiler::new()
        .with_strip_reflection(strip_reflection)
        .compile_str(source)
        .expect("module should compile and pass self-verification");
    let mut app = App::headless(240, 160);
    let rt = mirvm::VmRuntime::new().with_verify_limits(all_caps_limits());
    app.world.insert_resource(rt);
    let module = Module::from_mrvm_with(out.mrvm_bytes.clone(), &all_caps_limits())
        .expect("valid MRVM module");
    let handle = app.load_module(&module).expect("module should load");
    (app, handle.id(), out.mrvm_bytes)
}

#[test]
fn multi_slot_option_enum_result_dimension_and_colortoken_roundtrip_without_slot_corruption() {
    let src = r#"
        use mirui::prelude::*;

        #[derive(Clone, Copy)]
        pub struct Point {
            pub x: i32,
            pub y: i64,
        }

        #[derive(Clone)]
        pub enum RichMode {
            Idle,
            Float(f32),
            Pair(i32, i32),
            Named { label: String, count: u64 },
        }

        #[mirui::model(export)]
        pub struct Dashboard {
            #[observe]
            pub opt_wide: Option<i64>,
            #[observe]
            pub opt_point: Option<Point>,
            #[observe]
            pub mode: RichMode,
            #[observe]
            pub outcome: Result<u32, String>,
            #[observe]
            pub width: Dimension,
            #[observe]
            pub accent: ColorToken,
            #[observe]
            pub tint: Color,
            #[observe]
            pub sentinel_after: i32,
        }

        #[mirui::model]
        impl Dashboard {
            pub fn new() -> Self {
                Self {
                    opt_wide: Some(-9_000_000_000),
                    opt_point: Some(Point { x: 12, y: 5_000_000_000 }),
                    mode: RichMode::Named {
                        label: String::from("turbo"),
                        count: 42,
                    },
                    outcome: Err(String::from("offline")),
                    width: Dimension::px(120),
                    accent: ColorToken::Primary,
                    tint: Color::rgba(0x12, 0x34, 0x56, 0xEE),
                    sentinel_after: 777,
                }
            }

            pub fn sentinel(&self) -> i32 {
                self.sentinel_after
            }

            pub fn mode_score(&self) -> i32 {
                match &self.mode {
                    RichMode::Idle => 0,
                    RichMode::Float(v) => *v as i32,
                    RichMode::Pair(a, b) => *a + *b,
                    RichMode::Named { label, count } => (label.len() as i32) + (*count as i32),
                }
            }
        }
    "#;

    let (mut app, mod_id, bytes) = load_compiled(src, false);
    let report = inspect_mrvm(&bytes).expect("inspect_mrvm");
    assert!(
        report
            .section_bytes
            .iter()
            .any(|(k, len)| *k == SectionKind::ModelTypes && *len > 0),
        "ModelTypes section should be emitted by default"
    );
    assert!(report.reflection_type_count > 0);

    let roots = app.inspect_models(mod_id);
    assert_eq!(roots.len(), 1);
    let root = &roots[0];
    assert_eq!(root.name, "Dashboard");
    assert_eq!(root.fields.len(), 8);

    // Verify sentinel after multi-slot Option/Enum/Result/Dimension/ColorToken was not clobbered!
    assert_eq!(
        root.fields[7].value,
        InspectedValue::Signed {
            width: IntWidth::I32,
            value: 777,
        }
    );
    let sentinel_vm = app
        .call_model_method(mod_id, root.slot, "sentinel", &[])
        .unwrap()
        .as_i32()
        .unwrap();
    assert_eq!(sentinel_vm, 777);
    assert_eq!(
        app.call_model_method(mod_id, root.slot, "mode_score", &[])
            .unwrap()
            .as_i32()
            .unwrap(),
        47
    );

    // Verify LE RGBA byte order (not reversed BE ABGR!).
    assert_eq!(
        root.fields[6].value,
        InspectedValue::Color {
            r: 0x12,
            g: 0x34,
            b: 0x56,
            a: 0xEE,
        }
    );

    // Toggle `opt_wide: Option<i64>` Some -> None -> Some, then write i64::MIN + 99 into payload.
    let opt_wide_idx = root.fields[0].index;
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(root.slot, None, opt_wide_idx),
        ModelEditOp::SetOptionSome(false),
    )
    .unwrap();
    assert!(matches!(
        app.inspect_models(mod_id)[0].fields[0].value,
        InspectedValue::Option { is_some: false, .. }
    ));
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(root.slot, None, opt_wide_idx),
        ModelEditOp::SetOptionSome(true),
    )
    .unwrap();
    app.edit_model(
        mod_id,
        &ModelEditTarget {
            slot: root.slot,
            generation: None,
            path: vec![
                FieldPathSeg::Field(opt_wide_idx),
                FieldPathSeg::OptionPayload,
            ],
        },
        ModelEditOp::SetScalar(ScalarInput::Signed(-12_345_678_901)),
    )
    .unwrap();

    // Switch `mode: RichMode` to `Pair(i32, i32)` (disc 2), edit tuple fields, verify VM method sees it!
    let mode_idx = root.fields[2].index;
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(root.slot, None, mode_idx),
        ModelEditOp::SetEnumVariant { disc: 2 },
    )
    .unwrap();
    for (vi, val) in [(0u16, 19i64), (1u16, 23i64)] {
        app.edit_model(
            mod_id,
            &ModelEditTarget {
                slot: root.slot,
                generation: None,
                path: vec![
                    FieldPathSeg::Field(mode_idx),
                    FieldPathSeg::VariantField(vi),
                ],
            },
            ModelEditOp::SetScalar(ScalarInput::Signed(val)),
        )
        .unwrap();
    }
    assert_eq!(
        app.call_model_method(mod_id, root.slot, "mode_score", &[])
            .unwrap()
            .as_i32()
            .unwrap(),
        42
    );

    // Switch `outcome: Result<u32, String>` from Err to Ok and set payload to 9001.
    let outcome_idx = root.fields[3].index;
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(root.slot, None, outcome_idx),
        ModelEditOp::SetResultOk(true),
    )
    .unwrap();
    app.edit_model(
        mod_id,
        &ModelEditTarget {
            slot: root.slot,
            generation: None,
            path: vec![
                FieldPathSeg::Field(outcome_idx),
                FieldPathSeg::ResultPayload,
            ],
        },
        ModelEditOp::SetScalar(ScalarInput::Unsigned(9001)),
    )
    .unwrap();

    // Edit `width: Dimension` and `accent: ColorToken`.
    let width_idx = root.fields[4].index;
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(root.slot, None, width_idx),
        ModelEditOp::SetScalar(ScalarInput::Dimension {
            kind: DimensionKind::Percent,
            raw_bits: Fixed::from_int(75).to_bits(),
        }),
    )
    .unwrap();
    let accent_idx = root.fields[5].index;
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(root.slot, None, accent_idx),
        ModelEditOp::SetScalar(ScalarInput::ColorToken(2)), // Secondary
    )
    .unwrap();

    let updated = &app.inspect_models(mod_id)[0];
    assert_eq!(
        updated.fields[7].value,
        InspectedValue::Signed {
            width: IntWidth::I32,
            value: 777,
        },
        "adjacent sentinel field must remain untouched after multi-slot mutations"
    );
    assert!(matches!(
        &updated.fields[4].value,
        InspectedValue::Dimension {
            kind: DimensionKind::Percent,
            formatted,
            ..
        } if formatted == "75%"
    ));
    assert!(matches!(
        &updated.fields[5].value,
        InspectedValue::ColorToken { disc: 2, name, .. } if name == "Secondary"
    ));
}

#[test]
fn scalars_strings_text_document_arrays_structs_and_vec_mutations_work_end_to_end() {
    let src = r#"
        use mirui::prelude::*;
        use mirui::ui::widgets::TextDocument;

        #[derive(Clone, Copy)]
        pub struct Metric {
            pub tag: char,
            pub weight: f32,
        }

        #[mirui::model(export)]
        pub struct EditorState {
            #[observe]
            pub small_i8: i8,
            #[observe]
            pub small_u8: u8,
            #[observe]
            pub ratio: f64,
            #[observe]
            pub title: String,
            pub fixed_label: &'static str,
            pub notes: model!(owned TextDocument),
            #[observe]
            pub pair: (i32, bool),
            #[observe]
            pub samples: [i16; 3],
            #[observe]
            pub tags: Vec<String>,
            #[observe]
            pub metrics: Vec<Metric>,
        }

        #[mirui::model]
        impl EditorState {
            pub fn new() -> Self {
                let mut doc = TextDocument::new();
                let _ = doc.set_capacity(64);
                let _ = doc.set_text("hello doc");
                let mut tags = Vec::new();
                tags.push(String::from("alpha"));
                Self {
                    small_i8: -12,
                    small_u8: 200,
                    ratio: 3.25,
                    title: String::from("Ada"),
                    fixed_label: "immutable",
                    notes: doc.into(),
                    pair: (10, false),
                    samples: [1, 2, 3],
                    tags,
                    metrics: Vec::new(),
                }
            }

            pub fn notes_len(&self) -> u32 {
                self.notes.len() as u32
            }

            pub fn tags_len(&self) -> u32 {
                self.tags.len() as u32
            }
        }
    "#;

    let (mut app, mod_id, _) = load_compiled(src, false);
    let snap = &app.inspect_models(mod_id)[0];
    let slot = snap.slot;

    // Width range enforcement: i8 rejects 200, u8 rejects 300.
    assert!(
        app.edit_model(
            mod_id,
            &ModelEditTarget::field(slot, None, 0),
            ModelEditOp::SetScalar(ScalarInput::Signed(200)),
        )
        .is_err()
    );
    assert!(
        app.edit_model(
            mod_id,
            &ModelEditTarget::field(slot, None, 1),
            ModelEditOp::SetScalar(ScalarInput::Unsigned(300)),
        )
        .is_err()
    );
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(slot, None, 0),
        ModelEditOp::SetScalar(ScalarInput::Signed(-120)),
    )
    .unwrap();

    // Mutable String vs immutable &'static str.
    assert_eq!(snap.fields[3].value, InspectedValue::String("Ada".into()));
    assert!(snap.fields[3].editable);
    assert_eq!(
        snap.fields[4].value,
        InspectedValue::StaticStr("immutable".into())
    );
    assert!(!snap.fields[4].editable);
    assert!(
        app.edit_model(
            mod_id,
            &ModelEditTarget::field(slot, None, 4),
            ModelEditOp::SetString("nope".into()),
        )
        .is_err()
    );
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(slot, None, 3),
        ModelEditOp::SetString("Grace Hopper".into()),
    )
    .unwrap();

    // Live TextDocument read & SetString (including auto capacity expansion > 64 bytes!).
    assert!(matches!(
        &snap.fields[5].value,
        InspectedValue::TextDocument { text, .. } if text == "hello doc"
    ));
    let long_doc =
        "Updated live document content through mirvm::inspect SetString exceeding 64 bytes!";
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(slot, None, 5),
        ModelEditOp::SetString(long_doc.into()),
    )
    .unwrap();
    assert_eq!(
        app.call_model_method(mod_id, slot, "notes_len", &[])
            .unwrap()
            .as_u32()
            .unwrap() as usize,
        long_doc.len()
    );

    // Tuple & Array deep path edits.
    app.edit_model(
        mod_id,
        &ModelEditTarget {
            slot,
            generation: None,
            path: vec![FieldPathSeg::Field(6), FieldPathSeg::TupleIndex(1)],
        },
        ModelEditOp::SetScalar(ScalarInput::Bool(true)),
    )
    .unwrap();
    app.edit_model(
        mod_id,
        &ModelEditTarget {
            slot,
            generation: None,
            path: vec![FieldPathSeg::Field(7), FieldPathSeg::ArrayIndex(2)],
        },
        ModelEditOp::SetScalar(ScalarInput::Signed(-32000)),
    )
    .unwrap();

    // Vec<String> & Vec<Metric>: push default, edit deep element fields, remove, clear.
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(slot, None, 8),
        ModelEditOp::VecPushDefault,
    )
    .unwrap();
    app.edit_model(
        mod_id,
        &ModelEditTarget {
            slot,
            generation: None,
            path: vec![FieldPathSeg::Field(8), FieldPathSeg::VecIndex(1)],
        },
        ModelEditOp::SetString("beta".into()),
    )
    .unwrap();
    assert_eq!(
        app.call_model_method(mod_id, slot, "tags_len", &[])
            .unwrap()
            .as_u32()
            .unwrap(),
        2
    );
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(slot, None, 8),
        ModelEditOp::VecRemove { index: 0 },
    )
    .unwrap();

    app.edit_model(
        mod_id,
        &ModelEditTarget::field(slot, None, 9),
        ModelEditOp::VecPushDefault,
    )
    .unwrap();
    app.edit_model(
        mod_id,
        &ModelEditTarget {
            slot,
            generation: None,
            path: vec![
                FieldPathSeg::Field(9),
                FieldPathSeg::VecIndex(0),
                FieldPathSeg::StructField(0),
            ],
        },
        ModelEditOp::SetScalar(ScalarInput::Char('Z')),
    )
    .unwrap();
    app.edit_model(
        mod_id,
        &ModelEditTarget {
            slot,
            generation: None,
            path: vec![
                FieldPathSeg::Field(9),
                FieldPathSeg::VecIndex(0),
                FieldPathSeg::StructField(1),
            ],
        },
        ModelEditOp::SetScalar(ScalarInput::Float(9.5)),
    )
    .unwrap();

    let after = &app.inspect_models(mod_id)[0];
    assert_eq!(
        after.fields[3].value,
        InspectedValue::String("Grace Hopper".into())
    );
    assert!(matches!(
        &after.fields[8].value,
        InspectedValue::Vec { elements, .. }
            if elements == &[InspectedValue::String("beta".into())]
    ));
    if let InspectedValue::Vec { elements, .. } = &after.fields[9].value
        && let [InspectedValue::Struct { fields, .. }] = elements.as_slice()
    {
        assert_eq!(fields[0].value, InspectedValue::Char('Z'));
        assert!(matches!(
            fields[1].value,
            InspectedValue::Float {
                width: FloatWidth::F32,
                ..
            }
        ));
    } else {
        panic!("expected 1 Metric struct in Vec");
    }
}

#[test]
fn nested_models_reactive_collections_hot_reload_and_strip_reflection_work_cleanly() {
    let src_v1 = r#"
        use mirui::prelude::*;

        #[mirui::model]
        pub struct SubConfig {
            #[observe]
            pub gain: i32,
        }

        #[mirui::model]
        impl SubConfig {
            pub fn new() -> Self {
                Self { gain: 5 }
            }
        }

        #[mirui::model]
        pub struct TodoItem {
            #[observe]
            pub title: String,
            #[observe]
            pub done: bool,
        }

        #[mirui::model]
        impl TodoItem {
            pub fn new(title: String) -> Self {
                Self { title, done: false }
            }
        }

        #[mirui::model]
        pub struct PeerNode {
            #[observe]
            pub rssi: i32,
        }

        #[mirui::model]
        impl PeerNode {
            pub fn new(rssi: i32) -> Self {
                Self { rssi }
            }
        }

        #[mirui::model(export)]
        pub struct Workspace {
            #[observe]
            pub name: String,
            pub sub: model!(owned SubConfig),
            pub todos: model!(owned ModelList<TodoItem>),
            pub peers: model!(owned ModelMap<String, PeerNode>),
            pub channels: model!(owned ModelSet<u32>),
        }

        #[mirui::model]
        impl Workspace {
            pub fn new() -> Self {
                let mut todos = ModelList::new();
                let _ = todos.reserve(4);
                let _ = todos.try_push(TodoItem::new(String::from("ship phase 1")));
                let mut peers = ModelMap::new();
                let _ = peers.reserve(4);
                let _ = peers.try_insert(String::from("esp-alpha"), PeerNode::new(-48));
                let mut channels = ModelSet::new();
                let _ = channels.reserve(4);
                let _ = channels.try_insert(6);
                Self {
                    name: String::from("Lab"),
                    sub: SubConfig::new().into(),
                    todos: todos.into(),
                    peers: peers.into(),
                    channels: channels.into(),
                }
            }
        }
    "#;

    let (mut app, mod_id, _) = load_compiled(src_v1, false);
    let roots = app.inspect_models(mod_id);
    // CRITICAL: Only `Workspace` is a root! `SubConfig`, `TodoItem`, and `PeerNode`
    // must NOT leak as top-level phantom cards!
    assert_eq!(
        roots.len(),
        1,
        "only true root singleton must appear at top level"
    );
    let ws = &roots[0];
    assert_eq!(ws.name, "Workspace");
    assert_eq!(ws.children.len(), 4);

    // 1. Mutate owned child `sub.gain`.
    let InspectedChild::Model {
        field_name: sub_name,
        node: sub_node,
        ..
    } = &ws.children[0]
    else {
        panic!("expected owned Model child");
    };
    assert_eq!(sub_name, "sub");
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(sub_node.slot, Some(sub_node.generation), 0),
        ModelEditOp::SetScalar(ScalarInput::Signed(18)),
    )
    .unwrap();

    // 2. Push a new default `TodoItem` to `todos` (`child_idx = 1`), then edit its `title` and `done`.
    app.edit_model(
        mod_id,
        &ModelEditTarget::slot_only(ws.slot, None),
        ModelEditOp::CollectionPushDefault {
            child_idx: 1,
            key: None,
        },
    )
    .unwrap();
    let ws_after_push = &app.inspect_models(mod_id)[0];
    let InspectedChild::List { items, .. } = &ws_after_push.children[1] else {
        panic!("expected ModelList");
    };
    assert_eq!(items.len(), 2);
    let added_todo = &items[1];
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(added_todo.slot, Some(added_todo.generation), 0),
        ModelEditOp::SetString("write walkthrough".into()),
    )
    .unwrap();
    app.edit_model(
        mod_id,
        &ModelEditTarget::field(added_todo.slot, Some(added_todo.generation), 1),
        ModelEditOp::SetScalar(ScalarInput::Bool(true)),
    )
    .unwrap();

    // 3. Insert a new `PeerNode` into `peers` (`child_idx = 2`) and key into `channels` (`child_idx = 3`).
    app.edit_model(
        mod_id,
        &ModelEditTarget::slot_only(ws.slot, None),
        ModelEditOp::CollectionPushDefault {
            child_idx: 2,
            key: Some("esp-beta".into()),
        },
    )
    .unwrap();
    app.edit_model(
        mod_id,
        &ModelEditTarget::slot_only(ws.slot, None),
        ModelEditOp::CollectionPushDefault {
            child_idx: 3,
            key: Some("11".into()),
        },
    )
    .unwrap();

    // 4. Hot-reload `Workspace` with a new version of code and verify ALL mutated state survives!
    let src_v2 = src_v1.replace("\"Lab\"", "\"Lab v2\"");
    let v2_out = Compiler::new().compile_str(&src_v2).unwrap();
    let v2_mod = Module::from_mrvm_with(v2_out.mrvm_bytes, &all_caps_limits()).unwrap();
    app.reload_module(mod_id, &v2_mod)
        .expect("hot-reload should succeed");

    let reloaded = &app.inspect_models(mod_id)[0];
    if let InspectedChild::Model { node, .. } = &reloaded.children[0] {
        assert_eq!(
            node.fields[0].value,
            InspectedValue::Signed {
                width: IntWidth::I32,
                value: 18,
            },
            "owned child mutation must survive hot-reload"
        );
    } else {
        panic!("expected owned child");
    }
    if let InspectedChild::List { items, .. } = &reloaded.children[1] {
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[1].fields[0].value,
            InspectedValue::String("write walkthrough".into())
        );
        assert_eq!(items[1].fields[1].value, InspectedValue::Bool(true));
        // Remove item 0 and verify stale generation protection if someone edits a removed slot!
        let removed_slot = items[0].slot;
        let removed_gen = items[0].generation;
        app.edit_model(
            mod_id,
            &ModelEditTarget::slot_only(reloaded.slot, None),
            ModelEditOp::CollectionRemoveIndex {
                child_idx: 1,
                index: 0,
            },
        )
        .unwrap();
        assert!(
            app.edit_model(
                mod_id,
                &ModelEditTarget::field(removed_slot, Some(removed_gen), 0),
                ModelEditOp::SetString("stale".into()),
            )
            .is_err(),
            "editing a removed list item with stale generation must be rejected"
        );
    } else {
        panic!("expected ModelList");
    }
    if let InspectedChild::Map { entries, .. } = &reloaded.children[2] {
        assert_eq!(entries.len(), 2);
        let beta = entries
            .iter()
            .find(|e| e.key == InspectedValue::String("esp-beta".into()))
            .expect("esp-beta entry should survive hot-reload");
        let raw_key = beta.raw_key.clone();
        app.edit_model(
            mod_id,
            &ModelEditTarget::slot_only(reloaded.slot, None),
            ModelEditOp::CollectionRemoveKey {
                child_idx: 2,
                raw_key,
            },
        )
        .unwrap();
    } else {
        panic!("expected ModelMap");
    }

    // 5. Verify `--strip-reflection` omits `SectionKind::ModelTypes` completely and falls back cleanly.
    let (mut stripped_app, stripped_id, stripped_bytes) = load_compiled(src_v1, true);
    let view = verify_module(
        &stripped_bytes,
        &VerifyLimits {
            allowed_capabilities: CapabilityMask::ALL,
            ..VerifyLimits::default()
        },
    )
    .unwrap();
    assert!(!view.has_model_types());
    let stripped_report = inspect_mrvm(&stripped_bytes).unwrap();
    assert_eq!(stripped_report.reflection_type_count, 0);
    let stripped_roots = stripped_app.inspect_models(stripped_id);
    assert_eq!(stripped_roots.len(), 1);
    assert_eq!(
        stripped_roots[0].fields[0].value,
        InspectedValue::String("Lab".into())
    );
    stripped_app
        .edit_model(
            stripped_id,
            &ModelEditTarget::field(stripped_roots[0].slot, None, 0),
            ModelEditOp::SetString("Stripped OK".into()),
        )
        .unwrap();
    assert_eq!(
        stripped_app.inspect_models(stripped_id)[0].fields[0].value,
        InspectedValue::String("Stripped OK".into())
    );
}

use super::*;
#[test]
fn slot_projection_preserves_launch_facts_and_selection_across_editor_returns() {
    let mut view = fixture();
    let change = Change {
        id: Id::Slot,
        value: Some(Value::Number(5)),
    };
    let Load::Ready { document } = &mut view.load else {
        panic!()
    };
    document.saves = vec![
        Fact::new("配置槽位", "槽位 3"),
        Fact::new("显式载入槽位", "槽位 7"),
        Fact::new("启动后槽位", "槽位 7"),
    ];
    let mut facts = document.saves.clone();
    facts[0].value = "槽位 5".into();
    view.projection = Some(schema::Projection {
        scope: Scope::Game,
        changes: vec![change.clone()],
        facts,
    });
    let mut editor = Editor::default();
    editor.sync(Some(&view));
    editor.draft.insert(change.id, change.value);
    editor.section = Section::Saves;
    editor.selected = 2;
    let expected: Vec<_> = (0..editor.fact_count())
        .filter_map(|index| editor.fact(index))
        .collect();
    assert!(expected.contains(&Fact::new("保存后 配置槽位", "槽位 5")));
    assert!(
        !expected
            .iter()
            .any(|fact| fact.label == "保存后 启动后槽位" || fact.label == "保存后 显式载入槽位")
    );
    editor.scope = Scope::Core;
    assert_eq!(editor.extra_facts().count(), 0);
    editor.scope = Scope::Game;
    editor.sync(None);
    editor.sync(Some(&view));
    assert_eq!(
        (0..editor.fact_count())
            .filter_map(|index| editor.fact(index))
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(editor.section, Section::Saves);
    assert_eq!(editor.selected, 2);
}

#[test]
fn path_projection_requires_the_current_scope_and_complete_ordered_draft() {
    let mut view = fixture();
    let change = Change {
        id: Id::AutoLoad,
        value: Some(Value::Bool(true)),
    };
    view.projection = Some(schema::Projection {
        scope: Scope::Game,
        changes: vec![change.clone()],
        facts: vec![Fact::new("SRAM 文件", "/new.srm")],
    });
    let mut editor = Editor::default();
    editor.sync(Some(&view));
    editor.draft.insert(change.id, change.value);
    assert_eq!(editor.extra_facts().count(), 1);
    editor.scope = Scope::Core;
    assert_eq!(editor.extra_facts().count(), 0);
    editor.scope = Scope::Game;
    editor
        .draft
        .insert(Id::IntegerScale, Some(Value::Bool(true)));
    assert_eq!(editor.extra_facts().count(), 0);
    editor.draft.clear();
    assert_eq!(editor.extra_facts().count(), 0);
}

#[test]
fn an_unchanged_error_does_not_reopen_a_dismissed_conflict() {
    let mut view = fixture();
    let mut editor = Editor::default();
    editor.sync(Some(&view));
    editor.input(Action::Confirm);
    editor.input(Action::Right);
    view.error = "外部修改".into();
    editor.sync(Some(&view));
    assert_eq!(editor.section, Section::Conflict);
    editor.input(Action::Confirm);
    assert_eq!(editor.section, Section::Video);
    editor.sync(Some(&view));
    assert_eq!(editor.section, Section::Video);
}
#[test]
fn unopened_editor_has_no_prepared_rows_and_loaded_geometry_reuses_capacity() {
    let mut editor = Editor::default();
    assert_eq!(editor.heights.capacity(), 0);
    assert_eq!(editor.text_sizes.capacity(), 0);
    assert_eq!(editor.history.capacity(), 0);
    editor.sync(Some(&fixture()));
    let capacity = (editor.heights.capacity(), editor.text_sizes.capacity());
    assert!(capacity.0 >= 33 && capacity.1 >= 33);
    editor.input(Action::Down);
    editor.input(Action::Confirm);
    editor.viewport(180.into(), 4, 2);
    assert_eq!(editor.count(), 24);
    for _ in 0..24 {
        editor.input(Action::Down);
        let window = editor.snapshot_window();
        assert!(window.contains(&editor.selected));
        assert!(window.len() <= 8);
        editor.text_size(editor.selected, 0, 26.into());
    }
    editor.input(Action::Confirm);
    assert_eq!(editor.section, Section::Sources);
    for index in 0..editor.count() {
        editor.measure(index, 56.into());
        assert!(!editor.snapshot_row(index).label.is_empty());
    }
    assert_eq!(
        (editor.heights.capacity(), editor.text_sizes.capacity()),
        capacity
    );
    editor.input(Action::Back);
    assert_eq!(editor.selected, 23);
}

#[test]
fn game_option_inheritance_resets_a_group_then_resumes_from_inherited_values() {
    let mut editor = Editor::default();
    editor.sync(Some(&fixture()));
    editor.input(Action::Down);
    editor.input(Action::Confirm);
    editor.input(Action::Confirm);
    editor.input(Action::Confirm);
    assert_eq!(editor.section, Section::Core);
    assert_eq!(editor.draft.len(), 24);
    assert!(editor.draft.values().all(Option::is_none));
    editor.input(Action::Right);
    assert_eq!(
        editor.draft.get(&Id::Option("core_option_0".into())),
        Some(&Some(Value::Bool(true)))
    );
    assert!(editor.draft.values().all(Option::is_some));
}

#[test]
fn unavailable_scopes_and_pending_documents_do_not_create_edits() {
    let mut editor = Editor::default();
    let mut view = fixture();
    if let Load::Ready { document } = &mut view.load {
        document.fields[0].targets[0].clear();
    }
    editor.sync(Some(&view));
    editor.input(Action::Confirm);
    editor.input(Action::Right);
    assert!(!editor.dirty());
    assert!(editor.take_request().is_none());
    view.epoch += 1;
    view.load = Load::Loading;
    editor.sync(Some(&view));
    assert_eq!(editor.count(), 0);
    editor.input(Action::Right);
    assert!(editor.take_request().is_none());
    editor.input(Action::Back);
    assert!(matches!(
        editor.take_request(),
        Some(Request::Close { epoch: 8 })
    ));
}
#[test]
fn draft_scope_return_and_save_acknowledgement_share_the_document_identity() {
    let mut model = Editor::default();
    let mut view = fixture();
    model.sync(Some(&view));
    model.input(Action::Confirm);
    assert_eq!(model.section, Section::Video);
    model.input(Action::Right);
    assert!(model.dirty());
    assert!(matches!(
        model.take_request(),
        Some(Request::Preview { epoch: 7, .. })
    ));
    model.input(Action::Auxiliary);
    assert_eq!(model.section, Section::Confirm);
    model.input(Action::Confirm);
    assert!(model.saving());
    assert!(matches!(
        model.take_request(),
        Some(Request::Save {
            scope: Scope::Game,
            ..
        })
    ));
    model.input(Action::Back);
    assert_eq!(model.section, Section::Confirm);
    view.saved = 1;
    model.sync(Some(&view));
    assert!(!model.dirty());
    assert_eq!(model.scope, Scope::Core);
    assert_eq!(model.section, Section::Video);
    model.input(Action::Right);
    model.input(Action::Back);
    model.input(Action::Down);
    model.input(Action::Confirm);
    assert_eq!(model.section, Section::Home);
    assert!(!model.dirty());
    model.input(Action::Back);
    assert!(matches!(
        model.take_request(),
        Some(Request::Close { epoch: 7 })
    ));
}
#[test]
fn failed_save_keeps_the_draft_until_explicit_reload_and_epoch_retirement() {
    let mut model = Editor::default();
    let mut view = fixture();
    model.sync(Some(&view));
    model.input(Action::Confirm);
    model.input(Action::Right);
    model.input(Action::Refresh);
    view.error = "配置文件已变更，请重新读取".into();
    model.sync(Some(&view));
    assert_eq!(model.section, Section::Conflict);
    assert!(model.dirty());
    model.input(Action::Up);
    model.input(Action::Confirm);
    assert!(!model.dirty());
    assert!(matches!(
        model.take_request(),
        Some(Request::Reload { epoch: 7 })
    ));
    view.epoch = 8;
    view.error.clear();
    model.sync(Some(&view));
    assert_eq!(model.section, Section::Home);
    assert_eq!(model.scope, Scope::Game);
}
#[test]
fn failed_confirmation_retains_its_scope_intent_and_nested_return_route() {
    let mut model = Editor::default();
    let mut view = fixture();
    model.sync(Some(&view));
    model.input(Action::Confirm);
    model.input(Action::Right);
    model.input(Action::Auxiliary);
    model.input(Action::Confirm);
    view.error = "外部修改".into();
    model.sync(Some(&view));
    assert_eq!(model.section, Section::Conflict);
    model.input(Action::Confirm);
    assert_eq!(model.section, Section::Confirm);
    model.input(Action::Down);
    model.input(Action::Confirm);
    assert_eq!(model.scope, Scope::Core);
    assert_eq!(model.section, Section::Video);
    assert!(!model.dirty());
    model.input(Action::Confirm);
    assert_eq!(model.section, Section::Sources);
    model.input(Action::Back);
    assert_eq!(model.section, Section::Video);
    assert_eq!(model.selected, 0);
}

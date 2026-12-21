use super::*;
fn service() -> Service {
    let mut service = Service::default();
    service.open(1, "Demo".into(), false);
    service.tick(180);
    service
}
fn request(service: &Service, operation: Operation) -> Request {
    let view = service.view().unwrap();
    let record = &view.document.as_ref().unwrap().records[0];
    Request::Manage {
        epoch: view.epoch,
        key: record.key.clone(),
        revision: record.revision.clone(),
        operation,
        tab: Tab::States,
    }
}
#[test]
fn busy_close_finishes_the_operation_before_retiring_its_session() {
    let mut s = service();
    assert!(s.submit(&request(&s, Operation::Backup)));
    let epoch = s.view().unwrap().epoch;
    assert!(s.submit(&Request::Close { epoch }));
    assert!(s.view().unwrap().busy);
    assert!(!s.tick(100));
    assert!(s.tick(120));
    assert!(s.view().is_none());
    assert_eq!(s.documents[0].document.records.len(), 14);
    s.open(1, "Demo".into(), false);
    assert!(!s.submit(&Request::Reload { epoch }));
}
#[test]
fn failed_operations_leave_inventory_unchanged_and_reload_recovers() {
    let mut s = service();
    for scenario in [Scenario::WriteFailure, Scenario::Conflict] {
        s.set_scenario(scenario);
        let before = s.documents[0].document.clone();
        s.submit(&request(&s, Operation::Delete));
        s.tick(220);
        assert!(!s.view().unwrap().error.is_empty());
        assert_eq!(before, s.documents[0].document);
    }
    s.set_scenario(Scenario::Success);
    let epoch = s.view().unwrap().epoch;
    s.submit(&Request::Reload { epoch });
    s.tick(220);
    assert!(s.view().unwrap().error.is_empty());
}
#[test]
fn restore_preserves_destination_identity_and_prepares_a_backup() {
    let mut s = service();
    let inventory = &mut s.documents[0];
    backup(inventory, 0, &mut s.revision).unwrap();
    let key = inventory.document.records[0].key.clone();
    let backup_index = inventory.document.records.len() - 1;
    operate(inventory, backup_index, Operation::Restore, &mut s.revision).unwrap();
    assert_eq!(inventory.document.records[0].key, key);
    assert_eq!(inventory.document.records.len(), 15);
}

#[test]
fn backup_delete_restore_and_repeated_restore_keep_one_original_target() {
    let mut s = service();
    let original = s.view().unwrap().document.as_ref().unwrap().records[0].clone();
    s.submit(&request(&s, Operation::Backup));
    s.tick(220);
    let backup = s
        .view()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .records
        .last()
        .unwrap()
        .clone();
    assert_ne!(backup.path, original.path);
    s.submit(&request(&s, Operation::Delete));
    s.tick(220);
    assert!(
        !s.view()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .records
            .iter()
            .any(|r| r.key == original.key)
    );
    for _ in 0..2 {
        s.submit(&Request::Manage {
            epoch: s.view().unwrap().epoch,
            key: backup.key.clone(),
            revision: backup.revision.clone(),
            operation: Operation::Restore,
            tab: Tab::Backups,
        });
        s.tick(220);
        let view = s.view().unwrap();
        assert!(view.error.is_empty());
        let document = view.document.as_ref().unwrap();
        let restored = document
            .records
            .iter()
            .find(|r| r.key == original.key)
            .unwrap();
        assert_eq!(
            (restored.kind, restored.slot),
            (original.kind, original.slot)
        );
        assert_eq!(
            (&restored.path, &restored.title),
            (&original.path, &original.title)
        );
        assert_eq!(
            document
                .records
                .iter()
                .filter(|r| r.kind == Kind::State && r.slot == original.slot)
                .count(),
            1
        );
    }
}

#[test]
fn absent_sram_uses_its_original_path_and_deleting_a_backup_releases_its_manifest() {
    let mut s = service();
    let inventory = &mut s.documents[0];
    let index = inventory
        .document
        .records
        .iter()
        .position(|r| r.kind == Kind::Sram)
        .unwrap();
    let original = inventory.document.records[index].clone();
    backup(inventory, index, &mut s.revision).unwrap();
    inventory.document.records.remove(index);
    let backup_index = inventory.document.records.len() - 1;
    operate(inventory, backup_index, Operation::Restore, &mut s.revision).unwrap();
    let restored = inventory.document.records.last().unwrap();
    assert_eq!(
        (&restored.key, &restored.path, restored.kind),
        (&original.key, &original.path, Kind::Sram)
    );
    operate(inventory, backup_index, Operation::Delete, &mut s.revision).unwrap();
    assert!(inventory.backups.is_empty());
}

#[test]
fn actual_model_effects_preserve_hidden_settings_and_return_to_the_same_scope() {
    use crate::gallery::demos::nearby::{
        configuration,
        launcher::{Launcher, Overlay},
        wifi::Action,
    };
    use crate::prelude::*;
    let mut app = App::headless(8, 8);
    let launcher = app.add_model(Launcher::default()).finish();
    let output = launcher.configuration_control();
    launcher
        .configuration()
        .on_effect(move |request: &configuration::schema::Request| {
            output.borrow_mut().submit(request);
        })
        .unwrap();
    let output = launcher.saves_control();
    launcher
        .saves()
        .on_effect(move |request: &Request| {
            output.borrow_mut().submit(request);
        })
        .unwrap();
    launcher.choose_game(0, 0);
    launcher.open_configuration();
    launcher.animate(180);
    launcher.configuration_input(Action::Auxiliary);
    for _ in 0..3 {
        launcher.configuration_input(Action::Down);
    }
    launcher.configuration_input(Action::Confirm);
    let settings = launcher.configuration();
    let scope = settings.scope();
    settings.select(settings.count() - 2);
    let index = settings.selected();
    launcher.configuration_input(Action::Confirm);
    launcher.animate(0);
    assert_eq!(launcher.overlay(), Some(Overlay::Saves));
    assert!(!settings.active());
    launcher.animate(180);
    launcher.saves_input(Action::Back);
    launcher.animate(0);
    assert_eq!(launcher.overlay(), Some(Overlay::Configuration));
    assert!(settings.active());
    assert_eq!(settings.scope(), scope);
    assert_eq!(settings.section(), configuration::schema::Section::Saves);
    assert_eq!(settings.selected(), index);
    launcher.configuration_input(Action::Back);
    assert_eq!(settings.selected(), 3);
}

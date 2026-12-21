use super::*;
fn loaded() -> Service {
    let mut service = Service::default();
    service.open(0, "魂斗罗".into(), "nes");
    assert!(service.tick(180));
    service
}

fn facts(service: &Service) -> &[Fact] {
    let Load::Ready { document } = &service.view().unwrap().load else {
        panic!("Configuration fixture must be ready");
    };
    &document.saves
}

fn fact<'a>(facts: &'a [Fact], label: &str) -> &'a str {
    &facts.iter().find(|fact| fact.label == label).unwrap().value
}

#[test]
fn startup_slot_keeps_configured_explicit_and_auto_index_sources_distinct() {
    for (entry, auto_index, startup, suffix) in [
        (None, false, "槽位 0", Some(".state")),
        (Some(7), false, "槽位 7", Some(".state7")),
        (None, true, "前端自动编号", None),
        (Some(0), true, "槽位 0", Some(".state")),
        (Some(7), true, "槽位 7", Some(".state7")),
    ] {
        let mut service = Service::default();
        service.slot_reference(entry, auto_index);
        let facts = facts(&service);
        assert_eq!(fact(facts, "配置槽位"), "槽位 3");
        assert_eq!(
            fact(facts, "显式载入槽位"),
            entry.map_or_else(|| "—".into(), |slot| format!("槽位 {slot}"))
        );
        assert_eq!(fact(facts, "启动后槽位"), startup);
        if let Some(suffix) = suffix {
            assert_eq!(
                fact(facts, "即时存档"),
                format!("/saves/超级炸弹人5{suffix}")
            );
        } else {
            assert_eq!(fact(facts, "即时存档"), "前端自动编号");
        }
        assert_eq!(fact(facts, "即时存档目录"), "/saves");
        service.close();
        service.open(0, "超级炸弹人5".into(), "snes");
        service.tick(180);
        assert_eq!(fact(self::facts(&service), "配置槽位"), "槽位 3");
        assert_eq!(fact(self::facts(&service), "显式载入槽位"), "—");
        assert_eq!(fact(self::facts(&service), "启动后槽位"), "槽位 0");
        assert_eq!(
            fact(self::facts(&service), "即时存档"),
            "/saves/超级炸弹人5.state"
        );
        service.close();
        service.open(1, "魂斗罗".into(), "nes");
        service.tick(180);
        assert_eq!(fact(self::facts(&service), "显式载入槽位"), "—");
        assert_eq!(fact(self::facts(&service), "启动后槽位"), "槽位 0");
    }
}

#[test]
fn slot_projection_and_save_agree_without_reassigning_the_startup_slot() {
    for (entry, auto_index) in [(None, false), (Some(7), false), (None, true)] {
        let mut service = Service::default();
        service.slot_reference(entry, auto_index);
        let original = facts(&service).to_vec();
        let Load::Ready { document } = &service.view().unwrap().load else {
            panic!()
        };
        let revision = document.revision.clone();
        let changes = vec![Change {
            id: Id::Slot,
            value: Some(Value::Number(5)),
        }];
        let request = Request::Preview {
            epoch: service.epoch,
            revision: revision.clone(),
            scope: Scope::Game,
            changes: changes.clone(),
        };
        assert!(service.submit(&request));
        service.tick(180);
        assert_eq!(facts(&service), original);
        let projection = service
            .view()
            .unwrap()
            .projection
            .as_ref()
            .unwrap()
            .facts
            .clone();
        assert_eq!(fact(&projection, "配置槽位"), "槽位 5");
        for label in ["显式载入槽位", "启动后槽位", "即时存档", "即时存档目录"]
        {
            assert_eq!(fact(&projection, label), fact(&original, label));
        }
        assert!(service.submit(&Request::Save {
            epoch: service.epoch,
            revision,
            scope: Scope::Game,
            changes
        }));
        service.tick(180);
        assert_eq!(service.view().unwrap().saved, 1);
        assert_eq!(facts(&service), projection);
    }
}
fn save(service: &Service, scope: Scope) -> Request {
    let view = service.view().unwrap();
    let Load::Ready { document } = &view.load else {
        panic!()
    };
    Request::Save {
        epoch: view.epoch,
        revision: document.revision.clone(),
        scope,
        changes: vec![Change {
            id: Id::IntegerScale,
            value: Some(Value::Bool(true)),
        }],
    }
}
#[test]
fn simulated_saves_are_scoped_persistent_and_epoch_checked() {
    let mut service = loaded();
    let request = save(&service, Scope::Game);
    assert!(service.submit(&request));
    assert!(!service.submit(&request));
    assert!(!service.tick(179));
    assert!(service.tick(1));
    let Load::Ready { document } = &service.view().unwrap().load else {
        panic!()
    };
    assert_eq!(
        document.fields[0].values,
        [Value::Bool(true), Value::Bool(false), Value::Bool(false)]
    );
    service.close();
    service.open(0, "魂斗罗".into(), "nes");
    assert!(!service.submit(&request));
    service.tick(180);
    let Load::Ready { document } = &service.view().unwrap().load else {
        panic!()
    };
    assert_eq!(document.fields[0].values[0], Value::Bool(true));
    service.open(1, "other".into(), "gb");
    service.tick(180);
    let Load::Ready { document } = &service.view().unwrap().load else {
        panic!()
    };
    assert_eq!(document.fields[0].values[0], Value::Bool(false));
}
#[test]
fn errors_do_not_acknowledge_saves_and_reloading_uses_current_revision() {
    let mut service = loaded();
    for scenario in [Scenario::WriteFailure, Scenario::Conflict] {
        service.set_scenario(scenario);
        let request = save(&service, Scope::Core);
        service.submit(&request);
        service.tick(180);
        assert_eq!(service.view().unwrap().saved, 0);
        assert!(!service.view().unwrap().error.is_empty());
        assert!(!service.view().unwrap().saving);
        service.submit(&Request::Reload {
            epoch: service.epoch,
        });
        service.tick(180);
        assert!(service.view().unwrap().error.is_empty());
    }
    service.set_scenario(Scenario::Success);
    assert!(service.submit(&save(&service, Scope::Core)));
    service.tick(180);
    assert_eq!(service.view().unwrap().saved, 1);
}

#[test]
fn model_effects_complete_scoped_saves_and_retire_closed_requests() {
    use crate::gallery::demos::nearby::{launcher::Launcher, wifi::Action};
    use crate::prelude::*;
    let mut app = App::headless(8, 8);
    let launcher = app.add_model(Launcher::default()).finish();
    let output = launcher.configuration_control();
    launcher
        .configuration()
        .on_effect(move |request: &Request| {
            output.borrow_mut().submit(request);
        })
        .unwrap();
    launcher.choose_game(0, 0);
    launcher.open_configuration();
    assert!(launcher.configuration().loading());
    launcher.animate(180);
    assert!(!launcher.configuration().loading());
    launcher.configuration_input(Action::Confirm);
    launcher.configuration_input(Action::Right);
    assert!(launcher.configuration().dirty());
    launcher.configuration_input(Action::Auxiliary);
    assert_eq!(launcher.configuration().section(), Section::Confirm);
    launcher.configuration_input(Action::Confirm);
    assert!(launcher.configuration().saving());
    launcher.animate(180);
    assert_eq!(launcher.configuration().scope(), Scope::Core);
    assert_eq!(launcher.configuration().section(), Section::Video);
    assert!(!launcher.configuration().dirty());
    launcher.configuration_input(Action::Back);
    launcher.configuration_input(Action::Back);
    launcher.animate(0);
    assert!(!launcher.configuration().active());
    assert_eq!(launcher.menu_selection(), 4);
    launcher
        .configuration_control()
        .borrow_mut()
        .submit(&Request::Close { epoch: 1 });
    launcher.animate(0);
    assert_eq!(launcher.menu_selection(), 4);
}

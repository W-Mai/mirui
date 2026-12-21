use super::*;
use crate::core::reactive::with_world_scope;
use crate::ecs::World;

const TABLE: &[Translation] = &[
    (Locale::EnUs, "welcome", "Welcome"),
    (Locale::EnUs, "bye", "Goodbye"),
    (Locale::ZhCn, "welcome", "欢迎"),
];

#[test]
fn translate_returns_locale_match() {
    let i18n = I18n::new(Locale::EnUs).with_translations(TABLE);
    assert_eq!(i18n.translate("welcome"), Some("Welcome"));
}

#[test]
fn translate_falls_back_to_en_us() {
    let i18n = I18n::new(Locale::ZhCn).with_translations(TABLE);
    // bye missing in zh-CN — fallback to en-US
    assert_eq!(i18n.translate("bye"), Some("Goodbye"));
}

#[test]
fn translate_unknown_key_returns_none() {
    let i18n = I18n::new(Locale::EnUs).with_translations(TABLE);
    assert_eq!(i18n.translate("missing"), None);
}

#[test]
fn set_locale_changes_lookup() {
    let i18n = I18n::new(Locale::EnUs).with_translations(TABLE);
    assert_eq!(i18n.translate("welcome"), Some("Welcome"));
    i18n.set_locale(Locale::ZhCn);
    assert_eq!(i18n.translate("welcome"), Some("欢迎"));
}

#[test]
fn localized_resolve_uses_borrowed_i18n() {
    let i18n = I18n::new(Locale::ZhCn).with_translations(TABLE);
    let loc = Localized::new("welcome");
    assert_eq!(loc.resolve(Some(&i18n)), Some("欢迎"));
}

#[test]
fn localized_resolve_without_i18n_returns_none() {
    let loc = Localized::new("welcome");
    assert_eq!(loc.resolve(None), None);
}

#[test]
fn localized_resolve_or_key_falls_back() {
    let loc = Localized::new("greeting");
    assert_eq!(loc.resolve_or_key(None), "greeting");
}

#[test]
fn borrowed_resolution_keeps_locale_observation() {
    let mut world = World::new();
    let i18n = I18n::new(Locale::EnUs).with_translations(TABLE);
    let locale = i18n.locale_signal();
    let translated = with_world_scope(&mut world, || {
        crate::core::reactive::Computed::new(move || {
            Localized::new("welcome")
                .resolve(Some(&i18n))
                .map(alloc::string::ToString::to_string)
        })
    });
    assert_eq!(translated.get().as_deref(), Some("Welcome"));
    locale.set(Locale::ZhCn);
    assert_eq!(translated.get().as_deref(), Some("欢迎"));
}

#[test]
fn to_string_resolves_in_world_scope() {
    let mut world = World::new();
    world.insert_resource(I18n::new(Locale::ZhCn).with_translations(TABLE));
    let s = with_world_scope(&mut world, || {
        alloc::string::ToString::to_string(&Localized::new("welcome"))
    });
    assert_eq!(s, "欢迎");
}

#[test]
fn to_string_outside_world_scope_returns_key() {
    let s = alloc::string::ToString::to_string(&Localized::new("welcome"));
    assert_eq!(s, "welcome");
}

#[test]
fn phrase_follows_the_observed_locale() {
    let mut world = World::new();
    let i18n = I18n::new(Locale::EnUs);
    let locale = i18n.locale_signal();
    world.insert_resource(i18n);
    let phrase = crate::tr!(en: "Levels", zh: "选关");
    let shown = with_world_scope(&mut world, || {
        crate::core::reactive::Computed::new(move || phrase.get())
    });
    assert_eq!(with_world_scope(&mut world, || shown.get()), "Levels");
    locale.set(Locale::ZhCn);
    assert_eq!(with_world_scope(&mut world, || shown.get()), "选关");
    assert_eq!(phrase.pick(Locale::Custom("fr")), "Levels");
}

#[test]
fn phrase_outside_a_world_reads_english() {
    assert_eq!(crate::tr!(en: "Undo", zh: "撤销").get(), "Undo");
    assert_eq!(locale(), Locale::EnUs);
}

#[test]
fn phrase_text_resolves_and_refreshes_with_the_locale() {
    let mut world = World::new();
    world.insert_resource(I18n::new(Locale::EnUs));
    let e = world.spawn_empty();
    let text = crate::ui::widgets::text::Text::from(crate::tr!(en: "Hint", zh: "提示"));
    assert_eq!(text.resolve(world.resource()), "Hint");
    world.insert(e, text);
    let sys = i18n_dirty_system::system();
    sys.run_once(&mut world).unwrap();
    world.remove::<crate::ui::dirty::Dirty>(e);

    world.resource::<I18n>().unwrap().set_locale(Locale::ZhCn);
    sys.run_once(&mut world).unwrap();
    assert!(world.has::<crate::ui::dirty::Dirty>(e));
    let shown = world.get::<crate::ui::widgets::text::Text>(e).unwrap();
    assert_eq!(shown.resolve(world.resource()), "提示");
}

#[test]
fn locale_from_language_tags() {
    assert_eq!(Locale::from_tag("zh"), Some(Locale::ZhCn));
    assert_eq!(Locale::from_tag("zh-CN"), Some(Locale::ZhCn));
    assert_eq!(Locale::from_tag("EN_us"), Some(Locale::EnUs));
    assert_eq!(Locale::from_tag("fr"), None);
}

#[test]
fn t_macro_returns_localized() {
    let loc = crate::t!("welcome");
    assert_eq!(loc.key, "welcome");
}

#[test]
fn i18n_dirty_system_marks_localized_text_on_first_tick() {
    let mut world = World::new();
    world.insert_resource(I18n::new(Locale::EnUs).with_translations(TABLE));
    let e = world.spawn_empty();
    world.insert(e, crate::ui::widgets::text::Text::from(t!("welcome")));

    let sys = i18n_dirty_system::system();
    sys.run_once(&mut world).unwrap();

    assert!(world.has::<crate::ui::dirty::Dirty>(e));
}

#[test]
fn localized_text_resolves_to_active_locale() {
    let mut world = World::new();
    world.insert_resource(I18n::new(Locale::EnUs).with_translations(TABLE));
    let text = crate::ui::widgets::text::Text::from(t!("welcome"));
    assert_eq!(text.resolve(world.resource()), "Welcome");

    world.resource::<I18n>().unwrap().set_locale(Locale::ZhCn);
    assert_eq!(text.resolve(world.resource()), "欢迎");
}

#[test]
fn i18n_dirty_system_marks_on_locale_change() {
    let mut world = World::new();
    world.insert_resource(I18n::new(Locale::EnUs).with_translations(TABLE));
    let e = world.spawn_empty();
    world.insert(e, crate::ui::widgets::text::Text::from(t!("welcome")));

    let sys = i18n_dirty_system::system();
    sys.run_once(&mut world).unwrap();
    world.remove::<crate::ui::dirty::Dirty>(e);

    world.resource::<I18n>().unwrap().set_locale(Locale::ZhCn);
    sys.run_once(&mut world).unwrap();

    assert!(world.has::<crate::ui::dirty::Dirty>(e));
}

#[test]
fn i18n_dirty_system_idempotent_when_locale_unchanged() {
    let mut world = World::new();
    world.insert_resource(I18n::new(Locale::EnUs).with_translations(TABLE));
    let e = world.spawn_empty();
    world.insert(e, crate::ui::widgets::text::Text::from(t!("welcome")));

    let sys = i18n_dirty_system::system();
    sys.run_once(&mut world).unwrap();
    world.remove::<crate::ui::dirty::Dirty>(e);
    sys.run_once(&mut world).unwrap();

    assert!(
        !world.has::<crate::ui::dirty::Dirty>(e),
        "no locale change → no Dirty re-insert"
    );
}

#[test]
fn i18n_dirty_system_skips_owned_text() {
    let mut world = World::new();
    world.insert_resource(I18n::new(Locale::EnUs).with_translations(TABLE));
    let e = world.spawn_empty();
    world.insert(e, crate::ui::widgets::text::Text::from("static"));
    let sys = i18n_dirty_system::system();
    sys.run_once(&mut world).unwrap();
    assert!(
        !world.has::<crate::ui::dirty::Dirty>(e),
        "static Text shouldn't be touched"
    );
}

#[test]
fn i18n_dirty_system_no_i18n_no_op() {
    let mut world = World::new();
    let e = world.spawn_empty();
    world.insert(e, crate::ui::widgets::text::Text::from(t!("welcome")));
    let sys = i18n_dirty_system::system();
    sys.run_once(&mut world).unwrap();
    assert!(!world.has::<crate::ui::dirty::Dirty>(e));
}

#[test]
fn locale_observation_waits_for_text_and_resumes_after_an_empty_interval() {
    use crate::ui::dirty::Dirty;
    use crate::ui::widgets::text::Text;

    let mut world = World::new();
    world.insert_resource(I18n::new(Locale::EnUs).with_translations(TABLE));
    let system = i18n_dirty_system::system();
    system.run_once(&mut world).unwrap();
    assert!(world.resource::<LocaleWatch>().is_none());

    let first = world.spawn_empty();
    world.insert(first, Text::from(t!("welcome")));
    system.run_once(&mut world).unwrap();
    assert!(world.has::<Dirty>(first));
    assert_eq!(
        world.resource::<LocaleWatch>().unwrap().last_locale,
        Some(Locale::EnUs)
    );

    world.despawn(first);
    world.resource::<I18n>().unwrap().set_locale(Locale::ZhCn);
    let allocations = crate::test_support::tracked_allocations(|| {
        system.run_once(&mut world).unwrap();
    });
    assert_eq!(allocations, 0);
    assert_eq!(
        world.resource::<LocaleWatch>().unwrap().last_locale,
        Some(Locale::EnUs)
    );

    let next = world.spawn_empty();
    world.insert(next, Text::from(t!("welcome")));
    system.run_once(&mut world).unwrap();
    assert!(world.has::<Dirty>(next));
    assert_eq!(
        world.resource::<LocaleWatch>().unwrap().last_locale,
        Some(Locale::ZhCn)
    );
}

#[test]
fn dynamic_translation_layers_override_and_restore_base_table() {
    let mut i18n = I18n::new(Locale::EnUs).with_translations(TABLE);
    assert_eq!(i18n.translate("welcome"), Some("Welcome"));

    let first = i18n.register_layer([
        (Locale::EnUs, Cow::from("welcome"), Cow::from("Overlay 1")),
        (
            Locale::EnUs,
            Cow::from(alloc::string::String::from("module.title")),
            Cow::from(alloc::string::String::from("Watch Face")),
        ),
    ]);
    assert_eq!(i18n.translate("welcome"), Some("Overlay 1"));
    assert_eq!(
        Localized::dynamic(alloc::string::String::from("module.title")).resolve(Some(&i18n)),
        Some("Watch Face")
    );

    let second =
        i18n.register_layer([(Locale::EnUs, Cow::from("welcome"), Cow::from("Overlay 2"))]);
    assert_eq!(i18n.translate("welcome"), Some("Overlay 2"));

    assert!(i18n.unregister_layer(second));
    assert!(!i18n.unregister_layer(second));
    assert_eq!(i18n.translate("welcome"), Some("Overlay 1"));

    assert!(i18n.unregister_layer(first));
    assert_eq!(i18n.translate("welcome"), Some("Welcome"));
    assert_eq!(i18n.translate("module.title"), None);
}

#[test]
fn i18n_dirty_system_marks_localized_text_on_layer_registration_and_removal() {
    use crate::ui::dirty::Dirty;
    use crate::ui::widgets::text::Text;

    let mut world = World::new();
    world.insert_resource(I18n::new(Locale::EnUs).with_translations(TABLE));
    let entity = world.spawn_empty();
    world.insert(entity, Text::from(t!("welcome")));

    let sys = i18n_dirty_system::system();
    sys.run_once(&mut world).unwrap();
    assert!(world.has::<Dirty>(entity));
    world.remove::<Dirty>(entity);

    let layer = world.resource_mut::<I18n>().unwrap().register_layer([(
        Locale::EnUs,
        Cow::from("welcome"),
        Cow::from("Dynamic Hello"),
    )]);
    sys.run_once(&mut world).unwrap();
    assert!(world.has::<Dirty>(entity));
    assert_eq!(
        world.get::<Text>(entity).unwrap().resolve(world.resource()),
        "Dynamic Hello"
    );
    world.remove::<Dirty>(entity);

    assert!(
        world
            .resource_mut::<I18n>()
            .unwrap()
            .unregister_layer(layer)
    );
    sys.run_once(&mut world).unwrap();
    assert!(world.has::<Dirty>(entity));
    assert_eq!(
        world.get::<Text>(entity).unwrap().resolve(world.resource()),
        "Welcome"
    );
}

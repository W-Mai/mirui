//! i18n — locale + key-value translation table, addressable via `Localized` and `t!`.

extern crate alloc;

use alloc::borrow::Cow;
use alloc::vec::Vec;

use crate::core::reactive::Signal;

/// Opaque handle returned when registering a dynamic translation overlay layer.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TranslationLayerId(u64);

struct TranslationOverlay {
    id: TranslationLayerId,
    entries: Vec<(Locale, Cow<'static, str>, Cow<'static, str>)>,
}

#[mirui::native]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Locale {
    EnUs,
    ZhCn,
    Custom(&'static str),
}

#[mirui::native]
impl Locale {
    #[native(skip)]
    pub fn code(self) -> &'static str {
        match self {
            Locale::EnUs => "en-US",
            Locale::ZhCn => "zh-CN",
            Locale::Custom(s) => s,
        }
    }

    /// The built-in locale for a language tag such as `zh`, `zh-CN` or `en-US`.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let language = tag.split(['-', '_']).next().unwrap_or(tag);
        if language.eq_ignore_ascii_case("zh") {
            Some(Locale::ZhCn)
        } else if language.eq_ignore_ascii_case("en") {
            Some(Locale::EnUs)
        } else {
            None
        }
    }
}

#[mirui::native]
pub type Translation = (Locale, &'static str, &'static str);

pub struct I18n {
    locale: Signal<Locale>,
    table: &'static [Translation],
    overlays: Vec<TranslationOverlay>,
    next_layer_id: u64,
    revision: Signal<u64>,
}

impl I18n {
    pub fn new(locale: Locale) -> Self {
        Self {
            locale: Signal::new(locale),
            table: &[],
            overlays: Vec::new(),
            next_layer_id: 1,
            revision: Signal::new(0),
        }
    }

    pub fn with_translations(mut self, table: &'static [Translation]) -> Self {
        self.table = table;
        self
    }

    /// Register a dynamic translation overlay layer (newest layers take precedence over
    /// older overlays and the static base table). Notifies reactive readers.
    pub fn register_layer<K, V>(
        &mut self,
        entries: impl IntoIterator<Item = (Locale, K, V)>,
    ) -> TranslationLayerId
    where
        K: Into<Cow<'static, str>>,
        V: Into<Cow<'static, str>>,
    {
        let id = TranslationLayerId(self.next_layer_id);
        self.next_layer_id = self.next_layer_id.saturating_add(1);
        self.overlays.push(TranslationOverlay {
            id,
            entries: entries
                .into_iter()
                .map(|(loc, k, v)| (loc, k.into(), v.into()))
                .collect(),
        });
        self.revision.update(|rev| *rev = rev.wrapping_add(1));
        id
    }

    /// Remove a previously registered dynamic translation layer. Notifies reactive readers.
    pub fn unregister_layer(&mut self, id: TranslationLayerId) -> bool {
        let before = self.overlays.len();
        self.overlays.retain(|layer| layer.id != id);
        let removed = self.overlays.len() != before;
        if removed {
            self.revision.update(|rev| *rev = rev.wrapping_add(1));
        }
        removed
    }

    pub fn locale(&self) -> Locale {
        self.locale.get_untracked()
    }

    pub fn revision(&self) -> u64 {
        self.revision.get_untracked()
    }

    /// The current locale, observed: a reactive binding that reads it re-runs on `set_locale`.
    pub fn observe_locale(&self) -> Locale {
        self.locale.get()
    }

    pub fn locale_signal(&self) -> Signal<Locale> {
        self.locale.clone()
    }

    pub fn set_locale(&self, locale: Locale) {
        self.locale.set(locale);
    }

    pub fn translate(&self, key: &str) -> Option<&str> {
        // `get()` (tracked) so reactive bindings re-fire on `set_locale` or layer changes.
        let current = self.locale.get();
        let _ = self.revision.get();
        self.lookup(current, key)
            .or_else(|| self.lookup(Locale::EnUs, key))
    }

    fn lookup(&self, locale: Locale, key: &str) -> Option<&str> {
        for overlay in self.overlays.iter().rev() {
            for (loc, k, v) in &overlay.entries {
                if *loc == locale && k.as_ref() == key {
                    return Some(v.as_ref());
                }
            }
        }
        for (loc, k, v) in self.table {
            if *loc == locale && *k == key {
                return Some(v);
            }
        }
        None
    }
}

impl Default for I18n {
    fn default() -> Self {
        Self::new(Locale::EnUs)
    }
}

#[derive(Default)]
struct LocaleWatch {
    last_locale: Option<Locale>,
    last_revision: u64,
}

// First tick (`last_locale = None`) marks every Localized Text Dirty so
// the layout pass picks up the resolved string before the first render.
#[mirui_macros::system(expect = crate::ui::widgets::text::Text)]
pub fn i18n_dirty_system(
    i18n: res!(optional I18n),
    watch: res!(optional LocaleWatch),
    texts: query!(Entity, crate::ui::widgets::text::Text),
    commands: commands!(),
) {
    let (current, revision) = match i18n {
        Some(i18n) => (i18n.locale(), i18n.revision()),
        None => return,
    };
    let force_refresh = !matches!(
        watch,
        Some(watch) if watch.last_locale == Some(current) && watch.last_revision == revision
    );
    if !force_refresh {
        return;
    }

    for (entity, text) in texts {
        if text.is_localized() {
            commands.insert(entity, crate::ui::dirty::Dirty);
        }
    }

    commands.insert_resource(LocaleWatch {
        last_locale: Some(current),
        last_revision: revision,
    });
}

/// Translation-key reference returned by `t!`. Resolve with an explicitly borrowed [`I18n`], or format inside a reactive binding to use its installed translation resource.
#[mirui::native]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Localized {
    pub key: Cow<'static, str>,
}

#[mirui::native]
impl Localized {
    pub const fn new(key: &'static str) -> Self {
        Self {
            key: Cow::Borrowed(key),
        }
    }

    pub fn dynamic(key: impl Into<Cow<'static, str>>) -> Self {
        Self { key: key.into() }
    }

    /// Resolve a key, returning `None` when the translation resource or key is absent.
    #[native(skip)]
    pub fn resolve<'a>(&self, i18n: Option<&'a I18n>) -> Option<&'a str> {
        i18n?.translate(self.key.as_ref())
    }

    /// Resolve against the supplied translation resource, falling back to the key.
    ///
    /// ```
    /// use mirui::core::i18n::{I18n, Locale, Localized};
    ///
    /// let translations = I18n::new(Locale::ZhCn)
    ///     .with_translations(&[(Locale::ZhCn, "greeting", "你好")]);
    /// let greeting = Localized::new("greeting");
    /// assert_eq!(greeting.resolve_or_key(Some(&translations)), "你好");
    /// assert_eq!(greeting.resolve_or_key(None), "greeting");
    /// ```
    #[native(skip)]
    pub fn resolve_or_key<'a>(&'a self, i18n: Option<&'a I18n>) -> &'a str {
        self.resolve(i18n).unwrap_or(self.key.as_ref())
    }
}

#[mirui::native]
impl core::fmt::Display for Localized {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match crate::core::reactive::with_world(|world| {
            let resolved = self.resolve(world.resource()).unwrap_or(self.key.as_ref());
            f.write_str(resolved)
        }) {
            Some(result) => result,
            None => f.write_str(self.key.as_ref()),
        }
    }
}

/// The locale of the World's `I18n` resource, observed by the running reactive
/// binding. Outside a World scope, or with no `I18n` installed, it is
/// [`Locale::EnUs`].
#[mirui::native]
pub fn locale() -> Locale {
    crate::core::reactive::with_world(|world| {
        world
            .resource::<I18n>()
            .map_or(Locale::EnUs, I18n::observe_locale)
    })
    .unwrap_or(Locale::EnUs)
}

/// A short string written inline in English and Chinese, for UI that keeps
/// its words next to the code that shows them instead of in a key table.
/// Formatting it picks the current [`locale`], so `text: ${ tr!(...) }`
/// follows `set_locale`.
///
/// ```
/// use mirui::core::i18n::{Locale, Phrase};
///
/// const LEVELS: Phrase = mirui::tr!(en: "Levels", zh: "选关");
/// assert_eq!(LEVELS.pick(Locale::ZhCn), "选关");
/// assert_eq!(LEVELS.to_string(), "Levels");
/// ```
#[mirui::native]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Phrase {
    pub en: &'static str,
    pub zh: &'static str,
}

#[mirui::native]
impl Phrase {
    pub const fn new(en: &'static str, zh: &'static str) -> Self {
        Self { en, zh }
    }

    /// The words for `locale`; any locale other than Chinese reads English.
    pub const fn pick(self, locale: Locale) -> &'static str {
        match locale {
            Locale::ZhCn => self.zh,
            _ => self.en,
        }
    }

    /// The words for the current, observed [`locale`].
    pub fn get(self) -> &'static str {
        self.pick(locale())
    }
}

#[mirui::native]
impl core::fmt::Display for Phrase {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.get())
    }
}

/// Build a [`Phrase`]: `tr!(en: "Levels", zh: "选关")`.
#[macro_export]
macro_rules! tr {
    (en: $en:expr, zh: $zh:expr $(,)?) => {
        $crate::core::i18n::Phrase::new($en, $zh)
    };
}

/// Build a `Localized` from a key literal. Returned wrapper resolves
/// lazily through the World's `I18n` resource.
///
/// `t!("welcome")` is a once-only seed. Reactive locale switching uses
/// `text: ${ Localized::new("welcome") }` so the signal subscription
/// fires on `set_locale`.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::core::i18n::Localized::new($key)
    };
}

#[cfg(test)]
mod tests {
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
}

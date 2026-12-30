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

    #[inline]
    pub(crate) fn layout_fingerprint(&self) -> (Locale, u64, usize, usize) {
        (
            self.locale(),
            self.revision(),
            self.table.as_ptr() as usize,
            self.table.len(),
        )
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
#[path = "../../../tests/unit/core/i18n/tests.rs"]
mod tests;

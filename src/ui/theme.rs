//! Theme palettes and named theme registration.
//!
//! Read and edit themes through [`crate::app::App::theme`], [`crate::app::App::edit_theme`], and [`crate::app::App::edit_theme_id`]. Typed callbacks read `res!(Theme)` or `res!(ThemeCatalog)` and apply changes with `commands.set_theme(...)` after their resource borrows end.

use alloc::borrow::Cow;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::ecs::World;
use crate::types::{Color, Fixed};

/// Stable 64-bit key for custom colour tokens so dynamic modules can address
/// custom theme entries without holding `&'static str` or losing `Copy`.
///
/// Stored as `(hi, lo)` so 32-bit targets keep 4-byte alignment (saving padding
/// in `ColorToken` and `ThemedColor`) while preserving numeric `u64` order.
#[mirui::native(opaque)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ColorTokenKey(u32, u32);

impl core::fmt::Debug for ColorTokenKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("ColorTokenKey").field(&self.raw()).finish()
    }
}

impl core::hash::Hash for ColorTokenKey {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.raw().hash(state);
    }
}

#[mirui::native]
impl ColorTokenKey {
    #[native(no_panic = "the loop bound `i < bytes.len()` guards the index")]
    /// Compute the deterministic FNV-1a key for a custom colour token name.
    pub const fn from_str(name: &str) -> Self {
        let bytes = name.as_bytes();
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut i = 0;
        while i < bytes.len() {
            hash ^= bytes[i] as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            i += 1;
        }
        Self((hash >> 32) as u32, hash as u32)
    }

    pub const fn raw(self) -> u64 {
        ((self.0 as u64) << 32) | (self.1 as u64)
    }
}

/// Token = role. State modifiers (Disabled / Hovered / …) belong on
/// [`WidgetState`], not in this enum.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorToken {
    Primary,
    OnPrimary,
    Secondary,
    OnSecondary,
    Tertiary,
    OnTertiary,
    Surface,
    OnSurface,
    SurfaceVariant,
    OnSurfaceVariant,
    Success,
    Error,
    Outline,
    Shadow,
    Custom(ColorTokenKey),
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WidgetState {
    #[default]
    Enabled,
    Disabled,
    Hovered,
    Pressed,
    Error,
}

#[mirui::native]
impl ColorToken {
    /// Address a custom theme colour by any compile-time or runtime string
    /// without requiring `'static` or allocating.
    pub const fn custom(name: &str) -> Self {
        Self::Custom(ColorTokenKey::from_str(name))
    }

    pub const fn from_key(key: ColorTokenKey) -> Self {
        Self::Custom(key)
    }
}

impl From<mirui_schema::color::ColorTokenId> for ColorToken {
    fn from(token: mirui_schema::color::ColorTokenId) -> Self {
        use mirui_schema::color::ColorTokenId as Wire;
        match token {
            Wire::Primary => Self::Primary,
            Wire::OnPrimary => Self::OnPrimary,
            Wire::Secondary => Self::Secondary,
            Wire::OnSecondary => Self::OnSecondary,
            Wire::Tertiary => Self::Tertiary,
            Wire::OnTertiary => Self::OnTertiary,
            Wire::Surface => Self::Surface,
            Wire::OnSurface => Self::OnSurface,
            Wire::SurfaceVariant => Self::SurfaceVariant,
            Wire::OnSurfaceVariant => Self::OnSurfaceVariant,
            Wire::Success => Self::Success,
            Wire::Error => Self::Error,
            Wire::Outline => Self::Outline,
            Wire::Shadow => Self::Shadow,
        }
    }
}

/// Fails with `()` for [`ColorToken::Custom`].
impl TryFrom<ColorToken> for mirui_schema::color::ColorTokenId {
    type Error = ();

    fn try_from(token: ColorToken) -> Result<Self, ()> {
        match token {
            ColorToken::Primary => Ok(Self::Primary),
            ColorToken::OnPrimary => Ok(Self::OnPrimary),
            ColorToken::Secondary => Ok(Self::Secondary),
            ColorToken::OnSecondary => Ok(Self::OnSecondary),
            ColorToken::Tertiary => Ok(Self::Tertiary),
            ColorToken::OnTertiary => Ok(Self::OnTertiary),
            ColorToken::Surface => Ok(Self::Surface),
            ColorToken::OnSurface => Ok(Self::OnSurface),
            ColorToken::SurfaceVariant => Ok(Self::SurfaceVariant),
            ColorToken::OnSurfaceVariant => Ok(Self::OnSurfaceVariant),
            ColorToken::Success => Ok(Self::Success),
            ColorToken::Error => Ok(Self::Error),
            ColorToken::Outline => Ok(Self::Outline),
            ColorToken::Shadow => Ok(Self::Shadow),
            ColorToken::Custom(_) => Err(()),
        }
    }
}

/// A colour value that's either fixed or routed through a
/// [`ColorToken`]. Built-in widgets and `Style` carry `ThemedColor`
/// fields so user code mixes literals and tokens freely.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemedColor {
    Raw(Color),
    Token(ColorToken),
}

#[mirui::native]
impl ThemedColor {
    pub fn resolve(self, theme: &Theme) -> Color {
        match self {
            Self::Raw(c) => c,
            Self::Token(t) => theme.resolve(t),
        }
    }

    pub fn resolve_in(self, theme: &Theme, state: WidgetState) -> Color {
        match self {
            Self::Raw(c) => theme.blend_color_in(c, state),
            Self::Token(t) => theme.resolve_in(t, state),
        }
    }
}

#[mirui::native]
impl From<Color> for ThemedColor {
    fn from(c: Color) -> Self {
        Self::Raw(c)
    }
}

#[mirui::native]
impl From<ColorToken> for ThemedColor {
    fn from(t: ColorToken) -> Self {
        Self::Token(t)
    }
}

/// Lets an optional colour field, such as `Button::pressed_text_color`, take
/// a plain colour in `ui!`.
impl From<Color> for Option<ThemedColor> {
    fn from(c: Color) -> Self {
        Some(ThemedColor::Raw(c))
    }
}

impl From<ColorToken> for Option<ThemedColor> {
    fn from(t: ColorToken) -> Self {
        Some(ThemedColor::Token(t))
    }
}

/// Magenta: paint when a `Custom` token isn't bound. Loud in any
/// palette so an unbound token shows up immediately.
const MISSING_TOKEN_FALLBACK: Color = Color::rgb(255, 0, 255);

#[mirui::native(opaque)]
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThemeId(Cow<'static, str>);

#[mirui::native]
impl ThemeId {
    pub const fn new(value: &'static str) -> Self {
        Self(Cow::Borrowed(value))
    }

    pub fn from_owned(value: impl Into<String>) -> Self {
        Self(Cow::Owned(value.into()))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }
}

impl AsRef<str> for ThemeId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

#[mirui::native]
impl PartialEq<str> for ThemeId {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for ThemeId {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

#[mirui::native]
impl From<&'static str> for ThemeId {
    fn from(value: &'static str) -> Self {
        Self::new(value)
    }
}

#[mirui::native]
impl From<String> for ThemeId {
    fn from(value: String) -> Self {
        Self(Cow::Owned(value))
    }
}

#[mirui::native]
impl From<Cow<'static, str>> for ThemeId {
    fn from(value: Cow<'static, str>) -> Self {
        Self(value)
    }
}

#[mirui::native]
impl From<&ThemeId> for ThemeId {
    fn from(value: &ThemeId) -> Self {
        value.clone()
    }
}

#[mirui::native]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeInfo {
    pub id: ThemeId,
    pub name: Cow<'static, str>,
    pub description: Cow<'static, str>,
}

#[mirui::native]
impl ThemeInfo {
    /// Info naming a palette with text of the calling code: string literals.
    pub const fn new(id: &'static str, name: &'static str, description: &'static str) -> Self {
        Self {
            id: ThemeId::new(id),
            name: Cow::Borrowed(name),
            description: Cow::Borrowed(description),
        }
    }

    pub fn from_owned(
        id: impl Into<ThemeId>,
        name: impl Into<Cow<'static, str>>,
        description: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: description.into(),
        }
    }
}

/// Colour palette consumed by built-in widgets. World resource;
/// `App::new` inserts `Theme::default()`.
///
/// Token roles:
/// - `Primary` / `OnPrimary`: main accent + text on it
/// - `Secondary` / `OnSecondary`, `Tertiary` / `OnTertiary`: alt accents
/// - `Surface` / `OnSurface`: root background + primary text
/// - `SurfaceVariant` / `OnSurfaceVariant`: dim panel + secondary
///   / placeholder text
/// - `Success` / `Error`: state feedback
/// - `Outline` / `Shadow`: borders / elevation
#[mirui::native(opaque, resource(borrowed))]
#[derive(Clone, Debug)]
pub struct Theme {
    info: ThemeInfo,
    primary: Color,
    on_primary: Color,
    secondary: Color,
    on_secondary: Color,
    tertiary: Color,
    on_tertiary: Color,
    surface: Color,
    on_surface: Color,
    surface_variant: Color,
    on_surface_variant: Color,
    success: Color,
    error: Color,
    outline: Color,
    shadow: Color,
    extras: BTreeMap<ColorTokenKey, Color>,
}

#[mirui::native]
impl Theme {
    /// Dark palette; the default for `App::new`.
    pub fn dark() -> Self {
        Self {
            info: ThemeInfo::new("dark", "Dark", "Bundled low-light palette"),
            primary: Color::rgb(88, 166, 255),
            on_primary: Color::rgb(255, 255, 255),
            secondary: Color::rgb(140, 200, 220),
            on_secondary: Color::rgb(20, 20, 30),
            tertiary: Color::rgb(200, 140, 220),
            on_tertiary: Color::rgb(20, 20, 30),
            surface: Color::rgb(20, 20, 30),
            on_surface: Color::rgb(220, 220, 230),
            surface_variant: Color::rgb(60, 60, 80),
            on_surface_variant: Color::rgb(120, 120, 140),
            success: Color::rgb(63, 185, 80),
            error: Color::rgb(220, 80, 80),
            outline: Color::rgb(80, 80, 100),
            shadow: Color::rgb(0, 0, 0),
            extras: BTreeMap::new(),
        }
    }

    pub fn light() -> Self {
        Self {
            info: ThemeInfo::new("light", "Light", "Bundled high-contrast light palette"),
            primary: Color::rgb(0, 100, 200),
            on_primary: Color::rgb(255, 255, 255),
            secondary: Color::rgb(40, 120, 160),
            on_secondary: Color::rgb(255, 255, 255),
            tertiary: Color::rgb(140, 80, 180),
            on_tertiary: Color::rgb(255, 255, 255),
            surface: Color::rgb(248, 248, 250),
            on_surface: Color::rgb(20, 20, 30),
            surface_variant: Color::rgb(220, 220, 230),
            on_surface_variant: Color::rgb(120, 120, 140),
            success: Color::rgb(40, 160, 70),
            error: Color::rgb(200, 60, 60),
            outline: Color::rgb(180, 180, 200),
            shadow: Color::rgb(60, 60, 80),
            extras: BTreeMap::new(),
        }
    }

    pub fn resolve(&self, token: ColorToken) -> Color {
        match token {
            ColorToken::Primary => self.primary,
            ColorToken::OnPrimary => self.on_primary,
            ColorToken::Secondary => self.secondary,
            ColorToken::OnSecondary => self.on_secondary,
            ColorToken::Tertiary => self.tertiary,
            ColorToken::OnTertiary => self.on_tertiary,
            ColorToken::Surface => self.surface,
            ColorToken::OnSurface => self.on_surface,
            ColorToken::SurfaceVariant => self.surface_variant,
            ColorToken::OnSurfaceVariant => self.on_surface_variant,
            ColorToken::Success => self.success,
            ColorToken::Error => self.error,
            ColorToken::Outline => self.outline,
            ColorToken::Shadow => self.shadow,
            ColorToken::Custom(key) => self
                .extras
                .get(&key)
                .copied()
                .unwrap_or(MISSING_TOKEN_FALLBACK),
        }
    }

    pub fn info(&self) -> &ThemeInfo {
        &self.info
    }

    pub fn id(&self) -> &ThemeId {
        &self.info.id
    }

    pub fn name(&self) -> &str {
        self.info.name.as_ref()
    }

    pub fn description(&self) -> &str {
        self.info.description.as_ref()
    }

    pub fn resolve_in(&self, token: ColorToken, state: WidgetState) -> Color {
        let base = self.resolve(token);
        match state {
            WidgetState::Enabled => base,
            WidgetState::Disabled => match token {
                ColorToken::OnSurface
                | ColorToken::OnSurfaceVariant
                | ColorToken::OnPrimary
                | ColorToken::OnSecondary
                | ColorToken::OnTertiary => self.surface.blend_with(base, Fixed::from_f32(0.38)),
                ColorToken::Primary
                | ColorToken::Secondary
                | ColorToken::Tertiary
                | ColorToken::SurfaceVariant => self
                    .surface
                    .blend_with(self.on_surface, Fixed::from_f32(0.12)),
                _ => base,
            },
            WidgetState::Hovered => base.blend_with(self.on_surface, Fixed::from_f32(0.08)),
            WidgetState::Pressed => base.blend_with(self.on_surface, Fixed::from_f32(0.12)),
            WidgetState::Error => base.blend_with(self.error, Fixed::from_f32(0.16)),
        }
    }

    pub fn blend_color_in(&self, color: Color, state: WidgetState) -> Color {
        match state {
            WidgetState::Enabled => color,
            WidgetState::Disabled => self.surface.blend_with(color, Fixed::from_f32(0.38)),
            WidgetState::Hovered => color.blend_with(self.on_surface, Fixed::from_f32(0.08)),
            WidgetState::Pressed => color.blend_with(self.on_surface, Fixed::from_f32(0.12)),
            WidgetState::Error => color.blend_with(self.error, Fixed::from_f32(0.16)),
        }
    }
}

#[mirui::native(name = "Theme_builders")]
impl Theme {
    #[native(skip)]
    pub fn set_info(&mut self, info: ThemeInfo) -> &mut Self {
        self.info = info;
        self
    }

    pub fn with_info(mut self, info: ThemeInfo) -> Self {
        self.info = info;
        self
    }

    /// Bind a colour to a token, builtin or custom.
    #[native(skip)]
    pub fn set(&mut self, token: ColorToken, color: Color) -> &mut Self {
        match token {
            ColorToken::Primary => self.primary = color,
            ColorToken::OnPrimary => self.on_primary = color,
            ColorToken::Secondary => self.secondary = color,
            ColorToken::OnSecondary => self.on_secondary = color,
            ColorToken::Tertiary => self.tertiary = color,
            ColorToken::OnTertiary => self.on_tertiary = color,
            ColorToken::Surface => self.surface = color,
            ColorToken::OnSurface => self.on_surface = color,
            ColorToken::SurfaceVariant => self.surface_variant = color,
            ColorToken::OnSurfaceVariant => self.on_surface_variant = color,
            ColorToken::Success => self.success = color,
            ColorToken::Error => self.error = color,
            ColorToken::Outline => self.outline = color,
            ColorToken::Shadow => self.shadow = color,
            ColorToken::Custom(key) => {
                self.extras.insert(key, color);
            }
        }
        self
    }

    /// Drop a `Custom` token. No-op for builtins (which always have a value).
    #[native(skip)]
    pub fn unset(&mut self, token: ColorToken) -> &mut Self {
        if let ColorToken::Custom(key) = token {
            self.extras.remove(&key);
        }
        self
    }

    /// Bind a custom colour token using any runtime string name.
    #[native(skip)]
    pub fn set_custom(&mut self, name: &str, color: Color) -> &mut Self {
        self.extras.insert(ColorTokenKey::from_str(name), color);
        self
    }

    /// Owning chainable variant of `set` — `Theme::dark().with(Token, color)…`.
    pub fn with(mut self, token: ColorToken, color: Color) -> Self {
        self.set(token, color);
        self
    }

    pub fn with_many<I>(mut self, pairs: I) -> Self
    where
        I: IntoIterator<Item = (ColorToken, Color)>,
    {
        for (token, color) in pairs {
            self.set(token, color);
        }
        self
    }
}

#[mirui::native]
impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

#[mirui::native(opaque, resource)]
#[derive(Clone, Debug)]
pub struct ThemeCatalog {
    themes: Vec<Theme>,
}

#[mirui::native]
impl ThemeCatalog {
    pub fn new() -> Self {
        Self { themes: Vec::new() }
    }

    pub fn with_builtins() -> Self {
        let themes = alloc::vec![Theme::dark(), Theme::light()];
        Self { themes }
    }

    #[native(skip)]
    pub fn get(&self, id: impl AsRef<str>) -> Option<&Theme> {
        let id = id.as_ref();
        self.themes.iter().find(|theme| theme.id().as_str() == id)
    }

    #[native(skip)]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Theme> {
        self.themes.iter()
    }

    pub fn insert(&mut self, theme: Theme) -> Option<Theme> {
        if let Some(current) = self
            .themes
            .iter_mut()
            .find(|current| current.id() == theme.id())
        {
            return Some(core::mem::replace(current, theme));
        }
        self.themes.push(theme);
        None
    }

    pub fn len(&self) -> usize {
        self.themes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.themes.is_empty()
    }
}

#[mirui::native]
impl Default for ThemeCatalog {
    fn default() -> Self {
        Self::with_builtins()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeError {
    NotFound(ThemeId),
}

#[derive(Clone, Debug)]
#[mirui::native]
pub enum ThemeSource {
    Theme(Theme),
    Id(ThemeId),
}

#[mirui::native]
impl From<Theme> for ThemeSource {
    fn from(theme: Theme) -> Self {
        Self::Theme(theme)
    }
}

#[mirui::native]
impl From<ThemeId> for ThemeSource {
    fn from(id: ThemeId) -> Self {
        Self::Id(id)
    }
}

#[mirui::native]
impl From<&ThemeId> for ThemeSource {
    fn from(id: &ThemeId) -> Self {
        Self::Id(id.clone())
    }
}

#[mirui::native]
impl From<&'static str> for ThemeSource {
    fn from(id: &'static str) -> Self {
        Self::Id(id.into())
    }
}

#[mirui::native]
impl From<String> for ThemeSource {
    fn from(id: String) -> Self {
        Self::Id(id.into())
    }
}

#[mirui::native]
impl From<Cow<'static, str>> for ThemeSource {
    fn from(id: Cow<'static, str>) -> Self {
        Self::Id(id.into())
    }
}

pub(crate) fn set_theme(
    world: &mut World,
    source: impl Into<ThemeSource>,
) -> Result<(), ThemeError> {
    let theme = match source.into() {
        ThemeSource::Theme(theme) => {
            register(world, theme.clone());
            theme
        }
        ThemeSource::Id(id) => world
            .resource::<ThemeCatalog>()
            .and_then(|catalog| catalog.get(&id))
            .cloned()
            .ok_or(ThemeError::NotFound(id))?,
    };
    world.insert_resource(theme);
    if let Some(super::WidgetRoot(root)) = world.resource::<super::WidgetRoot>().copied() {
        world.mark_subtree_dirty(root);
    }
    Ok(())
}

#[doc(hidden)]
pub fn apply_theme(world: &mut World, source: impl Into<ThemeSource>) -> Result<(), ThemeError> {
    set_theme(world, source)
}

#[mirui::native(name = "theme")]
impl crate::ecs::commands::DeferredCommands<'_> {
    /// Queue a theme change after the current authored callback releases its
    /// short-lived reads.
    #[doc(hidden)]
    pub fn set_theme(&mut self, source: impl Into<ThemeSource>) {
        self.apply_resource(source.into(), |world, source| {
            let _ = set_theme(world, source);
        });
    }
}

impl crate::ecs::CommandCapacity {
    /// Reserve deferred theme changes.
    pub const fn set_theme(self, count: usize) -> Self {
        self.resource_value::<ThemeSource>(count)
    }
}

pub(crate) fn register(world: &mut World, theme: Theme) -> Option<Theme> {
    if world.resource::<ThemeCatalog>().is_none() {
        world.insert_resource(ThemeCatalog::new());
    }
    world
        .resource_mut::<ThemeCatalog>()
        .expect("ThemeCatalog was just inserted")
        .insert(theme)
}

pub(crate) fn edit(world: &mut World, update: impl FnOnce(&mut Theme)) -> bool {
    let Some(theme) = world.resource_mut::<Theme>() else {
        return false;
    };
    update(theme);
    let snapshot = theme.clone();
    register(world, snapshot);
    if let Some(super::WidgetRoot(root)) = world.resource::<super::WidgetRoot>().copied() {
        world.mark_subtree_dirty(root);
    }
    true
}

pub(crate) fn edit_registered(
    world: &mut World,
    id: impl Into<ThemeId>,
    update: impl FnOnce(&mut Theme),
) -> Result<(), ThemeError> {
    let id = id.into();
    let snapshot = {
        let Some(catalog) = world.resource_mut::<ThemeCatalog>() else {
            return Err(ThemeError::NotFound(id));
        };
        let Some(theme) = catalog.themes.iter_mut().find(|theme| theme.id() == &id) else {
            return Err(ThemeError::NotFound(id));
        };
        update(theme);
        theme.clone()
    };
    if world
        .resource::<Theme>()
        .is_some_and(|theme| theme.id() == &id)
    {
        world.insert_resource(snapshot);
        if let Some(super::WidgetRoot(root)) = world.resource::<super::WidgetRoot>().copied() {
            world.mark_subtree_dirty(root);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_primary_pinned() {
        assert_eq!(
            Theme::dark().resolve(ColorToken::Primary),
            Color::rgb(88, 166, 255),
        );
    }

    #[test]
    fn bundled_themes_expose_stable_identity() {
        let dark = Theme::dark();
        assert_eq!(dark.id().as_str(), "dark");
        assert_eq!(dark.name(), "Dark");
        assert!(!dark.description().is_empty());

        let light = Theme::light();
        assert_eq!(light.id().as_str(), "light");
        assert_eq!(light.name(), "Light");
    }

    #[test]
    fn custom_theme_metadata_is_all_borrowed() {
        let theme =
            Theme::dark().with_info(ThemeInfo::new("ocean", "Ocean", "Low-glare cyan palette"));
        assert_eq!(theme.info().id.as_str(), "ocean");
        assert_eq!(theme.info().name, "Ocean");
    }

    #[test]
    fn edit_mutates_active_theme_and_invalidates_root() {
        let mut world = World::new();
        let root = world.spawn_empty();
        world.insert_resource(super::super::WidgetRoot(root));
        world.insert_resource(Theme::dark());

        assert!(edit(&mut world, |theme| {
            theme.set(ColorToken::Primary, Color::rgb(1, 2, 3));
        }));
        assert_eq!(
            world
                .resource::<Theme>()
                .unwrap()
                .resolve(ColorToken::Primary),
            Color::rgb(1, 2, 3)
        );
        assert!(world.get::<crate::ui::dirty::Dirty>(root).is_some());
    }

    #[test]
    fn default_is_dark() {
        let d = Theme::default();
        let dark = Theme::dark();
        for token in [
            ColorToken::Primary,
            ColorToken::OnPrimary,
            ColorToken::Surface,
            ColorToken::OnSurface,
            ColorToken::Success,
        ] {
            assert_eq!(d.resolve(token), dark.resolve(token));
        }
    }

    #[test]
    fn custom_token_round_trip() {
        const BRAND: ColorToken = ColorToken::custom("brand_red");
        let mut t = Theme::dark();
        assert_eq!(t.resolve(BRAND), MISSING_TOKEN_FALLBACK);
        t.set(BRAND, Color::rgb(220, 60, 70));
        assert_eq!(t.resolve(BRAND), Color::rgb(220, 60, 70));
        t.unset(BRAND);
        assert_eq!(t.resolve(BRAND), MISSING_TOKEN_FALLBACK);
    }

    #[test]
    fn set_chain_returns_self() {
        const A: ColorToken = ColorToken::custom("a");
        const B: ColorToken = ColorToken::custom("b");
        let mut t = Theme::dark();
        t.set(A, Color::rgb(1, 0, 0)).set(B, Color::rgb(0, 1, 0));
        assert_eq!(t.resolve(A), Color::rgb(1, 0, 0));
        assert_eq!(t.resolve(B), Color::rgb(0, 1, 0));
    }

    #[test]
    fn themed_color_raw_ignores_theme() {
        let dark = Theme::dark();
        let light = Theme::light();
        let red = ThemedColor::Raw(Color::rgb(255, 0, 0));
        assert_eq!(red.resolve(&dark), Color::rgb(255, 0, 0));
        assert_eq!(red.resolve(&light), Color::rgb(255, 0, 0));
    }

    #[test]
    fn themed_color_token_follows_theme() {
        let dark = Theme::dark();
        let light = Theme::light();
        let primary = ThemedColor::Token(ColorToken::Primary);
        assert_eq!(primary.resolve(&dark), Color::rgb(88, 166, 255));
        assert_eq!(primary.resolve(&light), Color::rgb(0, 100, 200));
    }

    #[test]
    fn from_color_and_token() {
        let from_color: ThemedColor = Color::rgb(1, 2, 3).into();
        assert!(matches!(from_color, ThemedColor::Raw(_)));
        let from_token: ThemedColor = ColorToken::Surface.into();
        assert!(matches!(
            from_token,
            ThemedColor::Token(ColorToken::Surface)
        ));
    }

    #[test]
    fn set_builtin_overrides_resolve() {
        let mut t = Theme::dark();
        t.set(ColorToken::Primary, Color::rgb(255, 0, 0));
        assert_eq!(t.resolve(ColorToken::Primary), Color::rgb(255, 0, 0));
    }

    #[test]
    fn unset_builtin_is_noop() {
        let mut t = Theme::dark();
        let before = t.resolve(ColorToken::Primary);
        t.unset(ColorToken::Primary);
        assert_eq!(t.resolve(ColorToken::Primary), before);
    }

    #[test]
    fn with_chain_owning() {
        const ACCENT: ColorToken = ColorToken::custom("accent");
        let t = Theme::dark()
            .with(ColorToken::Primary, Color::rgb(255, 0, 0))
            .with(ACCENT, Color::rgb(0, 200, 0));
        assert_eq!(t.resolve(ColorToken::Primary), Color::rgb(255, 0, 0));
        assert_eq!(t.resolve(ACCENT), Color::rgb(0, 200, 0));
        // untouched builtins keep their dark default
        assert_eq!(t.resolve(ColorToken::Surface), Theme::dark().surface);
    }

    #[test]
    fn with_many_iterates_all_pairs() {
        let pairs = [
            (ColorToken::Primary, Color::rgb(1, 1, 1)),
            (ColorToken::Surface, Color::rgb(2, 2, 2)),
            (ColorToken::custom("brand"), Color::rgb(3, 3, 3)),
        ];
        let t = Theme::dark().with_many(pairs);
        assert_eq!(t.resolve(ColorToken::Primary), Color::rgb(1, 1, 1));
        assert_eq!(t.resolve(ColorToken::Surface), Color::rgb(2, 2, 2));
        assert_eq!(t.resolve(ColorToken::custom("brand")), Color::rgb(3, 3, 3));
    }

    #[test]
    fn resolve_in_enabled_falls_through() {
        let t = Theme::dark();
        for tok in [
            ColorToken::Primary,
            ColorToken::OnSurface,
            ColorToken::SurfaceVariant,
            ColorToken::Outline,
        ] {
            assert_eq!(t.resolve_in(tok, WidgetState::Enabled), t.resolve(tok));
        }
    }

    #[test]
    fn resolve_in_disabled_text_blends_38() {
        let t = Theme::dark();
        let expected = t.surface.blend_with(t.on_surface, Fixed::from_f32(0.38));
        assert_eq!(
            t.resolve_in(ColorToken::OnSurface, WidgetState::Disabled),
            expected
        );
    }

    #[test]
    fn resolve_in_disabled_container_blends_12() {
        let t = Theme::dark();
        let expected = t.surface.blend_with(t.on_surface, Fixed::from_f32(0.12));
        assert_eq!(
            t.resolve_in(ColorToken::Primary, WidgetState::Disabled),
            expected
        );
        assert_eq!(
            t.resolve_in(ColorToken::SurfaceVariant, WidgetState::Disabled),
            expected
        );
    }

    #[test]
    fn resolve_in_outline_unchanged_when_disabled() {
        let t = Theme::dark();
        assert_eq!(
            t.resolve_in(ColorToken::Outline, WidgetState::Disabled),
            t.resolve(ColorToken::Outline),
        );
    }

    #[test]
    fn themed_color_raw_passes_through_when_enabled() {
        let t = Theme::dark();
        let raw = ThemedColor::Raw(Color::rgb(7, 8, 9));
        assert_eq!(
            raw.resolve_in(&t, WidgetState::Enabled),
            Color::rgb(7, 8, 9)
        );
    }

    #[test]
    fn themed_color_raw_blends_38_when_disabled() {
        let t = Theme::dark();
        let raw_color = Color::rgb(248, 81, 73);
        let expected = t.surface.blend_with(raw_color, Fixed::from_f32(0.38));
        assert_eq!(
            ThemedColor::Raw(raw_color).resolve_in(&t, WidgetState::Disabled),
            expected,
        );
    }

    #[test]
    fn resolve_in_hovered_overlays_8_percent() {
        let t = Theme::dark();
        let base = t.resolve(ColorToken::Primary);
        let expected = base.blend_with(t.on_surface, Fixed::from_f32(0.08));
        assert_eq!(
            t.resolve_in(ColorToken::Primary, WidgetState::Hovered),
            expected,
        );
    }

    #[test]
    fn resolve_in_pressed_overlays_12_percent() {
        let t = Theme::dark();
        let base = t.resolve(ColorToken::Primary);
        let expected = base.blend_with(t.on_surface, Fixed::from_f32(0.12));
        assert_eq!(
            t.resolve_in(ColorToken::Primary, WidgetState::Pressed),
            expected,
        );
    }

    #[test]
    fn resolve_in_error_overlays_error_token() {
        let t = Theme::dark();
        let base = t.resolve(ColorToken::Primary);
        let expected = base.blend_with(t.error, Fixed::from_f32(0.16));
        assert_eq!(
            t.resolve_in(ColorToken::Primary, WidgetState::Error),
            expected,
        );
    }

    #[test]
    fn raw_blends_in_hover_press_error() {
        let t = Theme::dark();
        let raw = Color::rgb(100, 200, 50);
        let h = ThemedColor::Raw(raw).resolve_in(&t, WidgetState::Hovered);
        assert_eq!(h, raw.blend_with(t.on_surface, Fixed::from_f32(0.08)));
        let p = ThemedColor::Raw(raw).resolve_in(&t, WidgetState::Pressed);
        assert_eq!(p, raw.blend_with(t.on_surface, Fixed::from_f32(0.12)));
        let er = ThemedColor::Raw(raw).resolve_in(&t, WidgetState::Error);
        assert_eq!(er, raw.blend_with(t.error, Fixed::from_f32(0.16)));
    }

    #[test]
    fn custom_color_token_equality_and_size_invariant() {
        assert_eq!(core::mem::size_of::<ColorTokenKey>(), 8);
        assert_eq!(core::mem::align_of::<ColorTokenKey>(), 4);
        assert_eq!(core::mem::size_of::<ColorToken>(), 12);
        assert_eq!(core::mem::size_of::<ThemedColor>(), 12);
        assert_eq!(core::mem::size_of::<Option<ThemedColor>>(), 12);

        let low = ColorTokenKey(0, u32::MAX);
        let high = ColorTokenKey(1, 0);
        assert!(low < high);
        assert_eq!(low.raw(), u32::MAX as u64);
        assert_eq!(high.raw(), 1u64 << 32);

        let mut theme = Theme::dark();
        let accent = Color::rgb(42, 180, 210);
        let runtime_name = alloc::string::String::from("watch.accent");

        theme.set_custom(&runtime_name, accent);
        let dynamic_token = ColorToken::custom(&runtime_name);
        let static_token = ColorToken::custom("watch.accent");

        assert_eq!(dynamic_token, static_token);
        assert_eq!(theme.resolve(dynamic_token), accent);
        assert_eq!(theme.resolve(static_token), accent);
        assert_eq!(
            ColorToken::from_key(ColorTokenKey::from_str(&runtime_name)),
            dynamic_token
        );

        theme.unset(dynamic_token);
        assert_eq!(theme.resolve(static_token), MISSING_TOKEN_FALLBACK);
        assert_eq!(theme.resolve(dynamic_token), MISSING_TOKEN_FALLBACK);
    }
}

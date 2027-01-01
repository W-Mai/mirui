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

/// Host or palette light/dark polarity.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorScheme {
    Dark,
    Light,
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
    Focus,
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
            Wire::Focus => Self::Focus,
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
            ColorToken::Focus => Ok(Self::Focus),
            ColorToken::Custom(_) => Err(()),
        }
    }
}

/// A colour value that's either fixed or routed through a
/// [`ColorToken`]. Built-in widgets and `Style` carry `ThemedColor`
/// fields so user code mixes literals and tokens freely.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    focus: Color,
    extras: BTreeMap<ColorTokenKey, Color>,
}

/// Canonical 16-colour VGA/ANSI reference palette shared by [`Theme::ansi16`] and
/// TUI ANSI-16 colour quantization so `Theme::ansi16()` tokens round-trip with
/// zero quantization drift.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const ANSI16_PALETTE: [(u8, u8, u8); 16] = [
    (0, 0, 0),       // 0 Black
    (170, 0, 0),     // 1 Red
    (0, 170, 0),     // 2 Green
    (170, 85, 0),    // 3 Yellow (Brown)
    (0, 0, 170),     // 4 Blue
    (170, 0, 170),   // 5 Magenta
    (0, 170, 170),   // 6 Cyan
    (170, 170, 170), // 7 White (Light Gray)
    (85, 85, 85),    // 8 Bright Black (Dark Gray)
    (255, 85, 85),   // 9 Bright Red
    (85, 255, 85),   // 10 Bright Green
    (255, 255, 85),  // 11 Bright Yellow
    (85, 85, 255),   // 12 Bright Blue
    (255, 85, 255),  // 13 Bright Magenta
    (85, 255, 255),  // 14 Bright Cyan
    (255, 255, 255), // 15 Bright White
];

#[inline]
const fn ansi16_color(idx: usize) -> Color {
    let (r, g, b) = ANSI16_PALETTE[idx];
    Color::rgb(r, g, b)
}

impl Theme {
    const fn dark_const() -> Self {
        Self {
            info: ThemeInfo::new("dark", "Dark", "Bundled OLED-ready dark palette"),
            primary: Color::rgb(88, 166, 255),
            on_primary: Color::rgb(255, 255, 255),
            secondary: Color::rgb(140, 200, 220),
            on_secondary: Color::rgb(16, 16, 20),
            tertiary: Color::rgb(200, 140, 220),
            on_tertiary: Color::rgb(16, 16, 20),
            surface: Color::rgb(0, 0, 0),
            on_surface: Color::rgb(235, 235, 245),
            surface_variant: Color::rgb(28, 28, 30),
            on_surface_variant: Color::rgb(142, 142, 147),
            success: Color::rgb(63, 185, 80),
            error: Color::rgb(220, 80, 80),
            outline: Color::rgb(56, 56, 62),
            shadow: Color::rgb(0, 0, 0),
            focus: Color::rgb(120, 195, 255),
            extras: BTreeMap::new(),
        }
    }

    const fn light_const() -> Self {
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
            focus: Color::rgb(0, 120, 235),
            extras: BTreeMap::new(),
        }
    }

    const fn monochrome_const() -> Self {
        Self {
            info: ThemeInfo::new(
                "monochrome",
                "Monochrome",
                "High-contrast monochrome palette for 1-bit displays and NO_COLOR terminals",
            ),
            primary: Color::rgb(255, 255, 255),
            on_primary: Color::rgb(0, 0, 0),
            secondary: Color::rgb(200, 200, 200),
            on_secondary: Color::rgb(0, 0, 0),
            tertiary: Color::rgb(170, 170, 170),
            on_tertiary: Color::rgb(0, 0, 0),
            surface: Color::rgb(0, 0, 0),
            on_surface: Color::rgb(255, 255, 255),
            surface_variant: Color::rgb(32, 32, 32),
            on_surface_variant: Color::rgb(192, 192, 192),
            success: Color::rgb(255, 255, 255),
            error: Color::rgb(255, 255, 255),
            outline: Color::rgb(192, 192, 192),
            shadow: Color::rgb(0, 0, 0),
            focus: Color::rgb(255, 255, 255),
            extras: BTreeMap::new(),
        }
    }

    const fn ansi16_const() -> Self {
        Self {
            info: ThemeInfo::new(
                "ansi16",
                "ANSI 16",
                "Canonical 16-color palette for basic terminals and 4-bit displays",
            ),
            primary: ansi16_color(12),           // Bright Blue
            on_primary: ansi16_color(15),        // Bright White
            secondary: ansi16_color(6),          // Cyan
            on_secondary: ansi16_color(0),       // Black
            tertiary: ansi16_color(5),           // Magenta
            on_tertiary: ansi16_color(15),       // Bright White
            surface: ansi16_color(0),            // Black
            on_surface: ansi16_color(15),        // Bright White
            surface_variant: ansi16_color(8),    // Bright Black (Dark Gray)
            on_surface_variant: ansi16_color(7), // White (Light Gray)
            success: ansi16_color(2),            // Green
            error: ansi16_color(9),              // Bright Red
            outline: ansi16_color(7),            // White (Light Gray)
            shadow: ansi16_color(0),             // Black
            focus: ansi16_color(14),             // Bright Cyan
            extras: BTreeMap::new(),
        }
    }
}

#[mirui::native]
impl Theme {
    /// Bundled OLED-ready dark palette (selected by [`ThemeSource::system`] on dark or headless hosts).
    pub fn dark() -> Self {
        Self::dark_const()
    }

    pub fn light() -> Self {
        Self::light_const()
    }

    /// High-contrast monochrome palette for 1-bit OLEDs, e-ink panels, and `NO_COLOR` terminals.
    pub fn monochrome() -> Self {
        Self::monochrome_const()
    }

    /// Canonical 16-color ANSI palette with zero quantization drift on basic terminals and 4-bit displays.
    pub fn ansi16() -> Self {
        Self::ansi16_const()
    }

    /// Returns whether this palette is predominantly [`ColorScheme::Dark`] or
    /// [`ColorScheme::Light`], derived from its `Surface` luminance.
    pub const fn color_scheme(&self) -> ColorScheme {
        let luma = (self.surface.r as u32) * 299
            + (self.surface.g as u32) * 587
            + (self.surface.b as u32) * 114;
        if luma > 128_000 {
            ColorScheme::Light
        } else {
            ColorScheme::Dark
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
            ColorToken::Focus => self.focus,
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
            ColorToken::Focus => self.focus = color,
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

static BUILTIN_THEMES: [Theme; 2] = [Theme::dark_const(), Theme::light_const()];

#[derive(Clone, Debug)]
enum Storage {
    Builtins,
    Owned(Vec<Theme>),
}

#[mirui::native(opaque, resource)]
#[derive(Clone, Debug)]
pub struct ThemeCatalog {
    storage: Storage,
}

impl ThemeCatalog {
    fn as_slice(&self) -> &[Theme] {
        match &self.storage {
            Storage::Builtins => &BUILTIN_THEMES,
            Storage::Owned(themes) => themes.as_slice(),
        }
    }

    fn ensure_mutable(&mut self) -> &mut Vec<Theme> {
        if matches!(self.storage, Storage::Builtins) {
            self.storage = Storage::Owned(BUILTIN_THEMES.to_vec());
        }
        match &mut self.storage {
            Storage::Owned(themes) => themes,
            Storage::Builtins => unreachable!(),
        }
    }
}

#[mirui::native]
impl ThemeCatalog {
    pub fn new() -> Self {
        Self {
            storage: Storage::Owned(Vec::new()),
        }
    }

    pub fn with_builtins() -> Self {
        Self {
            storage: Storage::Builtins,
        }
    }

    #[native(skip)]
    pub fn get(&self, id: impl AsRef<str>) -> Option<&Theme> {
        let id = id.as_ref();
        self.as_slice()
            .iter()
            .find(|theme| theme.id().as_str() == id)
    }

    #[native(skip)]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Theme> {
        self.as_slice().iter()
    }

    pub fn insert(&mut self, theme: Theme) -> Option<Theme> {
        let themes = self.ensure_mutable();
        if let Some(current) = themes.iter_mut().find(|current| current.id() == theme.id()) {
            return Some(core::mem::replace(current, theme));
        }
        themes.push(theme);
        None
    }

    pub fn len(&self) -> usize {
        self.as_slice().len()
    }

    pub fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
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
    /// Follow the host OS, browser, or terminal light/dark preference using
    /// `dark` and `light` themes registered in [`ThemeCatalog`] (falling back
    /// to `dark` when the host does not report a color scheme).
    System {
        dark: ThemeId,
        light: ThemeId,
    },
}

#[mirui::native]
impl ThemeSource {
    /// Follow the host light/dark preference using the bundled `"dark"` and
    /// `"light"` themes.
    pub const fn system() -> Self {
        Self::System {
            dark: ThemeId::new("dark"),
            light: ThemeId::new("light"),
        }
    }

    /// Follow the host light/dark preference using two custom themes registered
    /// in [`ThemeCatalog`].
    #[native(skip)]
    pub fn system_pair(dark: impl Into<ThemeId>, light: impl Into<ThemeId>) -> Self {
        Self::System {
            dark: dark.into(),
            light: light.into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum ThemeBinding {
    #[default]
    Fixed,
    System {
        dark: ThemeId,
        light: ThemeId,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SystemColorScheme(Option<ColorScheme>);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PendingWindowTheme(Option<Option<ColorScheme>>);

#[inline]
fn queue_window_theme(world: &mut World, desired: Option<ColorScheme>) {
    if let Some(pending) = world.resource_mut::<PendingWindowTheme>() {
        pending.0 = Some(desired);
    } else {
        world.insert_resource(PendingWindowTheme(Some(desired)));
    }
}

pub(crate) fn take_pending_window_theme(world: &mut World) -> Option<Option<ColorScheme>> {
    world.resource_mut::<PendingWindowTheme>()?.0.take()
}

pub(crate) fn system_color_scheme(world: &World) -> Option<ColorScheme> {
    world.resource::<SystemColorScheme>().and_then(|s| s.0)
}

pub(crate) fn init_theme(
    world: &mut World,
    source: ThemeSource,
    system_scheme: Option<ColorScheme>,
) {
    world.insert_resource(SystemColorScheme(system_scheme));
    match source {
        ThemeSource::Theme(theme) => {
            let desired = Some(theme.color_scheme());
            world.insert_resource(ThemeBinding::Fixed);
            world.insert_resource(theme);
            queue_window_theme(world, desired);
        }
        ThemeSource::Id(id) => {
            let theme = world
                .resource::<ThemeCatalog>()
                .and_then(|catalog| catalog.get(&id))
                .cloned()
                .unwrap_or_else(|| {
                    crate::warn!(
                        target: "mirui::theme",
                        "initial theme id '{}' not found in ThemeCatalog; falling back to dark",
                        id.as_str()
                    );
                    Theme::dark()
                });
            let desired = Some(theme.color_scheme());
            world.insert_resource(ThemeBinding::Fixed);
            world.insert_resource(theme);
            queue_window_theme(world, desired);
        }
        ThemeSource::System { dark, light } => {
            let target = match system_scheme {
                Some(ColorScheme::Light) => &light,
                Some(ColorScheme::Dark) | None => &dark,
            };
            let theme = world
                .resource::<ThemeCatalog>()
                .and_then(|catalog| catalog.get(target))
                .cloned()
                .unwrap_or_else(|| match system_scheme {
                    Some(ColorScheme::Light) => Theme::light(),
                    Some(ColorScheme::Dark) | None => Theme::dark(),
                });
            world.insert_resource(ThemeBinding::System { dark, light });
            world.insert_resource(theme);
            queue_window_theme(world, None);
        }
    }
}

pub(crate) fn on_system_color_scheme_changed(world: &mut World, scheme: ColorScheme) -> bool {
    let prev = system_color_scheme(world);
    if prev == Some(scheme) {
        return false;
    }
    world.insert_resource(SystemColorScheme(Some(scheme)));
    let target_id = match world.resource::<ThemeBinding>() {
        Some(ThemeBinding::System { dark, light }) => match scheme {
            ColorScheme::Light => light.clone(),
            ColorScheme::Dark => dark.clone(),
        },
        _ => return false,
    };
    let next_theme = world
        .resource::<ThemeCatalog>()
        .and_then(|catalog| catalog.get(&target_id))
        .cloned();
    let Some(next_theme) = next_theme else {
        return false;
    };
    if world
        .resource::<Theme>()
        .is_some_and(|current| current.id() == next_theme.id())
    {
        return false;
    }
    world.insert_resource(next_theme);
    super::layers::AppLayers::mark_all_dirty(world);
    true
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
    match source.into() {
        ThemeSource::Theme(theme) => {
            let desired = Some(theme.color_scheme());
            register(world, theme.clone());
            world.insert_resource(ThemeBinding::Fixed);
            world.insert_resource(theme);
            queue_window_theme(world, desired);
        }
        ThemeSource::Id(id) => {
            let theme = world
                .resource::<ThemeCatalog>()
                .and_then(|catalog| catalog.get(&id))
                .cloned()
                .ok_or(ThemeError::NotFound(id))?;
            let desired = Some(theme.color_scheme());
            world.insert_resource(ThemeBinding::Fixed);
            world.insert_resource(theme);
            queue_window_theme(world, desired);
        }
        ThemeSource::System { dark, light } => {
            let (dark_found, light_found) = world
                .resource::<ThemeCatalog>()
                .map_or((false, false), |catalog| {
                    (catalog.get(&dark).is_some(), catalog.get(&light).is_some())
                });
            if !dark_found {
                return Err(ThemeError::NotFound(dark));
            }
            if !light_found {
                return Err(ThemeError::NotFound(light));
            }
            let target = match system_color_scheme(world) {
                Some(ColorScheme::Light) => &light,
                Some(ColorScheme::Dark) | None => &dark,
            };
            let theme = world
                .resource::<ThemeCatalog>()
                .and_then(|catalog| catalog.get(target))
                .cloned()
                .expect("validated system theme pair exists in ThemeCatalog");
            world.insert_resource(ThemeBinding::System { dark, light });
            world.insert_resource(theme);
            queue_window_theme(world, None);
        }
    }
    super::layers::AppLayers::mark_all_dirty(world);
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
    let registered_id = theme.id().clone();
    let previous = world
        .resource_mut::<ThemeCatalog>()
        .expect("ThemeCatalog was just inserted")
        .insert(theme);
    let pending_system_target = world.resource::<ThemeBinding>().and_then(|binding| {
        if let ThemeBinding::System { dark, light } = binding {
            match system_color_scheme(world) {
                Some(ColorScheme::Light) => Some(light.clone()),
                Some(ColorScheme::Dark) | None => Some(dark.clone()),
            }
        } else {
            None
        }
    });
    if let Some(target) = pending_system_target
        && target == registered_id
        && world
            .resource::<Theme>()
            .is_none_or(|current| current.id() != &target)
        && let Some(resolved) = world
            .resource::<ThemeCatalog>()
            .and_then(|catalog| catalog.get(&target))
            .cloned()
    {
        world.insert_resource(resolved);
        super::layers::AppLayers::mark_all_dirty(world);
    }
    previous
}

pub(crate) fn edit(world: &mut World, update: impl FnOnce(&mut Theme)) -> bool {
    let Some(theme) = world.resource_mut::<Theme>() else {
        return false;
    };
    update(theme);
    let snapshot = theme.clone();
    let scheme = snapshot.color_scheme();
    register(world, snapshot);
    if !matches!(
        world.resource::<ThemeBinding>(),
        Some(ThemeBinding::System { .. })
    ) {
        queue_window_theme(world, Some(scheme));
    }
    super::layers::AppLayers::mark_all_dirty(world);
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
        let Some(index) = catalog
            .as_slice()
            .iter()
            .position(|theme| theme.id() == &id)
        else {
            return Err(ThemeError::NotFound(id));
        };
        let theme = &mut catalog.ensure_mutable()[index];
        update(theme);
        theme.clone()
    };
    if world
        .resource::<Theme>()
        .is_some_and(|theme| theme.id() == &id)
    {
        let scheme = snapshot.color_scheme();
        world.insert_resource(snapshot);
        if !matches!(
            world.resource::<ThemeBinding>(),
            Some(ThemeBinding::System { .. })
        ) {
            queue_window_theme(world, Some(scheme));
        }
        super::layers::AppLayers::mark_all_dirty(world);
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/ui/theme.rs"]
mod tests;

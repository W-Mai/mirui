use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use core::num::NonZeroUsize;
use core::ops::{BitOr, BitOrAssign, Range};

use crate::core::i18n::{I18n, Locale, Localized, Phrase};
use crate::ecs::{Entity, World};
use crate::render::command::DrawCommand;
use crate::render::font::ResolvedFontStack;
use crate::render::{GlyphStyle, GlyphUnderline, UnderlineStyle};
use crate::text::baseline::PlacementKey;
use crate::types::{Fixed, Fixed64, Point, Rect, Transform, Transform3D};
use crate::ui::theme::{Theme, ThemedColor, WidgetState};
use crate::ui::view::PaintCtx;

pub use textflow::shaping::FontFeature;

#[mirui::native]
pub const MAX_FONT_FEATURES: usize = 8;

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TextWrap {
    NoWrap,
    #[default]
    Word,
    Grapheme,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TextAlign {
    #[default]
    Start,
    Center,
    End,
    Justify,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TextVerticalAlign {
    #[default]
    Start,
    Center,
    End,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TextOverflow {
    #[default]
    Clip,
    Ellipsis,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TextDirection {
    #[default]
    Auto,
    LeftToRight,
    RightToLeft,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum ShapingPolicy {
    #[default]
    Auto,
    Required,
    Simple,
}

/// Paragraph tab-stop unit (UI layer; converted to `textflow::TabStops` during layout).
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TabSize {
    #[default]
    None,
    /// Uniform stops every `n` space-widths (works identically on 16px GUI monospace AND 1x1 TUI).
    Spaces(core::num::NonZeroU8),
    /// Uniform stops every `Fixed` logical units.
    Px(Fixed),
}

#[mirui::native]
impl TabSize {
    /// Uniform tab stops every `count` space-widths (`0` yields [`TabSize::None`]).
    #[must_use]
    pub const fn spaces(count: u8) -> Self {
        match core::num::NonZeroU8::new(count) {
            Some(n) => Self::Spaces(n),
            None => Self::None,
        }
    }

    /// Uniform tab stops every `width` logical units (`<= 0` yields [`TabSize::None`]).
    #[must_use]
    pub const fn px(width: i32) -> Self {
        if width <= 0 {
            Self::None
        } else {
            Self::Px(Fixed::from_int(width))
        }
    }

    pub(crate) fn resolve(self, space_advance: Fixed) -> textflow::TabStops {
        match self {
            Self::None => textflow::TabStops::None,
            Self::Spaces(count) => {
                let step = crate::types::fixed::to_textflow(space_advance)
                    .max(0)
                    .saturating_mul(i32::from(count.get()));
                textflow::TabStops::uniform(step as usize)
            }
            Self::Px(width) => {
                let step = crate::types::fixed::to_textflow(width);
                if step > 0 {
                    textflow::TabStops::uniform(step as usize)
                } else {
                    textflow::TabStops::None
                }
            }
        }
    }
}

#[mirui::native(opaque)]
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct LanguageTag(Box<Cow<'static, str>>);

#[mirui::native]
impl LanguageTag {
    pub fn parse(tag: impl Into<Cow<'static, str>>) -> Result<Self, LanguageTagError> {
        let tag = tag.into();
        validate_language_tag(&tag)?;
        Ok(Self(Box::new(tag)))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_ref()
    }
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LanguageTagError {
    Empty,
    EmptySubtag,
    InvalidByte { index: usize },
}

fn validate_language_tag(tag: &str) -> Result<(), LanguageTagError> {
    if tag.is_empty() {
        return Err(LanguageTagError::Empty);
    }
    let bytes = tag.as_bytes();
    if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
        return Err(LanguageTagError::EmptySubtag);
    }
    for (index, byte) in bytes.iter().copied().enumerate() {
        if byte == b'-' {
            if bytes[index - 1] == b'-' {
                return Err(LanguageTagError::EmptySubtag);
            }
        } else if !byte.is_ascii_alphanumeric() {
            return Err(LanguageTagError::InvalidByte { index });
        }
    }
    Ok(())
}

#[mirui::native(opaque)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FontFeatures(Option<Box<Cow<'static, [FontFeature]>>>);

#[mirui::native]
impl FontFeatures {
    pub const fn new() -> Self {
        Self(None)
    }

    pub fn borrowed(features: &'static [FontFeature]) -> Result<Self, FontFeatureCapacityError> {
        Self::validate(features.len())?;
        Ok(if features.is_empty() {
            Self(None)
        } else {
            Self(Some(Box::new(Cow::Borrowed(features))))
        })
    }

    pub fn owned(features: Vec<FontFeature>) -> Result<Self, FontFeatureCapacityError> {
        Self::validate(features.len())?;
        Ok(if features.is_empty() {
            Self(None)
        } else {
            Self(Some(Box::new(Cow::Owned(features))))
        })
    }

    #[native(skip)]
    pub fn as_slice(&self) -> &[FontFeature] {
        self.0.as_deref().map_or(&[], |features| features.as_ref())
    }

    pub fn is_borrowed(&self) -> bool {
        matches!(self.0.as_deref(), None | Some(Cow::Borrowed(_)))
    }

    fn validate(count: usize) -> Result<(), FontFeatureCapacityError> {
        if count > MAX_FONT_FEATURES {
            Err(FontFeatureCapacityError { count })
        } else {
            Ok(())
        }
    }
}

#[mirui::native]
impl Default for FontFeatures {
    fn default() -> Self {
        Self::new()
    }
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FontFeatureCapacityError {
    pub count: usize,
}

/// UI-layer underline specification (`ThemedColor` — theme-switch safe).
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextUnderline {
    pub style: UnderlineStyle,
    /// `None` inherits the text foreground color.
    pub color: Option<ThemedColor>,
}

const TEXT_BIT_BOLD: u8 = 1 << 0;
const TEXT_BIT_ITALIC: u8 = 1 << 1;
const TEXT_BIT_DIM: u8 = 1 << 2;
const TEXT_BIT_STRIKETHROUGH: u8 = 1 << 3;
const TEXT_VALID_BITS: u8 = TEXT_BIT_BOLD | TEXT_BIT_ITALIC | TEXT_BIT_DIM | TEXT_BIT_STRIKETHROUGH;

/// UI-layer text emphasis and decoration (`ThemedColor` — theme-switch safe).
///
/// Supports `TextStyle::BOLD | TextStyle::ITALIC` (`BitOr`) and fluent `const fn` combinators.
#[mirui::native(opaque(fields))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[must_use]
pub struct TextStyle {
    bits: u8,
    underline: Option<TextUnderline>,
}

#[mirui::native]
impl TextStyle {
    pub const PLAIN: Self = Self {
        bits: 0,
        underline: None,
    };
    pub const BOLD: Self = Self {
        bits: TEXT_BIT_BOLD,
        underline: None,
    };
    pub const ITALIC: Self = Self {
        bits: TEXT_BIT_ITALIC,
        underline: None,
    };
    pub const DIM: Self = Self {
        bits: TEXT_BIT_DIM,
        underline: None,
    };
    pub const STRIKETHROUGH: Self = Self {
        bits: TEXT_BIT_STRIKETHROUGH,
        underline: None,
    };

    #[inline]
    pub const fn bold(mut self) -> Self {
        self.bits |= TEXT_BIT_BOLD;
        self
    }

    #[inline]
    pub const fn italic(mut self) -> Self {
        self.bits |= TEXT_BIT_ITALIC;
        self
    }

    #[inline]
    pub const fn dim(mut self) -> Self {
        self.bits |= TEXT_BIT_DIM;
        self
    }

    #[inline]
    pub const fn strikethrough(mut self) -> Self {
        self.bits |= TEXT_BIT_STRIKETHROUGH;
        self
    }

    #[inline]
    pub const fn underline(mut self, style: UnderlineStyle) -> Self {
        self.underline = Some(TextUnderline { style, color: None });
        self
    }

    #[inline]
    pub const fn with_underline(mut self, underline: TextUnderline) -> Self {
        self.underline = Some(underline);
        self
    }

    #[inline]
    #[native(skip)]
    pub fn underline_colored(
        mut self,
        style: UnderlineStyle,
        color: impl Into<ThemedColor>,
    ) -> Self {
        self.underline = Some(TextUnderline {
            style,
            color: Some(color.into()),
        });
        self
    }

    #[inline]
    #[native(skip)]
    pub fn undercurl(self, color: impl Into<ThemedColor>) -> Self {
        self.underline_colored(UnderlineStyle::Curly, color)
    }

    #[inline]
    #[must_use]
    pub const fn is_plain(self) -> bool {
        self.bits == 0 && self.underline.is_none()
    }

    #[inline]
    #[must_use]
    pub const fn is_bold(self) -> bool {
        self.bits & TEXT_BIT_BOLD != 0
    }

    #[inline]
    #[must_use]
    pub const fn is_italic(self) -> bool {
        self.bits & TEXT_BIT_ITALIC != 0
    }

    #[inline]
    #[must_use]
    pub const fn is_dim(self) -> bool {
        self.bits & TEXT_BIT_DIM != 0
    }

    #[inline]
    #[must_use]
    pub const fn is_strikethrough(self) -> bool {
        self.bits & TEXT_BIT_STRIKETHROUGH != 0
    }

    #[inline]
    #[must_use]
    pub const fn underline_spec(self) -> Option<TextUnderline> {
        self.underline
    }

    #[inline]
    pub const fn merge(self, other: Self) -> Self {
        Self {
            bits: (self.bits | other.bits) & TEXT_VALID_BITS,
            underline: match other.underline {
                Some(ul) => Some(ul),
                None => self.underline,
            },
        }
    }

    #[inline]
    #[must_use]
    pub fn resolve(self, theme: &Theme) -> GlyphStyle {
        self.resolve_in(theme, WidgetState::Enabled)
    }

    #[inline]
    #[must_use]
    pub fn resolve_in(self, theme: &Theme, state: WidgetState) -> GlyphStyle {
        let underline = self.underline.map(|ul| GlyphUnderline {
            style: ul.style,
            color: ul.color.map(|c| c.resolve_in(theme, state)),
        });
        GlyphStyle::from_raw(self.bits, underline)
    }
}

impl BitOr for TextStyle {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        self.merge(rhs)
    }
}

impl BitOrAssign for TextStyle {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        *self = self.merge(rhs);
    }
}

/// Genuinely `Copy` styled byte-range overlay for rich prose and syntax-highlighted code lines.
#[mirui::native(opaque)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct TextSpan {
    start: usize,
    end: usize,
    pub color: Option<ThemedColor>,
    pub bg: Option<ThemedColor>,
    pub style: TextStyle,
}

impl TextSpan {
    #[inline]
    pub const fn new(range: Range<usize>) -> Self {
        Self {
            start: range.start,
            end: range.end,
            color: None,
            bg: None,
            style: TextStyle::PLAIN,
        }
    }

    #[inline]
    #[must_use]
    pub const fn range(self) -> Range<usize> {
        self.start..self.end
    }

    #[inline]
    pub fn color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.color = Some(color.into());
        self
    }

    #[inline]
    pub fn bg(mut self, color: impl Into<ThemedColor>) -> Self {
        self.bg = Some(color.into());
        self
    }

    #[inline]
    pub const fn text_style(mut self, style: TextStyle) -> Self {
        self.style = style;
        self
    }

    #[inline]
    pub const fn bold(mut self) -> Self {
        self.style = self.style.bold();
        self
    }

    #[inline]
    pub const fn italic(mut self) -> Self {
        self.style = self.style.italic();
        self
    }

    #[inline]
    pub const fn dim(mut self) -> Self {
        self.style = self.style.dim();
        self
    }

    #[inline]
    pub const fn strikethrough(mut self) -> Self {
        self.style = self.style.strikethrough();
        self
    }

    #[inline]
    pub const fn underline(mut self, style: UnderlineStyle) -> Self {
        self.style = self.style.underline(style);
        self
    }

    #[inline]
    pub const fn with_underline(mut self, underline: TextUnderline) -> Self {
        self.style = self.style.with_underline(underline);
        self
    }

    #[inline]
    pub fn undercurl(mut self, color: impl Into<ThemedColor>) -> Self {
        self.style = self.style.undercurl(color);
        self
    }
}

#[mirui::native(opaque(fields))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParagraphStyle {
    pub wrap: TextWrap,
    pub align: TextAlign,
    pub vertical_align: TextVerticalAlign,
    pub overflow: TextOverflow,
    pub max_lines: Option<u16>,
    pub line_height: Option<Fixed>,
    pub letter_spacing: Fixed,
    pub word_spacing: Fixed,
    pub tab_size: TabSize,
    pub text_style: TextStyle,
    pub direction: TextDirection,
    pub language: Option<LanguageTag>,
    pub shaping: ShapingPolicy,
    pub features: FontFeatures,
}

#[mirui::native]
impl Default for ParagraphStyle {
    fn default() -> Self {
        Self::new()
    }
}

#[mirui::native]
impl ParagraphStyle {
    /// Default multi-line paragraph style (`Word` wrap, start-aligned, `const`-evaluable).
    pub const fn new() -> Self {
        Self {
            wrap: TextWrap::Word,
            align: TextAlign::Start,
            vertical_align: TextVerticalAlign::Start,
            overflow: TextOverflow::Clip,
            max_lines: None,
            line_height: None,
            letter_spacing: Fixed::ZERO,
            word_spacing: Fixed::ZERO,
            tab_size: TabSize::None,
            text_style: TextStyle::PLAIN,
            direction: TextDirection::Auto,
            language: None,
            shaping: ShapingPolicy::Auto,
            features: FontFeatures::new(),
        }
    }

    /// A single-line paragraph centered within a control.
    pub const fn label() -> Self {
        Self::new()
            .with_wrap(TextWrap::NoWrap)
            .with_align(TextAlign::Center)
            .with_vertical_align(TextVerticalAlign::Center)
    }

    /// A single-line vertically centered label aligned to the start edge.
    pub const fn label_start() -> Self {
        Self::label().with_align(TextAlign::Start)
    }

    /// A single-line vertically centered label aligned to the end edge.
    pub const fn label_end() -> Self {
        Self::label().with_align(TextAlign::End)
    }

    pub const fn with_wrap(mut self, wrap: TextWrap) -> Self {
        self.wrap = wrap;
        self
    }

    pub const fn with_align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    pub const fn with_overflow(mut self, overflow: TextOverflow) -> Self {
        self.overflow = overflow;
        self
    }

    pub const fn with_max_lines(mut self, max_lines: u16) -> Self {
        self.max_lines = Some(max_lines);
        self
    }

    pub const fn with_direction(mut self, direction: TextDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Sets the distance between baselines in pixels, instead of the face's own
    /// line height.
    pub fn with_line_height(mut self, line_height: impl Into<Fixed>) -> Self {
        self.line_height = Some(line_height.into());
        self
    }

    pub const fn with_vertical_align(mut self, align: TextVerticalAlign) -> Self {
        self.vertical_align = align;
        self
    }

    pub const fn with_tab_size(mut self, tab_size: TabSize) -> Self {
        self.tab_size = tab_size;
        self
    }

    pub const fn with_text_style(mut self, text_style: TextStyle) -> Self {
        self.text_style = text_style;
        self
    }

    pub(crate) fn layout_request<'a>(
        &'a self,
        text: &'a str,
        metrics: crate::render::font::FontMetrics,
        space_advance: Fixed,
        width: Option<Fixed>,
    ) -> crate::text::layout::TextLayoutRequest<'a> {
        use textflow::bidi::BaseDirection;
        use textflow::layout::{Alignment, Overflow, TextSpacing, WrapMode};

        use crate::types::fixed::to_textflow;

        let direction = match self.direction {
            TextDirection::Auto => BaseDirection::Auto,
            TextDirection::LeftToRight => BaseDirection::LeftToRight,
            TextDirection::RightToLeft => BaseDirection::RightToLeft,
        };
        let max_width = match (self.wrap, width) {
            (TextWrap::NoWrap, _) | (_, None) => i32::MAX,
            (TextWrap::Word | TextWrap::Grapheme, Some(width)) => {
                to_textflow(width.max(Fixed::ZERO))
            }
        };
        let wrap = match self.wrap {
            TextWrap::NoWrap => WrapMode::NoWrap,
            TextWrap::Word => WrapMode::WordOrGrapheme,
            TextWrap::Grapheme => WrapMode::Grapheme,
        };
        let alignment = match self.align {
            TextAlign::Start => Alignment::Start,
            TextAlign::Center => Alignment::Center,
            TextAlign::End => Alignment::End,
            TextAlign::Justify => Alignment::Justify,
        };
        let overflow = match self.overflow {
            TextOverflow::Clip => Overflow::Clip,
            TextOverflow::Ellipsis => Overflow::Ellipsis,
        };
        let line_height = self.line_height.unwrap_or(metrics.line_height);
        let baseline = baseline_in_line(metrics, line_height);
        crate::text::layout::TextLayoutRequest {
            text,
            max_width,
            width: width.map(|width| to_textflow(width.max(Fixed::ZERO))),
            max_lines: self.max_lines.map(usize::from).unwrap_or(usize::MAX),
            line_height: to_textflow(line_height),
            baseline: to_textflow(baseline),
            direction,
            wrap,
            alignment,
            overflow,
            spacing: TextSpacing {
                letter: to_textflow(self.letter_spacing),
                word: to_textflow(self.word_spacing),
            },
            tab_stops: self.tab_size.resolve(space_advance),
            features: self.features.as_slice(),
            line_widths: None,
            shaping: self.shaping,
            language: self.language.as_ref().map(LanguageTag::as_str),
            needs_carets: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TextContent {
    Plain(Cow<'static, str>),
    Localized(Localized),
    /// Inline words in both languages, picked by the `I18n` locale.
    Phrase(Phrase),
}

impl TextContent {
    fn resolve<'a>(&'a self, i18n: Option<&'a I18n>) -> Cow<'a, str> {
        match self {
            Self::Plain(content) => Cow::Borrowed(content.as_ref()),
            Self::Localized(localized) => Cow::Borrowed(localized.resolve_or_key(i18n)),
            Self::Phrase(phrase) => {
                Cow::Borrowed(phrase.pick(i18n.map_or(Locale::EnUs, I18n::locale)))
            }
        }
    }

    fn is_localized(&self) -> bool {
        matches!(self, Self::Localized(_) | Self::Phrase(_))
    }
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextContentError {
    Uninitialized,
    Capacity { required: usize, capacity: usize },
    CapacityMismatch { declared: usize, provided: usize },
    Format,
    Localized,
    Unbounded,
    ReserveFailed { capacity: usize },
}

impl fmt::Display for TextContentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Uninitialized => formatter.write_str("bounded text has no initial value"),
            Self::Capacity { required, capacity } => {
                write!(
                    formatter,
                    "text requires {required} UTF-8 bytes, capacity is {capacity}"
                )
            }
            Self::CapacityMismatch { declared, provided } => write!(
                formatter,
                "text capacity is {declared} UTF-8 bytes, formatter uses {provided}"
            ),
            Self::Format => formatter.write_str("text formatting failed"),
            Self::Localized => formatter.write_str("localized content needs bounded formatting"),
            Self::Unbounded => formatter.write_str("text has no declared capacity"),
            Self::ReserveFailed { capacity } => {
                write!(
                    formatter,
                    "could not reserve {capacity} UTF-8 bytes for text"
                )
            }
        }
    }
}

pub(crate) struct BoundedTextBuffer<const N: usize> {
    bytes: [u8; N],
    len: usize,
    pub(crate) required: usize,
}

impl<const N: usize> BoundedTextBuffer<N> {
    fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
            required: 0,
        }
    }

    /// Formats `args` on the stack. Runs the `Display` impls, so a binding
    /// calls it before it borrows the World: they may read it themselves.
    pub(crate) fn format(args: fmt::Arguments<'_>) -> Result<Self, fmt::Error> {
        let mut buffer = Self::new();
        fmt::write(&mut buffer, args)?;
        Ok(buffer)
    }

    pub(crate) fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).expect("formatter wrote UTF-8")
    }
}

impl<const N: usize> fmt::Write for BoundedTextBuffer<N> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        self.required = self.required.saturating_add(value.len());
        if self.required <= N {
            self.bytes[self.len..self.required].copy_from_slice(value.as_bytes());
            self.len = self.required;
        }
        Ok(())
    }
}

/// Formats text into a caller-provided byte slice without heap allocation.
pub struct BoundedSliceWriter<'a> {
    bytes: &'a mut [u8],
    len: usize,
    required: usize,
}

impl<'a> BoundedSliceWriter<'a> {
    pub fn new(bytes: &'a mut [u8]) -> Self {
        Self {
            bytes,
            len: 0,
            required: 0,
        }
    }

    pub fn format(bytes: &'a mut [u8], args: fmt::Arguments<'_>) -> Result<Self, fmt::Error> {
        let mut writer = Self::new(bytes);
        fmt::write(&mut writer, args)?;
        Ok(writer)
    }

    pub fn required(&self) -> usize {
        self.required
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).expect("formatter wrote UTF-8")
    }
}

impl fmt::Write for BoundedSliceWriter<'_> {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        self.required = self.required.saturating_add(value.len());
        if self.required <= self.bytes.len() {
            self.bytes[self.len..self.required].copy_from_slice(value.as_bytes());
            self.len = self.required;
        }
        Ok(())
    }
}

#[mirui::native(opaque(owned), component)]
#[crate::component]
pub struct Text {
    content: TextContent,
    paragraph: ParagraphStyle,
    spans: Option<Box<Cow<'static, [TextSpan]>>>,
    // A zero-byte limit is valid. Store limit + 1 so the layout reference
    // and the optional limit together still occupy two words.
    capacity_plus_one: Option<NonZeroUsize>,
    pub(in crate::ui) layout: &'static crate::ui::render_system::TextLayoutOps,
    last_content_error: Option<TextContentError>,
    has_valid_content: bool,
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Text")
            .field("content", &self.content)
            .field("paragraph", &self.paragraph)
            .field("capacity", &self.capacity())
            .field("last_content_error", &self.last_content_error)
            .field("has_valid_content", &self.has_valid_content)
            .finish()
    }
}

impl Clone for Text {
    fn clone(&self) -> Self {
        let content = match (&self.content, self.capacity()) {
            (TextContent::Plain(value), Some(capacity)) => {
                let mut storage = String::with_capacity(capacity);
                storage.push_str(value);
                TextContent::Plain(Cow::Owned(storage))
            }
            _ => self.content.clone(),
        };
        Self {
            content,
            paragraph: self.paragraph.clone(),
            spans: self.spans.clone(),
            capacity_plus_one: self.capacity_plus_one,
            layout: self.layout,
            last_content_error: self.last_content_error,
            has_valid_content: self.has_valid_content,
        }
    }
}

#[mirui::native]
impl Text {
    /// `Text::new` for typed code: a plain text showing a copy of
    /// `content`.
    #[doc(hidden)]
    #[native(name = "new")]
    pub fn __new(content: &str) -> Self {
        Self::new(String::from(content))
    }

    /// `Text::label` for typed code.
    #[doc(hidden)]
    #[native(name = "label")]
    pub fn __label(content: &str) -> Self {
        Self::label(String::from(content))
    }

    #[native(skip)]
    pub fn new(content: impl Into<TextContent>) -> Self {
        Self {
            content: content.into(),
            paragraph: ParagraphStyle::default(),
            spans: None,
            capacity_plus_one: None,
            layout: &crate::ui::render_system::TEXT_LAYOUT,
            last_content_error: None,
            has_valid_content: true,
        }
    }

    pub fn new_bounded(capacity: usize) -> Result<Self, TextContentError> {
        let mut text = Self::new("").with_capacity(capacity)?;
        text.has_valid_content = false;
        text.last_content_error = Some(TextContentError::Uninitialized);
        Ok(text)
    }

    pub fn with_capacity(mut self, capacity: usize) -> Result<Self, TextContentError> {
        let already_bounded = self.capacity_plus_one.is_some();
        let TextContent::Plain(value) = &self.content else {
            return Err(TextContentError::Localized);
        };
        if value.len() > capacity {
            return Err(TextContentError::Capacity {
                required: value.len(),
                capacity,
            });
        }
        let limit = capacity
            .checked_add(1)
            .and_then(NonZeroUsize::new)
            .ok_or(TextContentError::ReserveFailed { capacity })?;
        let mut storage = String::new();
        storage
            .try_reserve_exact(capacity)
            .map_err(|_| TextContentError::ReserveFailed { capacity })?;
        storage.push_str(value);
        self.content = TextContent::Plain(Cow::Owned(storage));
        self.capacity_plus_one = Some(limit);
        if !already_bounded {
            self.last_content_error = None;
            self.has_valid_content = true;
        }
        Ok(self)
    }

    /// Creates a single-line label centered within its layout bounds.
    #[native(skip)]
    pub fn label(content: impl Into<TextContent>) -> Self {
        Self::new(content).with_paragraph(ParagraphStyle::label())
    }

    #[native(skip)]
    pub fn build(source: impl Into<Text>) -> TextBuilder {
        let text = source.into();
        let explicit = if text.paragraph == ParagraphStyle::default() {
            0
        } else {
            crate::ui::style::StyleField::paragraph.bit()
        };
        TextBuilder {
            text,
            style: None,
            path: None,
            explicit,
            style_binding: (),
            classes: (),
            properties: (),
            bindings: (),
        }
    }

    /// Borrow the current text, resolving localized keys with the supplied translation resource. Missing translations fall back to the key. Typed callbacks can pass their `res!(optional I18n)` parameter directly; plain content needs no translation resource.
    #[native(skip)]
    pub fn resolve<'a>(&'a self, i18n: Option<&'a I18n>) -> Cow<'a, str> {
        self.content.resolve(i18n)
    }

    pub fn is_localized(&self) -> bool {
        self.content.is_localized()
    }

    #[native(skip)]
    pub fn content(&self) -> &TextContent {
        &self.content
    }

    pub fn capacity(&self) -> Option<usize> {
        self.capacity_plus_one.map(|limit| limit.get() - 1)
    }

    pub fn last_content_error(&self) -> Option<TextContentError> {
        self.last_content_error
    }

    pub fn has_valid_content(&self) -> bool {
        self.has_valid_content
    }

    #[native(skip)]
    pub fn paragraph(&self) -> &ParagraphStyle {
        &self.paragraph
    }

    #[native(skip)]
    pub fn spans(&self) -> &[TextSpan] {
        self.spans.as_deref().map_or(&[], |spans| spans.as_ref())
    }

    #[native(skip)]
    pub fn set_spans(&mut self, spans: impl Into<Cow<'static, [TextSpan]>>) -> &mut Self {
        let _ = self.replace_spans(spans.into());
        self
    }

    #[native(skip)]
    pub fn with_spans(mut self, spans: impl Into<Cow<'static, [TextSpan]>>) -> Self {
        let _ = self.replace_spans(spans.into());
        self
    }

    #[native(skip)]
    pub fn with_text_style(mut self, style: TextStyle) -> Self {
        self.paragraph.text_style = style;
        self
    }

    pub(crate) fn replace_spans(&mut self, spans: Cow<'static, [TextSpan]>) -> bool {
        if self.spans() == spans.as_ref() {
            return false;
        }
        self.spans = if spans.is_empty() {
            None
        } else {
            Some(Box::new(spans))
        };
        true
    }

    #[native(skip)]
    pub fn set_content(&mut self, content: impl Into<TextContent>) -> &mut Self {
        self.try_set_content(content)
            .expect("text content exceeds its declared capacity");
        self
    }

    #[native(skip)]
    pub fn try_set_content(
        &mut self,
        content: impl Into<TextContent>,
    ) -> Result<bool, TextContentError> {
        let content = content.into();
        if let Some(capacity) = self.capacity() {
            let TextContent::Plain(value) = content else {
                return self.content_failure(TextContentError::Localized);
            };
            if value.len() > capacity {
                return self.content_failure(TextContentError::Capacity {
                    required: value.len(),
                    capacity,
                });
            }
            return Ok(self.commit_owned_content(value.as_ref()));
        }
        let changed = self.content != content;
        if changed {
            self.content = content;
        }
        self.last_content_error = None;
        self.has_valid_content = true;
        Ok(changed)
    }

    /// Update text content from a borrowed `&str`, writing directly into preallocated
    /// bounded storage without heap allocation when a capacity is declared.
    pub fn try_set_str(&mut self, value: &str) -> Result<bool, TextContentError> {
        if let Some(capacity) = self.capacity() {
            if value.len() > capacity {
                return self.content_failure(TextContentError::Capacity {
                    required: value.len(),
                    capacity,
                });
            }
            return Ok(self.commit_owned_content(value));
        }
        if let TextContent::Plain(current) = &self.content
            && current.as_ref() == value
        {
            self.last_content_error = None;
            self.has_valid_content = true;
            return Ok(false);
        }
        if matches!(self.content, TextContent::Plain(Cow::Owned(_))) {
            return Ok(self.commit_owned_content(value));
        }
        self.try_set_content(alloc::string::String::from(value))
    }

    #[native(skip)]
    pub fn try_set_bounded_slice(
        &mut self,
        formatted: Result<BoundedSliceWriter<'_>, fmt::Error>,
    ) -> Result<bool, TextContentError> {
        let Some(capacity) = self.capacity() else {
            return self.content_failure(TextContentError::Unbounded);
        };
        let Ok(writer) = formatted else {
            return self.content_failure(TextContentError::Format);
        };
        if writer.required() > capacity {
            return self.content_failure(TextContentError::Capacity {
                required: writer.required(),
                capacity,
            });
        }
        if writer.required() > writer.bytes.len() {
            return self.content_failure(TextContentError::Capacity {
                required: writer.required(),
                capacity: writer.bytes.len(),
            });
        }
        Ok(self.commit_owned_content(writer.as_str()))
    }

    #[native(skip)]
    pub fn try_set_bounded<const N: usize>(
        &mut self,
        args: fmt::Arguments<'_>,
    ) -> Result<bool, TextContentError> {
        self.try_set_formatted(BoundedTextBuffer::<N>::format(args))
    }

    /// Commit formatted text into bounded storage declared with `capacity`
    /// bytes: `formatted` is the text and the bytes formatting it required
    /// (more than the text holds when it overflowed a buffer of
    /// `capacity` bytes).
    pub(crate) fn try_set_bounded_str(
        &mut self,
        capacity: usize,
        formatted: Result<(&str, usize), fmt::Error>,
    ) -> Result<bool, TextContentError> {
        let Some(declared) = self.capacity() else {
            return self.content_failure(TextContentError::Unbounded);
        };
        if declared != capacity {
            return self.content_failure(TextContentError::CapacityMismatch {
                declared,
                provided: capacity,
            });
        }
        let Ok((value, required)) = formatted else {
            return self.content_failure(TextContentError::Format);
        };
        if required > capacity {
            return self.content_failure(TextContentError::Capacity { required, capacity });
        }
        Ok(self.commit_owned_content(value))
    }

    pub(crate) fn try_set_formatted<const N: usize>(
        &mut self,
        formatted: Result<BoundedTextBuffer<N>, fmt::Error>,
    ) -> Result<bool, TextContentError> {
        let formatted = formatted
            .as_ref()
            .map(|buffer| (buffer.as_str(), buffer.required))
            .map_err(|error| *error);
        self.try_set_bounded_str(N, formatted)
    }

    fn commit_owned_content(&mut self, value: &str) -> bool {
        let TextContent::Plain(Cow::Owned(current)) = &mut self.content else {
            unreachable!("text update requires owned content storage");
        };
        let changed = !self.has_valid_content || current != value;
        if changed {
            current.clear();
            current.push_str(value);
        }
        self.last_content_error = None;
        self.has_valid_content = true;
        changed
    }

    fn content_failure<T>(&mut self, error: TextContentError) -> Result<T, TextContentError> {
        self.last_content_error = Some(error);
        Err(error)
    }

    #[native(skip)]
    pub fn set_paragraph(&mut self, paragraph: ParagraphStyle) -> &mut Self {
        self.paragraph = paragraph;
        self
    }

    pub fn with_paragraph(mut self, paragraph: ParagraphStyle) -> Self {
        self.paragraph = paragraph;
        self
    }
}

impl From<&'static str> for TextContent {
    fn from(s: &'static str) -> Self {
        Self::Plain(Cow::Borrowed(s))
    }
}

impl From<String> for TextContent {
    fn from(s: String) -> Self {
        Self::Plain(Cow::Owned(s))
    }
}

impl From<Cow<'static, str>> for TextContent {
    fn from(c: Cow<'static, str>) -> Self {
        Self::Plain(c)
    }
}

impl From<Localized> for TextContent {
    fn from(loc: Localized) -> Self {
        Self::Localized(loc)
    }
}

impl From<Phrase> for TextContent {
    fn from(phrase: Phrase) -> Self {
        Self::Phrase(phrase)
    }
}

#[mirui::native]
impl From<Phrase> for Text {
    fn from(phrase: Phrase) -> Self {
        Self::new(phrase)
    }
}

impl From<TextContent> for Text {
    fn from(content: TextContent) -> Self {
        Self::new(content)
    }
}

impl From<&'static str> for Text {
    fn from(content: &'static str) -> Self {
        Self::new(content)
    }
}

impl From<String> for Text {
    fn from(content: String) -> Self {
        Self::new(content)
    }
}

impl From<Cow<'static, str>> for Text {
    fn from(content: Cow<'static, str>) -> Self {
        Self::new(content)
    }
}

#[mirui::native]
impl From<Localized> for Text {
    fn from(content: Localized) -> Self {
        Self::new(content)
    }
}

impl Default for Text {
    fn default() -> Self {
        Self::new("")
    }
}

pub struct TextBuilder<P = (), B = (), S = (), C = ()> {
    text: Text,
    style: Option<crate::ui::Style>,
    path: Option<crate::text::TextPath>,
    explicit: u64,
    style_binding: S,
    classes: C,
    properties: P,
    bindings: B,
}

impl<P, B, C> TextBuilder<P, B, (), C> {
    /// Supply one complete style or a composition of style presets.
    pub fn style<S: crate::ui::style::StyleInput<Text>>(
        self,
        style: S,
    ) -> TextBuilder<P, B, impl crate::__macro_support::PropertyBindings, C> {
        TextBuilder {
            style_binding: crate::ui::recipe::Inline::<Text, _>::new(style),
            text: self.text,
            style: self.style,
            path: self.path,
            explicit: self.explicit,
            classes: self.classes,
            properties: self.properties,
            bindings: self.bindings,
        }
    }
    /// Bind a style computed from reactive values.
    pub fn bind_style<S: crate::ui::style::StyleInput<Text>>(
        self,
        read: impl Fn() -> S + 'static,
    ) -> TextBuilder<P, B, impl crate::__macro_support::PropertyBindings, C> {
        TextBuilder {
            style_binding: crate::ui::style::StyleBinding::<Text, _>::new(read),
            text: self.text,
            style: self.style,
            path: self.path,
            explicit: self.explicit,
            classes: self.classes,
            properties: self.properties,
            bindings: self.bindings,
        }
    }
}
impl<P, B, R, C> TextBuilder<P, B, R, C> {
    pub fn paragraph(mut self, paragraph: ParagraphStyle) -> Self {
        self.text.paragraph = paragraph;
        assert!(
            self.explicit & crate::ui::style::StyleField::paragraph.bit() == 0,
            "duplicate direct style property"
        );
        self.explicit |= crate::ui::style::StyleField::paragraph.bit();
        self
    }

    pub fn text_style(mut self, style: TextStyle) -> Self {
        self.text.paragraph.text_style = style;
        self
    }

    pub fn spans(mut self, spans: impl Into<Cow<'static, [TextSpan]>>) -> Self {
        self.text.set_spans(spans);
        self
    }

    pub fn path(mut self, path: impl Into<crate::text::TextPath>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn font(mut self, token: impl Into<crate::render::font::FontToken>) -> Self {
        self.style.get_or_insert_default().set_font_token(token);
        assert!(
            self.explicit & crate::ui::style::StyleField::font_stack.bit() == 0,
            "duplicate direct style property"
        );
        self.explicit |= crate::ui::style::StyleField::font_stack.bit();
        self
    }

    pub fn font_stack(mut self, stack: impl Into<crate::render::font::FontStack>) -> Self {
        self.style.get_or_insert_default().set_font_stack(stack);
        assert!(
            self.explicit & crate::ui::style::StyleField::font_stack.bit() == 0,
            "duplicate direct style property"
        );
        self.explicit |= crate::ui::style::StyleField::font_stack.bit();
        self
    }

    pub fn font_size(mut self, size: impl Into<crate::ui::FontSize>) -> Self {
        self.style.get_or_insert_default().set_font_size(size);
        assert!(
            self.explicit & crate::ui::style::StyleField::font_size.bit() == 0,
            "duplicate direct style property"
        );
        self.explicit |= crate::ui::style::StyleField::font_size.bit();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(
    TextBuilder,
    Text,
    [S, C],
    text,
    style,
    path,
    explicit,
    style_binding,
    classes
);

crate::ui::recipe::widget_builder_classes!(
    TextBuilder,
    text,
    style,
    path,
    explicit,
    style_binding,
    properties,
    bindings
);

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
    C: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for TextBuilder<P, B, S, C>
{
    type Properties = (C, S, P);
    type Events = B;

    fn insert(mut self, world: &mut World, entity: Entity) -> ((C, S, P), B) {
        crate::ui::view::insert_component(world, entity, self.text);
        if let Some(node) = world.get_mut::<crate::ui::Widget>(entity) {
            node.claim(self.explicit);
        }
        if let Some(style) = self.style {
            crate::ui::style::apply_direct(world, entity, style, self.explicit);
        }
        if let Some(path) = self.path {
            world.insert(entity, path);
        }
        if S::HAS_DYNAMIC_STYLE || C::HAS_CLASSES {
            let fields = self.explicit | self.properties.style_fields();
            self.style_binding.set_explicit_style(fields);
            self.classes.set_explicit_style(fields);
        }
        (
            (self.classes, self.style_binding, self.properties),
            self.bindings,
        )
    }
}

#[crate::view(component = Text, name = "Text", priority = 80, invalidation = Layout, attach = crate::text::path::attach_text_path::callback())]
#[allow(
    clippy::too_many_arguments,
    reason = "Each parameter declares an independent paint dependency."
)]
fn text_render(
    rows: query!(
        Text,
        optional crate::text::TextLayoutHandle,
        optional crate::text::TextPath,
        optional crate::ui::widgets::Button
    ),
    entity: entity!(),
    theme: res!(crate::ui::Theme),
    outputs: res!(optional crate::ui::Outputs<crate::text::TextGeometry>),
    manager: res!(optional crate::render::font::FontManager),
    paths: res!(optional crate::render::path::PathStore),
    paint: paint!(),
) {
    let Some((text, handle, path, button)) = rows.get(entity) else {
        return;
    };
    let Some(outputs) = outputs else {
        return;
    };
    let storage = outputs.storage();
    let state = paint.state();
    let typography = paint.typography();
    let color = match button.and_then(|button| button.pressed_text_color) {
        Some(pressed) if state == crate::ui::theme::WidgetState::Pressed => pressed.resolve(&theme),
        _ => typography.text_color.resolve_in(&theme, state),
    };
    let font_stack = typography.font_stack;
    let font_size = typography.font_size;
    let face_limit = storage.layouts.limits().fallback_faces;
    let Ok(Some(fonts)) =
        storage.resolve_font_stack(manager.as_deref(), font_stack, font_size, face_limit)
    else {
        return;
    };
    let Some(handle) = handle.copied() else {
        return;
    };
    let Some(layout) = storage.layouts.get(handle) else {
        return;
    };
    let base_style = text.paragraph().text_style;
    if let Some(path) = path.copied() {
        render_path_text(
            paint,
            entity,
            handle,
            path,
            paths.as_deref(),
            &storage,
            &layout,
            &fonts,
            color,
            base_style.resolve_in(&theme, state),
        );
        return;
    }
    let origin = linear_text_origin(
        text,
        paint.style(),
        paint.rect(),
        layout.measure(),
        fonts.metrics().line_height,
    );
    let transform = paint.transform();
    let clip = paint.text_clip();
    let spans = text.spans();
    if spans.is_empty() {
        draw_text_layout(
            paint,
            &layout,
            &fonts,
            TextPaint::new(origin, transform, &clip, color)
                .with_style(base_style.resolve_in(&theme, state)),
            text.capacity().map(|_| entity),
        );
    } else {
        let resolved_line_height = text
            .paragraph()
            .line_height
            .unwrap_or(fonts.metrics().line_height);
        draw_spanned_text_layout(
            paint,
            &layout,
            &fonts,
            TextPaint::new(origin, transform, &clip, color),
            base_style,
            spans,
            resolved_line_height,
            &theme,
            state,
        );
    }
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_path_text(
    paint: &mut PaintCtx<'_>,
    entity: Entity,
    handle: crate::text::TextLayoutHandle,
    path: crate::text::TextPath,
    paths: Option<&crate::render::path::PathStore>,
    storage: &crate::text::geometry::TextGeometryStorage,
    layout: &crate::text::TextLayout<'_>,
    fonts: &ResolvedFontStack,
    color: crate::types::Color,
    style: GlyphStyle,
) {
    let Some(paths) = paths else {
        return;
    };
    let Ok(revision) = paths.revision(path.path()) else {
        paint.fail(crate::render::RenderError::InvalidGeometry);
        return;
    };
    let key = PlacementKey::new(
        entity,
        handle,
        path,
        revision,
        crate::text::baseline::DEFAULT_TOLERANCE,
    );
    let rect = paint.rect();
    let transform = paint.transform();
    let clip = paint.clip();
    let result = storage.paths.glyph_frames(key, |frames| {
        draw_posed_text_layout(
            paint,
            layout,
            frames,
            fonts,
            TextPaint::new(
                Point {
                    x: rect.x,
                    y: rect.y,
                },
                transform,
                &clip,
                color,
            )
            .with_style(style),
        )
    });
    if result.is_none() {
        paint.fail(crate::render::RenderError::InvalidGeometry);
    }
}

fn linear_text_origin(
    text: &Text,
    style: &crate::ui::Style,
    rect: Rect,
    measure: crate::text::TextMeasure,
    line_height: Fixed,
) -> Point {
    let content = linear_text_content_rect(style, rect, line_height);
    let offset = vertical_offset(text.paragraph().vertical_align, content.h, measure.height);
    Point::new(content.x, content.y + offset)
}

pub(in crate::ui) fn linear_text_content_rect(
    style: &crate::ui::Style,
    rect: Rect,
    line_height: Fixed,
) -> Rect {
    let bw = style.border_inset();
    let padding = style.layout.padding;
    let lh = line_height.max(Fixed::ONE);
    let left = padding
        .left
        .resolve_em(lh)
        .resolve(rect.w)
        .unwrap_or(Fixed::ZERO)
        + bw;
    let right = padding
        .right
        .resolve_em(lh)
        .resolve(rect.w)
        .unwrap_or(Fixed::ZERO)
        + bw;
    let top = padding
        .top
        .resolve_em(lh)
        .resolve(rect.h)
        .unwrap_or(Fixed::ZERO)
        + bw;
    let bottom = padding
        .bottom
        .resolve_em(lh)
        .resolve(rect.h)
        .unwrap_or(Fixed::ZERO)
        + bw;
    Rect {
        x: rect.x + left,
        y: rect.y + top,
        w: (rect.w - left - right).max(Fixed::ZERO),
        h: (rect.h - top - bottom).max(Fixed::ZERO),
    }
}

pub(in crate::ui) fn padded_text_intrinsic_size(
    style: &crate::ui::Style,
    measure: crate::text::TextMeasure,
    line_height: Fixed,
) -> (Fixed, Fixed) {
    let bw2 = style.border_inset() * Fixed::from_int(2);
    let padding = style.layout.padding;
    let lh = line_height.max(Fixed::ONE);
    (
        padded_intrinsic_axis(measure.width, padding.left, padding.right, bw2, lh),
        padded_intrinsic_axis(measure.height, padding.top, padding.bottom, bw2, lh),
    )
}

fn padded_intrinsic_axis(
    content: Fixed,
    before: crate::types::Dimension,
    after: crate::types::Dimension,
    border_both: Fixed,
    line_height: Fixed,
) -> Fixed {
    use crate::types::Dimension;

    let mut fixed = border_both;
    let mut percent = Fixed::ZERO;
    for value in [before, after] {
        match value {
            Dimension::Px(value) => fixed += value,
            Dimension::Em(em) => fixed += em * line_height,
            Dimension::Percent(value) => percent += value,
            Dimension::Auto | Dimension::Content => {}
        }
    }
    let base = (content + fixed).max(Fixed::ZERO);
    let hundred = Fixed::from_int(100);
    let remaining = hundred - percent;
    if remaining > Fixed::ZERO {
        (base * hundred / remaining).max(Fixed::ZERO)
    } else {
        base
    }
}

fn draw_posed_text_layout(
    paint_ctx: &mut PaintCtx<'_>,
    layout: &crate::text::TextLayout<'_>,
    frames: &[textflow::placement::GlyphFrame],
    fonts: &ResolvedFontStack,
    text_paint: TextPaint<'_>,
) {
    for_each_posed_run(layout, frames, fonts, |font, glyphs| {
        if paint_ctx.error().is_some() {
            return;
        }
        paint_ctx.draw_clipped(
            &DrawCommand::PosedGlyphRun {
                pos: text_paint.origin,
                transform: text_paint.transform,
                glyphs,
                font,
                color: text_paint.color,
                style: text_paint.style,
                opa: 255,
            },
            *text_paint.clip,
        );
    });
}

fn for_each_posed_run(
    layout: &crate::text::TextLayout<'_>,
    frames: &[textflow::placement::GlyphFrame],
    fonts: &ResolvedFontStack,
    mut visit: impl FnMut(&crate::render::font::Font, crate::render::PosedGlyphs<'_>),
) {
    let mut fonts = fonts.for_paint();
    for line in layout.lines() {
        let Some(runs) = layout.runs_for(*line) else {
            continue;
        };
        for run in runs {
            let Some(font) = fonts.font(run.font_id()) else {
                continue;
            };
            let range = run.glyphs();
            let range = range.start as usize..range.end as usize;
            let Some(glyphs) = layout.glyphs().get(range.clone()) else {
                continue;
            };
            let Some(frames) = frames.get(range) else {
                continue;
            };
            let Some(glyphs) = crate::render::PosedGlyphs::new(glyphs, frames) else {
                continue;
            };
            visit(font, glyphs);
        }
    }
}

fn label_fonts(
    world: &World,
    entity: Entity,
    style: &crate::ui::Style,
    storage: &crate::text::geometry::TextGeometryStorage,
) -> Option<ResolvedFontStack> {
    let typography = crate::ui::Typography::inherited(world, entity, style);
    storage
        .resolve_font_stack(
            world.resource::<crate::render::font::FontManager>(),
            typography.font_stack,
            typography.font_size,
            storage.layouts.limits().fallback_faces,
        )
        .ok()?
}

fn text_measurement(
    world: &World,
    entity: Entity,
    rect: Rect,
    scale: Fixed,
    _source: &dyn Fn(Entity) -> Option<crate::ui::view::SourceGeometry>,
) -> Option<crate::ui::view::PaintMeasurement> {
    use crate::types::Dimension::{Auto, Content};
    use crate::ui::{dirty::PaintCoverage, view::PaintMeasurement};

    // Path placement has its own transformed ink bounds.
    if world.has::<crate::text::TextPath>(entity) || scale <= Fixed::ZERO {
        return None;
    }
    let style = world.get::<crate::ui::Style>(entity)?;
    let free_x = matches!(style.layout.width, Auto | Content);
    let free_y = matches!(style.layout.height, Auto | Content);
    let mut bounds = rect;
    if free_x || free_y {
        let text = world.get::<Text>(entity)?;
        let handle = *world.get::<crate::text::TextLayoutHandle>(entity)?;
        let outputs = world.resource::<crate::ui::Outputs<crate::text::TextGeometry>>()?;
        let storage = outputs.storage();
        let (measure, ink) = storage.layouts.raster_ink(handle, scale, |layout| {
            let fonts = label_fonts(world, entity, style, &storage)?;
            Some(
                linear_runs(layout)
                    .filter_map(|run| {
                        fonts.raster_run_ink(run.face, run.baseline, run.glyphs, scale)
                    })
                    .reduce(|a, b| a.union(&b))
                    .unwrap_or(Rect::ZERO),
            )
        })?;
        if ink.w > Fixed::ZERO && ink.h > Fixed::ZERO {
            let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
            let origin = linear_text_origin(text, style, rect, measure, lh);
            // Explicit dimensions clip the corresponding axis.
            if free_x {
                bounds.x = origin.x + ink.x / scale;
                bounds.w = ink.w / scale;
            }
            if free_y {
                bounds.y = origin.y + ink.y / scale;
                bounds.h = ink.h / scale;
            }
            bounds = rect.union(&bounds);
        }
    }
    Some(PaintMeasurement {
        coverage: PaintCoverage::solid(bounds),
        workspace: None,
    })
}

pub(in crate::ui) fn path_text_ink_bounds(
    world: &World,
    entity: Entity,
    rect: Rect,
    transform: Transform,
    output_scale: Fixed,
) -> Option<Rect> {
    let text_path = world.get::<crate::text::TextPath>(entity).copied()?;
    let paths = world.resource::<crate::render::path::PathStore>()?;
    let style = world.get::<crate::ui::Style>(entity)?;
    let outputs = world.resource::<crate::ui::Outputs<crate::text::TextGeometry>>()?;
    let storage = outputs.storage();
    let fonts = label_fonts(world, entity, style, &storage)?;
    let handle = world
        .get::<crate::text::TextLayoutHandle>(entity)
        .copied()?;
    let layout = storage.layouts.get(handle)?;
    let key = PlacementKey::new(
        entity,
        handle,
        text_path,
        paths.revision(text_path.path()).ok()?,
        crate::text::baseline::DEFAULT_TOLERANCE,
    );
    storage
        .paths
        .glyph_frames(key, |frames| {
            let mut bounds: Option<Rect> = None;
            for_each_posed_run(&layout, frames, &fonts, |font, glyphs| {
                if let Some(run_bounds) = glyphs.ink_bounds(
                    font,
                    Point {
                        x: rect.x,
                        y: rect.y,
                    },
                    transform,
                    output_scale,
                ) {
                    bounds = Some(match bounds {
                        Some(current) => current.union(&run_bounds),
                        None => run_bounds,
                    });
                }
            });
            bounds
        })
        .flatten()
}

/// The nearest visual caret returned by a path-text hit query.
#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PathCaretHit {
    index: usize,
    text_offset: u32,
    bidi_level: u8,
}

#[mirui::native]
impl PathCaretHit {
    pub const fn index(self) -> usize {
        self.index
    }

    pub const fn text_offset(self) -> u32 {
        self.text_offset
    }

    pub const fn bidi_level(self) -> u8 {
        self.bidi_level
    }
}

/// One source-local caret segment on a path-text widget.
#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PathCaretGeometry {
    segment: [Point; 2],
    index: usize,
    text_offset: u32,
    bidi_level: u8,
}

#[mirui::native]
impl Default for PathCaretGeometry {
    fn default() -> Self {
        Self {
            segment: [Point::ZERO; 2],
            index: 0,
            text_offset: 0,
            bidi_level: 0,
        }
    }
}

#[mirui::native]
impl PathCaretGeometry {
    pub const fn segment(self) -> [Point; 2] {
        self.segment
    }

    pub const fn index(self) -> usize {
        self.index
    }

    pub const fn text_offset(self) -> u32 {
        self.text_offset
    }

    pub const fn bidi_level(self) -> u8 {
        self.bidi_level
    }
}

/// One source-local selection segment within a line and visual bidi run.
#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PathSelectionRibbon {
    quad: [Point; 4],
    text_start: u32,
    text_end: u32,
    bidi_level: u8,
}

#[mirui::native]
impl Default for PathSelectionRibbon {
    fn default() -> Self {
        Self {
            quad: [Point {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            }; 4],
            text_start: 0,
            text_end: 0,
            bidi_level: 0,
        }
    }
}

#[mirui::native]
impl PathSelectionRibbon {
    pub const fn quad(self) -> [Point; 4] {
        self.quad
    }

    pub const fn text_range(self) -> Range<u32> {
        self.text_start..self.text_end
    }

    pub const fn bidi_level(self) -> u8 {
        self.bidi_level
    }
}

/// Failure to resolve or project path-text interaction geometry.
#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathTextGeometryError {
    /// Required retained layout or path data is unavailable.
    Unavailable,
    /// The geometry is singular or crosses the projective near plane.
    InvalidProjection,
    /// Caller-provided geometry storage is too small.
    InsufficientCapacity { required: usize, provided: usize },
}

impl crate::text::TextGeometryRead<'_> {
    /// Finds the nearest caret within `max_distance` of a projected point.
    pub fn hit_test(
        &self,
        point: Point,
        max_distance: Fixed,
    ) -> Result<Option<PathCaretHit>, PathTextGeometryError> {
        let limit = square_wide(Fixed64::from_fixed(max_distance.max(Fixed::ZERO)));
        self.with_path_carets(|layout, frames, metrics| {
            let mut nearest = None;
            for (index, (caret, frame)) in layout.carets().iter().zip(frames).enumerate() {
                let (start, end) = caret_segment(Rect::ZERO, self.transform(), *frame, metrics)
                    .ok_or(PathTextGeometryError::InvalidProjection)?;
                let distance = point_segment_distance_squared(point, start, end);
                if distance > limit
                    || nearest
                        .as_ref()
                        .is_some_and(|(_, best_distance)| distance >= *best_distance)
                {
                    continue;
                }
                nearest = Some((
                    PathCaretHit {
                        index,
                        text_offset: caret.text_offset,
                        bidi_level: caret.bidi_level,
                    },
                    distance,
                ));
            }
            Ok(nearest.map(|(hit, _)| hit))
        })
        .ok_or(PathTextGeometryError::Unavailable)?
    }

    /// Writes every source-local path caret segment into caller-provided storage.
    pub fn carets_into<'output>(
        &self,
        output: &'output mut [PathCaretGeometry],
    ) -> Result<&'output [PathCaretGeometry], PathTextGeometryError> {
        self.with_path_carets(|layout, frames, metrics| {
            let required = layout.carets().len();
            if output.len() < required {
                return Err(PathTextGeometryError::InsufficientCapacity {
                    required,
                    provided: output.len(),
                });
            }
            if frames.iter().any(|frame| {
                caret_segment(Rect::ZERO, Transform3D::IDENTITY, *frame, metrics).is_none()
            }) {
                return Err(PathTextGeometryError::InvalidProjection);
            }
            for (index, (slot, (caret, frame))) in output
                .iter_mut()
                .zip(layout.carets().iter().zip(frames))
                .enumerate()
            {
                *slot = PathCaretGeometry {
                    segment: caret_segment(Rect::ZERO, Transform3D::IDENTITY, *frame, metrics)
                        .expect("caret projection was preflighted")
                        .into(),
                    index,
                    text_offset: caret.text_offset,
                    bidi_level: caret.bidi_level,
                };
            }
            Ok(&output[..required])
        })
        .ok_or(PathTextGeometryError::Unavailable)?
    }

    /// Writes source-local path selection ribbons into caller-provided storage.
    pub fn selection_into<'output>(
        &self,
        selection: Range<u32>,
        output: &'output mut [PathSelectionRibbon],
    ) -> Result<&'output [PathSelectionRibbon], PathTextGeometryError> {
        self.with_path_carets(|layout, frames, metrics| {
            let required = selected_caret_pairs(layout, frames, selection.clone()).count();
            if output.len() < required {
                return Err(PathTextGeometryError::InsufficientCapacity {
                    required,
                    provided: output.len(),
                });
            }
            if selected_caret_pairs(layout, frames, selection.clone()).any(|pair| {
                selection_ribbon(Rect::ZERO, Transform3D::IDENTITY, metrics, pair).is_none()
            }) {
                return Err(PathTextGeometryError::InvalidProjection);
            }
            for (slot, pair) in output
                .iter_mut()
                .zip(selected_caret_pairs(layout, frames, selection))
            {
                *slot = selection_ribbon(Rect::ZERO, Transform3D::IDENTITY, metrics, pair)
                    .expect("selection projection was preflighted");
            }
            Ok(&output[..required])
        })
        .ok_or(PathTextGeometryError::Unavailable)?
    }
}

#[derive(Clone, Copy)]
struct SelectedCaretPair {
    start: textflow::shaping::CaretStop,
    start_frame: textflow::placement::CaretFrame,
    end: textflow::shaping::CaretStop,
    end_frame: textflow::placement::CaretFrame,
}

fn selected_caret_pairs<'a>(
    layout: &'a textflow::layout::ParagraphLayout<'a>,
    frames: &'a [textflow::placement::CaretFrame],
    selection: Range<u32>,
) -> impl Iterator<Item = SelectedCaretPair> + 'a {
    layout.lines().iter().flat_map(move |line| {
        let caret_range = line.carets();
        let carets = &layout.carets()[caret_range.start as usize..caret_range.end as usize];
        let frames = &frames[caret_range.start as usize..caret_range.end as usize];
        let run_range = line.runs();
        layout.runs()[run_range.start as usize..run_range.end as usize]
            .iter()
            .flat_map({
                let selection = selection.clone();
                move |run| {
                    carets.windows(2).zip(frames.windows(2)).filter_map({
                        let selection = selection.clone();
                        move |(carets, frames)| {
                            selected_pair(carets, run.text(), run.bidi_level(), &selection)
                                .then_some(SelectedCaretPair {
                                    start: carets[0],
                                    start_frame: frames[0],
                                    end: carets[1],
                                    end_frame: frames[1],
                                })
                        }
                    })
                }
            })
    })
}

pub(super) fn selected_pair(
    carets: &[textflow::shaping::CaretStop],
    run: textflow::shaping::TextRange,
    bidi_level: u8,
    selection: &Range<u32>,
) -> bool {
    let start = carets[0].text_offset.min(carets[1].text_offset);
    let end = carets[0].text_offset.max(carets[1].text_offset);
    start < end
        && start >= run.start
        && end <= run.end
        && start < selection.end
        && end > selection.start
        && carets[0].bidi_level == bidi_level
        && carets[1].bidi_level == bidi_level
}

fn selection_ribbon(
    rect: Rect,
    transform: Transform3D,
    metrics: crate::render::font::FontMetrics,
    pair: SelectedCaretPair,
) -> Option<PathSelectionRibbon> {
    let (start_top, start_bottom) = caret_segment(rect, transform, pair.start_frame, metrics)?;
    let (end_top, end_bottom) = caret_segment(rect, transform, pair.end_frame, metrics)?;
    Some(PathSelectionRibbon {
        quad: [start_top, end_top, end_bottom, start_bottom],
        text_start: pair.start.text_offset.min(pair.end.text_offset),
        text_end: pair.start.text_offset.max(pair.end.text_offset),
        bidi_level: pair.start.bidi_level,
    })
}

fn caret_segment(
    rect: Rect,
    transform: Transform3D,
    frame: textflow::placement::CaretFrame,
    metrics: crate::render::font::FontMetrics,
) -> Option<(Point, Point)> {
    let origin = Point {
        x: rect.x + crate::types::fixed::from_textflow(frame.local_origin.x),
        y: rect.y + crate::types::fixed::from_textflow(frame.local_origin.y),
    };
    let tangent = Point {
        x: crate::types::fixed::from_textflow(frame.unit_tangent.x),
        y: crate::types::fixed::from_textflow(frame.unit_tangent.y),
    };
    let normal = Point {
        x: Fixed::ZERO - tangent.y,
        y: tangent.x,
    };
    Some((
        transform.apply_point(Point {
            x: origin.x - normal.x * metrics.ascender,
            y: origin.y - normal.y * metrics.ascender,
        })?,
        transform.apply_point(Point {
            x: origin.x + normal.x * (metrics.line_height - metrics.ascender),
            y: origin.y + normal.y * (metrics.line_height - metrics.ascender),
        })?,
    ))
}

fn square_wide(value: Fixed64) -> Fixed64 {
    value.mul_wide(value)
}

fn point_segment_distance_squared(point: Point, start: Point, end: Point) -> Fixed64 {
    let ax = Fixed64::from_fixed(start.x);
    let ay = Fixed64::from_fixed(start.y);
    let vx = Fixed64::from_fixed(end.x) - ax;
    let vy = Fixed64::from_fixed(end.y) - ay;
    let wx = Fixed64::from_fixed(point.x) - ax;
    let wy = Fixed64::from_fixed(point.y) - ay;
    let length_squared = square_wide(vx) + square_wide(vy);
    if length_squared.is_zero() {
        return square_wide(wx) + square_wide(wy);
    }
    let projection = wx.mul_wide(vx) + wy.mul_wide(vy);
    if !projection.is_positive() {
        return square_wide(wx) + square_wide(wy);
    }
    if projection >= length_squared {
        let dx = wx - vx;
        let dy = wy - vy;
        return square_wide(dx) + square_wide(dy);
    }
    let cross = wx.mul_wide(vy) - wy.mul_wide(vx);
    square_wide(cross).div_wide(length_squared)
}

/// Baseline offset from the top of a line box of height `line_height`,
/// distributing `(line_height - (ascender - descender)) / 2` half-leading
/// symmetrically above and below the font's ascender..descender extent.
#[inline]
pub(crate) fn baseline_in_line(
    metrics: crate::render::font::FontMetrics,
    line_height: Fixed,
) -> Fixed {
    let glyph_height = metrics.ascender - metrics.descender;
    let half_leading = (line_height - glyph_height) / Fixed::from_int(2);
    metrics.ascender + half_leading
}

pub(in crate::ui) fn vertical_offset(
    align: TextVerticalAlign,
    box_height: Fixed,
    text_height: Fixed,
) -> Fixed {
    let free_height = (box_height - text_height).max(Fixed::ZERO);
    match align {
        TextVerticalAlign::Start => Fixed::ZERO,
        TextVerticalAlign::Center => free_height / Fixed::from_int(2),
        TextVerticalAlign::End => free_height,
    }
}

pub(super) struct TextPaint<'a> {
    origin: Point,
    transform: Transform,
    clip: &'a Rect,
    color: crate::types::Color,
    style: GlyphStyle,
}

impl<'a> TextPaint<'a> {
    pub(super) const fn new(
        origin: Point,
        transform: Transform,
        clip: &'a Rect,
        color: crate::types::Color,
    ) -> Self {
        Self {
            origin,
            transform,
            clip,
            color,
            style: GlyphStyle::PLAIN,
        }
    }

    pub(super) const fn with_style(mut self, style: GlyphStyle) -> Self {
        self.style = style;
        self
    }
}

struct LinearRun<'a> {
    index: usize,
    face: crate::render::font::FontFaceId,
    baseline: Point,
    glyphs: &'a [textflow::shaping::PositionedGlyph],
}

fn linear_runs<'a>(layout: &'a crate::text::TextLayout<'_>) -> impl Iterator<Item = LinearRun<'a>> {
    layout
        .runs()
        .iter()
        .enumerate()
        .filter_map(move |(index, run)| {
            let glyphs = layout.glyphs_for(*run)?;
            let baseline = glyphs.first()?.origin;
            Some(LinearRun {
                index,
                face: run.font_id(),
                baseline: Point {
                    x: crate::types::fixed::from_textflow(baseline.x),
                    y: crate::types::fixed::from_textflow(baseline.y),
                },
                glyphs,
            })
        })
}

pub(super) fn draw_text_layout(
    paint_ctx: &mut PaintCtx<'_>,
    layout: &crate::text::TextLayout<'_>,
    fonts: &ResolvedFontStack,
    text_paint: TextPaint<'_>,
    text_entity: Option<Entity>,
) {
    let mut fonts = fonts.for_paint();
    for run in linear_runs(layout) {
        if paint_ctx.error().is_some() {
            return;
        }
        let Some(font) = fonts.font(run.face) else {
            continue;
        };
        let pos = font.line_origin_for_baseline(run.baseline);
        let command = DrawCommand::GlyphRun {
            pos: Point::new(text_paint.origin.x + pos.x, text_paint.origin.y + pos.y),
            transform: text_paint.transform,
            glyphs: run.glyphs,
            font,
            color: text_paint.color,
            style: text_paint.style,
            opa: 255,
        };
        if let Some(entity) = text_entity {
            paint_ctx.draw_text_run(
                &command,
                *text_paint.clip,
                crate::render::TextRunIdentity {
                    entity,
                    run_index: run.index,
                },
            );
        } else {
            paint_ctx.draw_clipped(&command, *text_paint.clip);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_spanned_text_layout(
    paint_ctx: &mut PaintCtx<'_>,
    layout: &crate::text::TextLayout<'_>,
    fonts: &ResolvedFontStack,
    text_paint: TextPaint<'_>,
    base_style: TextStyle,
    spans: &[TextSpan],
    line_height: Fixed,
    theme: &Theme,
    state: WidgetState,
) {
    let resolve_glyph =
        |cluster_start: usize| -> (crate::types::Color, Option<crate::types::Color>, GlyphStyle) {
            let mut fg = text_paint.color;
            let mut bg = None;
            let mut style = base_style;
            for span in spans {
                let range = span.range();
                if cluster_start >= range.start && cluster_start < range.end {
                    if let Some(color) = span.color {
                        fg = color.resolve_in(theme, state);
                    }
                    if let Some(color) = span.bg {
                        bg = Some(color.resolve_in(theme, state));
                    }
                    style = style.merge(span.style);
                }
            }
            (fg, bg, style.resolve_in(theme, state))
        };

    let is_affine_bg = !matches!(
        text_paint.transform.classify(),
        crate::types::TransformClass::Identity | crate::types::TransformClass::Translate
    );
    let primary_metrics = fonts.metrics();
    let line_baseline = baseline_in_line(primary_metrics, line_height);
    let mut fonts = fonts.for_paint();
    for run in linear_runs(layout) {
        if paint_ctx.error().is_some() {
            return;
        }
        let Some(font) = fonts.font(run.face) else {
            continue;
        };
        let glyphs = run.glyphs;
        let mut seg_start = 0usize;
        while seg_start < glyphs.len() {
            let key = resolve_glyph(glyphs[seg_start].cluster.start as usize);
            let mut seg_end = seg_start + 1;
            while seg_end < glyphs.len()
                && resolve_glyph(glyphs[seg_end].cluster.start as usize) == key
            {
                seg_end += 1;
            }
            let seg = &glyphs[seg_start..seg_end];
            let first = seg[0].origin;
            let baseline = Point {
                x: crate::types::fixed::from_textflow(first.x),
                y: crate::types::fixed::from_textflow(first.y),
            };
            let pos = font.line_origin_for_baseline(baseline);
            let draw_pos = Point::new(text_paint.origin.x + pos.x, text_paint.origin.y + pos.y);
            let (fg, bg, style) = key;
            if let Some(bg_color) = bg {
                let mut min_x = 0i32;
                let mut max_x = 0i32;
                for (idx, g) in seg.iter().enumerate() {
                    let x0 = g.origin.x.saturating_sub(first.x);
                    let x1 = x0.saturating_add(g.advance.x);
                    let lo = x0.min(x1);
                    let hi = x0.max(x1);
                    if idx == 0 {
                        min_x = lo;
                        max_x = hi;
                    } else {
                        min_x = min_x.min(lo);
                        max_x = max_x.max(hi);
                    }
                }
                let bg_w = crate::types::fixed::from_textflow(max_x.saturating_sub(min_x));
                if bg_w > Fixed::ZERO {
                    let bg_rect = Rect {
                        x: draw_pos.x + crate::types::fixed::from_textflow(min_x),
                        y: text_paint.origin.y + baseline.y - line_baseline,
                        w: bg_w,
                        h: line_height,
                    };
                    paint_ctx.draw_clipped(
                        &DrawCommand::Fill {
                            area: bg_rect,
                            transform: text_paint.transform,
                            quad: is_affine_bg.then(|| text_paint.transform.apply_rect(bg_rect)),
                            color: bg_color,
                            radius: Fixed::ZERO,
                            opa: 255,
                        },
                        *text_paint.clip,
                    );
                }
            }
            paint_ctx.draw_clipped(
                &DrawCommand::GlyphRun {
                    pos: draw_pos,
                    transform: text_paint.transform,
                    glyphs: seg,
                    font,
                    color: fg,
                    style,
                    opa: 255,
                },
                *text_paint.clip,
            );
            seg_start = seg_end;
        }
    }
}

/// Borrowed positioned glyphs for rendering without runtime shaping or layout storage.
#[crate::component]
#[derive(Clone, Copy, Debug)]
pub struct StaticGlyphRun {
    glyphs: &'static [textflow::shaping::PositionedGlyph],
}

impl StaticGlyphRun {
    pub const fn new(glyphs: &'static [textflow::shaping::PositionedGlyph]) -> Self {
        Self { glyphs }
    }

    pub const fn glyphs(&self) -> &'static [textflow::shaping::PositionedGlyph] {
        self.glyphs
    }

    pub(crate) fn measure(&self, line_height: Fixed) -> (Fixed, Fixed) {
        let Some(first) = self.glyphs.first() else {
            return (Fixed::ZERO, Fixed::ZERO);
        };
        let mut right = 0;
        let mut min_baseline = first.origin.y;
        let mut max_baseline = first.origin.y;
        for glyph in self.glyphs {
            right = right.max(
                glyph
                    .origin
                    .x
                    .saturating_add(glyph.offset.x)
                    .saturating_add(glyph.advance.x),
            );
            min_baseline = min_baseline.min(glyph.origin.y.saturating_add(glyph.offset.y));
            max_baseline = max_baseline.max(glyph.origin.y.saturating_add(glyph.offset.y));
        }
        (
            crate::types::fixed::from_textflow(right.max(0)),
            line_height
                + crate::types::fixed::from_textflow(max_baseline.saturating_sub(min_baseline)),
        )
    }
}

#[crate::view(
    component = StaticGlyphRun,
    name = "StaticGlyphRun",
    priority = 80,
    invalidation = Layout,
)]
fn static_glyph_run_render(
    run: component!(),
    fonts: res!(optional crate::render::font::FontManager),
    theme: res!(crate::ui::Theme),
    paint: paint!(),
) {
    let Some(first) = run.glyphs.first() else {
        return;
    };
    let Some(manager) = fonts else {
        return;
    };
    let typography = paint.typography();
    let font = manager.resolve(typography.font_stack.primary().cache_key());
    let mut font = font.as_ref().clone();
    font.size = font.ppem_for(typography.font_size);
    let metrics = font.metrics(font.size);
    let rect = paint.content_rect();
    paint.draw(&DrawCommand::GlyphRun {
        pos: Point {
            x: rect.x + crate::types::fixed::from_textflow(first.origin.x),
            y: rect.y + crate::types::fixed::from_textflow(first.origin.y) - metrics.ascender,
        },
        transform: paint.transform(),
        glyphs: run.glyphs,
        font: &font,
        color: typography.text_color.resolve_in(&theme, paint.state()),
        style: GlyphStyle::PLAIN,
        opa: 255,
    });
}

pub(crate) use text_render::declaration as view_declaration;
/// The text view measures the same glyph runs that it paints.
pub fn view() -> crate::ui::view::View {
    text_render::view().with_measurement(text_measurement)
}

pub(crate) use static_glyph_run_render::declaration as static_glyph_run_view_declaration;
pub use static_glyph_run_render::view as static_glyph_run_view;

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/text/tests.rs"]
mod tests;

//! Straight-RGBA color picker featuring a 2D Saturation/Value square, Hue slider,
//! optional Alpha slider, Hex/RGBA readout, and both inline & popover swatch modes.
//!
//! Operates directly on straight RGBA ([`Color`]) with zero premultiplied precision loss,
//! pure `no_std` HSV ↔ RGB & Hex helpers, and zero steady-state frame allocations.

use alloc::borrow::Cow;
use alloc::vec;

use crate::ecs::{Entity, World};
use crate::input::event::focus::Focusable;
use crate::input::event::gesture::Tap;
use crate::input::event::input::{
    KEY_BACKSPACE, KEY_ESCAPE, KEY_RETURN, Key, PhysicalKey, PointerButton, PointerCancel,
    PointerDown, PointerMove, PointerUp, TextCommitted,
};
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::render::paint::{GradientStop, GradientUnits, LinearGradient, Paint, SpreadMode};
use crate::render::path::Path;
use crate::render::raster::FillRule;
use crate::types::{Color, Dimension, Fixed, Point, Rect, Transform};
use crate::ui::layout::{LayoutStyle, Position};
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::widgets::popover::{
    DismissPolicy, Dismissed as PopoverDismissed, Placement, Popover,
};
use crate::ui::{Children, ComputedRect, HitTarget, InteractionFeedback, Parent, Style};

crate::input::event::contract::widget_events! {
    ColorPicker;
    Changed as "ColorPickerChanged" { color: Color, previous: Color },
    Opened as "ColorPickerOpened",
    Closed as "ColorPickerClosed",
}

// ---------------------------------------------------------------------------
// Pure no_std HSV <-> Straight RGB & Hex conversions
// ---------------------------------------------------------------------------

/// Straight HSVA color representation (`h` in `[0, 360)`, `s`/`v` in `[0, 1]`, `a` in `0..=255`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsva {
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub a: u8,
}

impl Hsva {
    pub const fn new(h: f32, s: f32, v: f32, a: u8) -> Self {
        Self { h, s, v, a }
    }
}

#[inline]
fn wrap_hue(h: f32) -> f32 {
    if !h.is_finite() {
        return 0.0;
    }
    let mut rem = h % 360.0;
    if rem < 0.0 {
        rem += 360.0;
    }
    if !(0.0..360.0).contains(&rem) || rem == 0.0 {
        0.0
    } else {
        rem
    }
}

#[inline]
fn clamp01_finite(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn f32_to_u8_rounded(v: f32) -> u8 {
    let clamped = clamp01_finite(v);
    let scaled = clamped * 255.0 + 0.5;
    if scaled >= 255.0 {
        255
    } else if scaled <= 0.0 {
        0
    } else {
        scaled as u8
    }
}

/// Convert straight 8-bit RGB channels to `(h, s, v)` where `h` is in `[0.0, 360.0)`,
/// `s` in `[0.0, 1.0]`, `v` in `[0.0, 1.0]`.
pub fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = f32::from(r) / 255.0;
    let gf = f32::from(g) / 255.0;
    let bf = f32::from(b) / 255.0;

    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;

    let v = max;
    let s = if max > 0.0 { delta / max } else { 0.0 };
    let h = if delta <= 0.0 {
        0.0
    } else if max == rf {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if max == gf {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    (wrap_hue(h), s.clamp(0.0, 1.0), v.clamp(0.0, 1.0))
}

/// Convert HSV (`h` in degrees, `s`/`v` in `[0.0, 1.0]`) to straight 8-bit RGB channels.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = wrap_hue(h);
    let s = clamp01_finite(s);
    let v = clamp01_finite(v);

    let c = v * s;
    let h_prime = h / 60.0;
    let sector = (h_prime as u32) % 6;
    let frac = h_prime - (sector as f32);
    let x = c * if sector % 2 == 0 { frac } else { 1.0 - frac };
    let m = v - c;

    let (r1, g1, b1) = match sector {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (
        f32_to_u8_rounded(r1 + m),
        f32_to_u8_rounded(g1 + m),
        f32_to_u8_rounded(b1 + m),
    )
}

/// Convert a straight RGBA [`Color`] into [`Hsva`].
pub fn color_to_hsva(c: Color) -> Hsva {
    let (h, s, v) = rgb_to_hsv(c.r, c.g, c.b);
    Hsva { h, s, v, a: c.a }
}

/// Convert [`Hsva`] back into straight RGBA [`Color`].
pub fn hsva_to_color(hsva: Hsva) -> Color {
    let (r, g, b) = hsv_to_rgb(hsva.h, hsva.s, hsva.v);
    Color::rgba(r, g, b, hsva.a)
}

#[inline]
fn hex_nibble(n: u8) -> u8 {
    match n & 0xF {
        0..=9 => b'0' + (n & 0xF),
        v => b'A' + (v - 10),
    }
}

#[inline]
fn parse_hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Error returned by [`ColorPicker::set_hex`] when a hex string is malformed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseHexError;

/// Format a straight RGBA [`Color`] into ASCII `#RRGGBB` or `#RRGGBBAA` bytes on the stack.
#[inline]
pub(crate) fn format_hex_bytes(color: Color, include_alpha: bool, out: &mut [u8; 9]) -> usize {
    out[0] = b'#';
    out[1] = hex_nibble(color.r >> 4);
    out[2] = hex_nibble(color.r);
    out[3] = hex_nibble(color.g >> 4);
    out[4] = hex_nibble(color.g);
    out[5] = hex_nibble(color.b >> 4);
    out[6] = hex_nibble(color.b);
    if include_alpha {
        out[7] = hex_nibble(color.a >> 4);
        out[8] = hex_nibble(color.a);
        9
    } else {
        7
    }
}

/// Format a straight RGBA [`Color`] into `#RRGGBB` or `#RRGGBBAA` on the stack (zero allocations).
pub fn format_hex(color: Color, include_alpha: bool, out: &mut [u8; 9]) -> &str {
    let len = format_hex_bytes(color, include_alpha, out);
    core::str::from_utf8(&out[..len]).unwrap_or("#000000")
}

/// Parse trimmed ASCII `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` bytes into straight RGBA [`Color`].
pub(crate) fn parse_hex_bytes(bytes: &[u8]) -> Option<Color> {
    let hex = match bytes {
        [b'#', rest @ ..] => rest,
        _ => bytes,
    };
    match hex.len() {
        3 => {
            let r = parse_hex_digit(hex[0])?;
            let g = parse_hex_digit(hex[1])?;
            let b = parse_hex_digit(hex[2])?;
            Some(Color::rgb(r * 17, g * 17, b * 17))
        }
        4 => {
            let r = parse_hex_digit(hex[0])?;
            let g = parse_hex_digit(hex[1])?;
            let b = parse_hex_digit(hex[2])?;
            let a = parse_hex_digit(hex[3])?;
            Some(Color::rgba(r * 17, g * 17, b * 17, a * 17))
        }
        6 => {
            let r = (parse_hex_digit(hex[0])? << 4) | parse_hex_digit(hex[1])?;
            let g = (parse_hex_digit(hex[2])? << 4) | parse_hex_digit(hex[3])?;
            let b = (parse_hex_digit(hex[4])? << 4) | parse_hex_digit(hex[5])?;
            Some(Color::rgb(r, g, b))
        }
        8 => {
            let r = (parse_hex_digit(hex[0])? << 4) | parse_hex_digit(hex[1])?;
            let g = (parse_hex_digit(hex[2])? << 4) | parse_hex_digit(hex[3])?;
            let b = (parse_hex_digit(hex[4])? << 4) | parse_hex_digit(hex[5])?;
            let a = (parse_hex_digit(hex[6])? << 4) | parse_hex_digit(hex[7])?;
            Some(Color::rgba(r, g, b, a))
        }
        _ => None,
    }
}

/// Parse `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` (with or without leading `#`) into straight RGBA [`Color`].
pub fn parse_hex(input: &str) -> Option<Color> {
    parse_hex_bytes(input.trim().as_bytes())
}

// ---------------------------------------------------------------------------
// ColorPicker component & builder
// ---------------------------------------------------------------------------

/// Display presentation for [`ColorPicker`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorPickerMode {
    /// Render the full 2D SV square, Hue/Alpha sliders, and Hex readout inline.
    #[default]
    Inline,
    /// Render a compact swatch button that opens the picker inside a [`Popover`] on click.
    Popover,
}

/// Straight-RGBA color picker widget supporting inline and popover swatch modes.
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorPicker {
    #[property]
    pub color: Color,
    #[property]
    pub hsva: Hsva,
    #[property(layout)]
    pub mode: ColorPickerMode,
    #[property(layout)]
    pub show_alpha: bool,
    #[property(layout)]
    pub open: bool,
    #[property]
    pub placement: Placement,
    pub bg_color: ThemedColor,
    pub border_color: ThemedColor,
    pub text_color: ThemedColor,
    #[property]
    pub focus_color: ThemedColor,
}

impl Default for ColorPicker {
    fn default() -> Self {
        Self::new(Color::rgb(255, 255, 255))
    }
}

impl ColorPicker {
    pub fn new(color: Color) -> Self {
        Self {
            color,
            hsva: color_to_hsva(color),
            mode: ColorPickerMode::Inline,
            show_alpha: true,
            open: false,
            placement: Placement::BottomStart,
            bg_color: ThemedColor::Token(ColorToken::Surface),
            border_color: ThemedColor::Token(ColorToken::Outline),
            text_color: ThemedColor::Token(ColorToken::OnSurface),
            focus_color: ThemedColor::Token(ColorToken::Primary),
        }
    }

    /// Construct a compact swatch trigger button that opens the picker in a [`Popover`].
    pub fn swatch(color: Color) -> Self {
        Self::new(color).with_mode(ColorPickerMode::Popover)
    }

    pub const fn with_mode(mut self, mode: ColorPickerMode) -> Self {
        self.mode = mode;
        self
    }

    pub const fn with_alpha(mut self, show_alpha: bool) -> Self {
        self.show_alpha = show_alpha;
        if !show_alpha {
            self.color.a = 255;
            self.hsva.a = 255;
        }
        self
    }

    pub const fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    pub fn with_bg_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.bg_color = color.into();
        self
    }

    pub fn with_border_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.border_color = color.into();
        self
    }

    pub fn build(color: Color) -> ColorPickerBuilder {
        ColorPickerBuilder {
            picker: ColorPicker::new(color),
            style: (),
            properties: (),
            bindings: (),
        }
    }

    /// Set the straight RGBA color directly, synchronizing cached HSVA coordinates.
    pub fn set_color(&mut self, mut next: Color) -> Option<Changed> {
        if !self.show_alpha {
            next.a = 255;
        }
        let previous = self.color;
        self.color = next;
        let next_hsva = color_to_hsva(next);
        self.hsva = Hsva {
            h: if next_hsva.s > 0.0 {
                next_hsva.h
            } else {
                self.hsva.h
            },
            s: next_hsva.s,
            v: next_hsva.v,
            a: next.a,
        };
        (previous != next).then_some(Changed {
            color: next,
            previous,
        })
    }

    /// Set HSVA coordinates directly (preserving hue at zero saturation/value).
    pub fn set_hsva(&mut self, mut next: Hsva) -> Option<Changed> {
        next.h = wrap_hue(next.h);
        next.s = clamp01_finite(next.s);
        next.v = clamp01_finite(next.v);
        if !self.show_alpha {
            next.a = 255;
        }
        let previous = self.color;
        self.hsva = next;
        self.color = hsva_to_color(next);
        (previous != self.color).then_some(Changed {
            color: self.color,
            previous,
        })
    }

    /// Parse a hex string and update the picker color.
    pub fn set_hex(&mut self, hex: &str) -> Result<Option<Changed>, ParseHexError> {
        let parsed = parse_hex(hex).ok_or(ParseHexError)?;
        Ok(self.set_color(parsed))
    }

    /// Open the popover panel (only meaningful in [`ColorPickerMode::Popover`]).
    pub fn open_popover(&mut self) -> bool {
        if self.mode != ColorPickerMode::Popover || self.open {
            return false;
        }
        self.open = true;
        true
    }

    /// Close the popover panel.
    pub fn close_popover(&mut self) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        true
    }
}

pub struct ColorPickerBuilder<P = (), B = (), S = ()> {
    picker: ColorPicker,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> ColorPickerBuilder<P, B, S> {
    pub fn mode(mut self, mode: ColorPickerMode) -> Self {
        self.picker = self.picker.with_mode(mode);
        self
    }

    pub fn show_alpha(mut self, show: bool) -> Self {
        self.picker = self.picker.with_alpha(show);
        self
    }

    pub fn placement(mut self, placement: Placement) -> Self {
        self.picker = self.picker.with_placement(placement);
        self
    }

    pub fn bg_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.picker.bg_color = color.into();
        self
    }

    pub fn border_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.picker.border_color = color.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(ColorPickerBuilder, ColorPicker, data(picker));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for ColorPickerBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.picker);
        ((self.style, self.properties), self.bindings)
    }
}

// ---------------------------------------------------------------------------
// Internal geometry, zero-alloc gradient cache, and Popover panel support
// ---------------------------------------------------------------------------

static UNIT_SQUARE_PATH: Path = mirui_macros::path!(M 0 0 L 1 0 L 1 1 L 0 1 Z);

static HUE_STOPS: [GradientStop; 7] = [
    GradientStop::new(Fixed::from_bits(0), Color::rgb(255, 0, 0)),
    GradientStop::new(Fixed::from_bits(43), Color::rgb(255, 255, 0)),
    GradientStop::new(Fixed::from_bits(85), Color::rgb(0, 255, 0)),
    GradientStop::new(Fixed::from_bits(128), Color::rgb(0, 255, 255)),
    GradientStop::new(Fixed::from_bits(171), Color::rgb(0, 0, 255)),
    GradientStop::new(Fixed::from_bits(213), Color::rgb(255, 0, 255)),
    GradientStop::new(Fixed::ONE, Color::rgb(255, 0, 0)),
];

static HUE_PAINT: Paint = Paint::LinearGradient(LinearGradient {
    start: Point {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    },
    end: Point {
        x: Fixed::ONE,
        y: Fixed::ZERO,
    },
    stops: Cow::Borrowed(&HUE_STOPS),
    spread: SpreadMode::Pad,
    units: GradientUnits::ObjectBoundingBox,
    transform: Transform::IDENTITY,
});

static VALUE_STOPS: [GradientStop; 2] = [
    GradientStop::new(Fixed::ZERO, Color::rgba(0, 0, 0, 0)),
    GradientStop::new(Fixed::ONE, Color::rgba(0, 0, 0, 255)),
];

static VALUE_PAINT: Paint = Paint::LinearGradient(LinearGradient {
    start: Point {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    },
    end: Point {
        x: Fixed::ZERO,
        y: Fixed::ONE,
    },
    stops: Cow::Borrowed(&VALUE_STOPS),
    spread: SpreadMode::Pad,
    units: GradientUnits::ObjectBoundingBox,
    transform: Transform::IDENTITY,
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivePart {
    None,
    SvSquare,
    HueBar,
    AlphaBar,
}

#[derive(Clone, Debug)]
struct ColorPickerState {
    active_part: ActivePart,
    editing_hex: bool,
    hex_buf: [u8; 9],
    hex_len: u8,
    popup: Option<Entity>,
    sat_paint: Paint,
    alpha_paint: Paint,
    cached_hue: f32,
    cached_rgb: (u8, u8, u8),
    synced_color: Color,
    synced_hsva: Hsva,
    synced_picker_rev: u64,
}

impl crate::ecs::Component for ColorPickerState {}

impl ColorPickerState {
    fn new(picker: &ColorPicker) -> Self {
        let (hr, hg, hb) = hsv_to_rgb(picker.hsva.h, 1.0, 1.0);
        let sat_paint = Paint::LinearGradient(LinearGradient {
            start: Point::ZERO,
            end: Point::new(Fixed::ONE, Fixed::ZERO),
            stops: Cow::Owned(vec![
                GradientStop::new(Fixed::ZERO, Color::rgb(255, 255, 255)),
                GradientStop::new(Fixed::ONE, Color::rgb(hr, hg, hb)),
            ]),
            spread: SpreadMode::Pad,
            units: GradientUnits::ObjectBoundingBox,
            transform: Transform::IDENTITY,
        });
        let alpha_paint = Paint::LinearGradient(LinearGradient {
            start: Point::ZERO,
            end: Point::new(Fixed::ONE, Fixed::ZERO),
            stops: Cow::Owned(vec![
                GradientStop::new(
                    Fixed::ZERO,
                    Color::rgba(picker.color.r, picker.color.g, picker.color.b, 0),
                ),
                GradientStop::new(
                    Fixed::ONE,
                    Color::rgba(picker.color.r, picker.color.g, picker.color.b, 255),
                ),
            ]),
            spread: SpreadMode::Pad,
            units: GradientUnits::ObjectBoundingBox,
            transform: Transform::IDENTITY,
        });
        Self {
            active_part: ActivePart::None,
            editing_hex: false,
            hex_buf: [0u8; 9],
            hex_len: 0,
            popup: None,
            sat_paint,
            alpha_paint,
            cached_hue: wrap_hue(picker.hsva.h),
            cached_rgb: (picker.color.r, picker.color.g, picker.color.b),
            synced_color: picker.color,
            synced_hsva: picker.hsva,
            synced_picker_rev: 0,
        }
    }

    fn needs_sync_paints(&self, picker: &ColorPicker) -> bool {
        let hue = wrap_hue(picker.hsva.h);
        let hue_diff = self.cached_hue - hue;
        let hue_changed = !self.cached_hue.is_finite()
            || (if hue_diff < 0.0 { -hue_diff } else { hue_diff }) > 1e-4;
        let rgb_changed = self.cached_rgb != (picker.color.r, picker.color.g, picker.color.b);
        hue_changed || rgb_changed
    }

    fn sync_paints(&mut self, picker: &ColorPicker) {
        let hue = wrap_hue(picker.hsva.h);
        let hue_diff = self.cached_hue - hue;
        if !self.cached_hue.is_finite()
            || (if hue_diff < 0.0 { -hue_diff } else { hue_diff }) > 1e-4
        {
            let (hr, hg, hb) = hsv_to_rgb(hue, 1.0, 1.0);
            if let Paint::LinearGradient(grad) = &mut self.sat_paint
                && let Cow::Owned(stops) = &mut grad.stops
                && stops.len() == 2
            {
                stops[1].color = Color::rgb(hr, hg, hb);
            }
            self.cached_hue = hue;
        }
        let rgb = (picker.color.r, picker.color.g, picker.color.b);
        if self.cached_rgb != rgb {
            if let Paint::LinearGradient(grad) = &mut self.alpha_paint
                && let Cow::Owned(stops) = &mut grad.stops
                && stops.len() == 2
            {
                stops[0].color = Color::rgba(rgb.0, rgb.1, rgb.2, 0);
                stops[1].color = Color::rgba(rgb.0, rgb.1, rgb.2, 255);
            }
            self.cached_rgb = rgb;
        }
    }

    fn begin_hex_edit(&mut self, picker: &ColorPicker) {
        let s = format_hex(picker.color, picker.show_alpha, &mut self.hex_buf);
        self.hex_len = s.len() as u8;
        self.editing_hex = true;
    }

    fn hex_str(&self) -> &str {
        core::str::from_utf8(&self.hex_buf[..usize::from(self.hex_len)]).unwrap_or("")
    }
}

#[derive(Clone, Copy, Debug)]
struct PanelGeometry {
    sv: Rect,
    hue: Rect,
    alpha: Option<Rect>,
    swatch: Rect,
    hex_box: Rect,
}

fn panel_geometry(rect: Rect, show_alpha: bool) -> PanelGeometry {
    let pad = Fixed::from_int(8);
    let gap = Fixed::from_int(6);
    let bar_h = Fixed::from_int(14);
    let footer_h = Fixed::from_int(22);

    let inner_x = rect.x + pad;
    let inner_w = (rect.w - pad * Fixed::from_int(2)).max(Fixed::from_int(40));
    let bars_total = if show_alpha {
        bar_h * Fixed::from_int(2) + gap * Fixed::from_int(2)
    } else {
        bar_h + gap
    };
    let sv_h =
        (rect.h - pad * Fixed::from_int(2) - bars_total - footer_h - gap).max(Fixed::from_int(40));

    let sv = Rect::new(inner_x, rect.y + pad, inner_w, sv_h);
    let hue = Rect::new(inner_x, sv.y + sv.h + gap, inner_w, bar_h);
    let (alpha, footer_y) = if show_alpha {
        let a = Rect::new(inner_x, hue.y + hue.h + gap, inner_w, bar_h);
        (Some(a), a.y + a.h + gap)
    } else {
        (None, hue.y + hue.h + gap)
    };
    let swatch = Rect::new(inner_x, footer_y, footer_h, footer_h);
    let hex_box = Rect::new(
        swatch.x + swatch.w + gap,
        footer_y,
        (inner_w - swatch.w - gap).max(Fixed::from_int(40)),
        footer_h,
    );
    PanelGeometry {
        sv,
        hue,
        alpha,
        swatch,
        hex_box,
    }
}

#[inline]
fn rect_contains(r: Rect, x: Fixed, y: Fixed) -> bool {
    x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h
}

/// Overlay component for [`ColorPickerMode::Popover`].
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ColorPickerPopup {
    owner: Entity,
}

fn ensure_color_popup_synced(world: &mut World, owner: Entity) {
    let Some(mut picker) = world.get::<ColorPicker>(owner).copied() else {
        return;
    };
    let original = picker;
    let hsva_non_finite =
        !picker.hsva.h.is_finite() || !picker.hsva.s.is_finite() || !picker.hsva.v.is_finite();
    if let Some(st) = world.get::<ColorPickerState>(owner) {
        let color_changed = picker.color != st.synced_color;
        let hsva_changed = picker.hsva != st.synced_hsva;
        if color_changed && !hsva_changed {
            let _ = picker.set_color(picker.color);
        } else if (hsva_changed && !color_changed) || hsva_non_finite {
            let _ = picker.set_hsva(picker.hsva);
        } else if color_changed && hsva_changed && hsva_to_color(picker.hsva) != picker.color {
            let _ = picker.set_color(picker.color);
        } else if !picker.show_alpha && (picker.color.a != 255 || picker.hsva.a != 255) {
            picker.color.a = 255;
            picker.hsva.a = 255;
        }
    } else if hsva_non_finite {
        let _ = picker.set_hsva(picker.hsva);
    } else if hsva_to_color(picker.hsva) != picker.color {
        let default = ColorPicker::default();
        if picker.color == default.color && picker.hsva != default.hsva {
            let _ = picker.set_hsva(picker.hsva);
        } else {
            let _ = picker.set_color(picker.color);
        }
    } else if !picker.show_alpha && (picker.color.a != 255 || picker.hsva.a != 255) {
        picker.color.a = 255;
        picker.hsva.a = 255;
    }
    if picker != original
        && let Some(slot) = world.get_mut::<ColorPicker>(owner)
    {
        *slot = picker;
    }
    if !world.has::<ColorPickerState>(owner) {
        world.insert(owner, ColorPickerState::new(&picker));
    }
    let needs_sync = world.get::<ColorPickerState>(owner).is_some_and(|st| {
        st.needs_sync_paints(&picker)
            || st.synced_color != picker.color
            || st.synced_hsva != picker.hsva
    });
    if needs_sync && let Some(st) = world.get_mut::<ColorPickerState>(owner) {
        st.synced_color = picker.color;
        st.synced_hsva = picker.hsva;
        st.sync_paints(&picker);
    }

    let existing = world
        .get::<ColorPickerState>(owner)
        .and_then(|s| s.popup)
        .filter(|&e| world.is_alive(e));

    if picker.mode != ColorPickerMode::Popover || !picker.open {
        if let Some(popup) = existing
            && !world.has::<crate::ui::Hidden>(popup)
        {
            super::cell_helpers::set_entity_hidden(world, popup, true);
        }
        return;
    }

    let pw = Fixed::from_int(220);
    let ph = if picker.show_alpha {
        Fixed::from_int(210)
    } else {
        Fixed::from_int(190)
    };

    let (popup, created) = match existing {
        Some(popup) => (popup, false),
        None => {
            let popup = crate::ui::builder::WidgetBuilder::new(world)
                .layout(LayoutStyle {
                    position: Position::Absolute,
                    width: Dimension::Px(pw),
                    height: Dimension::Px(ph),
                    ..Default::default()
                })
                .bg_color(picker.bg_color)
                .border_color(picker.border_color)
                .border_width(Fixed::ONE)
                .border_radius(Fixed::from_int(6))
                .id();
            crate::ui::view::insert_component(world, popup, ColorPickerPopup { owner });
            crate::ui::view::insert_component(
                world,
                popup,
                Popover::at_entity(owner)
                    .with_placement(picker.placement)
                    .with_offset(Fixed::from_int(4))
                    .with_flip(true)
                    .with_clamp(true)
                    .with_dismiss(DismissPolicy::ConsumeOutsideClick),
            );
            world.insert(popup, HitTarget);
            world.insert(popup, Focusable);
            let _ = crate::input::event::runtime::install_listener(
                world,
                popup,
                crate::input::event::listeners::ListenerSelector::new(
                    Popover::Dismissed,
                    |_, _| true,
                ),
                color_popup_dismissed::callback::<crate::input::event::callback::NodeContext>(),
            );
            if let Some(top) = super::cell_helpers::ensure_top_layer(world) {
                world.insert(popup, Parent(top));
                if let Some(children) = world.get_mut::<Children>(top) {
                    children.0.push(popup);
                } else {
                    world.insert(top, Children(alloc::vec![popup]));
                }
                world.invalidate(top);
            }
            if let Some(snapshot) = world.resource_mut::<crate::ui::render_system::LayoutSnapshot>()
            {
                snapshot.invalidate();
            }
            crate::ui::attach_handlers_for(world, popup);
            if let Some(st) = world.get_mut::<ColorPickerState>(owner) {
                st.popup = Some(popup);
            }
            (popup, true)
        }
    };

    let mut changed = created;
    let style_differs = world.get::<Style>(popup).is_some_and(|style| {
        style.layout.width != Dimension::Px(pw)
            || style.layout.height != Dimension::Px(ph)
            || style.bg_color != Some(picker.bg_color)
            || style.border_color != Some(picker.border_color)
    });
    if style_differs && let Some(style) = world.get_mut::<Style>(popup) {
        style.layout.width = Dimension::Px(pw);
        style.layout.height = Dimension::Px(ph);
        style.bg_color = Some(picker.bg_color);
        style.border_color = Some(picker.border_color);
        changed = true;
    }
    let popover_differs = world
        .get::<Popover>(popup)
        .is_some_and(|pop| pop.placement != picker.placement);
    if popover_differs && let Some(pop) = world.get_mut::<Popover>(popup) {
        pop.placement = picker.placement;
        changed = true;
    }
    if super::cell_helpers::sync_overlay_typography(world, owner, popup) {
        changed = true;
    }
    if world.has::<crate::ui::Hidden>(popup) {
        super::cell_helpers::set_entity_hidden(world, popup, false);
        changed = true;
    }
    let picker_rev = world.component_revision::<ColorPicker>();
    let rev_changed = world
        .get::<ColorPickerState>(owner)
        .is_some_and(|st| st.synced_picker_rev != picker_rev);
    if (changed || rev_changed || needs_sync)
        && let Some(st) = world.get_mut::<ColorPickerState>(owner)
    {
        st.synced_picker_rev = picker_rev;
    }
    if changed {
        world.invalidate(popup);
    } else if needs_sync || rev_changed {
        world.invalidate_visual(popup);
    }
}

fn retire_color_picker(world: &mut World, entity: Entity) {
    if !world.has::<ColorPicker>(entity)
        && let Some(popup) = world
            .remove::<ColorPickerState>(entity)
            .and_then(|s| s.popup)
            .filter(|&e| world.is_alive(e))
    {
        crate::ui::despawn_subtree(world, popup);
    }
}

#[crate::event]
fn color_popup_dismissed(
    node: entity!(),
    _event: event!(PopoverDismissed),
    popups: query!(ColorPickerPopup),
    commands: commands!(),
) {
    let Some(popup) = popups.get(node).copied() else {
        return;
    };
    commands.apply(popup.owner, (), |world, owner, ()| {
        if let Some(picker) = world.get_mut::<ColorPicker>(owner)
            && picker.close_popover()
        {
            ensure_color_popup_synced(world, owner);
            world.invalidate_visual(owner);
            let _ = crate::input::event::emission::submit(world, owner, Closed);
        }
        Ok(())
    });
}

fn update_from_part_pointer(
    world: &mut World,
    owner: Entity,
    visual_target: Entity,
    rect: Rect,
    local_x: Fixed,
    local_y: Fixed,
    part: ActivePart,
) {
    let Some(mut picker) = world.get::<ColorPicker>(owner).copied() else {
        return;
    };
    let geom = panel_geometry(rect, picker.show_alpha);
    let mut hsva = picker.hsva;
    match part {
        ActivePart::SvSquare => {
            if geom.sv.w > Fixed::ZERO && geom.sv.h > Fixed::ZERO {
                hsva.s = ((local_x - geom.sv.x) / geom.sv.w).to_f32().clamp(0.0, 1.0);
                hsva.v = 1.0 - ((local_y - geom.sv.y) / geom.sv.h).to_f32().clamp(0.0, 1.0);
            }
        }
        ActivePart::HueBar => {
            if geom.hue.w > Fixed::ZERO {
                let ratio = ((local_x - geom.hue.x) / geom.hue.w)
                    .to_f32()
                    .clamp(0.0, 1.0);
                hsva.h = (ratio * 359.999).clamp(0.0, 359.999);
            }
        }
        ActivePart::AlphaBar => {
            if let Some(a_rect) = geom.alpha
                && a_rect.w > Fixed::ZERO
            {
                let ratio = ((local_x - a_rect.x) / a_rect.w).to_f32().clamp(0.0, 1.0);
                hsva.a = f32_to_u8_rounded(ratio);
            }
        }
        ActivePart::None => return,
    }
    let changed = picker.set_hsva(hsva);
    if let Some(p) = world.get_mut::<ColorPicker>(owner) {
        *p = picker;
    }
    if let Some(st) = world.get_mut::<ColorPickerState>(owner) {
        st.sync_paints(&picker);
    }
    world.invalidate_visual(owner);
    if visual_target != owner {
        world.invalidate_visual(visual_target);
    }
    if let Some(ev) = changed {
        let _ = crate::input::event::emission::submit(world, owner, ev);
    }
}

fn handle_panel_pointer_down(
    world: &mut World,
    owner: Entity,
    visual_target: Entity,
    local_x: Fixed,
    local_y: Fixed,
) -> bool {
    let Some(picker) = world.get::<ColorPicker>(owner).copied() else {
        return false;
    };
    let Some(rect) = world.get::<ComputedRect>(visual_target).map(|r| r.0) else {
        return false;
    };
    let local_rect = Rect::new(Fixed::ZERO, Fixed::ZERO, rect.w, rect.h);
    let geom = panel_geometry(local_rect, picker.show_alpha);

    let part = if rect_contains(geom.sv, local_x, local_y) {
        ActivePart::SvSquare
    } else if rect_contains(geom.hue, local_x, local_y) {
        ActivePart::HueBar
    } else if geom
        .alpha
        .is_some_and(|a| rect_contains(a, local_x, local_y))
    {
        ActivePart::AlphaBar
    } else if rect_contains(geom.hex_box, local_x, local_y) {
        if let Some(st) = world.get_mut::<ColorPickerState>(owner) {
            st.active_part = ActivePart::None;
            st.begin_hex_edit(&picker);
        }
        world.invalidate_visual(visual_target);
        return true;
    } else {
        ActivePart::None
    };

    if let Some(st) = world.get_mut::<ColorPickerState>(owner) {
        st.active_part = part;
        st.editing_hex = false;
    }
    if part != ActivePart::None {
        update_from_part_pointer(
            world,
            owner,
            visual_target,
            local_rect,
            local_x,
            local_y,
            part,
        );
        return true;
    }
    false
}

#[crate::event]
fn color_picker_attach(entity: entity!(), pickers: query!(ColorPicker), commands: commands!()) {
    if pickers.get(entity).is_none() {
        return;
    }
    commands.apply(entity, (), |world, owner, ()| {
        world.insert(owner, HitTarget);
        world.insert(owner, InteractionFeedback);
        world.insert(owner, Focusable);
        ensure_color_popup_synced(world, owner);
        Ok(())
    });
}

#[crate::event]
fn color_picker_tap(
    node: entity!(),
    _tap: event!(Tap),
    pickers: query!(ColorPicker),
    commands: commands!(),
) -> bool {
    let Some(picker) = pickers.get(node) else {
        return false;
    };
    if picker.mode != ColorPickerMode::Popover {
        return false;
    }
    commands.apply(node, (), |world, owner, ()| {
        let Some(p) = world.get_mut::<ColorPicker>(owner) else {
            return Ok(());
        };
        let opening = !p.open;
        if opening {
            p.open_popover();
        } else {
            p.close_popover();
        }
        ensure_color_popup_synced(world, owner);
        world.invalidate_visual(owner);
        if opening {
            let _ = crate::input::event::emission::submit(world, owner, Opened);
        } else {
            let _ = crate::input::event::emission::submit(world, owner, Closed);
        }
        Ok(())
    });
    true
}

#[crate::event]
fn color_picker_pointer_down(
    node: entity!(),
    input: event!(PointerDown),
    pickers: query!(ColorPicker),
    commands: commands!(),
) -> bool {
    if input.button != PointerButton::Primary {
        return false;
    }
    let Some(picker) = pickers.get(node) else {
        return false;
    };
    if picker.mode != ColorPickerMode::Inline {
        return false;
    }
    commands.apply(
        node,
        (input.local_x, input.local_y),
        |world, owner, (lx, ly)| {
            handle_panel_pointer_down(world, owner, owner, lx, ly);
            Ok(())
        },
    );
    true
}

#[crate::event]
fn color_picker_pointer_move(
    node: entity!(),
    input: event!(PointerMove),
    pickers: query!(ColorPicker, optional ColorPickerState),
    commands: commands!(),
) -> bool {
    let Some((picker, state)) = pickers.get(node) else {
        return false;
    };
    if picker.mode != ColorPickerMode::Inline {
        return false;
    }
    let part = state.map_or(ActivePart::None, |s| s.active_part);
    if part == ActivePart::None {
        return false;
    }
    commands.apply(
        node,
        (input.local_x, input.local_y, part),
        |world, owner, (lx, ly, part)| {
            if let Some(rect) = world.get::<ComputedRect>(owner).map(|r| r.0) {
                let local_rect = Rect::new(Fixed::ZERO, Fixed::ZERO, rect.w, rect.h);
                update_from_part_pointer(world, owner, owner, local_rect, lx, ly, part);
            }
            Ok(())
        },
    );
    false
}

#[crate::event]
fn color_picker_pointer_up(
    node: entity!(),
    _input: event!(PointerUp),
    commands: commands!(),
) -> bool {
    commands.apply(node, (), |world, owner, ()| {
        if let Some(st) = world.get_mut::<ColorPickerState>(owner) {
            st.active_part = ActivePart::None;
        }
        Ok(())
    });
    false
}

#[crate::event]
fn color_picker_pointer_cancel(
    node: entity!(),
    _input: event!(PointerCancel),
    commands: commands!(),
) -> bool {
    commands.apply(node, (), |world, owner, ()| {
        if let Some(st) = world.get_mut::<ColorPickerState>(owner) {
            st.active_part = ActivePart::None;
        }
        Ok(())
    });
    false
}

fn handle_hex_text_commit(world: &mut World, owner: Entity, visual_target: Entity, bytes: &[u8]) {
    let Some(st) = world.get_mut::<ColorPickerState>(owner) else {
        return;
    };
    if !st.editing_hex {
        return;
    }
    let mut changed = false;
    for &b in bytes {
        let valid = b == b'#' || b.is_ascii_hexdigit();
        if !valid {
            continue;
        }
        let len = usize::from(st.hex_len);
        if len >= st.hex_buf.len() {
            break;
        }
        st.hex_buf[len] = b.to_ascii_uppercase();
        st.hex_len = (len + 1) as u8;
        changed = true;
    }
    if changed {
        world.invalidate_visual(visual_target);
    }
}

fn handle_hex_key(world: &mut World, owner: Entity, visual_target: Entity, key: Key) -> bool {
    let editing = world
        .get::<ColorPickerState>(owner)
        .is_some_and(|s| s.editing_hex);
    if !editing {
        return false;
    }
    let is_enter = key.code == KEY_RETURN
        || matches!(
            key.physical,
            Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter)
        );
    let is_escape = key.code == KEY_ESCAPE || matches!(key.physical, Some(PhysicalKey::Escape));
    let is_bs = key.code == KEY_BACKSPACE || matches!(key.physical, Some(PhysicalKey::Backspace));
    if !(is_enter || is_escape || is_bs) {
        return false;
    }
    if !key.pressed {
        return true;
    }
    if is_bs {
        if let Some(st) = world.get_mut::<ColorPickerState>(owner)
            && st.hex_len > 0
        {
            st.hex_len -= 1;
            world.invalidate_visual(visual_target);
        }
    } else if is_escape {
        if let Some(st) = world.get_mut::<ColorPickerState>(owner) {
            st.editing_hex = false;
        }
        world.invalidate_visual(visual_target);
    } else if is_enter {
        let mut buf = [0u8; 9];
        let len = world.get::<ColorPickerState>(owner).map_or(0, |s| {
            let n = usize::from(s.hex_len).min(9);
            buf[..n].copy_from_slice(&s.hex_buf[..n]);
            n
        });
        if let Some(st) = world.get_mut::<ColorPickerState>(owner) {
            st.editing_hex = false;
        }
        if let Ok(hex) = core::str::from_utf8(&buf[..len])
            && let Some(Ok(changed)) = world.get_mut::<ColorPicker>(owner).map(|p| p.set_hex(hex))
        {
            let picker = world.get::<ColorPicker>(owner).copied();
            if let (Some(p), Some(st)) = (picker, world.get_mut::<ColorPickerState>(owner)) {
                st.sync_paints(&p);
            }
            world.invalidate_visual(owner);
            if visual_target != owner {
                world.invalidate_visual(visual_target);
            }
            if let Some(ev) = changed {
                let _ = crate::input::event::emission::submit(world, owner, ev);
            }
        } else {
            world.invalidate_visual(visual_target);
        }
    }
    true
}

#[crate::event]
fn color_picker_text(
    node: entity!(),
    event: event!(TextCommitted),
    states: query!(ColorPickerState),
    commands: commands!(),
) -> bool {
    if !states.get(node).is_some_and(|s| s.editing_hex) {
        return false;
    }
    let mut copy = [0u8; 16];
    let mut n = 0usize;
    for &b in event.text().as_bytes() {
        if b == b'#' || b.is_ascii_hexdigit() {
            if n >= copy.len() {
                break;
            }
            copy[n] = b;
            n += 1;
        }
    }
    if n > 0 {
        commands.apply(node, (copy, n), |world, owner, (buf, len)| {
            handle_hex_text_commit(world, owner, owner, &buf[..len]);
            Ok(())
        });
    }
    true
}

#[inline]
fn is_hex_edit_key(key: &Key) -> bool {
    let is_enter = key.code == KEY_RETURN
        || matches!(
            key.physical,
            Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter)
        );
    let is_escape = key.code == KEY_ESCAPE || matches!(key.physical, Some(PhysicalKey::Escape));
    let is_bs = key.code == KEY_BACKSPACE || matches!(key.physical, Some(PhysicalKey::Backspace));
    is_enter || is_escape || is_bs
}

#[crate::event]
fn color_picker_key(
    node: entity!(),
    event: event!(Key),
    states: query!(ColorPickerState),
    commands: commands!(),
) -> bool {
    if !states.get(node).is_some_and(|s| s.editing_hex) || !is_hex_edit_key(event) {
        return false;
    }
    if !event.pressed {
        return true;
    }
    commands.apply(node, *event, |world, owner, key| {
        handle_hex_key(world, owner, owner, key);
        Ok(())
    });
    true
}

#[crate::event]
fn color_popup_pointer_down(
    node: entity!(),
    input: event!(PointerDown),
    popups: query!(ColorPickerPopup),
    commands: commands!(),
) -> bool {
    if input.button != PointerButton::Primary {
        return false;
    }
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    commands.apply(
        popup.owner,
        (node, input.local_x, input.local_y),
        |world, owner, (pop, lx, ly)| {
            handle_panel_pointer_down(world, owner, pop, lx, ly);
            Ok(())
        },
    );
    true
}

#[crate::event]
fn color_popup_pointer_move(
    node: entity!(),
    input: event!(PointerMove),
    popups: query!(ColorPickerPopup),
    states: query!(ColorPickerState),
    commands: commands!(),
) -> bool {
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    let part = states
        .get(popup.owner)
        .map_or(ActivePart::None, |s| s.active_part);
    if part == ActivePart::None {
        return false;
    }
    commands.apply(
        popup.owner,
        (node, input.local_x, input.local_y, part),
        |world, owner, (pop, lx, ly, part)| {
            if let Some(rect) = world.get::<ComputedRect>(pop).map(|r| r.0) {
                let local_rect = Rect::new(Fixed::ZERO, Fixed::ZERO, rect.w, rect.h);
                update_from_part_pointer(world, owner, pop, local_rect, lx, ly, part);
            }
            Ok(())
        },
    );
    false
}

#[crate::event]
fn color_popup_pointer_up(
    node: entity!(),
    _input: event!(PointerUp),
    popups: query!(ColorPickerPopup),
    commands: commands!(),
) -> bool {
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    commands.apply(popup.owner, (), |world, owner, ()| {
        if let Some(st) = world.get_mut::<ColorPickerState>(owner) {
            st.active_part = ActivePart::None;
        }
        Ok(())
    });
    false
}

#[crate::event]
fn color_popup_pointer_cancel(
    node: entity!(),
    _input: event!(PointerCancel),
    popups: query!(ColorPickerPopup),
    commands: commands!(),
) -> bool {
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    commands.apply(popup.owner, (), |world, owner, ()| {
        if let Some(st) = world.get_mut::<ColorPickerState>(owner) {
            st.active_part = ActivePart::None;
        }
        Ok(())
    });
    false
}

#[crate::event]
fn color_popup_text(
    node: entity!(),
    event: event!(TextCommitted),
    popups: query!(ColorPickerPopup),
    states: query!(ColorPickerState),
    commands: commands!(),
) -> bool {
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    if !states.get(popup.owner).is_some_and(|s| s.editing_hex) {
        return false;
    }
    let mut copy = [0u8; 16];
    let mut n = 0usize;
    for &b in event.text().as_bytes() {
        if b == b'#' || b.is_ascii_hexdigit() {
            if n >= copy.len() {
                break;
            }
            copy[n] = b;
            n += 1;
        }
    }
    if n > 0 {
        commands.apply(
            popup.owner,
            (node, copy, n),
            |world, owner, (pop, buf, len)| {
                handle_hex_text_commit(world, owner, pop, &buf[..len]);
                Ok(())
            },
        );
    }
    true
}

#[crate::event]
fn color_popup_key(
    node: entity!(),
    event: event!(Key),
    popups: query!(ColorPickerPopup),
    states: query!(ColorPickerState),
    commands: commands!(),
) -> bool {
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    if !states.get(popup.owner).is_some_and(|s| s.editing_hex) || !is_hex_edit_key(event) {
        return false;
    }
    if !event.pressed {
        return true;
    }
    commands.apply(popup.owner, (node, *event), |world, owner, (pop, key)| {
        handle_hex_key(world, owner, pop, key);
        Ok(())
    });
    true
}

// ---------------------------------------------------------------------------
// Zero-alloc rendering (semantic chrome + data spectrum/swatch)
// ---------------------------------------------------------------------------

fn draw_checkerboard(
    paint: &mut crate::ui::view::PaintCtx<'_>,
    rect: Rect,
    clip: Rect,
    theme: &Theme,
) {
    let cell = Fixed::from_int(5);
    let c0 = theme.resolve(ColorToken::Surface);
    let c1 = theme.resolve(ColorToken::SurfaceVariant);
    paint.draw_clipped(
        &DrawCommand::Fill {
            area: rect,
            transform: paint.transform(),
            quad: paint.quad_for(rect),
            color: c0,
            radius: Fixed::ZERO,
            opa: 255,
        },
        clip,
    );
    let cols = ((rect.w / cell).ceil().to_int()).clamp(0, 64);
    let rows = ((rect.h / cell).ceil().to_int()).clamp(0, 16);
    for row in 0..rows {
        let y = rect.y + cell * Fixed::from_int(row);
        let h = cell.min((rect.y + rect.h - y).max(Fixed::ZERO));
        for col in 0..cols {
            if (row + col) % 2 == 1 {
                let x = rect.x + cell * Fixed::from_int(col);
                let w = cell.min((rect.x + rect.w - x).max(Fixed::ZERO));
                let tile = Rect::new(x, y, w, h);
                paint.draw_clipped(
                    &DrawCommand::Fill {
                        area: tile,
                        transform: paint.transform(),
                        quad: paint.quad_for(tile),
                        color: c1,
                        radius: Fixed::ZERO,
                        opa: 255,
                    },
                    clip,
                );
            }
        }
    }
}

fn draw_unit_gradient_rect(
    paint: &mut crate::ui::view::PaintCtx<'_>,
    rect: Rect,
    grad_paint: &Paint,
    clip: Rect,
) {
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let tf = paint
        .transform()
        .compose(&Transform::translate(rect.x, rect.y))
        .compose(&Transform::scale(rect.w, rect.h));
    paint.draw_clipped(
        &DrawCommand::FillPath {
            path: &UNIT_SQUARE_PATH,
            transform: tf,
            paint: grad_paint,
            opa: 255,
            fill_rule: FillRule::NonZero,
        },
        clip,
    );
}

fn draw_picker_panel(
    picker: &ColorPicker,
    state: Option<&ColorPickerState>,
    rect: Rect,
    fonts: Option<&FontManager>,
    theme: &Theme,
    paint: &mut crate::ui::view::PaintCtx<'_>,
) {
    let wstate = paint.state();
    let radius = Fixed::from_int(6);
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: picker.bg_color.resolve_in(theme, wstate),
        radius,
        opa: 255,
    });
    paint.draw(&DrawCommand::Border {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: picker.border_color.resolve_in(theme, wstate),
        width: Fixed::ONE,
        radius,
        opa: 255,
    });
    paint.set_background_handled(true);

    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    let geom = panel_geometry(rect, picker.show_alpha);
    let outline = picker.border_color.resolve_in(theme, wstate);
    let thumb_fg = theme.resolve_in(ColorToken::OnPrimary, wstate);
    let thumb_ring = theme.resolve_in(ColorToken::Shadow, wstate);

    if let Some(sv_clip) = clip.intersect(&geom.sv) {
        if let Some(st) = state {
            draw_unit_gradient_rect(paint, geom.sv, &st.sat_paint, sv_clip);
        } else {
            let (hr, hg, hb) = hsv_to_rgb(picker.hsva.h, 1.0, 1.0);
            paint.draw_clipped(
                &DrawCommand::Fill {
                    area: geom.sv,
                    transform: paint.transform(),
                    quad: paint.quad_for(geom.sv),
                    color: Color::rgb(hr, hg, hb),
                    radius: Fixed::ZERO,
                    opa: 255,
                },
                sv_clip,
            );
        }
        draw_unit_gradient_rect(paint, geom.sv, &VALUE_PAINT, sv_clip);
        paint.draw_clipped(
            &DrawCommand::Border {
                area: geom.sv,
                transform: paint.transform(),
                quad: paint.quad_for(geom.sv),
                color: outline,
                width: Fixed::ONE,
                radius: Fixed::ZERO,
                opa: 255,
            },
            clip,
        );

        let sx = geom.sv.x + geom.sv.w * Fixed::from_f32(clamp01_finite(picker.hsva.s));
        let sy = geom.sv.y + geom.sv.h * Fixed::from_f32(1.0 - clamp01_finite(picker.hsva.v));
        let outer = Rect::new(
            sx - Fixed::from_int(5),
            sy - Fixed::from_int(5),
            Fixed::from_int(10),
            Fixed::from_int(10),
        );
        paint.draw_clipped(
            &DrawCommand::Border {
                area: outer,
                transform: paint.transform(),
                quad: paint.quad_for(outer),
                color: thumb_ring,
                width: Fixed::from_int(2),
                radius: Fixed::from_int(5),
                opa: 200,
            },
            clip,
        );
        let inner = Rect::new(
            sx - Fixed::from_int(4),
            sy - Fixed::from_int(4),
            Fixed::from_int(8),
            Fixed::from_int(8),
        );
        paint.draw_clipped(
            &DrawCommand::Border {
                area: inner,
                transform: paint.transform(),
                quad: paint.quad_for(inner),
                color: thumb_fg,
                width: Fixed::ONE,
                radius: Fixed::from_int(4),
                opa: 255,
            },
            clip,
        );
    }

    if let Some(h_clip) = clip.intersect(&geom.hue) {
        draw_unit_gradient_rect(paint, geom.hue, &HUE_PAINT, h_clip);
        paint.draw_clipped(
            &DrawCommand::Border {
                area: geom.hue,
                transform: paint.transform(),
                quad: paint.quad_for(geom.hue),
                color: outline,
                width: Fixed::ONE,
                radius: Fixed::ZERO,
                opa: 255,
            },
            clip,
        );
        let hx = geom.hue.x
            + geom.hue.w * Fixed::from_f32(clamp01_finite(wrap_hue(picker.hsva.h) / 360.0));
        let marker = Rect::new(
            hx - Fixed::from_int(2),
            geom.hue.y - Fixed::ONE,
            Fixed::from_int(4),
            geom.hue.h + Fixed::from_int(2),
        );
        paint.draw_clipped(
            &DrawCommand::Fill {
                area: marker,
                transform: paint.transform(),
                quad: paint.quad_for(marker),
                color: thumb_fg,
                radius: Fixed::ONE,
                opa: 255,
            },
            clip,
        );
        paint.draw_clipped(
            &DrawCommand::Border {
                area: marker,
                transform: paint.transform(),
                quad: paint.quad_for(marker),
                color: thumb_ring,
                width: Fixed::ONE,
                radius: Fixed::ONE,
                opa: 200,
            },
            clip,
        );
    }

    if let Some(a_rect) = geom.alpha
        && let Some(a_clip) = clip.intersect(&a_rect)
    {
        draw_checkerboard(paint, a_rect, a_clip, theme);
        if let Some(st) = state {
            draw_unit_gradient_rect(paint, a_rect, &st.alpha_paint, a_clip);
        }
        paint.draw_clipped(
            &DrawCommand::Border {
                area: a_rect,
                transform: paint.transform(),
                quad: paint.quad_for(a_rect),
                color: outline,
                width: Fixed::ONE,
                radius: Fixed::ZERO,
                opa: 255,
            },
            clip,
        );
        let ax = a_rect.x + a_rect.w * Fixed::from_f32(f32::from(picker.color.a) / 255.0);
        let marker = Rect::new(
            ax - Fixed::from_int(2),
            a_rect.y - Fixed::ONE,
            Fixed::from_int(4),
            a_rect.h + Fixed::from_int(2),
        );
        paint.draw_clipped(
            &DrawCommand::Fill {
                area: marker,
                transform: paint.transform(),
                quad: paint.quad_for(marker),
                color: thumb_fg,
                radius: Fixed::ONE,
                opa: 255,
            },
            clip,
        );
    }

    if let Some(s_clip) = clip.intersect(&geom.swatch) {
        draw_checkerboard(paint, geom.swatch, s_clip, theme);
        paint.draw_clipped(
            &DrawCommand::Fill {
                area: geom.swatch,
                transform: paint.transform(),
                quad: paint.quad_for(geom.swatch),
                color: picker.color,
                radius: Fixed::from_int(3),
                opa: 255,
            },
            s_clip,
        );
        paint.draw_clipped(
            &DrawCommand::Border {
                area: geom.swatch,
                transform: paint.transform(),
                quad: paint.quad_for(geom.swatch),
                color: outline,
                width: Fixed::ONE,
                radius: Fixed::from_int(3),
                opa: 255,
            },
            clip,
        );
    }

    let editing_hex = state.is_some_and(|s| s.editing_hex);
    let hex_border = if editing_hex {
        picker.focus_color.resolve_in(theme, wstate)
    } else {
        outline
    };
    paint.draw_clipped(
        &DrawCommand::Fill {
            area: geom.hex_box,
            transform: paint.transform(),
            quad: paint.quad_for(geom.hex_box),
            color: theme.resolve_in(ColorToken::SurfaceVariant, wstate),
            radius: Fixed::from_int(3),
            opa: 255,
        },
        clip,
    );
    paint.draw_clipped(
        &DrawCommand::Border {
            area: geom.hex_box,
            transform: paint.transform(),
            quad: paint.quad_for(geom.hex_box),
            color: hex_border,
            width: Fixed::ONE,
            radius: Fixed::from_int(3),
            opa: 255,
        },
        clip,
    );

    if let Some(hc) = clip.intersect(&geom.hex_box) {
        let mut hex_buf = [0u8; 9];
        let hex_text = if editing_hex {
            state.map_or("", ColorPickerState::hex_str)
        } else {
            format_hex(picker.color, picker.show_alpha, &mut hex_buf)
        };
        let fg = picker.text_color.resolve_in(theme, wstate);
        let lh = super::cell_helpers::paint_line_height(fonts, paint);
        let ty = geom.hex_box.y + ((geom.hex_box.h - lh) / Fixed::from_int(2)).max(Fixed::ZERO);
        super::cell_helpers::draw_inline_text(
            paint,
            fonts,
            hex_text,
            Point::new(geom.hex_box.x + Fixed::from_int(6), ty),
            fg,
            hc,
            lh <= Fixed::ONE,
        );
    }
}

#[crate::view(
    component = ColorPicker,
    name = "ColorPicker",
    priority = 60,
    attach = color_picker_attach::callback(),
    input = (
        color_picker_tap::callback(),
        color_picker_pointer_down::callback(),
        color_picker_pointer_move::callback(),
        color_picker_pointer_up::callback(),
        color_picker_pointer_cancel::callback(),
        color_picker_text::callback(),
        color_picker_key::callback(),
    )
)]
fn color_picker_render(
    node: entity!(),
    rows: query!(ColorPicker, optional ColorPickerState),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some((picker, state)) = rows.get(node) else {
        return;
    };
    let rect = paint.rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }

    if picker.mode == ColorPickerMode::Inline {
        draw_picker_panel(picker, state, rect, fonts.as_deref(), &theme, paint);
        return;
    }

    let wstate = paint.state();
    let radius = Fixed::from_int(4);
    let border = if picker.open {
        picker.focus_color.resolve_in(&theme, wstate)
    } else {
        picker.border_color.resolve_in(&theme, wstate)
    };
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: theme.resolve_in(ColorToken::SurfaceVariant, wstate),
        radius,
        opa: 255,
    });
    paint.draw(&DrawCommand::Border {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: border,
        width: Fixed::ONE,
        radius,
        opa: 255,
    });
    paint.set_background_handled(true);

    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    let pad = Fixed::from_int(4);
    let sw_size = (rect.h - pad * Fixed::from_int(2)).max(Fixed::from_int(10));
    let swatch = Rect::new(rect.x + pad, rect.y + pad, sw_size, sw_size);
    if let Some(sc) = clip.intersect(&swatch) {
        draw_checkerboard(paint, swatch, sc, &theme);
        paint.draw_clipped(
            &DrawCommand::Fill {
                area: swatch,
                transform: paint.transform(),
                quad: paint.quad_for(swatch),
                color: picker.color,
                radius: Fixed::from_int(2),
                opa: 255,
            },
            sc,
        );
    }

    if rect.w >= sw_size + Fixed::from_int(52) {
        let mut hex_buf = [0u8; 9];
        let hex = format_hex(picker.color, picker.show_alpha, &mut hex_buf);
        let fg = picker.text_color.resolve_in(&theme, wstate);
        let lh = super::cell_helpers::paint_line_height(fonts.as_deref(), paint);
        let ty = rect.y + ((rect.h - lh) / Fixed::from_int(2)).max(Fixed::ZERO);
        super::cell_helpers::draw_inline_text(
            paint,
            fonts.as_deref(),
            hex,
            Point::new(swatch.x + swatch.w + Fixed::from_int(6), ty),
            fg,
            clip,
            lh <= Fixed::ONE,
        );
    }
}

#[crate::view(
    component = ColorPickerPopup,
    name = "ColorPickerPopup",
    priority = 65,
    input = (
        color_popup_pointer_down::callback(),
        color_popup_pointer_move::callback(),
        color_popup_pointer_up::callback(),
        color_popup_pointer_cancel::callback(),
        color_popup_text::callback(),
        color_popup_key::callback(),
    )
)]
fn color_picker_popup_render(
    node: entity!(),
    popups: query!(ColorPickerPopup),
    pickers: query!(ColorPicker, optional ColorPickerState),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some(popup) = popups.get(node) else {
        return;
    };
    let Some((picker, state)) = pickers.get(popup.owner) else {
        return;
    };
    let rect = paint.rect();
    draw_picker_panel(picker, state, rect, fonts.as_deref(), &theme, paint);
}

fn apply_color_picker_intrinsic(
    world: &World,
    entity: Entity,
    style: &Style,
    _layout: &LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    if node.intrinsic_width().is_some() || node.intrinsic_height().is_some() {
        return;
    }
    let Some(picker) = world.get::<ColorPicker>(entity) else {
        return;
    };
    let bw2 = style.border_inset() * Fixed::from_int(2);
    let (iw, ih) = match picker.mode {
        ColorPickerMode::Inline => (
            Fixed::from_int(220),
            if picker.show_alpha {
                Fixed::from_int(210)
            } else {
                Fixed::from_int(190)
            },
        ),
        ColorPickerMode::Popover => (Fixed::from_int(108), Fixed::from_int(28)),
    };
    node.set_intrinsic_size(iw + bw2, ih + bw2);
}

pub(crate) use color_picker_popup_render::declaration as popup_view_declaration;
pub(crate) use color_picker_render::declaration as view_declaration;

fn resolve_panel_cursor(
    world: &World,
    visual_entity: Entity,
    show_alpha: bool,
    pointer_pos: Option<(Fixed, Fixed)>,
) -> Option<crate::surface::CursorIcon> {
    let (px, py) = pointer_pos?;
    let rect = world.get::<ComputedRect>(visual_entity)?.0;
    let (local_x, local_y) = super::cell_helpers::tap_local_point(
        visual_entity,
        rect,
        px,
        py,
        &|e| world.get::<Parent>(e).map(|p| p.0),
        &|e| {
            world
                .get::<crate::input::event::scroll::ScrollOffset>(e)
                .copied()
        },
    );
    let geom = panel_geometry(
        Rect::new(Fixed::ZERO, Fixed::ZERO, rect.w, rect.h),
        show_alpha,
    );
    if rect_contains(geom.sv, local_x, local_y) {
        Some(crate::surface::CursorIcon::Crosshair)
    } else if rect_contains(geom.hue, local_x, local_y)
        || geom
            .alpha
            .is_some_and(|a| rect_contains(a, local_x, local_y))
    {
        Some(crate::surface::CursorIcon::Pointer)
    } else if rect_contains(geom.hex_box, local_x, local_y) {
        Some(crate::surface::CursorIcon::Text)
    } else {
        None
    }
}

fn resolve_color_picker_cursor(
    world: &World,
    entity: Entity,
    _is_start: bool,
    enabled: bool,
    pointer_pos: Option<(Fixed, Fixed)>,
) -> Option<crate::surface::CursorIcon> {
    if !enabled {
        return None;
    }
    let picker = world.get::<ColorPicker>(entity)?;
    match picker.mode {
        ColorPickerMode::Popover => Some(crate::surface::CursorIcon::Pointer),
        ColorPickerMode::Inline => {
            resolve_panel_cursor(world, entity, picker.show_alpha, pointer_pos)
        }
    }
}

fn resolve_color_picker_popup_cursor(
    world: &World,
    entity: Entity,
    _is_start: bool,
    enabled: bool,
    pointer_pos: Option<(Fixed, Fixed)>,
) -> Option<crate::surface::CursorIcon> {
    if !enabled {
        return None;
    }
    let popup = world.get::<ColorPickerPopup>(entity)?;
    let picker = world.get::<ColorPicker>(popup.owner)?;
    resolve_panel_cursor(world, entity, picker.show_alpha, pointer_pos)
}

fn resolve_color_picker_active_cursor(world: &World) -> Option<crate::surface::CursorIcon> {
    let storage = world.storage::<ColorPickerState>()?;
    for (entity, state) in storage.iter() {
        if !world.is_alive(entity) {
            continue;
        }
        match state.active_part {
            ActivePart::SvSquare => return Some(crate::surface::CursorIcon::Crosshair),
            ActivePart::HueBar | ActivePart::AlphaBar => {
                return Some(crate::surface::CursorIcon::ColResize);
            }
            ActivePart::None => {}
        }
    }
    None
}

pub fn view() -> crate::ui::View {
    color_picker_render::view()
        .with_leaf_intrinsic(apply_color_picker_intrinsic, true)
        .with_cursor(resolve_color_picker_cursor)
        .with_active_cursor(resolve_color_picker_active_cursor)
        .with_reconcile(|world, entity| {
            ensure_color_popup_synced(world, entity);
            false
        })
        .with_retire(retire_color_picker)
}

pub(crate) fn popup_view() -> crate::ui::View {
    color_picker_popup_render::view().with_cursor(resolve_color_picker_popup_cursor)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/color_picker.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/ui/widgets/color_picker.rs"]
mod kani_proofs;

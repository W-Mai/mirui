//! Draggable numeric input (`DragValue`) with inline keyboard text editing,
//! configurable range/step/precision, and optional `±` stepper buttons.
//!
//! All formatting, parsing, and text-edit buffering operate on fixed stack
//! buffers for zero steady-state heap allocations and full `no_std` support.

use alloc::borrow::Cow;
use core::fmt::Write as _;

use crate::ecs::{Entity, World};
use crate::input::event::contract::Event as _;
use crate::input::event::focus::{FocusChanged, FocusState, Focusable};
use crate::input::event::gesture::{DragCancel, DragEnd, DragMove, DragStart, Tap};
use crate::input::event::input::{
    KEY_BACKSPACE, KEY_DELETE, KEY_END, KEY_ESCAPE, KEY_HOME, KEY_LEFT, KEY_RETURN, KEY_RIGHT, Key,
    PhysicalKey, TextCommitted,
};
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::types::{Fixed, Point, Rect};
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::{ComputedRect, HitTarget, InteractionFeedback, Parent, Style};

crate::input::event::contract::widget_events! {
    NumberInput;
    ValueChanged as "NumberInputChanged" { value: f32, previous: f32 },
    Committed as "NumberInputCommitted" { value: f32 },
    EditCancelled as "NumberInputCancelled",
}

const EDIT_BUF_CAPACITY: usize = 48;

#[inline]
fn abs_f32(v: f32) -> f32 {
    if v < 0.0 { -v } else { v }
}

#[inline]
fn round_f64_to_i64(v: f64) -> i64 {
    if v >= 0.0 {
        (v + 0.5) as i64
    } else {
        (v - 0.5) as i64
    }
}

#[inline]
fn pow10_u64(precision: u8) -> u64 {
    let mut scale = 1u64;
    let p = precision.min(6);
    let mut i = 0u8;
    while i < p {
        scale *= 10;
        i += 1;
    }
    scale
}

/// Error returned by [`NumberInput::commit_text`] when the input cannot be parsed as a finite number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseNumberError;

/// Format `value` with `precision` decimal digits into a caller-provided stack buffer.
/// Never allocates on the heap and works in `no_std`.
pub fn format_number(value: f32, precision: u8, out: &mut [u8; 64]) -> &str {
    struct SliceWriter<'b> {
        buf: &'b mut [u8],
        len: usize,
    }
    impl core::fmt::Write for SliceWriter<'_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let bytes = s.as_bytes();
            let take = bytes.len().min(self.buf.len().saturating_sub(self.len));
            self.buf[self.len..self.len + take].copy_from_slice(&bytes[..take]);
            self.len += take;
            Ok(())
        }
    }

    let safe = if value.is_finite() { value } else { 0.0 };
    let prec = precision.min(6);
    let scale = pow10_u64(prec);
    let scaled_f64 = f64::from(safe) * scale as f64;
    let mut w = SliceWriter { buf: out, len: 0 };
    if !(-9_000_000_000_000_000_000.0..=9_000_000_000_000_000_000.0).contains(&scaled_f64) {
        let _ = write!(w, "{safe:.0}");
        let len = w.len;
        return core::str::from_utf8(&out[..len]).unwrap_or("0");
    }
    let scaled = round_f64_to_i64(scaled_f64);
    let negative = scaled < 0;
    let abs_scaled = scaled.unsigned_abs();
    let int_part = abs_scaled / scale;
    let frac_part = abs_scaled % scale;

    if negative && abs_scaled != 0 {
        let _ = w.write_char('-');
    }
    if prec == 0 {
        let _ = write!(w, "{int_part}");
    } else {
        let _ = write!(w, "{int_part}.");
        let mut div = scale / 10;
        while div > 0 {
            let digit = ((frac_part / div) % 10) as u8;
            let _ = w.write_char((b'0' + digit) as char);
            div /= 10;
        }
    }
    let len = w.len;
    core::str::from_utf8(&out[..len]).unwrap_or("0")
}

/// Parse a numeric string, trimming surrounding whitespace and optional `prefix`/`suffix`.
pub fn parse_number(input: &str, prefix: &str, suffix: &str) -> Option<f32> {
    let mut s = input.trim();
    if !prefix.is_empty()
        && let Some(stripped) = s.strip_prefix(prefix)
    {
        s = stripped.trim_start();
    }
    if !suffix.is_empty()
        && let Some(stripped) = s.strip_suffix(suffix)
    {
        s = stripped.trim_end();
    }
    let parsed: f32 = s.parse().ok()?;
    parsed.is_finite().then_some(parsed)
}

/// Interactive numeric field combining horizontal drag scrubbing, optional `±` stepper
/// buttons, and click-to-edit keyboard input with `Enter` commit / `Escape` cancel.
#[crate::component]
#[derive(Clone, Debug, PartialEq)]
pub struct NumberInput {
    #[property(constrain = Self::clamp_in_bounds(value, min, max, precision))]
    pub value: f32,
    #[property]
    pub min: f32,
    #[property]
    pub max: f32,
    #[property]
    pub step: f32,
    /// Number of decimal places shown (`0..=6`).
    #[property]
    pub precision: u8,
    /// Value delta per logical pixel of horizontal drag.
    #[property]
    pub drag_speed: f32,
    /// Show left `−` and right `+` step buttons.
    #[property(layout)]
    pub show_steppers: bool,
    #[property(layout)]
    pub prefix: Cow<'static, str>,
    #[property(layout)]
    pub suffix: Cow<'static, str>,
    pub bg_color: ThemedColor,
    pub border_color: ThemedColor,
    #[property]
    pub focus_border_color: ThemedColor,
    pub text_color: ThemedColor,
    #[property]
    pub stepper_color: ThemedColor,
    #[property]
    pub selection_color: ThemedColor,
}

impl Default for NumberInput {
    fn default() -> Self {
        Self::new(0.0, 0.0, 100.0)
    }
}

impl NumberInput {
    pub fn new(value: f32, min: f32, max: f32) -> Self {
        let lo = if min.is_finite() { min } else { 0.0 };
        let hi = if max.is_finite() { max.max(lo) } else { lo };
        let clamped = Self::clamp_raw(value, lo, hi);
        Self {
            value: clamped,
            min: lo,
            max: hi,
            step: 1.0,
            precision: 0,
            drag_speed: 0.25,
            show_steppers: true,
            prefix: Cow::Borrowed(""),
            suffix: Cow::Borrowed(""),
            bg_color: ThemedColor::Token(ColorToken::SurfaceVariant),
            border_color: ThemedColor::Token(ColorToken::Outline),
            focus_border_color: ThemedColor::Token(ColorToken::Primary),
            text_color: ThemedColor::Token(ColorToken::OnSurface),
            stepper_color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
            selection_color: ThemedColor::Token(ColorToken::Primary),
        }
    }

    /// Construct an integer-oriented numeric input (`precision = 0, step = 1.0`).
    pub fn integer(value: i32, min: i32, max: i32) -> Self {
        Self::new(value as f32, min as f32, max as f32)
            .with_step(1.0)
            .with_precision(0)
            .with_drag_speed(0.25)
    }

    pub fn with_step(mut self, step: f32) -> Self {
        if step.is_finite() && step > 0.0 {
            self.step = step;
        }
        self
    }

    pub fn with_precision(mut self, precision: u8) -> Self {
        self.precision = precision.min(6);
        self
    }

    pub fn with_drag_speed(mut self, speed: f32) -> Self {
        if speed.is_finite() && speed > 0.0 {
            self.drag_speed = speed;
        }
        self
    }

    pub const fn with_steppers(mut self, show: bool) -> Self {
        self.show_steppers = show;
        self
    }

    pub fn with_prefix(mut self, prefix: impl Into<Cow<'static, str>>) -> Self {
        self.prefix = prefix.into();
        self
    }

    pub fn with_suffix(mut self, suffix: impl Into<Cow<'static, str>>) -> Self {
        self.suffix = suffix.into();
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

    pub fn build(value: f32, min: f32, max: f32) -> NumberInputBuilder {
        NumberInputBuilder {
            input: NumberInput::new(value, min, max),
            style: (),
            properties: (),
            bindings: (),
        }
    }

    #[inline]
    fn clamp_raw(v: f32, min: f32, max: f32) -> f32 {
        if !min.is_finite() || !max.is_finite() {
            return if v.is_finite() { v } else { 0.0 };
        }
        let lo = min.min(max);
        let hi = min.max(max);
        if !v.is_finite() {
            return lo;
        }
        v.clamp(lo, hi)
    }

    /// Quantize `v` to `precision` decimal places and clamp to `[min, max]`.
    pub fn clamp_in_bounds(v: f32, min: f32, max: f32, precision: u8) -> f32 {
        let clamped = Self::clamp_raw(v, min, max);
        let scale = pow10_u64(precision) as f64;
        let scaled = f64::from(clamped) * scale;
        if !(-9_000_000_000_000_000_000.0..=9_000_000_000_000_000_000.0).contains(&scaled) {
            return clamped;
        }
        let rounded = (round_f64_to_i64(scaled) as f64 / scale) as f32;
        Self::clamp_raw(rounded, min, max)
    }

    /// Quantize `v` to `self.precision` decimal places and clamp to `[min, max]`.
    pub fn clamp_value(&self, v: f32) -> f32 {
        Self::clamp_in_bounds(v, self.min, self.max, self.precision)
    }

    /// Set a new value (clamped & rounded). Returns `Some(ValueChanged)` if it changed.
    pub fn set_value(&mut self, value: f32) -> Option<ValueChanged> {
        let previous = self.value;
        let next = self.clamp_value(value);
        if abs_f32(next - previous) <= f32::EPSILON {
            self.value = next;
            None
        } else {
            self.value = next;
            Some(ValueChanged {
                value: next,
                previous,
            })
        }
    }

    /// Step by `steps * self.step` (e.g. `1.0` or `-1.0`, or `0.1` for fine adjustment).
    pub fn step_by(&mut self, steps: f32) -> Option<ValueChanged> {
        self.set_value(self.value + steps * self.step)
    }

    /// Apply a horizontal drag delta (in logical pixels) relative to `base_value`.
    pub fn apply_drag_from(
        &mut self,
        base_value: f32,
        total_dx_px: Fixed,
        fine: bool,
    ) -> Option<ValueChanged> {
        let factor = if fine { 0.1 } else { 1.0 };
        let delta = total_dx_px.to_f32() * self.drag_speed * factor;
        self.set_value(base_value + delta)
    }

    /// Parse `text` (respecting `prefix`/`suffix`) and apply it if valid.
    pub fn commit_text(&mut self, text: &str) -> Result<Option<ValueChanged>, ParseNumberError> {
        let parsed = parse_number(text, &self.prefix, &self.suffix).ok_or(ParseNumberError)?;
        Ok(self.set_value(parsed))
    }

    /// Format the current value (with `prefix` and `suffix`) into a stack buffer.
    pub fn format_display<'a>(&self, out: &'a mut [u8; 64]) -> &'a str {
        let mut num_buf = [0u8; 64];
        let num = format_number(self.value, self.precision, &mut num_buf);
        let mut len = 0usize;
        for part in [self.prefix.as_ref(), num, self.suffix.as_ref()] {
            let remaining = out.len().saturating_sub(len);
            if remaining == 0 {
                break;
            }
            let mut take = part.len().min(remaining);
            while take > 0 && !part.is_char_boundary(take) {
                take -= 1;
            }
            out[len..len + take].copy_from_slice(&part.as_bytes()[..take]);
            len += take;
        }
        core::str::from_utf8(&out[..len]).unwrap_or("0")
    }
}

pub struct NumberInputBuilder<P = (), B = (), S = ()> {
    input: NumberInput,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> NumberInputBuilder<P, B, S> {
    pub fn step(mut self, step: f32) -> Self {
        self.input = self.input.with_step(step);
        self
    }

    pub fn precision(mut self, precision: u8) -> Self {
        self.input = self.input.with_precision(precision);
        self
    }

    pub fn drag_speed(mut self, speed: f32) -> Self {
        self.input = self.input.with_drag_speed(speed);
        self
    }

    pub fn show_steppers(mut self, show: bool) -> Self {
        self.input.show_steppers = show;
        self
    }

    pub fn prefix(mut self, prefix: impl Into<Cow<'static, str>>) -> Self {
        self.input = self.input.with_prefix(prefix);
        self
    }

    pub fn suffix(mut self, suffix: impl Into<Cow<'static, str>>) -> Self {
        self.input = self.input.with_suffix(suffix);
        self
    }

    pub fn bg_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.input.bg_color = color.into();
        self
    }

    pub fn border_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.input.border_color = color.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(NumberInputBuilder, NumberInput, data(input));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for NumberInputBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.input);
        ((self.style, self.properties), self.bindings)
    }
}

/// Stack-backed transient interaction state (zero heap allocations).
#[derive(Clone, Copy, Debug)]
pub(crate) struct NumberInputState {
    editing: bool,
    select_all: bool,
    buf: [u8; EDIT_BUF_CAPACITY],
    len: u8,
    cursor: u8,
    dragging: bool,
    drag_start_x: Fixed,
    drag_start_value: f32,
}

impl Default for NumberInputState {
    fn default() -> Self {
        Self {
            editing: false,
            select_all: false,
            buf: [0u8; EDIT_BUF_CAPACITY],
            len: 0,
            cursor: 0,
            dragging: false,
            drag_start_x: Fixed::ZERO,
            drag_start_value: 0.0,
        }
    }
}

impl crate::ecs::Component for NumberInputState {}

impl NumberInputState {
    pub(crate) fn is_editing(&self) -> bool {
        self.editing
    }

    pub(crate) fn edit_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..usize::from(self.len)]).unwrap_or("")
    }

    fn begin_edit(&mut self, value: f32, precision: u8) {
        let mut tmp = [0u8; 64];
        let text = format_number(value, precision, &mut tmp);
        let bytes = text.as_bytes();
        let n = bytes.len().min(EDIT_BUF_CAPACITY);
        self.buf[..n].copy_from_slice(&bytes[..n]);
        self.len = n as u8;
        self.cursor = n as u8;
        self.select_all = true;
        self.editing = true;
        self.dragging = false;
    }

    fn clear_edit(&mut self) {
        self.editing = false;
        self.select_all = false;
        self.len = 0;
        self.cursor = 0;
    }

    fn insert_text(&mut self, text: &str) -> bool {
        let mut changed = false;
        for b in text.bytes() {
            let allowed = b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.');
            if !allowed {
                continue;
            }
            if self.select_all {
                self.len = 0;
                self.cursor = 0;
                self.select_all = false;
            }
            let len = usize::from(self.len);
            if len >= EDIT_BUF_CAPACITY {
                break;
            }
            let pos = usize::from(self.cursor).min(len);
            self.buf.copy_within(pos..len, pos + 1);
            self.buf[pos] = b;
            self.len = (len + 1) as u8;
            self.cursor = (pos + 1) as u8;
            changed = true;
        }
        changed
    }

    fn backspace(&mut self) -> bool {
        if self.select_all {
            self.len = 0;
            self.cursor = 0;
            self.select_all = false;
            return true;
        }
        let pos = usize::from(self.cursor);
        let len = usize::from(self.len);
        if pos == 0 || len == 0 {
            return false;
        }
        self.buf.copy_within(pos..len, pos - 1);
        self.len = (len - 1) as u8;
        self.cursor = (pos - 1) as u8;
        true
    }

    fn delete_forward(&mut self) -> bool {
        if self.select_all {
            self.len = 0;
            self.cursor = 0;
            self.select_all = false;
            return true;
        }
        let pos = usize::from(self.cursor);
        let len = usize::from(self.len);
        if pos >= len {
            return false;
        }
        self.buf.copy_within(pos + 1..len, pos);
        self.len = (len - 1) as u8;
        true
    }
}

#[inline]
fn stepper_width(rect: Rect, show_steppers: bool) -> Fixed {
    if !show_steppers || rect.w < Fixed::from_int(56) {
        return Fixed::ZERO;
    }
    rect.h.min(Fixed::from_int(22)).max(Fixed::from_int(14))
}

#[crate::event]
fn number_input_attach(entity: entity!(), inputs: query!(NumberInput), commands: commands!()) {
    if inputs.get(entity).is_none() {
        return;
    }
    commands.apply(entity, (), |world, entity, ()| {
        world.insert(entity, HitTarget);
        world.insert(entity, InteractionFeedback);
        world.insert(entity, Focusable);
        if !world.has::<NumberInputState>(entity) {
            world.insert(entity, NumberInputState::default());
        }
        world.insert(entity, crate::input::event::scroll::TouchAction::PanY);
        let _ = crate::input::event::runtime::install_listener(
            world,
            entity,
            crate::input::event::listeners::ListenerSelector::new(FocusChanged::EVENT, |_, _| true),
            number_input_focus::callback::<crate::input::event::callback::NodeContext>(),
        );
        Ok(())
    });
}

#[crate::event]
fn number_input_tap(
    node: entity!(),
    input: event!(Tap),
    rows: query!(NumberInput, ComputedRect),
    parents: query!(Parent),
    scrolls: query!(crate::input::event::scroll::ScrollOffset),
    commands: commands!(),
) -> bool {
    let Some((ni, rect)) = rows.get(node) else {
        return false;
    };
    let (local_x, _) = super::cell_helpers::tap_local_point(
        node,
        rect.0,
        input.x,
        input.y,
        &|e| parents.get(e).map(|p| p.0),
        &|e| scrolls.get(e).copied(),
    );
    let sw = stepper_width(rect.0, ni.show_steppers);
    if sw > Fixed::ZERO && local_x < sw {
        commands.apply(node, (), |world, entity, ()| {
            if let Some(st) = world.get_mut::<NumberInputState>(entity) {
                st.clear_edit();
            }
            if let Some(ev) = world
                .get_mut::<NumberInput>(entity)
                .and_then(|n| n.step_by(-1.0))
            {
                world.invalidate_visual(entity);
                let _ = crate::input::event::emission::submit(world, entity, ev);
            }
            Ok(())
        });
        return true;
    }
    if sw > Fixed::ZERO && local_x >= rect.0.w - sw {
        commands.apply(node, (), |world, entity, ()| {
            if let Some(st) = world.get_mut::<NumberInputState>(entity) {
                st.clear_edit();
            }
            if let Some(ev) = world
                .get_mut::<NumberInput>(entity)
                .and_then(|n| n.step_by(1.0))
            {
                world.invalidate_visual(entity);
                let _ = crate::input::event::emission::submit(world, entity, ev);
            }
            Ok(())
        });
        return true;
    }

    commands.apply(node, (), |world, entity, ()| {
        let Some((value, precision)) = world
            .get::<NumberInput>(entity)
            .map(|ni| (ni.value, ni.precision))
        else {
            return Ok(());
        };
        if let Some(focus) = world.resource_mut::<FocusState>() {
            focus.focused = Some(entity);
        }
        let state = world.get_mut::<NumberInputState>(entity);
        if let Some(st) = state {
            if !st.editing {
                st.begin_edit(value, precision);
            }
        } else {
            let mut st = NumberInputState::default();
            st.begin_edit(value, precision);
            world.insert(entity, st);
        }
        world.invalidate_visual(entity);
        Ok(())
    });
    true
}

#[crate::event]
fn number_input_drag_start(
    node: entity!(),
    input: event!(DragStart),
    rows: query!(NumberInput, optional NumberInputState),
    commands: commands!(),
) -> bool {
    let Some((ni, state)) = rows.get(node) else {
        return false;
    };
    if state.is_some_and(NumberInputState::is_editing) {
        return false;
    }
    let start_val = ni.value;
    let start_x = input.x;
    commands.apply(node, (start_x, start_val), |world, entity, (sx, sv)| {
        if let Some(st) = world.get_mut::<NumberInputState>(entity) {
            st.dragging = true;
            st.drag_start_x = sx;
            st.drag_start_value = sv;
        } else {
            world.insert(
                entity,
                NumberInputState {
                    dragging: true,
                    drag_start_x: sx,
                    drag_start_value: sv,
                    ..Default::default()
                },
            );
        }
        Ok(())
    });
    true
}

#[crate::event]
fn number_input_drag_move(
    node: entity!(),
    input: event!(DragMove),
    rows: query!(NumberInput, optional NumberInputState),
    commands: commands!(),
) -> bool {
    let Some((_, state)) = rows.get(node) else {
        return false;
    };
    if state.is_some_and(NumberInputState::is_editing) {
        return false;
    }
    let cur_x = input.x;
    commands.apply(node, cur_x, |world, entity, cx| {
        let Some(st) = world.get::<NumberInputState>(entity).copied() else {
            return Ok(());
        };
        if !st.dragging {
            return Ok(());
        }
        let total_dx = cx - st.drag_start_x;
        let fine = world
            .resource::<crate::input::event::KeyboardState>()
            .is_some_and(|kb| kb.modifiers().shift);
        if let Some(ev) = world
            .get_mut::<NumberInput>(entity)
            .and_then(|ni| ni.apply_drag_from(st.drag_start_value, total_dx, fine))
        {
            world.invalidate_visual(entity);
            let _ = crate::input::event::emission::submit(world, entity, ev);
        }
        Ok(())
    });
    true
}

#[crate::event]
fn number_input_drag_end(node: entity!(), _input: event!(DragEnd), commands: commands!()) {
    commands.apply(node, (), |world, entity, ()| {
        if let Some(st) = world.get_mut::<NumberInputState>(entity) {
            st.dragging = false;
        }
        if let Some(val) = world.get::<NumberInput>(entity).map(|n| n.value) {
            let _ = crate::input::event::emission::submit(world, entity, Committed { value: val });
        }
        Ok(())
    });
}

#[crate::event]
fn number_input_drag_cancel(node: entity!(), _input: event!(DragCancel), commands: commands!()) {
    commands.apply(node, (), |world, entity, ()| {
        if let Some(st) = world.get_mut::<NumberInputState>(entity) {
            let original = st.drag_start_value;
            let was_dragging = st.dragging;
            st.dragging = false;
            if was_dragging
                && let Some(ev) = world
                    .get_mut::<NumberInput>(entity)
                    .and_then(|n| n.set_value(original))
            {
                world.invalidate_visual(entity);
                let _ = crate::input::event::emission::submit(world, entity, ev);
            }
        }
        Ok(())
    });
}

#[crate::event]
fn number_input_text(
    node: entity!(),
    event: event!(TextCommitted),
    rows: query!(NumberInput, optional NumberInputState),
    commands: commands!(),
) -> bool {
    let Some((_, state)) = rows.get(node) else {
        return false;
    };
    if !state.is_some_and(NumberInputState::is_editing) {
        return false;
    }
    let mut copy = [0u8; 16];
    let mut n = 0usize;
    for &b in event.text().as_bytes() {
        if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.') {
            if n >= copy.len() {
                break;
            }
            copy[n] = b;
            n += 1;
        }
    }
    if n == 0 {
        return true;
    }
    commands.apply(node, (copy, n), |world, entity, (buf, len)| {
        if let Some(st) = world.get_mut::<NumberInputState>(entity)
            && let Ok(s) = core::str::from_utf8(&buf[..len])
            && st.insert_text(s)
        {
            world.invalidate_visual(entity);
        }
        Ok(())
    });
    true
}

#[crate::event]
fn number_input_key(
    node: entity!(),
    event: event!(Key),
    rows: query!(NumberInput, optional NumberInputState),
    commands: commands!(),
) -> bool {
    let Some((_, state)) = rows.get(node) else {
        return false;
    };
    let editing = state.is_some_and(NumberInputState::is_editing);
    let mods = event.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }

    let is_enter = event.code == KEY_RETURN
        || matches!(
            event.physical,
            Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter)
        );
    let is_escape = event.code == KEY_ESCAPE || matches!(event.physical, Some(PhysicalKey::Escape));

    if editing {
        let is_bs =
            event.code == KEY_BACKSPACE || matches!(event.physical, Some(PhysicalKey::Backspace));
        let is_del =
            event.code == KEY_DELETE || matches!(event.physical, Some(PhysicalKey::Delete));
        let is_left =
            event.code == KEY_LEFT || matches!(event.physical, Some(PhysicalKey::ArrowLeft));
        let is_right =
            event.code == KEY_RIGHT || matches!(event.physical, Some(PhysicalKey::ArrowRight));
        let is_home = event.code == KEY_HOME || matches!(event.physical, Some(PhysicalKey::Home));
        let is_end = event.code == KEY_END || matches!(event.physical, Some(PhysicalKey::End));
        if !(is_enter || is_escape || is_bs || is_del || is_left || is_right || is_home || is_end) {
            return false;
        }
        if !event.pressed {
            return true;
        }
        commands.apply(node, *event, |world, entity, key| {
            let is_enter = key.code == KEY_RETURN
                || matches!(
                    key.physical,
                    Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter)
                );
            let is_escape =
                key.code == KEY_ESCAPE || matches!(key.physical, Some(PhysicalKey::Escape));
            if is_enter {
                commit_edit_in_world(world, entity);
            } else if is_escape {
                if let Some(st) = world.get_mut::<NumberInputState>(entity) {
                    st.clear_edit();
                }
                world.invalidate_visual(entity);
                let _ = crate::input::event::emission::submit(world, entity, EditCancelled);
            } else if let Some(st) = world.get_mut::<NumberInputState>(entity) {
                let changed = if key.code == KEY_BACKSPACE
                    || matches!(key.physical, Some(PhysicalKey::Backspace))
                {
                    st.backspace()
                } else if key.code == KEY_DELETE
                    || matches!(key.physical, Some(PhysicalKey::Delete))
                {
                    st.delete_forward()
                } else if key.code == KEY_LEFT
                    || matches!(key.physical, Some(PhysicalKey::ArrowLeft))
                {
                    st.select_all = false;
                    let prev = st.cursor;
                    st.cursor = st.cursor.saturating_sub(1);
                    st.cursor != prev
                } else if key.code == KEY_RIGHT
                    || matches!(key.physical, Some(PhysicalKey::ArrowRight))
                {
                    st.select_all = false;
                    let prev = st.cursor;
                    st.cursor = (st.cursor + 1).min(st.len);
                    st.cursor != prev
                } else if key.code == KEY_HOME || matches!(key.physical, Some(PhysicalKey::Home)) {
                    st.select_all = false;
                    let prev = st.cursor;
                    st.cursor = 0;
                    st.cursor != prev
                } else if key.code == KEY_END || matches!(key.physical, Some(PhysicalKey::End)) {
                    st.select_all = false;
                    let prev = st.cursor;
                    st.cursor = st.len;
                    st.cursor != prev
                } else {
                    false
                };
                if changed {
                    world.invalidate_visual(entity);
                }
            }
            Ok(())
        });
        return true;
    }

    let step_dir: Option<f32> = match (event.physical, event.code) {
        (Some(PhysicalKey::ArrowUp | PhysicalKey::ArrowRight), _) | (_, KEY_RIGHT) => Some(1.0),
        (Some(PhysicalKey::ArrowDown | PhysicalKey::ArrowLeft), _) | (_, KEY_LEFT) => Some(-1.0),
        _ => None,
    };
    let is_home = event.code == KEY_HOME || matches!(event.physical, Some(PhysicalKey::Home));
    let is_end = event.code == KEY_END || matches!(event.physical, Some(PhysicalKey::End));
    let is_space =
        event.code == u32::from(b' ') || matches!(event.physical, Some(PhysicalKey::Space));

    if step_dir.is_none() && !is_home && !is_end && !is_enter && !is_space {
        return false;
    }
    if !event.pressed {
        return true;
    }

    let fine = mods.shift;
    commands.apply(
        node,
        (step_dir, is_home, is_end, is_enter || is_space, fine),
        |world, entity, (dir, home, end, start_edit, fine)| {
            if start_edit {
                if let Some((value, precision)) = world
                    .get::<NumberInput>(entity)
                    .map(|ni| (ni.value, ni.precision))
                {
                    if let Some(st) = world.get_mut::<NumberInputState>(entity) {
                        st.begin_edit(value, precision);
                    }
                    world.invalidate_visual(entity);
                }
                return Ok(());
            }
            let ev = world.get_mut::<NumberInput>(entity).and_then(|ni| {
                if let Some(d) = dir {
                    ni.step_by(if fine { d * 0.1 } else { d })
                } else if home {
                    let min = ni.min;
                    ni.set_value(min)
                } else if end {
                    let max = ni.max;
                    ni.set_value(max)
                } else {
                    None
                }
            });
            if let Some(ev) = ev {
                world.invalidate_visual(entity);
                let _ = crate::input::event::emission::submit(world, entity, ev);
            }
            Ok(())
        },
    );
    true
}

#[crate::event]
fn number_input_focus(node: entity!(), event: event!(FocusChanged), commands: commands!()) {
    if !event.focused {
        commands.apply(node, (), |world, entity, ()| {
            if world
                .get::<NumberInputState>(entity)
                .is_some_and(NumberInputState::is_editing)
            {
                commit_edit_in_world(world, entity);
            }
            Ok(())
        });
    }
}

fn commit_edit_in_world(world: &mut World, entity: Entity) {
    let Some(st) = world.get::<NumberInputState>(entity).copied() else {
        return;
    };
    if !st.editing {
        return;
    }
    let text = st.edit_str();
    let changed = world
        .get_mut::<NumberInput>(entity)
        .and_then(|ni| ni.commit_text(text).ok().flatten());
    if let Some(st_mut) = world.get_mut::<NumberInputState>(entity) {
        st_mut.clear_edit();
    }
    world.invalidate_visual(entity);
    if let Some(ev) = changed {
        let _ = crate::input::event::emission::submit(world, entity, ev);
    }
    if let Some(val) = world.get::<NumberInput>(entity).map(|n| n.value) {
        let _ = crate::input::event::emission::submit(world, entity, Committed { value: val });
    }
}

#[crate::view(
    component = NumberInput,
    name = "NumberInput",
    priority = 60,
    attach = number_input_attach::callback(),
    input = (
        number_input_tap::callback(),
        number_input_drag_start::callback(),
        number_input_drag_move::callback(),
        number_input_drag_end::callback(),
        number_input_drag_cancel::callback(),
        number_input_text::callback(),
        number_input_key::callback(),
    )
)]
fn number_input_render(
    node: entity!(),
    rows: query!(NumberInput, optional NumberInputState),
    focus: res!(optional FocusState),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some((ni, state_opt)) = rows.get(node) else {
        return;
    };
    let rect = paint.rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let wstate = paint.state();
    let focused = focus.as_deref().and_then(|f| f.focused) == Some(node);
    let editing = state_opt.is_some_and(NumberInputState::is_editing);
    let radius = if paint.style().border_radius > Fixed::ZERO {
        paint.style().border_radius
    } else {
        Fixed::from_int(4)
    };
    let bg = ni.bg_color.resolve_in(&theme, wstate);
    let border = if editing || focused {
        ni.focus_border_color.resolve_in(&theme, wstate)
    } else {
        ni.border_color.resolve_in(&theme, wstate)
    };
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: bg,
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
    let sw = stepper_width(rect, ni.show_steppers);
    let text_color = ni.text_color.resolve_in(&theme, wstate);
    let step_color = ni.stepper_color.resolve_in(&theme, wstate);
    let sel_color = ni.selection_color.resolve_in(&theme, wstate);

    let fonts_opt = fonts.as_deref();
    let lh = super::cell_helpers::paint_line_height(fonts_opt, paint);
    let is_tui = lh <= Fixed::ONE;
    let ty = rect.y + ((rect.h - lh) / Fixed::from_int(2)).max(Fixed::ZERO);

    if sw > Fixed::ZERO {
        let left_div = Rect::new(
            rect.x + sw,
            rect.y + Fixed::from_int(3),
            Fixed::ONE,
            (rect.h - Fixed::from_int(6)).max(Fixed::ZERO),
        );
        let right_div = Rect::new(
            rect.x + rect.w - sw,
            rect.y + Fixed::from_int(3),
            Fixed::ONE,
            (rect.h - Fixed::from_int(6)).max(Fixed::ZERO),
        );
        let outline = theme.resolve_in(ColorToken::Outline, wstate);
        paint.draw_clipped(
            &DrawCommand::Fill {
                area: left_div,
                transform: paint.transform(),
                quad: paint.quad_for(left_div),
                color: outline,
                radius: Fixed::ZERO,
                opa: 140,
            },
            clip,
        );
        paint.draw_clipped(
            &DrawCommand::Fill {
                area: right_div,
                transform: paint.transform(),
                quad: paint.quad_for(right_div),
                color: outline,
                radius: Fixed::ZERO,
                opa: 140,
            },
            clip,
        );
        let mw = {
            let typo = paint.typography();
            super::cell_helpers::measure_inline_text(
                fonts_opt,
                Some(typo.font_stack),
                typo.font_size,
                "-",
                is_tui,
            )
        };
        let mx = rect.x + ((sw - mw) / Fixed::from_int(2)).max(Fixed::ZERO);
        super::cell_helpers::draw_inline_text(
            paint,
            fonts_opt,
            "-",
            Point::new(mx, ty),
            step_color,
            clip,
            is_tui,
        );
        let pw = {
            let typo = paint.typography();
            super::cell_helpers::measure_inline_text(
                fonts_opt,
                Some(typo.font_stack),
                typo.font_size,
                "+",
                is_tui,
            )
        };
        let px = rect.x + rect.w - sw + ((sw - pw) / Fixed::from_int(2)).max(Fixed::ZERO);
        super::cell_helpers::draw_inline_text(
            paint,
            fonts_opt,
            "+",
            Point::new(px, ty),
            step_color,
            clip,
            is_tui,
        );
    }

    let center_rect = Rect::new(
        rect.x + sw + Fixed::from_int(4),
        rect.y,
        (rect.w - sw * Fixed::from_int(2) - Fixed::from_int(8)).max(Fixed::ZERO),
        rect.h,
    );
    let Some(center_clip) = clip.intersect(&center_rect) else {
        return;
    };

    let mut disp_buf = [0u8; 64];
    let text = if editing {
        state_opt.map_or("", NumberInputState::edit_str)
    } else {
        ni.format_display(&mut disp_buf)
    };

    let tw = {
        let typo = paint.typography();
        super::cell_helpers::measure_inline_text(
            fonts_opt,
            Some(typo.font_stack),
            typo.font_size,
            text,
            is_tui,
        )
    };
    let tx = if editing {
        center_rect.x
    } else {
        center_rect.x + ((center_rect.w - tw) / Fixed::from_int(2)).max(Fixed::ZERO)
    };

    if editing && state_opt.is_some_and(|s| s.select_all) && tw > Fixed::ZERO {
        let sel_rect = Rect::new(tx, ty, tw.min(center_rect.w), lh);
        paint.draw_clipped(
            &DrawCommand::Fill {
                area: sel_rect,
                transform: paint.transform(),
                quad: paint.quad_for(sel_rect),
                color: sel_color,
                radius: Fixed::from_int(2),
                opa: 80,
            },
            center_clip,
        );
    }

    super::cell_helpers::draw_inline_text(
        paint,
        fonts_opt,
        text,
        Point::new(tx, ty),
        text_color,
        center_clip,
        is_tui,
    );

    if editing && let Some(st) = state_opt {
        let prefix_str = &text[..usize::from(st.cursor).min(text.len())];
        let cx_off = {
            let typo = paint.typography();
            super::cell_helpers::measure_inline_text(
                fonts_opt,
                Some(typo.font_stack),
                typo.font_size,
                prefix_str,
                is_tui,
            )
        };
        let caret = Rect::new(tx + cx_off, ty, Fixed::ONE, lh);
        paint.draw_clipped(
            &DrawCommand::Fill {
                area: caret,
                transform: paint.transform(),
                quad: paint.quad_for(caret),
                color: text_color,
                radius: Fixed::ZERO,
                opa: 255,
            },
            center_clip,
        );
    }
}

fn apply_number_input_intrinsic(
    world: &World,
    entity: Entity,
    style: &Style,
    _layout: &crate::ui::layout::LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    if node.intrinsic_width().is_some()
        || node.intrinsic_height().is_some()
        || !world.has::<NumberInput>(entity)
    {
        return;
    }
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
    let bw2 = style.border_inset() * Fixed::from_int(2);
    let ih = if lh <= Fixed::ONE {
        Fixed::ONE
    } else {
        (lh + Fixed::from_int(10)).max(Fixed::from_int(28))
    };
    let iw = if lh <= Fixed::ONE {
        Fixed::from_int(12)
    } else {
        Fixed::from_int(110)
    };
    node.set_intrinsic_size(iw + bw2, ih + bw2);
}

pub(crate) use number_input_render::declaration as view_declaration;

fn resolve_number_input_cursor(
    world: &World,
    entity: Entity,
    _is_start: bool,
    enabled: bool,
    pointer_pos: Option<(Fixed, Fixed)>,
) -> Option<crate::surface::CursorIcon> {
    if !enabled {
        return None;
    }
    if world
        .get::<NumberInputState>(entity)
        .is_some_and(NumberInputState::is_editing)
    {
        return Some(crate::surface::CursorIcon::Text);
    }
    if let (Some((px, py)), Some(ni), Some(rect)) = (
        pointer_pos,
        world.get::<NumberInput>(entity),
        world.get::<ComputedRect>(entity),
    ) {
        let sw = stepper_width(rect.0, ni.show_steppers);
        if sw > Fixed::ZERO {
            let (local_x, _) = super::cell_helpers::tap_local_point(
                entity,
                rect.0,
                px,
                py,
                &|e| world.get::<Parent>(e).map(|p| p.0),
                &|e| {
                    world
                        .get::<crate::input::event::scroll::ScrollOffset>(e)
                        .copied()
                },
            );
            if local_x < sw || local_x >= rect.0.w - sw {
                return Some(crate::surface::CursorIcon::Pointer);
            }
        }
    }
    Some(crate::surface::CursorIcon::ColResize)
}

fn resolve_number_input_active_cursor(world: &World) -> Option<crate::surface::CursorIcon> {
    let storage = world.storage::<NumberInputState>()?;
    storage
        .iter()
        .any(|(entity, state)| state.dragging && world.is_alive(entity))
        .then_some(crate::surface::CursorIcon::ColResize)
}

pub fn view() -> crate::ui::View {
    number_input_render::view()
        .with_leaf_intrinsic(apply_number_input_intrinsic, true)
        .with_cursor(resolve_number_input_cursor)
        .with_active_cursor(resolve_number_input_active_cursor)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/number_input.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/ui/widgets/number_input.rs"]
mod kani_proofs;

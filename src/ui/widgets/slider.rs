use crate::ecs::{Entity, World};
use crate::input::event::gesture::{DragCancel, DragEnd, DragMove, DragStart, Tap};
use crate::render::command::DrawCommand;
use crate::types::{Fixed, Rect};
use crate::ui::ComputedRect;
use crate::ui::property::PropertyChange;
use crate::ui::theme::{ColorToken, ThemedColor};

crate::input::event::contract::widget_events! {
    Slider;
    ValueChanged as "SliderValueChanged" { new: Fixed, old: Fixed },
    DragStarted as "SliderDragStarted",
    DragEnded as "SliderDragEnded",
    DragCancelled as "SliderDragCancelled",
}

#[mirui::native(component)]
#[crate::component]
#[derive(Clone)]
pub struct Slider {
    #[property(constrain = Self::clamp_value(value, min, max))]
    pub value: Fixed,
    #[property]
    pub min: Fixed,
    #[property]
    pub max: Fixed,
    pub track_color: ThemedColor,
    pub fill_color: ThemedColor,
    pub thumb_color: ThemedColor,
}

impl Slider {
    fn clamp_value(value: Fixed, min: Fixed, max: Fixed) -> Fixed {
        value.clamp(min.min(max), min.max(max))
    }
}

#[mirui::native]
impl Default for Slider {
    fn default() -> Self {
        Self::new(Fixed::ZERO, Fixed::ONE)
    }
}

#[mirui::native]
impl Slider {
    pub fn new(min: Fixed, max: Fixed) -> Self {
        Self {
            value: min,
            min,
            max,
            track_color: ThemedColor::Token(ColorToken::SurfaceVariant),
            fill_color: ThemedColor::Token(ColorToken::Primary),
            thumb_color: ThemedColor::Token(ColorToken::OnPrimary),
        }
    }

    pub fn with_track_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.track_color = color.into();
        self
    }

    pub fn with_fill_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.fill_color = color.into();
        self
    }

    pub fn with_thumb_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.thumb_color = color.into();
        self
    }

    #[native(no_panic = "range is checked for zero before dividing")]
    pub fn ratio(&self) -> Fixed {
        let range = self.max - self.min;
        if range == Fixed::ZERO {
            return Fixed::ZERO;
        }
        ((self.value - self.min) / range).clamp(Fixed::ZERO, Fixed::ONE)
    }

    pub fn set_ratio(&mut self, ratio: Fixed) {
        self.update_value(self.value_from_ratio(ratio));
    }

    fn value_from_ratio(&self, ratio: Fixed) -> Fixed {
        let clamped = ratio.clamp(Fixed::ZERO, Fixed::ONE);
        self.min + clamped * (self.max - self.min)
    }

    pub(crate) fn update_value(&mut self, value: Fixed) -> PropertyChange {
        let old = self.value;
        let new = Self::clamp_value(value, self.min, self.max);
        if old == new {
            PropertyChange::Unchanged
        } else {
            self.value = new;
            PropertyChange::Visual
        }
    }

    #[native(skip)]
    pub fn build(min: impl Into<Fixed>, max: impl Into<Fixed>) -> SliderBuilder {
        SliderBuilder {
            slider: Slider::new(min.into(), max.into()),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct SliderBuilder<P = (), B = (), S = ()> {
    slider: Slider,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> SliderBuilder<P, B, S> {
    /// Applied with the final range when the slider is mounted.
    pub fn value(mut self, value: impl Into<Fixed>) -> Self {
        self.slider.value = value.into();
        self
    }

    pub fn track_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.slider.track_color = color.into();
        self
    }

    pub fn fill_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.slider.fill_color = color.into();
        self
    }

    pub fn thumb_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.slider.thumb_color = color.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(SliderBuilder, Slider, data(slider));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for SliderBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.slider);

        ((self.style, self.properties), self.bindings)
    }
}

/// Right edge of the fill bar, measured from the track's left edge.
/// Held equal to `knob_center_offset` so the round knob always covers
/// the fill's square right edge.
fn fill_width(ratio: Fixed, track_w: Fixed, thumb_size: Fixed) -> Fixed {
    ratio * (track_w - thumb_size) + thumb_size / Fixed::from_int(2)
}

/// Knob centre, measured from the track's left edge. The knob travels
/// the usable track (full width minus its own diameter).
fn knob_center_offset(ratio: Fixed, track_w: Fixed, thumb_size: Fixed) -> Fixed {
    ratio * (track_w - thumb_size) + thumb_size / Fixed::from_int(2)
}

#[crate::view(
    component = Slider,
    name = "Slider",
    priority = 60,
    attach = slider_attach::callback(),
    input = (slider_tap::callback(), slider_drag::callback(), slider_start::callback(), slider_end::callback(), slider_cancel::callback(), slider_key::callback())
)]
fn slider_render(component: component!(), paint: paint!(), theme: res!(crate::ui::Theme)) {
    let rect = paint.padding_rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let state = paint.state();
    let track_color = component.track_color.resolve_in(&theme, state);
    let fill_color = component.fill_color.resolve_in(&theme, state);
    let thumb_color = component.thumb_color.resolve_in(&theme, state);
    let ratio = component.ratio();
    let cap_radius = rect.h / Fixed::from_int(2);
    let thumb_size = rect.h.min(rect.w);

    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad_for(rect),
        color: track_color,
        radius: cap_radius,
        opa: 255,
    });

    // Capsule clipped to ratio_w; the square right edge sits under the knob.
    let ratio_w = fill_width(ratio, rect.w, thumb_size);
    if ratio_w > Fixed::ZERO {
        let ratio_box = Rect {
            x: rect.x,
            y: rect.y,
            w: ratio_w,
            h: rect.h,
        };
        let ratio_clip = paint.transform().apply_rect_bbox(ratio_box);
        if let Some(fill_clip) = paint.clip().intersect(&ratio_clip) {
            paint.draw_clipped(
                &DrawCommand::Fill {
                    area: rect,
                    transform: paint.transform(),
                    quad: paint.quad_for(rect),
                    color: fill_color,
                    radius: cap_radius,
                    opa: 255,
                },
                fill_clip,
            );
        }
    }

    let thumb_x =
        rect.x + knob_center_offset(ratio, rect.w, thumb_size) - thumb_size / Fixed::from_int(2);
    let thumb_rect = Rect {
        x: thumb_x,
        y: rect.y + (rect.h - thumb_size) / Fixed::from_int(2),
        w: thumb_size,
        h: thumb_size,
    };
    paint.draw(&DrawCommand::Fill {
        area: thumb_rect,
        transform: paint.transform(),
        quad: paint.quad_for(thumb_rect),
        color: thumb_color,
        radius: thumb_size / Fixed::from_int(2),
        opa: 255,
    });
}

fn slider_value(slider: &Slider, rect: Rect, x: Fixed, cell_native: bool) -> ValueChanged {
    // On cell-native TUI sliders (`line_height <= 1`), integer columns `0..w-1` span the
    // full `[0.0, 1.0]` range so clicking or dragging the rightmost cell reaches `max`.
    let denom = if cell_native && rect.w > Fixed::ONE {
        rect.w - Fixed::ONE
    } else {
        rect.w
    };
    let ratio = (x - rect.x).max(Fixed::ZERO) / denom;
    let new = slider.value_from_ratio(ratio);
    ValueChanged {
        new,
        old: slider.value,
    }
}

#[crate::event]
fn slider_tap(
    node: entity!(),
    input: event!(Tap),
    sliders: query!(Slider, ComputedRect, optional crate::ui::Style),
    parents: query!(crate::ui::Parent),
    styles: query!(crate::ui::Style),
    fonts: res!(optional crate::render::font::FontManager),
    commands: commands!(),
) -> bool {
    let Some((slider, rect, style)) = sliders.get(node) else {
        return false;
    };
    let pad = rect
        .0
        .inset_uniform(style.map_or(Fixed::ZERO, crate::ui::Style::border_inset));
    if pad.w <= Fixed::ZERO {
        return false;
    }
    let cell_native = super::cell_helpers::resolve_inherited_event_line_height(
        node,
        &|e| parents.get(e).map(|p| p.0),
        &|e| styles.get(e),
        fonts.as_deref(),
    ) <= Fixed::ONE;
    let changed = slider_value(slider, pad, input.x, cell_native);
    // An interaction takes ownership even at an already clamped endpoint.
    commands.set::<crate::ui::property::prop::SliderValue>(node, changed.new);
    if changed.old != changed.new {
        commands.emit(node, changed);
    }
    true
}

#[crate::event]
fn slider_drag(
    node: entity!(),
    input: event!(DragMove),
    sliders: query!(Slider, ComputedRect, optional crate::ui::Style),
    parents: query!(crate::ui::Parent),
    styles: query!(crate::ui::Style),
    fonts: res!(optional crate::render::font::FontManager),
    commands: commands!(),
) -> bool {
    let Some((slider, rect, style)) = sliders.get(node) else {
        return false;
    };
    let pad = rect
        .0
        .inset_uniform(style.map_or(Fixed::ZERO, crate::ui::Style::border_inset));
    if pad.w <= Fixed::ZERO {
        return false;
    }
    let cell_native = super::cell_helpers::resolve_inherited_event_line_height(
        node,
        &|e| parents.get(e).map(|p| p.0),
        &|e| styles.get(e),
        fonts.as_deref(),
    ) <= Fixed::ONE;
    let changed = slider_value(slider, pad, input.x, cell_native);
    // An interaction takes ownership even at an already clamped endpoint.
    commands.set::<crate::ui::property::prop::SliderValue>(node, changed.new);
    if changed.old != changed.new {
        commands.emit(node, changed);
    }
    true
}

#[crate::event]
fn slider_start(node: entity!(), _input: event!(DragStart), commands: commands!()) {
    commands.emit(node, DragStarted);
}

#[crate::event]
fn slider_end(node: entity!(), _input: event!(DragEnd), commands: commands!()) {
    commands.emit(node, DragEnded);
}

#[crate::event]
fn slider_cancel(node: entity!(), _input: event!(DragCancel), commands: commands!()) {
    commands.emit(node, DragCancelled);
}

#[crate::event]
fn slider_attach(entity: entity!(), commands: commands!()) {
    commands.insert(entity, crate::input::event::scroll::TouchAction::PanY);
}

#[crate::event]
fn slider_key(
    node: entity!(),
    event: event!(crate::input::event::input::Key),
    sliders: query!(Slider),
    commands: commands!(),
) -> bool {
    use crate::input::event::input::{KEY_END, KEY_HOME, KEY_LEFT, KEY_RIGHT, PhysicalKey};

    let Some(slider) = sliders.get(node) else {
        return false;
    };
    let mods = event.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }
    let span = slider.max - slider.min;
    let fine = if mods.shift { 100 } else { 20 };
    let step = span / Fixed::from_int(fine);
    let page = span / Fixed::from_int(10);
    let next = match (event.physical, event.code) {
        (Some(PhysicalKey::ArrowLeft), _) | (_, KEY_LEFT) => Some(slider.value - step),
        (Some(PhysicalKey::ArrowRight), _) | (_, KEY_RIGHT) => Some(slider.value + step),
        (Some(PhysicalKey::PageDown), _) => Some(slider.value - page),
        (Some(PhysicalKey::PageUp), _) => Some(slider.value + page),
        (Some(PhysicalKey::Home), _) | (_, KEY_HOME) => Some(slider.min),
        (Some(PhysicalKey::End), _) | (_, KEY_END) => Some(slider.max),
        _ => None,
    };
    let Some(target) = next else {
        return false;
    };
    if event.pressed {
        let clamped = Slider::clamp_value(target, slider.min, slider.max);
        let old = slider.value;
        commands.set::<crate::ui::property::prop::SliderValue>(node, clamped);
        if clamped != old {
            commands.emit(node, ValueChanged { new: clamped, old });
        }
    }
    true
}

fn apply_leaf_intrinsic(
    world: &World,
    entity: Entity,
    style: &crate::ui::Style,
    _layout: &crate::ui::layout::LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    if node.intrinsic_width().is_some()
        || node.intrinsic_height().is_some()
        || !world.has::<Slider>(entity)
    {
        return;
    }
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
    let aspect = crate::ui::render_system::display_pixel_aspect(world);
    let ih = lh;
    let iw = (lh * Fixed::from_int(8) / aspect)
        .round()
        .max(Fixed::from_int(4));
    let bw2 = style.border_inset() * Fixed::from_int(2);
    node.set_intrinsic_size(iw + bw2, ih + bw2);
}

pub(crate) use slider_render::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    slider_render::view()
        .with_leaf_intrinsic(apply_leaf_intrinsic, true)
        .with_cursor(|_, _, _, enabled, _| enabled.then_some(crate::surface::CursorIcon::Pointer))
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/slider.rs"]
mod tests;

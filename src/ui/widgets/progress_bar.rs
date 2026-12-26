use crate::ecs::{Entity, World};
use crate::input::event::gesture::{DragMove, Tap};
use crate::render::command::DrawCommand;
use crate::types::{Fixed, Rect};
use crate::ui::ComputedRect;
use crate::ui::theme::{ColorToken, ThemedColor};

crate::input::event::contract::widget_events! {
    ProgressBar;
    ValueChanged as "ProgressBarValueChanged" { new: Fixed, old: Fixed },
}

#[mirui::native(component)]
#[crate::component]
#[derive(Clone)]
pub struct ProgressBar {
    /// Filled fraction in `0..=1`.
    pub value: Fixed,
    pub track_color: ThemedColor,
    pub fill_color: ThemedColor,
}

#[mirui::native]
impl Default for ProgressBar {
    fn default() -> Self {
        Self {
            value: Fixed::ZERO,
            track_color: ThemedColor::Token(ColorToken::SurfaceVariant),
            fill_color: ThemedColor::Token(ColorToken::Primary),
        }
    }
}

#[mirui::native]
impl ProgressBar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_track_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.track_color = color.into();
        self
    }

    pub fn with_fill_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.fill_color = color.into();
        self
    }

    #[native(skip)]
    pub fn build() -> ProgressBarBuilder {
        ProgressBarBuilder {
            progress_bar: ProgressBar::new(),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct ProgressBarBuilder<P = (), B = (), S = ()> {
    progress_bar: ProgressBar,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> ProgressBarBuilder<P, B, S> {
    pub fn value(mut self, value: impl Into<Fixed>) -> Self {
        self.progress_bar.value = value.into();
        self
    }

    pub fn track_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.progress_bar.track_color = color.into();
        self
    }

    pub fn fill_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.progress_bar.fill_color = color.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(ProgressBarBuilder, ProgressBar, data(progress_bar));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for ProgressBarBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.progress_bar);

        ((self.style, self.properties), self.bindings)
    }
}

#[crate::view(component = ProgressBar, name = "ProgressBar", priority = 60, input = (progress_tap::callback(), progress_drag::callback()))]
fn progress_bar_render(pb: component!(), theme: res!(crate::ui::Theme), paint: paint!()) {
    let state = paint.state();
    let rect = paint.padding_rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let radius = paint.inner_radius();
    let track_color = pb.track_color.resolve_in(&theme, state);
    let fill_color = pb.fill_color.resolve_in(&theme, state);
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad_for(rect),
        color: track_color,
        radius,
        opa: 255,
    });
    let fill_w = rect.w * pb.value.clamp(Fixed::ZERO, Fixed::ONE);
    if fill_w > Fixed::ZERO {
        let fill_rect = Rect {
            x: rect.x,
            y: rect.y,
            w: fill_w,
            h: rect.h,
        };
        paint.draw(&DrawCommand::Fill {
            area: fill_rect,
            transform: paint.transform(),
            quad: paint.quad_for(fill_rect),
            color: fill_color,
            radius,
            opa: 255,
        });
    }
}

fn compute_progress(
    bar: &ProgressBar,
    rect: Rect,
    x: Fixed,
    cell_native: bool,
) -> Option<ValueChanged> {
    let denom = if cell_native && rect.w > Fixed::ONE {
        rect.w - Fixed::ONE
    } else {
        rect.w
    };
    let new = ((x - rect.x) / denom).clamp(Fixed::ZERO, Fixed::ONE);
    let old = bar.value;
    (old != new).then_some(ValueChanged { old, new })
}

#[crate::event]
fn progress_tap(
    node: entity!(),
    input: event!(Tap),
    bars: query!(mut ProgressBar, ComputedRect, optional crate::ui::Style),
    parents: query!(crate::ui::Parent),
    styles: query!(crate::ui::Style),
    fonts: res!(optional crate::render::font::FontManager),
    commands: commands!(),
) -> bool {
    let Some((mut bar, rect, style)) = bars.get(node) else {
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
    if let Some(change) = compute_progress(&bar, pad, input.x, cell_native) {
        bar.value = change.new;
        commands.emit(node, change);
    }
    true
}

#[crate::event]
fn progress_drag(
    node: entity!(),
    input: event!(DragMove),
    bars: query!(mut ProgressBar, ComputedRect, optional crate::ui::Style),
    parents: query!(crate::ui::Parent),
    styles: query!(crate::ui::Style),
    fonts: res!(optional crate::render::font::FontManager),
    commands: commands!(),
) -> bool {
    let Some((mut bar, rect, style)) = bars.get(node) else {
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
    if let Some(change) = compute_progress(&bar, pad, input.x, cell_native) {
        bar.value = change.new;
        commands.emit(node, change);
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
        || !world.has::<ProgressBar>(entity)
    {
        return;
    }
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
    let aspect = crate::ui::render_system::display_pixel_aspect(world);
    let ih = (lh / Fixed::from_int(2)).round().max(Fixed::ONE);
    let iw = (lh * Fixed::from_int(8) / aspect)
        .round()
        .max(Fixed::from_int(4));
    let bw2 = style.border_inset() * Fixed::from_int(2);
    node.set_intrinsic_size(iw + bw2, ih + bw2);
}

pub(crate) use progress_bar_render::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    progress_bar_render::view().with_leaf_intrinsic(apply_leaf_intrinsic, true)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/progress_bar.rs"]
mod tests;

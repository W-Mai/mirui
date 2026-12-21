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
    let rect = paint.rect();
    let track_color = pb.track_color.resolve_in(&theme, state);
    let fill_color = pb.fill_color.resolve_in(&theme, state);
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: track_color,
        radius: paint.style().border_radius,
        opa: 255,
    });
    let fill_w = rect.w * pb.value.clamp(Fixed::ZERO, Fixed::ONE);
    if fill_w > Fixed::ZERO {
        paint.draw(&DrawCommand::Fill {
            area: Rect {
                x: rect.x,
                y: rect.y,
                w: fill_w,
                h: rect.h,
            },
            transform: paint.transform(),
            quad: paint.quad(),
            color: fill_color,
            radius: paint.style().border_radius,
            opa: 255,
        });
    }
}

fn set_progress(bar: &mut ProgressBar, rect: Rect, x: Fixed) -> Option<ValueChanged> {
    let new = ((x - rect.x) / rect.w).clamp(Fixed::ZERO, Fixed::ONE);
    let old = bar.value;
    bar.value = new;
    (old != new).then_some(ValueChanged { old, new })
}

#[crate::event]
fn progress_tap(
    node: entity!(),
    input: event!(Tap),
    bars: query!(mut ProgressBar, ComputedRect),
    commands: commands!(),
) -> bool {
    let Some((mut bar, rect)) = bars.get(node) else {
        return false;
    };
    if rect.0.w <= Fixed::ZERO {
        return false;
    }
    if let Some(change) = set_progress(&mut bar, rect.0, input.x) {
        commands.emit(node, change);
    }
    true
}

#[crate::event]
fn progress_drag(
    node: entity!(),
    input: event!(DragMove),
    bars: query!(mut ProgressBar, ComputedRect),
    commands: commands!(),
) -> bool {
    let Some((mut bar, rect)) = bars.get(node) else {
        return false;
    };
    if rect.0.w <= Fixed::ZERO {
        return false;
    }
    if let Some(change) = set_progress(&mut bar, rect.0, input.x) {
        commands.emit(node, change);
    }
    true
}

pub(crate) use progress_bar_render::declaration as view_declaration;
pub use progress_bar_render::view;

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/progress_bar.rs"]
mod tests;

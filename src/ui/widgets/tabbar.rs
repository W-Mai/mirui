use crate::anim::Tween;
use crate::ecs::{Entity, World};
use crate::input::event::gesture::Tap;
use crate::render::command::DrawCommand;
use crate::types::{Fixed, Rect};
use crate::ui::ComputedRect;
use crate::ui::theme::{ColorToken, ThemedColor};

crate::input::event::contract::widget_events! {
    TabBar;
    SelectionChanged as "TabBarSelectionChanged" { new: u8, old: u8 },
}

pub(crate) const INDICATOR_TWEEN_MS: u16 = 220;

pub(crate) struct TabIndicatorTween {
    pub(crate) tween: Tween,
}

impl crate::ecs::Component for TabIndicatorTween {}

pub(crate) struct TabBarPrev {
    pub(crate) selected: u8,
}

impl crate::ecs::Component for TabBarPrev {}

/// Horizontal tab bar with N children laid out flex-row.
/// `selected` is the discrete tab index; `indicator_offset` is the
/// continuous (0.0 .. count) position the renderer reads.
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct TabBar {
    #[property(constrain = Self::clamp_index(selected, count))]
    pub selected: u8,
    #[property]
    pub count: u8,
    pub indicator_offset: Fixed,
    pub indicator_color: ThemedColor,
    pub indicator_height: Fixed,
}

impl TabBar {
    fn clamp_index(selected: u8, count: u8) -> u8 {
        selected.min(count.saturating_sub(1))
    }
}

#[mirui::native]
impl Default for TabBar {
    fn default() -> Self {
        Self::new(0)
    }
}

#[mirui::native]
impl TabBar {
    pub fn new(count: u8) -> Self {
        Self {
            selected: 0,
            count,
            indicator_offset: Fixed::ZERO,
            indicator_color: ThemedColor::Token(ColorToken::Primary),
            indicator_height: Fixed::from_int(2),
        }
    }

    pub fn with_indicator_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.indicator_color = color.into();
        self
    }

    pub fn with_indicator_height(mut self, height: impl Into<Fixed>) -> Self {
        self.indicator_height = height.into();
        self
    }

    #[native(skip)]
    pub fn build(count: u8) -> TabBarBuilder {
        TabBarBuilder {
            tab_bar: TabBar::new(count),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct TabBarBuilder<P = (), B = (), S = ()> {
    tab_bar: TabBar,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> TabBarBuilder<P, B, S> {
    /// Initially selected tab, clamped to the tab count.
    pub fn selected(mut self, index: u8) -> Self {
        self.tab_bar.selected = index;
        self
    }

    pub fn indicator_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.tab_bar.indicator_color = color.into();
        self
    }

    pub fn indicator_height(mut self, height: impl Into<Fixed>) -> Self {
        self.tab_bar.indicator_height = height.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(TabBarBuilder, TabBar, data(tab_bar));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for TabBarBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.tab_bar);

        ((self.style, self.properties), self.bindings)
    }
}

#[crate::view(
    component = TabBar,
    name = "TabBar",
    priority = 60,
    input = (tabbar_tap::callback(), tabbar_key::callback())
)]
fn tab_bar_render(tb: component!(), theme: res!(crate::ui::Theme), paint: paint!()) {
    if tb.count == 0 {
        return;
    }
    let state = paint.state();
    let rect = paint.padding_rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let indicator_color = tb.indicator_color.resolve_in(&theme, state);
    let tab_w = rect.w / Fixed::from_int(tb.count as i32);
    let indicator_h = if rect.h >= Fixed::from_int(4) {
        tb.indicator_height.min(rect.h)
    } else {
        Fixed::ONE.min(rect.h)
    };
    let indicator_x = rect.x + tb.indicator_offset * tab_w;
    let indicator_y = rect.y + rect.h - indicator_h;
    let indicator_rect = Rect {
        x: indicator_x,
        y: indicator_y,
        w: tab_w,
        h: indicator_h,
    };
    paint.draw(&DrawCommand::Fill {
        area: indicator_rect,
        transform: paint.transform(),
        quad: paint.quad_for(indicator_rect),
        color: indicator_color,
        radius: Fixed::ZERO,
        opa: 255,
    });
}

/// Tap on a tab: clamp pointer x onto the tab grid, update `selected`,
/// emit `SelectionChanged`, and start the indicator tween toward the
/// new index. The tween itself is driven by `tab_pages_system`.
#[crate::event]
fn tabbar_tap(
    node: entity!(),
    input: event!(Tap),
    tabs: query!(TabBar, ComputedRect, optional crate::ui::Style),
    commands: commands!(),
) -> bool {
    let Some((tab, rect, style)) = tabs.get(node) else {
        return false;
    };
    let pad = rect
        .0
        .inset_uniform(style.map_or(Fixed::ZERO, crate::ui::Style::border_inset));
    if pad.w <= Fixed::ZERO || tab.count == 0 {
        return false;
    }
    let tab_w = pad.w / Fixed::from_int(tab.count as i32);
    if tab_w == Fixed::ZERO {
        return false;
    }
    let idx = ((input.x - pad.x).max(Fixed::ZERO) / tab_w)
        .to_int()
        .clamp(0, tab.count as i32 - 1) as u8;
    let old = tab.selected;
    commands.set::<crate::ui::property::prop::TabBarSelected>(node, idx);
    if old != idx {
        commands.emit(node, SelectionChanged { old, new: idx });
    }
    true
}

#[crate::event]
fn tabbar_key(
    node: entity!(),
    event: event!(crate::input::event::input::Key),
    tabs: query!(TabBar),
    commands: commands!(),
) -> bool {
    use crate::input::event::input::{KEY_END, KEY_HOME, KEY_LEFT, KEY_RIGHT, PhysicalKey};

    let Some(tab) = tabs.get(node) else {
        return false;
    };
    if tab.count == 0 {
        return false;
    }
    let mods = event.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }
    let last = tab.count.saturating_sub(1);
    let next = match (event.physical, event.code) {
        (Some(PhysicalKey::ArrowLeft), _) | (_, KEY_LEFT) => Some(tab.selected.saturating_sub(1)),
        (Some(PhysicalKey::ArrowRight), _) | (_, KEY_RIGHT) => {
            Some(tab.selected.saturating_add(1).min(last))
        }
        (Some(PhysicalKey::Home), _) | (_, KEY_HOME) => Some(0),
        (Some(PhysicalKey::End), _) | (_, KEY_END) => Some(last),
        _ => None,
    };
    let Some(idx) = next else {
        return false;
    };
    if event.pressed {
        let old = tab.selected;
        commands.set::<crate::ui::property::prop::TabBarSelected>(node, idx);
        if old != idx {
            commands.emit(node, SelectionChanged { old, new: idx });
        }
    }
    true
}

pub(crate) use tab_bar_render::declaration as view_declaration;
pub use tab_bar_render::view;

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/tabbar.rs"]
mod tests;

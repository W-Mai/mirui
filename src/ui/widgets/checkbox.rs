use crate::ecs::{Entity, World};
use crate::input::event::gesture::Tap;
use crate::render::command::DrawCommand;
use crate::types::Fixed;
use crate::ui::property::PropertyChange;
use crate::ui::theme::{ColorToken, ThemedColor};

crate::input::event::contract::widget_events! {
    Checkbox;
    Toggled as "CheckboxToggled" { now: bool },
}

#[mirui::native(component)]
#[crate::component]
#[derive(Clone)]
pub struct Checkbox {
    pub checked: bool,
    pub checked_color: ThemedColor,
    pub unchecked_color: ThemedColor,
}

#[mirui::native]
impl Default for Checkbox {
    fn default() -> Self {
        Self {
            checked: false,
            checked_color: ThemedColor::Token(ColorToken::Primary),
            unchecked_color: ThemedColor::Token(ColorToken::SurfaceVariant),
        }
    }
}

#[mirui::native]
impl Checkbox {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_checked_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.checked_color = color.into();
        self
    }

    pub fn with_unchecked_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.unchecked_color = color.into();
        self
    }

    pub fn toggle(&mut self) {
        self.update_checked(!self.checked);
    }

    pub(crate) fn update_checked(&mut self, checked: bool) -> PropertyChange {
        let old = self.checked;
        if old == checked {
            PropertyChange::Unchanged
        } else {
            self.checked = checked;
            PropertyChange::Visual
        }
    }

    #[native(skip)]
    pub fn build() -> CheckboxBuilder {
        CheckboxBuilder {
            checkbox: Checkbox::new(),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct CheckboxBuilder<P = (), B = (), S = ()> {
    checkbox: Checkbox,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> CheckboxBuilder<P, B, S> {
    pub fn checked(mut self, v: bool) -> Self {
        self.checkbox.checked = v;
        self
    }

    pub fn checked_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.checkbox.checked_color = color.into();
        self
    }

    pub fn unchecked_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.checkbox.unchecked_color = color.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(CheckboxBuilder, Checkbox, data(checkbox));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for CheckboxBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.checkbox);

        ((self.style, self.properties), self.bindings)
    }
}

#[crate::view(
    component = Checkbox,
    name = "Checkbox",
    priority = 40,
    input = (checkbox_tap::callback(), checkbox_key::callback())
)]
fn checkbox_render(cb: component!(), theme: res!(crate::ui::Theme), paint: paint!()) {
    let state = paint.state();
    let color = if cb.checked {
        cb.checked_color.resolve_in(&theme, state)
    } else {
        cb.unchecked_color.resolve_in(&theme, state)
    };
    paint.draw(&DrawCommand::Fill {
        area: paint.rect(),
        transform: paint.transform(),
        quad: paint.quad(),
        color,
        radius: paint.border_radius(),
        opa: 255,
    });
    paint.set_background_handled(true);
}

#[crate::event]
fn checkbox_tap(
    node: entity!(),
    _tap: event!(Tap),
    checkboxes: query!(Checkbox),
    commands: commands!(),
) -> bool {
    let Some(checkbox) = checkboxes.get(node) else {
        return false;
    };
    let checked = !checkbox.checked;
    commands.set::<crate::ui::property::prop::CheckboxChecked>(node, checked);
    commands.emit(node, Toggled { now: checked });
    true
}

#[crate::event]
fn checkbox_key(
    node: entity!(),
    event: event!(crate::input::event::input::Key),
    checkboxes: query!(Checkbox),
    commands: commands!(),
) -> bool {
    let Some(checkbox) = checkboxes.get(node) else {
        return false;
    };
    let mods = event.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }
    let activate = event.code == crate::input::event::input::KEY_RETURN
        || event.code == u32::from(b' ')
        || matches!(
            event.physical,
            Some(
                crate::input::event::input::PhysicalKey::Enter
                    | crate::input::event::input::PhysicalKey::NumpadEnter
                    | crate::input::event::input::PhysicalKey::Space
            )
        );
    if !activate {
        return false;
    }
    if event.pressed {
        let checked = !checkbox.checked;
        commands.set::<crate::ui::property::prop::CheckboxChecked>(node, checked);
        commands.emit(node, Toggled { now: checked });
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
        || !world.has::<Checkbox>(entity)
    {
        return;
    }
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
    let aspect = crate::ui::render_system::display_pixel_aspect(world);
    let ih = lh;
    let iw = (ih / aspect).round().max(Fixed::ONE);
    let bw2 = style.border_inset() * Fixed::from_int(2);
    node.set_intrinsic_size(iw + bw2, ih + bw2);
}

pub(crate) use checkbox_render::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    checkbox_render::view()
        .with_leaf_intrinsic(apply_leaf_intrinsic, true)
        .with_cursor(|_, _, _, enabled, _| enabled.then_some(crate::surface::CursorIcon::Pointer))
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/checkbox.rs"]
mod tests;

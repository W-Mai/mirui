use crate::ecs::{Entity, World};
use crate::render::command::DrawCommand;
use crate::types::Dimension;
#[cfg(test)]
use crate::ui::Style;
use crate::ui::layout::{AlignItems, JustifyContent, LayoutStyle, Padding};
use crate::ui::style::{StyleField, StyleInput};
use crate::ui::theme::{ColorToken, ThemedColor};
use crate::ui::{HitTarget, InteractionFeedback};

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ButtonSize {
    /// Tight metrics for constrained and embedded interfaces.
    Compact,
    /// Default control metrics for general interfaces.
    #[default]
    Regular,
    /// Leaves padding, minimum height, and content alignment to the caller.
    Custom,
}

#[derive(Clone, Copy)]
struct ButtonMetrics {
    padding: Padding,
    min_height: Dimension,
}

impl ButtonSize {
    fn metrics(self, line_height: crate::types::Fixed) -> Option<ButtonMetrics> {
        let lh = line_height.to_int();
        match self {
            Self::Compact => {
                if lh >= 8 {
                    Some(ButtonMetrics {
                        padding: Padding {
                            top: Dimension::px(2),
                            right: Dimension::px(4),
                            bottom: Dimension::px(2),
                            left: Dimension::px(4),
                        },
                        min_height: Dimension::px(20),
                    })
                } else {
                    let v = (lh / 4).max(0);
                    let h = (lh / 2).max(1);
                    Some(ButtonMetrics {
                        padding: Padding {
                            top: Dimension::px(v),
                            right: Dimension::px(h),
                            bottom: Dimension::px(v),
                            left: Dimension::px(h),
                        },
                        min_height: Dimension::px(lh.max(1)),
                    })
                }
            }
            Self::Regular => {
                if lh >= 8 {
                    Some(ButtonMetrics {
                        padding: Padding {
                            top: Dimension::px(4),
                            right: Dimension::px(8),
                            bottom: Dimension::px(4),
                            left: Dimension::px(8),
                        },
                        min_height: Dimension::px(28),
                    })
                } else {
                    let v = (lh / 4).max(0);
                    let h = (lh / 2).max(1);
                    Some(ButtonMetrics {
                        padding: Padding {
                            top: Dimension::px(v),
                            right: Dimension::px(h),
                            bottom: Dimension::px(v),
                            left: Dimension::px(h),
                        },
                        min_height: Dimension::px(lh.max(1)),
                    })
                }
            }
            Self::Custom => None,
        }
    }

    pub(crate) fn apply_layout_defaults(
        self,
        layout: &mut LayoutStyle,
        explicit: u64,
        line_height: crate::types::Fixed,
    ) {
        let Some(metrics) = self.metrics(line_height) else {
            return;
        };
        if explicit & StyleField::padding.bit() == 0 && layout.padding == Padding::default() {
            layout.padding = metrics.padding;
        }
        if explicit & StyleField::min_height.bit() == 0
            && layout.min_height == Dimension::Auto
            && layout.height == Dimension::Auto
        {
            layout.min_height = metrics.min_height;
        }
        if explicit & StyleField::justify.bit() == 0 && layout.justify == JustifyContent::FlexStart
        {
            layout.justify = JustifyContent::Center;
        }
        if explicit & StyleField::align.bit() == 0 && layout.align == AlignItems::FlexStart {
            layout.align = AlignItems::Center;
        }
    }
}

#[mirui::native(component)]
#[crate::component]
#[derive(Clone, Copy)]
pub struct Button {
    pub size: ButtonSize,
    pub normal_color: ThemedColor,
    pub pressed_color: ThemedColor,
    /// Label colour while pressed. `None` keeps the label's own colour, so a
    /// light label on a light `pressed_color` should set one.
    pub pressed_text_color: Option<ThemedColor>,
}

#[mirui::native]
impl Default for Button {
    fn default() -> Self {
        Self {
            size: ButtonSize::Regular,
            normal_color: ThemedColor::Token(ColorToken::SurfaceVariant),
            pressed_color: ThemedColor::Token(ColorToken::Primary),
            pressed_text_color: None,
        }
    }
}

#[mirui::native]
impl Button {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_normal_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.normal_color = color.into();
        self
    }

    pub const fn with_size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn with_pressed_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.pressed_color = color.into();
        self
    }

    pub fn with_pressed_text_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.pressed_text_color = Some(color.into());
        self
    }

    #[native(skip)]
    pub fn build() -> ButtonBuilder {
        ButtonBuilder {
            button: Button::new(),
            style: None,
            explicit: 0,
            style_binding: (),
            classes: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct ButtonBuilder<P = (), B = (), S = (), C = ()> {
    button: Button,
    style: Option<crate::ui::Style>,
    explicit: u64,
    style_binding: S,
    classes: C,
    properties: P,
    bindings: B,
}

impl<P, B, C> ButtonBuilder<P, B, (), C> {
    /// Supply one complete style or a composition of style presets.
    pub fn style<S: StyleInput<Button>>(
        self,
        style: S,
    ) -> ButtonBuilder<P, B, impl crate::__macro_support::PropertyBindings, C> {
        ButtonBuilder {
            style_binding: crate::ui::recipe::Inline::<Button, _>::new(style),
            button: self.button,
            style: self.style,
            explicit: self.explicit,
            classes: self.classes,
            properties: self.properties,
            bindings: self.bindings,
        }
    }
    /// Bind a style computed from reactive values.
    pub fn bind_style<S: StyleInput<Button>>(
        self,
        read: impl Fn() -> S + 'static,
    ) -> ButtonBuilder<P, B, impl crate::__macro_support::PropertyBindings, C> {
        ButtonBuilder {
            style_binding: crate::ui::style::StyleBinding::<Button, _>::new(read),
            button: self.button,
            style: self.style,
            explicit: self.explicit,
            classes: self.classes,
            properties: self.properties,
            bindings: self.bindings,
        }
    }
}
impl<P, B, R, C> ButtonBuilder<P, B, R, C> {
    /// Set the label's foreground colour.
    pub fn text_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.style.get_or_insert_default().set_text_color(color);
        assert!(
            self.explicit & StyleField::text_color.bit() == 0,
            "duplicate direct style property"
        );
        self.explicit |= StyleField::text_color.bit();
        self
    }

    pub fn normal_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.button.normal_color = color.into();
        assert!(
            self.explicit & StyleField::normal_color.bit() == 0,
            "duplicate direct style property"
        );
        self.explicit |= StyleField::normal_color.bit();
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.button.size = size;
        self
    }

    pub fn pressed_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.button.pressed_color = color.into();
        assert!(
            self.explicit & StyleField::pressed_color.bit() == 0,
            "duplicate direct style property"
        );
        self.explicit |= StyleField::pressed_color.bit();
        self
    }

    pub fn pressed_text_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.button.pressed_text_color = Some(color.into());
        assert!(
            self.explicit & StyleField::pressed_text_color.bit() == 0,
            "duplicate direct style property"
        );
        self.explicit |= StyleField::pressed_text_color.bit();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(
    ButtonBuilder,
    Button,
    [S, C],
    button,
    style,
    explicit,
    style_binding,
    classes
);

crate::ui::recipe::widget_builder_classes!(
    ButtonBuilder,
    button,
    style,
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
> crate::ui::recipe::WidgetRecipe for ButtonBuilder<P, B, S, C>
{
    type Properties = (C, S, P);
    type Events = B;

    fn insert(mut self, world: &mut World, entity: Entity) -> ((C, S, P), B) {
        crate::ui::view::insert_component(world, entity, self.button);
        if let Some(node) = world.get_mut::<crate::ui::Widget>(entity) {
            node.claim(self.explicit);
        }
        if let Some(style) = self.style {
            crate::ui::style::apply_direct(world, entity, style, self.explicit);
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

#[crate::view(
    component = Button,
    name = "Button",
    priority = 40,
    attach = button_attach::callback(),
    input = button_key::callback()
)]
fn button_render(component: component!(), paint: paint!(), theme: res!(crate::ui::Theme)) {
    let state = paint.state();
    let color = if matches!(state, crate::ui::theme::WidgetState::Pressed) {
        component.pressed_color.resolve_in(&theme, state)
    } else {
        component.normal_color.resolve_in(&theme, state)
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
fn button_attach(entity: entity!(), buttons: query!(Button), commands: commands!()) {
    if buttons.get(entity).is_none() {
        return;
    }
    commands.insert(entity, HitTarget);
    commands.insert(entity, InteractionFeedback);
}

#[crate::event]
fn button_key(
    node: entity!(),
    event: event!(crate::input::event::input::Key),
    buttons: query!(Button, optional crate::ui::ComputedRect),
    commands: commands!(),
) -> bool {
    let Some((_, rect)) = buttons.get(node) else {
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
        let center = rect.map_or(crate::types::Point::ZERO, |r| {
            crate::types::Point::new(
                r.0.x + r.0.w / crate::types::Fixed::from_int(2),
                r.0.y + r.0.h / crate::types::Fixed::from_int(2),
            )
        });
        commands.apply(node, center, |world, target, pos| {
            if world
                .resource::<crate::input::event::gesture::GestureSystem>()
                .is_none()
            {
                world.insert_resource(crate::input::event::gesture::GestureSystem::default());
            }
            if let Some(system) =
                world.resource_mut::<crate::input::event::gesture::GestureSystem>()
            {
                system
                    .events
                    .push(crate::input::event::gesture::GestureEvent::Tap {
                        x: pos.x,
                        y: pos.y,
                        target,
                    });
            }
            Ok(())
        });
    }
    true
}

pub(crate) use button_render::declaration as view_declaration;

pub fn view() -> crate::ui::View {
    button_render::view()
        .with_cursor(|_, _, _, enabled, _| enabled.then_some(crate::surface::CursorIcon::Pointer))
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/button.rs"]
mod tests;

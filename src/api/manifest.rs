//! The `mirui` native API description.

use crate::types::{Color, Fixed};

crate::native_manifest! {
    pub Mirui;
    namespace = "mirui";
    version = 1;
    types: [
        crate::types::fixed::Fixed,
        crate::types::Color,
        crate::types::Point,
        crate::types::Rect,
        crate::types::dimension::Dimension,
        crate::ecs::entity::Entity,
        crate::core::reactive::Signal,
        crate::core::cache::handle::Handle,
        crate::core::model::collection::ModelItemId,
        crate::input::event::scroll::components::ScrollOffset,
        crate::input::event::scroll::commands::ScrollTarget,
        crate::input::event::scroll::commands::ScrollPosition,
        crate::ecs::time::DeltaTimeMs,
        crate::ui::theme::Theme,
        crate::ui::theme::ThemeId,
        crate::ui::theme::ThemeSource,
    ];
    impls: [
        crate::types::fixed::Fixed,
        crate::types::fixed::Add_for_Fixed,
        crate::types::fixed::Sub_for_Fixed,
        crate::types::fixed::Mul_for_Fixed,
        crate::types::fixed::Div_for_Fixed,
        crate::types::fixed::Neg_for_Fixed,
        crate::anim::property::Animatable_for_Fixed,
        crate::types::Color,
        crate::types::Color_fields,
        crate::anim::property::Animatable_for_Color,
        crate::types::Point,
        crate::types::Rect,
        crate::types::dimension::Dimension,
        crate::core::reactive::Signal<i32>,
        crate::core::reactive::Signal<u32>,
        crate::core::reactive::Signal<bool>,
        crate::core::reactive::Signal<Fixed>,
        crate::core::reactive::Signal<Color>,
        crate::ui::theme::ThemeId,
    ];
    resources: [
        crate::ecs::time::DeltaTimeMs,
        crate::ui::theme::Theme,
    ];
    commands: [
        crate::ui::retirement::retirement,
        crate::input::event::scroll::commands::scroll,
        crate::ui::theme::theme,
    ];
}

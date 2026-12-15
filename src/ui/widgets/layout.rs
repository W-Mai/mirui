//! Layout constructors own no data component. Each marker selects its rule
//! and any missing data to complete after the tuple has been inserted.

use core::marker::PhantomData;

use crate::ecs::{Entity, World};
use crate::input::event::binding::EntityEventBindings;
use crate::ui::Widget;
use crate::ui::recipe::{self, PropertyBindings, WidgetRecipe, sealed::Recipe};
use crate::ui::style::{StyleBinding, StyleInput};

/// A typed layout created by `View::build()`, `Row::build()`, `Column::build()`,
/// `Stack::build()`, `Spacer::build()` or `Scroll::build()`.
pub struct LayoutBuilder<K, P = (), B = (), S = (), C = ()> {
    kind: PhantomData<fn() -> K>,
    properties: P,
    bindings: B,
    style: S,
    classes: C,
}

impl<K> LayoutBuilder<K> {
    pub(super) const fn new() -> Self {
        Self {
            kind: PhantomData,
            properties: (),
            bindings: (),
            style: (),
            classes: (),
        }
    }
}

impl<K, P, B, C> LayoutBuilder<K, P, B, (), C> {
    /// Supply a whole style or selected inline fields.
    pub fn style(
        self,
        style: impl StyleInput<()>,
    ) -> LayoutBuilder<K, P, B, impl PropertyBindings, C> {
        self.with_inline(recipe::Inline::<(), _>::new(style))
    }

    /// Reapply inline fields when their reactive inputs change.
    pub fn bind_style<S: StyleInput<()>>(
        self,
        read: impl Fn() -> S + 'static,
    ) -> LayoutBuilder<K, P, B, impl PropertyBindings, C> {
        self.with_inline(StyleBinding::<(), _>::new(read))
    }

    fn with_inline<S>(self, style: S) -> LayoutBuilder<K, P, B, S, C> {
        LayoutBuilder {
            kind: self.kind,
            properties: self.properties,
            bindings: self.bindings,
            style,
            classes: self.classes,
        }
    }
}

recipe::widget_builder_bindings!(@methods LayoutBuilder, [K], Widget, [S, C], kind, style, classes);
recipe::widget_builder_classes!(LayoutBuilder, [K], kind, style, properties, bindings);

impl<K: Recipe, P: PropertyBindings, B, S, C> Recipe for LayoutBuilder<K, P, B, S, C> {
    const BUILDERS: usize = 1;
    fn rule() -> mirui_schema::widget::DefaultStyle {
        K::rule()
    }
    fn check(&self) {
        self.properties.style_fields();
    }
    fn complete(world: &mut World, entity: Entity) {
        K::complete(world, entity);
    }
}

impl<
    K: Recipe,
    P: PropertyBindings,
    B: EntityEventBindings,
    S: PropertyBindings,
    C: PropertyBindings,
> WidgetRecipe for LayoutBuilder<K, P, B, S, C>
{
    type Properties = (C, S, P);
    type Events = B;

    fn insert(mut self, _: &mut World, _: Entity) -> (Self::Properties, B) {
        let direct = self.properties.style_fields();
        self.style.set_explicit_style(direct);
        self.classes.set_explicit_style(direct);
        ((self.classes, self.style, self.properties), self.bindings)
    }
}

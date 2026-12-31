use core::{cell::Cell, marker::PhantomData};

use crate::anim::{AnimSlot, AnimValue, PropertyAnimationPool};
use crate::core::reactive::BindingRole;
use crate::ecs::world::ComponentChangeKind;
use crate::ecs::{Entity, World};
use crate::ui::bindings::widget_binding::prepare_widget_effect;
use crate::ui::property::{PropertyChange, invalidate_for_change};
use crate::ui::recipe::PropertyBindings;

use super::{Button, Dimension, Style, StyleField, StyleInput, metrics_changed};

pub(crate) struct StyleBinding<W, F> {
    read: F,
    explicit: u64,
    widget: PhantomData<fn() -> W>,
}

impl<W, F> StyleBinding<W, F> {
    pub(crate) fn new(read: F) -> Self {
        Self {
            read,
            explicit: 0,
            widget: PhantomData,
        }
    }
}

impl<W: 'static, S: StyleInput<W>, F: Fn() -> S + 'static> PropertyBindings for StyleBinding<W, F> {
    const HAS_DYNAMIC_STYLE: bool = true;

    fn install(self, world: &mut World, entity: Entity) {
        prepare_style_binding::<W, S>(entity, self.explicit, self.read)(world, false);
    }

    fn set_explicit_style(&mut self, fields: u64) {
        self.explicit = fields;
    }
}

#[doc(hidden)]
pub fn prepare_style_binding<W: 'static, S: StyleInput<W>>(
    entity: Entity,
    explicit: u64,
    read: impl Fn() -> S + 'static,
) -> impl FnOnce(&mut World, bool) {
    let applied = Cell::new(0);
    let mounted = Cell::new(false);
    let effect = prepare_widget_effect(entity, BindingRole::Display, move || {
        let style = read();
        crate::core::reactive::with_world(|world| {
            if world.is_alive(entity) && world.has::<crate::ui::Widget>(entity) {
                applied.set(apply_style_binding::<W, S>(
                    world,
                    entity,
                    style,
                    explicit,
                    applied.get(),
                    !mounted.replace(true),
                ));
            }
        });
    });
    move |world, once| {
        if once {
            effect.install_once(world);
        } else {
            effect.install(world);
        }
    }
}

/// One run of a reactive `style:` binding: apply `style` to the widget at
/// `entity` over the fields the binding applied before (`applied`), and
/// return the fields it applies now. `initial` marks the first run. A dead
/// entity or one that is not a widget keeps `applied`.
#[doc(hidden)]
pub fn apply_style_binding<W: 'static, S: StyleInput<W>>(
    world: &mut World,
    entity: Entity,
    style: S,
    explicit: u64,
    applied: u64,
    initial: bool,
) -> u64 {
    if !world.is_alive(entity) || !world.has::<crate::ui::Widget>(entity) {
        return applied;
    }
    let (previous, explicit, _) =
        super::classes::release_inline_fields::<W, _>(world, entity, &style, explicit, applied);
    let mut transitions = super::TransitionList::default();
    style.collect_transitions(&mut transitions);
    super::install_inline_transitions(world, entity, transitions);
    let mut presence = super::PresenceList::default();
    style.collect_presence(&mut presence);
    super::install_inline_presence(world, entity, presence);
    reconcile_style::<W, S>(world, entity, style, explicit, previous, initial)
}

/// One run of a layout-responsive `style: @(...)` binding: apply `style`
/// immediately over the widget's prior inline fields, restoring any removed
/// fields, and report whether the widget changed.
#[doc(hidden)]
pub fn apply_responsive_style<W: 'static, S: StyleInput<W>>(
    world: &mut World,
    entity: Entity,
    style: S,
    explicit: u64,
) -> bool {
    if !world.is_alive(entity) || !world.has::<crate::ui::Widget>(entity) {
        return false;
    }
    let (previous, explicit, released_to_class) =
        super::classes::release_inline_fields::<W, _>(world, entity, &style, explicit, 0);
    let mut transitions = super::TransitionList::default();
    style.collect_transitions(&mut transitions);
    super::install_inline_transitions(world, entity, transitions);
    let mut presence = super::PresenceList::default();
    style.collect_presence(&mut presence);
    super::install_inline_presence(world, entity, presence);
    let (_, changed) =
        reconcile_style_with_change::<W, S>(world, entity, style, explicit, previous, true);
    released_to_class || changed
}

/// Only a Button construction owns conditional metrics. Attaching its data
/// elsewhere can enable input without changing any host style.
pub(crate) fn refresh_button(world: &mut World, entity: Entity, initial: bool) {
    let Some(node) = world.get::<crate::ui::Widget>(entity) else {
        return;
    };
    if node.rule != mirui_schema::widget::DefaultStyle::Button {
        return;
    }
    let protected = node.direct() | node.inline() | super::classes::class_fields(world, entity);
    let reset = StyleField::min_height.bit()
        | StyleField::padding.bit()
        | StyleField::justify.bit()
        | StyleField::align.bit();
    reconcile_style::<(), _>(
        world,
        entity,
        super::StylePreset::default(),
        protected,
        reset,
        initial,
    );
}

pub(super) fn reconcile_style<W: 'static, S: StyleInput<W>>(
    world: &mut World,
    entity: Entity,
    style: S,
    explicit: u64,
    previous: u64,
    initial: bool,
) -> u64 {
    reconcile_style_with_change::<W, S>(world, entity, style, explicit, previous, initial).0
}

fn reconcile_style_with_change<W: 'static, S: StyleInput<W>>(
    world: &mut World,
    entity: Entity,
    mut style: S,
    explicit: u64,
    previous: u64,
    initial: bool,
) -> (u64, bool) {
    let declared = style.declared() & StyleField::COMMON & !explicit;
    let (widget_fields, mut changed) =
        style.update_widget(world, entity, explicit, previous, initial);
    let mut fields = style.fields();
    let removed = previous & StyleField::COMMON & !declared & !explicit;
    let affected = declared | removed;
    if affected == 0 {
        return (widget_fields, changed);
    }

    if !world.has::<Style>(entity) {
        return (widget_fields, changed);
    }
    changed |= fields
        .transform
        .reconcile(world, entity, explicit, removed, initial);
    changed |= fields
        .outline
        .reconcile(world, entity, explicit, removed, initial);
    changed |= fields.reconcile_aspect_ratio(world, entity, explicit, removed);
    let mut defaults = Style::default();
    let owner = world
        .get::<crate::ui::Widget>(entity)
        .copied()
        .unwrap_or_default();
    owner.restore(&mut defaults, 0);

    let height = StyleField::height.bit();
    let minimum = StyleField::min_height.bit();
    const BUTTON_LAYOUT: u64 = StyleField::height.bit()
        | StyleField::min_height.bit()
        | StyleField::padding.bit()
        | StyleField::justify.bit()
        | StyleField::align.bit();
    if owner.rule == mirui_schema::widget::DefaultStyle::Button
        && affected & BUTTON_LAYOUT != 0
        && let Some(button) = world.get::<Button>(entity)
    {
        let authored = explicit | declared;
        let next_height = if removed & height != 0 {
            Dimension::Auto
        } else {
            fields
                .height
                .filter(|_| explicit & height == 0)
                .unwrap_or_else(|| {
                    match PropertyAnimationPool::effective_target_for(
                        world,
                        entity,
                        AnimSlot::Height,
                    ) {
                        Some(AnimValue::Dimension(height)) => height,
                        _ => Dimension::Auto,
                    }
                })
        };
        let line_height = crate::ui::defaults::button_line_height(world, entity);
        defaults.layout.height = next_height;
        button
            .size
            .apply_layout_defaults(&mut defaults.layout, authored, line_height);
        defaults.layout.height = Dimension::Auto;
        if affected & height != 0 && authored & minimum == 0 {
            fields.min_height = Some(defaults.layout.min_height);
        }
    }
    fields.restore(removed, defaults);
    changed |= fields.reconcile_animated(world, entity, explicit, initial);
    if let Some(current) = world.get::<Style>(entity)
        && let Some(change) = fields.change(current, explicit)
    {
        let layout = match change {
            ComponentChangeKind::InheritedStyle(fields) => {
                metrics_changed(fields) || fields & ComponentChangeKind::LOCAL_LAYOUT != 0
            }
            _ => matches!(change, ComponentChangeKind::Layout),
        };
        if let Some(current) = world.get_mut_with_change::<Style>(entity, change) {
            fields.apply(current, explicit);
            invalidate_for_change(
                world,
                entity,
                if layout {
                    PropertyChange::Layout
                } else {
                    PropertyChange::Visual
                },
            );
            changed = true;
        }
    }
    (declared | widget_fields, changed)
}

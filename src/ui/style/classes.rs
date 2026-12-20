use alloc::{borrow::Cow, boxed::Box, vec::Vec};

use crate::anim::{PropertyAnimationPool, TransitionOverride};
use crate::core::reactive::{
    BindingRole, Effect, TransitionOverrideGuard, active_transition_override, with_world,
    with_world_scope,
};
use crate::ecs::{Component, Entity, World};
use crate::ui::recipe::PropertyBindings;

use super::{
    Button, ButtonStyleFields, ParagraphStyle, PresenceList, Presences, StyleFields, StyleInput,
    StylePreset, Text, TransitionList, Transitions,
    binding::reconcile_style,
    transitions::{install_class_presence, install_class_transitions},
    update_paragraph,
};

pub(crate) mod list;
pub use list::ClassList;

/// Typed style stored by a stylesheet rule.
#[doc(hidden)]
#[mirui::native(opaque(owned))]
#[derive(PartialEq, Eq)]
pub struct ClassRule {
    common: StyleFields,
    widget: RuleWidget,
    transitions: Transitions,
    presence: Presences,
}

impl ClassRule {
    #[doc(hidden)]
    pub fn from_compiled_style(
        common: StyleFields,
        button: Option<ButtonStyleFields>,
        paragraph: Option<ParagraphStyle>,
        transitions: Transitions,
        presence: Presences,
    ) -> Self {
        let widget = button
            .map(RuleWidget::Button)
            .or_else(|| paragraph.map(RuleWidget::Text))
            .unwrap_or(RuleWidget::Any);
        Self {
            common,
            widget,
            transitions,
            presence,
        }
    }
}

#[derive(PartialEq, Eq)]
enum RuleWidget {
    Any,
    Button(ButtonStyleFields),
    Text(ParagraphStyle),
}

#[mirui::native(name = "From_StylePreset_for_ClassRule")]
impl From<StylePreset> for ClassRule {
    fn from(style: StylePreset) -> Self {
        Self {
            common: style.common,
            transitions: style.transitions,
            presence: style.presence,
            widget: RuleWidget::Any,
        }
    }
}

#[mirui::native(name = "From_ButtonStylePreset_for_ClassRule")]
impl From<StylePreset<Button>> for ClassRule {
    fn from(style: StylePreset<Button>) -> Self {
        Self {
            common: style.common,
            transitions: style.transitions,
            presence: style.presence,
            widget: RuleWidget::Button(style.specific),
        }
    }
}

#[mirui::native(name = "From_TextStylePreset_for_ClassRule")]
impl From<StylePreset<Text>> for ClassRule {
    fn from(style: StylePreset<Text>) -> Self {
        Self {
            common: style.common,
            transitions: style.transitions,
            presence: style.presence,
            widget: style.specific.map_or(RuleWidget::Any, RuleWidget::Text),
        }
    }
}

struct ResolvedClasses {
    common: StyleFields,
    common_declared: u64,
    button: ButtonStyleFields,
    paragraph: Option<ParagraphStyle>,
    transitions: TransitionList,
    presence: PresenceList,
}

impl StyleInput<()> for ResolvedClasses {
    fn apply_style(self, style: &mut super::Style, explicit: u64) -> u64 {
        self.common.apply(style, explicit)
    }

    fn declared(&self) -> u64 {
        self.common_declared
            | self.button.declared()
            | self
                .paragraph
                .as_ref()
                .map_or(0, |_| super::StyleField::paragraph.bit())
    }

    fn fields(self) -> StyleFields {
        self.common
    }

    fn update_widget(
        &mut self,
        world: &mut World,
        entity: Entity,
        explicit: u64,
        previous: u64,
        initial: bool,
    ) -> u64 {
        self.button
            .update(world, entity, explicit, previous, initial)
            | update_paragraph(self.paragraph.take(), world, entity, explicit, previous)
    }
}

struct Rule {
    name: Cow<'static, str>,
    value: Option<ClassRule>,
    effect: Option<Effect>,
    pending: Option<Definition>,
    changed: bool,
    type_changed: bool,
    generation: u64,
    pending_override: TransitionOverride,
    pending_order: u64,
}

enum Definition {
    Value,
    Getter(Box<dyn Fn() -> ClassRule>),
    Removed,
}

/// App-scoped class definitions. The next UI preparation applies rule changes
/// to widgets that use the corresponding names.
#[mirui::native(opaque(owned))]
pub struct StyleSheet {
    // Only constructing a sheet should link the rule matcher into the app.
    refresh: fn(&mut World),
    rules: Vec<Rule>,
    members_pending: Vec<Entity>,
    rules_pending: bool,
    rules_changed: bool,
    generation: u64,
    change_order: u64,
}

// Written out so it can be described: a derived impl cannot carry the attribute.
#[allow(clippy::derivable_impls)]
#[mirui::native]
impl Default for StyleSheet {
    fn default() -> Self {
        Self {
            refresh: reconcile_pending,
            rules: Vec::new(),
            members_pending: Vec::new(),
            rules_pending: false,
            rules_changed: false,
            generation: 0,
            change_order: 0,
        }
    }
}

#[mirui::native]
impl StyleSheet {
    /// Create an empty style sheet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add or replace a class rule and return the style sheet.
    pub fn class(
        mut self,
        name: impl Into<Cow<'static, str>>,
        style: impl Into<ClassRule>,
    ) -> Self {
        self.set(name, style);
        self
    }

    fn next_change_order(&mut self) -> u64 {
        self.change_order = self
            .change_order
            .checked_add(1)
            .expect("stylesheet change order exhausted");
        self.change_order
    }

    /// Add or replace a class rule.
    pub fn set(&mut self, name: impl Into<Cow<'static, str>>, style: impl Into<ClassRule>) {
        let style = style.into();
        let order = self.next_change_order();
        let rule = self.rule_mut(name.into());
        if rule.value.as_ref() == Some(&style) && rule.effect.is_none() && rule.pending.is_none() {
            return;
        }
        rule.set_value(style);
        rule.pending = Some(Definition::Value);
        rule.stamp(order);
        self.rules_pending = true;
    }

    /// Bind a rule to a reactive value. The getter runs once for the rule.
    #[native(skip)]
    pub fn bind_class<S: Into<ClassRule>>(
        &mut self,
        name: impl Into<Cow<'static, str>>,
        read: impl Fn() -> S + 'static,
    ) {
        let order = self.next_change_order();
        let rule = self.rule_mut(name.into());
        rule.pending = Some(Definition::Getter(Box::new(move || read().into())));
        rule.stamp(order);
        self.rules_pending = true;
    }

    /// Iterate over all currently defined class names in this style sheet.
    #[native(skip)]
    pub fn class_names(&self) -> impl Iterator<Item = &str> {
        self.rules
            .iter()
            .filter(|rule| !matches!(rule.pending, Some(Definition::Removed)))
            .map(|rule| rule.name.as_ref())
    }

    /// Remove a definition. Widgets can keep using the name.
    #[native(no_panic = "the index comes from a successful binary search of the rules")]
    pub fn remove(&mut self, name: &str) -> bool {
        let Ok(index) = self.index(name) else {
            return false;
        };
        let order = self.next_change_order();
        let rule = &mut self.rules[index];
        if matches!(rule.pending, Some(Definition::Removed)) {
            return false;
        }
        rule.pending = Some(Definition::Removed);
        rule.stamp(order);
        self.rules_pending = true;
        true
    }

    fn index(&self, name: &str) -> Result<usize, usize> {
        self.rules
            .binary_search_by(|rule| rule.name.as_ref().cmp(name))
    }

    fn rule_mut(&mut self, name: Cow<'static, str>) -> &mut Rule {
        let index = self.index(&name).unwrap_or_else(|index| {
            self.rules.insert(
                index,
                Rule {
                    name,
                    value: None,
                    effect: None,
                    pending: None,
                    changed: false,
                    type_changed: false,
                    generation: 0,
                    pending_override: TransitionOverride::Inherit,
                    pending_order: 0,
                },
            );
            index
        });
        &mut self.rules[index]
    }

    fn active_rule(&mut self, generation: u64) -> Option<&mut Rule> {
        self.rules
            .iter_mut()
            .find(|rule| rule.generation == generation && rule.pending.is_none())
    }

    fn resolve(
        &self,
        world: &World,
        entity: Entity,
        names: &ClassList,
        explicit: u64,
        diagnose: bool,
    ) -> ResolvedClasses {
        let mut resolved = ResolvedClasses {
            common: StyleFields::EMPTY,
            common_declared: 0,
            button: ButtonStyleFields::EMPTY,
            paragraph: None,
            transitions: TransitionList::default(),
            presence: PresenceList::default(),
        };
        let mut claimed = explicit;
        let current = world.get::<super::Style>(entity);
        let active = world
            .resource::<PropertyAnimationPool>()
            .is_some_and(|pool| pool.has_tracks_for(entity));
        for name in names.iter().rev() {
            let Ok(index) = self.index(name) else {
                continue;
            };
            let rule = &self.rules[index];
            let Some(value) = rule.value.as_ref() else {
                continue;
            };
            match &value.widget {
                RuleWidget::Any => {}
                RuleWidget::Button(fields) if world.has::<Button>(entity) => {
                    resolved.button.fill_from(fields);
                }
                RuleWidget::Text(paragraph) if world.has::<Text>(entity) => {
                    resolved.paragraph.get_or_insert_with(|| paragraph.clone());
                }
                _ => {
                    if diagnose || rule.type_changed {
                        crate::warn!("style class {:?} does not match {:?}", name, entity);
                    }
                    continue;
                }
            }
            resolved.transitions.add(&value.transitions);
            resolved.presence.add(&value.presence);
            if let Some(current) = current {
                resolved
                    .common
                    .fill_changes_from(&value.common, current, &mut claimed, active);
            }
        }
        resolved.common_declared = claimed & !explicit;
        resolved
    }
}

impl Rule {
    fn stamp(&mut self, order: u64) {
        self.pending_order = order;
        self.pending_override = active_transition_override();
    }

    fn set_value(&mut self, value: ClassRule) {
        self.type_changed |= self.value.as_ref().is_none_or(|active| {
            core::mem::discriminant(&active.widget) != core::mem::discriminant(&value.widget)
        });
        self.value = Some(value);
    }
}

/// Install a stylesheet and register initial class definitions.
///
/// **Inserts**
/// - resource: `StyleSheet`
#[derive(Default)]
pub struct StyleSheetPlugin(StyleSheet);

impl StyleSheetPlugin {
    /// Configure the plugin with a prepared style sheet.
    pub fn from_sheet(sheet: StyleSheet) -> Self {
        Self(sheet)
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Register a class with a static rule.
    pub fn class(
        mut self,
        name: impl Into<Cow<'static, str>>,
        style: impl Into<ClassRule>,
    ) -> Self {
        self.0.set(name, style);
        self
    }

    /// Register a class whose rule is computed from reactive values.
    pub fn bind_class<S: Into<ClassRule>>(
        mut self,
        name: impl Into<Cow<'static, str>>,
        read: impl Fn() -> S + 'static,
    ) -> Self {
        self.0.bind_class(name, read);
        self
    }
    pub(crate) fn install(&mut self, world: &mut World) {
        let configured = core::mem::take(&mut self.0);
        if let Some(sheet) = world.resource_mut::<StyleSheet>() {
            let mut rules = configured.rules;
            crate::core::sort::heapsort_by(&mut rules, |a, b| {
                a.pending_order.cmp(&b.pending_order)
            });
            for rule in rules {
                let order = sheet.next_change_order();
                let entry = sheet.rule_mut(rule.name);
                entry.pending = rule.pending;
                entry.pending_order = order;
                entry.pending_override = rule.pending_override;
                if let Some(value) = rule.value {
                    entry.set_value(value);
                }
                sheet.rules_pending = true;
            }
        } else {
            world.insert_resource(configured);
        }
    }
}

struct Membership {
    names: ClassList,

    written: u64,
    released: u64,
    pending: bool,
    deferred_for_exit: bool,
    diagnose: bool,
    initial_reconcile: bool,
    pending_override: TransitionOverride,
    pending_order: u64,
}

impl Component for Membership {}

pub(super) fn class_fields(world: &World, entity: Entity) -> u64 {
    world
        .get::<Membership>(entity)
        .map_or(0, |member| member.written)
}

pub(crate) fn has_class_membership(world: &World, entity: Entity) -> bool {
    world.has::<Membership>(entity)
}

fn queue_member(world: &mut World, entity: Entity) {
    let Some(member) = world.get::<Membership>(entity) else {
        return;
    };
    let already_pending = member.pending;
    let Some(sheet) = world.resource_mut::<StyleSheet>() else {
        return;
    };
    let order = sheet.next_change_order();
    if !already_pending {
        sheet.members_pending.push(entity);
    }
    let member = world
        .get_mut::<Membership>(entity)
        .expect("class membership");
    member.pending = true;
    member.pending_order = order;
    member.pending_override = active_transition_override();
}

/// Install a class list alongside the widget's direct and inline declarations.
#[doc(hidden)]
#[mirui::native(
    path = "ui::style",
    no_panic = "World::insert skips a dead entity, and queue_member expects the membership only after reading it"
)]
pub fn install_classes(
    world: &mut World,
    entity: Entity,
    names: impl Into<ClassList>,
    explicit: u64,
) {
    if let Some(node) = world.get_mut::<crate::ui::Widget>(entity) {
        node.claim(explicit & !node.inline());
    }
    if world.resource::<StyleSheet>().is_none() {
        world.insert_resource(StyleSheet::default());
    }
    world.insert(
        entity,
        Membership {
            names: names.into(),

            written: 0,
            released: 0,
            pending: false,
            deferred_for_exit: false,
            diagnose: true,
            initial_reconcile: true,
            pending_override: TransitionOverride::Inherit,
            pending_order: 0,
        },
    );
    queue_member(world, entity);
}

/// Replace the class list of a widget installed with [`install_classes`]:
/// one run of a reactive `class:` binding. A widget without a class list,
/// or with the same one, is left alone.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn replace_classes(world: &mut World, entity: Entity, names: ClassList) {
    if world
        .get::<Membership>(entity)
        .is_none_or(|member| member.names == names)
    {
        return;
    }
    if let Some(member) = world.get_mut::<Membership>(entity) {
        member.names = names;
        member.diagnose = true;
    }
    queue_member(world, entity);
}

/// [`replace_classes`] with a class list of one string literal, borrowed:
/// the run of a reactive `class:` binding reading a `&'static str`.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn replace_class_str(world: &mut World, entity: Entity, names: &'static str) {
    replace_classes(world, entity, ClassList::from(names));
}

/// A value a reactive `class:` binding reads. A string literal goes
/// through [`replace_class_str`], the step typed code takes for one.
#[doc(hidden)]
pub trait ClassValue {
    fn replace_in(self, world: &mut World, entity: Entity);
}

impl<T: Into<ClassList> + 'static> ClassValue for T {
    fn replace_in(self, world: &mut World, entity: Entity) {
        match (&self as &dyn core::any::Any).downcast_ref::<&'static str>() {
            Some(name) => replace_class_str(world, entity, name),
            None => replace_classes(world, entity, self.into()),
        }
    }
}

pub(crate) fn set_or_replace_classes(world: &mut World, entity: Entity, names: ClassList) {
    if world.get::<Membership>(entity).is_some() {
        replace_classes(world, entity, names);
        return;
    }
    install_classes(world, entity, names, 0);
}

pub(super) fn release_inline_fields<W, S: StyleInput<W>>(
    world: &mut World,
    entity: Entity,
    style: &S,
    explicit: u64,
    previous: u64,
) -> (u64, u64) {
    let Some(node) = world.get_mut::<crate::ui::Widget>(entity) else {
        return (previous, explicit);
    };
    let explicit = explicit | node.direct();
    let previous = node.inline();
    let declared = style.declared() & !explicit;
    if previous != declared {
        node.set_inline(declared);
    }
    let Some(member) = world.get::<Membership>(entity) else {
        return (previous, explicit);
    };
    let min_height = super::StyleField::min_height.bit();
    let restored = (member.written | member.released | (previous & !declared)) & min_height;
    let restore_default = explicit | restored & !declared;
    if previous != declared {
        let released = previous & !declared;
        if let Some(member) = world.get_mut::<Membership>(entity) {
            member.released = (member.released | released) & !declared;
            member.written &= !declared;
        }
        if released != 0 {
            queue_member(world, entity);
        }
        return (previous & declared, restore_default);
    }
    (previous, restore_default)
}

#[doc(hidden)]
pub fn prepare_class_binding<L: ClassValue>(
    entity: Entity,
    read: impl Fn() -> L + 'static,
) -> impl FnOnce(&mut World, bool) {
    let effect = crate::ui::bindings::widget_binding::prepare_widget_effect(
        entity,
        BindingRole::Display,
        move || {
            let names = read();
            with_world(|world| names.replace_in(world, entity));
        },
    );
    move |world, once| {
        if once {
            effect.install_once(world);
        } else {
            effect.install(world);
        }
    }
}

fn prepare_rules(world: &mut World) {
    let count = world.resource_mut::<StyleSheet>().map_or(0, |sheet| {
        if !core::mem::take(&mut sheet.rules_pending) {
            return 0;
        }
        sheet
            .rules
            .iter()
            .filter(|rule| rule.pending.is_some())
            .count()
    });
    for _ in 0..count {
        let Some(sheet) = world.resource_mut::<StyleSheet>() else {
            break;
        };
        let Some(rule) = sheet.rules.iter_mut().find(|rule| rule.pending.is_some()) else {
            break;
        };
        let definition = rule.pending.take().expect("pending rule");
        sheet.generation = sheet
            .generation
            .checked_add(1)
            .expect("stylesheet generation overflow");
        let generation = sheet.generation;
        rule.generation = generation;
        let old_effect = rule.effect.take();
        match definition {
            Definition::Value => {
                rule.changed = true;
                sheet.rules_changed = true;
                drop(old_effect);
            }
            Definition::Removed => {
                rule.value = None;
                rule.changed = true;
                sheet.rules_changed = true;
                drop(old_effect);
            }
            Definition::Getter(read) => {
                let _transition = TransitionOverrideGuard::enter(rule.pending_override);
                drop(old_effect);
                let first = core::cell::Cell::new(true);
                let effect = with_world_scope(world, || {
                    Effect::new(move || {
                        let current = with_world(|world| {
                            world
                                .resource_mut::<StyleSheet>()
                                .is_some_and(|sheet| sheet.active_rule(generation).is_some())
                        })
                        .unwrap_or(false);
                        if !current {
                            return;
                        }
                        let value = read();
                        let initial = first.replace(false);
                        with_world(|world| {
                            if let Some(sheet) = world.resource_mut::<StyleSheet>() {
                                let order = if initial {
                                    0
                                } else {
                                    sheet.next_change_order()
                                };
                                if let Some(rule) = sheet.active_rule(generation)
                                    && rule.value.as_ref() != Some(&value)
                                {
                                    rule.set_value(value);
                                    if !initial {
                                        rule.stamp(order);
                                    }
                                    rule.changed = true;
                                    sheet.rules_changed = true;
                                }
                            }
                        });
                    })
                });
                if let Some(sheet) = world.resource_mut::<StyleSheet>()
                    && let Some(rule) = sheet.active_rule(generation)
                {
                    rule.effect = Some(effect);
                }
            }
        }
    }
}

pub(crate) fn remove_class_membership(world: &mut World, entity: Entity) {
    world.remove::<Membership>(entity);
}

pub(crate) fn resume_class_reconciliation(world: &mut World, entity: Entity) {
    if let Some(member) = world.get_mut::<Membership>(entity)
        && core::mem::take(&mut member.deferred_for_exit)
        && !member.pending
    {
        member.pending = true;
        if let Some(sheet) = world.resource_mut::<StyleSheet>() {
            sheet.members_pending.push(entity);
        }
    }
}

pub(crate) fn reconcile_classes(world: &mut World) {
    let Some(sheet) = world.resource::<StyleSheet>() else {
        return;
    };
    if !sheet.rules_pending && !sheet.rules_changed && sheet.members_pending.is_empty() {
        return;
    }
    (sheet.refresh)(world);
}

fn reconcile_pending(world: &mut World) {
    prepare_rules(world);
    world.with_resource_box::<StyleSheet, _>(|sheet, world| {
        if sheet.rules_changed {
            if let Some(members) = world.storage::<Membership>() {
                for (entity, member) in members.iter() {
                    if !member.pending
                        && member.names.iter().any(|name| {
                            sheet
                                .index(name)
                                .is_ok_and(|index| sheet.rules[index].changed)
                        })
                    {
                        sheet.members_pending.push(entity);
                    }
                }
            }
        }
        for entity in sheet.members_pending.iter().copied() {
            let Some(member) = world.get::<Membership>(entity) else {
                continue;
            };
            let (order, transition) = member
                .names
                .iter()
                .filter_map(|name| sheet.index(name).ok())
                .map(|index| &sheet.rules[index])
                .filter(|rule| rule.changed && rule.pending_order > member.pending_order)
                .max_by_key(|rule| rule.pending_order)
                .map_or((member.pending_order, member.pending_override), |rule| {
                    (rule.pending_order, rule.pending_override)
                });
            if crate::anim::is_exiting(world, entity) {
                if let Some(member) = world.get_mut::<Membership>(entity) {
                    member.deferred_for_exit = true;
                    member.pending = false;
                    member.pending_order = order;
                    member.pending_override = transition;
                }
                continue;
            }
            let owner = world
                .get::<crate::ui::Widget>(entity)
                .copied()
                .unwrap_or_default();
            let explicit = owner.direct() | owner.inline();
            let previous = member.written | member.released;
            let mut value = sheet.resolve(world, entity, &member.names, explicit, member.diagnose);
            let initial = member.initial_reconcile;
            let transition = if initial {
                TransitionOverride::Suppress
            } else {
                transition
            };
            let _transition = TransitionOverrideGuard::enter(transition);
            install_class_transitions(world, entity, core::mem::take(&mut value.transitions));
            install_class_presence(world, entity, core::mem::take(&mut value.presence));
            let written =
                reconcile_style::<(), _>(world, entity, value, explicit, previous, initial);
            if let Some(member) = world.get_mut::<Membership>(entity) {
                member.written = written;
                member.released = 0;
                member.pending = false;
                member.pending_order = 0;
                member.pending_override = TransitionOverride::Inherit;
                member.initial_reconcile = false;
                member.diagnose = false;
            }
        }
        sheet.members_pending.clear();
        if core::mem::take(&mut sheet.rules_changed) {
            sheet.rules.retain_mut(|rule| {
                rule.changed = false;
                if rule.pending.is_none() {
                    rule.pending_order = 0;
                    rule.pending_override = TransitionOverride::Inherit;
                }
                rule.type_changed = false;
                rule.value.is_some() || rule.pending.is_some() || rule.effect.is_some()
            });
        }
    });
}

pub(crate) struct StaticClasses {
    names: ClassList,
    explicit: u64,
}

impl StaticClasses {
    pub(crate) fn new(names: impl Into<ClassList>) -> Self {
        Self {
            names: names.into(),
            explicit: 0,
        }
    }
}

impl PropertyBindings for StaticClasses {
    const HAS_CLASSES: bool = true;

    fn install(self, world: &mut World, entity: Entity) {
        install_classes(world, entity, self.names, self.explicit);
    }

    fn set_explicit_style(&mut self, fields: u64) {
        self.explicit = fields;
    }
}

pub(crate) struct ClassBinding<F> {
    read: F,
    explicit: u64,
}

impl<F> ClassBinding<F> {
    pub(crate) fn new(read: F) -> Self {
        Self { read, explicit: 0 }
    }
}

impl<L: ClassValue, F: Fn() -> L + 'static> PropertyBindings for ClassBinding<F> {
    const HAS_CLASSES: bool = true;

    fn install(self, world: &mut World, entity: Entity) {
        install_classes(world, entity, ClassList::default(), self.explicit);
        prepare_class_binding(entity, self.read)(world, false);
    }

    fn set_explicit_style(&mut self, fields: u64) {
        self.explicit = fields;
    }
}

#[cfg(test)]
mod transition_tests {
    use super::*;
    use crate::anim::{BOUNCY, SNAPPY, with_transition, without_animation};
    use crate::core::reactive::{Signal, flush_signal_dirty};
    use crate::types::Fixed;
    use crate::ui::Style;

    fn radius(value: i32) -> ClassRule {
        ClassRule {
            common: StyleFields {
                border_radius: Some(Fixed::from_int(value)),
                ..StyleFields::EMPTY
            },
            widget: RuleWidget::Any,
            transitions: Cow::Borrowed(&[]),
            presence: Cow::Borrowed(&[]),
        }
    }

    #[test]
    fn class_changes_wait_for_exit_and_keep_their_transition_scope() {
        use crate::anim::{EntityPresence, ExitCompletion, PresencePhase, begin_enter, begin_exit};
        use crate::ui::ComputedRect;

        let mut world = World::new();
        let entity = world.spawn_empty();
        world.insert(entity, Style::default());
        world.insert(entity, ComputedRect(crate::types::Rect::new(0, 0, 24, 24)));
        install_classes(&mut world, entity, "card", 0);
        world
            .resource_mut::<StyleSheet>()
            .unwrap()
            .set("card", radius(3));
        reconcile_classes(&mut world);

        let mut presence = EntityPresence::default();
        presence.upsert_ui(PresencePhase::Exit, SNAPPY.slide_px(20, 0));
        world.insert(entity, presence);
        assert!(begin_exit(&mut world, entity, ExitCompletion::HideVisible));
        with_transition(SNAPPY, || {
            world
                .resource_mut::<StyleSheet>()
                .unwrap()
                .set("card", radius(8))
        });
        reconcile_classes(&mut world);
        assert_eq!(world.get::<Style>(entity).unwrap().border_radius, 3);

        begin_enter(&mut world, entity);
        reconcile_classes(&mut world);
        assert_eq!(world.get::<Style>(entity).unwrap().border_radius, 3);
        assert_eq!(
            PropertyAnimationPool::effective_target_for(
                &world,
                entity,
                crate::anim::AnimSlot::BorderRadius
            ),
            Some(crate::anim::AnimValue::Fixed(8.into()))
        );
    }

    #[test]
    fn deferred_members_and_rules_keep_their_latest_scope_until_reconcile() {
        let mut world = World::new();
        let entity = world.spawn_empty();
        world.insert(entity, Style::default());
        install_classes(&mut world, entity, "first", 0);
        let source = Signal::new(3);
        let read = source.clone();
        with_transition(SNAPPY, || {
            world
                .resource_mut::<StyleSheet>()
                .unwrap()
                .bind_class("first", move || radius(read.get()));
        });
        assert!(world.get::<Membership>(entity).unwrap().initial_reconcile);
        prepare_rules(&mut world);
        assert_eq!(
            world.resource::<StyleSheet>().unwrap().rules[0].pending_override,
            TransitionOverride::Override(SNAPPY)
        );
        reconcile_classes(&mut world);
        assert!(!world.get::<Membership>(entity).unwrap().initial_reconcile);

        with_transition(BOUNCY, || source.set(4));
        without_animation(|| source.set(5));
        flush_signal_dirty(&mut world);
        assert_eq!(
            world.resource::<StyleSheet>().unwrap().rules[0].pending_override,
            TransitionOverride::Suppress
        );
        reconcile_classes(&mut world);
        assert_eq!(
            world.get::<Style>(entity).unwrap().border_radius,
            Fixed::from_int(5)
        );
        assert_eq!(
            world.resource::<StyleSheet>().unwrap().rules[0].pending_override,
            TransitionOverride::Inherit
        );

        with_transition(SNAPPY, || {
            replace_classes(&mut world, entity, "other".into())
        });
        without_animation(|| replace_classes(&mut world, entity, "first".into()));
        assert_eq!(
            world.get::<Membership>(entity).unwrap().pending_override,
            TransitionOverride::Suppress
        );
        let sheet = world.resource_mut::<StyleSheet>().unwrap();
        with_transition(BOUNCY, || sheet.set("first", radius(6)));
        assert_eq!(
            sheet.rules[0].pending_override,
            TransitionOverride::Override(BOUNCY)
        );
        without_animation(|| assert!(sheet.remove("first")));
        assert_eq!(
            sheet.rules[0].pending_override,
            TransitionOverride::Suppress
        );
        reconcile_classes(&mut world);
        assert_eq!(
            world.get::<Membership>(entity).unwrap().pending_override,
            TransitionOverride::Inherit
        );
        assert!(world.resource::<StyleSheet>().unwrap().rules.is_empty());
    }
    #[test]
    fn class_reverts_to_presented_value_and_warm_reconciliation_reuses_layers() {
        use crate::anim::{AnimSlot, AnimValue, Transition, ease};
        use crate::prelude::*;
        use crate::test_support::tracked_allocations;

        const TWEEN: Transition = Transition::tween(300, &ease::LINEAR);
        const INLINE: StylePreset = style!(animate: (rotate = TWEEN));
        let mut app = App::headless(40, 40);
        app.add_plugin(
            StyleSheetPlugin::new()
                .class(
                    "base",
                    style!(
                        border_radius: 4,
                        animate: (border_radius = TWEEN),
                    ),
                )
                .class(
                    "lifted",
                    style!(
                        border_radius: 12,
                        translate: (0, -4),
                        animate: (translate = TWEEN),
                    ),
                ),
        );
        let root = app.spawn_root().id();
        let on = Signal::new(false);
        let read_classes = on.clone();
        let read_style = on.clone();
        let read_rotate = on.clone();
        app.compose(root, move |cx| {
            ui! {
                View (
                    id: "animated",
                    class: ${ ("base", read_classes.get().then_some("lifted")) },
                    style: ${
                        (
                            INLINE,
                            style!(
                                scale : if read_style.get() { 0.95 } else { 1.0 }, animate : (scale = TWEEN)
                            ),
                        )
                    },
                    rotate: ${ if read_rotate.get() { 15 } else { 0 } },
                    animate: (rotate = TWEEN)
                )
            }
        });
        let entity = app.world.find_by_id("animated").unwrap();
        reconcile_classes(&mut app.world);
        assert_eq!(
            app.world.get::<Style>(entity).unwrap().border_radius,
            Fixed::from_int(4)
        );

        let reconcile = |world: &mut World, value| {
            on.set(value);
            flush_signal_dirty(world);
            reconcile_classes(world);
        };
        reconcile(&mut app.world, true);
        assert_eq!(
            app.world.get::<Style>(entity).unwrap().border_radius,
            Fixed::from_int(4)
        );
        assert_eq!(
            PropertyAnimationPool::effective_target_for(&app.world, entity, AnimSlot::BorderRadius),
            Some(AnimValue::Fixed(Fixed::from_int(12))),
        );
        reconcile(&mut app.world, false);
        assert!(
            !app.world
                .resource::<PropertyAnimationPool>()
                .unwrap()
                .has_tracks_for(entity)
        );
        let mut scheduler = crate::ecs::system::SystemScheduler::new();
        scheduler.add(PropertyAnimationPool::system());
        let frame =
            |scheduler: &mut crate::ecs::system::SystemScheduler, world: &mut World, value| {
                reconcile(world, value);
                assert!(scheduler.run_all(world).is_ok());
            };
        for _ in 0..8 {
            frame(&mut scheduler, &mut app.world, true);
            frame(&mut scheduler, &mut app.world, false);
        }
        assert_eq!(
            tracked_allocations(|| {
                for _ in 0..8 {
                    frame(&mut scheduler, &mut app.world, true);
                    frame(&mut scheduler, &mut app.world, false);
                }
            }),
            0,
        );
    }
}

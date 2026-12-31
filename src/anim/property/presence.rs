use alloc::borrow::Cow;
use core::any::TypeId;

pub use mirui_schema::anim::PresencePhase;
use mirui_schema::anim::PresenceSpec;

use super::pool::{StyleAnimDriver, effective_transition, style_driver};
use super::slots::SlotAccess;
use super::{AnimSlot, AnimValue, PropertyAnimationPool, TransformState, Transition};
use crate::ecs::{Component, Entity, World, world::ComponentChangeKind};
use crate::input::event::{hit_test::invalidate_hit_test_geometry, retire_subtree_interaction};
use crate::types::{Dimension, Fixed};
use crate::ui::branch::CachedBranchVisibility;
use crate::ui::layout::{FlexDirection, LayoutStyle, Position};
use crate::ui::widgets::transform::WidgetTransform;
use crate::ui::{ComputedRect, Hidden, Parent, Style};

/// A relative transform and optional opacity at the hidden end of a transition.
#[mirui::native(opaque)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Presence {
    pub transition: Transition,
    mask: u8,
    translate_x: Fixed,
    translate_y: Fixed,
    scale_x: Fixed,
    scale_y: Fixed,
    rotate_deg: Fixed,
    opacity: u8,
}

const _: () = assert!(core::mem::size_of::<Presence>() <= 40);

#[mirui::native(name = "Transition_presence")]
impl Transition {
    pub const fn fade(self) -> Presence {
        Presence::new(self).fade()
    }

    pub const fn opacity(self, opacity: u8) -> Presence {
        Presence::new(self).opacity(opacity)
    }

    pub const fn scale(self, factor: Fixed) -> Presence {
        Presence::new(self).scale(factor)
    }

    pub const fn scale_xy(self, sx: Fixed, sy: Fixed) -> Presence {
        Presence::new(self).scale_xy(sx, sy)
    }

    pub const fn slide(self, dx: Fixed, dy: Fixed) -> Presence {
        Presence::new(self).slide(dx, dy)
    }

    pub const fn slide_px(self, dx: i32, dy: i32) -> Presence {
        Presence::new(self).slide_px(dx, dy)
    }

    pub const fn rotate(self, deg: Fixed) -> Presence {
        Presence::new(self).rotate(deg)
    }

    pub const fn rotate_deg(self, deg: i32) -> Presence {
        Presence::new(self).rotate_deg(deg)
    }
}

#[mirui::native]
impl Presence {
    pub const fn new(transition: Transition) -> Self {
        Self {
            transition,
            mask: 0,
            translate_x: Fixed::ZERO,
            translate_y: Fixed::ZERO,
            scale_x: Fixed::ZERO,
            scale_y: Fixed::ZERO,
            rotate_deg: Fixed::ZERO,
            opacity: 0,
        }
    }

    pub const fn fade(self) -> Self {
        self.opacity(0)
    }

    pub const fn opacity(mut self, opacity: u8) -> Self {
        self.mask |= PresenceSpec::OPACITY;
        self.opacity = opacity;
        self
    }

    pub const fn scale(self, factor: Fixed) -> Self {
        self.scale_xy(factor, factor)
    }

    pub const fn scale_xy(mut self, sx: Fixed, sy: Fixed) -> Self {
        self.mask |= PresenceSpec::SX | PresenceSpec::SY;
        self.scale_x = sx;
        self.scale_y = sy;
        self
    }

    pub const fn slide(mut self, dx: Fixed, dy: Fixed) -> Self {
        self.mask |= PresenceSpec::TX | PresenceSpec::TY;
        self.translate_x = dx;
        self.translate_y = dy;
        self
    }

    pub const fn slide_px(self, dx: i32, dy: i32) -> Self {
        self.slide(Fixed::from_int(dx), Fixed::from_int(dy))
    }

    pub const fn rotate(mut self, deg: Fixed) -> Self {
        self.mask |= PresenceSpec::ROTATE;
        self.rotate_deg = deg;
        self
    }

    pub const fn rotate_deg(self, deg: i32) -> Self {
        self.rotate(Fixed::from_int(deg))
    }

    pub const fn has_any(self) -> bool {
        self.mask != 0
    }

    pub const fn mask(self) -> u8 {
        self.mask
    }

    pub fn translate_x(self) -> Option<Fixed> {
        (self.mask & PresenceSpec::TX != 0).then_some(self.translate_x)
    }

    pub fn translate_y(self) -> Option<Fixed> {
        (self.mask & PresenceSpec::TY != 0).then_some(self.translate_y)
    }

    pub fn scale_x(self) -> Option<Fixed> {
        (self.mask & PresenceSpec::SX != 0).then_some(self.scale_x)
    }

    pub fn scale_y(self) -> Option<Fixed> {
        (self.mask & PresenceSpec::SY != 0).then_some(self.scale_y)
    }

    /// Rotation offset at the hidden pose, if declared.
    pub fn rotation_degrees(self) -> Option<Fixed> {
        (self.mask & PresenceSpec::ROTATE != 0).then_some(self.rotate_deg)
    }

    /// Opacity at the hidden pose, if declared.
    pub fn opacity_value(self) -> Option<u8> {
        (self.mask & PresenceSpec::OPACITY != 0).then_some(self.opacity)
    }

    pub(crate) fn has_transform(self) -> bool {
        self.mask & !PresenceSpec::OPACITY != 0
    }

    pub(crate) fn transform_pose(self, resting: TransformState) -> TransformState {
        TransformState {
            tx: resting.tx + self.translate_x,
            ty: resting.ty + self.translate_y,
            sx: resting.sx * self.scale_x().unwrap_or(Fixed::ONE),
            sy: resting.sy * self.scale_y().unwrap_or(Fixed::ONE),
            rotate_deg: resting.rotate_deg + self.rotate_deg,
        }
    }
}

impl TryFrom<PresenceSpec> for Presence {
    type Error = ();

    fn try_from(spec: PresenceSpec) -> Result<Self, Self::Error> {
        if !spec.is_valid() {
            return Err(());
        }
        Ok(Self {
            transition: spec.transition.try_into()?,
            mask: spec.mask,
            translate_x: Fixed::from_bits(spec.translate_x_raw),
            translate_y: Fixed::from_bits(spec.translate_y_raw),
            scale_x: Fixed::from_bits(spec.scale_x_raw),
            scale_y: Fixed::from_bits(spec.scale_y_raw),
            rotate_deg: Fixed::from_bits(spec.rotate_deg_raw),
            opacity: spec.opacity,
        })
    }
}

impl TryFrom<Presence> for PresenceSpec {
    type Error = ();

    fn try_from(value: Presence) -> Result<Self, Self::Error> {
        Ok(Self {
            transition: value.transition.try_into()?,
            mask: value.mask,
            translate_x_raw: value.translate_x.to_bits(),
            translate_y_raw: value.translate_y.to_bits(),
            scale_x_raw: value.scale_x.to_bits(),
            scale_y_raw: value.scale_y.to_bits(),
            rotate_deg_raw: value.rotate_deg.to_bits(),
            opacity: value.opacity,
        })
    }
}

type Layer = Cow<'static, [(PresencePhase, Presence)]>;

/// Presence declarations ordered from most to least specific.
#[derive(Clone)]
pub struct EntityPresence {
    ui: Layer,
    pub(crate) inline: Layer,
    pub(crate) class: Layer,
    driver: &'static StyleAnimDriver,
}

impl Default for EntityPresence {
    fn default() -> Self {
        Self {
            ui: Cow::Borrowed(&[]),
            inline: Cow::Borrowed(&[]),
            class: Cow::Borrowed(&[]),
            driver: style_driver(),
        }
    }
}

impl PartialEq for EntityPresence {
    fn eq(&self, other: &Self) -> bool {
        self.ui == other.ui && self.inline == other.inline && self.class == other.class
    }
}

impl Eq for EntityPresence {}

impl core::fmt::Debug for EntityPresence {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("EntityPresence")
            .field("ui", &self.ui)
            .field("inline", &self.inline)
            .field("class", &self.class)
            .finish()
    }
}

impl Component for EntityPresence {}

impl EntityPresence {
    pub fn set_ui(&mut self, layer: Layer) {
        self.ui = layer;
    }

    pub fn set_inline(&mut self, layer: Layer) {
        self.inline = layer;
    }

    pub fn set_class(&mut self, layer: Layer) {
        self.class = layer;
    }

    pub fn upsert_ui(&mut self, phase: PresencePhase, presence: Presence) {
        Self::upsert(&mut self.ui, phase, presence);
    }

    pub fn upsert_inline(&mut self, phase: PresencePhase, presence: Presence) {
        Self::upsert(&mut self.inline, phase, presence);
    }

    pub(crate) fn upsert(layer: &mut Layer, phase: PresencePhase, presence: Presence) {
        let entries = layer.to_mut();
        if let Some(entry) = entries.iter_mut().rfind(|entry| entry.0 == phase) {
            entry.1 = presence;
        } else {
            entries.push((phase, presence));
        }
    }

    pub fn get(&self, phase: PresencePhase) -> Option<Presence> {
        [&self.ui, &self.inline, &self.class]
            .into_iter()
            .flat_map(|layer| layer.iter().rev())
            .find_map(|&(id, presence)| (id == phase).then_some(presence))
    }

    pub fn is_empty(&self) -> bool {
        self.ui.is_empty() && self.inline.is_empty() && self.class.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitCompletion {
    HideVisible,
    HideBranch,
    Despawn,
}

pub(crate) struct Exiting {
    completion: ExitCompletion,
    pub(crate) despawn_guard: Option<fn(&World, Entity) -> bool>,
    resting_transform: Option<TransformState>,
    resting_opacity: Option<u8>,
    pinned_layout: Option<PinnedLayout>,
    transition: Transition,
    channels: u8,
}

impl Component for Exiting {}

impl Exiting {
    // These values belong to the exit presentation until the resting pose is restored.
    pub(super) fn owns_slot(&self, slot: AnimSlot) -> bool {
        match slot {
            AnimSlot::Opacity => self.channels & PresenceSpec::OPACITY != 0,
            AnimSlot::Left
            | AnimSlot::Right
            | AnimSlot::Top
            | AnimSlot::Bottom
            | AnimSlot::Width
            | AnimSlot::Height
            | AnimSlot::MinWidth
            | AnimSlot::MaxWidth
            | AnimSlot::MinHeight
            | AnimSlot::MaxHeight => self.pinned_layout.is_some(),
            _ => TRANSFORM_CHANNELS
                .iter()
                .any(|&(channel, mask)| slot == channel && self.channels & mask != 0),
        }
    }
}

#[derive(Clone, Copy)]
struct PinnedLayout {
    position: Position,
    left: Dimension,
    right: Dimension,
    top: Dimension,
    bottom: Dimension,
    width: Dimension,
    height: Dimension,
    min_width: Dimension,
    max_width: Dimension,
    min_height: Dimension,
    max_height: Dimension,
    grow: Fixed,
    shrink: Fixed,
}

impl PinnedLayout {
    fn from_style(layout: &LayoutStyle) -> Self {
        Self {
            position: layout.position,
            left: layout.left,
            right: layout.right,
            top: layout.top,
            bottom: layout.bottom,
            width: layout.width,
            height: layout.height,
            min_width: layout.min_width,
            max_width: layout.max_width,
            min_height: layout.min_height,
            max_height: layout.max_height,
            grow: layout.grow,
            shrink: layout.shrink,
        }
    }

    fn apply(self, layout: &mut LayoutStyle) {
        layout.position = self.position;
        layout.left = self.left;
        layout.right = self.right;
        layout.top = self.top;
        layout.bottom = self.bottom;
        layout.width = self.width;
        layout.height = self.height;
        layout.min_width = self.min_width;
        layout.max_width = self.max_width;
        layout.min_height = self.min_height;
        layout.max_height = self.max_height;
        layout.grow = self.grow;
        layout.shrink = self.shrink;
    }
}

#[doc(hidden)]
pub fn is_exiting(world: &World, entity: Entity) -> bool {
    world.component_count(TypeId::of::<Exiting>()) != 0 && world.has::<Exiting>(entity)
}

pub(crate) fn is_exiting_in_tree(world: &World, mut entity: Entity) -> bool {
    if world.component_count(TypeId::of::<Exiting>()) == 0 {
        return false;
    }
    for _ in 0..world.live_entity_count() {
        if world.has::<Exiting>(entity) {
            return true;
        }
        let Some(parent) = world.get::<Parent>(entity) else {
            break;
        };
        entity = parent.0;
    }
    false
}

fn presence_for(world: &World, entity: Entity, phase: PresencePhase) -> Option<Presence> {
    world.get::<EntityPresence>(entity)?.get(phase)
}

const TRANSFORM_CHANNELS: [(AnimSlot, u8); 5] = [
    (AnimSlot::TranslateX, PresenceSpec::TX),
    (AnimSlot::TranslateY, PresenceSpec::TY),
    (AnimSlot::ScaleX, PresenceSpec::SX),
    (AnimSlot::ScaleY, PresenceSpec::SY),
    (AnimSlot::RotateDeg, PresenceSpec::ROTATE),
];

fn transform_values(state: TransformState) -> [Fixed; 5] {
    [state.tx, state.ty, state.sx, state.sy, state.rotate_deg]
}

fn resting_transform(world: &World, entity: Entity) -> Option<TransformState> {
    let state = world.get::<TransformState>(entity).copied();
    let mut values = transform_values(state.unwrap_or_default());
    let mut has_target = false;
    for ((slot, _), value) in TRANSFORM_CHANNELS.into_iter().zip(&mut values) {
        if let Some(AnimValue::Fixed(target)) =
            PropertyAnimationPool::style_target(world, entity, slot)
        {
            *value = target;
            has_target = true;
        }
    }
    let [tx, ty, sx, sy, rotate_deg] = values;
    (state.is_some() || has_target).then_some(TransformState {
        tx,
        ty,
        sx,
        sy,
        rotate_deg,
    })
}

fn resting_opacity(world: &World, entity: Entity) -> Option<u8> {
    AnimSlot::Opacity.read(world, entity)?;
    if let Some(AnimValue::Opacity(opacity)) =
        PropertyAnimationPool::effective_target_for(world, entity, AnimSlot::Opacity)
    {
        Some(opacity)
    } else {
        None
    }
}

fn start_pose_tracks(
    world: &mut World,
    entity: Entity,
    presence: Presence,
    resting: TransformState,
    opacity: Option<u8>,
    exiting: bool,
) -> bool {
    let pose = presence.transform_pose(resting);
    let mut started = false;
    for (((slot, mask), resting), pose) in TRANSFORM_CHANNELS
        .into_iter()
        .zip(transform_values(resting))
        .zip(transform_values(pose))
    {
        if presence.mask & mask != 0 {
            started |= start_pose_track(
                world,
                entity,
                slot,
                AnimValue::Fixed(resting),
                AnimValue::Fixed(pose),
                presence.transition,
                exiting,
            );
        }
    }
    if let (Some(resting), Some(pose)) = (opacity, presence.opacity_value()) {
        started |= start_pose_track(
            world,
            entity,
            AnimSlot::Opacity,
            AnimValue::Opacity(resting),
            AnimValue::Opacity(pose),
            presence.transition,
            exiting,
        );
    }
    started
}

fn start_pose_track(
    world: &mut World,
    entity: Entity,
    slot: AnimSlot,
    resting: AnimValue,
    pose: AnimValue,
    transition: Transition,
    exiting: bool,
) -> bool {
    let (from, target) = if exiting {
        let Some(current) = slot.read(world, entity) else {
            return false;
        };
        (current, pose)
    } else {
        (pose, resting)
    };
    PropertyAnimationPool::start_presence_track(
        world, entity, slot, from, target, transition, exiting,
    )
}

pub(crate) fn is_exiting_for(world: &World, entity: Entity, completion: ExitCompletion) -> bool {
    world
        .get::<Exiting>(entity)
        .is_some_and(|exit| exit.completion == completion)
}

fn presence_driver(world: &World, entity: Entity) -> Option<&'static StyleAnimDriver> {
    if let Some(presence) = world.get::<EntityPresence>(entity) {
        return Some(presence.driver);
    }
    if world.component_count(TypeId::of::<Exiting>()) != 0 && world.has::<Exiting>(entity) {
        return world
            .resource::<PropertyAnimationPool>()
            .and_then(PropertyAnimationPool::style_driver);
    }
    None
}

pub(crate) fn begin_enter(world: &mut World, entity: Entity) {
    let Some(driver) = presence_driver(world, entity) else {
        return;
    };
    (driver.begin_enter)(world, entity);
}

pub(super) fn begin_enter_active(world: &mut World, entity: Entity) {
    if !world.is_alive(entity) {
        return;
    }
    let enter = presence_for(world, entity, PresencePhase::Enter);
    if let Some(exiting) = world.get::<Exiting>(entity) {
        if exiting.completion == ExitCompletion::Despawn {
            return;
        }
        let exiting = world.remove::<Exiting>(entity).unwrap();
        restore_layout(world, entity, exiting.pinned_layout);
        invalidate_hit_test_geometry(world);
        world.mark_subtree_dirty(entity);
        invalidate_parent(world, entity);
        crate::ui::style::resume_class_reconciliation(world, entity);
        let transition = effective_transition(
            world,
            Some(enter.map_or(exiting.transition, |pose| pose.transition)),
        );
        let resting = exiting.resting_transform.unwrap_or_default();
        for ((slot, mask), target) in TRANSFORM_CHANNELS
            .into_iter()
            .zip(transform_values(resting))
        {
            if exiting.channels & mask != 0 {
                return_channel(world, entity, slot, AnimValue::Fixed(target), transition);
            }
        }
        if exiting.channels & PresenceSpec::OPACITY != 0
            && let Some(opacity) = exiting.resting_opacity
        {
            return_channel(
                world,
                entity,
                AnimSlot::Opacity,
                AnimValue::Opacity(opacity),
                transition,
            );
        }
        if transition.is_immediate() && exiting.resting_transform.is_none() {
            restore_transform(world, entity, None);
        }
    } else if let Some(mut enter) = enter
        && !is_exiting_in_tree(world, entity)
    {
        enter.transition = effective_transition(world, Some(enter.transition));
        if !enter.transition.is_immediate() {
            let resting = resting_transform(world, entity).unwrap_or_default();
            let opacity = resting_opacity(world, entity);
            start_pose_tracks(world, entity, enter, resting, opacity, false);
        }
    }
}

fn return_channel(
    world: &mut World,
    entity: Entity,
    slot: AnimSlot,
    target: AnimValue,
    transition: Transition,
) {
    if let Some(current) = slot.read(world, entity) {
        PropertyAnimationPool::start_presence_track(
            world, entity, slot, current, target, transition, false,
        );
    } else {
        PropertyAnimationPool::discard_exit_tracks(world, entity, Some(slot));
    }
}

pub(crate) fn begin_exit(world: &mut World, entity: Entity, completion: ExitCompletion) -> bool {
    let Some(driver) = presence_driver(world, entity) else {
        return false;
    };
    (driver.begin_exit)(world, entity, completion)
}

pub(super) fn begin_exit_active(
    world: &mut World,
    entity: Entity,
    completion: ExitCompletion,
) -> bool {
    if !world.is_alive(entity) {
        return false;
    }
    if world.has::<Exiting>(entity) {
        if completion == ExitCompletion::Despawn
            && world.get::<Exiting>(entity).unwrap().completion != ExitCompletion::Despawn
        {
            let pinned = pin_layout(world, entity);
            let exiting = world.get_mut::<Exiting>(entity).unwrap();
            exiting.completion = ExitCompletion::Despawn;
            exiting.pinned_layout = exiting.pinned_layout.or(pinned);
            invalidate_parent(world, entity);
            crate::ui::retirement::isolate_subtree(world, entity);
        }
        return true;
    }
    let Some(mut presence) = presence_for(world, entity, PresencePhase::Exit) else {
        return false;
    };
    presence.transition = effective_transition(world, Some(presence.transition));
    if !presence.has_any()
        || presence.transition.is_immediate()
        || !world.has::<ComputedRect>(entity)
        || crate::ui::branch::is_hidden_in_tree(world, entity)
    {
        return false;
    }
    let resting_transform = resting_transform(world, entity);
    let resting_opacity = resting_opacity(world, entity);
    retire_subtree_interaction(world, entity);
    if !world.is_alive(entity) {
        return false;
    }
    if world.has::<Exiting>(entity) {
        return begin_exit_active(world, entity, completion);
    }
    if crate::ui::branch::is_hidden_in_tree(world, entity)
        || !start_pose_tracks(
            world,
            entity,
            presence,
            resting_transform.unwrap_or_default(),
            resting_opacity,
            true,
        )
    {
        return false;
    }
    let pinned_layout = (completion != ExitCompletion::HideVisible)
        .then(|| pin_layout(world, entity))
        .flatten();
    world.insert(
        entity,
        Exiting {
            completion,
            despawn_guard: None,
            resting_transform,
            resting_opacity,
            pinned_layout,
            transition: presence.transition,
            channels: presence.mask(),
        },
    );
    invalidate_hit_test_geometry(world);
    // Exiting children no longer contribute to ancestor scroll bounds.
    invalidate_parent(world, entity);
    if completion == ExitCompletion::Despawn {
        crate::ui::retirement::isolate_subtree(world, entity);
    }
    true
}

fn pin_layout(world: &mut World, entity: Entity) -> Option<PinnedLayout> {
    let rect = world.get::<ComputedRect>(entity)?.0;
    let parent = world.get::<Parent>(entity)?.0;
    let parent_rect = world.get::<ComputedRect>(parent)?.0;
    if world
        .get::<Style>(parent)
        .is_some_and(|s| s.layout.direction == FlexDirection::Stack)
        || world.get::<Style>(entity)?.layout.position != Position::Flex
    {
        return None;
    }
    // Settle authored dimensions before temporarily taking them out of flow.
    for slot in [
        AnimSlot::Left,
        AnimSlot::Right,
        AnimSlot::Top,
        AnimSlot::Bottom,
        AnimSlot::Width,
        AnimSlot::Height,
        AnimSlot::MinWidth,
        AnimSlot::MaxWidth,
        AnimSlot::MinHeight,
        AnimSlot::MaxHeight,
    ] {
        if let Some(target) = PropertyAnimationPool::style_target(world, entity, slot) {
            PropertyAnimationPool::snap_style_slot(world, entity, slot, target);
        }
    }
    let layout = &mut world
        .get_mut_with_change::<Style>(entity, ComponentChangeKind::Layout)?
        .layout;
    let saved = PinnedLayout::from_style(layout);
    PinnedLayout {
        position: Position::Absolute,
        left: Dimension::Px(rect.x - parent_rect.x),
        right: Dimension::Auto,
        top: Dimension::Px(rect.y - parent_rect.y),
        bottom: Dimension::Auto,
        width: Dimension::Px(rect.w),
        height: Dimension::Px(rect.h),
        min_width: Dimension::Auto,
        max_width: Dimension::Auto,
        min_height: Dimension::Auto,
        max_height: Dimension::Auto,
        grow: Fixed::ZERO,
        shrink: Fixed::ZERO,
    }
    .apply(layout);
    Some(saved)
}

fn restore_layout(world: &mut World, entity: Entity, pinned: Option<PinnedLayout>) {
    if let Some(pinned) = pinned
        && let Some(style) = world.get_mut_with_change::<Style>(entity, ComponentChangeKind::Layout)
    {
        pinned.apply(&mut style.layout);
    }
}

fn invalidate_parent(world: &mut World, entity: Entity) {
    if let Some(parent) = world.get::<Parent>(entity).map(|parent| parent.0) {
        world.invalidate(parent);
    }
}

fn restore_transform(world: &mut World, entity: Entity, transform: Option<TransformState>) {
    if let Some(transform) = transform {
        transform.apply(world, entity);
    } else if world.remove::<TransformState>(entity).is_some() {
        world.remove::<WidgetTransform>(entity);
        world.invalidate_transform(entity);
    }
}

pub(crate) fn finalize_exit(world: &mut World, entity: Entity) {
    if world.component_count(TypeId::of::<Exiting>()) == 0 || !world.has::<Exiting>(entity) {
        return;
    }
    let Some(driver) = world
        .resource::<PropertyAnimationPool>()
        .and_then(PropertyAnimationPool::style_driver)
    else {
        return;
    };
    (driver.finalize_exit)(world, entity);
}

pub(super) fn finalize_exit_active(world: &mut World, entity: Entity) {
    let Some(exiting) = world.remove::<Exiting>(entity) else {
        return;
    };
    if exiting.completion == ExitCompletion::Despawn
        && exiting
            .despawn_guard
            .is_none_or(|guard| guard(world, entity))
    {
        crate::ui::retirement::despawn_subtree(world, entity);
        invalidate_hit_test_geometry(world);
        return;
    }
    world.invalidate_subtree_paint(entity);
    PropertyAnimationPool::discard_exit_tracks(world, entity, None);
    if exiting.channels & !PresenceSpec::OPACITY != 0 {
        restore_transform(world, entity, exiting.resting_transform);
    }
    if let Some(opacity) = exiting.resting_opacity {
        AnimSlot::Opacity.present(world, entity, AnimValue::Opacity(opacity));
    }
    restore_layout(world, entity, exiting.pinned_layout);
    match exiting.completion {
        ExitCompletion::HideVisible => {
            if let Some(snapshot) = world.resource_mut::<crate::ui::render_system::LayoutSnapshot>()
            {
                snapshot.invalidate();
            }
            world.insert(entity, Hidden);
        }
        ExitCompletion::HideBranch => {
            if let Some(branch) = world.get_mut::<CachedBranchVisibility>(entity) {
                branch.selected = false;
            }
        }
        ExitCompletion::Despawn => world.mark_subtree_dirty(entity),
    }
    invalidate_hit_test_geometry(world);
    PropertyAnimationPool::snap_subtree(world, entity);
    if exiting.completion != ExitCompletion::Despawn {
        world.clear_subtree_dirty(entity);
    }
    invalidate_parent(world, entity);
    crate::ui::style::resume_class_reconciliation(world, entity);
    crate::ui::state::clear_hidden_interaction_states(world);
}

#[cfg(test)]
#[path = "../../../tests/unit/anim/property/presence/tests.rs"]
mod tests;

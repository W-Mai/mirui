use crate::ecs::Entity;
use crate::input::event::input::{InputEvent, PointerButton, PointerKind};
use crate::types::{Fixed, Fixed64};

use super::event::GestureEvent;
use super::system::GestureEvents;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum GestureState {
    #[default]
    Idle,
    /// Single finger down, threshold not yet crossed.
    Pending,
    Dragging,
    LongPressed,
    /// Two fingers down, neither pinch nor rotate threshold crossed.
    MultiPending,
    /// At least one of pinch or rotate is currently emitting.
    MultiActive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FingerPhase {
    #[default]
    Inactive,
    Pending,
    Dragging,
    LongPressed,
    Multi,
    ScrollClaimed,
}

pub(crate) const DRAG_THRESHOLD: Fixed = Fixed::from_int(12);
const LONG_PRESS_MS: u16 = 500;
/// 5% relative distance change wakes Pinch. Q24.8: 0.05 * 256 ≈ 13.
const PINCH_THRESHOLD: Fixed = Fixed::from_ratio(13, 256);
/// ≈0.1 rad (5.7°) wakes Rotate. Q24.8: 0.1 * 256 ≈ 26.
const ROTATE_THRESHOLD: Fixed = Fixed::from_ratio(26, 256);

pub(super) const MAX_FINGERS: usize = 4;

#[derive(Clone, Copy, Default)]
pub(super) struct Finger {
    pub pointer: (PointerKind, u8),
    pub active: bool,
    phase: FingerPhase,
    pub target: Option<Entity>,
    pub start_x: Fixed,
    pub start_y: Fixed,
    pub current_x: Fixed,
    pub current_y: Fixed,
    pub prev_x: Fixed,
    pub prev_y: Fixed,
    pub prev_ms: u32,
    pub down_ms: u32,
}

#[derive(Clone, Copy)]
struct MultiPair {
    slots: [usize; 2],
    target: Option<Entity>,
    initial_dist: Fixed,
    initial_angle: Fixed,
    last_emit_dist: Fixed,
    last_emit_angle: Fixed,
    pinch_emitting: bool,
    rotate_emitting: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct SinglePress {
    pub target: Entity,
    pub pointer: (PointerKind, u8),
    pub x: Fixed,
    pub y: Fixed,
}

pub(crate) struct ExtendedGestureOps {
    capture_multi_baseline: fn(&mut GestureRecognizer, usize, usize, Option<Entity>),
    emit_multi: fn(&mut GestureRecognizer, &mut GestureEvents),
    pub(crate) check_long_press: fn(&mut GestureRecognizer, u32, &mut GestureEvents),
    pub(crate) resolve_multi_gesture_target:
        fn(&crate::ecs::World, Entity, Entity) -> Option<Entity>,
}

static EXTENDED_GESTURE_OPS: ExtendedGestureOps = ExtendedGestureOps {
    capture_multi_baseline: GestureRecognizer::capture_multi_baseline,
    emit_multi: GestureRecognizer::emit_multi,
    check_long_press: GestureRecognizer::check_long_press_extended,
    resolve_multi_gesture_target: crate::input::event::resolve_multi_gesture_target,
};

pub struct GestureRecognizer {
    pub(super) state: GestureState,
    fingers: [Finger; MAX_FINGERS],
    multi: Option<MultiPair>,
    extended: Option<&'static ExtendedGestureOps>,
    drag_threshold: Fixed,

    /// Global scroll-claim override for standalone callers; per-pointer scroll
    /// claims isolate the scrolling finger so unrelated pointers remain active.
    pub scroll_claimed: bool,
}

impl Default for GestureRecognizer {
    fn default() -> Self {
        Self {
            extended: Some(&EXTENDED_GESTURE_OPS),
            ..Self::core_only()
        }
    }
}

impl GestureRecognizer {
    pub(crate) fn core_only() -> Self {
        Self {
            state: GestureState::Idle,
            fingers: [Finger::default(); MAX_FINGERS],
            multi: None,
            extended: None,
            drag_threshold: DRAG_THRESHOLD,
            scroll_claimed: false,
        }
    }

    pub(crate) fn enable_extended(&mut self) {
        self.extended = Some(&EXTENDED_GESTURE_OPS);
    }

    #[inline]
    pub(crate) fn set_drag_threshold(&mut self, threshold: Fixed) {
        self.drag_threshold = threshold.max(Fixed::ZERO);
    }

    #[inline]
    pub(crate) fn extended_ops(&self) -> Option<&'static ExtendedGestureOps> {
        self.extended
    }
    pub(crate) fn has_active_target(&self) -> bool {
        self.captured_target().is_some() && self.state != GestureState::Idle
    }

    pub(crate) fn has_active_pointer(&self, pointer: (PointerKind, u8)) -> bool {
        self.find_slot(pointer).is_some()
    }

    pub(crate) fn pending_targets(&self) -> [Option<Entity>; MAX_FINGERS] {
        let mut targets = [None; MAX_FINGERS];
        for (dst, finger) in targets.iter_mut().zip(self.fingers.iter()) {
            if finger.active && finger.phase == FingerPhase::Pending {
                *dst = finger.target;
            }
        }
        targets
    }

    pub(crate) fn single_press_for(&self, pointer: (PointerKind, u8)) -> Option<SinglePress> {
        if self.scroll_claimed {
            return None;
        }
        let slot = self.find_slot(pointer)?;
        let finger = &self.fingers[slot];
        if !matches!(
            finger.phase,
            FingerPhase::Pending | FingerPhase::LongPressed
        ) {
            return None;
        }
        Some(SinglePress {
            target: finger.target?,
            pointer: finger.pointer,
            x: finger.current_x,
            y: finger.current_y,
        })
    }

    /// Marks `pointer` as claimed by a scroll gesture without suppressing
    /// concurrent gestures on other pointers.
    pub(crate) fn claim_scroll(&mut self, pointer: (PointerKind, u8)) {
        let Some(slot) = self.find_slot(pointer) else {
            return;
        };
        if self
            .multi
            .is_some_and(|pair| pair.slots[0] == slot || pair.slots[1] == slot)
        {
            self.end_multi_pair_keeping(Some(slot));
        }
        self.fingers[slot].phase = FingerPhase::ScrollClaimed;
        self.refresh_summary_state();
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(
        &mut self,
        event: &InputEvent,
        elapsed_ms: u32,
        hit_target: Option<Entity>,
        events_out: &mut GestureEvents,
    ) {
        self.update_with_multi_resolver(event, elapsed_ms, hit_target, |_, _| None, events_out);
    }

    /// Feeds one input event, using `resolve_multi` to decide whether two
    /// fingers landing on distinct entities should pair into a `Pinch`/`Rotate`
    /// multi-touch gesture on a shared ancestor or track independently.
    pub(crate) fn update_with_multi_resolver(
        &mut self,
        event: &InputEvent,
        elapsed_ms: u32,
        hit_target: Option<Entity>,
        resolve_multi: impl FnMut(Entity, Entity) -> Option<Entity>,
        events_out: &mut GestureEvents,
    ) {
        if self.scroll_claimed {
            if matches!(
                event,
                InputEvent::PointerUp {
                    button: PointerButton::Primary,
                    ..
                } | InputEvent::PointerCancel { .. }
            ) {
                if let InputEvent::PointerUp { kind, id, .. }
                | InputEvent::PointerCancel { kind, id, .. } = event
                {
                    self.release_finger((*kind, *id));
                }
                if self.active_count() == 0 {
                    self.reset();
                } else {
                    self.refresh_summary_state();
                }
            } else if matches!(event, InputEvent::AppSuspend) {
                self.reset();
            }
            return;
        }

        match event {
            InputEvent::PointerDown {
                kind,
                id,
                button: PointerButton::Primary,
                x,
                y,
            } => self.on_down((*kind, *id), *x, *y, elapsed_ms, hit_target, resolve_multi),
            InputEvent::PointerMove { kind, id, x, y } => {
                self.on_move((*kind, *id), *x, *y, elapsed_ms, events_out)
            }
            InputEvent::PointerUp {
                kind,
                id,
                button: PointerButton::Primary,
                x,
                y,
            } => self.on_up((*kind, *id), *x, *y, elapsed_ms, events_out),
            InputEvent::PointerCancel { kind, id, x, y } => {
                self.on_cancel((*kind, *id), *x, *y, events_out)
            }
            InputEvent::AppSuspend => self.cancel_active(events_out),
            _ => {}
        }
    }

    fn on_down(
        &mut self,
        pointer: (PointerKind, u8),
        x: Fixed,
        y: Fixed,
        elapsed_ms: u32,
        hit_target: Option<Entity>,
        mut resolve_multi: impl FnMut(Entity, Entity) -> Option<Entity>,
    ) {
        let Some(new_target) = hit_target else {
            return;
        };
        if self.find_slot(pointer).is_some() {
            return;
        }
        let Some(new_slot) = self.alloc_slot() else {
            return;
        };

        // Check whether this finger should pair with an existing Pending finger
        // into a 2-finger Pinch/Rotate interaction.
        if self.multi.is_none()
            && let Some(ops) = self.extended
        {
            let mut partner: Option<(usize, Entity)> = None;
            for (slot, finger) in self.fingers.iter().enumerate() {
                if !finger.active || finger.phase != FingerPhase::Pending {
                    continue;
                }
                let Some(existing_target) = finger.target else {
                    continue;
                };
                if existing_target == new_target {
                    partner = Some((slot, existing_target));
                    break;
                }
                if let Some(common) = resolve_multi(existing_target, new_target) {
                    partner = Some((slot, common));
                    break;
                }
            }
            if let Some((s0, multi_target)) = partner {
                self.fingers[s0].phase = FingerPhase::Multi;
                self.fingers[new_slot] = Finger {
                    pointer,
                    active: true,
                    phase: FingerPhase::Multi,
                    target: Some(new_target),
                    start_x: x,
                    start_y: y,
                    current_x: x,
                    current_y: y,
                    prev_x: x,
                    prev_y: y,
                    prev_ms: elapsed_ms,
                    down_ms: elapsed_ms,
                };
                (ops.capture_multi_baseline)(self, s0, new_slot, Some(multi_target));
                self.refresh_summary_state();
                return;
            }
        }

        // Independent concurrent gesture slot for this pointer.
        self.fingers[new_slot] = Finger {
            pointer,
            active: true,
            phase: FingerPhase::Pending,
            target: Some(new_target),
            start_x: x,
            start_y: y,
            current_x: x,
            current_y: y,
            prev_x: x,
            prev_y: y,
            prev_ms: elapsed_ms,
            down_ms: elapsed_ms,
        };
        self.refresh_summary_state();
    }

    fn on_move(
        &mut self,
        pointer: (PointerKind, u8),
        x: Fixed,
        y: Fixed,
        elapsed_ms: u32,
        events_out: &mut GestureEvents,
    ) {
        let Some(slot) = self.find_slot(pointer) else {
            return;
        };
        if self.fingers[slot].phase == FingerPhase::ScrollClaimed {
            return;
        }
        let f = &mut self.fingers[slot];
        f.prev_x = f.current_x;
        f.prev_y = f.current_y;
        f.prev_ms = elapsed_ms;
        f.current_x = x;
        f.current_y = y;

        match f.phase {
            FingerPhase::Pending => {
                let f0 = *f;
                let dx = f0.current_x - f0.start_x;
                let dy = f0.current_y - f0.start_y;
                if dist(dx, dy) > self.drag_threshold {
                    self.fingers[slot].phase = FingerPhase::Dragging;
                    if let Some(target) = f0.target {
                        events_out.push(GestureEvent::DragStart {
                            x: f0.start_x,
                            y: f0.start_y,
                            target,
                        });
                        events_out.push(GestureEvent::DragMove {
                            x: f0.current_x,
                            y: f0.current_y,
                            dx,
                            dy,
                            target,
                        });
                    }
                    self.refresh_summary_state();
                }
            }
            FingerPhase::Dragging => {
                let f0 = *f;
                if let Some(target) = f0.target {
                    events_out.push(GestureEvent::DragMove {
                        x: f0.current_x,
                        y: f0.current_y,
                        dx: f0.current_x - f0.start_x,
                        dy: f0.current_y - f0.start_y,
                        target,
                    });
                }
            }
            FingerPhase::Multi => {
                if let Some(ops) = self.extended {
                    (ops.emit_multi)(self, events_out);
                }
                self.refresh_summary_state();
            }
            FingerPhase::LongPressed | FingerPhase::ScrollClaimed | FingerPhase::Inactive => {}
        }
    }

    fn on_up(
        &mut self,
        pointer: (PointerKind, u8),
        x: Fixed,
        y: Fixed,
        elapsed_ms: u32,
        events_out: &mut GestureEvents,
    ) {
        let Some(slot) = self.find_slot(pointer) else {
            return;
        };
        let lifting = self.fingers[slot];

        match lifting.phase {
            FingerPhase::Pending => {
                self.fingers[slot] = Finger::default();
                if let Some(target) = lifting.target {
                    events_out.push(GestureEvent::Tap { x, y, target });
                }
            }
            FingerPhase::Dragging => {
                self.fingers[slot] = Finger::default();
                if let Some(target) = lifting.target {
                    let dt_ms = elapsed_ms.wrapping_sub(lifting.prev_ms).max(1);
                    let vx = (x - lifting.prev_x) * Fixed::from_int(1000)
                        / Fixed::from_int(dt_ms as i32);
                    let vy = (y - lifting.prev_y) * Fixed::from_int(1000)
                        / Fixed::from_int(dt_ms as i32);
                    events_out.push(GestureEvent::DragEnd {
                        x,
                        y,
                        vx,
                        vy,
                        target,
                    });
                }
            }
            FingerPhase::LongPressed | FingerPhase::ScrollClaimed | FingerPhase::Inactive => {
                self.fingers[slot] = Finger::default();
            }
            FingerPhase::Multi => {
                // Lifting either finger ends the multi-touch pair without
                // falling back to single-finger drag on the survivor, while
                // keeping any unrelated concurrent pointers untouched.
                self.end_multi_pair_keeping(None);
            }
        }
        self.refresh_summary_state();
    }

    fn on_cancel(
        &mut self,
        pointer: (PointerKind, u8),
        x: Fixed,
        y: Fixed,
        events_out: &mut GestureEvents,
    ) {
        let Some(slot) = self.find_slot(pointer) else {
            return;
        };
        let cancelling = self.fingers[slot];
        match cancelling.phase {
            FingerPhase::Dragging => {
                self.fingers[slot] = Finger::default();
                if let Some(target) = cancelling.target {
                    events_out.push(GestureEvent::DragCancel { x, y, target });
                }
            }
            FingerPhase::Multi => {
                self.end_multi_pair_keeping(None);
            }
            _ => {
                self.fingers[slot] = Finger::default();
            }
        }
        self.refresh_summary_state();
    }

    pub(crate) fn captured_target(&self) -> Option<Entity> {
        self.multi.and_then(|pair| pair.target).or_else(|| {
            self.fingers
                .iter()
                .find_map(|f| f.active.then_some(f.target).flatten())
        })
    }

    pub(crate) fn find_captured_target(
        &self,
        mut predicate: impl FnMut(Entity) -> bool,
    ) -> Option<Entity> {
        if let Some(target) = self.multi.and_then(|pair| pair.target)
            && predicate(target)
        {
            return Some(target);
        }
        for finger in &self.fingers {
            if finger.active
                && let Some(target) = finger.target
                && predicate(target)
            {
                return Some(target);
            }
        }
        None
    }

    pub(crate) fn release_captures_matching(
        &mut self,
        mut predicate: impl FnMut(Entity) -> bool,
        mut on_cancel: impl FnMut(GestureEvent),
    ) {
        if let Some(pair) = self.multi {
            let matches_multi = pair.target.is_some_and(&mut predicate)
                || self.fingers[pair.slots[0]]
                    .target
                    .is_some_and(&mut predicate)
                || self.fingers[pair.slots[1]]
                    .target
                    .is_some_and(&mut predicate);
            if matches_multi {
                self.end_multi_pair_keeping(None);
            }
        }
        for finger in &mut self.fingers {
            if !finger.active {
                continue;
            }
            if let Some(target) = finger.target
                && predicate(target)
            {
                if finger.phase == FingerPhase::Dragging {
                    on_cancel(GestureEvent::DragCancel {
                        x: finger.current_x,
                        y: finger.current_y,
                        target,
                    });
                }
                *finger = Finger::default();
            }
        }
        if self.active_count() == 0 {
            self.scroll_claimed = false;
        }
        self.refresh_summary_state();
    }

    fn cancel_active(&mut self, events_out: &mut GestureEvents) {
        for finger in &self.fingers {
            if finger.active
                && finger.phase == FingerPhase::Dragging
                && let Some(target) = finger.target
            {
                events_out.push(GestureEvent::DragCancel {
                    x: finger.current_x,
                    y: finger.current_y,
                    target,
                });
            }
        }
        self.reset();
    }

    fn end_multi_pair_keeping(&mut self, keep_slot: Option<usize>) {
        if let Some(pair) = self.multi.take() {
            for slot in pair.slots {
                if keep_slot != Some(slot) {
                    self.fingers[slot] = Finger::default();
                }
            }
        }
    }

    fn capture_multi_baseline(&mut self, s0: usize, s1: usize, target: Option<Entity>) {
        let (f0, f1) = (self.fingers[s0], self.fingers[s1]);
        let dx = f1.current_x - f0.current_x;
        let dy = f1.current_y - f0.current_y;
        let initial_dist = dist(dx, dy).max(Fixed::from_ratio(1, 256));
        let initial_angle = Fixed::atan2(dy, dx);
        self.multi = Some(MultiPair {
            slots: [s0, s1],
            target,
            initial_dist,
            initial_angle,
            last_emit_dist: initial_dist,
            last_emit_angle: initial_angle,
            pinch_emitting: false,
            rotate_emitting: false,
        });
    }

    fn emit_multi(&mut self, events_out: &mut GestureEvents) {
        let Some(mut pair) = self.multi else {
            return;
        };
        let f0 = self.fingers[pair.slots[0]];
        let f1 = self.fingers[pair.slots[1]];
        if !f0.active || !f1.active {
            return;
        }
        let dx = f1.current_x - f0.current_x;
        let dy = f1.current_y - f0.current_y;
        let cur_dist = dist(dx, dy);
        let cur_angle = Fixed::atan2(dy, dx);

        let scale = cur_dist / pair.initial_dist;
        let angle_total = wrap_pi(cur_angle - pair.initial_angle);
        let center_x = (f0.current_x + f1.current_x) / Fixed::from_int(2);
        let center_y = (f0.current_y + f1.current_y) / Fixed::from_int(2);

        let scale_off = (scale - Fixed::ONE).abs();
        if !pair.pinch_emitting && scale_off > PINCH_THRESHOLD {
            pair.pinch_emitting = true;
        }
        if !pair.rotate_emitting && angle_total.abs() > ROTATE_THRESHOLD {
            pair.rotate_emitting = true;
        }

        if let Some(target) = pair.target {
            if pair.pinch_emitting {
                let pinch_increment = Fixed64::from_fixed(cur_dist)
                    / Fixed64::from_fixed(pair.last_emit_dist.max(Fixed::from_ratio(1, 256)));
                pair.last_emit_dist = cur_dist;
                events_out.push(GestureEvent::Pinch {
                    x: center_x,
                    y: center_y,
                    scale_delta: pinch_increment,
                    target,
                });
            }
            if pair.rotate_emitting {
                let rotate_increment = wrap_pi(cur_angle - pair.last_emit_angle);
                pair.last_emit_angle = cur_angle;
                events_out.push(GestureEvent::Rotate {
                    x: center_x,
                    y: center_y,
                    angle: rotate_increment,
                    target,
                });
            }
        }
        self.multi = Some(pair);
    }

    fn alloc_slot(&self) -> Option<usize> {
        self.fingers.iter().position(|f| !f.active)
    }

    fn find_slot(&self, pointer: (PointerKind, u8)) -> Option<usize> {
        self.fingers
            .iter()
            .position(|f| f.active && f.pointer == pointer)
    }

    fn active_count(&self) -> usize {
        self.fingers.iter().filter(|f| f.active).count()
    }

    fn release_finger(&mut self, pointer: (PointerKind, u8)) {
        let Some(slot) = self.find_slot(pointer) else {
            return;
        };
        if self
            .multi
            .is_some_and(|pair| pair.slots[0] == slot || pair.slots[1] == slot)
        {
            self.end_multi_pair_keeping(None);
        } else {
            self.fingers[slot] = Finger::default();
        }
    }

    pub fn check_long_press(&mut self, elapsed_ms: u32, events_out: &mut GestureEvents) {
        if let Some(ops) = self.extended {
            (ops.check_long_press)(self, elapsed_ms, events_out);
        }
    }

    fn check_long_press_extended(&mut self, elapsed_ms: u32, events_out: &mut GestureEvents) {
        if self.scroll_claimed {
            return;
        }
        let mut changed = false;
        for finger in &mut self.fingers {
            if finger.active && finger.phase == FingerPhase::Pending {
                let held = elapsed_ms.wrapping_sub(finger.down_ms);
                if held >= LONG_PRESS_MS as u32 {
                    finger.phase = FingerPhase::LongPressed;
                    changed = true;
                    if let Some(target) = finger.target {
                        events_out.push(GestureEvent::LongPress {
                            x: finger.current_x,
                            y: finger.current_y,
                            target,
                        });
                    }
                }
            }
        }
        if changed {
            self.refresh_summary_state();
        }
    }

    fn refresh_summary_state(&mut self) {
        if let Some(pair) = self.multi {
            self.state = if pair.pinch_emitting || pair.rotate_emitting {
                GestureState::MultiActive
            } else {
                GestureState::MultiPending
            };
            return;
        }
        let mut summary = GestureState::Idle;
        for finger in &self.fingers {
            if !finger.active {
                continue;
            }
            let next = match finger.phase {
                FingerPhase::Dragging => GestureState::Dragging,
                FingerPhase::LongPressed => GestureState::LongPressed,
                FingerPhase::Pending | FingerPhase::ScrollClaimed => GestureState::Pending,
                FingerPhase::Multi => GestureState::MultiPending,
                FingerPhase::Inactive => GestureState::Idle,
            };
            if matches!(next, GestureState::Dragging) {
                summary = next;
                break;
            }
            if summary == GestureState::Idle
                || (summary == GestureState::Pending && next == GestureState::LongPressed)
            {
                summary = next;
            }
        }
        self.state = summary;
    }

    fn reset(&mut self) {
        self.state = GestureState::Idle;
        self.multi = None;
        self.scroll_claimed = false;
        for f in self.fingers.iter_mut() {
            *f = Finger::default();
        }
    }
}

fn dist(dx: Fixed, dy: Fixed) -> Fixed {
    (dx * dx + dy * dy).sqrt()
}

/// Keep a (signed) angle in (-π, π] so `cur - prev` doesn't jump 2π
/// at the wrap boundary.
fn wrap_pi(mut a: Fixed) -> Fixed {
    let pi = Fixed::PI;
    let two_pi = pi + pi;
    while a > pi {
        a -= two_pi;
    }
    while a <= -pi {
        a += two_pi;
    }
    a
}

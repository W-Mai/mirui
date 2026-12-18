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

const DRAG_THRESHOLD: Fixed = Fixed::from_int(12);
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
pub(crate) struct SinglePress {
    pub target: Entity,
    pub pointer: (PointerKind, u8),
    pub x: Fixed,
    pub y: Fixed,
}

#[derive(Default)]
pub struct GestureRecognizer {
    pub(super) state: GestureState,
    fingers: [Finger; MAX_FINGERS],
    /// First-finger hit-test target; persists for the whole interaction
    /// even after the finger lifts in multi-touch.
    target: Option<Entity>,

    // Multi-touch baseline captured when the second finger lands.
    initial_dist: Fixed,
    initial_angle: Fixed,
    last_emit_dist: Fixed,
    last_emit_angle: Fixed,
    pinch_emitting: bool,
    rotate_emitting: bool,

    pub scroll_claimed: bool,
}

impl GestureRecognizer {
    pub(crate) fn can_start_press(&self) -> bool {
        self.state == GestureState::Idle
    }

    pub(crate) fn has_active_target(&self) -> bool {
        self.target.is_some() && self.state != GestureState::Idle
    }

    pub(crate) fn has_active_pointer(&self, pointer: (PointerKind, u8)) -> bool {
        self.find_slot(pointer).is_some()
    }

    pub(crate) fn single_press(&self) -> Option<SinglePress> {
        if self.scroll_claimed
            || !matches!(
                self.state,
                GestureState::Pending | GestureState::LongPressed
            )
        {
            return None;
        }
        let finger = self.fingers.first().filter(|finger| finger.active)?;
        Some(SinglePress {
            target: self.target?,
            pointer: finger.pointer,
            x: finger.current_x,
            y: finger.current_y,
        })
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
            } => self.on_down((*kind, *id), *x, *y, elapsed_ms, hit_target, events_out),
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
        _events_out: &mut GestureEvents,
    ) {
        if self.find_slot(pointer).is_some() {
            return;
        }
        match self.state {
            GestureState::Idle => {
                let slot = 0;
                self.fingers[slot] = Finger {
                    pointer,
                    active: true,
                    start_x: x,
                    start_y: y,
                    current_x: x,
                    current_y: y,
                    prev_x: x,
                    prev_y: y,
                    prev_ms: elapsed_ms,
                    down_ms: elapsed_ms,
                };
                self.target = hit_target;
                self.state = GestureState::Pending;
            }
            GestureState::Pending => {
                if let Some(slot) = self.alloc_slot() {
                    self.fingers[slot] = Finger {
                        pointer,
                        active: true,
                        start_x: x,
                        start_y: y,
                        current_x: x,
                        current_y: y,
                        prev_x: x,
                        prev_y: y,
                        prev_ms: elapsed_ms,
                        down_ms: elapsed_ms,
                    };
                    self.capture_multi_baseline();
                    self.state = GestureState::MultiPending;
                }
            }
            // Drag in progress: ignore extra fingers (don't promote mid-drag,
            // user-facing experience matters more than feature coverage).
            GestureState::Dragging | GestureState::LongPressed => {}
            GestureState::MultiPending | GestureState::MultiActive => {
                // Ignore third / fourth finger while two are active.
            }
        }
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
        let f = &mut self.fingers[slot];
        f.prev_x = f.current_x;
        f.prev_y = f.current_y;
        f.prev_ms = elapsed_ms;
        f.current_x = x;
        f.current_y = y;

        match self.state {
            GestureState::Pending => {
                let f0 = self.fingers[0];
                let dx = f0.current_x - f0.start_x;
                let dy = f0.current_y - f0.start_y;
                if dist(dx, dy) > DRAG_THRESHOLD {
                    self.state = GestureState::Dragging;
                    if let Some(target) = self.target {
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
                }
            }
            GestureState::Dragging => {
                let f0 = self.fingers[0];
                if let Some(target) = self.target {
                    events_out.push(GestureEvent::DragMove {
                        x: f0.current_x,
                        y: f0.current_y,
                        dx: f0.current_x - f0.start_x,
                        dy: f0.current_y - f0.start_y,
                        target,
                    });
                }
            }
            GestureState::MultiPending | GestureState::MultiActive => {
                self.emit_multi(events_out);
            }
            _ => {}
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
        let was = self.state;
        let active_before = self.active_count();
        let Some(slot) = self.find_slot(pointer) else {
            return;
        };
        let lifting = self.fingers[slot];
        self.release_finger(pointer);

        match was {
            GestureState::Pending => {
                if let Some(target) = self.target {
                    events_out.push(GestureEvent::Tap { x, y, target });
                }
                self.reset();
            }
            GestureState::Dragging => {
                if let Some(target) = self.target {
                    let f = lifting;
                    let dt_ms = elapsed_ms.wrapping_sub(f.prev_ms).max(1);
                    let vx = (x - f.prev_x) * Fixed::from_int(1000) / Fixed::from_int(dt_ms as i32);
                    let vy = (y - f.prev_y) * Fixed::from_int(1000) / Fixed::from_int(dt_ms as i32);
                    events_out.push(GestureEvent::DragEnd {
                        x,
                        y,
                        vx,
                        vy,
                        target,
                    });
                }
                self.reset();
            }
            GestureState::LongPressed => {
                self.reset();
            }
            GestureState::MultiPending | GestureState::MultiActive => {
                // Either finger lifting ends multi-touch — simpler and matches
                // the physical "let go" experience. Don't fall back to single-
                // finger tracking on the survivor.
                if active_before <= 2 {
                    self.reset();
                }
            }
            GestureState::Idle => {}
        }
    }

    fn on_cancel(
        &mut self,
        pointer: (PointerKind, u8),
        x: Fixed,
        y: Fixed,
        events_out: &mut GestureEvents,
    ) {
        if self.find_slot(pointer).is_none() {
            return;
        }
        if self.state == GestureState::Dragging
            && let Some(target) = self.target
        {
            events_out.push(GestureEvent::DragCancel { x, y, target });
        }
        self.reset();
    }

    pub(crate) fn captured_target(&self) -> Option<Entity> {
        self.target
    }

    pub(crate) fn release_capture(&mut self) -> Option<GestureEvent> {
        let finger = self.fingers.iter().find(|finger| finger.active).copied();
        let cancellation = if self.state == GestureState::Dragging
            && let (Some(target), Some(finger)) = (self.target, finger)
        {
            Some(GestureEvent::DragCancel {
                x: finger.current_x,
                y: finger.current_y,
                target,
            })
        } else {
            None
        };
        self.reset();
        cancellation
    }

    fn cancel_active(&mut self, events_out: &mut GestureEvents) {
        if let Some(event) = self.release_capture() {
            events_out.push(event);
        }
    }

    fn capture_multi_baseline(&mut self) {
        let (f0, f1) = (self.fingers[0], self.fingers[1]);
        let dx = f1.current_x - f0.current_x;
        let dy = f1.current_y - f0.current_y;
        self.initial_dist = dist(dx, dy).max(Fixed::from_ratio(1, 256));
        self.initial_angle = Fixed::atan2(dy, dx);
        self.last_emit_dist = self.initial_dist;
        self.last_emit_angle = self.initial_angle;
        self.pinch_emitting = false;
        self.rotate_emitting = false;
    }

    fn emit_multi(&mut self, events_out: &mut GestureEvents) {
        let f0 = self.fingers[0];
        let f1 = self.fingers[1];
        if !f0.active || !f1.active {
            return;
        }
        let dx = f1.current_x - f0.current_x;
        let dy = f1.current_y - f0.current_y;
        let cur_dist = dist(dx, dy);
        let cur_angle = Fixed::atan2(dy, dx);

        let scale = cur_dist / self.initial_dist;
        let angle_total = wrap_pi(cur_angle - self.initial_angle);
        let center_x = (f0.current_x + f1.current_x) / Fixed::from_int(2);
        let center_y = (f0.current_y + f1.current_y) / Fixed::from_int(2);

        let scale_off = (scale - Fixed::ONE).abs();
        if !self.pinch_emitting && scale_off > PINCH_THRESHOLD {
            self.pinch_emitting = true;
        }
        if !self.rotate_emitting && angle_total.abs() > ROTATE_THRESHOLD {
            self.rotate_emitting = true;
        }

        if self.pinch_emitting || self.rotate_emitting {
            self.state = GestureState::MultiActive;
        }

        if let Some(target) = self.target {
            if self.pinch_emitting {
                let pinch_increment = Fixed64::from_fixed(cur_dist)
                    / Fixed64::from_fixed(self.last_emit_dist.max(Fixed::from_ratio(1, 256)));
                self.last_emit_dist = cur_dist;
                events_out.push(GestureEvent::Pinch {
                    x: center_x,
                    y: center_y,
                    scale_delta: pinch_increment,
                    target,
                });
            }
            if self.rotate_emitting {
                let rotate_increment = wrap_pi(cur_angle - self.last_emit_angle);
                self.last_emit_angle = cur_angle;
                events_out.push(GestureEvent::Rotate {
                    x: center_x,
                    y: center_y,
                    angle: rotate_increment,
                    target,
                });
            }
        }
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
        if let Some(slot) = self.find_slot(pointer) {
            self.fingers[slot] = Finger::default();
        }
    }

    pub fn check_long_press(&mut self, elapsed_ms: u32, events_out: &mut GestureEvents) {
        if self.state == GestureState::Pending && !self.scroll_claimed {
            let held = elapsed_ms.wrapping_sub(self.fingers[0].down_ms);
            if held >= LONG_PRESS_MS as u32 {
                self.state = GestureState::LongPressed;
                if let Some(target) = self.target {
                    events_out.push(GestureEvent::LongPress {
                        x: self.fingers[0].current_x,
                        y: self.fingers[0].current_y,
                        target,
                    });
                }
            }
        }
    }

    fn reset(&mut self) {
        self.state = GestureState::Idle;
        self.target = None;
        self.scroll_claimed = false;
        for f in self.fingers.iter_mut() {
            *f = Finger::default();
        }
        self.pinch_emitting = false;
        self.rotate_emitting = false;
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

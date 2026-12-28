use super::data::{Page, Phase, Snapshot as View};
use super::{copy, style::*};
use crate::anim::{Tween, TweenConfig, ease};
use crate::prelude::*;
use crate::types::Transform;
use alloc::{string::String, vec::Vec};

pub(crate) mod timing {
    use super::*;

    pub const TRAVEL: TweenConfig = TweenConfig::new(240, &ease::OUT_CUBIC);
    pub const SETTLED_MS: u16 = 800;
    pub const HOP_MS: u16 = 300;
    pub const RECOIL_MS: u16 = 240;
    pub const FOCUS_PULSE_MS: u16 = 240;
    pub const PRESS_MS: u16 = 120;
    pub const PRESS_FADE_MS: u16 = 180;
    pub const FLAG_RISE_MS: u16 = 240;
    pub const WALK_FRAME_MS: u16 = 90;
    pub const WAVE_MS: u16 = 1200;
    pub const WAVE_STEP_MS: u16 = 32;
    pub const WAVE_COUNT: u16 = 3;
    pub const CHOICE_WAVE_MS: u16 = 600;
    pub const DUST_MS: u16 = 260;
    pub const STARS_MS: u16 = 420;
    pub const HOST_HOP_DELAY_MS: u16 = 70;
    pub const SIGNAL_STAGGER_MS: u16 = 55;
    pub const ACTIVITY_MS: u16 = 450;
    pub const ACTIVITY_STAGGER_MS: u16 = 105;

    pub fn progress(age: u16, duration: u16) -> super::Fixed {
        super::Fixed::from_ratio(i32::from(age.min(duration)), i32::from(duration))
    }
}

pub(super) mod anchors {
    use super::Fixed;

    pub const CHOICE_LEFT: Fixed = Fixed::from_ratio(1, 4);
    pub const CHOICE_RIGHT: Fixed = Fixed::from_ratio(3, 4);
    pub const HOST_HOME: Fixed = Fixed::from_ratio(1, 5);
    pub const HOST_EXIT: Fixed = Fixed::from_ratio(1, 10);
    pub const HOST_START: Fixed = Fixed::from_ratio(73, 100);
    pub const GUEST_HOME: Fixed = Fixed::from_ratio(4, 5);
    pub const GUEST_GATE: Fixed = Fixed::from_ratio(98, 100);
    pub const GUEST_APPROACH: Fixed = Fixed::from_ratio(94, 100);
    pub const GUEST_CHECK: Fixed = Fixed::from_ratio(88, 100);
    pub const GUEST_EXIT: Fixed = Fixed::from_ratio(3, 10);
    pub const GATE: Fixed = Fixed::from_ratio(9, 10);
}

use timing::SETTLED_MS;
#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/nearby/motion.rs"]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Frame {
    pub external_actor: bool,
    pub page: Page,
    pub phase: Phase,
    pub selected: Option<usize>,
    pub ready: bool,
    pub connected: bool,
    pub network_only: bool,
    pub selection: u16,
    pub pulse: u16,
    pub phase_age: u16,
    pub press: u16,
    pub wave: Option<u16>,
    pub walker: Fixed,
    pub deck: Fixed,
    pub host: Fixed,
    pub guest: Fixed,
    pub walking: bool,
    pub host_walking: bool,
    pub guest_walking: bool,
    pub visitor: bool,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            external_actor: false,
            page: Page::Choice,
            phase: Phase::Idle,
            selected: None,
            ready: false,
            connected: false,
            network_only: false,
            selection: SETTLED_MS,
            pulse: SETTLED_MS,
            phase_age: SETTLED_MS,
            press: SETTLED_MS,
            wave: None,
            walker: anchors::CHOICE_LEFT,
            deck: Fixed::ZERO,
            host: anchors::HOST_HOME,
            guest: anchors::GUEST_HOME,
            walking: false,
            host_walking: false,
            guest_walking: false,
            visitor: false,
        }
    }
}

#[derive(PartialEq, Eq)]
struct SceneKey<R = String> {
    page: Page,
    phase: Phase,
    ready: bool,
    connected: bool,
    network_only: bool,
    room: R,
}

impl<R: AsRef<str>> SceneKey<R> {
    fn same_page<S: AsRef<str>>(&self, other: &SceneKey<S>) -> bool {
        self.page == other.page && self.room.as_ref() == other.room.as_ref()
    }
    fn same_state<S: AsRef<str>>(&self, other: &SceneKey<S>) -> bool {
        self.same_page(other)
            && self.phase == other.phase
            && self.ready == other.ready
            && self.connected == other.connected
            && self.network_only == other.network_only
    }

    fn is_session(&self) -> bool {
        matches!(self.page, Page::Host | Page::Joined | Page::Leaving)
    }
}

#[derive(Default)]
pub(super) struct Timeline {
    key: Option<SceneKey>,
    selected: Option<usize>,
    catalog: Option<(String, Vec<super::data::GameRow>)>,
    selection_at: Option<u64>,
    pulse_at: Option<u64>,
    phase_at: Option<u64>,
    press_at: Option<u64>,
    press_sequence: u64,
    walker: Travel,
    deck: Travel,
    host: Travel,
    guest: Travel,
    visitor: bool,
}

struct Travel {
    tween: Tween,
    at: u64,
}

impl Default for Travel {
    fn default() -> Self {
        Self {
            tween: Tween::preset(Fixed::ZERO, Fixed::ZERO, timing::TRAVEL),
            at: 0,
        }
    }
}

impl Travel {
    fn sample(&self, now: u64) -> Tween {
        let mut tween = self.tween;
        tween.tick(
            now.saturating_sub(self.at)
                .min(u64::from(tween.duration_ms)) as u16,
        );
        tween
    }
    fn moving(&self, now: u64) -> bool {
        !self.sample(now).is_finished()
    }
    fn value(&self, now: u64) -> Fixed {
        self.sample(now).value()
    }
    fn target(&mut self, target: Fixed, now: u64, snap: bool) {
        if snap {
            self.tween = Tween::preset(target, target, timing::TRAVEL);
            self.at = now;
        } else if self.tween.to != target {
            self.tween = self.sample(now);
            self.tween.retarget(target, timing::TRAVEL);
            self.at = now;
        }
    }
}

fn age(now: u64, start: Option<u64>) -> u16 {
    start.map_or(SETTLED_MS, |start| {
        now.saturating_sub(start).min(u64::from(SETTLED_MS)) as u16
    })
}

impl Timeline {
    pub(super) fn sample(
        &mut self,
        view: &View,
        selected: Option<usize>,
        now: u64,
        press: u64,
        loading: bool,
    ) -> Frame {
        let key = SceneKey {
            page: view.scene_page(),
            phase: copy::phase(&view.presentation()),
            ready: view.ready,
            connected: view.connected,
            network_only: view.network_only,
            room: view.room_name.as_str(),
        };
        let page_changed = self.key.as_ref().is_none_or(|old| !old.same_page(&key));
        let catalog_changed = if matches!(view.page, Page::Games | Page::Candidates) {
            self.catalog
                .as_ref()
                .is_none_or(|(path, entries)| path != &view.core || entries != &view.entries)
        } else {
            self.catalog.is_some()
        };
        let deck_target = if view.lobby && view.page == Page::Mode {
            Fixed::ONE
        } else {
            Fixed::ZERO
        };
        let pane_changed = self.deck.tween.to != deck_target;
        self.deck.target(deck_target, now, page_changed);
        let entered = pane_changed
            || page_changed
            || catalog_changed
            || self
                .key
                .as_ref()
                .is_some_and(|old| old.network_only != key.network_only);
        if catalog_changed {
            self.catalog = (matches!(view.page, Page::Games | Page::Candidates))
                .then(|| (view.core.clone(), view.entries.clone()));
        }
        let continues_session = self.key.as_ref().is_some_and(|old| {
            old.is_session()
                && key.is_session()
                && (old.room == key.room || key.page == Page::Leaving)
        });
        if !matches!(
            key.phase,
            Phase::Leaving | Phase::Failed | Phase::RestoreFailed | Phase::NetworkReconnecting
        ) || !continues_session
        {
            self.visitor = view.ready
                || view.connected
                || view.page == Page::Joined
                || matches!(key.phase, Phase::ApprovalPending | Phase::PeerPreparing);
        }
        let entering = self.key.is_some()
            && !continues_session
            && matches!(key.phase, Phase::Creating | Phase::Connecting);
        if self.key.as_ref().is_none_or(|old| !old.same_state(&key)) {
            // Opening an existing state does not replay its readiness celebration.
            self.phase_at = self
                .key
                .as_ref()
                .filter(|old| {
                    old.same_page(&key)
                        || matches!(
                            key.phase,
                            Phase::Creating | Phase::Connecting | Phase::Leaving
                        )
                })
                .map(|_| now);
            if let Some(old) = &mut self.key {
                old.page = key.page;
                old.phase = key.phase;
                old.ready = key.ready;
                old.connected = key.connected;
                old.network_only = key.network_only;
                old.room.clone_from(&view.room_name);
            } else {
                self.key = Some(SceneKey {
                    page: key.page,
                    phase: key.phase,
                    ready: key.ready,
                    connected: key.connected,
                    network_only: key.network_only,
                    room: view.room_name.clone(),
                });
            }
        }
        if entered || self.selected != selected {
            self.selection_at = Some(now);
            if entered || age(now, self.pulse_at) >= timing::FOCUS_PULSE_MS {
                self.pulse_at = Some(now);
            }
            self.selected = selected;
        }
        if press != self.press_sequence {
            self.press_sequence = press;
            self.press_at = Some(now);
        }
        self.walker.target(
            if selected == Some(1) {
                anchors::CHOICE_RIGHT
            } else {
                anchors::CHOICE_LEFT
            },
            now,
            page_changed,
        );
        let guest = match copy::phase(&view.presentation()) {
            Phase::ApprovalPending | Phase::ApprovalPendingClient => anchors::GUEST_GATE,
            Phase::Connecting
            | Phase::PeerPreparing
            | Phase::NetworkConfirming
            | Phase::NetworkReconnecting => anchors::GUEST_APPROACH,
            Phase::Checking | Phase::Notifying => anchors::GUEST_CHECK,
            Phase::Starting => anchors::GUEST_APPROACH,
            Phase::Leaving | Phase::Closed => anchors::GUEST_EXIT,
            Phase::Failed | Phase::RestoreFailed if continues_session => self.guest.value(now),
            _ => anchors::GUEST_HOME,
        };
        let host = match copy::phase(&view.presentation()) {
            Phase::Starting => anchors::HOST_START,
            Phase::Leaving | Phase::Closed => anchors::HOST_EXIT,
            Phase::Failed | Phase::RestoreFailed if continues_session => self.host.value(now),
            _ => anchors::HOST_HOME,
        };
        if entering {
            self.host.target(anchors::HOST_EXIT, now, true);
            self.guest.target(anchors::GUEST_GATE, now, true);
        }
        self.host.target(host, now, !continues_session && !entering);
        self.guest
            .target(guest, now, !continues_session && !entering);
        Frame {
            external_actor: false,
            page: view.page,
            phase: copy::phase(&view.presentation()),
            selected,
            ready: view.ready,
            connected: view.connected,
            network_only: view.network_only,
            selection: age(now, self.selection_at),
            pulse: age(now, self.pulse_at),
            phase_age: age(now, self.phase_at),
            press: age(now, self.press_at),
            wave: loading.then_some(
                (now % u64::from(timing::WAVE_MS) / u64::from(timing::WAVE_STEP_MS)
                    * u64::from(timing::WAVE_STEP_MS)) as u16,
            ),
            walker: self.walker.value(now),
            deck: self.deck.value(now),
            host: self.host.value(now),
            guest: self.guest.value(now),
            walking: self.walker.moving(now),
            host_walking: self.host.moving(now),
            guest_walking: self.guest.moving(now),
            visitor: self.visitor,
        }
    }
}

pub(super) fn hop(age: u16, height: i32) -> i32 {
    let p = timing::progress(age, timing::HOP_MS);
    -(Fixed::sin_deg(p * Fixed::from_int(180)) * Fixed::from_int(height))
        .round()
        .to_int()
}

pub(super) fn recoil(age: u16) -> i32 {
    let p = timing::progress(age, timing::RECOIL_MS);
    let inv = Fixed::ONE - p;
    (Fixed::sin_deg(p * Fixed::from_int(900)) * Fixed::from_int(3) * inv * inv)
        .round()
        .to_int()
}

impl Frame {
    pub(super) fn expansion(self) -> (Fixed, Fixed) {
        let p = timing::progress(self.pulse, timing::FOCUS_PULSE_MS);
        let u = Fixed::from_int(4) * p * (Fixed::ONE - p);
        let amount = u * u;
        (
            amount * FOCUS_OUTSET_X_PERCENT,
            amount * FOCUS_OUTSET_Y_PERCENT,
        )
    }

    pub(super) fn card_transform(self, index: usize) -> Transform {
        if self.selected != Some(index) {
            return Transform::IDENTITY;
        }
        let pressed = if self.press < timing::PRESS_MS { 2 } else { 0 };
        let age = if matches!(self.page, Page::Host | Page::Joined) {
            self.phase_age.min(self.selection)
        } else {
            self.selection
        };
        Transform::translate(recoil(age).into(), (hop(age, 3) + pressed).into())
    }

    pub(super) fn card_color(self, index: usize) -> ColorToken {
        if self.selected == Some(index) && self.selection < timing::HOP_MS {
            ACCENT_DIM
        } else {
            PANEL
        }
    }
}

impl Frame {
    pub(super) fn cards(self) -> Self {
        Self {
            page: self.page,
            selected: self.selected,
            selection: self.selection.min(timing::HOP_MS),
            phase_age: self.phase_age.min(timing::HOP_MS),
            press: self.press.min(timing::PRESS_MS),
            ..Self::default()
        }
    }

    pub(super) fn choice(self) -> Self {
        Self {
            selected: self.selected,
            selection: self.selection,
            ..Self::default()
        }
    }
    pub(super) fn walker(self) -> Self {
        Self {
            selected: self.selected,
            selection: self.selection,
            walker: self.walker,
            walking: self.walking,
            ..Self::default()
        }
    }
    pub(super) fn session(self) -> Self {
        Self {
            phase: self.phase,
            phase_age: self.phase_age,
            ready: self.ready,
            connected: self.connected,
            network_only: self.network_only,
            host: self.host,
            guest: self.guest,
            host_walking: self.host_walking,
            guest_walking: self.guest_walking,
            visitor: self.visitor,
            wave: self.wave,
            ..Self::default()
        }
    }
    pub(super) fn signal(self) -> Self {
        Self {
            selected: self.selected,
            selection: self.selection,
            wave: self.wave,
            ..Self::default()
        }
    }
    pub(super) fn search(self) -> Self {
        Self {
            wave: self.wave,
            ..Self::default()
        }
    }
}

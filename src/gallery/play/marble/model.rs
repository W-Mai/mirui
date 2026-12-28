use super::field::{Field, ORIGIN_Y};
use super::presets;
use super::transport::{MAX_RECORDED_NOTES, MAX_SOUND_EVENTS, RecordedNote};
use super::types::{
    Ball, MAX_BALLS, MAX_PADS, MAX_PARTICLES, MAX_RINGS, MarbleSound, PAD_PITCHES, PALETTE, Pad,
    PadTimbre, Page, Particle, Ring, THEMES, Theme, Vec2,
};
use crate::core::i18n::Phrase;
use crate::gallery::play::change::ChangeSet;
use crate::gallery::play::clock::BoundedClock;
use crate::gallery::play::input::DragTransaction;
use crate::prelude::model;
use crate::tr;
use crate::types::Fixed64;

/// No toast: the status line shows the page's own hint.
pub(super) const NO_TOAST: Phrase = tr!(en: "", zh: "");

#[derive(Clone, Copy, Debug)]
struct Drag {
    slot: Option<usize>,
    start: Vec2,
    play_notes: bool,
    offset: Vec2,
    position: Option<DragTransaction<Vec2>>,
}

#[model(
    change = ChangeSet,
    watch(visual = ChangeSet::VISUAL),
    persistence(key = "marble_play/layout")
)]
#[derive(Debug)]
pub(crate) struct MarbleModel {
    #[observe]
    pub(crate) viewport: (u16, u16),
    #[observe]
    pub(crate) field: Field,
    #[observe]
    pub(crate) page: Page,
    #[observe]
    pub(crate) paused: bool,
    #[observe]
    pub(crate) details: bool,
    #[observe]
    pub(crate) scene: usize,
    #[observe]
    pub(crate) gravity: Fixed64,
    #[observe]
    pub(crate) trails: bool,
    #[observe]
    pub(crate) feedback: bool,
    #[observe]
    pub(crate) inspector: bool,
    #[observe]
    pub(crate) add_mode: bool,
    pub(crate) pads: [Option<Pad>; MAX_PADS],
    pub(crate) balls: [Option<Ball>; MAX_BALLS],
    pub(crate) rings: [Option<Ring>; MAX_RINGS],
    pub(crate) particles: [Option<Particle>; MAX_PARTICLES],
    #[observe]
    pub(crate) selected: usize,
    #[observe]
    pub(crate) hits: u32,
    pub(crate) tilt: Vec2,
    pub(crate) target: Vec2,
    #[observe]
    pub(crate) recording: bool,
    #[observe]
    pub(crate) looping: bool,
    #[observe]
    pub(crate) bpm: u16,
    #[observe]
    pub(crate) toast: Phrase,
    pub(crate) toast_left: Fixed64,
    pub(super) sim_time: Fixed64,
    pub(super) next_id: u32,
    pub(super) rng: u32,
    pub(super) keys: u8,
    drag: Option<Drag>,
    // One strike per pointer sequence, including a press that turns into a drag.
    struck: bool,
    pub(crate) impacts: [(i8, i8, u8); MAX_PADS],
    clock: BoundedClock,
    pub(super) ring_cursor: usize,
    pub(super) particle_cursor: usize,
    pub(super) sounds: [Option<MarbleSound>; MAX_SOUND_EVENTS],
    pub(super) sound_len: u8,
    pub(super) transport_steps: Fixed64,
    pub(super) last_audio_step: u32,
    pub(super) record_start_step: u32,
    pub(super) loop_start_step: u32,
    pub(super) loop_length_steps: u8,
    pub(super) recorded: [Option<RecordedNote>; MAX_RECORDED_NOTES],
    pub(super) recorded_len: u8,
}

impl Default for MarbleModel {
    fn default() -> Self {
        Self::new()
    }
}

impl MarbleModel {
    pub(crate) fn new() -> Self {
        let mut model = Self {
            viewport: (480, 320),
            field: Field::REFERENCE,
            page: Page::Play,
            paused: false,
            details: false,
            scene: 0,
            gravity: THEMES[0].gravity,
            trails: true,
            feedback: true,
            inspector: false,
            add_mode: false,
            pads: [None; MAX_PADS],
            balls: [None; MAX_BALLS],
            rings: [None; MAX_RINGS],
            particles: [None; MAX_PARTICLES],
            selected: 0,
            hits: 0,
            tilt: Vec2::default(),
            target: Vec2::default(),
            recording: false,
            looping: false,
            bpm: 96,
            toast: NO_TOAST,
            toast_left: Fixed64::ZERO,
            sim_time: Fixed64::ZERO,
            next_id: 6,
            rng: 0x2a71_b893,
            keys: 0,
            drag: None,
            struck: false,
            impacts: [(0, 0, 0); MAX_PADS],
            clock: BoundedClock::new(120, 60, 8),
            ring_cursor: 0,
            particle_cursor: 0,
            sounds: [None; MAX_SOUND_EVENTS],
            sound_len: 0,
            transport_steps: Fixed64::ZERO,
            last_audio_step: 0,
            record_start_step: 0,
            loop_start_step: 0,
            loop_length_steps: 16,
            recorded: [None; MAX_RECORDED_NOTES],
            recorded_len: 0,
        };
        model.reset_scene(0);
        model.toast = NO_TOAST;
        model.toast_left = Fixed64::ZERO;
        model
    }

    pub(crate) fn theme(&self) -> Theme {
        THEMES[self.scene]
    }

    pub(crate) fn selected_pad(&self) -> Pad {
        self.pads[self.selected]
            .as_ref()
            .copied()
            .expect("a marble scene always owns at least one pad")
    }

    pub(crate) fn running(&self) -> bool {
        self.page == Page::Play && !self.paused
    }

    pub(crate) fn needs_animation(&self) -> bool {
        self.running()
            || self.toast_left.is_positive()
            || self.recording
            || self.looping
            || self
                .pads
                .iter()
                .flatten()
                .any(|pad| pad.pulse.is_positive())
            || self.rings.iter().any(Option::is_some)
            || self.particles.iter().any(Option::is_some)
    }

    fn play_touch(&mut self, slot: usize, point: Vec2) {
        let center = self.pads[slot].unwrap().pos;
        self.selected = slot;
        self.strike_at(slot, Vec2::fixed(point.x - center.x, point.y - center.y));
        self.emit_pad_sound(slot, 190, true);
    }

    // A low-rate touch controller may report only the two ends of a
    // stroke. Play the pads actually crossed in between, in travel order.
    // The endpoint halo is deliberately excluded from the passing notes.
    fn sweep_pads(&mut self, drag: Drag, end: Vec2, next: Option<usize>) -> bool {
        let dx = end.x - drag.start.x;
        let dy = end.y - drag.start.y;
        let length_sq = dx * dx + dy * dy;
        if length_sq < Fixed64::from_int(16) {
            return false;
        }
        let mut hits = [(Fixed64::ZERO, 0usize); MAX_PADS];
        let mut n = 0;
        for (slot, pad) in self.pads.iter().enumerate() {
            let Some(pad) = pad else { continue };
            if Some(slot) == drag.slot || Some(slot) == next {
                continue;
            }
            let x = pad.pos.x - drag.start.x;
            let y = pad.pos.y - drag.start.y;
            let along = x * dx + y * dy;
            if along <= Fixed64::ZERO || along >= length_sq {
                continue;
            }
            let t = along / length_sq;
            let norm_x = x - t * dx;
            let norm_y = y - t * dy;
            let radius = pad.radius * self.field.unit;
            if norm_x * norm_x + norm_y * norm_y < radius * radius {
                hits[n] = (along, slot);
                n += 1;
            }
        }
        hits[..n].sort_unstable();
        for &(_, slot) in &hits[..n] {
            self.play_touch(slot, drag.start);
        }
        n != 0
    }

    fn release_pad(&mut self, slot: usize) {
        if self.feedback
            && let Some(pad) = self.pads[slot].as_mut()
        {
            pad.pulse = Fixed64::ONE;
        }
    }

    pub(super) fn notify(&mut self, message: Phrase) {
        self.toast = message;
        self.toast_left = Fixed64::from_ratio(17, 10);
    }

    pub(crate) fn held_pad(&self) -> Option<usize> {
        self.drag.and_then(|d| d.slot)
    }

    fn pad_at(&self, point: Vec2) -> Option<usize> {
        // Keep a 32-pixel touch target even for a small pad on a square
        // display. A halo must never steal a tap from a visible pad.
        let min_radius = Fixed64::from_ratio(
            i64::from(self.field.width) * 16,
            i64::from(self.viewport.0.max(1)),
        );
        let mut closest = None;
        for (slot, pad) in self.pads.iter().enumerate().rev() {
            let Some(pad) = pad else { continue };
            let distance = Vec2::fixed(pad.pos.x - point.x, pad.pos.y - point.y).length();
            let radius = self.field.unit * pad.radius;
            let gap = distance - radius;
            // Prefer a direct hit, then the nearest centre among overlapping
            // pads. Outside a pad compare the distance to its edge.
            let score = (
                gap.is_positive(),
                if gap.is_positive() { gap } else { distance },
            );
            if (gap < Fixed64::from_int(5) || distance <= min_radius)
                && closest.is_none_or(|(_, best)| score < best)
            {
                closest = Some((slot, score));
            }
        }
        closest.map(|(slot, _)| slot)
    }

    pub(crate) fn cancel_input(&mut self) {
        let _ = self.end_board_drag(true);
        self.struck = false;
        self.keys = 0;
        self.clock.reset();
    }
}

#[model]
impl MarbleModel {
    /// Inspect the visible field in one borrow without copying the simulation.
    pub(crate) fn sample_board<T>(&self, sample: fn(&Self) -> T) -> Option<(Field, T)> {
        matches!(self.page, Page::Play | Page::Edit).then(|| (self.field, sample(self)))
    }

    #[observe]
    pub(crate) fn pad_count(&self) -> usize {
        self.pads.iter().flatten().count()
    }

    #[observe]
    pub(crate) fn ball_count(&self) -> usize {
        self.balls.iter().flatten().count()
    }

    #[observe]
    pub(crate) fn selected_letter(&self) -> u8 {
        self.selected_pad().letter
    }

    #[observe]
    pub(crate) fn selected_radius(&self) -> Fixed64 {
        self.selected_pad().radius
    }

    #[observe]
    pub(crate) fn selected_bounce(&self) -> Fixed64 {
        self.selected_pad().bounce
    }

    #[observe]
    pub(crate) fn selected_pitch(&self) -> u8 {
        self.selected_pad().pitch
    }

    #[observe]
    pub(crate) fn selected_color(&self) -> u32 {
        self.selected_pad().color
    }

    #[observe]
    pub(crate) fn selected_timbre(&self) -> PadTimbre {
        self.selected_pad().timbre
    }

    pub(crate) fn resize(&mut self, viewport: (u16, u16), field: Field) -> ChangeSet {
        if self.viewport == viewport && self.field == field {
            return ChangeSet::NONE;
        }
        self.cancel_input();
        let from = self.field;
        for pad in self.pads.iter_mut().flatten() {
            pad.pos = field.map_from(from, pad.pos, pad.radius - Fixed64::ONE);
        }
        let remap = |point| field.map_from(from, point, Fixed64::ZERO);
        for ball in self.balls.iter_mut().flatten() {
            ball.pos = remap(ball.pos);
            ball.contact = None;
            for point in &mut ball.trail[..ball.trail_len] {
                *point = remap(*point);
            }
        }
        for ring in self.rings.iter_mut().flatten() {
            ring.pos = remap(ring.pos);
            ring.radius = ring.radius * field.unit / from.unit;
        }
        for particle in self.particles.iter_mut().flatten() {
            particle.pos = remap(particle.pos);
        }
        self.field = field;
        self.viewport = viewport;
        ChangeSet::MODEL | ChangeSet::LAYOUT | ChangeSet::VISUAL
    }

    pub(crate) fn reset_scene(&mut self, index: usize) -> ChangeSet {
        presets::reset_scene(self, index)
    }

    pub(crate) fn set_page(&mut self, page: Page) -> ChangeSet {
        self.cancel_input();
        self.page = page;
        if page == Page::Edit {
            for ball in self.balls.iter_mut().flatten() {
                ball.contact = None;
            }
        }
        self.inspector = false;
        self.add_mode = false;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::LAYOUT
    }

    #[observe]
    pub(crate) fn beat(&self) -> usize {
        self.transport_beat()
    }

    pub(crate) fn toggle_details(&mut self) -> ChangeSet {
        if self.page != Page::Play || self.paused || self.toast_left.is_positive() {
            return ChangeSet::NONE;
        }
        self.details = !self.details;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::LAYOUT
    }

    pub(crate) fn toggle_pause(&mut self) -> ChangeSet {
        if self.page != Page::Play {
            let _ = self.set_page(Page::Play);
        }
        self.paused = !self.paused;
        self.clock.reset();
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn toggle_recording(&mut self) -> ChangeSet {
        if self.recording {
            self.finish_recording(true);
        } else if self.looping {
            self.stop_recording();
            self.notify(tr!(en: "LOOP STOPPED", zh: "循环已停止"));
        } else {
            if self.page != Page::Play {
                let _ = self.set_page(Page::Play);
            }
            self.paused = false;
            self.recorded = [None; MAX_RECORDED_NOTES];
            self.recorded_len = 0;
            self.recording = true;
            self.looping = false;
            self.record_start_step = self.current_audio_step();
            self.notify(tr!(
                en: "RECORDING 4 BARS · TAP THE PADS",
                zh: "录制 4 小节 · 点击音盘"
            ));
        }
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn drop_ball(&mut self) -> ChangeSet {
        if self.inspector {
            return ChangeSet::NONE;
        }
        if self.page != Page::Play {
            let _ = self.set_page(Page::Play);
        }
        let vx = Fixed64::from_int(65) + Fixed64::from_ratio(i64::from(self.random() % 36), 1);
        let vy = Fixed64::from_int(-15) + Fixed64::from_ratio(i64::from(self.random() % 36), 1);
        if self.spawn_at(self.field.initial(53, 73), Vec2::fixed(vx, vy)) {
            ChangeSet::MODEL | ChangeSet::VISUAL
        } else {
            ChangeSet::VISUAL
        }
    }

    #[model(local)]
    pub(crate) fn add_pad(&mut self, position: Vec2) -> ChangeSet {
        let Some(slot) = self.pads.iter().position(Option::is_none) else {
            self.notify(tr!(en: "MAXIMUM 6 PADS", zh: "最多 6 个音盘"));
            return ChangeSet::VISUAL;
        };
        let letter = (b'A'..=b'F')
            .find(|letter| !self.pads.iter().flatten().any(|pad| pad.letter == *letter))
            .unwrap_or(b'F');
        let mut pad = Pad {
            id: self.next_id,
            letter,
            pos: position,
            radius: Fixed64::from_int(16),
            color: PALETTE[5],
            bounce: Fixed64::from_ratio(11, 10),
            pulse: Fixed64::ZERO,
            pitch: 72,
            timbre: PadTimbre::Mallet,
            last_hit: Fixed64::from_int(-99),
        };
        pad.pos = self.field.bounded(position, pad.radius - Fixed64::ONE);
        if self.pads.iter().flatten().any(|other| {
            Vec2::fixed(other.pos.x - pad.pos.x, other.pos.y - pad.pos.y).length()
                < (other.radius + pad.radius) * self.field.unit + Fixed64::from_int(5)
        }) {
            self.notify(tr!(en: "TOO CLOSE TO ANOTHER PAD", zh: "离其他音盘过近"));
            return ChangeSet::VISUAL;
        }
        self.next_id = self.next_id.saturating_add(1);
        self.pads[slot] = Some(pad);
        self.selected = slot;
        self.add_mode = false;
        for ball in self.balls.iter_mut().flatten() {
            ball.contact = None;
            ball.cooldown[slot] = Fixed64::from_int(-99);
        }
        self.pulse(slot, false);
        self.notify(tr!(en: "PAD ADDED", zh: "已添加音盘"));
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn remove_selected(&mut self) -> ChangeSet {
        if self.pad_count() <= 1 {
            self.notify(tr!(en: "KEEP AT LEAST ONE PAD", zh: "至少保留一个音盘"));
            return ChangeSet::VISUAL;
        }
        let slot = self.selected;
        self.pads[slot] = None;
        for ball in self.balls.iter_mut().flatten() {
            ball.contact = None;
            ball.cooldown[slot] = Fixed64::from_int(-99);
        }
        self.selected = self
            .pads
            .iter()
            .position(Option::is_some)
            .expect("removing a pad preserves at least one pad");
        self.inspector = false;
        self.notify(tr!(en: "PAD REMOVED", zh: "已移除音盘"));
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn toggle_add_mode(&mut self) -> ChangeSet {
        if self.page != Page::Edit {
            let _ = self.set_page(Page::Edit);
        }
        if self.pad_count() >= MAX_PADS {
            self.notify(tr!(en: "MAXIMUM 6 PADS", zh: "最多 6 个音盘"));
            return ChangeSet::VISUAL;
        }
        self.add_mode = !self.add_mode;
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn set_inspector(&mut self, open: bool) -> ChangeSet {
        if open && self.page != Page::Edit {
            return ChangeSet::NONE;
        }
        self.inspector = open;
        self.add_mode = false;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::LAYOUT
    }

    pub(crate) fn set_gravity(&mut self, value: Fixed64) -> ChangeSet {
        let clamped = value.clamp(Fixed64::ZERO, Fixed64::from_ratio(16, 10));
        let step = Fixed64::from_ratio(5, 100);
        let steps = ((clamped + step / 2) / step).to_int();
        let next = Fixed64::from_ratio(steps * 5, 100);
        if self.gravity == next {
            return ChangeSet::NONE;
        }
        self.gravity = next;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn set_radius(&mut self, value: Fixed64) -> ChangeSet {
        if let Some(pad) = self.pads[self.selected].as_mut() {
            pad.radius = Fixed64::from_int(
                (value + Fixed64::from_ratio(1, 2))
                    .clamp(Fixed64::from_int(13), Fixed64::from_ratio(235, 10))
                    .to_int(),
            );
            pad.pos = self.field.bounded(pad.pos, pad.radius - Fixed64::ONE);
        }
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn set_bounce(&mut self, value: Fixed64) -> ChangeSet {
        let clamped = value.clamp(Fixed64::from_ratio(7, 10), Fixed64::from_ratio(14, 10));
        let steps = ((clamped - Fixed64::from_ratio(7, 10) + Fixed64::from_ratio(25, 1_000))
            / Fixed64::from_ratio(5, 100))
        .to_int();
        let next = Fixed64::from_ratio(70 + steps * 5, 100);
        let Some(pad) = self.pads[self.selected].as_mut() else {
            return ChangeSet::NONE;
        };
        if pad.bounce == next {
            return ChangeSet::NONE;
        }
        pad.bounce = next;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn set_color(&mut self, index: usize) -> ChangeSet {
        let Some(&color) = PALETTE.get(index) else {
            return ChangeSet::NONE;
        };
        let Some(pad) = self.pads[self.selected].as_mut() else {
            return ChangeSet::NONE;
        };
        pad.color = color;
        self.pulse(self.selected, false);
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn adjust_pitch(&mut self, direction: i8) -> ChangeSet {
        let current = self.selected_pad().pitch;
        let nearest = PAD_PITCHES
            .iter()
            .enumerate()
            .min_by_key(|(_, pitch)| pitch.abs_diff(current))
            .map(|(index, _)| index)
            .unwrap_or(0);
        let next = if direction < 0 {
            nearest.saturating_sub(1)
        } else {
            (nearest + 1).min(PAD_PITCHES.len() - 1)
        };
        if let Some(pad) = self.pads[self.selected].as_mut() {
            pad.pitch = PAD_PITCHES[next];
        }
        self.pulse(self.selected, false);
        self.emit_pad_sound(self.selected, 190, true);
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn cycle_timbre(&mut self) -> ChangeSet {
        if let Some(pad) = self.pads[self.selected].as_mut() {
            pad.timbre = pad.timbre.next();
        }
        self.pulse(self.selected, false);
        self.emit_pad_sound(self.selected, 190, true);
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn set_bpm(&mut self, value: Fixed64) -> ChangeSet {
        let next = (value + Fixed64::from_ratio(1, 2)).to_int().clamp(55, 160) as u16;
        if self.bpm == next {
            return ChangeSet::NONE;
        }
        self.bpm = next;
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn toggle_trails(&mut self) -> ChangeSet {
        self.trails = !self.trails;
        if !self.trails {
            for ball in self.balls.iter_mut().flatten() {
                ball.trail_len = 0;
            }
        }
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    pub(crate) fn toggle_feedback(&mut self) -> ChangeSet {
        self.feedback = !self.feedback;
        if !self.feedback {
            self.rings = [None; MAX_RINGS];
            self.particles = [None; MAX_PARTICLES];
        }
        ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
    }

    // Strike on contact. Adding a pad still waits for the actual tap so
    // cancelling an unconfirmed placement cannot modify the saved layout.
    pub(crate) fn press_board(&mut self, point: Vec2) -> ChangeSet {
        self.struck = false;
        if self.add_mode || self.pad_at(point).is_none() {
            return ChangeSet::NONE;
        }
        let changes = self.begin_board_drag(point);
        self.struck = self.held_pad().is_some();
        changes
    }

    pub(crate) fn begin_board_drag(&mut self, point: Vec2) -> ChangeSet {
        if self.inspector
            || !matches!(self.page, Page::Play | Page::Edit)
            || point.y < Fixed64::from_int(i64::from(ORIGIN_Y))
            || point.y > Fixed64::from_int(self.field.bottom() + 7)
        {
            return ChangeSet::NONE;
        }
        if self.add_mode {
            return self.add_pad(point);
        }
        let slot = self.pad_at(point);
        let original = slot.map(|i| self.pads[i].unwrap().pos).unwrap_or(point);
        self.drag = Some(Drag {
            slot,
            start: point,
            play_notes: self.page == Page::Play && slot.is_some(),
            offset: Vec2::fixed(point.x - original.x, point.y - original.y),
            position: slot
                .filter(|_| self.page == Page::Edit)
                .map(|_| DragTransaction::begin(original)),
        });
        if let Some(slot) = slot
            && !self.struck
        {
            self.play_touch(slot, point);
        }
        self.struck = false;
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn tap_board(&mut self, point: Vec2) -> ChangeSet {
        if core::mem::take(&mut self.struck) {
            return ChangeSet::NONE;
        }
        let changes = self.begin_board_drag(point);
        if changes == ChangeSet::NONE || self.drag.is_none() {
            return changes;
        }
        changes | self.end_board_drag(false)
    }

    pub(crate) fn move_board_drag(&mut self, point: Vec2) -> ChangeSet {
        let Some(mut drag) = self.drag else {
            return ChangeSet::NONE;
        };
        if self.page == Page::Edit {
            if let (Some(slot), Some(mut transaction)) = (drag.slot, drag.position) {
                if let Some(pad) = self.pads[slot].as_mut() {
                    let next = self.field.bounded(
                        Vec2::fixed(point.x - drag.offset.x, point.y - drag.offset.y),
                        pad.radius - Fixed64::ONE,
                    );
                    pad.pos = transaction.update(next);
                    drag.position = Some(transaction);
                }
            }
        } else if drag.play_notes {
            // A gesture starting on a pad can play a phrase. A gesture
            // starting on the sky is always tilt, even over another pad.
            let next = self.pad_at(point);
            let changed = drag.slot != next;
            if changed && let Some(slot) = drag.slot {
                self.release_pad(slot);
            }
            let crossed = (changed || next.is_none()) && self.sweep_pads(drag, point, next);
            drag.start = point;
            drag.slot = next;
            self.drag = Some(drag);
            if !changed && !crossed {
                return ChangeSet::NONE;
            }
            if let Some(slot) = next {
                self.play_touch(slot, point);
            }
        } else if self.page == Page::Play {
            self.target = Vec2::fixed(
                ((point.x - drag.start.x) / Fixed64::from_int(75))
                    .clamp(-Fixed64::ONE, Fixed64::ONE),
                ((point.y - drag.start.y) / Fixed64::from_int(65))
                    .clamp(-Fixed64::from_ratio(14, 10), Fixed64::ONE),
            );
        }
        self.drag = Some(drag);
        ChangeSet::MODEL | ChangeSet::VISUAL
    }

    pub(crate) fn end_board_drag(&mut self, cancel: bool) -> ChangeSet {
        let Some(drag) = self.drag.take() else {
            if self.target == Vec2::default() {
                return ChangeSet::NONE;
            }
            self.target = Vec2::default();
            return ChangeSet::MODEL | ChangeSet::VISUAL;
        };
        if !cancel && let Some(slot) = drag.slot {
            self.release_pad(slot);
        }
        let mut changes = ChangeSet::MODEL | ChangeSet::VISUAL;
        if let (Some(slot), Some(transaction)) = (drag.slot, drag.position)
            && let Some(pad) = self.pads[slot].as_mut()
        {
            let changed = transaction.commit() != transaction.cancel();
            pad.pos = if cancel {
                transaction.cancel()
            } else {
                transaction.commit()
            };
            if changed && !cancel {
                changes = changes | ChangeSet::PERSISTENCE;
            }
        }
        self.target = Vec2::default();
        changes
    }

    #[effects]
    pub(crate) fn take_sounds(&mut self) -> [Option<MarbleSound>; MAX_SOUND_EVENTS] {
        let sounds = self.sounds;
        self.sounds = [None; MAX_SOUND_EVENTS];
        self.sound_len = 0;
        sounds
    }

    pub(crate) fn advance_ms(&mut self, elapsed_ms: u16) -> ChangeSet {
        if elapsed_ms == 0 {
            return ChangeSet::NONE;
        }
        // The recognizer sends a possible Tap immediately after Released.
        // A long press or cancellation may have no companion event.
        if self.drag.is_none() {
            self.struck = false;
        }
        let beat = self.transport_beat();
        self.transport_steps +=
            Fixed64::from_ratio(i64::from(elapsed_ms) * i64::from(self.bpm), 15_000);
        // The board shows the playing beat, so a new beat needs a repaint
        // even when nothing else moves.
        let beat_moved = self.transport_beat() != beat;
        let active = self.running();
        let steps = self.clock.steps(elapsed_ms, active);
        for _ in 0..steps {
            self.physics_step();
        }
        let dt = Fixed64::from_ratio(i64::from(elapsed_ms.min(60)), 1_000);
        let animated = self.needs_animation();
        for pad in self.pads.iter_mut().flatten() {
            pad.pulse = (pad.pulse - dt * Fixed64::from_int(4)).max(Fixed64::ZERO);
        }
        for ring in &mut self.rings {
            if let Some(value) = ring {
                value.age += dt;
                value.radius += dt * self.field.unit * 51;
                if value.age >= super::types::RIPPLE_TIME {
                    *ring = None;
                }
            }
        }
        for particle in &mut self.particles {
            if let Some(value) = particle {
                value.pos.x += value.velocity.x * dt;
                value.pos.y += value.velocity.y * dt;
                value.velocity.y += dt * 126;
                value.age += dt;
                if value.age >= super::types::NOTE_TIME {
                    *particle = None;
                }
            }
        }
        self.toast_left = (self.toast_left - dt).max(Fixed64::ZERO);
        if self.toast_left.is_zero() {
            self.toast = NO_TOAST;
        }
        let audio_model_changed = self.advance_audio();
        if audio_model_changed {
            ChangeSet::MODEL | ChangeSet::VISUAL
        } else if animated || beat_moved {
            ChangeSet::VISUAL
        } else {
            ChangeSet::NONE
        }
    }
}

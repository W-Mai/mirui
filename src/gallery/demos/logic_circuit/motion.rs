//! Animate real connections only. The loose end of a lead and an invalid
//! drop never light an input or the lamp.
use super::render::{gate_input_position, output_pin};
use super::state::CircuitSurface;
use crate::core::model::ModelHandle;
use crate::ecs::DeltaTimeMs;
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::centered;
use crate::gallery::play::circuit::{
    CircuitGate, CircuitModal, CircuitModel, CircuitPage, MAX_GATES, SignalSource,
};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::ComputedRect;

const CONTACT_MS: u16 = 210;

struct Wiring {
    task: u8,
    gates: [Option<CircuitGate>; MAX_GATES],
    output: SignalSource,
}

#[derive(Default)]
pub(super) struct Contact {
    previous: Option<Wiring>,
    revision: Option<u64>,
    flash: Option<(Point, u16)>,
}

impl Contact {
    pub(super) fn sample(&mut self, model: &CircuitModel) {
        if model.page() != CircuitPage::Wire || model.modal() != CircuitModal::None {
            self.previous = None;
            self.flash = None;
            return;
        }
        let gates = model.gates();
        let task = model.task();
        let output = model.output_source();
        let Some(old) = self.previous.replace(Wiring {
            task,
            gates,
            output,
        }) else {
            return;
        };
        if old.task != task || model.lead().is_some() {
            self.flash = None;
            return;
        }
        if old.output != output {
            self.flash = (output != SignalSource::None).then(|| (output_pin(), 0));
            return;
        }
        if old.gates == gates {
            return;
        }
        self.flash = None;
        for gate in gates.iter().flatten() {
            let Some(prior) = old.gates.iter().flatten().find(|g| g.id == gate.id) else {
                continue;
            };
            for (pin, (a, b)) in [(gate.a, prior.a), (gate.b, prior.b)]
                .into_iter()
                .enumerate()
            {
                if a != SignalSource::None
                    && a != b
                    && let Some(at) =
                        gate_input_position(&gates, &model.gate_positions(), gate.id, pin as u8)
                {
                    self.flash = Some((at, 0));
                    return;
                }
            }
        }
    }

    pub(super) fn advance(&mut self, dt: u16) -> Option<Rect> {
        let (at, elapsed) = self.flash?;
        let t = elapsed.saturating_add(dt);
        self.flash = (t < CONTACT_MS).then_some((at, t));
        Some(centered(at, 48, 48))
    }

    pub(super) fn paint(&self, p: &mut PlayPainter<'_, '_>) {
        let Some((at, ms)) = self.flash else {
            return;
        };
        let remaining = i32::from(CONTACT_MS - ms);
        let r = 8 + (i32::from(CONTACT_MS).pow(2) - remaining * remaining) / 4100;
        let intensity = (255 * remaining / i32::from(CONTACT_MS)) as u8;
        let color = Color::rgba(248, 255, 253, intensity);
        p.border(
            centered(at, r * 2, r * 2),
            Color::rgba(4, 121, 232, intensity),
            Fixed::from_int(3),
            Fixed::from_int(r),
        );
        p.border(
            centered(at, r * 2, r * 2),
            color,
            Fixed::ONE,
            Fixed::from_int(r),
        );
        for dx in [-1, 1] {
            for dy in [-1, 1] {
                let x = at.x.to_int() + dx * (r * 3 / 4 + 2);
                let y = at.y.to_int() + dy * (r * 3 / 4 + 2);
                p.fill(Rect::new(x - 2, y, 5, 1), color, Fixed::ZERO);
                p.fill(Rect::new(x, y - 2, 1, 5), color, Fixed::ZERO);
            }
        }
    }
}

#[system(order=PreRender)]
pub(super) fn snap_plug(
    surfaces: query!(Entity, CircuitSurface, ComputedRect),
    time: res!(DeltaTimeMs),
    contact: res!(mut Contact),
    commands: commands!(),
) {
    for (node, surface, rect) in surfaces {
        let damage = contact.advance(time.0);
        let revision = surface.model.visual_revision();
        if contact.revision != Some(revision) {
            contact.revision = Some(revision);
            ModelHandle::read(&surface.model, |model| contact.sample(model));
        } else if let Some(damage) = damage {
            let fit = fit_logical_canvas(
                Rect::new(0, 0, rect.0.w, rect.0.h),
                Transform::IDENTITY,
                480,
                320,
            );
            commands.invalidate_local_rect(node, fit.apply_rect_bbox(damage));
        }
    }
}

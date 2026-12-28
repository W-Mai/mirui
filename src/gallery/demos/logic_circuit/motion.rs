//! Animate drag tension and actual contacts. A loose connector or an invalid
//! drop never light an input or the lamp.
use super::render::{gate_input_position, output_pin, signal_position};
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
const SETTLE_MS: u16 = 160;

struct Wiring {
    task: u8,
    gates: [Option<CircuitGate>; MAX_GATES],
    output: SignalSource,
}

// The loose cord follows the hand. The connector itself always stays on
// the real hit point. After a successful drop the same endpoints describe
// the short recoil of the now anchored lead.
#[derive(Clone, Copy)]
enum Cable {
    Loose {
        from: Point,
        to: Point,
        offset: Point,
        ms: u16,
    },
    Seated {
        from: Point,
        to: Point,
        ms: u16,
    },
}

impl Cable {
    fn lag(self) -> Point {
        let Self::Loose { offset, ms, .. } = self else {
            return Point::ZERO;
        };
        let t = Fixed::from_ratio(i32::from(SETTLE_MS - ms), i32::from(SETTLE_MS));
        Point::new(offset.x * t * t, offset.y * t * t)
    }

    fn moved(old: Option<Self>, from: Point, to: Point) -> Self {
        if let Some(
            last @ Self::Loose {
                from: anchor,
                to: tip,
                ..
            },
        ) = old
            && anchor == from
        {
            if tip == to {
                return last;
            }
            let lag = last.lag();
            let limit = Fixed::from_int(14);
            let offset = Point::new(
                (lag.x + tip.x - to.x).clamp(-limit, limit),
                (lag.y + tip.y - to.y).clamp(-limit, limit),
            );
            return Self::Loose {
                from,
                to,
                offset,
                ms: 0,
            };
        }
        Self::Loose {
            from,
            to,
            offset: Point::ZERO,
            ms: SETTLE_MS,
        }
    }
}

#[derive(Default)]
pub(super) struct Contact {
    previous: Option<Wiring>,
    revision: Option<u64>,
    cable: Option<Cable>,
}

impl Contact {
    pub(super) fn sample(&mut self, model: &CircuitModel) {
        if model.page() != CircuitPage::Wire || model.modal() != CircuitModal::None {
            self.previous = None;
            self.cable = None;
            return;
        }
        let gates = model.gates();
        let task = model.task();
        let output = model.output_source();
        let old = self.previous.replace(Wiring {
            task,
            gates,
            output,
        });
        let start =
            |source| signal_position(model.input_count(), &gates, &model.gate_positions(), source);
        if let Some((source, x, y, _)) = model.lead() {
            let to = Point::new(i32::from(x), i32::from(y));
            self.cable = start(source).map(|from| Cable::moved(self.cable, from, to));
            return;
        }
        if matches!(self.cable, Some(Cable::Loose { .. })) {
            self.cable = None;
        }
        let Some(old) = old else { return };
        if old.task != task {
            self.cable = None;
            return;
        }
        if old.output != output {
            self.cable = start(output).map(|from| Cable::Seated {
                from,
                to: output_pin(),
                ms: 0,
            });
            return;
        }
        if old.gates == gates {
            return;
        }
        self.cable = None;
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
                    self.cable = start(a).map(|from| Cable::Seated {
                        from,
                        to: at,
                        ms: 0,
                    });
                    return;
                }
            }
        }
    }

    pub(super) fn lag(&self) -> Point {
        self.cable.map_or(Point::ZERO, Cable::lag)
    }

    pub(super) fn bounce(&self, from: Point, to: Point) -> Fixed {
        // Displacement of the midpoint in pixels, sampled every 16 ms.
        const SWING: [i32; 15] = [0, 6, 9, 7, 2, -3, -4, -3, -1, 1, 2, 1, 0, 0, 0];
        if let Some(Cable::Seated { from: a, to: b, ms }) = self.cable
            && a == from
            && b == to
        {
            let i = usize::from(ms / 16);
            return Fixed::from_int(SWING[i])
                + Fixed::from_ratio(i32::from(ms % 16) * (SWING[i + 1] - SWING[i]), 16);
        }
        Fixed::ZERO
    }

    pub(super) fn advance(&mut self, dt: u16) -> Option<Rect> {
        if dt == 0 {
            return None;
        }
        match self.cable.as_mut()? {
            Cable::Loose {
                from,
                to,
                offset,
                ms,
            } => {
                if *ms == SETTLE_MS || *offset == Point::ZERO {
                    return None;
                }
                *ms = ms.saturating_add(dt).min(SETTLE_MS);
                // 14px of lag, 8px of sag, 7px outer glow, rounding fringe.
                Some(centered(*from, 64, 64).union(&centered(*to, 64, 64)))
            }
            Cable::Seated { from, to, ms } => {
                let mut damage = centered(*to, 48, 48);
                if from.y == to.y && to.x - from.x >= Fixed::from_int(54) {
                    damage = damage.union(&centered(*from, 48, 48));
                }
                *ms = ms.saturating_add(dt);
                if *ms >= CONTACT_MS {
                    self.cable = None;
                }
                Some(damage)
            }
        }
    }

    pub(super) fn paint(&self, p: &mut PlayPainter<'_, '_>) {
        let Some(Cable::Seated { to: at, ms, .. }) = self.cable else {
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

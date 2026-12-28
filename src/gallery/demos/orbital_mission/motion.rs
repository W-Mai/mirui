//! Between forecast updates only the craft, the ends of the paths,
//! the last burn and the heat needle move. Keep their previous footprints
//! rather than a second copy of the forecast points.
use super::render::Chart;
use super::state::OrbitSurface;
use crate::core::model::ModelHandle;
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::centered;
use crate::gallery::play::orbit::{OrbitCue, OrbitModal, OrbitModel, OrbitPage, TrackPoint};
use crate::prelude::*;
use crate::types::{Fixed64, Transform};
use crate::ui::ComputedRect;

struct FlightFrame {
    chart: Chart,
    time: Fixed64,
    ship: Rect,
    oldest: Option<TrackPoint>,
    flash: Option<TrackPoint>,
    heat: i32,
}

impl FlightFrame {
    fn sample(m: &OrbitModel) -> Option<Self> {
        if m.page() != OrbitPage::Map || m.modal() != OrbitModal::None {
            return None;
        }
        let flash = match m.cue_flash() {
            // Arrival also lights the entire goal band or beacon.
            Some((OrbitCue::Arrive, _, _)) => return None,
            Some((_, at, _)) => Some(at),
            None => None,
        };
        // Include the burn pointer (up to 35 px) and the tail flare.
        let chart = Chart::fit(m);
        let at = chart.point(TrackPoint::from_point(m.body().position));
        let mut ship = centered(at, 80, 80);
        let mut include = |pt| ship = ship.union(&centered(chart.point(pt), 14, 14));
        if let Some(&point) = m.coast().first() {
            include(point);
        }
        if m.preview()
            && let Some(&point) = m.aim().first()
        {
            include(point);
        }
        if let Some(point) = m.trail(m.trail_len().saturating_sub(1)) {
            include(point);
        }
        Some(Self {
            chart,
            time: m.time,
            ship,
            oldest: m.trail(0),
            flash,
            heat: m.heat().to_fixed().to_int(),
        })
    }
}

#[component]
#[derive(Default)]
pub(super) struct FlightDamage {
    revision: Option<u64>,
    previous: Option<FlightFrame>,
}

#[system(order = PreRender)]
pub(super) fn flight_damage(
    boards: query!(Entity, OrbitSurface, ComputedRect, mut FlightDamage),
    commands: commands!(),
) {
    for (node, surface, rect, mut damage) in boards {
        let revision = surface.model.visual_revision();
        if damage.revision.replace(revision) == Some(revision) {
            continue;
        }
        let area = Rect::new(0, 0, rect.0.w, rect.0.h);
        let fit = fit_logical_canvas(area, Transform::IDENTITY, 480, 320);
        let frame = ModelHandle::read(&surface.model, FlightFrame::sample);
        if let (Some(last), Some(now)) = (&damage.previous, &frame)
            && last.chart == now.chart
            && now.time >= last.time
            && now.time - last.time <= OrbitModel::path_interval()
        {
            // At most one segment has moved off each end in this interval.
            let mut mark =
                |bounds: Rect| commands.invalidate_local_rect(node, fit.apply_rect_bbox(bounds));
            mark(last.ship.union(&now.ship));
            if last.oldest != now.oldest
                && let (Some(a), Some(b)) = (last.oldest, now.oldest)
            {
                mark(centered(now.chart.point(a), 6, 6).union(&centered(now.chart.point(b), 6, 6)));
            }
            if let Some(at) = last.flash {
                mark(centered(now.chart.point(at), 72, 72));
            }
            if let Some(at) = now.flash
                && last.flash != now.flash
            {
                mark(centered(now.chart.point(at), 72, 72));
            }
            if last.heat != now.heat {
                mark(Rect::new(335, 132, 114, 60));
            }
        } else {
            commands.invalidate_local_rect(node, area);
        }
        damage.previous = frame;
    }
}

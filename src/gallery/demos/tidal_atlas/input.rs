use super::state::TideSurface;
use super::style::{BOARD_X, BOARD_Y, CELL, PITCH};
use crate::ecs::DeltaTimeMs;
use crate::gallery::play::tidal::{TideModal, TideModel, TideRecord};
use crate::prelude::*;

pub(super) fn local_cell(rect: Rect, x: Fixed, y: Fixed) -> Option<u8> {
    if rect.w.is_zero() || rect.h.is_zero() {
        return None;
    }
    let local_x = ((x - rect.x) * Fixed::from_int(480) / rect.w).to_int() - BOARD_X;
    let local_y = ((y - rect.y) * Fixed::from_int(320) / rect.h).to_int() - BOARD_Y;
    if local_x < 0 || local_y < 0 {
        return None;
    }
    let (column, row) = (local_x / PITCH, local_y / PITCH);
    if column >= 6 || row >= 6 || local_x % PITCH >= CELL || local_y % PITCH >= CELL {
        return None;
    }
    Some((row * 6 + column) as u8)
}

pub(super) fn surface_tap(surface: &TideSurface, rect: Rect, x: Fixed, y: Fixed) -> bool {
    let Some(cell) = local_cell(rect, x, y) else {
        return false;
    };
    surface.model.tap_cell(cell);
    true
}

/// A board edit is already observed. Between edits only the splash and
/// harvest badges change. Include the settling frame to erase their trails.
fn water_damage(model: &TideModel) -> Option<Rect> {
    let mut damage = model.dropping().map(|(index, _)| {
        let (x, y) = super::style::cell_origin(index);
        Rect::new(x - 24, y - 26, CELL + 48, CELL + 36)
    });
    for (other, _) in model.neighbour_effects() {
        let (x, y) = super::style::cell_origin(other);
        let affected = Rect::new(x - 24, y - 26, CELL + 48, CELL + 36);
        damage = Some(damage.map_or(affected, |d| d.union(&affected)));
    }
    for index in 0..crate::gallery::play::tidal::BOARD_SIZE {
        if model.gain(index) != 0 {
            let (x, y) = super::style::cell_origin(index);
            let badge = Rect::new(x - 1, y - 1, CELL + 2, CELL + 2);
            damage = Some(damage.map_or(badge, |active| active.union(&badge)));
        }
    }
    damage
}

#[mirui_macros::system(order = Animation)]
pub(super) fn tide_tick_system(
    delta: res!(DeltaTimeMs),
    boards: query!(Entity, TideSurface, crate::ui::ComputedRect),
    commands: commands!(),
) {
    if delta.0 == 0 {
        return;
    }
    for (entity, surface, rect) in boards {
        let model = &surface.model;
        if !model.animating() {
            continue;
        }
        let damage = crate::core::model::ModelHandle::read(model, water_damage);
        model.advance_ms(delta.0);
        if let Some(area) = damage {
            let fit = crate::gallery::fit_logical_canvas(
                Rect::new(0, 0, rect.0.w, rect.0.h),
                crate::types::Transform::IDENTITY,
                480,
                320,
            );
            commands.invalidate_local_rect(entity, fit.apply_rect_bbox(area));
        }
    }
}

/// Desktop keys: 1-3 pick a tile, the arrows walk the legal spots, Enter
/// places, Z undoes, R draws a new hand, V opens the voyage chart.
#[event]
pub(super) fn keyboard(
    input: event!(Key),
    model: model!(TideModel),
    record: model!(TideRecord),
) -> bool {
    if !input.pressed
        || input
            .modifiers
            .is_some_and(|m| m.control || m.meta || m.alt)
    {
        return false;
    }
    let digit = match input.physical {
        Some(PhysicalKey::Digit1) => Some(0),
        Some(PhysicalKey::Digit2) => Some(1),
        Some(PhysicalKey::Digit3) => Some(2),
        _ => None,
    };
    let confirm = matches!(
        input.physical,
        Some(PhysicalKey::Enter | PhysicalKey::Space)
    );
    match model.modal() {
        TideModal::None => {}
        TideModal::Voyage => {
            if !confirm
                && !matches!(
                    input.physical,
                    Some(PhysicalKey::Escape | PhysicalKey::KeyV)
                )
            {
                return false;
            }
            model.set_modal(TideModal::None);
            return true;
        }
        TideModal::Result => {
            if input.physical == Some(PhysicalKey::Escape) {
                model.set_modal(TideModal::None);
            } else if model.complete() && confirm {
                model.new_voyage();
                record.clear_fresh();
            } else if model.settled() && model.chapter() == 3 && confirm {
                model.continue_voyage(None);
                record.note(model.cumulative_score());
            } else if let Some(slot) = digit
                && model.settled()
                && model.chapter() < 3
            {
                model.continue_voyage(Some(model.perk_offers()[slot]));
            } else {
                return false;
            }
            return true;
        }
    }
    if let Some(slot) = digit {
        model.select_offer(slot as u8);
        return true;
    }
    match input.physical {
        Some(PhysicalKey::ArrowUp | PhysicalKey::KeyW) => model.step_pending(0, -1),
        Some(PhysicalKey::ArrowDown | PhysicalKey::KeyS) => model.step_pending(0, 1),
        Some(PhysicalKey::ArrowLeft | PhysicalKey::KeyA) => model.step_pending(-1, 0),
        Some(PhysicalKey::ArrowRight | PhysicalKey::KeyD) => model.step_pending(1, 0),
        Some(PhysicalKey::Enter | PhysicalKey::Space) if model.settled() || model.complete() => {
            model.set_modal(TideModal::Result)
        }
        Some(PhysicalKey::Enter | PhysicalKey::Space) => model.place_pending(),
        Some(PhysicalKey::Escape) => model.cancel_preview(),
        Some(PhysicalKey::KeyZ | PhysicalKey::KeyU) => model.undo(),
        Some(PhysicalKey::KeyR) => model.reroll(),
        Some(PhysicalKey::KeyV) => model.set_modal(TideModal::Voyage),
        _ => return false,
    };
    true
}

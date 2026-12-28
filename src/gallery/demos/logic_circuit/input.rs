use super::render::{
    gate_half_height, gate_input_position, input_pin, output_pin, signal_position,
};
use super::state::CircuitSurface;
use super::style::{
    LIVE_TOP, OUTPUT_PAD, PAD_HEIGHT, PAD_LEFT, PAD_WIDTH, SIDE_LEFT, SIDE_WIDTH, TRUTH_TOP,
    live_step, switch_x, truth_step,
};
use crate::ecs::DeltaTimeMs;
use crate::gallery::play::circuit::{
    CircuitGate, CircuitModal, CircuitModel, CircuitPage, GATE_HALF_WIDTH, SignalSource,
};
use crate::prelude::*;

/// Pins take taps this far from their centre. The two inputs of a gate sit
/// 20 px apart, so theirs reach less far.
const SOURCE_REACH: i32 = 11;
const INPUT_REACH: i32 = 9;

fn local_point(rect: Rect, x: Fixed, y: Fixed) -> Option<Point> {
    if rect.w.is_zero() || rect.h.is_zero() {
        return None;
    }
    Some(Point {
        x: (x - rect.x) * Fixed::from_int(480) / rect.w,
        y: (y - rect.y) * Fixed::from_int(320) / rect.h,
    })
}

fn within(point: Point, center: Point, radius: i32) -> bool {
    let dx = point.x - center.x;
    let dy = point.y - center.y;
    dx * dx + dy * dy <= Fixed::from_int(radius * radius)
}

fn inside(point: Point, (x, y, w, h): (i32, i32, i32, i32)) -> bool {
    point.x >= Fixed::from_int(x)
        && point.x <= Fixed::from_int(x + w)
        && point.y >= Fixed::from_int(y)
        && point.y <= Fixed::from_int(y + h)
}

fn hit_gate(
    gates: &[Option<CircuitGate>],
    positions: &[Option<(i16, i16)>],
    point: Point,
) -> Option<u8> {
    gates.iter().zip(positions).find_map(|(gate, position)| {
        let gate = (*gate)?;
        let (x, y) = (*position)?;
        let left = i32::from(x - GATE_HALF_WIDTH);
        let height = gate_half_height(y, gates.iter().flatten().count() as u8);
        let top = i32::from(y) - height;
        inside(
            point,
            (left, top, 2 * i32::from(GATE_HALF_WIDTH), 2 * height),
        )
        .then_some(gate.id)
    })
}

#[derive(Clone, Copy)]
enum SurfaceAction {
    ToggleInput(u8),
    SelectRow(u8),
    SelectSource(SignalSource),
    Connect { gate: Option<u8>, pin: u8 },
    TapGate(u8),
    ClearPending,
}

fn tap_action(surface: &CircuitSurface, point: Point) -> Option<SurfaceAction> {
    if surface.model.modal() != CircuitModal::None {
        return None;
    }
    let input_count = surface.model.input_count();
    match surface.model.page() {
        CircuitPage::Wire
            if inside(
                point,
                (
                    SIDE_LEFT - 3,
                    LIVE_TOP,
                    SIDE_WIDTH + 6,
                    (1 << input_count) * live_step(input_count),
                ),
            ) =>
        {
            return Some(SurfaceAction::SelectRow(
                ((point.y.to_int() - LIVE_TOP) / live_step(input_count)) as u8,
            ));
        }
        CircuitPage::Truth if inside(point, (10, TRUTH_TOP, 338, 192)) => {
            return Some(SurfaceAction::SelectRow(
                ((point.y.to_int() - TRUTH_TOP) / truth_step(input_count)) as u8,
            ));
        }
        CircuitPage::Truth => {
            return (0..input_count)
                .find(|&j| inside(point, (switch_x(input_count, j) - 16, 167, 32, 39)))
                .map(SurfaceAction::ToggleInput);
        }
        CircuitPage::Wire => {}
        _ => return None,
    }
    let gates = surface.model.gates();
    let positions = surface.model.gate_positions();
    for index in 0..input_count {
        let pin = input_pin(index, input_count);
        let top = pin.y.to_int() - PAD_HEIGHT / 2;
        if inside(point, (PAD_LEFT, top, PAD_WIDTH, PAD_HEIGHT)) {
            return Some(SurfaceAction::ToggleInput(index));
        }
        if within(point, pin, SOURCE_REACH) {
            return Some(SurfaceAction::SelectSource(SignalSource::input(index)));
        }
    }
    // Adjacent modules can leave just four pixels between jacks. Resolve
    // intersecting touch targets by position, independent of insertion order.
    let mut nearest = None;
    let mut distance = Fixed::from_int(SOURCE_REACH * SOURCE_REACH + 1);
    let mut consider = |at: Point, radius: i32, action| {
        let dx = point.x - at.x;
        let dy = point.y - at.y;
        if dx.abs() > Fixed::from_int(radius) || dy.abs() > Fixed::from_int(radius) {
            return;
        }
        let d = dx * dx + dy * dy;
        if d <= Fixed::from_int(radius * radius) && d < distance {
            distance = d;
            nearest = Some(action);
        }
    };
    for gate in gates.iter().flatten().copied() {
        if let Some(output) =
            signal_position(input_count, &gates, &positions, SignalSource::gate(gate.id))
        {
            consider(
                output,
                SOURCE_REACH,
                SurfaceAction::SelectSource(SignalSource::gate(gate.id)),
            );
        }
        for pin in 0..gate.kind.inputs() {
            if let Some(input) = gate_input_position(&gates, &positions, gate.id, pin) {
                consider(
                    input,
                    INPUT_REACH,
                    SurfaceAction::Connect {
                        gate: Some(gate.id),
                        pin,
                    },
                );
            }
        }
    }
    if nearest.is_some() {
        return nearest;
    }
    if within(point, output_pin(), SOURCE_REACH) || inside(point, OUTPUT_PAD) {
        return Some(SurfaceAction::Connect { gate: None, pin: 0 });
    }
    Some(
        hit_gate(&gates, &positions, point)
            .map_or(SurfaceAction::ClearPending, SurfaceAction::TapGate),
    )
}

fn apply_tap(surface: &CircuitSurface, action: SurfaceAction) {
    match action {
        SurfaceAction::SelectRow(row) => {
            surface.model.select_row(row);
        }
        SurfaceAction::ToggleInput(index) => {
            surface.model.toggle_input(index);
        }
        SurfaceAction::SelectSource(source) => {
            surface.model.select_source(source);
        }
        SurfaceAction::Connect { gate, pin } => {
            surface.model.connect_from_tap(gate, pin);
        }
        SurfaceAction::TapGate(id) => {
            surface.model.tap_gate(id);
        }
        SurfaceAction::ClearPending => {
            surface.model.clear_pending();
        }
    }
}

pub(super) fn surface_tap(surface: &CircuitSurface, rect: Rect, x: Fixed, y: Fixed) -> bool {
    let Some(point) = local_point(rect, x, y) else {
        return false;
    };
    if let Some(action) = tap_action(surface, point) {
        apply_tap(surface, action);
    }
    true
}

// Give a dragged plug a larger capture radius than a tap. Pick the
// nearest pin when the capture circles of a two-input gate intersect.
fn socket(surface: &CircuitSurface, point: Point) -> Option<(Option<u8>, u8, Point)> {
    if inside(point, OUTPUT_PAD) || within(point, output_pin(), 15) {
        return Some((None, 0, output_pin()));
    }
    let gates = surface.model.gates();
    let positions = surface.model.gate_positions();
    let mut nearest = None;
    let mut distance = Fixed::from_int(15 * 15);
    for gate in gates.iter().flatten() {
        for pin in 0..gate.kind.inputs() {
            let Some(at) = gate_input_position(&gates, &positions, gate.id, pin) else {
                continue;
            };
            let dx = at.x - point.x;
            let dy = at.y - point.y;
            let d = dx * dx + dy * dy;
            if d <= distance {
                distance = d;
                nearest = Some((Some(gate.id), pin, at));
            }
        }
    }
    nearest
}

pub(super) fn surface_drag_start(surface: &CircuitSurface, rect: Rect, x: Fixed, y: Fixed) -> bool {
    let Some(point) = local_point(rect, x, y) else {
        return false;
    };
    if surface.model.page() != CircuitPage::Wire || surface.model.modal() != CircuitModal::None {
        return true;
    }
    if let Some(SurfaceAction::SelectSource(source)) = tap_action(surface, point) {
        surface
            .model
            .begin_lead(source, point.x.to_int() as i16, point.y.to_int() as i16);
        return true;
    }
    let gates = surface.model.gates();
    let positions = surface.model.gate_positions();
    if let Some(gate) = hit_gate(&gates, &positions, point) {
        surface
            .model
            .begin_drag_at(gate, point.x.to_int() as i16, point.y.to_int() as i16);
    }
    true
}

pub(super) fn surface_drag_move(surface: &CircuitSurface, rect: Rect, x: Fixed, y: Fixed) -> bool {
    let Some(point) = local_point(rect, x, y) else {
        return false;
    };
    if surface.model.lead().is_some() {
        let snap = socket(surface, point);
        let tip = snap.map_or(point, |(_, _, at)| at);
        surface.model.move_lead(
            tip.x.to_int().clamp(7, 350) as i16,
            tip.y.to_int().clamp(33, 290) as i16,
            snap.is_some(),
        );
        return true;
    }
    surface
        .model
        .move_drag(point.x.to_int() as i16, point.y.to_int() as i16);
    true
}

pub(super) fn surface_drag_end(
    surface: &CircuitSurface,
    rect: Rect,
    x: Fixed,
    y: Fixed,
    cancelled: bool,
) -> bool {
    let Some(point) = local_point(rect, x, y) else {
        if cancelled && surface.model.lead().is_some() {
            surface.model.cancel_drag();
            return true;
        }
        return false;
    };
    if cancelled {
        surface.model.cancel_drag();
        return true;
    }
    if surface.model.lead().is_some() {
        if let Some((gate, pin, _)) = socket(surface, point) {
            surface.model.plug(gate, pin);
        } else {
            surface.model.cancel_drag();
        }
    } else if surface.model.end_drag().is_err() {
        surface.model.cancel_drag();
    }
    true
}

/// Desktop keys: 1 2 3 flip the inputs, Z undoes, Delete removes the
/// selected gate, Enter checks or moves on, Esc closes a dialog or drops
/// a picked output.
#[event]
pub(super) fn keyboard(input: event!(Key), model: model!(CircuitModel)) -> bool {
    if !input.pressed
        || input
            .modifiers
            .is_some_and(|m| m.control || m.meta || m.alt)
    {
        return false;
    }
    let modal = model.modal();
    match input.physical {
        Some(PhysicalKey::Escape) if modal != CircuitModal::None => {
            model.close_modal();
        }
        Some(PhysicalKey::Escape) => {
            model.clear_pending();
        }
        Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter) if modal == CircuitModal::Result => {
            model.choose_modal_option(0);
        }
        _ if modal != CircuitModal::None => return false,
        Some(PhysicalKey::Digit1) => {
            model.toggle_input(0);
        }
        Some(PhysicalKey::Digit2) => {
            model.toggle_input(1);
        }
        Some(PhysicalKey::Digit3) => {
            model.toggle_input(2);
        }
        Some(PhysicalKey::KeyZ) => {
            model.undo();
        }
        Some(PhysicalKey::Delete | PhysicalKey::Backspace) => {
            model.remove_from_tap();
        }
        Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter) => {
            model.verify_or_next();
        }
        _ => return false,
    }
    true
}

#[mirui_macros::system(order = Animation)]
pub(super) fn circuit_tick_system(model: model!(CircuitModel), delta: res!(DeltaTimeMs)) {
    model.advance_ms(delta.0);
}

use super::leads::{Lead, front, jacket, length};
use super::motion::Contact;
use super::state::{CircuitModalSurface, CircuitSurface};
use super::style::{
    ACCENT, BACKGROUND, CARD, GREEN, INK, LINE, LIVE_TOP, MUTED, OUTPUT_PAD, PAD_HEIGHT, PAD_LEFT,
    PAD_WIDTH, PANEL, SIDE, SIDE_LEFT, SIDE_WIDTH, SIGNAL_OFF, SIGNAL_ON, STAR_EMPTY, TRUTH_TOP,
    WORK, live_step, switch_x, truth_step,
};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, PanelArt, Tiles, centered};
use crate::gallery::play::circuit::{
    BOARD, CircuitGate, CircuitModal, CircuitModel, CircuitPage, GATE_HALF_HEIGHT, GATE_HALF_WIDTH,
    GateKind, INPUT_PIN_X, OUTPUT_PIN, PIN_SPREAD, SignalSource, input_y,
};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::{Color, Fixed, Point, Rect};
use crate::render::path::Path;
use crate::types::Transform;

/// A five-pointed star of radius one, scaled by `paint_star`.
static STAR: Path = crate::path!(
    "M 0 -1 L 0.2245 -0.309 L 0.9511 -0.309 L 0.3633 0.118 L 0.5878 0.809 L 0 0.382 L -0.5878 0.809 L -0.3633 0.118 L -0.9511 -0.309 L -0.2245 -0.309 Z"
);

fn rect((x, y, w, h): (i32, i32, i32, i32)) -> Rect {
    Rect::new(x, y, w, h)
}

fn board_rect() -> Rect {
    let (x, y, w, h) = BOARD;
    Rect::new(i32::from(x), i32::from(y), i32::from(w), i32::from(h))
}

fn gate_with_position(
    gates: &[Option<CircuitGate>],
    positions: &[Option<(i16, i16)>],
    id: u8,
) -> Option<(CircuitGate, (i16, i16))> {
    gates.iter().zip(positions).find_map(|(gate, position)| {
        let gate = (*gate)?;
        (gate.id == id).then_some((gate, (*position)?))
    })
}

/// The pin of input `index`, right of its pad.
pub(super) fn input_pin(index: u8, count: u8) -> Point {
    Point::new(i32::from(INPUT_PIN_X), i32::from(input_y(index, count)))
}

pub(super) fn output_pin() -> Point {
    Point::new(i32::from(OUTPUT_PIN.0), i32::from(OUTPUT_PIN.1))
}

/// The top of the pad of input `index`, centred on its pin.
pub(super) fn pad_top(index: u8, count: u8) -> i32 {
    i32::from(input_y(index, count)) - PAD_HEIGHT / 2
}

pub(super) fn signal_position(
    input_count: u8,
    gates: &[Option<CircuitGate>],
    positions: &[Option<(i16, i16)>],
    source: SignalSource,
) -> Option<Point> {
    match source {
        SignalSource::None => None,
        SignalSource::Input(index) if index < input_count => Some(input_pin(index, input_count)),
        SignalSource::Gate(id) => gate_with_position(gates, positions, id)
            .map(|(_, (x, y))| Point::new(i32::from(x + GATE_HALF_WIDTH), i32::from(y))),
        _ => None,
    }
}

pub(super) fn gate_input_position(
    gates: &[Option<CircuitGate>],
    positions: &[Option<(i16, i16)>],
    gate_id: u8,
    pin: u8,
) -> Option<Point> {
    let (gate, (x, y)) = gate_with_position(gates, positions, gate_id)?;
    let dy = if gate.kind.inputs() == 1 {
        0
    } else if pin == 0 {
        -PIN_SPREAD
    } else {
        PIN_SPREAD
    };
    Some(Point::new(
        i32::from(x - GATE_HALF_WIDTH),
        i32::from(y + dy),
    ))
}

/// Bounded tension in the middle, both ends pinned. A free connector can
/// point in any direction. It uses the same curve as an anchored cord when
/// pulled level, without switching lanes at a one-pixel change in height.
pub(super) fn hanging(from: Point, to: Point, lag: Point) -> [Point; 9] {
    const PROFILE: [i32; 9] = [0, 12, 49, 87, 100, 87, 49, 12, 0];
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let span = dx.abs() + dy.abs();
    let limit = span / 5;
    let bend_x = lag.x.clamp(-limit, limit);
    let bend_y = (span / 12).min(Fixed::from_int(8)) + lag.y.clamp(-limit, limit);
    core::array::from_fn(|i| {
        let t = i as i32;
        let x = from.x + dx * t / 8 + bend_x * PROFILE[i] / 100;
        let y = from.y + dy * t / 8 + bend_y * PROFILE[i] / 100;
        Point::new(x, y)
    })
}

/// A local frame for the rubber grip and the travelling wavefront.
pub(super) fn tangent(from: Point, to: Point) -> Point {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let length = length(from, to);
    if length.is_zero() {
        return Point::new(1, 0);
    }
    Point::new(dx / length, dy / length)
}

fn along(tip: Point, dir: Point, advance: i32, side: i32) -> Point {
    Point::new(
        tip.x + dir.x * advance - dir.y * side,
        tip.y + dir.y * advance + dir.x * side,
    )
}

fn loose_end(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    from: Point,
    to: Point,
    lag: Point,
    on: bool,
    snapped: bool,
) {
    let points = hanging(from, to, lag).map(|pt| {
        Point::new(
            pt.x.clamp(Fixed::from_int(7), Fixed::from_int(350)),
            pt.y.clamp(Fixed::from_int(33), Fixed::from_int(290)),
        )
    });
    jacket(p, points.iter().copied(), on);
    let dir = tangent(points[6], to);
    if length(from, to) >= Fixed::from_int(21) {
        let at = |u, v| along(to, dir, u, v);
        p.line(at(-18, 0), at(-7, 0), INK, Fixed::from_int(11));
        p.line(
            at(-17, 0),
            at(-7, 0),
            if on { SIGNAL_ON } else { ACCENT },
            Fixed::from_int(8),
        );
        for rib in [-16, -13, -10] {
            p.line(
                at(rib, -3),
                at(rib, 2),
                Color::rgb(167, 225, 255),
                Fixed::ONE,
            );
        }
        p.line(at(-8, 0), to, INK, Fixed::from_int(6));
        p.line(at(-8, 0), to, Color::rgb(255, 177, 66), Fixed::from_int(4));
        p.line(at(-8, -1), at(-2, -1), BACKGROUND, Fixed::ONE);
    }
    if snapped {
        p.circle(to, Fixed::from_int(13), Color::rgba(78, 255, 203, 93));
    }
    let rim = if snapped {
        Color::rgb(17, 255, 201)
    } else {
        BACKGROUND
    };
    p.border(
        centered(to, 20, 20),
        rim,
        Fixed::from_int(2),
        Fixed::from_int(10),
    );
    tiles.draw(p, 11, centered(to, 10, 10));
}

/// A wire in the colour of what it carries. While a flipped input's wave
/// crosses it, the share behind the front shows the new value and the rest
/// the old one, with a spark at the front.
fn paint_wire(
    painter: &mut PlayPainter<'_, '_>,
    model: &CircuitModel,
    from: Point,
    to: Point,
    source: SignalSource,
    contact: &Contact,
    positions: &[Option<(i16, i16)>],
) {
    // On long, level spans the flexible lead hangs between the sockets.
    // Short connections and changes of row keep the separate routing lanes.
    let curved;
    let elbow = Lead::join(from, to, source, positions);
    let span = to.x - from.x;
    let points: &[Point] =
        if elbow.points().len() == 2 && from.y == to.y && span >= Fixed::from_int(54) {
            curved = hanging(from, to, Point::new(Fixed::ZERO, contact.bounce(from, to)));
            &curved
        } else {
            elbow.points()
        };
    let on = model.shown_value(source);
    let old = model.previous_value(source);
    if let Some(share) = model.wire_front(source)
        && old != on
        && let Some((index, tip)) = front(points, share)
    {
        let (first, last) = points.split_at(index + 1);
        jacket(
            painter,
            first.iter().copied().chain(core::iter::once(tip)),
            on,
        );
        jacket(
            painter,
            core::iter::once(tip).chain(last.iter().copied()),
            old,
        );
        painter.circle(tip, Fixed::from_int(7), Color::rgba(206, 255, 255, 128));
        painter.circle(
            tip,
            Fixed::from_int(4),
            if on { BACKGROUND } else { SIGNAL_OFF },
        );
        let dir = tangent(points[index], points[index + 1]);
        for side in [-5, 5] {
            painter.line(
                along(tip, dir, -5, side),
                along(tip, dir, 2, 0),
                BACKGROUND,
                Fixed::from_int(2),
            );
        }
    } else {
        jacket(painter, points.iter().copied(), on);
    }
}

fn jack(p: &mut PlayPainter<'_, '_>, tiles: &Tiles, at: Point, connected: bool, on: bool) {
    tiles.draw(p, 6, centered(at, 14, 14));
    if connected {
        p.fill(
            centered(at, 9, 9),
            if on { SIGNAL_ON } else { SIGNAL_OFF },
            Fixed::from_int(4),
        );
        p.fill(
            centered(at, 4, 2),
            if on { BACKGROUND } else { LINE },
            Fixed::ONE,
        );
    }
}

fn paint_star(painter: &mut PlayPainter<'_, '_>, center: Point, radius: Fixed, color: Color) {
    if radius <= Fixed::ZERO {
        return;
    }
    painter
        .transformed(
            Transform::translate(center.x, center.y).compose(&Transform::scale(radius, radius)),
        )
        .fill_path(&STAR, color);
}

fn paint_shell(painter: &mut PlayPainter<'_, '_>) {
    painter.fill(Rect::new(0, 0, 480, 320), BACKGROUND, Fixed::ZERO);
    painter.fill(Rect::new(0, 0, 480, 26), INK, Fixed::ZERO);
    painter.fill(board_rect(), WORK, Fixed::ZERO);
    painter.border(board_rect(), LINE, Fixed::ONE, Fixed::ZERO);
    painter.fill(rect(SIDE), PANEL, Fixed::ZERO);
    painter.border(rect(SIDE), LINE, Fixed::ONE, Fixed::ZERO);
}

/// A lone gate has room for the schematic ink. On a populated board use
/// the collision footprint of the model so neighboring gates never overlap.
pub(super) fn large_gate(y: i16, gates: u8) -> bool {
    gates == 1 && (70..=254).contains(&y)
}

pub(super) fn gate_half_height(y: i16, gates: u8) -> i32 {
    if large_gate(y, gates) {
        34
    } else {
        i32::from(GATE_HALF_HEIGHT)
    }
}

pub(super) fn schematic(p: &mut PlayPainter<'_, '_>, kind: GateKind, x: i32, y: i32, ink: Color) {
    let line = |p: &mut PlayPainter<'_, '_>, (a, b): (i32, i32), (c, d): (i32, i32)| {
        p.line(
            Point::new(x + a, y + b),
            Point::new(x + c, y + d),
            ink,
            Fixed::from_int(2),
        );
    };
    let shape: &[(i32, i32)] = match kind {
        GateKind::Not => &[(-12, -13), (9, 0), (-12, 13), (-12, -13)],
        GateKind::And | GateKind::Nand => &[
            (-12, -12),
            (1, -12),
            (7, -10),
            (10, -6),
            (12, 0),
            (10, 6),
            (7, 10),
            (1, 12),
            (-12, 12),
            (-12, -12),
        ],
        GateKind::Or | GateKind::Xor => &[
            (-13, -12),
            (0, -11),
            (8, -7),
            (15, 0),
            (8, 7),
            (0, 11),
            (-13, 12),
            (-9, 6),
            (-8, 0),
            (-9, -6),
            (-13, -12),
        ],
    };
    for pair in shape.windows(2) {
        line(p, pair[0], pair[1]);
    }
    if kind == GateKind::Xor {
        for pair in [(-18, -12), (-14, -6), (-13, 0), (-14, 6), (-18, 12)].windows(2) {
            line(p, pair[0], pair[1]);
        }
    }
    for dy in if kind == GateKind::Not {
        &[0][..]
    } else {
        &[-10, 10][..]
    } {
        let end = match kind {
            GateKind::Xor => -17,
            _ => -12,
        };
        line(p, (-26, *dy), (end, *dy));
    }
    let end = match kind {
        GateKind::Nand | GateKind::Not => {
            let cx = if kind == GateKind::Not { 13 } else { 16 };
            p.border(
                Rect::new(x + cx - 4, y - 4, 8, 8),
                ink,
                Fixed::from_int(2),
                Fixed::from_int(4),
            );
            cx + 4
        }
        GateKind::And => 12,
        _ => 15,
    };
    line(p, (end, 0), (26, 0));
}

fn paint_wire_page(
    painter: &mut PlayPainter<'_, '_>,
    model: &CircuitModel,
    tiles: &Tiles,
    plate: &Backdrop,
    contact: &Contact,
) {
    let input_count = model.input_count();
    let gates = model.gates();
    let positions = model.gate_positions();
    let (bx, by, bw, bh) = BOARD;
    for y in (0..bh).step_by(96) {
        for x in (0..bw).step_by(96) {
            let w = i32::from((bw - x).min(96));
            let h = i32::from((bh - y).min(96));
            let area = Rect::new(i32::from(bx + x), i32::from(by + y), w, h);
            if painter.visible(area) {
                plate.region(painter, Rect::new(0, 0, w, h), area);
            }
        }
    }
    for gate in gates.iter().flatten().copied() {
        for (pin, source) in [gate.a, gate.b]
            .into_iter()
            .enumerate()
            .take(usize::from(gate.kind.inputs()))
        {
            if let Some(to) = gate_input_position(&gates, &positions, gate.id, pin as u8)
                && let Some(from) = signal_position(input_count, &gates, &positions, source)
            {
                paint_wire(painter, model, from, to, source, contact, &positions);
            }
        }
    }
    if let Some(from) = signal_position(input_count, &gates, &positions, model.output_source()) {
        paint_wire(
            painter,
            model,
            from,
            output_pin(),
            model.output_source(),
            contact,
            &positions,
        );
    }
    for index in 0..input_count {
        let at = input_pin(index, input_count);
        let pos = pad_top(index, input_count);
        let on = model.input(index);
        let from = SignalSource::input(index);
        let plate = Rect::new(PAD_LEFT, pos, PAD_WIDTH, PAD_HEIGHT);
        painter.fill(
            Rect::new(PAD_LEFT, pos + 3, PAD_WIDTH, PAD_HEIGHT),
            Color::rgba(16, 46, 90, 123),
            Fixed::from_int(7),
        );
        tiles.case(painter, 0, plate);
        let tilt = if model.previous_value(from) != on {
            model
                .wire_front(from)
                .map_or(0, |t| ((Fixed::ONE - t) * 4).to_int())
        } else {
            0
        };
        tiles.draw(
            painter,
            if on { 3 } else { 2 },
            Rect::new(PAD_LEFT + 5, pos + 20 + tilt, 30, 40 - tilt),
        );
        painter.fill(
            Rect::new(PAD_LEFT + PAD_WIDTH - 1, at.y.to_int() - 3, 6, 6),
            INK,
            Fixed::from_int(2),
        );
        jack(painter, tiles, at, true, on);
    }
    for (gate, position) in gates.iter().zip(&positions) {
        let (Some(gate), Some((x, y))) = (*gate, *position) else {
            continue;
        };
        let (x, y) = (i32::from(x), i32::from(y));
        let (half_width, half_height) = (
            i32::from(GATE_HALF_WIDTH),
            gate_half_height(y as i16, model.gate_len()),
        );
        let selected = gate.id == model.selected();
        let body = Rect::new(
            x - half_width,
            y - half_height,
            2 * half_width,
            2 * half_height,
        );
        let output = SignalSource::gate(gate.id);
        let high = model.shown_value(output);
        let mut shadow = body;
        shadow.y += Fixed::from_int(3);
        painter.fill(shadow, Color::rgba(16, 46, 90, 112), Fixed::from_int(8));
        if selected {
            painter.border(
                body.inflate(Fixed::from_int(2)),
                ACCENT,
                Fixed::from_int(3),
                Fixed::from_int(8),
            );
        }
        tiles.case(painter, u8::from(high), body);
        if large_gate(y as i16, model.gate_len()) {
            schematic(painter, gate.kind, x, y, INK);
        }
        for pin in 0..gate.kind.inputs() {
            if let Some(at) = gate_input_position(&gates, &positions, gate.id, pin) {
                let source = if pin == 0 { gate.a } else { gate.b };
                jack(
                    painter,
                    tiles,
                    at,
                    source != SignalSource::None,
                    model.shown_value(source),
                );
            }
        }
        if let Some(at) = signal_position(input_count, &gates, &positions, output) {
            jack(painter, tiles, at, true, high);
        }
    }
    let shown = model.shown_output();
    let powered = shown.value && shown.complete;
    let (x, y, w, h) = OUTPUT_PAD;
    painter.fill(
        Rect::new(x, y + 3, w, h),
        Color::rgba(16, 46, 90, 110),
        Fixed::from_int(7),
    );
    tiles.case(painter, u8::from(powered), rect(OUTPUT_PAD));
    let bulb = Rect::new(x + 9, y + 23, 28, 28);
    if powered {
        painter.fill(
            bulb.inflate(Fixed::from_int(6)),
            Color::rgba(64, 255, 255, 70),
            Fixed::from_int(22),
        );
    }
    tiles.lens(painter, if powered { 4 } else { 5 }, 6, bulb);
    jack(
        painter,
        tiles,
        output_pin(),
        model.output_source() != SignalSource::None,
        powered,
    );
    if let Some((source, x, y, snapped)) = model.lead() {
        if let Some(start) = signal_position(input_count, &gates, &positions, source) {
            let end = Point::new(i32::from(x), i32::from(y));
            loose_end(
                painter,
                tiles,
                start,
                end,
                contact.lag(),
                model.shown_value(source),
                snapped,
            );
        }
    } else if let Some(at) = signal_position(input_count, &gates, &positions, model.pending()) {
        painter.border(
            centered(at, 18, 18),
            BACKGROUND,
            Fixed::from_int(2),
            Fixed::from_int(9),
        );
        painter.border(
            centered(at, 22, 22),
            ACCENT,
            Fixed::from_int(2),
            Fixed::from_int(11),
        );
    }
    paint_live_table(painter, model);
}

/// Tints of the side table: a passing row turns green, a row that failed
/// the last check turns red; then the bar of passing rows.
fn paint_live_table(painter: &mut PlayPainter<'_, '_>, model: &CircuitModel) {
    let rows = 1_u8 << model.input_count();
    let step = live_step(model.input_count());
    let checked = model.verify_result().is_some();
    painter.fill(
        Rect::new(SIDE_LEFT - 2, LIVE_TOP - 18, SIDE_WIDTH + 4, 16),
        INK,
        Fixed::from_int(4),
    );
    let picked = model.active_row();
    let mut passed = 0;
    for index in 0..rows {
        let Some(row) = model.truth_row(index) else {
            continue;
        };
        let tint = if row.passes() {
            passed += 1;
            Color::rgb(154, 242, 245)
        } else if checked {
            Color::rgb(255, 221, 228)
        } else {
            BACKGROUND
        };
        painter.fill(
            Rect::new(
                SIDE_LEFT - 3,
                LIVE_TOP + i32::from(index) * step,
                SIDE_WIDTH + 6,
                step - 1,
            ),
            tint,
            Fixed::ZERO,
        );
    }
    painter.fill(
        Rect::new(
            SIDE_LEFT - 3,
            LIVE_TOP + i32::from(picked) * step,
            3,
            step - 1,
        ),
        ACCENT,
        Fixed::ONE,
    );
    painter.fill(Rect::new(SIDE_LEFT, 204, SIDE_WIDTH, 4), LINE, Fixed::ZERO);
    painter.fill(
        Rect::new(SIDE_LEFT, 204, SIDE_WIDTH * passed / i32::from(rows), 4),
        if passed == i32::from(rows) {
            GREEN
        } else {
            ACCENT
        },
        Fixed::ZERO,
    );
}

/// Display exactly the rows the player can touch. Every lamp on the
/// right is driven by the same row as the live board on the wiring tab.
fn paint_truth_page(p: &mut PlayPainter<'_, '_>, model: &CircuitModel, tiles: &Tiles) {
    let count = model.input_count();
    let height = truth_step(count);
    let active = model.active_row();
    p.fill(Rect::new(10, 52, 338, 20), INK, Fixed::from_int(5));
    for i in 0..(1u8 << count) {
        let Some(row) = model.truth_row(i) else {
            continue;
        };
        let y = TRUTH_TOP + i32::from(i) * height;
        let fill = match (row.complete, row.passes()) {
            (_, true) => Color::rgb(207, 250, 250),
            (true, false) => Color::rgb(255, 222, 231),
            _ => BACKGROUND,
        };
        let key = Rect::new(10, y + 1, 338, height - 2);
        p.fill(key, fill, Fixed::from_int(4));
        if active == i {
            p.border(key, ACCENT, Fixed::from_int(2), Fixed::from_int(4));
            p.fill(
                Rect::new(10, y + 3, 5, height - 6),
                ACCENT,
                Fixed::from_int(2),
            );
        }
        let middle = y + height / 2;
        let size = (height - 8).min(26);
        for j in 0..count {
            let pt = Point::new(30 + 28 * i32::from(j), middle);
            p.fill(
                centered(pt, 22, size),
                if row.inputs & (1 << j) != 0 {
                    Color::rgb(135, 201, 255)
                } else {
                    Color::rgb(221, 234, 248)
                },
                Fixed::from_int(4),
            );
        }
        for (x, on, known) in [(126, row.expected, true), (204, row.actual, row.complete)] {
            let pt = Point::new(x, middle);
            if known {
                let d = (size - 2).min(20);
                tiles.lens(p, if on { 4 } else { 5 }, 6, centered(pt, d, d));
            } else {
                tiles.draw(p, 6, centered(pt, 14, 14));
            }
        }
        if i == active {
            for j in 0..count {
                let on = row.inputs & (1 << j) != 0;
                let a = Point::new(switch_x(count, j), 192);
                let b = Point::new(SIDE_LEFT + SIDE_WIDTH / 2, 226);
                p.line(a, b, if on { ACCENT } else { LINE }, Fixed::from_int(3));
            }

            for j in 0..count {
                let on = row.inputs & (1 << j) != 0;
                tiles.draw(
                    p,
                    if on { 3 } else { 2 },
                    centered(Point::new(switch_x(count, j), 187), 22, 29),
                );
            }
            let center = Point::new(SIDE_LEFT + SIDE_WIDTH / 2, 230);
            if row.complete {
                tiles.draw(p, if row.actual { 4 } else { 5 }, centered(center, 39, 39));
            } else {
                tiles.draw(p, 6, centered(center, 29, 29));
            }
        }
    }
}

/// The high line of channel `channel` of `channels` on the trace page.
pub(super) fn trace_base(channel: usize, channels: usize) -> i32 {
    54 + channel as i32 * (216 / channels as i32)
}

fn paint_trace_page(p: &mut PlayPainter<'_, '_>, model: &CircuitModel, tiles: &Tiles) {
    let area = Rect::new(8, 34, 342, 256);
    p.fill(area, Color::rgb(5, 29, 73), Fixed::from_int(9));
    p.border(area, INK, Fixed::from_int(2), Fixed::from_int(9));
    let count = usize::from(model.input_count()) + 1;
    let used = usize::from(model.trace_len());
    for tick in 0..=8 {
        let x = 40 + tick * 37;
        p.fill(
            Rect::new(x, 46, 1, 214),
            Color::rgb(20, 56, 105),
            Fixed::ZERO,
        );
        p.fill(Rect::new(x, 261, 1, 4), MUTED, Fixed::ZERO);
    }
    let next = 40 + (used as i32 * 37) / 4;
    if used > 0 {
        p.fill(
            Rect::new(next - 1, 44, 1, 219),
            Color::rgb(57, 137, 207),
            Fixed::ZERO,
        );
    }
    for channel in 0..count {
        let output = channel == count - 1;
        let base = trace_base(channel, count);
        let low = base + 130 / count as i32;
        let center = (base + low) / 2;
        let ink = if output {
            SIGNAL_ON
        } else {
            Color::rgb(216, 236, 255)
        };
        p.fill(
            Rect::new(13, center - 10, 19, 20),
            if output {
                SIGNAL_ON
            } else {
                Color::rgb(30, 79, 142)
            },
            Fixed::from_int(5),
        );
        for y in [base, low] {
            p.fill(
                Rect::new(36, y, 301, 1),
                Color::rgb(34, 68, 121),
                Fixed::ZERO,
            );
        }
        let mut prev = None;
        for i in 0..used {
            let Some(sample) = model.trace(i) else {
                continue;
            };
            let x = 40 + (i as i32 * 37) / 4;
            let end = 40 + ((i as i32 + 1) * 37) / 4;
            let high = if output {
                let Some(value) = sample.output else {
                    // A floating output is neither low nor high.
                    p.fill(
                        Rect::new(x + 1, center - 1, end - x - 3, 2),
                        Color::rgb(255, 146, 167),
                        Fixed::ONE,
                    );
                    prev = None;
                    continue;
                };
                value
            } else {
                sample.inputs & (1 << channel) != 0
            };
            let y = if high { base } else { low };
            if let Some(old) = prev
                && old != y
            {
                p.fill(
                    Rect::new(x - 1, base - 1, 2, low - base + 2),
                    ink,
                    Fixed::ONE,
                );
            }
            p.fill(Rect::new(x, y - 1, end - x, 2), ink, Fixed::ZERO);
            if high {
                p.fill(
                    Rect::new(x, y + 1, end - x, low - base - 1),
                    Color { a: 22, ..ink },
                    Fixed::ZERO,
                );
            }
            prev = Some(y);
        }
        if let Some(y) = prev {
            p.circle(
                Point::new(next, y),
                Fixed::from_int(6),
                Color { a: 80, ..ink },
            );
            p.circle(Point::new(next, y), Fixed::from_int(3), ink);
        }
    }
    let pt = Point::new(SIDE_LEFT + SIDE_WIDTH / 2, 156);
    match model.last_sample().and_then(|s| s.output) {
        Some(on) => tiles.draw(p, if on { 4 } else { 5 }, centered(pt, 54, 54)),
        None => tiles.draw(p, 6, centered(pt, 35, 35)),
    }
}

fn paint_circuit_surface(
    painter: &mut PlayPainter<'_, '_>,
    model: &CircuitModel,
    tiles: &Tiles,
    plate: &Backdrop,
    contact: &Contact,
) {
    paint_shell(painter);
    match model.page() {
        CircuitPage::Wire => paint_wire_page(painter, model, tiles, plate, contact),
        CircuitPage::Truth => paint_truth_page(painter, model, tiles),
        CircuitPage::Trace => paint_trace_page(painter, model, tiles),
    }
}

#[crate::view(component = CircuitSurface, name = "CircuitSurface", priority = 60)]
pub(super) fn surface_render(
    tiles: res!(Tiles),
    plate: res!(Backdrop),
    model: model!(component.model, watch(visual_revision)),
    contact: res!(Contact),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    paint_circuit_surface(&mut painter, model, &tiles, &plate, &contact);
    contact.paint(&mut painter);
}

/// The card after a pass: a title band and three stars, the earned ones
/// growing in one after another.
fn paint_result(painter: &mut PlayPainter<'_, '_>, model: &CircuitModel, tiles: &Tiles) {
    let (x, y, w, _) = CARD;
    let earned = model.verify_result().map_or(0, |result| result.stars);
    // The input lights first. The output closes on the last earned star.
    for (side, axis, slot) in [(1, x + 30, 0), (-1, x + w - 30, earned.saturating_sub(1))] {
        let center = Point::new(axis, y + 60);
        let brightness = model
            .star_scale(usize::from(slot))
            .clamp(Fixed::ZERO, Fixed::ONE);
        let on = earned > 0 && brightness > Fixed::HALF;
        painter.fill(
            centered(Point::new(axis + side * 31, y + 60), 45, 4),
            INK,
            Fixed::ONE,
        );
        if on {
            painter.fill(
                centered(Point::new(axis + side * 31, y + 59), 44, 2),
                SIGNAL_ON,
                Fixed::ONE,
            );
        }
        tiles.draw(painter, if on { 4 } else { 5 }, centered(center, 29, 29));
    }
    for index in 0..3 {
        let center = Point::new(x + w / 2 + (index - 1) * 46, y + 60);
        paint_star(painter, center, Fixed::from_int(17), STAR_EMPTY);
        if index < i32::from(earned) {
            paint_star(
                painter,
                center,
                Fixed::from_int(17) * model.star_scale(index as usize),
                ACCENT,
            );
        }
    }
}

#[crate::view(
    component = CircuitModalSurface,
    name = "CircuitModalSurface",
    priority = 70
)]
pub(super) fn modal_render(
    panel: res!(PanelArt),
    model: model!(component.model, watch(visual_revision)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    if model.modal() == CircuitModal::None {
        return;
    }
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(
        Rect::new(0, 0, 480, 320),
        Color::rgba(20, 28, 34, 200),
        Fixed::ZERO,
    );
    let result = model.modal() == CircuitModal::Result;
    panel.draw_at(
        paint,
        if result {
            rect(CARD)
        } else {
            Rect::new(21, 28, 438, 264)
        },
        transform,
    );
    let mut p = PlayPainter::new(paint, transform);
    if result {
        paint_result(&mut p, model, &tiles);
        return;
    }
    p.fill(Rect::new(43, 74, 394, 1), LINE, Fixed::ZERO);
    match model.modal() {
        CircuitModal::Tasks => {
            for (i, slot) in [2, 1, 4].into_iter().enumerate() {
                let center = Point::new(68, 96 + 61 * i as i32);
                tiles.draw(&mut p, slot, centered(center, 24, 24));
                if i == 1 {
                    let scale = Transform::scale(Fixed::HALF, Fixed::HALF);
                    let offset = Transform::translate(center.x, center.y);
                    schematic(
                        &mut p.transformed(offset.compose(&scale)),
                        GateKind::Nand,
                        0,
                        0,
                        INK,
                    );
                }
            }
        }
        CircuitModal::Help => {
            for (i, slot) in [7, 6, 1, 2, 4, 8].into_iter().enumerate() {
                let center = Point::new(55, 93 + i as i32 * 23);
                tiles.draw(&mut p, slot, centered(center, 18, 18));
                if i == 2 {
                    let offset = Transform::translate(center.x, center.y);
                    let scale = Transform::scale(Fixed::from_ratio(1, 3), Fixed::from_ratio(1, 3));
                    schematic(
                        &mut p.transformed(offset.compose(&scale)),
                        GateKind::Not,
                        0,
                        0,
                        INK,
                    );
                }
                if i == 5 {
                    for k in -1..=1 {
                        p.circle(Point::new(55 + k * 4, 93 + 5 * 23), Fixed::ONE, BACKGROUND);
                    }
                }
                if i < 5 {
                    p.line(
                        Point::new(73, 104 + i as i32 * 23),
                        Point::new(430, 104 + i as i32 * 23),
                        Color::rgba(74, 137, 207, 80),
                        Fixed::ONE,
                    );
                }
            }
        }
        CircuitModal::GateTypes { adding: true } => {
            let left = Point::new(333, 213);
            let right = Point::new(393, 213);
            jacket(&mut p, hanging(left, right, Point::ZERO).into_iter(), true);
            tiles.draw(&mut p, 7, centered(left, 22, 22));
            tiles.draw(&mut p, 4, centered(right, 29, 29));
        }
        _ => {}
    }
}

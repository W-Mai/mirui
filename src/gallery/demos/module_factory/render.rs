use super::state::{FactoryModalSurface, FactorySurface};
use super::style::{
    ACCENT, CARD, CELL, CYAN, FRAME, GREEN, GRID_LEFT, GRID_TOP, INK, LINE, PANEL, RED, SIDE,
    SIDE_LEFT, SIDE_WIDTH, STAR_EMPTY, TILE_HEIGHT, TILE_WIDTH, WORK,
};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, PanelArt, Tiles, centered, inset};
use crate::gallery::play::factory::{
    CELL_COUNT, FactoryModal, FactoryModel, FactoryPage, FactoryRoute, GRID_WIDTH, MAX_ARRIVALS,
    MISSIONS, MaterialStage, ModuleKind,
};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::render::path::Path;
use crate::types::Transform;
use crate::ui::ComputedRect;

/// A five-pointed star of radius one, scaled by `paint_star`.
static STAR: Path = crate::path!(
    "M 0 -1 L 0.2245 -0.309 L 0.9511 -0.309 L 0.3633 0.118 L 0.5878 0.809 L 0 0.382 L -0.5878 0.809 L -0.3633 0.118 L -0.9511 -0.309 L -0.2245 -0.309 Z"
);

fn rect((x, y, w, h): (i32, i32, i32, i32)) -> Rect {
    Rect::new(x, y, w, h)
}

pub(super) struct Machinery {
    pub(super) spindle: Tiles,
    pub(super) tracks: Tiles,
    pub(super) cargo: Tiles,
}

/// A new layout or tick is a board change. While goods slide between
/// ticks only the occupied rows (including the previous item cells)
/// need paint. Coalesce before sending damage to the renderer.
#[component]
#[derive(Default)]
pub(super) struct LineDamage(Option<u64>);

#[system(order=PreRender)]
pub(super) fn line_damage(
    boards: query!(Entity, FactorySurface, ComputedRect, mut LineDamage),
    commands: commands!(),
) {
    use crate::core::model::ModelHandle;
    for (node, surface, area, mut seen) in boards {
        let revision = surface.model.visual_revision();
        if seen.0.replace(revision) == Some(revision) {
            continue;
        }
        let bounds = ModelHandle::read(&surface.model, |board| {
            if board.page() != FactoryPage::Line || board.modal() != FactoryModal::None {
                return None;
            }
            let mut region = None::<Rect>;
            let mut mark = |index: usize| {
                let rect = cell_rect(index);
                region = Some(region.map_or(rect, |previous| previous.union(&rect)));
            };
            for i in 0..CELL_COUNT {
                if board.cell(i).is_some_and(|c| {
                    matches!(
                        c.kind,
                        ModuleKind::Belt | ModuleKind::Furnace | ModuleKind::Assembler
                    )
                }) {
                    mark(i);
                }
                if let Some(item) = board.item(i) {
                    mark(usize::from(item.from));
                    mark(i);
                }
            }
            for arrival in (0..MAX_ARRIVALS).filter_map(|i| board.arrival(i)) {
                mark(usize::from(arrival.from));
                mark(usize::from(arrival.dock));
            }
            region
        });
        if let Some(bounds) = bounds {
            let fit = fit_logical_canvas(
                Rect::new(0, 0, area.0.w, area.0.h),
                Transform::IDENTITY,
                480,
                320,
            );
            // Chevrons cross the ports by up to four pixels, including the stroke.
            // Allow for chimneys above and the one-pixel gutter omitted by cell_rect.
            let tip = Fixed::from_int(4);
            let top = Fixed::from_int(16);
            commands.invalidate_local_rect(
                node,
                fit.apply_rect_bbox(Rect::new(
                    bounds.x - tip,
                    bounds.y - top,
                    bounds.w + tip + tip + Fixed::ONE,
                    bounds.h + top + tip + Fixed::ONE,
                )),
            );
        }
    }
}

const BRASS: Color = Color::rgb(190, 139, 87);
const GILT: Color = Color::rgb(255, 209, 104);
fn card(p: &mut PlayPainter<'_, '_>, area: Rect, fill: Color) {
    let radius = Fixed::from_int(6);
    p.fill(
        Rect::new(area.x, area.y + Fixed::from_int(2), area.w, area.h),
        Color::rgba(31, 25, 47, 143),
        radius,
    );
    p.fill(area, fill, radius);
    p.border(area, BRASS, Fixed::ONE, radius);
}
fn paint_shell(p: &mut PlayPainter<'_, '_>, scenery: &Backdrop) {
    scenery.draw(p, Rect::new(0, 0, 480, 320));
    card(p, Rect::new(2, 0, 476, 27), PANEL);
    card(p, Rect::new(5, 297, 470, 21), PANEL);
}

fn paint_frame(painter: &mut PlayPainter<'_, '_>, orders: bool) {
    card(painter, rect(FRAME), if orders { INK } else { WORK });
    card(painter, rect(SIDE), PANEL);
}

pub(super) fn cell_rect(index: usize) -> Rect {
    let x = GRID_LEFT + (index % GRID_WIDTH) as i32 * CELL;
    let y = GRID_TOP + (index / GRID_WIDTH) as i32 * CELL;
    Rect::new(x, y, CELL - 1, CELL - 1)
}

fn center(rect: Rect) -> Point {
    Point {
        x: rect.x + rect.w / Fixed::from_int(2),
        y: rect.y + rect.h / Fixed::from_int(2),
    }
}

pub(super) fn direction(direction: u8) -> Transform {
    Transform::rotate_deg(Fixed::from_int(i32::from(direction % 4) * 90))
}

pub(super) fn chevron(p: &mut PlayPainter<'_, '_>, x: i32, color: Color) {
    for y in [-4, 4] {
        p.line(
            Point::new(x - 4, y),
            Point::new(x, 0),
            color,
            Fixed::from_int(2),
        );
    }
}

fn machine_tile(kind: ModuleKind) -> u8 {
    match kind {
        ModuleKind::Source => 1,
        ModuleKind::Furnace => 2,
        ModuleKind::Assembler => 3,
        ModuleKind::Inspector => 4,
        ModuleKind::Dock => 5,
        ModuleKind::Wall => 6,
        ModuleKind::Belt => unreachable!(),
    }
}

fn paint_module(
    p: &mut PlayPainter<'_, '_>,
    at: Point,
    kind: ModuleKind,
    dir: u8,
    tiles: &Tiles,
    machinery: &Machinery,
    phase: i32,
) {
    let x = at.x.to_int();
    let y = at.y.to_int();
    let pivot = Transform::translate(at.x, at.y).compose(&direction(dir));
    let slot = machine_tile(kind);
    tiles.draw(p, slot, Rect::new(x - 18, y - 18, 36, 36));
    if kind == ModuleKind::Assembler {
        // Fifteen slices of a beveled steel wheel, lit at 80 angles.
        machinery.spindle.draw(
            p,
            ((phase * 20 / 36) % 80) as u8,
            Rect::new(x - 11, y - 7, 22, 22),
        );
    } else if kind == ModuleKind::Furnace {
        let wave = (phase % 18 - 9).abs();
        p.circle(
            Point::new(x, y + 9),
            Fixed::from_int(5 + wave / 3),
            Color::rgba(255, 140, 0, 72),
        );
        p.circle(
            Point::new(x, y + 10 - wave / 3),
            Fixed::from_int(2),
            Color::rgb(255, 242, 123),
        );
        if phase > 0 {
            for i in [0, 12] {
                let lift = (phase + i) % 24;
                let opacity = (24 - lift) * 5;
                p.circle(
                    Point::new(x + (lift / 6) % 2 * 2 - 1, y - 16 - lift / 2),
                    Fixed::from_int(1 + lift / 8),
                    Color::rgba(255, 255, 252, opacity as u8),
                );
            }
        }
    }
    if !matches!(kind, ModuleKind::Dock | ModuleKind::Wall) {
        let mut output = p.transformed(pivot);
        output.circle(Point::new(14, 0), Fixed::from_int(6), INK);
        chevron(&mut output, 16, GILT);
    }
}

/// A short orange bar just past the side where a module drops its items
/// into nothing.
fn paint_dead_end(painter: &mut PlayPainter<'_, '_>, rect: Rect, direction: u8) {
    let (x, y) = (rect.x.to_int(), rect.y.to_int());
    let bar = match direction % 4 {
        0 => Rect::new(x + CELL, y + 10, 3, CELL - 21),
        1 => Rect::new(x + 10, y + CELL, CELL - 21, 3),
        2 => Rect::new(x - 4, y + 10, 3, CELL - 21),
        _ => Rect::new(x + 10, y - 4, CELL - 21, 3),
    };
    painter.fill(bar, ACCENT, Fixed::ZERO);
}

pub(super) fn product(stage: MaterialStage) -> u8 {
    match stage {
        MaterialStage::Ore => 8,
        MaterialStage::Plate => 9,
        MaterialStage::Gear => 10,
        MaterialStage::Certified => 11,
    }
}

/// One revolution per cell for ore, a small pitch change for an ingot,
/// half a turn for a six-tooth wheel. Poses close on the same rest frame.
pub(super) fn freight_slot(stage: MaterialStage, from: usize, to: usize, travel: Fixed) -> u8 {
    let k = (travel * 12).round().to_int() as u8 % 12;
    let dir = if to == from || k == 0 {
        0
    } else if to > from {
        u8::from(to - from == GRID_WIDTH)
    } else {
        2 + u8::from(from - to == GRID_WIDTH)
    };
    match stage {
        MaterialStage::Ore => 12 * dir + k,
        MaterialStage::Plate => 48 + 12 * dir + k,
        MaterialStage::Gear | MaterialStage::Certified => {
            let base = if stage == MaterialStage::Gear {
                96
            } else {
                108
            };
            base + if dir >= 2 { (12 - k) % 12 } else { k }
        }
    }
}

struct Shipment {
    from: usize,
    to: usize,
    stage: MaterialStage,
    rejected: bool,
}

impl Shipment {
    fn paint(
        &self,
        p: &mut PlayPainter<'_, '_>,
        machinery: &Machinery,
        model: &FactoryModel,
        glide: Fixed,
    ) {
        let module = model.cell(self.from).map(|c| c.kind);
        let traveling = self.to != self.from;
        let working = !traveling
            && module
                .and_then(ModuleKind::process)
                .is_some_and(|(input, _, _)| input == self.stage);
        let progress = if self.rejected && glide > Fixed::from_ratio(3, 4) {
            Fixed::from_ratio(3, 4) - (glide - Fixed::from_ratio(3, 4)) / 2
        } else {
            glide
        };
        let foot = super::conveyor::contact(model, self.from, self.to, progress);
        let arc = glide * (Fixed::ONE - glide) * 4;
        let lift = if traveling {
            arc * if self.rejected {
                7
            } else if self.stage == MaterialStage::Ore {
                2
            } else {
                3
            }
        } else if working {
            -arc * 2
        } else {
            Fixed::ZERO
        };
        let at = Point::new(foot.x, foot.y - lift);
        let turn = if traveling {
            progress
        } else if working && self.stage == MaterialStage::Gear {
            glide
        } else {
            Fixed::ZERO
        };
        let slot = freight_slot(self.stage, self.from, self.to, turn);
        let shadow = if self.rejected {
            RED
        } else {
            Color::rgba(7, 18, 51, 180)
        };
        p.circle(foot, Fixed::from_int(10), shadow);
        let heat = match (module, self.stage, traveling) {
            (Some(ModuleKind::Furnace), MaterialStage::Ore, false) => arc,
            (Some(ModuleKind::Furnace), MaterialStage::Plate, true) => Fixed::ONE - glide,
            _ => Fixed::ZERO,
        };
        if heat > Fixed::ZERO {
            p.circle(
                at,
                Fixed::from_int(11),
                Color::rgba(255, 106, 22, (heat * 176).to_int() as u8),
            );
        }
        let size = if working {
            22 - (arc * 4).round().to_int()
        } else {
            22
        };
        machinery.cargo.draw(p, slot, centered(at, size, size));
        if heat > Fixed::ZERO {
            for side in [-1, 1] {
                let dx = Fixed::from_int(side) * (Fixed::from_int(6) + glide * 5);
                let tip = Point::new(at.x + dx, at.y - Fixed::from_int(6) - glide * 8);
                p.line(
                    tip,
                    Point::new(tip.x - Fixed::from_int(side), tip.y + Fixed::from_int(2)),
                    Color::rgba(255, 221, 106, (heat * 255).to_int() as u8),
                    Fixed::from_int(2),
                );
            }
        }
        if working && module == Some(ModuleKind::Assembler) {
            for sign in [-1, 1] {
                let jaw = at.x + (Fixed::from_int(14) - arc * 6) * sign;
                p.fill(
                    Rect::new(jaw - Fixed::from_int(2), at.y - Fixed::from_int(5), 4, 10),
                    GILT,
                    Fixed::ONE,
                );
                p.fill(
                    Rect::new(jaw - Fixed::ONE, at.y - Fixed::from_int(3), 2, 6),
                    BRASS,
                    Fixed::ZERO,
                );
            }
        }
        if working && module == Some(ModuleKind::Inspector) {
            let y = at.y - Fixed::from_int(7) + glide * 14;
            p.line(
                Point::new(at.x - Fixed::from_int(9), y),
                Point::new(at.x + Fixed::from_int(9), y),
                Color::rgba(96, 255, 213, (arc * 255).to_int() as u8),
                Fixed::from_int(2),
            );
        }
        if self.stage == MaterialStage::Certified {
            let knee = Point::new(at.x - Fixed::ONE, at.y + Fixed::from_int(2));
            for tip in [
                Point::new(at.x - Fixed::from_int(3), at.y),
                Point::new(at.x + Fixed::from_int(3), at.y - Fixed::from_int(3)),
            ] {
                p.line(knee, tip, PANEL, Fixed::from_int(2));
            }
        }
    }
}

/// Enamel rivets beside a bad outlet, or in the empty slot that needs a part.
fn paint_fault(p: &mut PlayPainter<'_, '_>, model: &FactoryModel) {
    let (index, gap) = match model.route() {
        FactoryRoute::Blocked(i) | FactoryRoute::Loop(i) | FactoryRoute::Needs(i, _) => (i, false),
        FactoryRoute::Gap(i) => (i, true),
        FactoryRoute::Connected | FactoryRoute::Brief => return,
    };
    let rect = cell_rect(index);
    let offset = if gap && index != model.selected() {
        CELL / 2
    } else {
        9
    };
    let x = rect.x.to_int() + offset;
    let y = rect.y.to_int() + offset;
    let center = Point::new(x, y);
    p.circle(Point::new(x, y + 1), Fixed::from_int(8), INK);
    p.circle(center, Fixed::from_int(8), GILT);
    p.circle(center, Fixed::from_int(6), if gap { INK } else { RED });
    if gap {
        p.fill(Rect::new(x - 4, y - 1, 8, 2), GILT, Fixed::ZERO);
        p.fill(Rect::new(x - 1, y - 4, 2, 8), GILT, Fixed::ZERO);
    } else {
        p.fill(Rect::new(x - 1, y - 4, 2, 5), PANEL, Fixed::ZERO);
        p.fill(Rect::new(x - 1, y + 2, 2, 2), PANEL, Fixed::ZERO);
    }
}

fn paint_grid(
    painter: &mut PlayPainter<'_, '_>,
    model: &FactoryModel,
    tiles: &Tiles,
    machinery: &Machinery,
) {
    let glide = model.glide();
    let phase = if model.tick() == 0 {
        0
    } else {
        (i32::from(model.tick()) - 1) * 36 + (glide * 36).to_int()
    };
    for index in 0..CELL_COUNT {
        let area = cell_rect(index);
        // Leave enough room for a chimney puff or an output arrow.
        if painter.visible(area.inflate(Fixed::from_int(14))) {
            tiles.draw(painter, 0, Rect::new(area.x, area.y, CELL, CELL));
        }
    }
    for index in 0..CELL_COUNT {
        let Some(cell) = model.cell(index) else {
            continue;
        };
        let area = cell_rect(index);
        if painter.visible(area.inflate(Fixed::from_int(14))) {
            if cell.kind == ModuleKind::Belt {
                super::conveyor::paint(painter, &machinery.tracks, model, index, phase);
                continue;
            }
            paint_module(
                painter,
                super::conveyor::hub(index),
                cell.kind,
                cell.direction,
                tiles,
                machinery,
                phase,
            );
        }
    }
    for index in 0..CELL_COUNT {
        if let Some(cell) = model.cell(index)
            && model.dead_end(index)
        {
            paint_dead_end(painter, cell_rect(index), cell.direction);
        }
    }
    // Items go on top of every module, so one sliding between two cells is
    // never covered by the cell it is leaving.

    for index in 0..CELL_COUNT {
        if let Some(item) = model.item(index) {
            Shipment {
                from: usize::from(item.from),
                to: index,
                stage: item.stage,
                rejected: false,
            }
            .paint(painter, machinery, model, glide);
        }
    }
    if glide < Fixed::ONE {
        for arrival in (0..MAX_ARRIVALS).filter_map(|index| model.arrival(index)) {
            Shipment {
                from: usize::from(arrival.from),
                to: usize::from(arrival.dock),
                stage: arrival.stage,
                rejected: !arrival.accepted,
            }
            .paint(painter, machinery, model, glide);
            if arrival.accepted && glide > Fixed::from_ratio(1, 2) {
                let to = center(cell_rect(usize::from(arrival.dock)));
                let rise = ((glide - Fixed::from_ratio(1, 2)) * 32).to_int();
                for side in [-1, 1] {
                    let x = to.x.to_int() + side * (6 + rise / 2);
                    let y = to.y.to_int() - rise;
                    painter.line(Point::new(x - 3, y), Point::new(x + 3, y), GILT, Fixed::ONE);
                    painter.line(
                        Point::new(x, y - 3),
                        Point::new(x, y + 3),
                        PANEL,
                        Fixed::ONE,
                    );
                }
            }
        }
    }
    let selected = cell_rect(model.selected());
    if model.selected_cell().is_none() {
        let at = center(selected);
        let mut ghost = painter.transformed(
            Transform::translate(at.x, at.y).compose(&direction(model.tool_direction())),
        );
        for i in [-2, 5] {
            chevron(&mut ghost, i, Color::rgba(232, 244, 255, 178));
        }
    }
    paint_fault(painter, model);
    painter.border(selected, GILT, Fixed::from_int(2), Fixed::from_int(4));
    painter.border(inset(selected, 2), PANEL, Fixed::ONE, Fixed::from_int(3));
}

/// A thin track and its fill, orange once the value runs over.
fn paint_meter(painter: &mut PlayPainter<'_, '_>, y: i32, value: i32, max: i32, color: Color) {
    let max = max.max(1);
    painter.fill(Rect::new(SIDE_LEFT, y, SIDE_WIDTH, 3), LINE, Fixed::ZERO);
    painter.fill(
        Rect::new(SIDE_LEFT, y, SIDE_WIDTH * value.min(max) / max, 3),
        if value > max { ACCENT } else { color },
        Fixed::ZERO,
    );
}

fn paint_line_page(
    painter: &mut PlayPainter<'_, '_>,
    model: &FactoryModel,
    tiles: &Tiles,
    machinery: &Machinery,
) {
    card(
        painter,
        Rect::new(
            GRID_LEFT - 4,
            GRID_TOP - 15,
            GRID_WIDTH as i32 * CELL + 8,
            6 * CELL + 19,
        ),
        INK,
    );
    card(painter, rect(SIDE), PANEL);
    paint_grid(painter, model, tiles, machinery);
    let order = model.mission();
    let goal = i32::from(order.goal.max(1));
    tiles.draw(
        painter,
        product(order.target),
        Rect::new(SIDE_LEFT, 33, 16, 16),
    );
    tiles.draw(painter, 12, Rect::new(SIDE_LEFT, 83, 12, 12));
    tiles.draw(painter, 13, Rect::new(SIDE_LEFT, 104, 12, 12));
    painter.fill(Rect::new(SIDE_LEFT, 74, SIDE_WIDTH, 4), LINE, Fixed::ZERO);
    painter.fill(
        Rect::new(
            SIDE_LEFT,
            74,
            SIDE_WIDTH * i32::from(model.delivered().min(order.goal)) / goal,
            4,
        ),
        ACCENT,
        Fixed::ZERO,
    );
    paint_meter(
        painter,
        98,
        i32::from(model.cost()),
        i32::from(order.budget),
        CYAN,
    );
    paint_meter(
        painter,
        119,
        i32::from(model.power()),
        i32::from(order.power),
        GREEN,
    );
    painter.line(
        Point::new(SIDE_LEFT, 127),
        Point::new(SIDE_LEFT + SIDE_WIDTH, 127),
        LINE,
        Fixed::ONE,
    );
}

pub(super) fn tile_left(index: u8) -> i32 {
    8 + i32::from(index % 2) * (TILE_WIDTH + 6)
}

pub(super) fn tile_top(index: u8) -> i32 {
    36 + i32::from(index / 2) * (TILE_HEIGHT + 6)
}

fn paint_orders_page(painter: &mut PlayPainter<'_, '_>, model: &FactoryModel) {
    paint_frame(painter, true);
    let current = model.mission_index();
    painter.fill(
        Rect::new(
            tile_left(current) - 4,
            tile_top(current) + 9,
            3,
            TILE_HEIGHT - 18,
        ),
        GILT,
        Fixed::ONE,
    );
    painter.line(
        Point::new(SIDE_LEFT, 146),
        Point::new(SIDE_LEFT + SIDE_WIDTH, 146),
        LINE,
        Fixed::ONE,
    );
}

fn paint_chart(
    painter: &mut PlayPainter<'_, '_>,
    model: &FactoryModel,
    rect: Rect,
    blocked: bool,
    color: Color,
) {
    painter.fill(rect, PANEL, Fixed::from_int(4));
    painter.border(rect, BRASS, Fixed::ONE, Fixed::from_int(4));
    let rect = inset(rect, 6);
    for col in 1..8 {
        let x = rect.x + rect.w * col / 8;
        painter.line(
            Point::new(x, rect.y),
            Point::new(x, rect.y + rect.h),
            WORK,
            Fixed::ONE,
        );
    }
    for row in 1..4 {
        let y = rect.y + rect.h * Fixed::from_int(row) / Fixed::from_int(4);
        painter.line(
            Point { x: rect.x, y },
            Point {
                x: rect.x + rect.w,
                y,
            },
            LINE,
            Fixed::from_ratio(1, 2),
        );
    }
    let len = usize::from(model.telemetry_len());
    if len == 0 {
        return;
    }
    let value = |index: usize| {
        model.telemetry(index).map_or(0, |sample| {
            if blocked {
                i32::from(sample.blocked)
            } else {
                i32::from(sample.delivered)
            }
        })
    };
    let max_value = if blocked {
        (0..len).map(value).max().unwrap_or(0).max(4)
    } else {
        i32::from(model.mission().goal.max(1))
    };
    let mut previous = None;
    for index in 0..len {
        let point = Point {
            x: rect.x
                + rect.w * Fixed::from_int(index as i32) / Fixed::from_int((len - 1).max(1) as i32),
            y: rect.y + rect.h
                - rect.h * Fixed::from_int(value(index).min(max_value))
                    / Fixed::from_int(max_value),
        };
        if let Some(from) = previous {
            painter.line(from, point, color, Fixed::from_ratio(3, 2));
        }
        previous = Some(point);
    }
    if let Some(at) = previous {
        painter.disc(at, Fixed::from_int(4), color);
        painter.disc(at, Fixed::from_int(2), PANEL);
    }
}

fn paint_telemetry_page(painter: &mut PlayPainter<'_, '_>, model: &FactoryModel) {
    paint_frame(painter, false);
    paint_chart(painter, model, Rect::new(8, 50, 354, 112), false, ACCENT);
    paint_chart(painter, model, Rect::new(8, 186, 354, 100), true, CYAN);
    for row in 1..4 {
        let y = 32 + row * 40;
        painter.line(
            Point::new(SIDE_LEFT, y),
            Point::new(SIDE_LEFT + SIDE_WIDTH, y),
            LINE,
            Fixed::ONE,
        );
    }
}

fn paint_factory_surface(
    painter: &mut PlayPainter<'_, '_>,
    model: &FactoryModel,
    scenery: &Backdrop,
    tiles: &Tiles,
    machinery: &Machinery,
) {
    paint_shell(painter, scenery);
    match model.page() {
        FactoryPage::Line => paint_line_page(painter, model, tiles, machinery),
        FactoryPage::Orders => paint_orders_page(painter, model),
        FactoryPage::Telemetry => paint_telemetry_page(painter, model),
    }
}

#[crate::view(component = FactorySurface, name = "FactorySurface", priority = 60)]
pub(super) fn surface_render(
    scenery: res!(Backdrop),
    tiles: res!(Tiles),
    machinery: res!(Machinery),
    model: model!(component.model, watch(board_revision)),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    paint_factory_surface(&mut painter, model, &scenery, &tiles, &machinery);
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

/// The card after a finished order: a title and three stars, the
/// earned ones growing in one after another.
fn paint_result(painter: &mut PlayPainter<'_, '_>, model: &FactoryModel, machinery: &Machinery) {
    let (x, y, w, _) = CARD;
    // The two ends of the line mesh as each of the stars lands.
    let earned = i32::from(model.stars_earned());
    let turn = (0..earned)
        .map(|i| (model.star_scale(i as usize) * 7).to_int())
        .sum::<i32>();
    for (side, axis) in [(1, x + 31), (-1, x + w - 31)] {
        let large = Point::new(axis, y + 62);
        let small = Point::new(axis + side * 19, y + 74);
        machinery.spindle.draw(
            painter,
            (side * turn).rem_euclid(80) as u8,
            centered(large, 35, 35),
        );
        machinery.spindle.draw(
            painter,
            (5 - side * turn * 2).rem_euclid(80) as u8,
            centered(small, 21, 21),
        );
    }
    for index in 0..3 {
        let center = Point::new(x + w / 2 + (index - 1) * 46, y + 65);
        paint_star(painter, center, Fixed::from_int(18), STAR_EMPTY);
        if index < earned {
            paint_star(
                painter,
                center,
                Fixed::from_int(17) * model.star_scale(index as usize),
                Color::rgb(211, 126, 27),
            );
        }
    }
}

/// Compare the edited layout with the exact plan that will replace it.
fn compare_layouts(
    p: &mut PlayPainter<'_, '_>,
    model: &FactoryModel,
    tiles: &Tiles,
    next: &crate::gallery::play::factory::FactoryLayout,
) {
    const PITCH: i32 = 14;
    for (left, current) in [(75, true), (277, false)] {
        card(p, Rect::new(left - 3, 118, 132, 90), INK);
        for (i, slot) in next.iter().enumerate() {
            let area = Rect::new(
                left + (i % GRID_WIDTH) as i32 * PITCH,
                121 + (i / GRID_WIDTH) as i32 * PITCH,
                PITCH,
                PITCH,
            );
            tiles.draw(p, 0, area);
            if let Some(cell) = if current { model.cell(i) } else { *slot } {
                if cell.kind == ModuleKind::Belt {
                    let at = center(area);
                    let mut local = p.transformed(
                        Transform::translate(at.x, at.y).compose(&direction(cell.direction)),
                    );
                    local.fill(Rect::new(-7, -5, 14, 10), INK, Fixed::ZERO);
                    chevron(&mut local, 2, PANEL);
                } else {
                    tiles.draw(p, machine_tile(cell.kind), area);
                    if cell.kind == ModuleKind::Assembler {
                        tiles.draw(p, 10, inset(area, 3));
                    }
                }
            }
        }
    }
    p.line(
        Point::new(225, 162),
        Point::new(253, 162),
        INK,
        Fixed::from_int(3),
    );
    for y in [153, 171] {
        p.line(
            Point::new(245, y),
            Point::new(254, 162),
            INK,
            Fixed::from_int(3),
        );
    }
}

#[crate::view(
    component = FactoryModalSurface,
    name = "FactoryModalSurface",
    priority = 70
)]
pub(super) fn modal_render(
    model: model!(component.model, watch(visual_revision)),
    machinery: res!(Machinery),
    art: res!(PanelArt),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    if model.modal() == FactoryModal::None {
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
    let modal = model.modal();
    let bounds = match modal {
        FactoryModal::Result => rect(CARD),

        _ => Rect::new(25, 47, 430, 236),
    };
    art.draw_at(paint, bounds, transform);
    let mut p = PlayPainter::new(paint, transform);
    if modal == FactoryModal::Result {
        paint_result(&mut p, model, &machinery);
        return;
    }
    p.line(Point::new(44, 93), Point::new(436, 93), BRASS, Fixed::ONE);
    if let FactoryModal::Confirm { mission, reference } = modal {
        let next = MISSIONS[usize::from(mission)];
        compare_layouts(
            &mut p,
            model,
            &tiles,
            if reference {
                next.reference
            } else {
                next.start
            },
        );
    }
    if modal == FactoryModal::Help {
        p.line(
            Point::new(191, 104),
            Point::new(191, 227),
            BRASS,
            Fixed::ONE,
        );
        p.line(Point::new(43, 232), Point::new(432, 232), BRASS, Fixed::ONE);
        for (i, slot) in [8, 9, 10, 11].into_iter().enumerate() {
            let y = 125 + 30 * i as i32;
            if i > 0 {
                p.line(
                    Point::new(52, y - 19),
                    Point::new(52, y - 11),
                    BRASS,
                    Fixed::ONE,
                );
            }
            tiles.draw(&mut p, slot, centered(Point::new(52, y), 20, 20));
        }
    }
}

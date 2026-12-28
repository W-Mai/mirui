use super::motion::Stitches;
use super::state::{PixelModalSurface, PixelPreview, PixelSurface, ToolAction, ToolKey};
use super::style::{ACTIVE, PALETTE};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, PanelArt, Tiles, centered};
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::pixel::{
    FRAME_COUNT, GRID_HEIGHT, GRID_WIDTH, PixelFrames, PixelModal, PixelModel, TEMPLATE_COUNT,
};
use crate::prelude::{Color, Fixed, Point, Rect};

/// Top-left corner of the drawing grid and the size of one of its cells.
pub(super) const GRID_LEFT: i32 = 16;
pub(super) const GRID_TOP: i32 = 16;
pub(super) const CELL: i32 = 24;
/// The control column beside the canvas: its left edge and width. The
/// controls inside it are placed relative to that edge.
pub(super) const COLUMN_LEFT: i32 = 316;
pub(super) const COLUMN_WIDTH: i32 = 156;
/// The looping preview panel in the column: left, top, width and height.
pub(super) const PREVIEW: (i32, i32, i32, i32) = (0, 26, COLUMN_WIDTH, 64);
/// The four frame thumbnails under the preview.
pub(super) const FRAMES_TOP: i32 = 94;
pub(super) const THUMB_WIDTH: i32 = 36;
pub(super) const THUMB_HEIGHT: i32 = 38;
pub(super) const THUMB_STEP: i32 = 40;
const DENIM: u8 = 27;

/// Full weave for the large swatches. A keycap stretched to this size loses its seam.
pub(super) struct Swatch(pub(super) Backdrop);
const RIM: Color = Color::rgba(236, 248, 255, 133);

#[crate::view(component = ToolKey, name = "LoomTool", priority = 61)]
pub(super) fn tool_render(
    component: component!(),
    model: model!(component.model, watch(tool, mirror, onion)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    let active = match component.action {
        ToolAction::Draw(tool) => model.tool() == tool,
        ToolAction::Mirror => model.mirror(),
        ToolAction::Onion => model.onion(),
    };
    tiles.key(paint, if active { 25 } else { 24 });
}

/// Keep the stitched relief wherever the thread can be resolved. A thumbnail
/// has only two or three pixels per cell, so it uses the matching flat swatch.
fn paint_sprite(
    stitches: Option<&Tiles>,
    p: &mut PlayPainter<'_, '_>,
    frames: &PixelFrames,
    frame: u8,
    origin: Point,
    cell: Fixed,
) {
    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            let color = frames.get(frame, x, y);
            if color == 0 {
                continue;
            }
            let area = Rect::new(
                origin.x + cell * i32::from(x),
                origin.y + cell * i32::from(y),
                cell,
                cell,
            );
            if let Some(yarn) = stitches {
                yarn.draw(p, color - 1, area);
            } else {
                p.fill(area, PALETTE[color as usize], Fixed::ZERO);
            }
        }
    }
}

fn paint_cell(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    stitches: &Stitches,
    model: &PixelModel,
    frame: u8,
    x: u8,
    y: u8,
) {
    let left = GRID_LEFT + i32::from(x) * CELL;
    let top = GRID_TOP + i32::from(y) * CELL;
    let area = Rect::new(left, top, CELL, CELL);
    if !p.visible(area.inflate(Fixed::from_int(3))) {
        return;
    }
    let frames = model.frames();
    let color = frames.get(frame, x, y);
    if color != 0 {
        if let Some(phase) = stitches.phase(x, y) {
            let at = Point::new(left + CELL / 2, top + CELL / 2);
            let remaining = Fixed::ONE - phase;
            let (dx, dy) = stitches.direction(x, y);
            let w = CELL - (remaining * remaining * (6 + dx.abs() * 8)).to_int();
            let h = CELL - (remaining * remaining * (6 + dy.abs() * 8)).to_int();
            tiles.draw(p, color - 1, centered(at, w, h));
            let lift = Fixed::sin_deg(phase * 180);
            let distance = phase * 16 - Fixed::from_int(8);
            let slack = lift * 3;
            let point = |along: Fixed, bend: Fixed| {
                Point::new(at.x + along * dx - bend * dy, at.y + along * dy + bend * dx)
            };
            let tip = point(distance, Fixed::ZERO);
            let eye = point(distance - remaining * 4, Fixed::ZERO);
            let bow = point((distance - Fixed::from_int(8)) / 2, slack);
            let anchor = point(Fixed::from_int(-8), Fixed::ZERO);
            let alpha = (remaining * 255).to_int() as u8;
            let fiber = PALETTE[color as usize].scale_alpha(alpha);
            p.line(anchor, bow, fiber, Fixed::from_int(2));
            p.line(bow, eye, fiber, Fixed::from_int(2));
            p.line(
                eye,
                tip,
                Color::rgb(255, 255, 255).scale_alpha(alpha),
                Fixed::from_int(2),
            );
            p.circle(tip, Fixed::ONE + lift, Color::rgba(255, 246, 193, alpha));
        } else {
            tiles.draw(p, color - 1, area);
        }
        return;
    }
    if model.playing() || !model.onion() {
        return;
    }
    let before = frames.get((frame + FRAME_COUNT - 1) % FRAME_COUNT, x, y);
    if before != 0 {
        tiles.overlay(p, before - 1, area, 82);
    }
    let after = frames.get((frame + 1) % FRAME_COUNT, x, y);
    if after != 0 {
        p.border(
            Rect::new(left + 6, top + 6, 12, 12),
            PALETTE[after as usize].scale_alpha(214),
            Fixed::from_int(2),
            Fixed::ONE,
        );
    }
}

fn paint_pixel_surface(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    stitches: &Stitches,
    model: &PixelModel,
) {
    let frame = model.visible_frame();
    let span = i32::from(GRID_WIDTH) * CELL;
    for i in 0..=i32::from(GRID_WIDTH) {
        let ink = if model.mirror() && i * 2 == i32::from(GRID_WIDTH) {
            Color::rgb(255, 174, 181)
        } else {
            RIM
        };
        p.fill(
            Rect::new(GRID_LEFT + i * CELL, GRID_TOP, 1, span + 1),
            ink,
            Fixed::ZERO,
        );
        p.fill(
            Rect::new(GRID_LEFT, GRID_TOP + i * CELL, span + 1, 1),
            RIM,
            Fixed::ZERO,
        );
    }
    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            paint_cell(p, tiles, stitches, model, frame, x, y);
        }
    }
    for index in 0..FRAME_COUNT {
        let x = COLUMN_LEFT + i32::from(index) * THUMB_STEP;
        let area = Rect::new(x, FRAMES_TOP, THUMB_WIDTH, THUMB_HEIGHT);
        if !p.visible(area.inflate(Fixed::from_int(2))) {
            continue;
        }
        if frame == index {
            p.fill(area.inflate(Fixed::from_int(2)), ACTIVE, Fixed::from_int(6));
        }
        tiles.draw(p, DENIM, area);
        paint_sprite(
            None,
            p,
            model.frames(),
            index,
            Point::new(x + 3, FRAMES_TOP + 4),
            Fixed::from_ratio(5, 2),
        );
    }
}
#[crate::view(
    component = PixelSurface,
    name = "PixelSurface",
    priority = 60,
    input = (
        super::clipboard::select_all::callback(),
        super::clipboard::inspect::callback(),
        super::clipboard::copy::callback(),
        super::clipboard::cut::callback(),
        super::clipboard::paste::callback(),
    ),
)]
pub(super) fn surface_render(
    model: model!(component.model, watch(visual_revision, mirror)),
    cloth: res!(Backdrop),
    tiles: res!(Tiles),
    stitches: res!(Stitches),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    cloth.draw(&mut painter, Rect::new(0, 0, 480, 320));
    paint_pixel_surface(&mut painter, &tiles, &stitches, model);
}

#[crate::view(component = PixelPreview, name = "PixelPreview", priority = 60)]
pub(super) fn preview_render(
    cloth: res!(Swatch),
    model: model!(component.model, watch(visual_revision, preview_frame)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let (_, _, width, height) = PREVIEW;
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), width, height);
    let mut painter = PlayPainter::new(paint, transform);
    cloth.0.draw(&mut painter, Rect::new(2, 0, height, height));
    paint_sprite(
        Some(&tiles),
        &mut painter,
        model.frames(),
        model.preview_frame(),
        Point::new(10, 8),
        Fixed::from_int(4),
    );
}

#[crate::view(
    component = PixelModalSurface,
    name = "PixelModalSurface",
    priority = 70
)]
pub(super) fn modal_render(
    cloth: res!(Swatch),
    page: res!(PanelArt),
    tiles: res!(Tiles),
    model: model!(component.model, watch(visual_revision)),
    paint: paint!(),
) {
    if model.modal() == PixelModal::None {
        return;
    }
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(
        Rect::new(0, 0, 480, 320),
        Color::rgba(27, 18, 42, 164),
        Fixed::ZERO,
    );
    page.draw_at(paint, Rect::new(13, 43, 454, 241), transform);
    let mut painter = PlayPainter::new(paint, transform);
    if model.modal() == PixelModal::Templates {
        for template in 0..TEMPLATE_COUNT {
            let x = 29 + i32::from(template) * 107;
            let area = Rect::new(x, 108, 100, 104);
            if template == model.template_id() {
                painter.fill(
                    area.inflate(Fixed::from_int(2)),
                    ACTIVE,
                    Fixed::from_int(24),
                );
            }
            cloth.0.draw(&mut painter, area);
            let frames = PixelFrames::template(template).expect("built-in template");
            paint_sprite(
                Some(&tiles),
                &mut painter,
                &frames,
                0,
                Point::new(x + 14, 124),
                Fixed::from_int(6),
            );
        }
    } else {
        let frames = model.frames();
        cloth.0.draw(&mut painter, Rect::new(62, 110, 112, 112));
        paint_sprite(
            Some(&tiles),
            &mut painter,
            frames,
            model.frame(),
            Point::new(76, 124),
            Fixed::from_int(7),
        );
        for index in 0..FRAME_COUNT {
            let x = 214 + 54 * i32::from(index);
            let patch = Rect::new(x, 110, 44, 44);
            if index == model.frame() {
                painter.fill(
                    patch.inflate(Fixed::from_int(2)),
                    ACTIVE,
                    Fixed::from_int(11),
                );
            }
            cloth.0.draw(&mut painter, patch);
            paint_sprite(
                None,
                &mut painter,
                frames,
                index,
                Point::new(x + 7, 117),
                Fixed::from_ratio(5, 2),
            );
        }
    }
}

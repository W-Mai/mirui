use super::motion::Bloom;
use super::state::{MossModalSurface, MossSurface};
use super::style::{BACKGROUND, BOARD, TEXT};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, Tiles, centered, snap_cuts};
use crate::gallery::play::moss::{
    GRID_HEIGHT, GRID_WIDTH, MossCells, MossModal, MossModel, MossTool,
};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::{Color, Fixed, Point, Rect};

use crate::render::path::Path;
use crate::render::{NineSlice, texture::Texture};
use crate::types::Transform;
use crate::ui::theme::WidgetState;
use crate::ui::view::{BlitOptions, PaintCtx};

pub(super) const CELL_ORIGIN: (i32, i32) = (10, 38);
pub(super) const CELL_PITCH: i32 = 23;
pub(super) const SEED_CARD_TOP: i32 = 75;
pub(super) const SEED_CARD_LEFT: [i32; 3] = [33, 173, 313];

fn slot(x: u8, y: u8, age: u8) -> u8 {
    let pair = match age {
        1 => 0,
        2..=4 => 2,
        5..=8 => 4,
        _ => 6,
    };
    pair + ((x ^ y ^ (y >> 1)) & 1)
}

fn lattice(p: &mut PlayPainter<'_, '_>) {
    let shade = Color::rgba(0, 26, 42, 159);
    let rim = Color::rgba(200, 245, 245, 63);
    let (left, top) = (CELL_ORIGIN.0 - 1, CELL_ORIGIN.1 - 1);
    let width = CELL_PITCH * i32::from(GRID_WIDTH);
    let height = CELL_PITCH * i32::from(GRID_HEIGHT);
    for x in 0..=i32::from(GRID_WIDTH) {
        let at = left + x * CELL_PITCH;
        if p.visible(Rect::new(at, top, 2, height)) {
            p.fill(Rect::new(at, top, 1, height), shade, Fixed::ZERO);
            p.fill(Rect::new(at + 1, top, 1, height), rim, Fixed::ZERO);
        }
    }
    for y in 0..=i32::from(GRID_HEIGHT) {
        let at = top + y * CELL_PITCH;
        if p.visible(Rect::new(left, at, width, 2)) {
            p.fill(Rect::new(left, at, width, 1), shade, Fixed::ZERO);
            p.fill(Rect::new(left, at + 1, width, 1), rim, Fixed::ZERO);
        }
    }
}

pub(super) struct Buds(pub(super) Tiles);

fn garden(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    buds: &Buds,
    cells: &MossCells,
    previous: &MossCells,
    bloom: &Bloom,
) {
    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            let age = cells.get(x, y);
            let time = bloom.progress(x, y);
            if age == 0 && previous.get(x, y) == 0 && time.is_none() {
                continue;
            }
            let center = Point::new(
                CELL_ORIGIN.0 + i32::from(x) * CELL_PITCH + 11,
                CELL_ORIGIN.1 + i32::from(y) * CELL_PITCH + 11,
            );
            if !p.visible(centered(center, 26, 26)) {
                continue;
            }
            let old = previous.get(x, y);
            let tile = centered(center, 22, 22);
            let Some(t) = time else {
                if age == 0 {
                    tiles.overlay(p, 8, centered(center, 8, 8), 112);
                } else {
                    tiles.draw(p, slot(x, y, age), tile);
                }
                continue;
            };
            let heading = bloom.facing(x, y);
            if age == 0 {
                // Fold back towards the patch, then leave the one-generation
                // trace only when this was a live cell in the previous step.
                let left = 100 - t;
                let size = 8 + left * 12 / 100;
                let alpha = if old > 0 { 112 + left } else { left * 2 };
                if old > 0 && t < 46 {
                    tiles.overlay(p, slot(x, y, old), tile, ((46 - t) * 255 / 46) as u8);
                }
                let fade = if old > 0 { t.min(46) } else { 46 };
                tiles.overlay(
                    p,
                    8,
                    centered(center, size, size),
                    (alpha * fade / 46) as u8,
                );
                if t < 86 {
                    let frame = (left / 17) as u8;
                    buds.0
                        .overlay(p, frame * 8 + heading, tile, (left * 2) as u8);
                }
            } else if age > 1 && old != 0 {
                tiles.draw(p, slot(x, y, old), tile);
                tiles.overlay(p, slot(x, y, age), tile, (t * 255 / 100) as u8);
            } else {
                // Seed coat, stem, opening leaves, then five petals. A small
                // fleck of dew travels up from the new blossom.
                let size = 22 - (72 - t).max(0).pow(2) * 16 / 5184;
                let alpha = (t * t * 255 / 8500).min(255) as u8;
                tiles.overlay(p, slot(x, y, age), centered(center, size, size), alpha);
                let frame = (t * 12 / 92).min(11) as u8;
                let opacity = ((100 - t) * 8).min(255) as u8;
                buds.0.overlay(p, frame * 8 + heading, tile, opacity);
                if (40..93).contains(&t) {
                    let drift = [2, 4, 6, 5, -2, -5, -6, -4][heading as usize];
                    let x = center.x.to_int() + drift * (t - 10) / 68;
                    let y = center.y.to_int() - 2 - (t - 40) / 7;
                    let dew = Color::rgba(252, 255, 241, (230 - 8 * (65 - t).abs()) as u8);
                    p.fill(Rect::new(x - 2, y, 5, 1), dew, Fixed::ZERO);
                    p.fill(Rect::new(x, y - 2, 1, 5), dew, Fixed::ZERO);
                }
            }
        }
    }
}

#[crate::view(component=MossSurface,name="MossSurface",priority=60)]
pub(super) fn surface_render(
    model: model!(component.model, watch(visual_revision)),
    rain: res!(Backdrop),
    tiles: res!(Tiles),
    bloom: res!(Bloom),
    buds: res!(Buds),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut p = PlayPainter::new(paint, transform);
    rain.draw(&mut p, Rect::new(0, 0, 480, 320));
    lattice(&mut p);
    garden(
        &mut p,
        &tiles,
        &buds,
        model.cells(),
        model.previous(),
        &bloom,
    );

    if model.tool() == MossTool::Glider
        && let Some((x, y)) = model.brush_tip()
    {
        placement(&mut p, &tiles, x, y, model.rotation());
    }
}

/// A pinned leaf on the field guide, or one of the three tools.
#[derive(Clone, Copy)]
pub(super) enum Face {
    Tool(MossTool),
    Seed(u8),
}

#[crate::component]
pub(super) struct GardenKey {
    pub(super) model: model!(MossModel),
    pub(super) face: Face,
}

#[crate::view(component=GardenKey,name="GardenKey",priority=61)]
pub(super) fn key_render(
    component: component!(),
    model: model!(component.model, watch(seed_id, tool, rotation)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    let active = match component.face {
        Face::Tool(tool) => tool == model.tool(),
        Face::Seed(id) => id == model.seed_id(),
    };
    tiles.key(paint, if active { 11 } else { 10 });
    let Face::Tool(tool) = component.face else {
        return;
    };
    let area = paint.rect();
    let dy = if paint.state() == WidgetState::Pressed {
        2
    } else {
        0
    };
    let transform = paint
        .transform()
        .compose(&Transform::translate(area.x, area.y + Fixed::from_int(dy)));
    let mut p = PlayPainter::new(paint, transform);
    match tool {
        MossTool::Plant => tiles.draw(&mut p, 9, Rect::new(5, 4, 18, 18)),
        MossTool::Erase => {
            // A rubber with a green sleeve. All three contours are static.
            static EDGE: Path = crate::path!(
                "M 5 14 L 14 5 Q 16 3 18 5 L 23 10 Q 25 12 23 14 L 14 23 L 10 23 L 5 18 Q 3 16 5 14 Z"
            );
            static RUBBER: Path = crate::path!("M 6 16 L 10 12 L 16 18 L 13 21 L 11 21 Z");
            static SLEEVE: Path = crate::path!("M 11.5 10.5 L 16 6 L 22 12 L 17.5 16.5 Z");
            p.fill_path(&EDGE, TEXT);
            p.fill_path(&RUBBER, Color::rgb(255, 232, 204));
            p.fill_path(&SLEEVE, Color::rgb(136, 213, 174));
            p.fill(Rect::new(15, 21, 7, 2), TEXT, Fixed::ONE);
        }
        MossTool::Glider => {
            for (x, y) in MossCells::glider(1, 1, model.rotation()) {
                p.fill(
                    Rect::new(5 + i32::from(x) * 5, 6 + i32::from(y) * 5, 4, 4),
                    TEXT,
                    Fixed::from_int(1),
                );
            }
        }
    }
}

/// The same five cells are used for the preview, the key and the stamp.
fn placement(p: &mut PlayPainter<'_, '_>, tiles: &Tiles, x: u8, y: u8, rotation: u8) {
    let stamp = MossCells::glider(x, y, rotation);
    let (left, top) = stamp
        .iter()
        .fold((GRID_WIDTH, GRID_HEIGHT), |(l, t), &(x, y)| {
            (l.min(x), t.min(y))
        });
    let origin = |x, y| {
        (
            CELL_ORIGIN.0 + i32::from(x) * CELL_PITCH,
            CELL_ORIGIN.1 + i32::from(y) * CELL_PITCH,
        )
    };
    let (x0, y0) = origin(left, top);
    let area = Rect::new(x0, y0, 3 * CELL_PITCH, 3 * CELL_PITCH);
    p.fill(area, Color::rgba(7, 46, 49, 106), Fixed::from_int(3));
    for (x, y) in stamp {
        let (l, t) = origin(x, y);
        let tile = Rect::new(l + 1, t + 1, CELL_PITCH - 2, CELL_PITCH - 2);
        tiles.overlay(p, slot(x, y, 1), tile, 201);
        p.border(
            tile,
            Color::rgb(199, 253, 132),
            Fixed::from_int(2),
            Fixed::from_int(4),
        );
    }
    for i in 0..12 {
        let step = i * 6;
        for edge in [0, 3 * CELL_PITCH - 1] {
            p.fill(
                Rect::new(x0 + edge, y0 + step, 1, 3),
                BACKGROUND,
                Fixed::ZERO,
            );
            p.fill(
                Rect::new(x0 + step, y0 + edge, 3, 1),
                BACKGROUND,
                Fixed::ZERO,
            );
        }
    }
}

pub(super) fn modal_frame(modal: MossModal) -> Rect {
    if modal == MossModal::Seeds {
        Rect::new(14, 14, 452, 292)
    } else {
        Rect::new(38, 58, 404, 204)
    }
}

/// The two branches reach past the horizontal centre of the paper at
/// opposite edges. Give each half its own cuts so only paper stretches.
pub(super) struct Herbarium(Texture<'static>);

impl Herbarium {
    pub(super) fn open() -> Self {
        Self(
            Texture::from_mirx(include_bytes!("../assets/play/clover.mirx"))
                .expect("bundled seed guide"),
        )
    }

    fn draw(&self, paint: &mut PaintCtx<'_>, frame: Rect, transform: Transform) {
        let mid = frame.x + frame.w / 2;
        for (x, width, u, cuts) in [
            (
                frame.x,
                frame.w / 2 + Fixed::ONE,
                0,
                NineSlice::new_px(88, 4, 12, 96),
            ),
            (mid, frame.w / 2, 128, NineSlice::new_px(12, 96, 72, 4)),
        ] {
            let area = snap_cuts(
                Rect::new(x, frame.y, width, frame.h),
                transform,
                paint.output_scale(),
                cuts,
            );
            paint.blit_nine_slice_with(
                &self.0,
                area,
                cuts,
                BlitOptions::new()
                    .with_transform(transform)
                    .with_src_rect(Rect::new(u, 0, 128, 136)),
            );
        }
    }
}

/// Miniature of the live field. Each cell is an actual age-dependent tile.
fn sample(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    rain: &Backdrop,
    cells: &MossCells,
    area: Rect,
) {
    let w = area.w.to_int() / i32::from(GRID_WIDTH);
    p.fill(area.inflate(Fixed::from_int(2)), BOARD, Fixed::from_int(2));
    rain.draw(p, area);
    p.fill(area, Color::rgba(10, 50, 57, 64), Fixed::ZERO);
    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            let age = cells.get(x, y);
            if age != 0 {
                tiles.draw(
                    p,
                    slot(x, y, age),
                    Rect::new(
                        area.x.to_int() + i32::from(x) * w,
                        area.y.to_int() + i32::from(y) * w,
                        w,
                        w,
                    ),
                );
            }
        }
    }
    p.fill(
        Rect::new(area.x, area.y, area.w, 1),
        Color::rgba(207, 246, 251, 137),
        Fixed::ZERO,
    );
}

#[crate::view(component=MossModalSurface,name="MossModalSurface",priority=70)]
pub(super) fn modal_render(
    model: model!(component.model, watch(modal, seed_id, preview)),
    tiles: res!(Tiles),
    page: res!(Herbarium),
    rain: res!(Backdrop),
    paint: paint!(),
) {
    let modal = model.modal();
    if modal == MossModal::None {
        return;
    }
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut p = PlayPainter::new(paint, transform);
    p.fill(
        Rect::new(0, 0, 480, 320),
        Color::rgba(0, 29, 38, 162),
        Fixed::ZERO,
    );
    let frame = modal_frame(modal);
    page.draw(paint, frame, transform);
    let mut p = PlayPainter::new(paint, transform);
    let hairline = Color::rgba(72, 110, 62, 85);
    if modal == MossModal::Seeds {
        for (id, left) in SEED_CARD_LEFT.into_iter().enumerate() {
            let card = Rect::new(left, SEED_CARD_TOP, 134, 91);
            if !p.visible(card) {
                continue;
            }
            let selected = id == usize::from(model.seed_id());
            tiles.case(&mut p, if selected { 11 } else { 10 }, card);
            let cells = model.preview_cells(id as u8).expect("built-in seed");
            sample(
                &mut p,
                &tiles,
                &rain,
                &cells,
                Rect::new(left + 7, SEED_CARD_TOP + 8, 120, 72),
            );
        }
        p.fill(Rect::new(35, 208, 408, 1), hairline, Fixed::ZERO);
        for (index, slot) in [0, 3, 5, 7].into_iter().enumerate() {
            tiles.draw(&mut p, slot, Rect::new(36 + index as i32 * 14, 216, 13, 13));
        }
        p.fill(Rect::new(35, 237, 399, 1), hairline, Fixed::ZERO);
    } else {
        p.fill(Rect::new(59, 120, 354, 1), hairline, Fixed::ZERO);
        tiles.case(&mut p, 10, Rect::new(59, 133, 155, 103));
        sample(
            &mut p,
            &tiles,
            &rain,
            model.cells(),
            Rect::new(66, 142, 140, 84),
        );
    }
}

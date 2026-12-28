//! Flat MIRX atlases. Both the indexed pixels and the palettes stay in flash.
//! Open them once at mount. All sampling below uses axis-aligned rectangles.
use super::board::Rows;
use super::painter::BoardPainter;
use super::style::{ACTIVE, CLEAR, CONTROL, PANEL, TEXT};
use crate::gallery::play::marble::{Field, MarbleModel, ORIGIN_Y, PALETTE, RAILS};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::render::NineSlice;
use crate::render::texture::{IndexedFormat, Texture};
use crate::ui::theme::{ThemedColor, WidgetState};
use crate::ui::view::PaintCtx;
use crate::ui::widgets::Button;

pub(super) struct Artwork {
    pub(super) controls: Texture<'static>,
    pub(super) bumpers: Texture<'static>,
    pub(super) skies: Texture<'static>,
}

pub(super) fn square(c: Point, r: Fixed) -> Rect {
    Rect::new(c.x - r, c.y - r, r * 2, r * 2)
}

fn face(slot: usize, diameter: i32) -> Rect {
    // Pre-filtered sizes preserve eyes and mouth even on a small panel.
    let i = slot as i32;
    match diameter {
        0..=23 => Rect::new(i * 20, 268, 20, 20),
        24..=31 => Rect::new(132 + i % 3 * 28, 144 + i / 3 * 28, 28, 28),
        32..=39 => Rect::new(i * 36, 232, 36, 36),
        40..=55 => Rect::new(i % 3 * 44, 144 + i / 3 * 44, 44, 44),
        _ => Rect::new(i % 3 * 72, i / 3 * 72, 72, 72),
    }
}

impl Artwork {
    pub(super) fn load() -> Self {
        let open =
            |file: &'static [u8]| Texture::from_mirx(file).expect("bundled Marble Play atlas");
        Self {
            controls: open(include_bytes!("../assets/marble_play/controls.mirx")),
            bumpers: open(include_bytes!("../assets/marble_play/bumpers.mirx")),
            skies: open(include_bytes!("../assets/marble_play/skies.mirx")),
        }
    }

    fn sky_rect(scene: usize) -> Rect {
        Rect::new(0, scene as i32 * 160, 240, 160)
    }

    pub(super) fn sky(&self, p: &mut BoardPainter<'_, '_>, scene: usize, dst: Rect) {
        p.sprite(&self.skies, Self::sky_rect(scene), dst);
    }

    pub(super) fn pad(&self, p: &mut BoardPainter<'_, '_>, area: Rect, color: u32) {
        let slot = PALETTE
            .iter()
            .position(|&v| v == color)
            .expect("pad palette");
        p.sprite(&self.bumpers, face(slot, p.pixels(area.w)), area);
    }

    pub(super) fn shadow(&self, p: &mut BoardPainter<'_, '_>, at: Point, r: Fixed, opacity: u8) {
        p.overlay(
            &self.controls,
            Rect::new(128, 28, 64, 64),
            square(at, r),
            opacity,
        );
    }

    pub(super) fn marble(&self, p: &mut BoardPainter<'_, '_>, center: Point, radius: Fixed) {
        let src = match p.pixels(radius * 2) {
            0..=9 => Rect::new(172, 92, 8, 8),
            10..=13 => Rect::new(160, 92, 12, 12),
            14..=17 => Rect::new(144, 92, 16, 16),
            _ => Rect::new(156, 0, 24, 24),
        };
        self.shadow(
            p,
            Point {
                x: center.x,
                y: center.y + radius / 2,
            },
            radius * 7 / 4,
            185,
        );
        p.sprite(&self.controls, src, square(center, radius));
    }

    pub(super) fn rails(&self, p: &mut BoardPainter<'_, '_>, rows: Rows, field: Field) {
        // The art spans 64 texels, with a 30-texel centre segment.
        for index in 0..RAILS.len() {
            let (ax, ay, bx, by) = field.rail(index);
            let size = ((bx - ax) * 64 + 15) as i32 / 30;
            let x = (ax + bx) as i32 / 2 - size / 2;
            let y = (ay + by) as i32 / 2 - ORIGIN_Y - size / 2;
            if rows.contains(y, y + size) {
                p.sprite(
                    &self.controls,
                    Rect::new(if ay < by { 0 } else { 64 }, 28, 64, 64),
                    Rect::new(x, y, size, size),
                );
            }
        }
    }

    pub(super) fn panel(&self, paint: &mut PaintCtx<'_>, dst: Rect, opacity: u8) {
        paint.blit_nine_slice(
            &self.controls,
            Some(Rect::new(0, 0, 64, 28)),
            dst,
            NineSlice::hv_px(31, 13),
            opacity,
        );
    }
}

#[component]
pub(super) struct Sky {
    pub(super) model: model!(MarbleModel),
}

#[view(component = Sky, name = "MarbleSky", priority = 60)]
pub(super) fn sky_render(
    model: model!(component.model, watch(scene, viewport)),
    art: res!(Artwork),
    paint: paint!(),
) {
    // One continuous surface right through the controls. Keep the corner
    // clouds at the edge when the screen is rotated.
    paint.set_background_handled(true);
    let src = Artwork::sky_rect(model.scene);
    let area = paint.rect();
    if area.w >= area.h {
        paint.blit_subrect(&art.skies, src, area, 255);
    } else {
        paint.blit_nine_slice(
            &art.skies,
            Some(src),
            area,
            NineSlice::new_px(84, 0, 74, 0),
            255,
        );
    }
    let header = super::layout::layout(model.viewport);
    if !header.compact {
        paint.blit_subrect(
            &art.controls,
            Rect::new(72, 116, 32, 22),
            Rect::new(
                area.x + Fixed::from_int(12),
                area.y + Fixed::from_int((header.bar - 22) / 2),
                32,
                22,
            ),
            255,
        );
    }
}

// Keep the native buttons' input, focus, semantics and labels.
#[derive(Clone, Copy)]
pub(super) enum Part {
    Key,
    Drop,
    Swatch(usize),
    Panel,
    Settings,
    Speaker,
    Pause,
}

#[component]
pub(super) struct Finish {
    pub(super) part: Part,
}

#[view(component = Finish, name = "MarbleFinish", priority = 61)]
pub(super) fn finish_render(
    component: component!(),
    node: entity!(),
    buttons: query!(Button),
    art: res!(Artwork),
    paint: paint!(),
) {
    let rect = paint.rect();
    let pressed = matches!(paint.state(), WidgetState::Pressed);
    let depth = Fixed::from_int(i32::from(pressed));
    let mid = Point {
        x: rect.x + rect.w / 2,
        y: rect.y + rect.h / 2 + depth,
    };
    match component.part {
        Part::Key => {
            let Some(button) = buttons.get(node) else {
                return;
            };
            let color = if pressed {
                button.pressed_color
            } else {
                button.normal_color
            };
            if matches!(color, ThemedColor::Raw(CLEAR)) {
                return;
            }
            let src = match color {
                ThemedColor::Raw(ACTIVE) => 64,
                ThemedColor::Raw(CONTROL) => 0,
                _ => return,
            };
            let inset = Fixed::from_int(1) + depth;
            let dst = Rect::new(
                rect.x + depth,
                rect.y + inset + depth,
                rect.w - depth * 2,
                rect.h - inset * 2,
            );
            paint.blit_nine_slice(
                &art.controls,
                Some(Rect::new(src, 0, 64, 28)),
                dst,
                NineSlice::hv_px(14, 10),
                84,
            );
        }
        Part::Drop => {
            let width = rect.w.min(Fixed::from_int(96)) - depth * 4;
            let h = rect.h.min(Fixed::from_int(28)) - depth * 2;
            let dst = Rect::new(mid.x - width / 2, mid.y - h / 2, width, h);
            let transform = paint.transform();
            PlayPainter::new(paint, transform).fill(dst, ACTIVE, h / 2);
            paint.blit_nine_slice(
                &art.controls,
                Some(Rect::new(64, 0, 64, 28)),
                dst,
                NineSlice::hv_px(14, 10),
                if pressed { 235 } else { 74 },
            );
        }
        Part::Swatch(slot) => {
            let size = rect.w.min(rect.h) - Fixed::from_int(if pressed { 7 } else { 3 });
            paint.blit_subrect(
                &art.bumpers,
                face(slot, size.to_int()),
                square(mid, size / 2),
                255,
            );
        }
        Part::Panel => art.panel(paint, rect, 255),
        Part::Settings => {
            let margin = Fixed::from_int(super::layout::settings_inset(rect.w.round().to_int()));
            art.panel(
                paint,
                Rect::new(
                    rect.x + margin,
                    rect.y + Fixed::from_int(2),
                    rect.w - margin * 2,
                    rect.h - Fixed::from_int(4),
                ),
                185,
            );
        }
        Part::Pause | Part::Speaker => {
            let Some(button) = buttons.get(node) else {
                return;
            };
            let opacity = if pressed { 170 } else { 255 };
            let plain = matches!(button.normal_color, ThemedColor::Raw(CLEAR));
            let x = mid.x - Fixed::from_int(12);
            let y = mid.y - Fixed::from_int(9);
            if matches!(component.part, Part::Pause) {
                if plain {
                    paint.blit_subrect(
                        &art.controls,
                        Rect::new(128, 116, 16, 18),
                        Rect::new(x + Fixed::from_int(4), y, 16, 18),
                        opacity,
                    );
                }
                return;
            }
            let pending = matches!(button.normal_color, ThemedColor::Raw(PANEL));
            let width = if plain || pending { 13 } else { 24 };
            paint.blit_subrect(
                &art.controls,
                Rect::new(104, 116, width, 18),
                Rect::new(x, y, width, 18),
                opacity,
            );
            let transform = paint.transform();
            let mut painter = PlayPainter::new(paint, transform);
            let ink = TEXT.scale_alpha(opacity);
            if plain {
                // A separate cross leaves the speaker silhouette legible.
                for d in -3..=3 {
                    for dy in [d, -d] {
                        painter.fill(
                            Rect::new(
                                mid.x + Fixed::from_int(7 + d),
                                mid.y + Fixed::from_int(dy - 1),
                                2,
                                2,
                            ),
                            ink,
                            Fixed::ZERO,
                        );
                    }
                }
            } else if pending {
                for d in [3, 7, 11] {
                    painter.fill(
                        Rect::new(mid.x + Fixed::from_int(d), mid.y - Fixed::ONE, 2, 2),
                        ink,
                        Fixed::ONE,
                    );
                }
            }
        }
    }
}

// Allow a compact landscape display just below the single-row breakpoint.
const DOT_WIDTH: usize = 41 * 16 + 1;
static DOTS: [u8; DOT_WIDTH.div_ceil(2)] = {
    let mut data = [0; DOT_WIDTH.div_ceil(2)];
    let mut x = 0;
    while x < DOT_WIDTH {
        data[x / 2] = 0x10;
        x += 16;
    }
    data
};

pub(super) fn grid(p: &mut BoardPainter<'_, '_>, rows: Rows, field: Field) {
    static INK: [[u8; 4]; 16] = {
        let mut table = [[0; 4]; 16];
        table[1] = [40, 70, 160, 120];
        table
    };
    let w = (field.width - 46).clamp(1, DOT_WIDTH as i32);
    let texture = Texture::from_indexed(
        &DOTS,
        DOT_WIDTH as u16,
        1,
        IndexedFormat::I4,
        INK.as_flattened(),
    )
    .expect("edit grid")
    .with_transient(false);
    for y in (10..field.height - 4).step_by(16) {
        if rows.contains(y, y + 1) {
            p.sprite(&texture, Rect::new(0, 0, w, 1), Rect::new(23, y, w, 1));
        }
    }
}

// The six pad identifiers form a single 7 x 9 bitmap strike. An outline
// keeps them legible on white glass as well as on coloured glass.
pub(super) fn letter(p: &mut BoardPainter<'_, '_>, center: Point, letter: u8) {
    static INK: [u8; 16] = [0, 0, 0, 0, 0, 1, 12, 175, 255, 255, 255, 255, 0, 0, 0, 0];
    static GLYPHS: [[u8; 18]; 6] = {
        let glyphs = [
            [14, 17, 17, 31, 17, 17, 17],
            [30, 17, 17, 30, 17, 17, 30],
            [14, 17, 16, 16, 16, 17, 14],
            [30, 17, 17, 17, 17, 17, 30],
            [31, 16, 16, 30, 16, 16, 31],
            [31, 16, 16, 30, 16, 16, 16],
        ];
        let mut pixels = [[0; 18]; 6];
        let mut g = 0;
        while g < 6 {
            let mut y = 0;
            while y < 7 {
                let mut x = 0;
                while x < 5 {
                    if glyphs[g][y] & (16 >> x) != 0 {
                        let mut i = 0;
                        while i < 9 {
                            let px = x + i % 3;
                            let off = (y + i / 3) * 2 + px / 4;
                            let shift = 6 - (px % 4) * 2;
                            if i == 4 {
                                pixels[g][off] = (pixels[g][off] & !(3 << shift)) | (2 << shift);
                            } else if pixels[g][off] & (3 << shift) == 0 {
                                pixels[g][off] |= 1 << shift;
                            }
                            i += 1;
                        }
                    }
                    x += 1;
                }
                y += 1;
            }
            g += 1;
        }
        pixels
    };
    let tex = Texture::from_indexed(
        &GLYPHS[(letter - b'A') as usize],
        7,
        9,
        IndexedFormat::I2,
        &INK,
    )
    .expect("pad label")
    .with_transient(false);
    p.label(&tex, center);
}

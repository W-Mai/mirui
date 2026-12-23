use mirui::prelude::draw::*;
use mirui::prelude::*;
use mirui::render::FillRule;
use mirui::render::command::{DrawCommand, Paint};
use mirui::types::Transform;

const STAR_PATH: Path = path!(
    M 10 1 L 12 7 L 19 8 L 14 12 L 15 19 L 10 15 L 5 19 L 6 12 L 1 8 L 8 7 Z
);

#[model(export)]
pub struct VectorParityState {
    #[observe]
    pub phase: i32,
}

#[model]
impl VectorParityState {
    pub fn new() -> Self {
        Self { phase: 0 }
    }

    pub fn advance(&mut self, frame: i32) {
        self.phase = frame;
    }
}

#[mirui::component]
#[derive(Clone, Copy)]
pub struct ParityTile {
    pub index: i32,
    pub phase: i32,
}

impl Default for ParityTile {
    fn default() -> Self {
        Self { index: 0, phase: 0 }
    }
}

#[mirui::view(component = ParityTile, name = "ParityTile", priority = 60)]
pub fn parity_tile_render(tile: component!(), paint: paint!()) {
    let r = paint.rect();
    let shift = Fixed::from_int(((tile.phase + tile.index) % 5) - 2);
    let t = paint
        .transform()
        .compose(&Transform::translate(r.x + shift, r.y));
    let color = if tile.index % 3 == 0 {
        Color::rgb(111, 130, 255)
    } else if tile.index % 3 == 1 {
        Color::rgb(78, 205, 196)
    } else {
        Color::rgb(165, 138, 245)
    };
    let fill = Paint::Color(color);
    paint.draw(&DrawCommand::FillPath {
        path: &STAR_PATH,
        transform: t,
        paint: &fill,
        opa: 230,
        fill_rule: FillRule::NonZero,
    });
}

#[system(export)]
pub fn sync_tiles(state: model!(VectorParityState), tiles: query!(mut ParityTile)) {
    let phase = state.phase();
    for mut tile in tiles {
        tile.phase = phase;
    }
}

#[compose(export)]
pub fn panel(state: model!(VectorParityState)) -> Entity {
    ui! {
        Column (
            grow: 1.0,
            padding: 6,
            gap: 4,
            bg_color: Color::rgb(13, 15, 19)
        ) {
            Text (
                capacity: 32,
                font_size: 12,
                text_color: Color::rgb(236, 238, 242),
                ${ format_args!("VECTOR PARITY · F{:03}", state.phase()) }
            )
            Column (
                grow: 1.0,
                gap: 4,
                padding: 4,
                bg_color: Color::rgb(24, 27, 34),
                border_radius: 6
            ) {
                walk 0..4 with row {
                    Row (grow: 1.0, gap: 4, justify: JustifyContent::SpaceAround, align: AlignItems::Center) {
                        walk 0..4 with col {
                            View (width: 22, height: 22) [ParityTile {
                                index: (row * 4 + col) as i32,
                                phase: 0,
                            }]
                        }
                    }
                }
            }
        }
    }
}

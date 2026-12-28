use super::art::Artwork;
use super::layout::layout;
use super::painter::BoardPainter;
use super::style::{MUTED, TEXT, color, symmetric_padding};
use crate::gallery::play::marble::{MarbleModel, PALETTE, Page, THEMES};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::ui::widgets::ParagraphStyle;

fn is_list(viewport: (u16, u16)) -> bool {
    let layout = layout(viewport);
    layout.width < 450 || layout.page_height(Page::Scenes) < 228
}

fn card_style(viewport: (u16, u16)) -> StylePreset {
    let height = layout(viewport).page_height(Page::Scenes);
    if is_list(viewport) {
        let mut padding = symmetric_padding(0, 8);
        padding.left = Dimension::px(88);
        let height = (height - 2 * 8 - 2 * 6) / 3;
        style!(min_width: Dimension::FULL, height: height, padding: padding, gap: 4, justify: JustifyContent::Center)
    } else {
        let mut padding = symmetric_padding(0, 14);
        padding.right = Dimension::px(6);
        padding.bottom = Dimension::px(27);
        style!(min_width: 120, height: Dimension::FULL, padding: padding, gap: 14, justify: JustifyContent::FlexEnd)
    }
}

#[component]
struct MarbleSceneCard {
    model: model!(MarbleModel),
    index: usize,
}

#[view(component = MarbleSceneCard, name = "MarbleSceneCard", priority = 60)]
pub(super) fn scene_card_render(
    component: component!(),
    model: model!(component.model, watch(scene, viewport)),
    art: res!(Artwork),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let area = paint.rect();
    let index = component.index;
    let theme = THEMES[index];
    let row = is_list(model.viewport);
    let transform = paint.transform();
    art.panel(paint, area, 245);
    let mut p = BoardPainter::new(paint, transform);
    if index == model.scene {
        p.border(area, color(theme.accent), Fixed::ONE, Fixed::from_int(13));
    }
    let x = area.x.round().to_int();
    let y = area.y.round().to_int();
    let (left, top, w, h) = if row {
        (x + 8, y + 7, 73, area.h.round().to_int() - 14)
    } else {
        (
            x + 9,
            y + 9,
            area.w.round().to_int() - 18,
            area.h.round().to_int() - 87,
        )
    };
    art.sky(&mut p, index, Rect::new(left, top, w, h));
    let dy = if row { 4 } else { 12 };
    let r = if row { 9 } else { 17 };
    for dot in 0..3 {
        let delta = if dot == 1 { dy } else { -dy };
        let x = left + w / 2 + (dot - 1) * if row { 21 } else { 34 };
        let y = top + h / 2 + delta - if row { 0 } else { 5 };
        let center = Point::new(x, y);
        let r = Fixed::from_int(r);
        art.shadow(
            &mut p,
            Point {
                x: center.x,
                y: center.y + r / 4,
            },
            r * 3 / 2,
            170,
        );
        art.pad(
            &mut p,
            super::art::square(center, r),
            PALETTE[(index + dot as usize) % 5],
        );
    }
    if !row {
        p.fill(
            Rect::new(x + 14, y + area.h.round().to_int() - 50, 24, 2),
            color(theme.accent),
            Fixed::ONE,
        );
    }
}

#[compose]
fn scene_card(model: model!(MarbleModel), index: usize) -> Entity {
    let (id, name, detail) = CARD_IDS[index];
    ui! {
        Column (
            id: id,
            grow: 1,
            style: ${ card_style(model.viewport()) }
        ) [
            TouchAction::None,
            MarbleSceneCard {
                model: model.clone(),
                index,
            },
        ] {
            Text (
                THEMES[index].name,
                id: name,
                width: Dimension::FULL,
                height: 14,
                font_size: 12,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                THEMES[index].subtitle,
                id: detail,
                width: Dimension::FULL,
                height: 13,
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
        } on Tap { model.reset_scene(index); }
    }
}

const CARD_IDS: [(&str, &str, &str); THEMES.len()] = [
    (
        "marble_scene_card_0",
        "marble_scene_0_name",
        "marble_scene_0_sub",
    ),
    (
        "marble_scene_card_1",
        "marble_scene_1_name",
        "marble_scene_1_sub",
    ),
    (
        "marble_scene_card_2",
        "marble_scene_2_name",
        "marble_scene_2_sub",
    ),
];

#[compose]
pub(super) fn marble_scenes_page(model: model!(MarbleModel)) -> Entity {
    ui! {
        Row (
            id: "marble_scene_board",
            frame: Dimension::FULL,
            wrap: FlexWrap::Wrap,
            row_gap: 6,
            column_gap: 12,
            style: ${
                let padding = if is_list(model.viewport()) {
                    symmetric_padding(8, 8)
                } else {
                    symmetric_padding(24, 18)
                };
                style!(padding : padding)
            },
            clip_children: true
        ) {
            walk 0..THEMES.len() with index {
                scene_card (model, index)
            }
        }
    }
}

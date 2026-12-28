use super::layout::layout;
use super::painter::BoardPainter;
use super::style::{INK, MUTED, PANEL, TEXT, TRACK, color, mix};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::marble::{MarbleModel, PALETTE, Page, THEMES};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::ui::widgets::ParagraphStyle;

struct Card {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    row: bool,
}

impl Card {
    fn style(&self) -> StylePreset {
        let padding = Padding {
            left: Dimension::px(if self.row { 88 } else { 14 }),
            top: Dimension::px(self.text_top()),
            right: Dimension::px(6),
            bottom: Dimension::ZERO,
        };
        let gap = if self.row { 4 } else { 14 };
        style!(
            left: self.x,
            top: self.y,
            frame: (self.width, self.height),
            padding: padding,
            gap: gap
        )
    }

    fn text_top(&self) -> i32 {
        if self.row {
            self.height / 2 - 17
        } else {
            self.height - 68
        }
    }
}

fn card(viewport: (u16, u16), index: usize) -> Card {
    let l = layout(viewport);
    let h = l.page_height(Page::Scenes);
    if l.width < 450 || h < 228 {
        let height = (h - 28) / 3;
        Card {
            x: 8,
            y: 8 + index as i32 * (height + 6),
            width: l.width - 16,
            height,
            row: true,
        }
    } else {
        let width = (l.width - 60) / 3;
        Card {
            x: 18 + index as i32 * (width + 11),
            y: 24,
            width,
            height: h - 48,
            row: false,
        }
    }
}

#[crate::component]
struct MarbleSceneBoard {
    model: model!(MarbleModel),
}

#[crate::view(component = MarbleSceneBoard,name = "MarbleSceneBoard",priority = 60)]
pub(super) fn scene_board_render(
    model: model!(component.model, watch(scene, viewport)),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let l = layout(model.viewport);
    let height = l.page_height(Page::Scenes);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), l.width, height);
    let mut p = BoardPainter::new(paint, transform);
    p.fill(Rect::new(0, 0, l.width, height), INK, Fixed::ZERO);
    for (index, theme) in THEMES.into_iter().enumerate() {
        let c = card(model.viewport, index);
        let area = Rect::new(c.x, c.y, c.width, c.height);
        p.fill(area, PANEL, Fixed::from_int(3));
        p.border(
            area,
            if index == model.scene {
                color(theme.accent)
            } else {
                TRACK
            },
            Fixed::ONE,
            Fixed::from_int(3),
        );
        let (left, top, w, h) = if c.row {
            (c.x + 5, c.y + 5, 73, c.height - 10)
        } else {
            (c.x + 10, c.y + 10, c.width - 20, c.height - 88)
        };
        p.fill(Rect::new(left, top, w, h), color(theme.bg), Fixed::ZERO);
        let dy = if c.row { 5 } else { 17 };
        for dot in 0..3 {
            let delta = if dot == 1 { dy } else { -dy };
            let x = left + w / 2 + (dot - 1) * if c.row { 19 } else { 33 };
            let y = top + h / 2 + delta - if c.row { 0 } else { 5 };
            super::art::pad(
                &mut p,
                Point::new(x, y),
                Fixed::from_int(13),
                PALETTE[(index + dot as usize) % 5],
            );
        }
        if !c.row {
            p.fill(
                Rect::new(left + 12, top + h - 13, w - 24, 2),
                mix(theme.bg, theme.accent, Fixed::from_ratio(30, 100)),
                Fixed::ZERO,
            );
            p.fill(
                Rect::new(c.x + 14, c.y + c.text_top() + 18, 24, 2),
                color(theme.accent),
                Fixed::ONE,
            );
        }
    }
}

#[compose]
fn scene_card(
    model: model!(MarbleModel),
    index: usize,
    id: &'static str,
    name: &'static str,
    detail: &'static str,
) -> Entity {
    ui! {
        Column (
            id: id,
            style: ${ card(model.viewport(), index).style() }
        ) [
            TouchAction::None,
        ] {
            Text (
                THEMES[index].name,
                id: name,
                width: Dimension::FULL,
                height: 14,
                font_size: 10,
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

#[compose]
pub(super) fn marble_scenes_page(model: model!(MarbleModel)) -> Entity {
    ui! {
        View (
            id: "marble_scene_board",
            frame: Dimension::FULL,
            clip_children: true
        ) [
            MarbleSceneBoard {
                model: model.clone(),
            },
        ] {
            scene_card (
                model,
                0,
                "marble_scene_card_0",
                "marble_scene_0_name",
                "marble_scene_0_sub"
            )
            scene_card (
                model,
                1,
                "marble_scene_card_1",
                "marble_scene_1_name",
                "marble_scene_1_sub"
            )
            scene_card (
                model,
                2,
                "marble_scene_card_2",
                "marble_scene_2_name",
                "marble_scene_2_sub"
            )
        }
    }
}

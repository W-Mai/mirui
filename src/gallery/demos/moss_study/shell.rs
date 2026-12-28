use super::input::{
    keyboard, moss_tick_system, surface_drag_end, surface_drag_move, surface_drag_start,
    surface_tap,
};
use super::motion::{Bloom, grow};
#[cfg(feature = "persistence")]
use super::persistence::install_persistence;
use super::render::{
    Face, GardenKey, SEED_CARD_LEFT, SEED_CARD_TOP, key_render, modal_frame, modal_render,
    surface_render,
};
use super::state::{MossModalSurface, MossSurface};
use super::style::{ACTIVE, MUTED, TEXT};
use crate::core::i18n::{Locale, locale};
use crate::gallery::play::art::{Backdrop, CLEAR, Keycap, Tiles, cap_render};
use crate::gallery::play::font::{GameFontPlugin, TITLE_FACE};
use crate::gallery::play::moss::{MossModal, MossModel, MossTool};
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::tr;
use crate::ui::ComputedRect;
use crate::ui::widgets::{ButtonSize, ParagraphStyle, Text};
use core::fmt;

/// The glider tool shows the way its next glider will fly.
const GLIDER_ARROWS: [&str; 4] = ["↘", "↙", "↖", "↗"];

fn glider_arrow(rotation: u8) -> &'static str {
    GLIDER_ARROWS[usize::from(rotation % 4)]
}

struct Generation(u32);

impl fmt::Display for Generation {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match locale() {
            Locale::ZhCn => write!(out, "第 {:03} 代", self.0),
            _ => write!(out, "Gen {:03}", self.0),
        }
    }
}

struct LiveCount(u16);

impl fmt::Display for LiveCount {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match locale() {
            Locale::ZhCn => write!(out, "存活 {}", self.0),
            _ => write!(out, "{} live", self.0),
        }
    }
}

/// Generations a second.
struct Rate(u8);

impl fmt::Display for Rate {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match locale() {
            Locale::ZhCn => write!(out, "{}代/秒", self.0),
            _ => write!(out, "{}/s", self.0),
        }
    }
}

enum ModalSubtitle {
    Hidden,
    Seeds,
    Clear(u16),
}

impl fmt::Display for ModalSubtitle {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self, locale()) {
            (Self::Hidden, _) => Ok(()),
            (Self::Seeds, _) => write!(
                out,
                "{}",
                tr!(
                    en: "Plant this generation. Undo restores your garden.",
                    zh: "点卡片从这一代开始，撤销可回到原花园。"
                )
            ),
            (Self::Clear(live), Locale::ZhCn) => {
                write!(out, "{live} 个活细胞会被清除，代数归零。")
            }
            (Self::Clear(live), _) => {
                write!(out, "Clear {live} cells and reset the count?")
            }
        }
    }
}

fn modal_top(modal: MossModal) -> i32 {
    modal_frame(modal).y.to_int()
}

#[compose]
fn compose_header(model: model!(MossModel)) -> Entity {
    ui! {
        Text (
            tr!(en : "MOSS STUDY", zh : "微型生态瓶"),
            id: "moss_title",
            left: 4,
            top: 2,
            frame: (90, 28),
            font: TITLE_FACE,
            font_size: if locale() == Locale::ZhCn { 14 } else { 10 },
            text_color: TEXT,
            paragraph: ParagraphStyle::label()
        ) [
            Keycap(10),
        ]
    };
    ui! {
        Text (
            text: ${ Generation(model.generation()) },
            capacity: 20,
            id: "moss_generation",
            left: 97,
            top: 2,
            frame: (54, 28),
            font_size: 10,
            text_color: ACTIVE,
            paragraph: ParagraphStyle::label()
        ) [
            Keycap(10),
        ]
    };
    ui! {
        Text (
            text: ${ LiveCount(model.live_count()) },
            capacity: 16,
            id: "moss_live",
            left: 154,
            top: 2,
            frame: (45, 28),
            font_size: 10,
            text_color: TEXT,
            paragraph: ParagraphStyle::label()
        ) [
            Keycap(10),
        ]
    };
    ui! {
        Button (
            "",
            id: "moss_tool_plant",
            left: 202,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: TEXT
        ) [
            GardenKey {
                model: model.clone(),
                face: Face::Tool(MossTool::Plant),
            },
        ] on Tap { model.set_tool(MossTool::Plant); }
    };
    ui! {
        Button (
            "",
            id: "moss_tool_erase",
            left: 233,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 14,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: TEXT
        ) [
            GardenKey {
                model: model.clone(),
                face: Face::Tool(MossTool::Erase),
            },
        ] on Tap { model.set_tool(MossTool::Erase); }
    };
    ui! {
        Button (
            text: ${ glider_arrow(model.rotation()) },
            capacity: 4,
            id: "moss_tool_glider",
            left: 264,
            top: 2,
            frame: (38, 28),
            padding: Padding {
                left: Dimension::px(18),
                right: Dimension::px(1),
                ..Padding::default()
            },
            size: ButtonSize::Compact,
            font_size: 14,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: TEXT
        ) [
            GardenKey {
                model: model.clone(),
                face: Face::Tool(MossTool::Glider),
            },
        ] on Tap { model.pick_glider(); }
    };
    ui! {
        Button (
            text: ${ if model.running() { "Ⅱ" } else { "▶" } },
            capacity: 4,
            id: "moss_run",
            left: 305,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 16,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: TEXT,
            border_radius: 6
        ) [
            Keycap(11),
        ] on Tap { model.toggle_running(); }
    };
    ui! {
        Button (
            "+1",
            id: "moss_step",
            left: 336,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 14,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            pressed_text_color: ACTIVE,
            text_color: TEXT,
            border_radius: 7
        ) [
            Keycap(10),
        ] on Tap { model.step(); }
    };
    ui! {
        Button (
            text: ${ Rate(model.rate()) },
            capacity: 16,
            id: "moss_rate",
            left: 367,
            top: 2,
            frame: (44, 28),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            pressed_text_color: ACTIVE,
            text_color: TEXT,
            border_radius: 7
        ) [
            Keycap(10),
        ] on Tap { model.cycle_rate(); }
    };
    ui! {
        Button (
            "↺",
            id: "moss_undo",
            left: 414,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 20,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ if model.can_undo() { TEXT } else { Color::rgb(94, 119, 105) } },
            border_radius: 7
        ) [
            Keycap(10),
        ] on Tap { model.undo(); }
    };
    ui! {
        Button (
            "☰",
            id: "moss_menu",
            left: 445,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 20,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            pressed_text_color: ACTIVE,
            text_color: TEXT,
            border_radius: 7
        ) [
            Keycap(10),
        ] on Tap { model.open_seeds(); }
    }
}

#[compose]
fn compose_seeds(model: model!(MossModel)) -> Entity {
    let seed_card = style!(
    top: SEED_CARD_TOP,
    frame: (134, 91),
    border_radius: 7,
    normal_color: Color::rgba(0, 0, 0, 0),
    pressed_color: Color::rgba(208, 236, 157, 40)
    );
    let seed_button = style!(
    top: SEED_CARD_TOP + 93,
    frame: (134, 32),
    font_size: 12,
    border_radius: 7,
    normal_color:CLEAR, pressed_color:CLEAR, text_color:TEXT, pressed_text_color: ACTIVE
    );
    ui! {
        View (
            id: "moss_seeds",
            left: 0,
            top: 0,
            frame: (480, 320),
            visible: ${ model.modal() == MossModal::Seeds }
        ) {
            Button (
                "←",
                id: "moss_earlier",
                left: 242,
                top: 23,
                frame: (34, 29),
                font_size: 14,
                size: ButtonSize::Compact,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: TEXT
            ) [
                Keycap(10),
            ] on Tap { model.turn_preview(false); }
            Text (
                text: ${ Generation(u32::from(model.preview())) },
                capacity: 20,
                left: 275,
                top: 24,
                frame: (78, 25),
                id: "moss_preview_generation",
                font_size: 12,
                text_color: ACTIVE,
                paragraph: ParagraphStyle::label()
            )
            Button (
                "→",
                id: "moss_later",
                left: 354,
                top: 23,
                frame: (34, 29),
                font_size: 14,
                size: ButtonSize::Compact,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: TEXT
            ) [
                Keycap(10),
            ] on Tap { model.turn_preview(true); }
            Button (
                "",
                id: "moss_seed_card_0",
                style: seed_card.clone(),
                left: SEED_CARD_LEFT[0],
                size: ButtonSize::Custom
            ) on Tap { model.load_seed(0); }
            Button (
                "",
                id: "moss_seed_card_1",
                style: seed_card.clone(),
                left: SEED_CARD_LEFT[1],
                size: ButtonSize::Custom
            ) on Tap { model.load_seed(1); }
            Button (
                "",
                id: "moss_seed_card_2",
                style: seed_card,
                left: SEED_CARD_LEFT[2],
                size: ButtonSize::Custom
            ) on Tap { model.load_seed(2); }
            Button (
                id: "moss_seed_0",
                text: tr!(en : "Drifting garden", zh : "漂流花园"),
                style: seed_button.clone(),
                left: SEED_CARD_LEFT[0],
                size: ButtonSize::Compact
            ) [
                GardenKey {
                    model: model.clone(),
                    face: Face::Seed(0),
                },
            ] on Tap { model.load_seed(0); }
            Button (
                id: "moss_seed_1",
                text: tr!(en : "Twin pulse", zh : "双生脉冲"),
                style: seed_button.clone(),
                left: SEED_CARD_LEFT[1],
                size: ButtonSize::Compact
            ) [
                GardenKey {
                    model: model.clone(),
                    face: Face::Seed(1),
                },
            ] on Tap { model.load_seed(1); }
            Button (
                id: "moss_seed_2",
                text: tr!(en : "Random garden", zh : "随机花园"),
                style: seed_button,
                left: SEED_CARD_LEFT[2],
                size: ButtonSize::Compact
            ) [
                GardenKey {
                    model: model.clone(),
                    face: Face::Seed(2),
                },
            ] on Tap { model.load_seed(2); }
            Text (
                tr!(
                    en : "B3/S23   Three neighbours start a shoot. Two or three keep it alive.", zh :
                    "B3/S23   空格有三个邻居就长出，有两三个邻居的细胞存活。"
                ),
                left: 97,
                top: 214,
                frame: (353, 17),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                tr!(
                    en : "Space run · N step · Z undo · 1 2 3 tools\nR turn glider · Esc seeds",
                    zh :
                    "空格 运行 · N 单步 · Z 撤销 · 1 2 3 工具\nR 转滑翔机 · Esc 种子"
                ),
                left: 165,
                top: 248,
                frame: (242, 38),
                line_height: 17,
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Button (
                id: "moss_clear",
                left: 34,
                top: 249,
                frame: (117, 35),
                size: ButtonSize::Compact,
                font_size: 12,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: Color::rgb(150, 52, 38),
                border_radius: 7
            ) [
                Text::label(tr!(en : "Clear the garden", zh : "清空花园")),
                Keycap(10),
            ] on Tap { model.open_clear(); }
        }
    }
}

#[compose]
fn compose_clear(model: model!(MossModel)) -> Entity {
    ui! {
        View (
            id: "moss_clear_panel",
            left: 0,
            top: 0,
            frame: (480, 320),
            visible: ${ model.modal() == MossModal::Clear }
        ) {
            Button (
                id: "moss_clear_confirm",
                left: 238,
                top: 137,
                frame: (169, 40),
                size: ButtonSize::Compact,
                font_size: 14,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: Color::rgb(150, 52, 38),
                border_radius: 7
            ) [
                Text::label(tr!(en : "Clear", zh : "清空")),
                Keycap(10),
            ] on Tap { model.confirm_clear(); }
            Button (
                id: "moss_clear_cancel",
                left: 238,
                top: 185,
                frame: (169, 38),
                size: ButtonSize::Compact,
                font_size: 14,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: TEXT,
                border_radius: 7
            ) [
                Text::label(tr!(en : "Cancel", zh : "取消")),
                Keycap(11),
            ] on Tap { model.close_modal(); }
            Text (
                tr!(en : "You can undo this", zh : "可撤销"),
                id: "moss_clear_badge",
                left: 249,
                top: 227,
                frame: (138, 16),
                font_size: 10,
                text_color: ACTIVE,
                paragraph: ParagraphStyle::label()
            )
        }
    }
}

#[compose]
fn compose_modal(model: model!(MossModel)) -> Entity {
    ui! {
        View (
            id: "moss_modal",
            left: 0,
            top: 0,
            frame: (480, 320),
            clip_children: true,
            visible: ${ model.modal() != MossModal::None }
        ) [
            MossModalSurface {
                model: model.clone(),
            },
            TouchAction::None,
        ] {
            Text (
                text: ${
                    if model.modal() == MossModal::Seeds {
                        tr!(en : "Seeds", zh : "选一个种子")
                    } else {
                        tr!(en : "Clear the garden?", zh : "清空花园？")
                    }
                },
                capacity: 27,
                id: "moss_modal_title",
                left: ${ if model.modal() == MossModal::Seeds { 115 } else { 142 } },
                top: ${ modal_top(model.modal()) + 11 },
                width: ${ if model.modal() == MossModal::Seeds { 132 } else { 268 } },
                height: 24,
                font_size: 16,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${
                    match model.modal() {
                        MossModal::None => ModalSubtitle::Hidden,
                        MossModal::Seeds => ModalSubtitle::Seeds,
                        MossModal::Clear => ModalSubtitle::Clear(model.live_count()),
                    }
                },
                capacity: 64,
                id: "moss_modal_subtitle",
                left: ${ if model.modal() == MossModal::Seeds { 115 } else { 142 } },
                top: ${ modal_top(model.modal()) + 39 },
                frame: (290, 17),
                font_size: 11,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Button (
                "×",
                id: "moss_modal_close",
                left: ${ if model.modal() == MossModal::Seeds { 417 } else { 391 } },
                top: ${ modal_top(model.modal()) + 12 },
                frame: 32,
                size: ButtonSize::Compact,
                font_size: 16,
                normal_color: CLEAR,
                pressed_color: CLEAR,
                text_color: TEXT,
                border_radius: 6
            ) [
                Keycap(10),
            ] on Tap { model.close_modal(); }
            compose_seeds (model)
            compose_clear (model)
        } on Tap { }
    }
}

#[compose]
pub(super) fn build_widgets(model: model!(MossModel)) {
    ui! {
        View (id: "moss_surface", frame: (480, 320), clip_children: true) [
            MossSurface {
                model: model.clone(),
            },
            TouchAction::None,
        ] {
            View (
                id: "moss_page",
                left: 0,
                top: 0,
                frame: (480, 320),
                visible: ${ model.modal() == MossModal::None }
            ) {
                compose_header (model)
            }
            compose_modal (model)
        }
            on Tap(|event: event!(Tap), rows: query!(MossSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_tap(surface, rect, event.x, event.y)
            })
            on DragStart(|event: event!(DragStart), rows: query!(MossSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_drag_start(surface, rect, event.x, event.y)
            })
            on DragMove(|event: event!(DragMove), rows: query!(MossSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_drag_move(surface, rect, event.x, event.y)
            })
            on DragEnd(|event: event!(DragEnd), rows: query!(MossSurface), rects: query!(ComputedRect)| {
                let Some(surface) = rows.get(event.target) else {
                    return false;
                };
                if let Some(rect) = rects.get(event.target) {
                    surface_drag_move(surface, rect.0, event.x, event.y);
                }
                surface_drag_end(surface, false)
            })
            on DragCancel(|event: event!(DragCancel), rows: query!(MossSurface)| {
                let Some(surface) = rows.get(event.target) else {
                    return false;
                };
                surface_drag_end(surface, true)
            })
    };
}

pub(super) fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.add_plugin(GameFontPlugin);
    app.add_resource(super::render::Herbarium::open());
    app.add_resource(Backdrop::open(include_bytes!("../assets/play/rain.mirx")));
    app.add_resource(super::render::Buds(Tiles::open(
        include_bytes!("../assets/play/sprout.mirx"),
        24,
    )));
    app.add_resource(Tiles::open(
        include_bytes!("../assets/play/garden.mirx"),
        22,
    ));
    app.with_widget(cap_render::view())
        .with_widget(key_render::view());
    #[cfg(feature = "persistence")]
    install_persistence(app);
    app.with_widget(surface_render::view())
        .with_widget(modal_render::view());
    let model = app.add_model(MossModel::default()).finish();
    app.on_event(Key::EVENT, keyboard::callback(model.clone()));
    app.add_system(moss_tick_system::system(model.clone()));
    app.add_resource(crate::core::model::ModelHandle::read(&model, Bloom::loaded));
    app.add_system(grow::system());
    app.compose(parent, build_widgets(model));
}

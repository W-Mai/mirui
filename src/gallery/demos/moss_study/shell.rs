use super::input::{
    keyboard, moss_tick_system, surface_drag_end, surface_drag_move, surface_drag_start,
    surface_tap,
};
use super::motion::{Bloom, grow};
#[cfg(feature = "persistence")]
use super::persistence::install_persistence;
use super::render::{SEED_CARD_LEFT, SEED_CARD_TOP, modal_frame, modal_render, surface_render};
use super::state::{MossModalSurface, MossSurface};
use super::style::{ACTIVE, BACKGROUND, CONTROL, MUTED, TEXT};
use crate::core::i18n::{Locale, locale};
use crate::gallery::play::art::{Backdrop, CLEAR, Keycap, Tiles, cap_render};
use crate::gallery::play::art::{Emblem, emblem_render};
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
                    en: "Loads paused. Undo takes it back.",
                    zh: "载入后先暂停，可以撤销。"
                )
            ),
            (Self::Clear(live), Locale::ZhCn) => {
                write!(out, "{live} 个活细胞会被清除，代数归零。")
            }
            (Self::Clear(live), _) => write!(out, "{live} live cells go; generation back to 0."),
        }
    }
}

fn control_color(active: bool, enabled: bool) -> Color {
    if active {
        ACTIVE
    } else if enabled {
        CONTROL
    } else {
        Color::rgb(195, 216, 212)
    }
}

fn control_text_color(active: bool, enabled: bool) -> Color {
    if active {
        BACKGROUND
    } else if enabled {
        TEXT
    } else {
        Color::rgb(92, 119, 111)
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
            normal_color: CONTROL,
            pressed_color: CONTROL,
            text_color: TEXT,
            outline_color: Color::rgb(160, 254, 81),
            outline_width: ${ if model.tool() == MossTool::Plant { 2 } else { 0 } },
            border_radius: 6
        ) [
            Keycap(10),
            Emblem(9, 5),
        ] on Tap { model.set_tool(MossTool::Plant); }
    };
    ui! {
        Button (
            "○",
            id: "moss_tool_erase",
            left: 233,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 20,
            normal_color: CLEAR,
            pressed_color: CONTROL,
            text_color: TEXT,
            outline_color: Color::rgb(160, 254, 81),
            outline_width: ${ if model.tool() == MossTool::Erase { 2 } else { 0 } },
            border_radius: 6
        ) [
            Keycap(10),
        ] on Tap { model.set_tool(MossTool::Erase); }
    };
    ui! {
        Button (
            text: ${ glider_arrow(model.rotation()) },
            capacity: 4,
            id: "moss_tool_glider",
            left: 264,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 20,
            normal_color: CLEAR,
            pressed_color: CONTROL,
            text_color: TEXT,
            outline_color: Color::rgb(160, 254, 81),
            outline_width: ${ if model.tool() == MossTool::Glider { 2 } else { 0 } },
            border_radius: 6
        ) [
            Keycap(10),
        ] on Tap { model.pick_glider(); }
    };
    ui! {
        Button (
            text: ${ if model.running() { "Ⅱ" } else { "▶" } },
            capacity: 4,
            id: "moss_run",
            left: 298,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 20,
            normal_color: CLEAR,
            pressed_color: CONTROL,
            text_color: TEXT,
            outline_color: Color::rgb(160, 254, 81),
            outline_width: ${ if model.running() { 2 } else { 0 } },
            border_radius: 6
        ) [
            Keycap(11),
        ] on Tap { model.toggle_running(); }
    };
    ui! {
        Button (
            "+1",
            id: "moss_step",
            left: 329,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: CONTROL,
            pressed_text_color: BACKGROUND,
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
            left: 360,
            top: 2,
            frame: (44, 28),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: CONTROL,
            pressed_text_color: BACKGROUND,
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
            left: 410,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 20,
            normal_color: CLEAR,
            pressed_color: CONTROL,
            text_color: ${ control_text_color(false, model.can_undo()) },
            border_radius: 7
        ) [
            Keycap(10),
        ] on Tap { model.undo(); }
    };
    ui! {
        Button (
            "☰",
            id: "moss_menu",
            left: 441,
            top: 2,
            frame: 28,
            size: ButtonSize::Compact,
            font_size: 20,
            normal_color: CLEAR,
            pressed_color: CONTROL,
            pressed_text_color: BACKGROUND,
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
    frame: (135, 96),
    border_radius: 7,
    normal_color: Color::rgba(0, 0, 0, 0),
    pressed_color: Color::rgba(208, 236, 157, 40)
    );
    let seed_button = style!(
    top: SEED_CARD_TOP + 102,
    frame: (135, 28),
    font_size: 10,
    border_radius: 7,
    pressed_color: ACTIVE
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
                size: ButtonSize::Compact,
                normal_color: ${ control_color(model.seed_id() == 0, true) },
                text_color: ${ control_text_color(model.seed_id() == 0, true) }
            ) on Tap { model.load_seed(0); }
            Button (
                id: "moss_seed_1",
                text: tr!(en : "Twin pulse", zh : "双生脉冲"),
                style: seed_button.clone(),
                left: SEED_CARD_LEFT[1],
                size: ButtonSize::Compact,
                normal_color: ${ control_color(model.seed_id() == 1, true) },
                text_color: ${ control_text_color(model.seed_id() == 1, true) }
            ) on Tap { model.load_seed(1); }
            Button (
                id: "moss_seed_2",
                text: tr!(en : "Random garden", zh : "随机花园"),
                style: seed_button,
                left: SEED_CARD_LEFT[2],
                size: ButtonSize::Compact,
                normal_color: ${ control_color(model.seed_id() == 2, true) },
                text_color: ${ control_text_color(model.seed_id() == 2, true) }
            ) on Tap { model.load_seed(2); }
            Text (
                tr!(
                    en :
                    "B3/S23: an empty cell with 3 neighbours grows; a cell with 2 or 3 lives on.", zh
                    :
                    "B3/S23：空格有三个邻居就长出，有两三个邻居的细胞存活。"
                ),
                left: 29,
                top: 226,
                frame: (420, 14),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                tr!(
                    en :
                    "Keys: Space run · N step · Z undo · 1 2 3 tools · R turn glider · Esc seeds",
                    zh :
                    "按键：空格 运行 · N 单步 · Z 撤销 · 1 2 3 工具 · R 转滑翔机 · Esc 种子"
                ),
                left: 29,
                top: 244,
                frame: (420, 14),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Button (
                id: "moss_clear",
                left: 29,
                top: 266,
                frame: (140, 26),
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: CONTROL,
                pressed_color: ACTIVE,
                pressed_text_color: BACKGROUND,
                text_color: TEXT,
                border_radius: 7
            ) [
                Text::label(tr!(en : "Clear the garden", zh : "清空花园")),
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
                left: 171,
                top: 140,
                frame: (257, 32),
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: ACTIVE,
                pressed_color: ACTIVE,
                text_color: BACKGROUND,
                border_radius: 7
            ) [
                Text::label(tr!(en : "Clear", zh : "清空")),
            ] on Tap { model.confirm_clear(); }
            Button (
                id: "moss_clear_cancel",
                left: 171,
                top: 180,
                frame: (257, 28),
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: CONTROL,
                pressed_color: ACTIVE,
                pressed_text_color: BACKGROUND,
                text_color: TEXT,
                border_radius: 7
            ) [
                Text::label(tr!(en : "Cancel", zh : "取消")),
            ] on Tap { model.close_modal(); }
            Text (
                tr!(en : "Undo works", zh : "可撤销"),
                id: "moss_clear_badge",
                left: 59,
                top: 209,
                frame: (80, 16),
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
                left: 29,
                top: ${ modal_top(model.modal()) + 10 },
                frame: (390, 22),
                font_size: 10,
                text_color: ACTIVE,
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
                left: 29,
                top: ${ modal_top(model.modal()) + 30 },
                frame: (410, 15),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Button (
                "×",
                id: "moss_modal_close",
                left: 428,
                top: ${ modal_top(model.modal()) + 8 },
                frame: 24,
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: CONTROL,
                pressed_color: ACTIVE,
                pressed_text_color: BACKGROUND,
                text_color: TEXT,
                border_radius: 6
            ) on Tap { model.close_modal(); }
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
            on DragEnd(|event: event!(DragEnd), rows: query!(MossSurface)| {
                let Some(surface) = rows.get(event.target) else {
                    return false;
                };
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
        .with_widget(emblem_render::view());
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

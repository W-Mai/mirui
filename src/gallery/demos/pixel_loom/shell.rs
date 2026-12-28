use super::input::{
    keyboard, pixel_tick_system, surface_drag_end, surface_drag_move, surface_drag_start,
    surface_tap,
};
use super::motion::{Stitches, sew};
#[cfg(feature = "persistence")]
use super::persistence::install_persistence;
use super::render::{
    COLUMN_LEFT, COLUMN_WIDTH, FRAMES_TOP, PREVIEW, Swatch, THUMB_HEIGHT, THUMB_STEP, THUMB_WIDTH,
    modal_render, preview_render, surface_render, tool_render,
};
use super::state::{PixelModalSurface, PixelPreview, PixelSurface, ToolAction, ToolKey};
use super::style::{ACTIVE, BACKGROUND, BOARD, CONTROL, MUTED, TEMPLATE_NAMES, TEXT};
use crate::core::i18n::{Locale, locale};
use crate::gallery::play::art::{Backdrop, CLEAR, Keycap, PanelArt, Tiles, cap_render};
use crate::gallery::play::font::{GameFontPlugin, TITLE_FACE};
use crate::gallery::play::pixel::{
    COLOR_COUNT, PixelClipboardStatus, PixelModal, PixelModel, PixelTool, TEMPLATE_COUNT,
};
use crate::input::event::focus::Focusable;
use crate::input::event::scroll::TouchAction;
use crate::prelude::*;
use crate::tr;
use crate::ui::ComputedRect;
use crate::ui::clipboard::{ClipboardFinished, ClipboardOutcome};
use crate::ui::widgets::{ButtonSize, ParagraphStyle};
use core::fmt;

/// The title row's right side: the last clipboard result until the next
/// edit, otherwise the frame being edited or the playback speed.
struct FrameStatus {
    clipboard: PixelClipboardStatus,
    frame: u8,
    fps: u8,
    playing: bool,
}

impl fmt::Display for FrameStatus {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.clipboard != PixelClipboardStatus::Ready {
            return out.write_str(self.clipboard.label().get());
        }
        match (self.playing, locale() == Locale::ZhCn) {
            (true, true) => write!(out, "▶ {} 帧/秒", self.fps),
            (true, false) => write!(out, "▶ {} FPS", self.fps),
            (false, true) => write!(out, "第 {}/4 帧", self.frame + 1),
            (false, false) => write!(out, "FRAME {}/4", self.frame + 1),
        }
    }
}

fn control_text_color(active: bool, enabled: bool) -> Color {
    if active {
        BACKGROUND
    } else if enabled {
        TEXT
    } else {
        Color::rgb(136, 106, 105)
    }
}

#[compose]
fn compose_header(model: model!(PixelModel)) -> Entity {
    ui! {
        Text (
            tr!(en : "PIXEL LOOM", zh : "像素织机"),
            left: 0,
            top: 4,
            frame: (82, 22),
            font: TITLE_FACE,
            font_size: if locale() == Locale::ZhCn { 14 } else { 12 },
            text_color: TEXT,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Text (
            text: ${
                FrameStatus {
                    clipboard: model.clipboard_status(),
                    frame: model.frame(),
                    fps: model.fps(),
                    playing: model.playing(),
                }
            },
            capacity: 32,
            id: "pixel_frame_status",
            left: 79,
            top: 8,
            frame: (77, 16),
            font_size: 10,
            text_color: ${ if model.clipboard_status() == PixelClipboardStatus::Ready { MUTED } else { ACTIVE } },
            paragraph: ParagraphStyle::label_end()
        )
    }
}

#[compose]
fn compose_preview(model: model!(PixelModel)) -> Entity {
    ui! {
        View (
            id: "pixel_preview",
            left: PREVIEW.0,
            top: PREVIEW.1,
            frame: (PREVIEW.2, PREVIEW.3)
        ) [
            PixelPreview {
                model: model.clone(),
            },
        ]
    };
    ui! {
        Text (
            text: ${ TEMPLATE_NAMES[model.template_id() as usize] },
            capacity: 20,
            id: "pixel_template_name",
            left: 74,
            top: 25,
            frame: (78, 13),
            font_size: 10,
            text_color: TEXT,
            paragraph: ParagraphStyle::label_start()
        )
    };
    ui! {
        Button (
            text: ${
                if model.playing() {
                    tr!(en : "Ⅱ PAUSE", zh : "Ⅱ 暂停")
                } else {
                    tr!(en : "▶ PLAY", zh : "▶ 播放")
                }
            },
            capacity: 20,
            id: "pixel_play",
            left: 74,
            top: 39,
            frame: (78, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            text_color: BACKGROUND,
            border_radius: 6
        ) [
            Keycap(25),
        ] on Tap { model.toggle_playback(); }
    };
    ui! {
        Button (
            text: ${ format_args!("{} {} ↻", model.fps(), tr!(en : "FPS", zh : "帧/秒")) },
            capacity: 20,
            id: "pixel_fps",
            left: 74,
            top: 65,
            frame: (78, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            pressed_text_color: BOARD,
            text_color: MUTED,
            border_radius: 6
        ) [
            Keycap(24),
        ] on Tap { model.cycle_fps(); }
    }
}

const FRAME_IDS: [&str; 4] = [
    "pixel_frame_0",
    "pixel_frame_1",
    "pixel_frame_2",
    "pixel_frame_3",
];
#[compose]
fn compose_frame_selector(model: model!(PixelModel)) -> Entity {
    ui! {
        Row (
            left: 0,
            top: FRAMES_TOP,
            frame: (COLUMN_WIDTH, THUMB_HEIGHT),
            gap: THUMB_STEP - THUMB_WIDTH
        ) {
            walk 0u8..4 with slot {
                Button (
                    "",
                    id: FRAME_IDS[usize::from(slot)],
                    width: THUMB_WIDTH,
                    height: THUMB_HEIGHT,
                    size: ButtonSize::Custom,
                    normal_color: CLEAR,
                    pressed_color: Color::rgba(255, 245, 247, 94),
                    border_radius: 6
                ) on Tap { model.select_frame(slot); }
            }
        }
    }
}

#[compose]
fn compose_tool_controls(model: model!(PixelModel)) -> Entity {
    ui! {
        Button (
            tr!(en : "BRUSH", zh : "画笔"),
            id: "pixel_tool_brush",
            left: 0,
            top: 136,
            frame: (76, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            text_color: ${ control_text_color(model.tool() == PixelTool::Brush, true) },
            border_radius: 6
        ) [
            ToolKey {
                model: model.clone(),
                action: ToolAction::Draw(PixelTool::Brush),
            },
        ] on Tap { model.set_tool(PixelTool::Brush); }
    };
    ui! {
        Button (
            tr!(en : "ERASE", zh : "擦除"),
            id: "pixel_tool_erase",
            left: 80,
            top: 136,
            frame: (76, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            text_color: ${ control_text_color(model.tool() == PixelTool::Erase, true) },
            border_radius: 6
        ) [
            ToolKey {
                model: model.clone(),
                action: ToolAction::Draw(PixelTool::Erase),
            },
        ] on Tap { model.set_tool(PixelTool::Erase); }
    };
    ui! {
        Button (
            tr!(en : "MIRROR", zh : "镜像"),
            id: "pixel_tool_mirror",
            left: 0,
            top: 162,
            frame: (76, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            text_color: ${ control_text_color(model.mirror(), true) },
            border_radius: 6
        ) [
            ToolKey {
                model: model.clone(),
                action: ToolAction::Mirror,
            },
        ] on Tap { model.toggle_mirror(); }
    };
    ui! {
        Button (
            tr!(en : "ONION", zh : "叠帧"),
            id: "pixel_tool_onion",
            left: 80,
            top: 162,
            frame: (76, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            text_color: ${ control_text_color(model.onion(), true) },
            border_radius: 6
        ) [
            ToolKey {
                model: model.clone(),
                action: ToolAction::Onion,
            },
        ] on Tap { model.toggle_onion(); }
    }
}

const SWATCHES: [&str; COLOR_COUNT as usize] = [
    "pixel_color_1",
    "pixel_color_2",
    "pixel_color_3",
    "pixel_color_4",
    "pixel_color_5",
    "pixel_color_6",
    "pixel_color_7",
    "pixel_color_8",
    "pixel_color_9",
    "pixel_color_10",
    "pixel_color_11",
    "pixel_color_12",
];

#[compose]
fn compose_palette(model: model!(PixelModel)) -> Entity {
    ui! {
        Column (left: 0, top: 188, frame: (COLUMN_WIDTH, 46), gap: 2) {
            walk 0u8..2 with row {
                Row (height: 22, gap: 4) {
                    walk 0u8..6 with col {
                        Button (
                            "",
                            id: SWATCHES[usize::from(row * 6 + col)],
                            grow: 1,
                            height: 22,
                            size: ButtonSize::Custom,
                            normal_color: CLEAR,
                            pressed_color: CONTROL,
                            outline_color: ACTIVE,
                            outline_width: ${ if model.color() == 1 + row * 6 + col { 2 } else { 0 } },
                            border_radius: 11
                        ) [
                            Keycap(12 + row * 6 + col),
                        ] on Tap { model.select_color(1 + row * 6 + col); }
                    }
                }
            }
        }
    }
}

#[compose]
fn compose_edit_actions(model: model!(PixelModel), editor: Entity) -> Entity {
    ui! {
        Button (
            "↺",
            id: "pixel_undo",
            left: 0,
            top: 236,
            frame: (36, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            text_color: ${ control_text_color(false, model.can_undo()) },
            border_radius: 6
        ) [
            Keycap(24),
        ] on Tap { model.undo(); }
    };
    ui! {
        Button (
            tr!(en : "COPY PREVIOUS", zh : "复制上一帧"),
            id: "pixel_copy_previous",
            left: 40,
            top: 236,
            frame: (116, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 6
        ) [
            Keycap(24),
        ] on Tap { model.copy_previous(); }
    };
    ui! {
        Button (
            tr!(en : "CLEAR", zh : "清空"),
            id: "pixel_clear",
            left: 0,
            top: 262,
            frame: (56, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 6
        ) [
            Keycap(24),
        ] on Tap { model.open_clear(); }
    };
    ui! {
        Button (
            tr!(en : "TEMPLATES", zh : "模板"),
            id: "pixel_templates",
            left: 60,
            top: 262,
            frame: (96, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 6
        ) [
            Keycap(24),
        ] on Tap { model.open_templates(); }
    };
    ui! {
        Button (
            tr!(en : "COPY", zh : "复制"),
            id: "pixel_copy",
            left: 0,
            top: 288,
            frame: (49, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 6
        ) [
            PointerFocus::Preserve,
            Keycap(24),
        ] on Tap { commands!().clipboard().copy(editor); }
    };
    ui! {
        Button (
            tr!(en : "CUT", zh : "剪切"),
            id: "pixel_cut",
            left: 53,
            top: 288,
            frame: (50, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 6
        ) [
            PointerFocus::Preserve,
            Keycap(24),
        ] on Tap { commands!().clipboard().cut(editor); }
    };
    ui! {
        Button (
            tr!(en : "PASTE", zh : "粘贴"),
            id: "pixel_paste",
            left: 107,
            top: 288,
            frame: (49, 24),
            size: ButtonSize::Compact,
            font_size: 10,
            normal_color: CLEAR,
            pressed_color: ACTIVE,
            pressed_text_color: BOARD,
            text_color: TEXT,
            border_radius: 6
        ) [
            PointerFocus::Preserve,
            Keycap(24),
        ] on Tap { commands!().clipboard().paste(editor); }
    }
}

const CARDS: [&str; TEMPLATE_COUNT as usize] = [
    "pixel_template_card_0",
    "pixel_template_card_1",
    "pixel_template_card_2",
    "pixel_template_card_3",
];
const CAPTIONS: [&str; TEMPLATE_COUNT as usize] = [
    "pixel_template_0",
    "pixel_template_1",
    "pixel_template_2",
    "pixel_template_3",
];

#[compose]
fn compose_modal(model: model!(PixelModel)) -> Entity {
    ui! {
        View (
            id: "pixel_modal",
            left: 0,
            top: 0,
            frame: (480, 320),
            clip_children: true,
            visible: ${ model.modal() != PixelModal::None }
        ) [
            PixelModalSurface {
                model: model.clone(),
            },
            TouchAction::None,
        ] {
            Text (
                text: ${
                    if model.modal() == PixelModal::Templates {
                        tr!(en : "PICK A TEMPLATE", zh : "选一个模板")
                    } else {
                        tr!(en : "CLEAR THIS FRAME?", zh : "清空这一帧？")
                    }
                },
                capacity: 32,
                id: "pixel_modal_title",
                left: 48,
                top: 56,
                frame: (351, 24),
                font_size: 20,
                text_color: ACTIVE,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${
                    if model.modal() == PixelModal::Templates {
                        tr!(
                            en : "Replaces all four frames. Undo brings them back.", zh :
                            "会替换现在的四帧，可以撤销。"
                        )
                    } else {
                        tr!(
                            en : "Clears only this frame. Undo brings it back.", zh :
                            "只清空这一帧，可以撤销。"
                        )
                    }
                },
                capacity: 64,
                id: "pixel_modal_subtitle",
                left: 48,
                top: 83,
                frame: (410, 13),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Button (
                "×",
                id: "pixel_modal_close",
                left: 411,
                top: 58,
                frame: (34, 31),
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: CLEAR,
                pressed_color: ACTIVE,
                pressed_text_color: BOARD,
                text_color: TEXT,
                border_radius: 6
            ) [
                Keycap(24),
            ] on Tap { model.close_modal(); }
            Row (
                left: 29,
                top: 108,
                frame: (421, 141),
                gap: 7,
                visible: ${ model.modal() == PixelModal::Templates }
            ) {
                walk 0u8..TEMPLATE_COUNT with template {
                    Column (width: 100, gap: 8) {
                        Button (
                            "",
                            id: CARDS[usize::from(template)],
                            frame: (100, 104),
                            size: ButtonSize::Custom,
                            normal_color: CLEAR,
                            pressed_color: Color::rgba(255, 243, 250, 77),
                            border_radius: 7
                        ) on Tap { model.load_template(template); }
                        Button (
                            TEMPLATE_NAMES[usize::from(template)],
                            id: CAPTIONS[usize::from(template)],
                            frame: (100, 29),
                            size: ButtonSize::Compact,
                            font_size: 10,
                            normal_color: CLEAR,
                            pressed_color: ACTIVE,
                            pressed_text_color: BACKGROUND,
                            text_color: TEXT,
                            border_radius: 6
                        ) [
                            Keycap(24),
                        ] on Tap { model.load_template(template); }
                    }
                }
            }
            Text (
                tr!(en : "THIS FRAME", zh : "当前帧"),
                id: "pixel_clear_preview",
                visible: ${ model.modal() == PixelModal::Clear },
                left: 70,
                top: 232,
                frame: (96, 13),
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label()
            )
            Button (
                tr!(en : "CLEAR", zh : "清空"),
                id: "pixel_clear_confirm",
                visible: ${ model.modal() == PixelModal::Clear },
                left: 212,
                top: 165,
                frame: (210, 34),
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: CLEAR,
                pressed_color: ACTIVE,
                text_color: BACKGROUND,
                border_radius: 7
            ) [
                Keycap(25),
            ] on Tap { model.confirm_clear(); }
            Button (
                tr!(en : "CANCEL", zh : "取消"),
                id: "pixel_clear_cancel",
                visible: ${ model.modal() == PixelModal::Clear },
                left: 212,
                top: 207,
                frame: (210, 32),
                size: ButtonSize::Compact,
                font_size: 10,
                normal_color: CLEAR,
                pressed_color: ACTIVE,
                pressed_text_color: BOARD,
                text_color: TEXT,
                border_radius: 7
            ) [
                Keycap(24),
            ] on Tap { model.close_modal(); }
        } on Tap { }
    }
}

#[compose]
pub(super) fn build_widgets(model: model!(PixelModel)) {
    ui! {
        View (
            id: "pixel_surface",
            frame: (480, 320),
            clip_children: true
        ) [
            PixelSurface {
                model: model.clone(),
            },
            Focusable,
            TouchAction::None,
        ] {
            View (
                id: "pixel_controls",
                left: COLUMN_LEFT,
                top: 0,
                frame: (COLUMN_WIDTH, 320),
                visible: ${ model.modal() == PixelModal::None }
            ) {
                compose_header (model)
                compose_preview (model)
                compose_frame_selector (model)
                compose_tool_controls (model)
                compose_palette (model)
                compose_edit_actions (model, id("pixel_surface"))
            }
            compose_modal (model)
        }
            on ClipboardFinished(|event: event!(ClipboardFinished)| {
                model
                    .set_clipboard_status(
                        match event.result {
                            Ok(ClipboardOutcome::Copied) => PixelClipboardStatus::Copied,
                            Ok(ClipboardOutcome::Cut) => PixelClipboardStatus::Cut,
                            Ok(ClipboardOutcome::Pasted) => PixelClipboardStatus::Pasted,
                            Ok(ClipboardOutcome::CopiedWithoutCut) => {
                                PixelClipboardStatus::Changed
                            }
                            Ok(ClipboardOutcome::EmptySelection) => PixelClipboardStatus::Ready,
                            Err(_) => PixelClipboardStatus::Unavailable,
                        },
                    );
            })
            on Tap(|event: event!(Tap), rows: query!(PixelSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_tap(surface, rect, event.x, event.y)
            })
            on DragStart(|event: event!(DragStart), rows: query!(PixelSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_drag_start(surface, rect, event.x, event.y)
            })
            on DragMove(|event: event!(DragMove), rows: query!(PixelSurface, ComputedRect)| {
                let Some((surface, rect)) = rows.get(event.target) else {
                    return false;
                };
                let rect = rect.0;
                surface_drag_move(surface, rect, event.x, event.y)
            })
            on DragEnd(|event: event!(DragEnd), rows: query!(PixelSurface)| {
                let Some(surface) = rows.get(event.target) else {
                    return false;
                };
                surface_drag_end(surface, false)
            })
            on DragCancel(|event: event!(DragCancel), rows: query!(PixelSurface)| {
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
    app.add_resource(PanelArt::open(include_bytes!("../assets/play/seam.mirx")));
    app.add_resource(Swatch(Backdrop::open(include_bytes!(
        "../assets/play/denim.mirx"
    ))));
    app.add_resource(Backdrop::open(include_bytes!("../assets/play/linen.mirx")));
    app.add_resource(Tiles::open(include_bytes!("../assets/play/yarn.mirx"), 24));
    app.with_widget(cap_render::view());
    app.with_widget(surface_render::view())
        .with_widget(tool_render::view())
        .with_widget(preview_render::view())
        .with_widget(modal_render::view());
    #[cfg(feature = "persistence")]
    install_persistence(app);
    let model = app.add_model(PixelModel::default()).finish();
    app.on_event(Key::EVENT, keyboard::callback(model.clone()));
    app.add_system(pixel_tick_system::system(model.clone()));
    app.add_resource(Stitches::loaded(model.frame(), model.selected_frame()));
    app.add_system(sew::system());
    app.compose(parent, build_widgets(model));
}

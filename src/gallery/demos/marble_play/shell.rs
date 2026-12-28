#[cfg(feature = "audio")]
use crate::audio::AudioHandle;
use crate::core::i18n::{Locale, Phrase, locale};
use crate::gallery::play::marble::{MarbleModel, Page};
use crate::prelude::*;
use crate::tr;
use crate::ui::widgets::{ButtonSize, ParagraphStyle};
use core::fmt;

#[cfg(feature = "audio")]
use super::audio::submit_pad_sound;
use super::audio::{audio_label, audio_visible};
use super::board::marble_play_page;
use super::inspector::marble_inspector;
use super::layout::{self, layout};
use super::scenes::marble_scenes_page;
use super::settings::marble_settings_page;
use super::style::{ACTIVE, ALERT, CONTROL, INK, MUTED, TEXT, symmetric_padding};

/// The status line: a toast while one shows, otherwise what the page does.
fn marble_status(page: Page, paused: bool, add_mode: bool, toast: Phrase, compact: bool) -> Phrase {
    if !toast.en.is_empty() {
        return toast;
    }
    match page {
        Page::Play if paused => tr!(en: "PAUSED", zh: "已暂停"),
        Page::Play if compact => tr!(en:"DRAG TO TILT",zh:"拖动改变重力"),
        Page::Play => tr!(en: "DRAG TO TILT · TAP A PAD", zh: "拖动改变重力 · 点一下音盘"),
        Page::Edit if add_mode => {
            tr!(en: "TAP EMPTY SPACE TO PLACE A PAD", zh: "点空白处放一个音盘")
        }
        Page::Edit if compact => tr!(en:"DRAG",zh:"拖动"),
        Page::Edit => tr!(en: "DRAG A PAD TO MOVE IT", zh: "拖动音盘来移动"),
        Page::Scenes if compact => {
            tr!(en:"A SCENE RESETS PADS AND MARBLES",zh:"换场景会重置音盘和弹珠")
        }
        Page::Scenes => tr!(en: "PICK A SCENE", zh: "选一个场景"),
        Page::Settings => tr!(en: "CHANGES APPLY AT ONCE", zh: "设置立即生效"),
    }
}

/// The right side of the status line: the selected pad, on the pages that
/// have one.
struct MarbleReadout {
    page: Page,
    pad_letter: u8,
    gravity: Fixed,
    hits: u32,
    radius: Fixed,
    bounce: Fixed,
}

impl fmt::Display for MarbleReadout {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pad = tr!(en: "PAD", zh: "音盘");
        let letter = self.pad_letter as char;
        let zh = locale() == Locale::ZhCn;
        match self.page {
            Page::Play if zh => write!(
                out,
                "{pad} {letter} · {:.2} g · {} 次",
                self.gravity.to_f32(),
                self.hits
            ),
            Page::Play => write!(
                out,
                "{pad} {letter} · {:.2} g · {} {}",
                self.gravity.to_f32(),
                self.hits,
                if self.hits == 1 { "HIT" } else { "HITS" }
            ),
            Page::Edit => write!(
                out,
                "{pad} {letter} · {} {} · {} {:.2}",
                tr!(en: "SIZE", zh: "大小"),
                self.radius.to_int(),
                tr!(en: "BOUNCE", zh: "弹性"),
                self.bounce.to_f32()
            ),
            Page::Scenes => out.write_str(
                tr!(
                    en: "A SCENE RESETS PADS AND MARBLES",
                    zh: "换场景会重置音盘和弹珠"
                )
                .get(),
            ),
            Page::Settings => Ok(()),
        }
    }
}

fn nav_color(page: Page, active: Page) -> Color {
    if page == active { ACTIVE } else { INK }
}

#[cfg(feature = "audio")]
type MarbleAudio = Option<AudioHandle>;

#[cfg(not(feature = "audio"))]
type MarbleAudio = ();

#[compose]
fn tab(
    model: model!(MarbleModel),
    page: Page,
    id: &'static str,
    label: Phrase,
    width: i32,
) -> Entity {
    ui! {
        Button (
            label,
            id: id,
            size: ButtonSize::Compact,
            min_width: width,
            grow: 1,
            height: Dimension::FULL,
            font_size: 10,
            normal_color: ${ nav_color(model.page(), page) },
            pressed_color: ACTIVE,
            text_color: TEXT,
            pressed_text_color: TEXT,
            border_radius: 3
        ) on Tap { model.set_page(page); }
    }
}

#[compose]
fn compose_header(model: model!(MarbleModel)) -> Entity {
    ui! {
        Row (
            style: ${ layout(model.viewport()).header() },
            padding: symmetric_padding(2, 4),
            align: AlignItems::Center,
            gap: layout::GAP,
            bg_color: INK
        ) {
            Text (
                tr!(en : "MARBLE PLAY", zh : "弹珠乐园"),
                visible: ${ !layout(model.viewport()).compact },
                frame: (layout::TITLE, 14),
                font_size: 10,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_start()
            )
            tab (
                model,
                Page::Play,
                "marble_nav_play",
                tr!(en : "PLAY", zh : "运行"),
                layout::PLAY
            )
            tab (
                model,
                Page::Edit,
                "marble_nav_edit",
                tr!(en : "EDIT", zh : "编辑"),
                layout::EDIT
            )
            tab (
                model,
                Page::Scenes,
                "marble_nav_scenes",
                tr!(en : "SCENES", zh : "场景"),
                layout::SCENES
            )
            tab (
                model,
                Page::Settings,
                "marble_nav_settings",
                tr!(en : "SETTINGS", zh : "设置"),
                layout::SETTINGS
            )
        }
    }
}

#[compose]
fn compose_actions(model: model!(MarbleModel), audio: MarbleAudio) -> Entity {
    #[cfg(feature = "audio")]
    let audio_state = audio.as_ref().and_then(AudioHandle::state_signal);
    #[cfg(not(feature = "audio"))]
    let audio_state = false;
    #[cfg(not(feature = "audio"))]
    let _ = &audio;

    // The sink is fixed at mount. Devices without audio need no sound
    // buttons, text buffers, listeners or reactive bindings for recording.
    let sound = audio_visible(&audio_state);
    ui! {
        Row (
            id: "marble_actions",
            style: ${ layout(model.viewport()).dock(model.page(), sound) },
            visible: ${ layout(model.viewport()).actions(model.page()) },
            padding: symmetric_padding(2, 0),
            align: AlignItems::Center,
            justify: JustifyContent::FlexEnd,
            gap: layout::GAP
        ) {
            if sound {
                Button (
                    id: "marble_audio",
                    size: ButtonSize::Compact,
                    min_width: layout::AUDIO,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 10,
                    normal_color: CONTROL,
                    pressed_color: ACTIVE,
                    pressed_text_color: TEXT,
                    text_color: TEXT,
                    text: ${ audio_label(&audio_state) },
                    capacity: 8,
                    border_radius: 3
                ) on Tap {
                    #[cfg(not(feature = "audio"))]
                    let _ = &model;
                    #[cfg(feature = "audio")]
                    if let Some(audio) = &audio {
                        let enable = audio.state().is_some_and(|state| state.muted);
                        if audio.set_muted(!enable) && enable {
                            submit_pad_sound(
                                audio,
                                model.selected_pitch(),
                                model.selected_timbre(),
                                190,
                                0,
                            );
                        }
                    }
                }
            }
            if ${ model.page() == Page::Edit } {
                Button (
                    tr!(en : "ADJUST", zh : "调整"),
                    id: "marble_properties",
                    size: ButtonSize::Compact,
                    min_width: layout::ADJUST,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 10,
                    normal_color: CONTROL,
                    pressed_color: ACTIVE,
                    pressed_text_color: TEXT,
                    text_color: TEXT,
                    border_radius: 3
                ) on Tap { model.set_inspector(true); }
                Button (
                    tr!(en : "+ PAD", zh : "+ 音盘"),
                    id: "marble_add",
                    size: ButtonSize::Compact,
                    min_width: layout::ADD,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 10,
                    normal_color: ${ if model.add_mode() { ACTIVE } else { CONTROL } },
                    pressed_color: ACTIVE,
                    pressed_text_color: TEXT,
                    text_color: TEXT,
                    border_radius: 3
                ) on Tap { model.toggle_add_mode(); }
                Button (
                    tr!(en : "REMOVE", zh : "移除"),
                    id: "marble_remove",
                    size: ButtonSize::Compact,
                    min_width: layout::REMOVE,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 10,
                    normal_color: CONTROL,
                    pressed_color: ALERT,
                    pressed_text_color: INK,
                    text_color: TEXT,
                    border_radius: 3
                ) on Tap { model.remove_selected(); }
            }
            if ${ model.page() != Page::Edit } {
                Button (
                    text: ${ if model.paused() { "▶" } else { "Ⅱ" } },
                    capacity: 4,
                    id: "marble_pause",
                    size: ButtonSize::Compact,
                    min_width: layout::PAUSE,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 10,
                    normal_color: CONTROL,
                    pressed_color: ACTIVE,
                    pressed_text_color: TEXT,
                    text_color: TEXT,
                    border_radius: 3
                ) on Tap { model.toggle_pause(); }
                if sound {
                    Button (
                        text: ${
                            if model.recording() {
                                tr!(en : "DONE", zh : "完成")
                            } else if model.looping() {
                                tr!(en : "STOP", zh : "停止")
                            } else {
                                tr!(en : "● REC", zh : "● 录制")
                            }
                        },
                        capacity: 12,
                        id: "marble_record",
                        size: ButtonSize::Compact,
                        min_width: layout::RECORD,
                        grow: 1,
                        height: Dimension::FULL,
                        font_size: 10,
                        normal_color: ${ if model.recording() { ALERT } else { CONTROL } },
                        pressed_color: ALERT,
                        pressed_text_color: INK,
                        text_color: ${ if model.recording() { INK } else { TEXT } },
                        border_radius: 3
                    ) on Tap { model.toggle_recording(); }
                }
                Button (
                    tr!(en : "+ MARBLE", zh : "+ 弹珠"),
                    id: "marble_drop",
                    size: ButtonSize::Compact,
                    min_width: layout::DROP,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 10,
                    normal_color: CONTROL,
                    pressed_color: ACTIVE,
                    pressed_text_color: TEXT,
                    text_color: TEXT,
                    border_radius: 3
                ) on Tap { model.drop_ball(); }
            }
        }
    }
}

fn show_readout(page: Page, paused: bool, adding: bool, toast: Phrase) -> bool {
    toast.en.is_empty()
        && match page {
            Page::Play => !paused,
            Page::Edit => !adding,
            _ => false,
        }
}

#[compose]
fn compose_status(model: model!(MarbleModel)) -> Entity {
    ui! {
        Row (
            width: Dimension::FULL,
            height: ${ layout(model.viewport()).status },
            padding: symmetric_padding(2, 8),
            align: AlignItems::Center,
            gap: 8
        ) {
            Text (
                text: ${
                    marble_status(
                        model.page(),
                        model.paused(),
                        model.add_mode(),
                        model.toast(),
                        layout(model.viewport()).compact,
                    )
                },
                capacity: 48,
                id: "marble_status",
                grow: 1,
                height: 14,
                font_size: 10,
                text_color: MUTED,
                paragraph: ParagraphStyle::label_start()
            )
            Text (
                text: ${
                    MarbleReadout {
                        page: model.page(),
                        pad_letter: model.selected_letter(),
                        gravity: model.gravity().to_fixed(),
                        hits: model.hits(),
                        radius: model.selected_radius().to_fixed(),
                        bounce: model.selected_bounce().to_fixed(),
                    }
                },
                capacity: 48,
                id: "marble_readout",
                visible: ${
                    !layout(model.viewport()).compact
                        || show_readout(model.page(), model.paused(), model.add_mode(), model.toast())
                },
                width: ${
                    let l = layout(model.viewport());
                    if l.compact { if model.page() == Page::Edit { 166 } else { 140 } } else { 196 }
                },
                height: 14,
                font_size: 10,
                text_color: TEXT,
                paragraph: ParagraphStyle::label_end()
            )
        }
    }
}

#[compose]
pub(super) fn build_widgets(
    model: model!(MarbleModel),
    #[cfg(feature = "audio")] audio: Option<AudioHandle>,
) {
    #[cfg(not(feature = "audio"))]
    let audio = ();

    // Clip from the parent so the waves cannot paint over either bar.
    ui! {
        Column (
            id: "marble_shell",
            style: StylePreset::FILL,
            clip_children: true,
            bg_color: INK
        ) {
            compose_header (model)
            Column (
                id: "marble_content",
                width: Dimension::FULL,
                height: ${ layout(model.viewport()).page_height(model.page()) },
                clip_children: true
            ) {
                match ${ model.page() } {
                    Page::Play | Page::Edit => {
                        marble_play_page (model)
                    }
                    Page::Scenes => {
                        marble_scenes_page (model)
                    }
                    Page::Settings => {
                        marble_settings_page (model)
                    }
                }
            }
            compose_status (model)
            compose_actions (model, audio)
            marble_inspector (model)
        } on SizeChanged {
            let size = (
                event.new.width.round().to_int().max(1) as u16,
                event.new.height.round().to_int().max(1) as u16,
            );
            model.resize(size, layout(size).field());
        }
    };
}

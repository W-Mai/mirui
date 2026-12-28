use super::art::{Finish, Part, Sky};
use super::settings::CLEAR;
#[cfg(feature = "audio")]
use crate::audio::AudioHandle;
use crate::core::i18n::{Locale, Phrase, locale};
use crate::gallery::play::marble::{MarbleModel, Page};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::tr;
use crate::ui::widgets::{ButtonSize, ParagraphStyle};
use core::fmt;

#[cfg(feature = "audio")]
use super::audio::submit_pad_sound;
use super::audio::{audio_visible, speaker_color};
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
    if page == active { CONTROL } else { CLEAR }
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
            font_size: 14,
            normal_color: ${ nav_color(model.page(), page) },
            pressed_color: ACTIVE,
            text_color: TEXT,
            pressed_text_color: CONTROL,
            border_radius: 16
        ) [
            Finish { part: Part::Key },
        ] on Tap { model.set_page(page); }
    }
}

#[compose]
fn compose_header(model: model!(MarbleModel), sound: bool) -> Entity {
    ui! {
        Row (
            style: ${ layout(model.viewport()).header(sound) },
            align: AlignItems::Center,
            gap: layout::GAP
        ) {
            tab (
                model,
                Page::Play,
                "marble_nav_play",
                tr!(en : "Play", zh : "游玩"),
                layout::PLAY
            )
            tab (
                model,
                Page::Edit,
                "marble_nav_edit",
                tr!(en : "Edit", zh : "编辑"),
                layout::EDIT
            )
            tab (
                model,
                Page::Scenes,
                "marble_nav_scenes",
                tr!(en : "Scenes", zh : "场景"),
                layout::SCENES
            )
            tab (
                model,
                Page::Settings,
                "marble_nav_settings",
                tr!(en : "Settings", zh : "设置"),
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
                    "",
                    id: "marble_audio",
                    size: ButtonSize::Compact,
                    min_width: layout::AUDIO,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 12,
                    normal_color: ${ speaker_color(&audio_state) },
                    pressed_color: CONTROL,
                    border_radius: 16
                ) [
                    Finish { part: Part::Speaker },
                ] on Tap {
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
                    tr!(en : "Adjust", zh : "调整"),
                    id: "marble_properties",
                    size: ButtonSize::Compact,
                    min_width: layout::ADJUST,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 12,
                    normal_color: CONTROL,
                    pressed_color: ACTIVE,
                    pressed_text_color: CONTROL,
                    text_color: TEXT,
                    border_radius: 16
                ) [
                    Finish { part: Part::Key },
                ] on Tap { model.set_inspector(true); }
                Button (
                    tr!(en : "+ Pad", zh : "+ 音盘"),
                    id: "marble_add",
                    size: ButtonSize::Compact,
                    min_width: layout::ADD,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 12,
                    normal_color: ${ if model.add_mode() { ACTIVE } else { CONTROL } },
                    pressed_color: ACTIVE,
                    pressed_text_color: CONTROL,
                    text_color: ${ if model.add_mode() { CONTROL } else { TEXT } },
                    border_radius: 16
                ) [
                    Finish { part: Part::Key },
                ] on Tap { model.toggle_add_mode(); }
                Button (
                    tr!(en : "Remove", zh : "移除"),
                    id: "marble_remove",
                    size: ButtonSize::Compact,
                    min_width: layout::REMOVE,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 12,
                    normal_color: CONTROL,
                    pressed_color: ALERT,
                    pressed_text_color: CONTROL,
                    text_color: TEXT,
                    border_radius: 16
                ) [
                    Finish { part: Part::Key },
                ] on Tap { model.remove_selected(); }
            }
            if ${ model.page() != Page::Edit } {
                Button (
                    text: ${ if model.paused() { "▶" } else { "" } },
                    capacity: 4,
                    id: "marble_pause",
                    size: ButtonSize::Compact,
                    min_width: layout::PAUSE,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 12,
                    normal_color: ${ if model.paused() { CONTROL } else { CLEAR } },
                    pressed_color: ACTIVE,
                    pressed_text_color: CONTROL,
                    text_color: TEXT,
                    border_radius: 16
                ) [
                    Finish { part: Part::Pause },
                ] on Tap { model.toggle_pause(); }
                if sound {
                    Button (
                        text: ${
                            if model.recording() {
                                tr!(en : "Done", zh : "完成")
                            } else if model.looping() {
                                tr!(en : "Stop", zh : "停止")
                            } else {
                                tr!(en : "● Rec", zh : "● 录制")
                            }
                        },
                        capacity: 12,
                        id: "marble_record",
                        size: ButtonSize::Compact,
                        min_width: layout::RECORD,
                        grow: 1,
                        height: Dimension::FULL,
                        font_size: 12,
                        normal_color: ${ if model.recording() { ALERT } else { CLEAR } },
                        pressed_color: ALERT,
                        pressed_text_color: CONTROL,
                        text_color: ${ if model.recording() { CONTROL } else { TEXT } },
                        border_radius: 16
                    ) [
                        Finish { part: Part::Key },
                    ] on Tap { model.toggle_recording(); }
                }
                Button (
                    tr!(en : "+ Marble", zh : "+ 弹珠"),
                    id: "marble_drop",
                    size: ButtonSize::Compact,
                    min_width: layout::DROP,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: 14,
                    normal_color: CLEAR,
                    pressed_color: CLEAR,
                    pressed_text_color: CONTROL,
                    text_color: CONTROL,
                    border_radius: 16
                ) [
                    Finish { part: Part::Drop },
                ] on Tap { model.drop_ball(); }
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
            id: "marble_status_bar",
            width: Dimension::FULL,
            height: ${ layout(model.viewport()).status },
            padding: symmetric_padding(2, 8),
            align: AlignItems::Center,
            gap: 8
        ) {
            if ${
                model.page() == Page::Play && !model.details() && !model.paused()
                    && model.toast().en.is_empty()
            } {
                Text (
                    id: "marble_tempo",
                    text: ${ Tempo(model.bpm()) },
                    capacity: 8,
                    frame: Dimension::FULL,
                    font_size: 14,
                    paragraph: ParagraphStyle::label_end(),
                    text_color: TEXT
                ) [
                    Meter { model: model.clone() },
                ]
            } else {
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
        } on Tap { model.toggle_details(); }
    }
}

#[compose]
pub(super) fn build_widgets(
    model: model!(MarbleModel),
    #[cfg(feature = "audio")] audio: Option<AudioHandle>,
) {
    #[cfg(not(feature = "audio"))]
    let audio = ();

    #[cfg(feature = "audio")]
    let sound = audio.is_some();
    #[cfg(not(feature = "audio"))]
    let sound = false;
    // Clip from the parent so the waves cannot paint over either bar.
    ui! {
        Column (
            id: "marble_shell",
            style: StylePreset::FILL,
            clip_children: true,
            bg_color: INK
        ) [
            Sky { model: model.clone() },
        ] {
            compose_header (model, sound)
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

struct Tempo(u16);
impl fmt::Display for Tempo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} BPM", self.0)
    }
}

#[crate::component]
struct Meter {
    model: model!(MarbleModel),
}

#[crate::view(component=Meter, name="MarbleMeter",priority=60)]
pub(super) fn meter_render(
    model: model!(component.model, watch(ball_count, beat, recording, looping)),
    paint: paint!(),
) {
    let r = paint.rect();
    let transform = paint.transform();
    let mut p = PlayPainter::new(paint, transform);
    let small = r.w < 360;
    let mid = r.y + r.h / 2;
    let dot = if small { 5 } else { 8 };
    for i in 0..model.ball_count() {
        let radius = Fixed::from_int(dot) / 2;
        let x = r.x + Fixed::from_int(4 + i as i32 * (dot + dot / 2));
        p.fill(
            Rect::new(x, mid - radius + Fixed::ONE, dot, dot),
            TEXT.scale_alpha(66),
            radius,
        );
        p.fill(Rect::new(x, mid - radius, dot, dot), CONTROL, radius);
    }
    let beats = if model.recording || model.looping {
        16
    } else {
        8
    };
    let step = if small { 10 } else { 16 } * 8 / beats;
    let x = r.x + r.w / 2 - Fixed::from_int(step * (beats - 1)) / 2;
    let w = if beats == 16 {
        3
    } else if small {
        4
    } else {
        6
    };
    for i in 0..beats {
        let active = i == model.transport_beat() as i32 % beats;
        let h = if active {
            16
        } else if i % 2 == 0 {
            13
        } else {
            9
        };
        let ink = if !active {
            CONTROL.scale_alpha(166)
        } else if model.looping {
            ACTIVE
        } else {
            ALERT
        };
        p.fill(
            Rect::new(
                x + Fixed::from_int(i * step) - Fixed::from_int(w) / 2,
                mid - Fixed::from_int(h) / 2,
                w,
                h,
            ),
            ink,
            Fixed::from_int(w) / 2,
        );
    }
}

use super::{Session, strips::RhythmStrip};
use crate::prelude::*;
use crate::ui::IgnoreHitTest;
use crate::ui::widgets::ParagraphStyle;

fn compact(width: Fixed, height: Fixed) -> bool {
    width < 256 || height < Fixed::from_int(200)
}

#[compose]
pub(super) fn build_widgets(session: model!(Session)) {
    ui! {
        Column (
            container: true,
            padding: 4,
            gap: 2,
            align: AlignItems::Stretch,
            bg_color: ColorToken::Surface
        ) {
            View (
                id: "prompter_header",
                frame: (Dimension::FULL, 12)
            ) [
                super::header::Header {
                    model: session.clone(),
                },
                IgnoreHitTest,
            ]
            Column (grow: 1, min_height: 62, min_width: 0, clip_children: true) {
                Column (
                    id: "prompter_sheet_viewport",
                    grow: 1,
                    min_height: 62,
                    min_width: 0,
                    clip_children: true,
                    scroll_offset: ${
                        crate::input::event::scroll::ScrollOffset {
                            x: session.page_scroll(),
                            y: Fixed::ZERO,
                        }
                    }
                ) [
                    crate::input::event::scroll::ScrollOffset::default(),
                    crate::input::event::scroll::ScrollConfig {
                        direction: crate::input::event::scroll::ScrollAxis::Horizontal,
                        elastic: false,
                        ..Default::default()
                    },
                ] {
                    Column (
                        id: "prompter_sheet",
                        width: ${ session.stage_width() * 3 },
                        height: Dimension::FULL,
                        shrink: 0,
                        min_height: 0
                    ) {
                        View (
                            frame: (Dimension::FULL, super::strips::CHORD_TRACK_HEIGHT),
                            shrink: 0
                        ) [
                            super::strips::ChordTimeline {
                                model: session.clone(),
                            },
                            IgnoreHitTest,
                        ]
                        Row (width: Dimension::FULL, grow: 1, min_height: 0, shrink: 0) {
                            sheet_page (session.clone(), 0)
                            sheet_page (session.clone(), 1)
                            sheet_page (session.clone(), 2)
                        } on SizeChanged { session.sheet_viewport(session.stage_width(), event.new.height); }
                    }
                }
                View (
                    left: ${ session.stage_width() / 2 - Fixed::from_int(3) },
                    top: 0,
                    frame: (6, Dimension::FULL)
                ) [
                    super::strips::TimeNeedle {},
                    IgnoreHitTest,
                ]
                View (style: StylePreset::OVERLAY, visible: ${ session.count_in() != 0 }) [
                    super::header::CountIn {
                        model: session.clone(),
                    },
                    IgnoreHitTest,
                ]
            }
            View (height: 10) [
                RhythmStrip {
                    model: session.clone(),
                    strums: false,
                },
                IgnoreHitTest,
            ]
            View (height: 18) [
                RhythmStrip {
                    model: session.clone(),
                    strums: true,
                },
                IgnoreHitTest,
            ]
            Row (
                id: "prompter_controls",
                height: 20,
                gap: 2,
                visible: @(width, height) { !compact(width, height) }
            ) {
                Text (
                    text: ${ session.tempo() },
                    width: 50,
                    font_size: 12,
                    paragraph: ParagraphStyle::label()
                )
                Button (
                    id: "prompter_play",
                    grow: 1,
                    padding: 1,
                    normal_color: ColorToken::Primary,
                    border_radius: 0
                ) {
                    Text (
                        text: ${ if session.playing() { "PAUSE" } else { "PLAY" } },
                        grow: 1,
                        font_size: 12,
                        text_color: ColorToken::OnPrimary,
                        paragraph: ParagraphStyle::label()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(super::runtime::toggle::callback(session.clone()))
                Button (
                    width: 28,
                    padding: 1,
                    normal_color: ColorToken::SurfaceVariant,
                    border_radius: 0
                ) {
                    Text (
                        "STOP",
                        font_size: 12,
                        grow: 1,
                        paragraph: ParagraphStyle::label()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap { session.stop(); }
                Button (
                    width: 14,
                    padding: 1,
                    normal_color: ColorToken::SurfaceVariant,
                    border_radius: 0
                ) {
                    Text (
                        "-",
                        font_size: 12,
                        grow: 1,
                        paragraph: ParagraphStyle::label()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap { super::runtime::report(session.adjust_tempo(-4)); }
                Button (
                    width: 14,
                    padding: 1,
                    normal_color: ColorToken::SurfaceVariant,
                    border_radius: 0
                ) {
                    Text (
                        "+",
                        font_size: 12,
                        grow: 1,
                        paragraph: ParagraphStyle::label()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap { super::runtime::report(session.adjust_tempo(4)); }
            }
        } on SizeChanged { session.resize(event.new.width, event.new.height); }
    };
}

#[compose]
fn sheet_page(session: model!(Session), page: u8) -> Entity {
    ui! {
        Column (
            width: ${ session.stage_width() },
            height: Dimension::FULL,
            shrink: 0,
            min_height: 0,
            min_width: 0,
            clip_children: true,
            visible: ${ page != 2 || session.has_next() },
            scroll_offset: ${
                crate::input::event::scroll::ScrollOffset {
                    x: Fixed::ZERO,
                    y: if page == 0 {
                        session.previous_scroll()
                    } else if page == 1 {
                        session.sheet_scroll()
                    } else {
                        Fixed::ZERO
                    },
                }
            },
            align: AlignItems::Stretch
        ) [
            crate::input::event::scroll::ScrollOffset::default(),
            crate::input::event::scroll::ScrollConfig {
                elastic: false,
                ..Default::default()
            },
        ] {
            View (
                height: ${
                    if page == 0 {
                        session.previous_content_height()
                    } else if page == 1 {
                        session.content_height()
                    } else {
                        session.next_content_height()
                    }
                },
                shrink: 0
            ) [
                super::sheet::SheetView {
                    model: session.clone(),
                    page,
                },
                IgnoreHitTest,
            ]
        }
    }
}

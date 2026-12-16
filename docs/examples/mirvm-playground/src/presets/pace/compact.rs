use mirui::prelude::*;
use mirui::ui::widgets::page_view::CreatePage;

use crate::controls::{CITRON, CORAL, NIGHT, TRACK, WHITE, run_control, slide};
use crate::session::{Pace, Page};

// The compact watch has two screens. A history selection belongs to the full watch.
fn mini_route(page: Page) -> Page {
    match page {
        Page::Tune => Page::Tune,
        _ => Page::Run,
    }
}

#[event]
fn mini_page(ev: event!(CreatePage<Page>), p: model!(Pace)) -> Entity {
    ui! {
        mini_body (p, *ev.route())
    }
}

#[compose]
fn mini_body(p: model!(Pace), route: Page) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: (0, 2),
            align: AlignItems::Center,
            justify: JustifyContent::SpaceBetween
        ) {
            match route {
                Page::Tune => {
                    Row (
                        grow: 1,
                        width: Dimension::FULL,
                        justify: JustifyContent::Center,
                        align: AlignItems::Center
                    ) {
                        Text (
                            "{} min",
                            id: "minutes",
                            font_size: @height { if height < 88 { 11_u16 } else { 20_u16 } },
                            text_color: WHITE,
                            ${ p.goal() }
                        )
                    }
                    Slider (
                        id: "goal",
                        width: Dimension::FULL,
                        height: 14,
                        min: 20,
                        max: 60,
                        value: ${ Fixed::from_int(p.goal()) },
                        thumb_color: WHITE,
                        track_color: TRACK,
                        fill_color: CITRON
                    ) on ValueChanged { p.set_goal(event.new.to_int()); }
                    View (height: @height { if height < 88 { 2 } else { 10 } })
                    Row (
                        id: "save",
                        width: Dimension::FULL,
                        height: 27,
                        gap: 4,
                        border_radius: 13,
                        justify: JustifyContent::Center,
                        align: AlignItems::Center,
                        bg_color: CITRON
                    ) {
                        Icon (ICON_CHECK, color: NIGHT, frame: 14)
                        Text ("Done", font_size: 12, text_color: NIGHT)
                    } on Tap { p.show(Page::Run); }
                }
                _ => {
                    Row (
                        grow: 1,
                        width: Dimension::FULL,
                        justify: JustifyContent::Center,
                        align: AlignItems::Center
                    ) {
                        Text (
                            "{:02}:{:02}",
                            id: "elapsed",
                            font_size: @(width, height) { (width.min(height).to_int() / 5).clamp(12, 42) as u16 },
                            capacity: 10,
                            text_color: WHITE,
                            ${ p.seconds() / 60 },
                            ${ p.seconds() % 60 }
                        )
                    }
                    Row (width: Dimension::FULL, height: 30, gap: 5) {
                        run_control (p, true)
                        Row (
                            id: "tune",
                            width: ${ if p.moving() { Dimension::percent(54) } else { Dimension::percent(40) } },
                            animate: (width = SNAPPY),
                            height: 30,
                            border_radius: 15,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center,
                            bg_color: TRACK
                        ) {
                            Text (
                                "Goal",
                                font_size: @width { if width < 90 { 8_u16 } else { 12_u16 } },
                                text_color: WHITE
                            )
                        } on Tap { p.show(Page::Tune); }
                    }
                }
            }
        }
    }
}

fn face_padding(edge: Fixed) -> Padding {
    if edge < 88 {
        Padding::hv(2, 1)
    } else if edge <= 144 {
        Padding::hv(6, 4)
    } else {
        Padding::all((edge * 3 / 20).min(48.into()))
    }
}

#[compose(export)]
pub fn face(p: model!(Pace)) -> Entity {
    ui! {
        Column (
            id: "pocket",
            container: true,
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: @(id(pocket).width, id(pocket).height) { face_padding(pocket.width.min(pocket.height)) },
            align: AlignItems::Center,
            justify: JustifyContent::SpaceBetween,
            bg_color: NIGHT
        ) {
            Row (
                visible: @(width, height) { width >= 88 && height >= 88 },
                width: Dimension::FULL,
                height: 14,
                gap: 3,
                align: AlignItems::Center
            ) {
                Icon (ICON_HEART, frame: 12, color: ${ if p.moving() { CORAL } else { CITRON } })
                Text ("PACE", font_size: 10, text_color: WHITE)
                Spacer ()
                Text ("{}m", font_size: 10, text_color: CITRON, ${ p.goal() })
            }
            PageView (
                id: "mini_pages",
                grow: 1,
                width: Dimension::FULL,
                page: $mini_route(p.page()),
                transition: $slide(p.back(), 210)
            ) on CreatePage(mini_page::callback(p))
        }
    }
}

#[preview(name = "Mini face", size = (128, 128), theme = "dark")]
pub fn face_preview(p: model!(Pace)) -> Entity {
    ui! {
        face (p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_keeps_settings_but_returns_from_history_to_the_run() {
        assert_eq!(mini_route(Page::Tune), Page::Tune);
        assert_eq!(mini_route(Page::Session(1)), Page::Run);
        assert_eq!(mini_route(Page::Activity), Page::Run);
    }
}

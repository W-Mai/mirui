use mirui::prelude::*;
use mirui::ui::widgets::page_view::CreatePage;

use crate::controls::{NIGHT, WHITE, slide};
use crate::dashboard::dial;
use crate::session::{Pace, Page};
use crate::tune::{done, goal_slider};

// The compact watch has two screens. A history selection belongs to the full watch.
fn mini_route(page: Page) -> Page {
    match page {
        Page::Tune => Page::Tune,
        _ => Page::Run,
    }
}

#[event]
fn mini_page(ev: event!(CreatePage<Page>), p: model!(Pace)) -> Entity {
    match *ev.route() {
        Page::Tune => ui! {
            edit_goal (p)
        },
        _ => ui! {
            dial (p, true)
        },
    }
}

#[compose]
fn edit_goal(p: model!(Pace)) -> Entity {
    ui! {
        Column (
            frame: Dimension::FULL,
            gap: 4,
            padding: @(width, height) { Padding::all(((width.min(height).to_int() - 64) / 7).clamp(2, 42)) }
        ) {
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
            goal_slider (p, true)
            done (p, true)
        }
    }
}

#[compose(export)]
pub fn face(p: model!(Pace)) -> Entity {
    ui! {
        PageView (
            id: "pocket",
            container: true,
            bg_color: NIGHT,
            page: $mini_route(p.page()),
            transition: $slide(p.back(), 210)
        ) on CreatePage(mini_page::callback(p))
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

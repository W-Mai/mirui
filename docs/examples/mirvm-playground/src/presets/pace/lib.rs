mod activity;
mod compact;
mod controls;
mod dashboard;
mod session;
mod tune;

use mirui::input::event::scroll::{ScrollAxis, ScrollConfig};
use mirui::prelude::*;
use mirui::ui::widgets::page_view::CreatePage;

use activity::{activity, detail, history, reveal, summary};
use compact::edit_goal;
use controls::{WATCH_FACE, slide};
use dashboard::{dashboard, dial, heartbeat, sweep};
use session::{Pace, Page};
use tune::settings;

// The full watch needs room for its page header, instrument and controls.
const WATCH_WIDTH: i32 = 300;
const WATCH_HEIGHT: i32 = 392;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Face {
    Watch,
    Compact,
    Split,
}

fn face_for(width: i32, height: i32) -> Face {
    // Allow both columns at least 104 px and keep square faces single-pane.
    if width >= 208 && width * 4 >= height * 5 {
        Face::Split
    } else if width >= WATCH_WIDTH && height >= WATCH_HEIGHT {
        Face::Watch
    } else {
        Face::Compact
    }
}

fn panel(face: Face, page: Page) -> Page {
    if face == Face::Split && page == Page::Run {
        Page::Activity
    } else {
        page
    }
}

#[timer(every = 1000, export)]
fn second(p: model!(Pace)) {
    p.tick();
}

#[install(export)]
fn setup(app: &mut Setup<'_>, p: model!(Pace)) {
    app.add_timer(second::timer(p.clone()));
    app.add_system(sweep::system(p.clone()));
    app.add_system(heartbeat::system(p));
    app.add_system(reveal::system());
}

#[event]
fn watch_page(ev: event!(CreatePage<Page>), p: model!(Pace)) -> Entity {
    ui! {
        page (p, *ev.route())
    }
}

#[compose]
pub(crate) fn page(p: model!(Pace), route: Page) -> Entity {
    ui! {
        Scroll (style: WATCH_FACE) [
            ScrollConfig {
                direction: ScrollAxis::Both,
                ..Default::default()
            },
        ] {
            Column (
                frame: Dimension::FULL,
                min_width: WATCH_WIDTH,
                min_height: WATCH_HEIGHT,
                padding: 16
            ) {
                match route {
                    Page::Run => {
                        dashboard (p)
                    }
                    Page::Activity => {
                        activity (p)
                    }
                    Page::Tune => {
                        settings (p)
                    }
                    Page::Session(index) => {
                        detail (p, index)
                    }
                }
            }
        }
    }
}

#[preview(name = "Pace", size = (348, 436))]
#[preview(name = "Pace Mini", size = (128, 128))]
pub fn watch(p: model!(Pace)) -> Entity {
    // Wait for the first measurement so only one face is mounted.
    let layout = Signal::new(None::<Face>);
    let measured = layout.clone();
    ui! {
        Column (frame: Dimension::FULL) {
            match ${ layout.get() } {
                Some(face) => {
                    if face != Face::Watch {
                        Row (id: "pocket", frame: Dimension::FULL, bg_color: ColorToken::Surface) {
                            if face == Face::Split {
                                Column (
                                    width: Dimension::percent(50),
                                    height: Dimension::FULL,
                                    container: true
                                ) {
                                    dial (p, face)
                                }
                            }
                            Column (grow: 1, height: Dimension::FULL, container: true) {
                                match ${ panel(face, p.page()) } {
                                    Page::Run => {
                                        dial (p, face)
                                    }
                                    Page::Activity => {
                                        history (p, face == Face::Split)
                                    }
                                    Page::Session(index) => {
                                        summary (p, index)
                                    }
                                    Page::Tune => {
                                        edit_goal (p)
                                    }
                                }
                            }
                        }
                    } else {
                        PageView (
                            id: "watch",
                            page: $p.page(),
                            transition: $slide(p.back(), 300)
                        ) on CreatePage(watch_page::callback(p))
                    }
                }
                None => {
                }
            }
        } on SizeChanged {
            let face = face_for(event.new.width.to_int(), event.new.height.to_int());
            if measured.get() != Some(face) {
                measured.set(Some(face));
            }
        }
    }
}

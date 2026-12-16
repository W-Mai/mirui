mod activity;
mod compact;
mod controls;
mod dashboard;
mod session;
mod tune;

use mirui::input::event::scroll::{ScrollAxis, ScrollConfig};
use mirui::prelude::*;
use mirui::ui::widgets::page_view::CreatePage;

use activity::{activity, detail, reveal};
use compact::face;
use controls::{WATCH_FACE, slide};
use dashboard::{dashboard, heartbeat, sweep};
use session::{Pace, Page};
use tune::settings;

// Below this size the run and goal use the compact face.
const WATCH_WIDTH: i32 = 300;
const WATCH_HEIGHT: i32 = 392;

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

#[compose(export)]
pub fn watch(p: model!(Pace)) -> Entity {
    // Wait for the first measurement so only one face is mounted.
    let layout = Signal::new(None::<bool>);
    let measured = layout.clone();
    ui! {
        Column (frame: Dimension::FULL) {
            match ${ layout.get() } {
                Some(compact) => {
                    if compact {
                        face (p)
                    } else {
                        PageView (
                            id: "watch",
                            width: Dimension::FULL,
                            height: Dimension::FULL,
                            page: $p.page(),
                            transition: $slide(p.back(), 300)
                        ) on CreatePage(watch_page::callback(p))
                    }
                }
                None => {
                }
            }
        } on SizeChanged {
            let compact = event.new.width < WATCH_WIDTH || event.new.height < WATCH_HEIGHT;
            if measured.get() != Some(compact) {
                measured.set(Some(compact));
            }
        }
    }
}

#[preview(name = "Pace", size = (348, 436), theme = "dark")]
pub fn preview(p: model!(Pace)) -> Entity {
    ui! {
        watch (p)
    }
}

#[preview(name = "Pace Mini", size = (128, 128), theme = "dark")]
pub fn mini(p: model!(Pace)) -> Entity {
    ui! {
        face (p)
    }
}

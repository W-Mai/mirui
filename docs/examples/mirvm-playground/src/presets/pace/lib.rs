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

// Smaller displays keep just the active page in memory.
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

#[preview(name = "Pace", size = (348, 436))]
#[preview(name = "Pace Mini", size = (128, 128))]
pub fn watch(p: model!(Pace)) -> Entity {
    // Wait for the first measurement so only one face is mounted.
    let layout = Signal::new(None::<bool>);
    let measured = layout.clone();
    ui! {
        Column (frame: Dimension::FULL) {
            match ${ layout.get() } {
                Some(compact) => {
                    if compact {
                        Column (
                            id: "pocket",
                            frame: Dimension::FULL,
                            container: true,
                            bg_color: ColorToken::Surface
                        ) {
                            match ${ p.page() } {
                                Page::Run => {
                                    dial (p, true)
                                }
                                Page::Activity => {
                                    history (p)
                                }
                                Page::Session(index) => {
                                    summary (p, index)
                                }
                                Page::Tune => {
                                    edit_goal (p)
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
            let compact = event.new.width < WATCH_WIDTH || event.new.height < WATCH_HEIGHT;
            if measured.get() != Some(compact) {
                measured.set(Some(compact));
            }
        }
    }
}

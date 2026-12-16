mod activity;
mod compact;
mod controls;
mod dashboard;
mod session;
mod tune;

use mirui::prelude::*;
use mirui::ui::widgets::page_view::CreatePage;

use activity::{activity, detail, reveal};
use compact::face;
use controls::{PAGE, WATCH_FACE, slide};
use dashboard::{dashboard, heartbeat, sweep};
use session::{Pace, Page};
use tune::settings;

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
    let route = *ev.route();
    ui! {
        Column (style: PAGE) {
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

#[compose(export)]
pub fn watch(p: model!(Pace)) -> Entity {
    ui! {
        Column (id: "watch", style: WATCH_FACE) {
            PageView (
                id: "pages",
                width: Dimension::FULL,
                height: Dimension::FULL,
                page: $p.page(),
                transition: $slide(p.back(), 300)
            ) on CreatePage(watch_page::callback(p))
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

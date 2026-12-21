//! `ui!` `Scroll` defaults match the native macro.

use crate::support;
use mirui::input::event::scroll::ScrollConfig;
use support::{entity, mount};

#[test]
fn scroll_is_inelastic_unless_a_scroll_config_says_otherwise() {
    let app = mount(
        r#"
        #[compose(export)]
        pub fn panel() {
            ui! {
                Column () {
                    Scroll (id: "plain") {}
                    Scroll (id: "defaulted") [ScrollConfig::default()] {}
                    Scroll (id: "explicit") [ScrollConfig { elastic: true, ..Default::default() }] {}
                }
            }
        }
        "#,
    );
    let elastic = |name| {
        app.world
            .get::<ScrollConfig>(entity(&app.world, name))
            .expect("scroll config")
            .elastic
    };
    assert!(!elastic("plain"));
    assert!(elastic("defaulted"));
    assert!(elastic("explicit"));
}

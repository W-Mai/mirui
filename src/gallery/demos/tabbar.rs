extern crate alloc;

#[cfg(feature = "std")]
use crate::app::plugins::StdInstantClockPlugin;
#[cfg(feature = "std")]
use crate::prelude::plugin::FpsSummaryPlugin;
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, TabBar, TabContent, Text, TextAlign};
use alloc::format;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct SelectionState {
    current: u8,
    previous: u8,
    changes: u32,
}

#[compose]
pub fn build_widgets() {
    let selection = Signal::new(SelectionState::default());
    let selection_text = selection.clone();
    let selection_action = selection.clone();

    let tab_page = style!(
        justify: JustifyContent::Center,
        padding: Padding::all(22),
        row_gap: 8,
        bg_color: ColorToken::SurfaceVariant
    );
    let tab_label = style!(
        font_size: 14,
        text_color: ColorToken::OnSurface,
        grow: 1,
        height: Dimension::FULL,
        paragraph: ParagraphStyle::label()
    );
    let page_heading = style!(
        height: 30,
        font_size: 22,
        text_color: ColorToken::OnSurface,
        paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
    );

    //~focus-start
    ui! {
        Column (
            style: StylePreset::EXPAND,
            align: AlignItems::Center,
            padding: Padding::all(16),
            row_gap: 10,
            bg_color: ColorToken::Surface
        ) {
            Text (
                text: ${
                    let state = selection_text.get();
                    format!(
                        "Tab {} · from {} · {} change{}", state.current + 1, state.previous + 1, state
                        .changes, if state.changes == 1 { "" } else { "s" }
                    )
                },
                id: "tabbar_selection_status",
                frame: (Dimension::FULL, 22),
                max_width: 480,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
            )
            TabBar (
                id: "tabbar_demo_tabs",
                frame: (Dimension::FULL, 44),
                max_width: 480,
                count: 3,
                indicator_height: Fixed::from_int(3)
            ) {
                Text ("Home", style: tab_label.clone())
                Text ("Search", style: tab_label.clone())
                Text ("Profile", style: tab_label)
            } on SelectionChanged {
                selection_action
                    .update(|state| {
                        state.current = event.new;
                        state.previous = event.old;
                        state.changes = state.changes.saturating_add(1);
                    });
            }
            Stack (
                style: (StylePreset::FILL_W, StylePreset::EXPAND),
                max_width: 480,
                clip_children: true,
                border_radius: 18
            ) {
                Column (style: tab_page.clone()) [
                    TabContent {
                        tab_bar: id("tabbar_demo_tabs"),
                        index: 0,
                    },
                ] {
                    Text ("Home", style: page_heading.clone())
                    Text (
                        "Active workspace overview.",
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
                Column (style: tab_page.clone()) [
                    TabContent {
                        tab_bar: id("tabbar_demo_tabs"),
                        index: 1,
                    },
                ] {
                    Text ("Search", style: page_heading.clone())
                    Text (
                        "Explore the current workspace.",
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
                Column (style: tab_page) [
                    TabContent {
                        tab_bar: id("tabbar_demo_tabs"),
                        index: 2,
                    },
                ] {
                    Text ("Profile", style: page_heading)
                    Text (
                        "Identity and preferences.",
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
            }
        }
    };
    //~focus-end
}

#[cfg(feature = "std")]
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.add_plugin(StdInstantClockPlugin)
        .add_plugin(FpsSummaryPlugin::default());
    crate::gallery::showcase_theme::install_sample(app);
    app.compose(parent, build_widgets());
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(480, 320);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::reactive::flush_signal_dirty;
    use crate::input::event::gesture::GestureEvent;
    use crate::ui::ComputedRect;
    use crate::ui::UiScope;
    use crate::ui::{Children, IdMap};

    #[test]
    fn compositions_register_ids_without_replacing_the_application_map() {
        type Composition = fn(&mut UiScope<'_>);
        let demos: [(Composition, &str); 3] = [
            (
                |cx| crate::gallery::demos::widgets::build_widgets()(cx),
                "widgets_list",
            ),
            (
                |cx| crate::gallery::demos::widgets_compact::build_widgets()(cx),
                "compact_widgets_list",
            ),
            (|cx| build_widgets()(cx), "tabbar_demo_tabs"),
        ];
        for (compose, id) in demos {
            let mut app = App::headless(480, 320);
            app.with_default_widgets();
            let root = app.spawn_root().id();
            let sentinel = app.world.spawn_empty();
            app.world
                .resource_mut::<IdMap>()
                .unwrap()
                .insert("existing_composition_id", sentinel);
            app.compose(root, compose);
            assert_eq!(
                app.world.find_by_id("existing_composition_id"),
                Some(sentinel)
            );
            assert!(
                app.world
                    .find_by_id(id)
                    .is_some_and(|entity| app.world.is_alive(entity))
            );
            assert!(
                app.world
                    .get::<Children>(root)
                    .is_some_and(|children| !children.0.is_empty())
            );
        }
    }

    #[test]
    fn build_widgets_smoke() {
        let mut app = App::headless(480, 320);
        app.with_default_widgets();
        let parent = app.spawn_root().layout(LayoutStyle::default()).id();
        app.compose(parent, build_widgets());
        let world = &mut app.world;
        assert!(
            world
                .get::<Children>(parent)
                .is_some_and(|c| !c.0.is_empty()),
        );
        let tabs = world.find_by_id("tabbar_demo_tabs").unwrap();
        assert!(
            crate::input::event::runtime::has_entity_listener::<
                crate::ui::widgets::tabbar::SelectionChanged,
            >(world, tabs)
            .unwrap()
        );
        world.insert(
            tabs,
            ComputedRect(Rect {
                x: Fixed::ZERO,
                y: Fixed::ZERO,
                w: Fixed::from_int(300),
                h: Fixed::from_int(40),
            }),
        );
        {
            crate::__macro_support::dispatch_entity_gesture(
                world,
                &GestureEvent::Tap {
                    x: Fixed::from_int(150),
                    y: Fixed::ZERO,
                    target: tabs,
                },
                100,
            )
            .unwrap();
            crate::__macro_support::flush_entity_events(world).unwrap();
        };
        flush_signal_dirty(world);
        let status = world.find_by_id("tabbar_selection_status").unwrap();
        let status_text = world.get::<Text>(status).unwrap().resolve(world.resource());
        assert!(
            status_text.contains("Tab 2 · from 1 · 1 change"),
            "{status_text}"
        );
    }
}

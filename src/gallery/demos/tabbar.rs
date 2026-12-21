extern crate alloc;

#[cfg(feature = "std")]
#[cfg(feature = "std")]
use crate::prelude::plugin::FpsSummaryPlugin;
use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, TabContent, Text};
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

    const TAB_PAGE: StylePreset = style!(
        justify: JustifyContent::Center,
        padding: 22,
        row_gap: 8,
        bg_color: ColorToken::SurfaceVariant
    );
    const TAB_LABEL: StylePreset<Text> = style!(
        font_size: 14,
        text_color: ColorToken::OnSurface,
        grow: 1,
        height: Dimension::FULL,
        paragraph: ParagraphStyle::label()
    );
    const PAGE_HEADING: StylePreset<Text> = style!(
        height: 30,
        font_size: 22,
        text_color: ColorToken::OnSurface,
        paragraph: ParagraphStyle::label_start()
    );

    //~focus-start
    ui! {
        Column (
            align: AlignItems::Center,
            padding: 16,
            gap: 10,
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
                paragraph: ParagraphStyle::label_start()
            )
            TabBar (
                id: "tabbar_demo_tabs",
                frame: (Dimension::FULL, 44),
                max_width: 480,
                count: 3,
                indicator_height: Fixed::from_int(3)
            ) {
                Text ("Home", style: TAB_LABEL)
                Text ("Search", style: TAB_LABEL)
                Text ("Profile", style: TAB_LABEL)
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
                Column (style: TAB_PAGE) [
                    TabContent {
                        tab_bar: id("tabbar_demo_tabs"),
                        index: 0,
                    },
                ] {
                    Text ("Home", style: PAGE_HEADING)
                    Text (
                        "Active workspace overview.",
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
                Column (style: TAB_PAGE) [
                    TabContent {
                        tab_bar: id("tabbar_demo_tabs"),
                        index: 1,
                    },
                ] {
                    Text ("Search", style: PAGE_HEADING)
                    Text (
                        "Explore the current workspace.",
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
                Column (style: TAB_PAGE) [
                    TabContent {
                        tab_bar: id("tabbar_demo_tabs"),
                        index: 2,
                    },
                ] {
                    Text ("Profile", style: PAGE_HEADING)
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
    app.add_plugin(FpsSummaryPlugin::default());
    crate::gallery::showcase_theme::install_sample(app);
    app.compose(parent, build_widgets());
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(480, 320);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/tabbar.rs"]
mod tests;

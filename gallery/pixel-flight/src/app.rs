use crate::{
    Profile,
    gameplay::{FlightModel, FlightModelHandle},
};
use mirui::{
    input::event::{
        input::Key,
        lifecycle::{HostFocusChanged, HostVisibilityChanged},
    },
    prelude::*,
};
use mirui_sprite_stack::SpriteStackPlugin;

mod dials;
pub(crate) mod input;
mod pad;
mod ticket;
mod view;
use input::{flight_view_state, focus, key, visibility};
use view::build_widgets;

#[doc = " Install the flight scene and its standard keyboard and pointer controls."]
pub fn setup_app<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    parent: Entity,
) -> FlightModelHandle {
    setup_profile(app, parent, Profile::Desktop)
}

pub fn setup_compact_app<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    parent: Entity,
) -> FlightModelHandle {
    setup_profile(app, parent, Profile::Compact)
}

fn setup_profile<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    parent: Entity,
    profile: Profile,
) -> FlightModelHandle {
    if profile == Profile::Compact {
        app.require_text_layout_capacity(mirui::text::TextLayoutCapacity {
            layout_slots: 10,
            measurements: 16,
            lines: 12,
            runs: 12,
            glyphs: 96,
            carets: 116,
            workspace: mirui::text::WorkspaceCapacity {
                runs: 4,
                glyphs: 36,
                scratch_glyphs: 36,
                lines: 4,
            },
        })
        .expect("register compact flight hint layout");
    }
    let (width, height) = app.viewport().logical_size();
    let model = app
        .add_model(if profile == Profile::Desktop {
            FlightModel::new(width, height)
        } else {
            FlightModel::with_profile(width, height, profile)
        })
        .finish();
    app.add_plugin(SpriteStackPlugin);
    app.add_resource(ticket::Postcards::open());
    app.with_widget(flight_view_state::view())
        .with_widget(ticket::render::view())
        .with_widget(ticket::badge::view());
    app.on_event(Key::EVENT, key::callback(model.clone()));
    app.on_event(HostFocusChanged::EVENT, focus::callback(model.clone()));
    app.on_event(
        HostVisibilityChanged::EVENT,
        visibility::callback(model.clone()),
    );
    app.compose(parent, build_widgets(model.clone(), profile));
    model
}
#[cfg(test)]
#[path = "../tests/unit/app.rs"]
mod tests;

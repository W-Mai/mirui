//! Preloaded binary `.mirx` voxel asset handle exposed to dynamic `mirvm` modules.
//!
//! All 2.5D scene setup (canyon runway `HeightField`, `StackStage`, `StackVisual`
//! mounting, camera, and pose updates) lives in the user-editable `flight_pid.rs`
//! module and is compiled live by `mircc`.

use mirui::app::{App, RendererFactory};
use mirui::core::cache::Handle;
use mirui::surface::Surface;
use mirui_sprite_stack::{SpriteStackAsset, SpriteStackPlugin};

const JET_MIRX: &[u8] = include_bytes!("../../../../gallery/pixel-flight/assets/jet.mirx");

/// Read-only preloaded voxel assets exposed to `mirvm` dynamic modules.
#[mirui::native(opaque, resource, namespace = "mirui_playground")]
#[derive(Clone)]
pub struct FlightAssets {
    jet: Handle<SpriteStackAsset>,
}

#[mirui::native]
impl FlightAssets {
    /// Preloaded voxel fighter jet sprite-stack asset (`jet.mirx`).
    pub fn jet(&self) -> Handle<SpriteStackAsset> {
        self.jet.clone()
    }
}

mirui::native_manifest! {
    pub PlaygroundFlightApi;
    namespace = "mirui_playground";
    mount = "mirui_playground";
    version = 1;
    types: [
        crate::flight_stage::FlightAssets,
    ];
    impls: [
        crate::flight_stage::FlightAssets,
    ];
    resources: [
        crate::flight_stage::FlightAssets,
    ];
}

/// Install `SpriteStackPlugin` and preload the binary `jet.mirx` voxel asset.
pub fn install_flight_stage<S: Surface, F: RendererFactory<S>>(
    app: &mut App<S, F>,
) -> Result<(), String> {
    app.add_plugin(SpriteStackPlugin);
    let jet = Handle::new(
        SpriteStackAsset::from_mirx(JET_MIRX).map_err(|err| format!("load jet.mirx: {err}"))?,
    );
    app.add_resource(FlightAssets { jet });
    Ok(())
}

//! Layered sprites stored in a MIRX image atlas.
//!
//! Register `view()` once and share the loaded `SpriteStackAsset` between widgets.
//! `yaw` and `pitch` are degrees. A positive pitch looks down onto the layers.
#![no_std]

extern crate alloc;
#[cfg(any(test, all(feature = "parallel", not(target_arch = "wasm32"))))]
extern crate std;
#[cfg(all(test, feature = "widget"))]
mirui_test_support::install_tracking_allocator!();
#[cfg(all(test, feature = "widget"))]
use mirui_test_support::alloc_track as allocations;

pub mod format;
pub use format::{OrthoShell, OrthoShellLevel, PreparedSpriteStack, SparseLevel, StackSample};

#[cfg(feature = "widget")]
mod asset;
#[cfg(feature = "widget")]
mod generated;
#[cfg(feature = "widget")]
pub mod raster;
#[cfg(feature = "widget")]
pub use raster::{CameraPoint, SolidStack};
#[cfg(feature = "widget")]
mod widget;

#[cfg(feature = "widget")]
pub use asset::{SpriteStackAsset, SpriteStackAssets, SpriteStackError, SpriteStackReaderExt};
#[cfg(feature = "widget")]
pub use generated::{GeneratedError, GeneratedLevel, GeneratedStackAsset};
#[cfg(feature = "widget")]
pub use widget::props as prop;
#[cfg(feature = "widget")]
pub use widget::{LayerSpacing, SpriteStack, view};

#[cfg(feature = "widget")]
mod geometry;
#[cfg(feature = "widget")]
mod terrain;
#[cfg(feature = "widget")]
pub use geometry::{Geometry, Pose};
#[cfg(feature = "widget")]
mod stage;
#[cfg(feature = "widget")]
pub use stage::{StackStage, StackStageCommands, StackStageHandle, StageCommands};
#[cfg(feature = "widget")]
mod visual;
#[cfg(feature = "widget")]
pub use terrain::{
    HeightField, HeightFieldHandle, HeightFieldOwned, TerrainCell, TerrainError, TerrainGrid,
};
#[cfg(feature = "widget")]
pub use visual::{LayerEntrance, SampledStyle, SampledVisual, StackVisual, StackVisualInput};

#[cfg(feature = "widget")]
mod viewport;
#[cfg(feature = "widget")]
pub use viewport::{
    Camera, ContentFrame, FrameContent, FrameSize, ProjectedPoint, Resolution, SpriteStackPlugin,
    StackViewport, TerrainMember, TerrainTarget, ViewProjection, ViewportCamera, ViewportContent,
    ViewportOutput, ViewportOverlay, ViewportResolution, ViewportStage, WorldCamera, WorldRay,
};

/// Native API description and VM thunks of this crate for dynamic modules.
#[cfg(feature = "widget")]
mod native_api {
    mirui::native_manifest! {
        pub SpriteStackApi;
        version = 1;
        types: [
            crate::asset::SpriteStackAsset,
            crate::asset::SpriteStackAssets,
            crate::generated::GeneratedStackAsset,
            crate::geometry::Pose,
            crate::geometry::Geometry,
            crate::viewport::Camera,
            crate::viewport::draw::projection::ProjectedPoint,
            crate::viewport::draw::projection::WorldRay,
            crate::viewport::resolution::FrameSize,
            crate::viewport::resolution::Resolution,
            crate::viewport::StackViewport,
            crate::widget::LayerSpacing,
            crate::widget::SpriteStack,
            crate::raster::CameraPoint,
            crate::raster::Projection,
            crate::raster::sprites::SpritePaint,
            crate::raster::sprites::StackTransform,
            crate::terrain::TerrainError,
            crate::terrain::TerrainGrid,
            crate::terrain::TerrainCell,
            crate::visual::sampled::LayerEntrance,
            crate::visual::sampled::SampledStyle,
            crate::visual::StackVisual,
            crate::visual::SampledVisual,
            crate::visual::StackVisualInput,
        ];
        impls: [
            crate::asset::SpriteStackAssets,
            crate::generated::GeneratedStackAsset,
            crate::geometry::Pose,
            crate::geometry::Default_for_Pose,
            crate::geometry::From_Handle_SpriteStackAsset_for_Geometry,
            crate::geometry::From_GeneratedStackAsset_for_Geometry,
            crate::geometry::From_HeightFieldHandle_for_Geometry,
            crate::widget::SpriteStack,
            crate::viewport::Camera,
            crate::viewport::Default_for_Camera,
            crate::viewport::draw::projection::WorldRay,
            crate::viewport::resolution::Resolution,
            crate::viewport::resolution::FrameSize,
            crate::raster::CameraPoint,
            crate::raster::Projection,
            crate::terrain::TerrainGrid,
            crate::visual::StackVisual,
            crate::visual::From_StackVisual_for_StackVisualInput,
            crate::visual::From_SampledVisual_for_StackVisualInput,
        ];
        resources: [
            crate::asset::SpriteStackAssets,
        ];
        commands: [
            crate::stage::commands::StageCommands,
        ];
        widgets: [
            crate::widget::SpriteStack,
            crate::viewport::StackViewport,
        ];
        models: [
            crate::stage::StackStage,
            crate::terrain::HeightField,
        ];
        assets: [
            crate::asset::SpriteStackAsset,
        ];
    }
}

#[cfg(feature = "widget")]
pub use native_api::SpriteStackApi;

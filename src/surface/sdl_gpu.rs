//! SDL GPU surface (platform bridge).
//!
//! The `SdlGpuSurface` type and the renderer that drives it live together
//! in [`crate::render::sdl_gpu`] because they share an `sdl2::Canvas`
//! handle. This file re-exports the platform side so user code can write
//! `use mirui::surface::sdl_gpu::SdlGpuSurface`.
pub use crate::render::sdl_gpu::{
    SdlGpuDriver, SdlGpuError, SdlGpuRendererFactory, SdlGpuSurface, SdlGpuSurfaceBuilder,
};

//! IMAGE surface vocabulary independent of byte coding.
//!
//! Logical dimensions remain unchanged when a backend needs padded storage:
//!
//! ```
//! use mirx::{types::ByteAlignment, image::{ColorDescription, SampleLayout, SurfaceDescriptor, SurfaceRequirements}};
//!
//! let surface = SurfaceDescriptor::new(
//!     319, 181, SampleLayout::RGBA8888, ColorDescription::SRGB,
//! ).unwrap();
//! let plan = surface.memory_plan(
//!     SurfaceRequirements::new()
//!         .with_base_alignment(ByteAlignment::new(64).unwrap())
//!         .with_plane_alignment(ByteAlignment::new(64).unwrap())
//!         .with_width_multiple(64)
//!         .with_stride_multiple(64),
//! ).unwrap();
//! let plane = plan.plane(0).unwrap();
//! assert_eq!(surface.width(), 319);
//! assert_eq!(plane.allocation_width(), 320);
//! assert_eq!(plane.stride(), 1280);
//! assert_eq!(plan.buffer_requirements().base_alignment(), 64);
//! ```
//!
//! Borrowed surfaces can be inspected before serialization:
//!
//! ```
//! use mirx::image::{ColorDescription, RawImageAsset, SampleLayout, SurfaceDescriptor};
//!
//! let surface = SurfaceDescriptor::new(
//!     2, 2, SampleLayout::NV12, ColorDescription::BT709_YUV_LIMITED,
//! ).unwrap();
//! let y = [16; 4];
//! let uv = [128; 2];
//! let view = RawImageAsset::new(surface, &[&y, &uv]).view().unwrap();
//! assert_eq!(view.plane(0).unwrap().bytes(), y);
//! assert_eq!(view.plane(1).unwrap().memory().stride(), 2);
//! let bytes = view.encode().unwrap();
//! assert!(view.matches_payload(&bytes).unwrap());
//! ```

#[cfg(test)]
#[path = "../../tests/unit/image/test_support.rs"]
pub(crate) mod test_support;

pub use crate::format::ColorFormat;
pub use crate::media::index::{UnitIndex, UnitIndexError, UnitRanges};
pub use crate::media::selection::{SelectedUnits, UnitSelection, UnitSelectionError};
pub use crate::payload::image::{
    FlatImageAsset, FlatImageView, ImageAssetEncodeError, ImagePayloadError,
};

mod access;
mod atlas;
mod borrowed;
mod color;
mod color_table;
pub(crate) use color_table::ColorTableError;
mod coverage;
mod encode;
mod encoded;
mod execution;
pub(crate) use encoded::Preflight as RasterPreflight;
pub(crate) use encoded::StoragePlan as EncodedStoragePlan;
pub(crate) use encoded::{CodingRecords, EncodedSections, GroupRecords, GroupSource};
mod grid;
mod layout;
mod math;
mod memory;
mod plan;
mod raw_layout;
mod raw_scan;
mod reference;
mod region;
pub(crate) mod samples;
mod surface;
mod units;
mod view;

pub use crate::reader::ImageWithCodec;
pub use access::AccessCapabilities;
pub(crate) use atlas::ATLAS_REGION_LEN;
pub use atlas::{AtlasMap, AtlasMapError, AtlasRegions};
pub use borrowed::{
    ImageSource, PlaneAccessError, PlaneRows, SurfaceCopyError, SurfacePlanes, SurfaceView,
};
pub use color::{
    ChromaSiting, ColorDescription, ColorDescriptionError, ColorMatrix, ColorPrimaries, ColorRange,
    TransferFunction,
};
pub use coverage::{CoverageBudget, CoverageError};
pub use encode::{ImageEncodeError, RawImageAsset};
pub use encoded::{
    DecodeError, EncodedImageAsset, EncodedImageError, EncodedImageLayout, EncodedImageScan,
    EncodedImageView, ImageDecodePlan, ImageGroupIter, ImageGroupLayout, ImageGroups,
    ImageValidation,
};
pub(crate) use encoded::{Preflight, plan_unit_with_codec, split_unit_workspace};
pub use execution::{
    CacheSync, DecodeExecution, DecodeRequest, DecodeRequestError, MemoryPlacement,
};
pub use grid::{Region, RegionError, TileGrid, TileGridError, Tiles};
pub use layout::{PlaneGeometries, PlaneGeometry, PlaneRole, SampleLayout};
pub(crate) use memory::PLANE_RECORD_LEN;
pub use memory::{
    PlaneMemoryBuilder, PlaneMemoryError, PlaneMemoryFlags, PlaneMemoryLayout,
    PlaneMemoryRecordError,
};
pub use plan::{
    BufferRequirementError, BufferRequirements, SurfaceMemoryPlan, SurfaceMemoryPlanes,
    SurfacePlanError, SurfaceRequirements,
};
pub use raw_layout::RawImageLayout;
pub use raw_scan::RawImageScan;
pub use reference::{ImageReadError, ImageView};
pub use region::RegionMemoryPlan;
pub use samples::read_index_at;
pub(crate) use surface::SURFACE_RECORD_LEN;
pub use surface::{SurfaceDescriptor, SurfaceError, SurfaceFlags, SurfaceRecordError};
pub use units::{
    DecodeUnitRef, DecodeUnits, DecodedUnit, EncodedGroupError, GroupPlanes, ReferenceMode,
    RegionUnits, UnitDecodeError, UnitDecodePlan, UnitGroup, UnitGroupBuilder, UnitGroupError,
    UnitMemoryPlan, UnitPlane, UnitPlanes,
};
pub(crate) use units::{GroupSelection, UNIT_GROUP_RECORD_LEN, UnitGroupRecord};
#[allow(unused_imports)]
pub(crate) use view::RawImageView;
pub use view::{RawImageViewError, SurfacePlane};

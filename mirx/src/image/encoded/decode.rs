use super::{EncodedImageError, ImageGroups, preflight::Preflight};
use crate::coding::{BuiltInCodecs, CodecUnitBudget, UnitCodec, UnitCodecError};
use crate::image::units::{DecodedUnit, ScalarProfile};
use crate::{
    ByteAlignment, PayloadLimits,
    image::{
        BufferRequirementError, BufferRequirements, CacheSync, DecodeRequest, DecodeRequestError,
        RegionMemoryPlan, SurfaceMemoryPlan, SurfacePlanError, SurfaceRequirements, SurfaceView,
    },
};

mod region;
use region::DecodeScope;

pub(crate) fn unit_workspace_bytes(
    unit_bytes: u32,
    codec_workspace: usize,
    alignment: ByteAlignment,
) -> Option<u32> {
    if codec_workspace == 0 {
        return Some(unit_bytes);
    }
    let align = alignment.get();
    let aligned_unit = unit_bytes.checked_add(align - 1)? & !(align - 1);
    let extra = u32::try_from(codec_workspace).ok()?;
    aligned_unit.checked_add(extra)
}

pub(crate) fn split_unit_workspace(
    workspace: &mut [u8],
    unit_bytes: usize,
    codec_workspace: usize,
    alignment: ByteAlignment,
) -> Result<(&mut [u8], &mut [u8]), BufferRequirementError> {
    if codec_workspace == 0 {
        if workspace.len() < unit_bytes {
            return Err(BufferRequirementError::TooSmall {
                needed: unit_bytes,
                available: workspace.len(),
            });
        }
        return Ok((&mut workspace[..unit_bytes], &mut []));
    }
    let align = usize::try_from(alignment.get()).expect("u32 fits usize");
    let scratch_start = unit_bytes
        .checked_add(align - 1)
        .map(|v| v & !(align - 1))
        .ok_or(BufferRequirementError::TooSmall {
            needed: usize::MAX,
            available: workspace.len(),
        })?;
    let total =
        scratch_start
            .checked_add(codec_workspace)
            .ok_or(BufferRequirementError::TooSmall {
                needed: usize::MAX,
                available: workspace.len(),
            })?;
    if workspace.len() < total {
        return Err(BufferRequirementError::TooSmall {
            needed: total,
            available: workspace.len(),
        });
    }
    let (head, tail) = workspace.split_at_mut(scratch_start);
    Ok((&mut head[..unit_bytes], &mut tail[..codec_workspace]))
}

pub(crate) fn plan_unit_with_codec<C: UnitCodec + ?Sized>(
    unit: crate::image::DecodeUnitRef<'_>,
    unit_memory: crate::image::UnitMemoryPlan,
    codec: &C,
    alignment: ByteAlignment,
) -> Result<(u32, u64), UnitCodecError> {
    if let Some(budget) = codec.plan_unit(unit, unit_memory) {
        let CodecUnitBudget {
            workspace_bytes,
            extra_work,
        } = budget?;
        let needed = unit_workspace_bytes(unit_memory.byte_len(), workspace_bytes, alignment)
            .ok_or(UnitCodecError::WorkspaceTooSmall)?;
        return Ok((needed, extra_work));
    }
    let profile = ScalarProfile::for_unit(unit).expect("preflighted scalar profile");
    let profile_work = profile
        .extra_work(unit_memory)
        .expect("preflighted profile work");
    Ok((unit_memory.byte_len(), profile_work))
}

/// Scalar image reconstruction using one reusable caller-owned unit buffer.
///
/// Requested units and DATA integrity are preflighted. Prepared group slots and input
/// remain borrowed; no per-unit plan array or decoded storage is allocated.
#[derive(Clone, Copy, Debug)]
pub struct ImageDecodePlan<'a, 'g> {
    groups: ImageGroups<'a, 'g>,
    memory: RegionMemoryPlan,
    scope: DecodeScope,
    request: DecodeRequest,
    workspace: BufferRequirements,
    units: u64,
    work: u64,
    input_bytes: u64,
    input_alignment: ByteAlignment,
    input_addresses_aligned: bool,
    checksum_bytes: u64,
}

impl<'a, 'g> ImageGroups<'a, 'g> {
    /// Preflights every scalar unit and plans complete image reconstruction.
    ///
    /// Group preparation has already validated exact coverage. This work budget
    /// covers output initialization, complete DATA checksums, unit preflight,
    /// execution-time re-preflight/replay and placement. The decoded-byte limit
    /// applies to one tight unit; the final allocation is bounded by checked
    /// geometry and the work budget. No decoded bytes or plan array are allocated.
    ///
    /// ```
    /// use mirx::{reader::PayloadLimits, coding::Rle, image::{ColorDescription,
    ///     EncodedImageAsset, EncodedImageView, SampleLayout,
    ///     SurfaceDescriptor, SurfaceRequirements}};
    /// let surface = SurfaceDescriptor::new(4, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    /// let bytes = EncodedImageAsset::new(surface, Rle::new().record(), &[0x87, 42]).encode().unwrap();
    /// let image = EncodedImageView::open(&bytes).unwrap();
    /// let mut slots = [None];
    /// let groups = image.groups_into(&mut slots, &PayloadLimits::EMBEDDED).unwrap();
    /// let plan = groups.decode_plan(SurfaceRequirements::new().with_stride_multiple(8),
    ///     &PayloadLimits::EMBEDDED).unwrap();
    /// assert_eq!(plan.memory_plan().byte_len(), 16);
    /// assert_eq!(plan.workspace_requirements().byte_len(), 8);
    /// let mut output = [0; 16];
    /// let mut workspace = [0; 8];
    /// let decoded = plan.decode_into(&mut output, &mut workspace).unwrap();
    /// assert_eq!(decoded.plane(0).unwrap().row(1).unwrap(), Some(&[42; 4][..]));
    /// ```
    pub fn decode_plan(
        self,
        requirements: SurfaceRequirements,
        limits: &PayloadLimits,
    ) -> Result<ImageDecodePlan<'a, 'g>, DecodeError> {
        self.decode_plan_for_with(&BuiltInCodecs, DecodeRequest::new(requirements), limits)
    }

    /// Preflights every unit using `codec` (falling back to built-in scalar codecs
    /// whenever `codec.plan_unit` returns `None`) and plans complete reconstruction.
    pub fn decode_plan_with<C: UnitCodec + ?Sized>(
        self,
        codec: &C,
        requirements: SurfaceRequirements,
        limits: &PayloadLimits,
    ) -> Result<ImageDecodePlan<'a, 'g>, DecodeError> {
        self.decode_plan_for_with(codec, DecodeRequest::new(requirements), limits)
    }

    /// Preflights complete reconstruction for explicit execution and memory policy.
    ///
    /// The built-in decoder accepts reconstruction into CPU-accessible output.
    /// Memory-mapped Flash is admitted as input, and coherent or explicitly
    /// synchronized shared memory is admitted for input, output, and workspace.
    /// Compute and direct-upload requests are rejected before image preflight.
    pub fn decode_plan_for(
        self,
        request: DecodeRequest,
        limits: &PayloadLimits,
    ) -> Result<ImageDecodePlan<'a, 'g>, DecodeError> {
        self.decode_plan_for_with(&BuiltInCodecs, request, limits)
    }

    /// Preflights complete reconstruction for explicit execution/memory policy
    /// using `codec`. The returned [`ImageDecodePlan`] stays `Copy` and carries
    /// no reference to `codec`; pass `&mut codec` to [`ImageDecodePlan::decode_into_with`].
    pub fn decode_plan_for_with<C: UnitCodec + ?Sized>(
        self,
        codec: &C,
        request: DecodeRequest,
        limits: &PayloadLimits,
    ) -> Result<ImageDecodePlan<'a, 'g>, DecodeError> {
        request
            .validate_reconstruction()
            .map_err(DecodeError::Request)?;
        let mut preflight = Preflight::new(limits, self.len()).map_err(DecodeError::Image)?;
        let memory = self
            .image()
            .surface()
            .memory_plan(request.requirements())
            .map_err(DecodeError::Memory)?;
        preflight
            .spend(u64::from(memory.byte_len()) + u64::from(self.image.checksum_bytes))
            .map_err(DecodeError::Image)?;
        let mut workspace = 0u32;
        let mut input_bytes = 0u64;
        let mut input_alignment = ByteAlignment::ONE;
        let mut input_addresses_aligned = true;
        for (index, group) in self.iter().enumerate() {
            preflight
                .group_with(index, group, codec)
                .map_err(DecodeError::Image)?;
            for unit in group.iter() {
                input_alignment = input_alignment.max(unit.input_alignment());
                input_addresses_aligned &= unit.data_address_is_aligned();
                let unit_memory = unit
                    .memory_plan(SurfaceRequirements::new())
                    .expect("preflighted unit geometry");
                let (needed_ws, profile_work) =
                    plan_unit_with_codec(unit, unit_memory, codec, request.workspace_alignment())
                        .map_err(DecodeError::Codec)?;
                workspace = workspace.max(needed_ws);
                input_bytes += unit.data().len() as u64;
                preflight
                    .spend_replay(
                        unit.data().len(),
                        unit_memory.sample_byte_len(),
                        profile_work,
                    )
                    .map_err(DecodeError::Image)?;
            }
        }
        self.image().validate_data().map_err(DecodeError::Image)?;
        Ok(ImageDecodePlan {
            groups: self,
            memory: RegionMemoryPlan::whole(memory),
            scope: DecodeScope::Whole,
            request,
            workspace: BufferRequirements::new(workspace, request.workspace_alignment())
                .map_err(DecodeError::Memory)?,
            units: preflight.total_units(),
            work: preflight.work(),
            input_bytes,
            input_alignment,
            input_addresses_aligned,
            checksum_bytes: u64::from(self.image.checksum_bytes),
        })
    }
}

impl<'a> ImageDecodePlan<'a, '_> {
    pub const fn request(self) -> DecodeRequest {
        self.request
    }

    /// Cache action the caller must complete before planning or replaying input.
    pub const fn input_sync(self) -> CacheSync {
        self.request.input_sync()
    }

    /// Cache action the caller must complete before a device consumes output.
    pub const fn output_sync(self) -> CacheSync {
        self.request.output_sync()
    }

    pub const fn memory_plan(self) -> SurfaceMemoryPlan {
        self.memory.memory_plan()
    }

    /// Exact original region and its independently aligned output allocation.
    pub const fn region_plan(self) -> RegionMemoryPlan {
        self.memory
    }

    /// Selected encoded bytes, excluding alignment gaps and metadata.
    pub const fn input_byte_len(self) -> u64 {
        self.input_bytes
    }

    /// Maximum alignment promised for selected encoded unit starts.
    pub const fn input_alignment(self) -> ByteAlignment {
        self.input_alignment
    }

    /// Whether selected encoded unit starts satisfy their promise in this slice.
    ///
    /// Scalar reconstruction does not require this property. Direct device paths
    /// must not substitute this runtime check for file-relative alignment.
    pub const fn input_addresses_are_aligned(self) -> bool {
        self.input_addresses_aligned
    }

    /// Actual DATA checksum bytes, including required partition expansion.
    pub const fn checksum_byte_len(self) -> u64 {
        self.checksum_bytes
    }

    /// Largest tight selected unit, reused during execution; scalar alignment is one.
    /// A whole-image encoded stream requires whole-image staging with this path.
    pub const fn workspace_requirements(self) -> BufferRequirements {
        self.workspace
    }

    pub const fn unit_count(self) -> u64 {
        self.units
    }

    /// Charged preparation and execution work, excluding prior group preparation.
    pub const fn work(self) -> u64 {
        self.work
    }

    /// Reconstructs the requested samples after validating both caller buffers.
    ///
    /// Binding errors leave output and workspace unchanged. Successful output
    /// has zero physical padding; both buffer suffixes are preserved. Immutable
    /// preflighted input is rechecked/replayed within the planned work bound.
    /// Samples borrow output; an indexed palette stays borrowed from the source.
    pub fn decode_into<'output>(
        self,
        output: &'output mut [u8],
        workspace: &mut [u8],
    ) -> Result<SurfaceView<'output>, DecodeError>
    where
        'a: 'output,
    {
        self.decode_into_with(&mut BuiltInCodecs, output, workspace)
    }

    /// Reconstructs the requested samples using `codec` (falling back to built-in
    /// scalar decoders when `codec.plan_unit` returns `None`).
    pub fn decode_into_with<'output, C: UnitCodec + ?Sized>(
        self,
        codec: &mut C,
        output: &'output mut [u8],
        workspace: &mut [u8],
    ) -> Result<SurfaceView<'output>, DecodeError>
    where
        'a: 'output,
    {
        let memory = self.memory_plan();
        memory
            .buffer_requirements()
            .validate(output)
            .map_err(DecodeError::Output)?;
        self.workspace
            .validate(workspace)
            .map_err(DecodeError::Workspace)?;
        let output = &mut output[..memory.byte_len() as usize];
        output.fill(0);
        let ws_align = self.request.workspace_alignment();
        for group in self.groups.iter() {
            for unit in self.scope.units(group, self.memory) {
                let unit_memory = unit
                    .memory_plan(SurfaceRequirements::new())
                    .expect("immutable preflighted unit geometry");
                if let Some(budget_res) = codec.plan_unit(unit, unit_memory) {
                    let budget = budget_res.map_err(DecodeError::Codec)?;
                    let unit_len = unit_memory.byte_len() as usize;
                    let (unit_out, codec_ws) =
                        split_unit_workspace(workspace, unit_len, budget.workspace_bytes, ws_align)
                            .map_err(DecodeError::Workspace)?;
                    codec
                        .decode_unit(unit, unit_memory, None, unit_out, codec_ws)
                        .map_err(DecodeError::Codec)?;
                    let decoded = DecodedUnit::from_bytes(unit_memory, unit_out);
                    decoded
                        .copy_region_into(output, self.memory)
                        .expect("validated unit placement");
                } else {
                    let plan = unit
                        .decode_plan(SurfaceRequirements::new())
                        .map_err(|error| {
                            DecodeError::Image(EncodedImageError::Unit {
                                group: 0,
                                ordinal: 0,
                                error,
                            })
                        })?;
                    let decoded = plan
                        .decode_into(workspace)
                        .expect("validated unit workspace");
                    decoded
                        .copy_region_into(output, self.memory)
                        .expect("validated unit placement");
                }
            }
        }
        Ok(SurfaceView::from_plan(
            memory,
            output,
            self.groups.image().color_table(),
        ))
    }
}

/// Unsupported image execution, exhausted limits, or invalid caller storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum DecodeError {
    Request(DecodeRequestError),
    Image(EncodedImageError),
    Memory(SurfacePlanError),
    Output(BufferRequirementError),
    Workspace(BufferRequirementError),
    Codec(UnitCodecError),
}

#[cfg(test)]
#[path = "../../../tests/unit/image/encoded/decode/tests.rs"]
mod tests;

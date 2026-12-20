use crate::coding::CodingId;
use crate::image::{DecodeUnitRef, SurfaceView, UnitMemoryPlan};

/// Additional scratch workspace and work budget claimed by a custom [`UnitCodec`]
/// for decoding one unit.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CodecUnitBudget {
    /// Extra scratch bytes required in `workspace` beyond the unit's own output
    /// buffer (`memory.byte_len()`). Set to `0` when decoding directly into `output`.
    pub workspace_bytes: usize,
    /// Extra computational work units charged against `PayloadLimits::max_raster_work()`.
    pub extra_work: u64,
}

impl CodecUnitBudget {
    /// No additional scratch workspace and no extra work beyond unit I/O bytes.
    pub const ZERO: Self = Self {
        workspace_bytes: 0,
        extra_work: 0,
    };
}

/// Failure reported by a custom or hardware-accelerated [`UnitCodec`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum UnitCodecError {
    UnsupportedCoding(CodingId),
    InvalidParameters,
    InvalidData,
    ReferenceRequired,
    OutputTooSmall,
    WorkspaceTooSmall,
    DecodeFailed,
}

impl core::fmt::Display for UnitCodecError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedCoding(id) => write!(f, "unsupported coding {id}"),
            Self::InvalidParameters => f.write_str("invalid codec parameters"),
            Self::InvalidData => f.write_str("invalid coded unit data"),
            Self::ReferenceRequired => f.write_str("previous frame reference is required"),
            Self::OutputTooSmall => f.write_str("unit output buffer too small"),
            Self::WorkspaceTooSmall => f.write_str("unit codec workspace too small"),
            Self::DecodeFailed => f.write_str("unit codec decode failed"),
        }
    }
}

impl core::error::Error for UnitCodecError {}

/// Zero-overhead static plugin hook for private [`CodingId`] streams and hardware
/// decoders (DMA / DSP / JPEG / vendor codecs).
///
/// Implementors inspect units in [`plan_unit`](Self::plan_unit) (returning `None`
/// to fall back to MIRX's built-in scalar decoders, or `Some(Ok(budget))` to claim
/// a private coding or override a built-in coding with hardware acceleration) and
/// execute reconstruction in [`decode_unit`](Self::decode_unit) with `&mut self`
/// so bare-metal peripherals can be driven directly without `RefCell` or `unsafe`.
pub trait UnitCodec {
    /// Validates and claims a unit during preflight/planning.
    ///
    /// - Return `None` to decline the unit and delegate to MIRX's built-in scalar decoder.
    /// - Return `Some(Ok(budget))` to handle this unit in [`decode_unit`](Self::decode_unit).
    /// - Return `Some(Err(err))` to reject the unit during preflight.
    fn plan_unit(
        &self,
        unit: DecodeUnitRef<'_>,
        memory: UnitMemoryPlan,
    ) -> Option<Result<CodecUnitBudget, UnitCodecError>>;

    /// Decodes a unit previously claimed by [`plan_unit`](Self::plan_unit).
    ///
    /// `output` is validated to at least `memory.byte_len()` bytes; `workspace`
    /// is disjoint from `output` and validated to at least `budget.workspace_bytes`
    /// bytes. When a decoder produces tightly packed samples in `workspace`, call
    /// [`UnitMemoryPlan::expand_tight_into`] to expand rows and clear padding into `output`.
    fn decode_unit(
        &mut self,
        unit: DecodeUnitRef<'_>,
        memory: UnitMemoryPlan,
        reference: Option<SurfaceView<'_>>,
        output: &mut [u8],
        workspace: &mut [u8],
    ) -> Result<(), UnitCodecError>;
}

impl<C: UnitCodec + ?Sized> UnitCodec for &mut C {
    #[inline]
    fn plan_unit(
        &self,
        unit: DecodeUnitRef<'_>,
        memory: UnitMemoryPlan,
    ) -> Option<Result<CodecUnitBudget, UnitCodecError>> {
        (**self).plan_unit(unit, memory)
    }

    #[inline]
    fn decode_unit(
        &mut self,
        unit: DecodeUnitRef<'_>,
        memory: UnitMemoryPlan,
        reference: Option<SurfaceView<'_>>,
        output: &mut [u8],
        workspace: &mut [u8],
    ) -> Result<(), UnitCodecError> {
        (**self).decode_unit(unit, memory, reference, output, workspace)
    }
}

/// Zero-sized default codec hook that declines every unit and delegates solely to
/// MIRX's built-in scalar codecs with zero binary-size or runtime overhead.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BuiltInCodecs;

impl UnitCodec for BuiltInCodecs {
    #[inline(always)]
    fn plan_unit(
        &self,
        _unit: DecodeUnitRef<'_>,
        _memory: UnitMemoryPlan,
    ) -> Option<Result<CodecUnitBudget, UnitCodecError>> {
        None
    }

    #[inline(always)]
    fn decode_unit(
        &mut self,
        _unit: DecodeUnitRef<'_>,
        _memory: UnitMemoryPlan,
        _reference: Option<SurfaceView<'_>>,
        _output: &mut [u8],
        _workspace: &mut [u8],
    ) -> Result<(), UnitCodecError> {
        unreachable!("BuiltInCodecs never claims any unit in plan_unit")
    }
}

//! Verification and runtime execution error types for `mirvm`.

use mirui::ui::property::schema_dispatch::PropDispatchError;
use mirui_schema::prop::PropId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VerifyError {
    Truncated,
    BadMagic,
    UnsupportedVersion { major: u16, minor: u16 },
    AbiFingerprintMismatch { expected: u64, found: u64 },
    ChecksumMismatch { expected: u32, actual: u32 },
    CapabilityDenied { required: u32, allowed: u32 },
    InvalidSectionTable,
    SectionOutOfBounds { section: u16 },
    InvalidUtf8 { string_index: u16 },
    UnalignedCode { fn_index: u16 },
    InvalidOpcode { fn_index: u16, pc: u32, opcode: u8 },
    JumpOutOfBounds { fn_index: u16, pc: u32, target: u16 },
    StackOverflow { fn_index: u16, depth: u16 },
    StackUnderflow { fn_index: u16, pc: u32 },
    LocalOutOfBounds { fn_index: u16, local: u8 },
    ConstOutOfBounds { fn_index: u16, index: u16 },
    FunctionOutOfBounds { fn_index: u16, target: u16 },
    ImportOutOfBounds { fn_index: u16, index: u16 },
    FormatSpecOutOfBounds { fn_index: u16, index: u16 },
    BlueprintOutOfBounds { fn_index: u16, index: u16 },
    InvalidPropId { fn_index: u16, prop_id: u16 },
    InvalidModelField { model_index: u16, field_index: u16 },
    InvalidBlueprint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VmError {
    Container,
    MissingModuleChunk,
    Verify(VerifyError),
    ModuleNotFound,
    FunctionNotFound,
    ModelSlotNotFound,
    ImportNotLinked { index: u16 },
    AmbiguousImport,
    OutOfFuel,
    StackOverflow,
    StackUnderflow,
    CallDepthExceeded,
    TempArenaExhausted,
    ScratchBufferOverflow,
    DivisionByZero,
    TypeMismatch,
    InvalidLocal { index: u8 },
    InvalidField { index: u16 },
    InvalidProp(PropId),
    PropDispatch(PropDispatchError),
    InvalidEntity,
    UnsupportedWidget { widget_id: u16 },
    AssetLoadFailed,
}

impl From<VerifyError> for VmError {
    fn from(value: VerifyError) -> Self {
        Self::Verify(value)
    }
}

impl From<PropDispatchError> for VmError {
    fn from(value: PropDispatchError) -> Self {
        Self::PropDispatch(value)
    }
}

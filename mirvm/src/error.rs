//! Verification and runtime execution error types for `mirvm`.

use alloc::boxed::Box;
use alloc::string::String;
use core::fmt;

use mirui::ui::property::schema_dispatch::PropDispatchError;
use mirui_schema::prop::PropId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VerifyError {
    InvalidAnimationScope { fn_index: u16, pc: u32 },
    Truncated,
    BadMagic,
    UnsupportedVersion { major: u16, minor: u16 },
    AbiFingerprintMismatch { expected: u64, found: u64 },
    ChecksumMismatch { expected: u32, actual: u32 },
    CapabilityDenied { required: u32, allowed: u32 },
    InvalidSectionTable,
    DuplicateSection { section: u16 },
    SectionOutOfBounds { section: u16 },
    InvalidUtf8 { string_index: u16 },
    InvalidConst { index: u16 },
    InvalidImport { index: u16 },
    InvalidSystem { index: u16 },
    InvalidExport { index: u16 },
    InvalidFormatSpec { index: u16 },
    InvalidBundleAsset { index: u16 },
    UnalignedCode { fn_index: u16 },
    InvalidOpcode { fn_index: u16, pc: u32, opcode: u8 },
    JumpOutOfBounds { fn_index: u16, pc: u32, target: u16 },
    StackOverflow { fn_index: u16, depth: u16 },
    StackUnderflow { fn_index: u16, pc: u32 },
    StackMismatch { fn_index: u16, pc: u32 },
    LocalOutOfBounds { fn_index: u16, local: u16 },
    ConstOutOfBounds { fn_index: u16, index: u16 },
    FunctionOutOfBounds { fn_index: u16, target: u16 },
    ImportOutOfBounds { fn_index: u16, index: u16 },
    FormatSpecOutOfBounds { fn_index: u16, index: u16 },
    BlueprintOutOfBounds { fn_index: u16, index: u16 },
    InvalidPropId { fn_index: u16, prop_id: u16 },
    InvalidModelField { model_index: u16, field_index: u16 },
    InvalidModelInit { model_index: u16 },
    InvalidModelChild { model_index: u16 },
    InvalidModelPersist { index: u16 },
    InvalidModelWatch { index: u16 },
    InvalidModelTypes { index: u16 },
    InvalidModuleEvent { index: u16 },
    InvalidView { index: u16 },
    InvalidComponentSchema,
    InvalidLocalComponentField { type_id: u16, field_idx: u8 },
    InvalidBlueprint,
    BlueprintCycle { index: u16 },
    LimitExceeded(&'static str),
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("MRVM module is truncated"),
            Self::BadMagic => f.write_str("invalid MRVM magic header"),
            Self::UnsupportedVersion { major, minor } => {
                write!(f, "unsupported MRVM version {major}.{minor}")
            }
            Self::AbiFingerprintMismatch { expected, found } => write!(
                f,
                "schema ABI fingerprint mismatch (expected 0x{expected:016x}, found 0x{found:016x})"
            ),
            Self::ChecksumMismatch { expected, actual } => write!(
                f,
                "MRVM CRC32 mismatch (expected 0x{expected:08x}, actual 0x{actual:08x})"
            ),
            Self::CapabilityDenied { required, allowed } => write!(
                f,
                "MRVM capability denied (required 0x{required:08x}, allowed 0x{allowed:08x})"
            ),
            Self::InvalidSectionTable => f.write_str("invalid MRVM section table"),
            Self::DuplicateSection { section } => {
                write!(f, "duplicate MRVM section kind {section}")
            }
            Self::SectionOutOfBounds { section } => {
                write!(f, "MRVM section {section} out of bounds")
            }
            Self::InvalidUtf8 { string_index } => {
                write!(f, "invalid UTF-8 string at index {string_index}")
            }
            Self::InvalidConst { index } => {
                write!(f, "disallowed or malformed constant at index {index}")
            }
            Self::InvalidImport { index } => write!(f, "invalid import entry at index {index}"),
            Self::InvalidSystem { index } => {
                write!(f, "invalid system or timer descriptor {index}")
            }
            Self::InvalidExport { index } => write!(f, "invalid export entry at index {index}"),
            Self::InvalidFormatSpec { index } => {
                write!(f, "invalid format spec at index {index}")
            }
            Self::InvalidBundleAsset { index } => {
                write!(f, "invalid bundle asset entry at index {index}")
            }
            Self::UnalignedCode { fn_index } => {
                write!(f, "unaligned bytecode in function {fn_index}")
            }
            Self::InvalidOpcode {
                fn_index,
                pc,
                opcode,
            } => write!(f, "invalid opcode 0x{opcode:02x} at fn {fn_index} pc {pc}"),
            Self::JumpOutOfBounds {
                fn_index,
                pc,
                target,
            } => write!(
                f,
                "jump target {target} out of bounds at fn {fn_index} pc {pc}"
            ),
            Self::StackOverflow { fn_index, depth } => {
                write!(
                    f,
                    "stack depth {depth} exceeds limit in function {fn_index}"
                )
            }
            Self::StackUnderflow { fn_index, pc } => {
                write!(f, "stack underflow at fn {fn_index} pc {pc}")
            }
            Self::StackMismatch { fn_index, pc } => {
                write!(f, "inconsistent stack height at fn {fn_index} pc {pc}")
            }
            Self::LocalOutOfBounds { fn_index, local } => {
                write!(
                    f,
                    "local index {local} out of bounds in function {fn_index}"
                )
            }
            Self::ConstOutOfBounds { fn_index, index } => {
                write!(
                    f,
                    "constant index {index} out of bounds in function {fn_index}"
                )
            }
            Self::FunctionOutOfBounds { fn_index, target } => {
                write!(
                    f,
                    "call target {target} out of bounds in function {fn_index}"
                )
            }
            Self::ImportOutOfBounds { fn_index, index } => {
                write!(
                    f,
                    "import index {index} out of bounds in function {fn_index}"
                )
            }
            Self::FormatSpecOutOfBounds { fn_index, index } => {
                write!(
                    f,
                    "format spec index {index} out of bounds in function {fn_index}"
                )
            }
            Self::BlueprintOutOfBounds { fn_index, index } => {
                write!(
                    f,
                    "blueprint index {index} out of bounds in function {fn_index}"
                )
            }
            Self::InvalidPropId { fn_index, prop_id } => {
                write!(f, "invalid property id {prop_id} in function {fn_index}")
            }
            Self::InvalidModelField {
                model_index,
                field_index,
            } => write!(
                f,
                "invalid model field ({model_index}, {field_index}) in MRVM schema"
            ),
            Self::InvalidModelWatch { index } => {
                write!(f, "invalid model watch entry {index}")
            }
            Self::InvalidModuleEvent { index } => {
                write!(f, "invalid module event entry {index}")
            }
            Self::InvalidView { index } => {
                write!(f, "invalid view entry {index}")
            }
            Self::InvalidModelPersist { index } => {
                write!(f, "invalid model persistence entry {index}")
            }
            Self::InvalidModelTypes { index } => {
                write!(f, "invalid model reflection entry {index}")
            }
            Self::InvalidModelChild { model_index } => write!(
                f,
                "model {model_index} owns a model that is missing, owned twice, or part of a cycle or a chain too deep"
            ),
            Self::InvalidModelInit { model_index } => write!(
                f,
                "model {model_index} names an initialiser that is not a function without parameters or results"
            ),
            Self::InvalidAnimationScope { fn_index, pc } => write!(
                f,
                "invalid animation scope in function {fn_index} at instruction {pc}"
            ),
            Self::InvalidComponentSchema => f.write_str("invalid module-local component schema"),
            Self::InvalidLocalComponentField { type_id, field_idx } => {
                write!(
                    f,
                    "invalid field {field_idx} of module-local component {type_id}"
                )
            }
            Self::InvalidBlueprint => f.write_str("invalid MRVM UI blueprint"),
            Self::BlueprintCycle { index } => {
                write!(f, "cyclic reactive walk blueprint at index {index}")
            }
            Self::LimitExceeded(what) => write!(f, "MRVM verifier limit exceeded: {what}"),
        }
    }
}

impl core::error::Error for VerifyError {}

/// What a read-only run tried to change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnlyWrite {
    /// A model: a field store, a commit, a list change or a model method
    /// that updates it.
    Model,
    /// The World or what it registers: a property, a mount, a signal, a
    /// staged command, a setup, a motion, the canvas, a document or theme.
    World,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VmError {
    Container,
    MissingModuleChunk,
    Verify(VerifyError),
    ModuleNotFound,
    FunctionNotFound,
    ModelSlotNotFound,
    ImportNotLinked {
        index: u16,
    },
    /// A staged command was rejected when the callback's commands committed.
    Command(mirui::ecs::CommandError),
    /// Native dependency `index` names a namespace that is not registered, or
    /// one registered with a different version or fingerprint.
    NativeDependencyMismatch {
        index: u16,
    },
    AmbiguousImport,
    OutOfFuel,
    StackOverflow,
    StackUnderflow,
    CallDepthExceeded,
    TempArenaExhausted,
    ScratchBufferOverflow,
    DivisionByZero,
    TypeMismatch,
    InvalidLocal {
        index: u8,
    },
    InvalidField {
        index: u16,
    },
    InvalidProp(PropId),
    PropDispatch(PropDispatchError),
    InvalidEntity,
    /// The module changed an entity it does not own.
    PermissionDenied,
    /// A read-only run (a paint function) tried to change what it may only
    /// read.
    ReadOnly(ReadOnlyWrite),
    /// A closure called on a query row's component through `&mut self` used
    /// the World, which that row borrows while the closure runs.
    WorldBorrowed,
    UnsupportedWidget {
        widget_id: u16,
    },
    AssetLoadFailed,
    ResourceLimitExceeded,
    Reentrancy,
    /// The running callback or system was aborted; see [`TrapInfo`]. Boxed
    /// so every `Result<_, VmError>` stays small: the interpreter frame holds
    /// many of them and nested host calls stack interpreter frames.
    Trap(Box<TrapInfo>),
}

/// Where and why bytecode stopped. The callback or system that hit it is
/// aborted and its staged commands are discarded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrapInfo {
    pub code: TrapCode,
    pub module: u32,
    pub function: u16,
    pub pc: u16,
    /// The message of `panic!`, `expect` or `assert!`, when the module gave one.
    pub message: Option<Box<TrapMessage>>,
}

/// The text a module attached to a trap.
#[derive(Clone, PartialEq, Eq)]
pub struct TrapMessage {
    text: String,
}

impl TrapMessage {
    pub fn new(text: impl Into<String>) -> Box<Self> {
        Box::new(Self { text: text.into() })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Debug for TrapMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.text, f)
    }
}

impl fmt::Display for TrapMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// Reason for a [`TrapInfo`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TrapCode {
    /// `Op::Trap` with the code chosen by the compiler (`panic!`, failed
    /// `assert!`, `unwrap` on `None`, `unreachable!`, ...).
    User(u16),
    /// Integer or `Fixed` division or remainder by zero.
    DivideByZero,
    /// Signed `MIN / -1` or `MIN % -1`.
    Overflow,
    /// Index out of bounds.
    OutOfBounds { index: u32, len: u32 },
    /// An operand slot does not hold the value the instruction needs.
    BadOperand,
    /// A reference points outside its region.
    BadReference,
    /// The module's string byte budget is exhausted.
    StringBudget,
    /// The module's heap byte budget is exhausted.
    HeapBudget,
    /// The value stack cannot hold the next frame.
    StackExhausted,
    /// A native call stopped.
    Native(crate::native::Trap),
    /// A mutating Model method was called where its instance cannot be
    /// updated: in a read-only callback, from another App, or on a retired
    /// or poisoned instance. Nothing was written.
    ModelNotWritable,
}

impl fmt::Display for TrapCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::User(code) => write!(f, "trap {code}"),
            Self::DivideByZero => f.write_str("division by zero"),
            Self::Overflow => f.write_str("arithmetic overflow"),
            Self::OutOfBounds { index, len } => {
                write!(f, "index {index} out of bounds for length {len}")
            }
            Self::BadOperand => f.write_str("operand slot has the wrong kind"),
            Self::BadReference => f.write_str("reference out of range"),
            Self::StringBudget => f.write_str("string byte budget exhausted"),
            Self::HeapBudget => f.write_str("heap byte budget exhausted"),
            Self::StackExhausted => f.write_str("value stack exhausted"),
            Self::Native(trap) => write!(f, "native call failed: {trap:?}"),
            Self::ModelNotWritable => f.write_str("model cannot be updated here"),
        }
    }
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Container => f.write_str("invalid MIRX container"),
            Self::MissingModuleChunk => f.write_str("MIRX container has no MODULE chunk"),
            Self::Verify(err) => write!(f, "module verification failed: {err}"),
            Self::ModuleNotFound => f.write_str("VM module not found"),
            Self::FunctionNotFound => f.write_str("VM function or compose entry not found"),
            Self::ModelSlotNotFound => f.write_str("VM model slot not found"),
            Self::ImportNotLinked { index } => write!(f, "unlinked import at index {index}"),
            Self::Command(error) => write!(f, "staged command rejected: {error:?}"),
            Self::NativeDependencyMismatch { index } => {
                write!(
                    f,
                    "native dependency {index} does not match a registered API"
                )
            }
            Self::AmbiguousImport => f.write_str("ambiguous compose import across modules"),
            Self::OutOfFuel => f.write_str("VM execution fuel budget exhausted"),
            Self::StackOverflow => f.write_str("VM operand stack overflow"),
            Self::StackUnderflow => f.write_str("VM operand stack underflow"),
            Self::CallDepthExceeded => f.write_str("VM call depth exceeded"),
            Self::TempArenaExhausted => f.write_str("VM temporary arena exhausted"),
            Self::ScratchBufferOverflow => f.write_str("VM scratch buffer overflow"),
            Self::DivisionByZero => f.write_str("VM division by zero"),
            Self::TypeMismatch => f.write_str("VM value type mismatch"),
            Self::InvalidLocal { index } => write!(f, "invalid VM local index {index}"),
            Self::InvalidField { index } => write!(f, "invalid VM field index {index}"),
            Self::InvalidProp(prop) => write!(f, "invalid property {prop:?}"),
            Self::PropDispatch(err) => write!(f, "property dispatch error: {err:?}"),
            Self::InvalidEntity => f.write_str("invalid or unowned target entity"),
            Self::PermissionDenied => f.write_str("module does not own the ECS target"),
            Self::ReadOnly(ReadOnlyWrite::Model) => {
                f.write_str("model updates are not allowed in a read-only callback")
            }
            Self::ReadOnly(ReadOnlyWrite::World) => {
                f.write_str("the World cannot be changed in a read-only callback")
            }
            Self::WorldBorrowed => f.write_str(
                "the World is borrowed by the row the closure is called on, so the closure \
                 cannot use it",
            ),
            Self::UnsupportedWidget { widget_id } => {
                write!(f, "unsupported widget id {widget_id}")
            }
            Self::AssetLoadFailed => f.write_str("failed to mount bundled module asset"),
            Self::ResourceLimitExceeded => f.write_str("VM per-module resource limit exceeded"),
            Self::Reentrancy => f.write_str("re-entrant VmRuntime mutation is not allowed"),
            Self::Trap(info) => write!(
                f,
                "{} in module {} fn {} at pc {}",
                info.code, info.module, info.function, info.pc
            ),
        }
    }
}

impl core::error::Error for VmError {}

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

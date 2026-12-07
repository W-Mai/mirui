//! Formal `MRVM` binary bytecode format, zero-copy reader, single-pass Verifier, and builder.

use alloc::string::String;
use alloc::vec::Vec;
use mirui_schema::anim::{AnimSlot, AnimTransitionSpec, PresenceSpec};

use mirui_schema::prop::PropId;
use mirui_schema::schema_abi_fingerprint;
use mirx::module::{MODULE_FORMAT_MAJOR, MODULE_MAGIC};

use crate::error::VerifyError;
use crate::val::{Val, ValTag};

/// Revision of the MRVM layout inside major [`MODULE_FORMAT_MAJOR`]. Modules
/// with any other revision are rejected.
pub const MRVM_FORMAT_MINOR: u16 = 0;
/// Byte length of one function header.
pub const FUNCTION_HEADER_LEN: usize = 20;
/// Byte length of one native import entry.
pub const NATIVE_IMPORT_LEN: usize = 8;
/// Bytes per entry of the `NativeDeps` section.
pub const NATIVE_DEP_LEN: usize = 16;
pub const MRVM_HEADER_LEN: usize = 24;
pub const SECTION_ENTRY_LEN: usize = 12;
pub const MAX_STACK_DEPTH: usize = 64;
pub const MAX_LOCALS: usize = 32;
/// Lowest numeric ID reserved for host-registered custom widgets, props,
/// events, and enchants (built-in schema IDs and module-event binding IDs
/// stay strictly below this threshold).
pub const CUSTOM_ID_BASE: u16 = 0x8000;

/// Capability permission bitflags verified before module load.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CapabilityMask(pub u32);

impl CapabilityMask {
    pub const NONE: Self = Self(0);
    pub const UI_TREE: Self = Self(1 << 0);
    pub const MODELS: Self = Self(1 << 1);
    pub const HOST_READ: Self = Self(1 << 2);
    pub const HOST_WRITE: Self = Self(1 << 3);
    pub const BUNDLE_ASSETS: Self = Self(1 << 4);
    pub const ECS_SYSTEMS: Self = Self(1 << 5);
    pub const ALL: Self = Self(0x3f);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn allows(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct VerifyLimits {
    pub allowed_capabilities: CapabilityMask,
    pub max_stack: u16,
    pub max_functions: u16,
    pub max_models: u16,
    /// Maximum module-local component declarations per module.
    pub max_components: u16,
    /// Maximum scalar fields per component declaration.
    pub max_component_fields: u16,
    /// Maximum system declarations per module.
    pub max_systems: u16,
    pub max_model_fields: u16,
    pub max_blueprint_ops: u16,
    pub max_text_capacity: u16,
    pub max_signal_slots_per_module: u16,
    pub max_string_slots_per_module: u16,
    /// Largest `local_slots` a function header may declare.
    pub max_local_slots: u16,
}

impl Default for VerifyLimits {
    fn default() -> Self {
        Self {
            allowed_capabilities: CapabilityMask::ALL,
            max_stack: MAX_STACK_DEPTH as u16,
            max_functions: 1024,
            max_models: 64,
            max_components: 64,
            max_component_fields: 255,
            max_systems: 64,
            max_model_fields: 256,
            max_blueprint_ops: 2048,
            max_text_capacity: 2048,
            max_signal_slots_per_module: 128,
            max_string_slots_per_module: 128,
            max_local_slots: 1024,
        }
    }
}

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionKind {
    Strings = 1,
    ConstPool = 2,
    Models = 3,
    Functions = 4,
    Code = 5,
    Imports = 6,
    Exports = 7,
    FormatSpecs = 8,
    Blueprints = 9,
    BundleAssets = 10,
    Components = 11,
    Systems = 12,
    ConstBlobs = 13,
    /// Flash-resident constant slots, addressed by slot offset.
    ConstData = 14,
    /// Native callables this module links against, see [`NativeImport`].
    NativeImports = 15,
    /// Native API descriptions the module was compiled against, see
    /// [`NativeDep`].
    NativeDeps = 16,
    /// Storage keys and archive fields of persistent Models, see
    /// [`ModelPersistSchema`].
    ModelPersist = 17,
    /// Named change revisions of Models, see [`ModelWatchSchema`].
    ModelWatch = 18,
    /// Event types the module declares, see [`ModuleEventSchema`].
    ModuleEvents = 19,
    /// Views over the module's component types, see [`ViewSchema`].
    Views = 20,
}

impl SectionKind {
    /// Decode a section directory identifier.
    pub const fn from_u16(raw: u16) -> Option<Self> {
        Some(match raw {
            1 => Self::Strings,
            2 => Self::ConstPool,
            3 => Self::Models,
            4 => Self::Functions,
            5 => Self::Code,
            6 => Self::Imports,
            7 => Self::Exports,
            8 => Self::FormatSpecs,
            9 => Self::Blueprints,
            10 => Self::BundleAssets,
            11 => Self::Components,
            12 => Self::Systems,
            13 => Self::ConstBlobs,
            14 => Self::ConstData,
            15 => Self::NativeImports,
            16 => Self::NativeDeps,
            17 => Self::ModelPersist,
            18 => Self::ModelWatch,
            19 => Self::ModuleEvents,
            20 => Self::Views,
            _ => return None,
        })
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Nop = 0,
    PushConst = 1, // imm: const_idx
    PushUnit = 2,
    PushTrue = 3,
    PushFalse = 4,
    PushSmallI32 = 5, // imm: i16 sign-extended
    Pop = 6,
    Dup = 7,
    LoadLocal = 8,  // aux: local_idx
    StoreLocal = 9, // aux: local_idx
    Add = 10,
    Sub = 11,
    Mul = 12,
    Div = 13,
    Mod = 14,
    Neg = 15,
    BitAnd = 16,
    BitOr = 17,
    BitXor = 18,
    Shl = 19,
    Shr = 20,
    FixedAdd = 21,
    FixedSub = 22,
    FixedMul = 23,
    FixedDiv = 24,
    FixedFromInt = 25,
    FixedToInt = 26,
    Eq = 27,
    Ne = 28,
    Lt = 29,
    Le = 30,
    Gt = 31,
    Ge = 32,
    Not = 33,
    Jump = 34,        // imm: target_pc
    JumpIfFalse = 35, // imm: target_pc
    JumpIfTrue = 36,  // imm: target_pc
    Call = 37,        // imm: fn_idx, aux: argc
    CallImport = 38,  // imm: import_idx, aux: argc
    Return = 39,
    ReturnVal = 40,
    ModelLoadField = 41,          // aux: model_local_or_slot, imm: field_idx
    ModelLoadFieldUntracked = 42, // aux: model_local_or_slot, imm: field_idx
    ModelStoreField = 43,         // aux: model_local_or_slot, imm: field_idx
    ModelCommit = 44,             // aux: model_local_or_slot, imm: Inst::COMMIT_RESULT
    HostModelGetField = 45,       // aux: import_idx, imm: field_idx
    HostModelCallMethod = 46, // aux: import_idx, imm: method_idx (pops argc from aux? fixed: imm=method_idx, argc in next or 0; use CallImport for args)
    MakeColorRgba = 47,       // pops r,g,b,a i32
    MakeTransformTranslate = 48, // pops tx, ty Fixed -> TempArena
    MakeTransformScale = 49,  // pops sx, sy Fixed -> TempArena
    MakePaddingAll = 50,      // pops Fixed -> TempArena
    MakePaddingHv = 51,       // pops h, v Fixed -> TempArena
    MakeDimensionPx = 52,     // pops Fixed/i32 -> Dimension::Px
    FormatToScratch = 53,     // imm: fmt_spec_idx, aux: argc
    ApplyProp = 54,           // imm: PropId (pops entity, val -> ())
    ApplyTextScratch = 55,    // pops entity, scratch_or_const_str -> ()
    LoadLayoutValue = 56,     // aux: dep_idx -> Fixed
    LoadEventField = 57,      // aux: field_idx (0..4 fields, 4 origin, 5..13 payload) -> Val
    MountBlueprint = 58, // imm: blueprint_idx, aux: forwarded local count (pops parent_entity -> spawned_entity)
    LoadComposeArg = 59, // aux: arg_idx (0..8) -> Val
    PushNone = 60,       // -> Val::NONE
    IsNone = 61,         // pops Val -> Bool
    IsSome = 62,         // pops Val -> Bool
    SignalNew = 63,      // pops init: Val -> Val::signal(slot_id)
    SignalGet = 64,      // pops sig: Val -> Val; aux 1 reads without subscribing
    SignalSet = 65,      // pops val: Val, pops sig: Val -> (); aux 1 notifies even if equal
    WrapErr = 66,        // pops payload: Val -> Val::wrap_err(payload)
    IsOk = 67,           // pops Val -> Bool
    IsErr = 68,          // pops Val -> Bool
    UnwrapErr = 69,      // pops err: Val -> Val::unwrap_err(err)
    MakeEnumPayload = 70, // imm: discriminant, pops payload: Val -> Val::EnumPayload
    EnumDiscriminant = 71, // pops Enum/EnumPayload -> Val::u32(discriminant)
    EnumUnwrapPayload = 72, // pops EnumPayload -> inner Val
    StrNew = 73,         // pops init_str: Val -> Val::string_slot(slot_id)
    StrAssign = 74,      // pops src_str: Val, pops dst_slot: Val -> dst_slot (in-place)
    StrPush = 75,        // pops suffix_str: Val, pops dst_slot: Val -> () (in-place)
    StrClear = 76,       // pops dst_slot: Val -> () (in-place)
    StrLen = 77,         // pops any str Val -> Val::u32(byte_len)
    StrEq = 78,          // pops b: str, pops a: str -> Val::bool(a == b)
    I32ToU32 = 79,       // pops i32/u32 -> Val::u32
    U32ToI32 = 80,       // pops u32/i32 -> Val::i32
    SaturatingAdd = 81,  // pops b, a (i32 or u32) -> saturating_add
    SaturatingSub = 82,  // pops b, a (i32 or u32) -> saturating_sub
    PushAnimOverride = 84,
    PopAnimOverride = 85,
    MakeOrigin = 87,
    MakeTransform3D = 89,
    ComposeTransform3D = 90,
    MakeTransformRotate = 91,
    MakeTransformSkew = 92,
    ComposeTransform = 93,
    LocalCompStoreField = 94, // imm: type_id, aux: field_idx (pops entity, value)
    LocalCompLoadField = 95,  // imm: type_id, aux: field_idx (pops entity)
    QueryOpen = 96,           // aux: cursor slot, imm: driver ID, followed by filter operands
    QueryNext = 97,           // aux: cursor slot, pushes Entity or None
    QueryClose = 98,          // aux: cursor slot
    QueryWith = 99,           // aux: cursor slot, imm: required component ID
    QueryWithout = 100,       // aux: cursor slot, imm: excluded component ID
    HasComponent = 101,       // imm: component ID, replaces Entity with Bool
    BuiltinCompLoadField = 102, // imm: built-in component ID, aux: field ID
    BuiltinCompStoreField = 103, // imm: built-in component ID, aux: field ID
    ReadBuiltinRes = 104,     // imm: resource ID, aux: required/optional/presence
    CmdInsertEnchant = 105,   // imm: enchant ID, aux: argument count
    CmdInsertLocalComp = 106, // imm: local component ID, aux: field count
    CmdRemoveComp = 107,      // imm: ID, aux: local component or enchant
    CmdDespawn = 108,
    QueryTest = 109, // imm: descriptor's QueryOpen PC, replaces Entity with Bool
    Swap = 111,
    ReadSelfEntity = 112,
    EcsMissing = 113,
    SetupAddSystem = 114, // imm: scheduled descriptor, aux: capture count
    SetupAddTimer = 115,
    ReadModelBinding = 116, // imm: model or import index, aux: local (0) or host (1)
    MotionFromTransition = 117,
    MotionAdvance = 118,
    MotionRetire = 119,
    MotionSetMode = 120,
    SetupNewStyleSheet = 121,
    SetupAddStyleClass = 122, // imm: class descriptor in the blueprint section
    SetupInstallStyleSheet = 123,
    FixedMath = 124,         // aux: 0=SinDeg..8=ToBits, pops 1 pushes 1
    CanvasDraw = 125, // aux: 0=Clear, 1=FillRect, 2=FillRoundedRect, 3=StrokeRect, 4=FillCircle, 5=StrokeCircle, 6=Line, 7=Arc
    ThemeOp = 126,    // aux: 0=ResolveColor, 1=ReadThemeId, 2=SetThemeId, 3=SetTheme, 4=ThemeColor
    DocumentOp = 127, // aux: DocumentOpKind (pops args, receiver -> Val)
    LoadSlots = 128,  // aux: count, imm: local slot offset -> count slots
    StoreSlots = 129, // aux: count, imm: local slot offset; pops count slots
    LocalRef = 130,   // imm: local slot offset -> Ref(Stack)
    RefLoad = 131,    // aux: count, imm: slot offset; pops ref -> count slots
    RefStore = 132,   // aux: count, imm: slot offset; pops count slots, then ref
    ConstLoad = 133,  // aux: count, imm: const data offset -> count slots
    ConstRef = 134,   // imm: const data offset -> Ref(Const)
    IndexRef = 135,   // aux: element slots, imm: length; pops index, ref -> ref (traps)
    IndexRefDyn = 136, // aux: element slots; pops index, length, ref -> ref (traps)
    Arith = 137,      // aux: ArithOp << 4 | NumKind
    Cmp = 138,        // aux: CmpOp << 4 | NumKind -> Bool
    Unary = 139,      // aux: UnaryOp << 4 | NumKind
    Cast = 140,       // aux: from NumKind << 4 | to NumKind
    Switch = 141,     // imm: case count n; followed by n + 1 CaseTarget words (last = default)
    CaseTarget = 142, // imm: target pc; only valid inside a Switch table
    CallN = 143,      // imm: fn index; pops param_slots, pushes ret_slots
    PushFn = 144,     // imm: fn index -> FnRef
    CallIndirect = 145, // aux: param slots, imm: ret slots; pops args, then FnRef
    Ret = 146,        // pops ret_slots and returns them
    NativeCall = 147, // imm: native import index; pops param slots, pushes ret slots
    Trap = 148,       // imm: trap code
    DupSlots = 149,   // aux: count; duplicates the top count slots
    PopSlots = 150,   // aux: count; discards the top count slots
    ModelRef = 151,   // aux: model selector (as ModelLoadField), imm: field -> Ref(Model)
    VecNew = 152,     // aux: 1 = elements own strings / Vecs, imm: element slots -> Vec handle
    VecLen = 153,     // pops Vec -> u32 length
    VecPush = 154,    // imm: element slots; pops element, then Vec
    VecPop = 155,     // imm: element slots; pops Vec -> Option<element> (tag + slots)
    VecIndexRef = 156, // pops index, Vec -> Ref(Heap) to the element (traps)
    VecData = 157,    // pops Vec -> Ref(Heap) to element 0, u32 length
    VecInsert = 158,  // imm: element slots; pops element, index, Vec (traps)
    VecRemove = 159,  // imm: element slots; pops index, Vec -> element (traps)
    VecClear = 160,   // pops Vec; drops every element
    Drop = 161,       // aux: count; pops count slots and releases owned strings / Vecs
    RefOffset = 162,  // imm: slot offset; pops ref -> ref `imm` slots further on
    CmdEmit = 163,    // imm: module event index, aux: payload slots; pops payload, entity
    LoadEventSlot = 164, // imm: payload slot of the module event being handled -> Val
    ReadAnimatedSignal = 88, // aux: compose argument holding the owner entity
    MakeTransition = 86, // aux: kind, pops duration and spring bounce
    BitNot = 83,      // pops i32 or u32 -> !a
}

impl Op {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Nop),
            1 => Some(Self::PushConst),
            2 => Some(Self::PushUnit),
            3 => Some(Self::PushTrue),
            4 => Some(Self::PushFalse),
            5 => Some(Self::PushSmallI32),
            6 => Some(Self::Pop),
            7 => Some(Self::Dup),
            8 => Some(Self::LoadLocal),
            9 => Some(Self::StoreLocal),
            10 => Some(Self::Add),
            11 => Some(Self::Sub),
            12 => Some(Self::Mul),
            13 => Some(Self::Div),
            14 => Some(Self::Mod),
            15 => Some(Self::Neg),
            16 => Some(Self::BitAnd),
            17 => Some(Self::BitOr),
            18 => Some(Self::BitXor),
            19 => Some(Self::Shl),
            20 => Some(Self::Shr),
            21 => Some(Self::FixedAdd),
            22 => Some(Self::FixedSub),
            23 => Some(Self::FixedMul),
            24 => Some(Self::FixedDiv),
            25 => Some(Self::FixedFromInt),
            26 => Some(Self::FixedToInt),
            27 => Some(Self::Eq),
            28 => Some(Self::Ne),
            29 => Some(Self::Lt),
            30 => Some(Self::Le),
            31 => Some(Self::Gt),
            32 => Some(Self::Ge),
            33 => Some(Self::Not),
            34 => Some(Self::Jump),
            35 => Some(Self::JumpIfFalse),
            36 => Some(Self::JumpIfTrue),
            37 => Some(Self::Call),
            38 => Some(Self::CallImport),
            39 => Some(Self::Return),
            40 => Some(Self::ReturnVal),
            41 => Some(Self::ModelLoadField),
            42 => Some(Self::ModelLoadFieldUntracked),
            43 => Some(Self::ModelStoreField),
            44 => Some(Self::ModelCommit),
            45 => Some(Self::HostModelGetField),
            46 => Some(Self::HostModelCallMethod),
            47 => Some(Self::MakeColorRgba),
            48 => Some(Self::MakeTransformTranslate),
            49 => Some(Self::MakeTransformScale),
            50 => Some(Self::MakePaddingAll),
            51 => Some(Self::MakePaddingHv),
            52 => Some(Self::MakeDimensionPx),
            53 => Some(Self::FormatToScratch),
            54 => Some(Self::ApplyProp),
            55 => Some(Self::ApplyTextScratch),
            56 => Some(Self::LoadLayoutValue),
            57 => Some(Self::LoadEventField),
            58 => Some(Self::MountBlueprint),
            59 => Some(Self::LoadComposeArg),
            60 => Some(Self::PushNone),
            61 => Some(Self::IsNone),
            62 => Some(Self::IsSome),
            63 => Some(Self::SignalNew),
            64 => Some(Self::SignalGet),
            65 => Some(Self::SignalSet),
            66 => Some(Self::WrapErr),
            67 => Some(Self::IsOk),
            68 => Some(Self::IsErr),
            69 => Some(Self::UnwrapErr),
            70 => Some(Self::MakeEnumPayload),
            71 => Some(Self::EnumDiscriminant),
            72 => Some(Self::EnumUnwrapPayload),
            73 => Some(Self::StrNew),
            74 => Some(Self::StrAssign),
            75 => Some(Self::StrPush),
            76 => Some(Self::StrClear),
            77 => Some(Self::StrLen),
            78 => Some(Self::StrEq),
            79 => Some(Self::I32ToU32),
            80 => Some(Self::U32ToI32),
            81 => Some(Self::SaturatingAdd),
            82 => Some(Self::SaturatingSub),
            83 => Some(Self::BitNot),
            84 => Some(Self::PushAnimOverride),
            85 => Some(Self::PopAnimOverride),
            86 => Some(Self::MakeTransition),
            87 => Some(Self::MakeOrigin),
            88 => Some(Self::ReadAnimatedSignal),
            89 => Some(Self::MakeTransform3D),
            90 => Some(Self::ComposeTransform3D),
            91 => Some(Self::MakeTransformRotate),
            92 => Some(Self::MakeTransformSkew),
            93 => Some(Self::ComposeTransform),
            94 => Some(Self::LocalCompStoreField),
            96 => Some(Self::QueryOpen),
            97 => Some(Self::QueryNext),
            98 => Some(Self::QueryClose),
            99 => Some(Self::QueryWith),
            100 => Some(Self::QueryWithout),
            101 => Some(Self::HasComponent),
            102 => Some(Self::BuiltinCompLoadField),
            103 => Some(Self::BuiltinCompStoreField),
            104 => Some(Self::ReadBuiltinRes),
            105 => Some(Self::CmdInsertEnchant),
            106 => Some(Self::CmdInsertLocalComp),
            107 => Some(Self::CmdRemoveComp),
            108 => Some(Self::CmdDespawn),
            109 => Some(Self::QueryTest),
            111 => Some(Self::Swap),
            112 => Some(Self::ReadSelfEntity),
            113 => Some(Self::EcsMissing),
            114 => Some(Self::SetupAddSystem),
            115 => Some(Self::SetupAddTimer),
            116 => Some(Self::ReadModelBinding),
            117 => Some(Self::MotionFromTransition),
            118 => Some(Self::MotionAdvance),
            119 => Some(Self::MotionRetire),
            120 => Some(Self::MotionSetMode),
            121 => Some(Self::SetupNewStyleSheet),
            122 => Some(Self::SetupAddStyleClass),
            123 => Some(Self::SetupInstallStyleSheet),
            124 => Some(Self::FixedMath),
            125 => Some(Self::CanvasDraw),
            126 => Some(Self::ThemeOp),
            127 => Some(Self::DocumentOp),
            128 => Some(Self::LoadSlots),
            129 => Some(Self::StoreSlots),
            130 => Some(Self::LocalRef),
            131 => Some(Self::RefLoad),
            132 => Some(Self::RefStore),
            133 => Some(Self::ConstLoad),
            134 => Some(Self::ConstRef),
            135 => Some(Self::IndexRef),
            136 => Some(Self::IndexRefDyn),
            137 => Some(Self::Arith),
            138 => Some(Self::Cmp),
            139 => Some(Self::Unary),
            140 => Some(Self::Cast),
            141 => Some(Self::Switch),
            142 => Some(Self::CaseTarget),
            143 => Some(Self::CallN),
            144 => Some(Self::PushFn),
            145 => Some(Self::CallIndirect),
            146 => Some(Self::Ret),
            147 => Some(Self::NativeCall),
            148 => Some(Self::Trap),
            149 => Some(Self::DupSlots),
            150 => Some(Self::PopSlots),
            151 => Some(Self::ModelRef),
            152 => Some(Self::VecNew),
            153 => Some(Self::VecLen),
            154 => Some(Self::VecPush),
            155 => Some(Self::VecPop),
            156 => Some(Self::VecIndexRef),
            157 => Some(Self::VecData),
            158 => Some(Self::VecInsert),
            159 => Some(Self::VecRemove),
            160 => Some(Self::VecClear),
            161 => Some(Self::Drop),
            162 => Some(Self::RefOffset),
            163 => Some(Self::CmdEmit),
            164 => Some(Self::LoadEventSlot),
            95 => Some(Self::LocalCompLoadField),
            _ => None,
        }
    }
}

/// The operation of an [`Op::DocumentOp`] instruction.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentOpKind {
    Text = 0,
    Len = 1,
    IsEmpty = 2,
    Revision = 3,
    Capacity = 4,
    SetText = 5,
    SetCapacity = 6,
    Replace = 7,
}

impl DocumentOpKind {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Text),
            1 => Some(Self::Len),
            2 => Some(Self::IsEmpty),
            3 => Some(Self::Revision),
            4 => Some(Self::Capacity),
            5 => Some(Self::SetText),
            6 => Some(Self::SetCapacity),
            7 => Some(Self::Replace),
            _ => None,
        }
    }

    /// Operands popped above the receiver.
    pub const fn arity(self) -> u8 {
        match self {
            Self::Text | Self::Len | Self::IsEmpty | Self::Revision | Self::Capacity => 0,
            Self::SetText | Self::SetCapacity => 1,
            Self::Replace => 3,
        }
    }
}

/// Fixed 4-byte aligned instruction word: `[op: u8, aux: u8, imm_lo: u8, imm_hi: u8]`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inst {
    pub op: Op,
    pub aux: u8,
    pub imm: u16,
}

impl Inst {
    pub const fn new(op: Op, aux: u8, imm: u16) -> Self {
        Self { op, aux, imm }
    }

    pub const fn op(op: Op) -> Self {
        Self::new(op, 0, 0)
    }

    /// `ModelCommit` immediate of a method returning `Result`: an `Err`
    /// rejects the method's update.
    pub const COMMIT_RESULT: u16 = 1;

    pub const fn to_bytes(self) -> [u8; 4] {
        let imm = self.imm.to_le_bytes();
        [self.op as u8, self.aux, imm[0], imm[1]]
    }

    pub fn from_bytes(bytes: [u8; 4]) -> Option<Self> {
        Some(Self {
            op: Op::from_u8(bytes[0])?,
            aux: bytes[1],
            imm: u16::from_le_bytes([bytes[2], bytes[3]]),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionFlags(pub u16);

impl FunctionFlags {
    pub const NONE: Self = Self(0);
    pub const EXPORTED: Self = Self(1 << 0);
    pub const COMPOSE: Self = Self(1 << 1);
    pub const EVENT: Self = Self(1 << 2);
    pub const EFFECT: Self = Self(1 << 3);
    pub const LAYOUT: Self = Self(1 << 4);
    /// Strings created by the function and not moved out are released when
    /// it returns.
    pub const SCOPED_STRINGS: Self = Self(1 << 8);

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionHeader {
    pub name_str_idx: u16,
    pub flags: FunctionFlags,
    /// Slots of the parameters, copied into the first local slots.
    pub param_slots: u16,
    /// Slots returned to the caller.
    pub ret_slots: u16,
    /// Local slots including the parameters.
    pub local_slots: u16,
    /// Operand stack slots.
    pub max_stack: u16,
    pub code_offset: u32,
    pub code_len: u32,
}

/// Slot widths of a function, see [`FunctionHeader`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FunctionSlots {
    pub param_slots: u16,
    pub ret_slots: u16,
    pub local_slots: u16,
    pub max_stack: u16,
}

/// A native API description the module was compiled against. Loading fails
/// unless the runtime registered the same namespace, version and fingerprint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeDep {
    pub namespace_str_idx: u16,
    pub version: u32,
    pub fingerprint: u64,
}

/// A native callable the module links against: `(dependency, local_id)` is
/// resolved to a thunk when the module is loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeImport {
    /// Index into the `NativeDeps` section.
    pub dependency: u16,
    pub local_id: u16,
    pub param_slots: u16,
    pub ret_slots: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelFieldSchema {
    pub name_str_idx: u16,
    pub flags: u16, // bit 0: observed, bit 1: persisted, bit 2: export_skipped
    pub default_val: Val,
}

impl ModelFieldSchema {
    pub const FLAG_OBSERVED: u16 = 1 << 0;
    pub const FLAG_PERSISTED: u16 = 1 << 1;
    pub const FLAG_EXPORT_SKIPPED: u16 = 1 << 2;
    pub const FLAG_OPTIONAL: u16 = 1 << 3;
    /// Inner type tag of a `model!(owned TextDocument)` field, past every
    /// [`ValTag`]. Its default is a `ConstStr` holding the initial text, with the
    /// byte capacity in `data`; the runtime installs the document.
    pub const DOCUMENT_TAG: u8 = 31;
    /// Inner type tag of one slot of a field only typed code reads. Its enum
    /// hash identifies the declared type, so a hot reload keeps the slot
    /// while that type stays the same.
    pub const TYPED_SLOT_TAG: u8 = 30;
    const TYPE_TAG_SHIFT: u16 = 4;
    const TYPE_TAG_MASK: u16 = 0x1F << Self::TYPE_TAG_SHIFT;
    const ENUM_HASH_SHIFT: u16 = 9;
    const ENUM_HASH_MASK: u16 = 0x7F << Self::ENUM_HASH_SHIFT;

    pub const fn is_observed(self) -> bool {
        (self.flags & Self::FLAG_OBSERVED) != 0
    }

    pub const fn with_type_meta(flags: u16, optional: bool, inner_tag: u8, enum_hash7: u8) -> u16 {
        let mut out = flags & !(Self::FLAG_OPTIONAL | Self::TYPE_TAG_MASK | Self::ENUM_HASH_MASK);
        if optional {
            out |= Self::FLAG_OPTIONAL;
        }
        out |= ((inner_tag & 0x1F) as u16) << Self::TYPE_TAG_SHIFT;
        out |= ((enum_hash7 & 0x7F) as u16) << Self::ENUM_HASH_SHIFT;
        out
    }

    pub const fn is_optional_flags(flags: u16) -> bool {
        (flags & Self::FLAG_OPTIONAL) != 0
    }

    pub const fn inner_tag_flags(flags: u16) -> Option<u8> {
        let raw = ((flags & Self::TYPE_TAG_MASK) >> Self::TYPE_TAG_SHIFT) as u8;
        if raw == 0 { None } else { Some(raw) }
    }

    pub const fn enum_hash_flags(flags: u16) -> Option<u8> {
        let raw = ((flags & Self::ENUM_HASH_MASK) >> Self::ENUM_HASH_SHIFT) as u8;
        if raw == 0 { None } else { Some(raw) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelSchema {
    pub name_str_idx: u16,
    pub exported: bool,
    /// Function that writes the initial fields of each new instance, or
    /// [`ModelSchema::NO_INIT`] to keep the schema defaults.
    pub init_fn: u16,
    pub fields: Vec<ModelFieldSchema>,
    /// What this model owns (`model!(owned Child)` and
    /// `model!(owned ModelList<Item>)` fields), by model index, a list
    /// flagged with [`CHILD_LIST`](Self::CHILD_LIST). A model is an owned
    /// instance of at most one model, and chains of ownership are acyclic
    /// and at most [`DYN_MAX_DEPTH`](mirui::core::model::DYN_MAX_DEPTH) long.
    pub children: Vec<u16>,
}

impl ModelSchema {
    pub const NO_INIT: u16 = u16::MAX;
    /// Flag of a [`children`](Self::children) entry that owns a
    /// `ModelList` of the model it names rather than one instance.
    pub const CHILD_LIST: u16 = 1 << 15;

    /// Whether `entry` owns a list, and the model it names.
    pub const fn child_entry(entry: u16) -> (bool, u16) {
        (entry & Self::CHILD_LIST != 0, entry & !Self::CHILD_LIST)
    }
}

/// How a Model holds one persisted field.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PersistForm {
    /// One schema entry holding the whole value; `Option` is its payload or
    /// `None`.
    Value = 0,
    /// Consecutive schema entries in slot layout, starting at the field's
    /// first entry.
    Slots = 1,
}

/// Type codes of persisted fields, in prefix order: an archive scalar tag
/// (`0..=17` but the 128-bit ones), or one of the compound codes below
/// followed by its operands and item type.
pub mod persist_ty {
    /// `u16` model index: an owned child Model saved as a nested record.
    /// Only a whole field has this type.
    pub const RECORD: u8 = 32;
    pub const OPTION: u8 = 33;
    /// `Vec<item>`.
    pub const SEQUENCE: u8 = 34;
    /// `u32` length, then the item type.
    pub const ARRAY: u8 = 35;
    /// `u16` item model index: an owned `ModelList` saved as a sequence of
    /// its items' records; the field's `slot` is the list's index among
    /// the model's children. Only a whole field has this type.
    pub const MODEL_LIST: u8 = 36;
    pub const BOOL: u8 = 1;
    pub const U8: u8 = 2;
    pub const U16: u8 = 3;
    pub const U32: u8 = 4;
    pub const U64: u8 = 5;
    pub const I8: u8 = 7;
    pub const I16: u8 = 8;
    pub const I32: u8 = 9;
    pub const I64: u8 = 10;
    pub const USIZE: u8 = 12;
    pub const ISIZE: u8 = 13;
    pub const F32: u8 = 14;
    pub const F64: u8 = 15;
    pub const CHAR: u8 = 16;
    pub const STRING: u8 = 17;
    /// Deepest nesting of compound codes.
    pub const MAX_DEPTH: usize = 16;

    /// Slots a value takes in slot layout, and the code's byte length; `None`
    /// for an invalid code.
    pub fn slots(ty: &[u8]) -> Option<(u32, usize)> {
        walk(ty, 0)
    }

    fn walk(ty: &[u8], depth: usize) -> Option<(u32, usize)> {
        if depth > MAX_DEPTH {
            return None;
        }
        Some(match *ty.first()? {
            0 => (0, 1),
            U64 | I64 | F64 => (2, 1),
            1..=17 if !matches!(ty[0], 6 | 11) => (1, 1),
            RECORD | MODEL_LIST => (0, 3),
            OPTION => {
                let (slots, len) = item(ty.get(1..)?, depth)?;
                (slots.checked_add(1)?, len + 1)
            }
            SEQUENCE => {
                let (_, len) = item(ty.get(1..)?, depth)?;
                (1, len + 1)
            }
            ARRAY => {
                let count = u32::from_le_bytes(ty.get(1..5)?.try_into().ok()?);
                let (slots, len) = item(ty.get(5..)?, depth)?;
                (slots.checked_mul(count)?, len + 5)
            }
            _ => return None,
        })
    }

    fn item(ty: &[u8], depth: usize) -> Option<(u32, usize)> {
        let nested = matches!(ty.first(), Some(&(RECORD | MODEL_LIST)));
        (!nested).then(|| walk(ty, depth + 1)).flatten()
    }
}

/// One persisted field: its stored name, first schema entry, form and
/// [`persist_ty`] type code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistFieldSchema {
    pub name_str_idx: u16,
    pub slot: u16,
    pub form: PersistForm,
    pub ty: Vec<u8>,
}

/// The archive of one Model: its storage key, whether it is a root (owned by
/// no other Model) and its persisted fields ordered by name bytes. A root
/// with a key is registered when the module loads; an owned child is saved
/// inside its owner's record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelPersistSchema {
    pub model: u16,
    pub key_str_idx: u16,
    pub root: bool,
    pub fields: Vec<PersistFieldSchema>,
}

impl ModelPersistSchema {
    pub const NO_KEY: u16 = u16::MAX;
}

/// A mutating method of a watched Model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchedMethod {
    /// The method's function, whose code holds `ModelCommit`.
    pub function: u16,
    /// The method returns `Result<Change, E>`: an `Err` publishes nothing.
    pub result: bool,
}

/// `#[model(change = C, watch(name = MASK, ..))]`: one revision per watch,
/// each held in two schema entries (`u64`, low word first). When a mutating
/// method of the outermost transaction returns, `predicate` (one `C`
/// parameter, one `u32` result) maps its change to the watches it selects,
/// bit `i` for `revisions[i]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelWatchSchema {
    pub model: u16,
    pub predicate: u16,
    pub revisions: Vec<u16>,
    pub methods: Vec<WatchedMethod>,
}

/// An event type a module declares (`#[event] struct Name { .. }`), given a
/// runtime key when the module loads. Its payload travels as
/// `payload_slots` slots, which a handler reads with `LoadEventSlot`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleEventSchema {
    pub name_str_idx: u16,
    pub route: mirui_schema::api::RouteKind,
    pub payload_slots: u8,
}

impl ModuleEventSchema {
    /// Exclusive upper bound on module-event `BindEvent` ids; ids at or above
    /// this belong to host-registered custom handlers ([`CUSTOM_ID_BASE`]).
    pub const BIND_LIMIT: u16 = CUSTOM_ID_BASE;
    /// `BindEvent` ids from this up to [`Self::BIND_LIMIT`] name the module's
    /// own events, in section order.
    pub const BIND_BASE: u16 = 0x7000;
    /// `BindEvent` ids from this up to [`Self::BIND_BASE`] name a native
    /// import of a described event's binding callable, by import index.
    pub const NATIVE_BIND_BASE: u16 = 0x6000;
}

/// One model field (or named watch revision slot) a view observes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewModelWatch {
    /// Watch flags: [`Self::OPTIONAL`] when the component field is an
    /// `Option<ModelHandle>` (two slots: tag then handle); [`Self::MODULE_MODEL`]
    /// when `source` names a module model directly rather than a component
    /// field slot.
    pub flags: u8,
    /// Slot index in the view's component row (or module model index when
    /// [`Self::MODULE_MODEL`] is set).
    pub source: u16,
    /// Model index in the module's Models section.
    pub model: u16,
    /// Observed field (or watch revision) slot index in `model`.
    pub field: u16,
}

impl ViewModelWatch {
    /// The component field is `Option<ModelHandle>` (two slots: tag, handle).
    pub const OPTIONAL: u8 = 1 << 0;
    /// `source` is a module model index rather than a component field slot.
    pub const MODULE_MODEL: u8 = 1 << 1;
    const KNOWN_FLAGS: u8 = Self::OPTIONAL | Self::MODULE_MODEL;
    /// Bytes of one encoded watch entry.
    const LEN: usize = 8;
}

/// A view the module declares over one of its component types: each entity
/// with a row of `component` is painted at `priority` by the function
/// `fn_idx`, called as `fn(ctx: &mut PaintCtx, entity: Entity)`. A change of
/// the entity's row, any component type in `query_deps`, or any observed
/// model slot in `watches` invalidates the entity as `invalidation` says
/// ([`Self::VISUAL`] or [`Self::LAYOUT`]), as for a native view over its
/// component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewSchema {
    pub name_str_idx: u16,
    /// A component type of the module, by index.
    pub component: u16,
    pub fn_idx: u16,
    pub priority: u8,
    pub invalidation: u8,
    /// Component types queried by the paint function, using the same wire
    /// encoding as `QueryOpen` / `HasComponent` (local index, native import
    /// with `NATIVE_COMP_BIT`, or `BuiltinCompId`).
    pub query_deps: Vec<u16>,
    /// Model field subscriptions installed per entity carrying `component`.
    pub watches: Vec<ViewModelWatch>,
}

impl ViewSchema {
    /// A change repaints the entity.
    pub const VISUAL: u8 = 0;
    /// A change lays the entity out again.
    pub const LAYOUT: u8 = 1;
    /// Fixed header bytes of an entry before its `query_deps` and `watches`.
    const HEADER_LEN: usize = 12;
}

/// A zero-allocation view of one entry in [`SectionKind::Views`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewEntry<'a> {
    pub name_str_idx: u16,
    pub component: u16,
    pub fn_idx: u16,
    pub priority: u8,
    pub invalidation: u8,
    query_deps: &'a [u8],
    watches: &'a [u8],
}

impl<'a> ViewEntry<'a> {
    pub fn query_deps(self) -> impl ExactSizeIterator<Item = u16> + 'a {
        self.query_deps
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
    }

    pub fn watches(self) -> impl ExactSizeIterator<Item = ViewModelWatch> + 'a {
        self.watches
            .chunks_exact(ViewModelWatch::LEN)
            .map(|c| ViewModelWatch {
                flags: c[0],
                source: u16::from_le_bytes([c[2], c[3]]),
                model: u16::from_le_bytes([c[4], c[5]]),
                field: u16::from_le_bytes([c[6], c[7]]),
            })
    }

    pub fn to_schema(self) -> ViewSchema {
        ViewSchema {
            name_str_idx: self.name_str_idx,
            component: self.component,
            fn_idx: self.fn_idx,
            priority: self.priority,
            invalidation: self.invalidation,
            query_deps: self.query_deps().collect(),
            watches: self.watches().collect(),
        }
    }
}

/// A verified [`ModelWatchSchema`].
#[derive(Clone, Copy, Debug)]
pub struct ModelWatchView<'a> {
    pub model: u16,
    pub predicate: u16,
    revisions: &'a [u8],
    methods: &'a [u8],
}

impl<'a> ModelWatchView<'a> {
    pub fn revisions(self) -> impl Iterator<Item = u16> + 'a {
        self.revisions
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
    }

    pub fn methods(self) -> impl Iterator<Item = WatchedMethod> + 'a {
        self.methods.chunks_exact(4).map(|c| WatchedMethod {
            function: u16::from_le_bytes([c[0], c[1]]),
            result: c[2] & 1 != 0,
        })
    }
}

/// A verified [`ModelPersistSchema`].
#[derive(Clone, Copy, Debug)]
pub struct ModelPersistView<'a> {
    pub model: u16,
    pub key_str_idx: u16,
    pub root: bool,
    pub field_count: u16,
    fields: &'a [u8],
}

/// A verified [`PersistFieldSchema`].
#[derive(Clone, Copy, Debug)]
pub struct PersistFieldView<'a> {
    pub name_str_idx: u16,
    pub slot: u16,
    pub form: PersistForm,
    pub ty: &'a [u8],
}

impl<'a> ModelPersistView<'a> {
    pub fn fields(self) -> impl Iterator<Item = Option<PersistFieldView<'a>>> {
        let mut bytes = self.fields;
        (0..self.field_count).map(move |_| {
            let len = usize::from(*bytes.get(5)?);
            let ty = bytes.get(6..6 + len)?;
            let field = PersistFieldView {
                name_str_idx: read_u16(bytes, 0)?,
                slot: read_u16(bytes, 2)?,
                form: match bytes[4] {
                    0 => PersistForm::Value,
                    1 => PersistForm::Slots,
                    _ => return None,
                },
                ty,
            };
            bytes = &bytes[6 + len..];
            Some(field)
        })
    }

    fn byte_len(self) -> Option<usize> {
        let mut len = 0usize;
        for _ in 0..self.field_count {
            len += 6 + usize::from(*self.fields.get(len + 5)?);
        }
        (len <= self.fields.len()).then_some(len)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatPart {
    Literal {
        str_idx: u16,
    },
    Arg {
        arg_idx: u8,
        /// Minimum field width (0 = none).
        width: u8,
        /// Packed formatting flags:
        /// - bits 0..=2: precision (`0` = none, `1..=7` = `precision = bits - 1`, i.e. `.0`..=`.6`)
        /// - bit 3 (`FMT_ZERO_PAD`): zero-pad (`{:04}`)
        /// - bit 4 (`FMT_SIGN_PLUS`): explicit `+` sign (`{:+}`)
        /// - bits 5..=6: radix (`0` = dec, `1` = lower hex `x`, `2` = upper hex `X`, `3` = binary `b`)
        flags: u8,
    },
}

impl FormatPart {
    pub const FMT_ZERO_PAD: u8 = 1 << 3;
    pub const FMT_SIGN_PLUS: u8 = 1 << 4;
    pub const FMT_KIND_DEC: u8 = 0 << 5;
    pub const FMT_KIND_LOWER_HEX: u8 = 1 << 5;
    pub const FMT_KIND_UPPER_HEX: u8 = 2 << 5;
    pub const FMT_KIND_BIN: u8 = 3 << 5;
    pub const FMT_KIND_MASK: u8 = 0b11 << 5;

    pub const fn arg_padded(arg_idx: u8, zero_pad_width: u8) -> Self {
        Self::Arg {
            arg_idx,
            width: zero_pad_width,
            flags: if zero_pad_width > 0 {
                Self::FMT_ZERO_PAD
            } else {
                0
            },
        }
    }

    pub const fn encode_precision(prec: Option<u8>) -> u8 {
        match prec {
            Some(p) if p <= 6 => p + 1,
            _ => 0,
        }
    }

    pub const fn decode_precision(flags: u8) -> Option<u8> {
        let raw = flags & 0x07;
        if raw == 0 { None } else { Some(raw - 1) }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportKind {
    HostModel = 0,
    HostResource = 1,
    HostCompose = 2,
    ModuleCompose = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportEntry {
    pub kind: ImportKind,
    pub namespace_str_idx: u16,
    pub name_str_idx: u16,
    pub sig_hash: u64,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Model = 0,
    Compose = 1,
    Timer = 2,
    System = 3,
    Install = 4,
}

pub const TIMER_MODE_AFTER: u8 = 0;
pub const TIMER_MODE_EVERY: u8 = 1;
pub const TIMER_MODE_REPEAT: u8 = 2;
pub const TIMER_MODE_UNTIL: u8 = 3;

/// Installation parameter tags that carry an index in the descriptor.
pub const INIT_MODEL_SLOT: u8 = 0x80;
pub const INIT_HOST_MODEL: u8 = 0x81;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemDesc {
    pub name_str_idx: u16,
    pub fn_idx: u16,
    /// Scheduling slot, or schedule mode for a timer.
    pub slot: u8,
    pub exported: bool,
    pub timer: bool,
    pub install: bool,
    pub init_param_count: u8,
    pub init_param_types: [u8; 4],
    /// Model or import index, or the enum type ID for an installer's enum value.
    pub init_param_models: [u16; 4],
    pub required_builtin_count: u8,
    pub required_builtins: [u8; 8],
    pub required_local_count: u8,
    pub required_locals: [u16; 8],
    pub timer_period_ms: u32,
    pub timer_aux: u32,
}

impl SystemDesc {
    const LEN: usize = 53;

    pub fn system_slot(self) -> Option<mirui::ecs::SystemSlot> {
        if self.timer {
            return None;
        }
        mirui_schema::system::SystemSlot::from_u8(self.slot).map(mirui::ecs::SystemSlot::from)
    }

    fn encode(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.name_str_idx.to_le_bytes());
        out.extend_from_slice(&self.fn_idx.to_le_bytes());
        out.push(self.slot);
        out.push(
            u8::from(self.exported) | (u8::from(self.timer) << 1) | (u8::from(self.install) << 2),
        );
        out.push(self.init_param_count);
        out.extend_from_slice(&self.init_param_types);
        for model in self.init_param_models {
            out.extend_from_slice(&model.to_le_bytes());
        }
        out.push(self.required_builtin_count);
        out.extend_from_slice(&self.required_builtins);
        out.push(self.required_local_count);
        for local in self.required_locals {
            out.extend_from_slice(&local.to_le_bytes());
        }
        out.extend_from_slice(&self.timer_period_ms.to_le_bytes());
        out.extend_from_slice(&self.timer_aux.to_le_bytes());
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let flags = bytes[5];
        if flags & !7 != 0 {
            return None;
        }
        let read_array = |off| read_u16(bytes, off).unwrap_or_default();
        Some(Self {
            name_str_idx: read_u16(bytes, 0)?,
            fn_idx: read_u16(bytes, 2)?,
            slot: bytes[4],
            exported: flags & 1 != 0,
            timer: flags & 2 != 0,
            install: flags & 4 != 0,
            init_param_count: bytes[6],
            init_param_types: bytes[7..11].try_into().ok()?,
            init_param_models: core::array::from_fn(|i| read_array(11 + i * 2)),
            required_builtin_count: bytes[19],
            required_builtins: bytes[20..28].try_into().ok()?,
            required_local_count: bytes[28],
            required_locals: core::array::from_fn(|i| read_array(29 + i * 2)),
            timer_period_ms: read_u32(bytes, 45)?,
            timer_aux: read_u32(bytes, 49)?,
        })
    }

    fn export_kind(self) -> ExportKind {
        if self.install {
            ExportKind::Install
        } else if self.timer {
            ExportKind::Timer
        } else {
            ExportKind::System
        }
    }

    pub fn scalar_param(tag: u8) -> bool {
        matches!(
            ValTag::from_u8(tag),
            Some(
                ValTag::Bool
                    | ValTag::I32
                    | ValTag::U32
                    | ValTag::Fixed
                    | ValTag::Color
                    | ValTag::BuiltinColorToken
                    | ValTag::Dimension
                    | ValTag::Enum
                    | ValTag::ConstStr
                    | ValTag::Entity
            )
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportEntry {
    pub kind: ExportKind,
    pub name_str_idx: u16,
    pub target_idx: u16,
    pub sig_hash: u64,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BundleAssetKind {
    Font = 0,
    Image = 1,
    Vector = 2,
    I18n = 3,
    Frames = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BundleAssetEntry {
    pub kind: BundleAssetKind,
    pub name_str_idx: u16,
    pub mirx_chunk_index: u16,
    pub size_hint: u16,
}

/// Functions evaluated once when installing a named event callback.
///
/// `functions` give the handler's installation arguments; `options` give
/// the option arguments of a described event (`count` in `on Tap(2)`), one
/// function per argument slot, passed to its binding callable after the
/// entity. Without options the event's default options apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventCaptures {
    pub deferred: bool,
    pub count: u8,
    pub functions: [u16; 4],
    pub option_count: u8,
    pub options: [u16; mirui_schema::api::MAX_EVENT_OPTION_SLOTS],
    /// With `record_slots > 0` and no installation argument functions:
    /// function `record_fn` (no parameters, `record_slots` results) runs
    /// once at mount, and the handler takes its results as its parameters
    /// on every run.
    pub record_fn: u16,
    pub record_slots: u8,
}

impl EventCaptures {
    /// Installation arguments without event options.
    pub const fn new(deferred: bool, count: u8, functions: [u16; 4]) -> Self {
        Self {
            deferred,
            count,
            functions,
            option_count: 0,
            options: [0; mirui_schema::api::MAX_EVENT_OPTION_SLOTS],
            record_fn: 0,
            record_slots: 0,
        }
    }

    /// The installation argument functions.
    pub fn functions(&self) -> &[u16] {
        &self.functions[..usize::from(self.count)]
    }

    /// The option argument functions.
    pub fn options(&self) -> &[u16] {
        &self.options[..usize::from(self.option_count)]
    }
}

/// Header bit of a named event binding: option argument functions follow.
const EVENT_OPTIONS_FLAG: u8 = 0x40;
/// Header bit of a named event binding: a capture record function and its
/// slot count follow the other functions.
const EVENT_RECORD_FLAG: u8 = 0x20;
/// Most slots of an event binding's capture record.
pub const MAX_EVENT_RECORD_SLOTS: u8 = 64;

/// The value type of a typed animated signal (`BindAnimatedSignal`'s
/// `kind`, `ReadAnimatedSignal`'s `imm`): the value crosses in the slots of
/// its described layout. 0 is the legacy one-slot form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AnimatedKind {
    I32 = 1,
    U8 = 2,
    Fixed = 3,
    Color = 4,
    Dimension = 5,
    FontSize = 6,
}

impl AnimatedKind {
    /// Slots of the `Transition` a typed `transition_fn` returns.
    pub const TRANSITION_SLOTS: u16 =
        <mirui::anim::Transition as mirui::api::ApiType>::SLOTS as u16;

    pub const fn from_u8(raw: u8) -> Option<Self> {
        Some(match raw {
            1 => Self::I32,
            2 => Self::U8,
            3 => Self::Fixed,
            4 => Self::Color,
            5 => Self::Dimension,
            6 => Self::FontSize,
            _ => return None,
        })
    }

    pub const fn from_u16(raw: u16) -> Option<Self> {
        if raw > u8::MAX as u16 {
            return None;
        }
        Self::from_u8(raw as u8)
    }

    /// Slots of the value's described layout.
    pub const fn slots(self) -> u16 {
        use mirui::api::ApiType;
        (match self {
            Self::I32 => <i32 as ApiType>::SLOTS,
            Self::U8 => <u8 as ApiType>::SLOTS,
            Self::Fixed => <mirui::types::Fixed as ApiType>::SLOTS,
            Self::Color => <mirui::types::Color as ApiType>::SLOTS,
            Self::Dimension => <mirui::types::Dimension as ApiType>::SLOTS,
            Self::FontSize => <mirui::ui::FontSize as ApiType>::SLOTS,
        }) as u16
    }
}

/// Compact UI tree blueprint operation encoded flat in the `Blueprints` section
/// so `mirvm` mounts widgets directly from `&[u8]` with zero intermediate AST allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlueprintOp {
    /// Header of a class descriptor, followed by constant style operations.
    StyleClass {
        name_idx: u16,
    },
    /// A class field with no corresponding widget property opcode.
    SetClassField {
        field: mirui_schema::style::StyleFieldId,
        const_idx: u16,
    },
    AttachLocalComponent {
        type_id: u16,
        init_fn_idx: u16,
    },
    AttachEnchant {
        enchant_id: u16,
        arg_count: u8,
        const_args: [u16; 6],
    },
    AttachEnchantDynamic {
        enchant_id: u16,
        arg_count: u8,
        arg_fns: [u16; 6],
    },
    SetPresence {
        spec: PresenceSpec,
        is_exit: bool,
        is_ui_layer: bool,
    },
    /// Spawn a built-in widget (`mirui_schema::widget::WidgetId as u16`) under the
    /// current parent and push it onto the blueprint parent stack.
    SpawnWidget {
        widget_id: u16,
    },
    /// Pop the current widget off the blueprint parent stack.
    PopWidget,
    /// Set a static built-in property (`PropId as u16`) using a `ConstPool` value.
    SetConstProp {
        prop_id: u16,
        const_idx: u16,
    },
    /// Set static text (or bounded text capacity) on the current widget.
    SetStaticText {
        str_idx: u16,
        capacity: u16,
    },
    /// Assign a `NamedId` string from the string pool to the current widget.
    SetNamedId {
        str_idx: u16,
    },
    /// Set uniform padding (in integer pixels) on the current widget.
    SetPaddingPx {
        all_px: i16,
    },
    /// Set horizontal/vertical padding in integer pixels.
    SetPaddingHvPx {
        h_px: i16,
        v_px: i16,
    },
    /// Set `row_gap` and `column_gap` in integer pixels.
    SetGapPx {
        gap_px: i16,
    },
    /// Set `grow` (Fixed raw) on the current widget.
    SetGrow {
        fixed_raw: i32,
    },
    /// Reserve the document and preedit buffers of a `TextInput`; `u16::MAX`
    /// keeps the default.
    SetTextEditingCapacity {
        capacity: u16,
        preedit_capacity: u16,
    },
    /// Style fields the author wrote on the widget; class rules leave them
    /// alone. Precedes the `PropId::Class` operation.
    SetStyleExplicit {
        mask: u64,
    },
    /// Attach `TextEditing` to the current widget, sharing the document returned
    /// by `fn_idx`; `u16::MAX` creates a private one.
    BindTextEditing {
        fn_idx: u16,
    },
    /// Bind a reactive property (`PropId`) driven by function `fn_idx` (0 args -> Val).
    BindReactiveProp {
        prop_id: u16,
        fn_idx: u16,
    },
    /// Bind a reactive formatted text effect (`fn_idx` writes scratch/const str -> bounded Text).
    BindReactiveText {
        fn_idx: u16,
        capacity: u16,
    },
    /// Bind a dynamic `LayoutBinding` (`1..=4` dependencies; each axis is `0 = Width, 1 = Height`
    /// and `named_str == u16::MAX` selects the nearest container) driven by `fn_idx`.
    BindResponsiveProp {
        prop_id: u16,
        fn_idx: u16,
        dep_count: u8,
        dep_axes: [u8; 4],
        dep_named_strs: [u16; 4],
    },
    /// A `@` value of a typed `ui!` tree, in the widget's `LayoutBinding`
    /// as [`Self::BindResponsiveProp`] is: `fn_idx` takes the widget, reads
    /// the layout values, applies the value through the prop's native
    /// apply and returns whether it changed.
    BindNativeLayoutProp {
        fn_idx: u16,
        dep_count: u8,
        dep_axes: [u8; 4],
        dep_named_strs: [u16; 4],
    },
    /// Bind a notification/gesture event (`mirui_schema::event::EventId as u16`) to `fn_idx`.
    BindEvent {
        event_id: u16,
        fn_idx: u16,
        captures: Option<EventCaptures>,
    },
    /// Bind a `WidgetConstruction` callback (`LazyList::CreateCell`) returning `Entity`.
    BindCreateCell {
        fn_idx: u16,
    },
    /// Invoke a host- or sibling-module-exported compose function (`import_idx`)
    /// under the current parent, optionally evaluating `arg_count` (`0..=4`) argument
    /// expression functions (`arg_fns`) before mounting.
    MountHostCompose {
        import_idx: u16,
        arg_count: u8,
        arg_fns: [u16; 4],
    },
    /// Set localized i18n text (`Localized::dynamic(key)`) on the current `Text` widget.
    SetLocalizedText {
        str_idx: u16,
    },
    /// Bind a reactive dynamic `walk ${ 0..count }` loop reconciling child subtrees under
    /// the current widget whenever `count_fn_idx` changes.
    BindReactiveWalk {
        count_fn_idx: u16,
        item_bp_idx: u16,
        var_arg_idx: u8,
    },
    /// Bind a keyed `walk` over the owned list `list` of the model instance
    /// `owner_fn_idx` returns: one subtree of `item_bp_idx` per item, keyed
    /// by the item's `ModelItemId` and given the item's handle as compose
    /// argument `var_arg_idx`, reconciled by the native keyed rows whenever
    /// the list's structure changes (format minor 15).
    BindListWalk {
        owner_fn_idx: u16,
        list: u16,
        item_bp_idx: u16,
        var_arg_idx: u8,
    },
    /// Run function `count_fn_idx` (no parameters, an `i32` result) once
    /// and mount blueprint `item_bp_idx` in place under the current parent
    /// that many times, each with compose argument `var_arg_idx` set to its
    /// index: a `ui!` `walk` without `$`, which the native expansion runs
    /// once where it stands.
    MountWalk {
        count_fn_idx: u16,
        item_bp_idx: u16,
        var_arg_idx: u8,
    },
    /// Set the transition of one animation slot on the current widget, in
    /// the widget's own layer (`is_ui_layer`) or its `style:` preset layer.
    SetAnimSlot {
        slot: u8,
        kind_or_ease: u8,
        duration_ms: u16,
        param_raw: i32,
        is_ui_layer: bool,
    },
    SetAnimSlotDynamic {
        slot: u8,
        fn_idx: u16,
        is_ui_layer: bool,
    },
    BindBranchVisibility {
        fn_idx: u16,
    },
    MountLocalCompose {
        name_idx: u16,
        arg_count: u8,
        arg_fns: [u16; 4],
    },
    /// Bind compose argument `arg_idx` to an animated signal of the value
    /// `value_fn` reads, moving by the transition `transition_fn` returns.
    /// `kind` 0: both return one legacy slot (`Val::transition`, a tagged
    /// value); otherwise both return typed layouts, the `Transition` as a
    /// native argument carries it and the value as [`AnimatedKind`] `kind`.
    BindAnimatedSignal {
        arg_idx: u8,
        transition_fn: u16,
        value_fn: u16,
        kind: u8,
    },
    /// Spawn a widget under the current parent through function `fn_idx`
    /// (`fn(parent: Entity) -> Entity`, making the described native calls
    /// of the widget's construction) and push it onto the parent stack.
    SpawnNative {
        fn_idx: u16,
    },
    /// Run function `fn_idx` (`fn(widget: Entity)`, no result) on the
    /// current widget: static values applied through described native
    /// calls.
    SetNativeProp {
        fn_idx: u16,
    },
    /// Bind a reactive value applied through described native calls:
    /// function `fn_idx` (`fn(widget: Entity, mode: u8)`, no result) runs
    /// in an effect of `role` on the current widget, the way
    /// `BindReactiveProp` does, with `mode` = `PropMode::BindInitial` on
    /// its first run and `PropMode::BindUpdate` on later ones.
    BindNativeProp {
        fn_idx: u16,
        role: mirui_schema::prop::PropertyEffectRole,
    },
    /// `BindNativeProp` whose function keeps a value of `state_slots`
    /// slots (1 to [`MAX_BIND_STATE_SLOTS`]) between runs:
    /// `fn(widget: Entity, mode: u8, state) -> state`, the state zero words
    /// on the first run and the previous run's result on later ones, owned
    /// by the effect. A `style: $ ..` binding keeps the fields it applied.
    BindStatefulProp {
        fn_idx: u16,
        role: mirui_schema::prop::PropertyEffectRole,
        state_slots: u8,
    },
    /// Run function `select_fn` (no parameters, an `i32` result) once and,
    /// when it returns `i` in `0..count`, mount blueprint `first_bp + i`
    /// in place under the current parent: a `ui!` `if` or `match` without
    /// `$`, which runs the chosen body where it stands.
    MountBranch {
        select_fn: u16,
        first_bp: u16,
        count: u8,
    },
    /// Mount every blueprint of `first_bp..first_bp + count` under the
    /// current parent, keep each one's roots as a cached branch, and show
    /// the branch function `select_fn` (no parameters, an `i32` result; one
    /// outside `0..count` shows none) selects, in a maintenance effect of
    /// the parent: a `$ if` or `$ match`.
    BindBranches {
        select_fn: u16,
        first_bp: u16,
        count: u8,
    },
    /// In a maintenance effect of the current parent, run `select_fn` (as
    /// for `BindBranches`) and mount blueprint `first_bp + i` anew on every
    /// run, retiring the roots the previous run mounted; the roots keep the
    /// op's place among their siblings: a `$ match` whose patterns bind,
    /// whose arm is built from the values of each run.
    RebuildBranch {
        select_fn: u16,
        first_bp: u16,
        count: u8,
    },
    /// End of blueprint stream.
    End,
}

const BP_TAG_SPAWN_WIDGET: u8 = 1;
const BP_TAG_POP_WIDGET: u8 = 2;
const BP_TAG_SET_CONST_PROP: u8 = 3;
const BP_TAG_SET_STATIC_TEXT: u8 = 4;
const BP_TAG_SET_NAMED_ID: u8 = 5;
const BP_TAG_SET_PADDING_PX: u8 = 6;
const BP_TAG_SET_PADDING_HV_PX: u8 = 7;
const BP_TAG_SET_GAP_PX: u8 = 8;
const BP_TAG_SET_GROW: u8 = 9;
const BP_TAG_BIND_REACTIVE_PROP: u8 = 10;
const BP_TAG_BIND_REACTIVE_TEXT: u8 = 11;
const BP_TAG_BIND_RESPONSIVE_PROP: u8 = 12;
const BP_TAG_BIND_EVENT: u8 = 13;
const BP_TAG_BIND_CREATE_CELL: u8 = 14;
const BP_TAG_MOUNT_HOST_COMPOSE: u8 = 15;
const BP_TAG_SET_LOCALIZED_TEXT: u8 = 16;
const BP_TAG_BIND_REACTIVE_WALK: u8 = 17;
const BP_TAG_SET_ANIM_SLOT: u8 = 18;
const BP_TAG_SET_ANIM_SLOT_DYNAMIC: u8 = 19;
pub const MAX_ANIM_OVERRIDE_DEPTH: u8 = 8;

/// Argument and result slots of one foreign native call together; a module
/// importing a wider callable is rejected. Calls into the VM's own `lang`
/// namespace are not limited.
pub const MAX_NATIVE_CALL_SLOTS: usize = 64;
const BP_TAG_BIND_ANIMATED_SIGNAL: u8 = 20;
const BP_TAG_BIND_BRANCH_VISIBILITY: u8 = 21;
const BP_TAG_MOUNT_LOCAL_COMPOSE: u8 = 22;
const BP_TAG_ATTACH_ENCHANT: u8 = 23;
const BP_TAG_ATTACH_ENCHANT_DYNAMIC: u8 = 24;
const BP_TAG_SET_PRESENCE: u8 = 25;

/// The layer byte of an animation slot operation: `0` or `1`.
fn layer_flag(byte: u8) -> Option<bool> {
    match byte {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}
const BP_TAG_ATTACH_LOCAL_COMPONENT: u8 = 26;
const BP_TAG_BIND_NAMED_EVENT: u8 = 27;
const BP_TAG_STYLE_CLASS: u8 = 28;
const BP_TAG_SET_CLASS_FIELD: u8 = 29;
const BP_TAG_SET_TEXT_EDITING_CAPACITY: u8 = 30;
const BP_TAG_SET_STYLE_EXPLICIT: u8 = 31;
const BP_TAG_BIND_TEXT_EDITING: u8 = 32;
const BP_TAG_SPAWN_NATIVE: u8 = 33;
const BP_TAG_SET_NATIVE_PROP: u8 = 34;
const BP_TAG_BIND_NATIVE_PROP: u8 = 35;
const BP_TAG_MOUNT_BRANCH: u8 = 38;
const BP_TAG_BIND_BRANCHES: u8 = 39;
const BP_TAG_REBUILD_BRANCH: u8 = 40;
const BP_TAG_BIND_STATEFUL_PROP: u8 = 41;
const BP_TAG_BIND_LIST_WALK: u8 = 42;
const BP_TAG_MOUNT_WALK: u8 = 43;
const BP_TAG_BIND_NATIVE_LAYOUT_PROP: u8 = 44;
/// Most slots of state a [`BlueprintOp::BindStatefulProp`] keeps.
pub const MAX_BIND_STATE_SLOTS: u8 = 4;
const BP_TAG_END: u8 = 255;

/// Zero-copy borrowed view of a verified `MRVM` binary module.
#[derive(Clone, Copy, Debug)]
pub struct ModuleView<'a> {
    bytes: &'a [u8],
    pub format_minor: u16,
    pub capabilities: CapabilityMask,
    pub abi_fingerprint: u64,
    module_name_str_idx: u16,
    strings: &'a [u8],
    const_pool: &'a [u8],
    const_blobs: &'a [u8],
    models: &'a [u8],
    functions: &'a [u8],
    code: &'a [u8],
    imports: &'a [u8],
    exports: &'a [u8],
    format_specs: &'a [u8],
    blueprints: &'a [u8],
    bundle_assets: &'a [u8],
    components: &'a [u8],
    systems: &'a [u8],
    const_data: &'a [u8],
    native_imports: &'a [u8],
    native_deps: &'a [u8],
    model_persist: &'a [u8],
    model_watch: &'a [u8],
    module_events: &'a [u8],
    views: &'a [u8],
}

/// The high bit of a component field's type tag represents `Option<scalar>`.
pub const OPTIONAL_COMPONENT_FIELD: u8 = 0x80;

/// A component field's type tag for one slot of a multi-slot plain value
/// (a described value such as `Motion`): typed code reads and writes the
/// value's slots as consecutive fields, whatever tag each slot carries.
pub const PLAIN_COMPONENT_FIELD: u8 = ValTag::Unit as u8;

/// Wire descriptor for a module-local scalar field.
#[derive(Clone, Copy, Debug)]
pub struct ComponentFieldSchema {
    /// Field name in the module's string pool.
    pub name_str_idx: u16,
    /// Scalar `ValTag` with the optional-field flag when applicable.
    pub ty_tag: u8,
    /// Compact non-zero enum schema fingerprint for `Enum` / `Option<Enum>` fields (0 if unspecified).
    pub enum_hash: u8,
    /// Field value before the initializer runs.
    pub default_val: Val,
}

impl ComponentFieldSchema {
    pub(crate) fn accepts(self, val: Val) -> bool {
        if self.ty_tag == ValTag::Handle as u8 {
            // A motion slot, or a model handle (a plain value, as a native
            // model handle is).
            return val.motion_slot().is_some()
                || crate::model::ModelSlotId::of_handle(val).is_some();
        }
        if self.ty_tag == PLAIN_COMPONENT_FIELD {
            // Frame-scoped values and motion slots own state a plain slot
            // does not keep.
            return !matches!(
                val.tag_enum(),
                Some(ValTag::ScratchStr | ValTag::TempArena | ValTag::EventRef)
            ) && val.motion_slot().is_none();
        }
        if val.is_none() {
            return self.ty_tag & OPTIONAL_COMPONENT_FIELD != 0
                || self.ty_tag == ValTag::Entity as u8;
        }
        match ValTag::from_u8(self.ty_tag & !OPTIONAL_COMPONENT_FIELD) {
            Some(ValTag::BuiltinColorToken) => matches!(
                val.tag_enum(),
                Some(ValTag::BuiltinColorToken | ValTag::CustomColorToken)
            ),
            Some(ValTag::ConstStr) => {
                matches!(val.tag_enum(), Some(ValTag::ConstStr | ValTag::ScratchStr))
                    || val.as_string_slot().is_ok()
            }
            Some(ValTag::Enum) => {
                matches!(val.tag_enum(), Some(ValTag::Enum | ValTag::EnumPayload))
            }
            Some(tag) => val.tag == tag as u8,
            None => false,
        }
    }
}

/// Borrowed schema for a module-local component.
#[derive(Clone, Copy, Debug)]
pub struct ComponentView<'a> {
    /// Component name in the module's string pool.
    pub name_str_idx: u16,
    /// Number of scalar fields.
    pub field_count: u8,
    fields: &'a [u8],
}

impl ComponentView<'_> {
    pub(crate) fn has_motion(self) -> bool {
        self.get_field(0)
            .is_some_and(|field| field.ty_tag == ValTag::Handle as u8)
    }
}

impl ComponentView<'_> {
    /// Read the field at its declaration index.
    pub fn get_field(self, index: u8) -> Option<ComponentFieldSchema> {
        let start = usize::from(index) * 12;
        let bytes = self.fields.get(start..start + 12)?;
        Some(ComponentFieldSchema {
            name_str_idx: read_u16(bytes, 0)?,
            ty_tag: bytes[2],
            enum_hash: bytes[3],
            default_val: Val::from_le_bytes(bytes[4..].try_into().ok()?),
        })
    }
}

fn read_component(bytes: &[u8]) -> Option<(ComponentView<'_>, &[u8])> {
    let name_str_idx = read_u16(bytes, 0)?;
    let field_count = *bytes.get(2)?;
    if *bytes.get(3)? != 0 {
        return None;
    }
    let end = 4 + usize::from(field_count) * 12;
    let fields = bytes.get(4..end)?;
    Some((
        ComponentView {
            name_str_idx,
            field_count,
            fields,
        },
        &bytes[end..],
    ))
}

impl<'a> ModuleView<'a> {
    /// Count module-local component declarations.
    pub fn component_count(&self) -> u16 {
        read_u16(self.components, 0).unwrap_or(0)
    }

    /// Iterate component schemas in local type ID order.
    pub fn iter_components(&self) -> impl Iterator<Item = ComponentView<'a>> {
        let mut bytes = self.components.get(2..).unwrap_or_default();
        (0..self.component_count()).map_while(move |_| {
            let (schema, rest) = read_component(bytes)?;
            bytes = rest;
            Some(schema)
        })
    }

    /// Resolve a module-local component type ID.
    pub fn get_component(&self, type_id: u16) -> Option<ComponentView<'a>> {
        self.iter_components().nth(usize::from(type_id))
    }

    /// Count system and timer declarations.
    pub fn system_count(&self) -> u16 {
        read_u16(self.systems, 0).unwrap_or(0)
    }

    pub fn get_system(&self, index: u16) -> Option<SystemDesc> {
        if index >= self.system_count() {
            return None;
        }
        let start = 2 + usize::from(index) * SystemDesc::LEN;
        SystemDesc::decode(self.systems.get(start..start + SystemDesc::LEN)?)
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_i16(bytes: &[u8], offset: usize) -> Option<i16> {
    read_u16(bytes, offset).map(|v| v as i16)
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32(bytes: &[u8], offset: usize) -> Option<i32> {
    read_u32(bytes, offset).map(|v| v as i32)
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let slice = bytes.get(offset..end)?;
    Some(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

impl<'a> ModuleView<'a> {
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    pub const fn format_minor(&self) -> u16 {
        self.format_minor
    }

    pub fn module_name(&self) -> Option<&'a str> {
        if self.module_name_str_idx == u16::MAX {
            None
        } else {
            self.get_str(self.module_name_str_idx)
        }
    }

    pub fn string_count(&self) -> u16 {
        if self.strings.len() < 2 {
            return 0;
        }
        read_u16(self.strings, 0).unwrap_or(0)
    }

    pub fn get_str(&self, index: u16) -> Option<&'a str> {
        let count = self.string_count();
        if index >= count {
            return None;
        }
        let table_entry = 2usize.checked_add(usize::from(index).checked_mul(6)?)?;
        let off = usize::try_from(read_u32(self.strings, table_entry)?).ok()?;
        let len = usize::from(read_u16(self.strings, table_entry.checked_add(4)?)?);
        let data_base = 2usize.checked_add(usize::from(count).checked_mul(6)?)?;
        let start = data_base.checked_add(off)?;
        let end = start.checked_add(len)?;
        let slice = self.strings.get(start..end)?;
        core::str::from_utf8(slice).ok()
    }

    pub fn const_count(&self) -> u16 {
        u16::try_from(self.const_pool.len() / 8).unwrap_or(u16::MAX)
    }

    pub fn get_const(&self, index: u16) -> Option<Val> {
        let off = usize::from(index).checked_mul(8)?;
        let end = off.checked_add(8)?;
        let slice = self.const_pool.get(off..end)?;
        Some(Val::from_le_bytes(slice.try_into().ok()?))
    }

    pub fn get_const_blob(&self, index: u16) -> Option<&'a [u8; 72]> {
        let start = usize::from(index).checked_mul(72)?;
        self.const_blobs
            .get(start..start.checked_add(72)?)?
            .try_into()
            .ok()
    }

    /// Number of slots in the constant data section.
    pub fn const_data_len(&self) -> u16 {
        u16::try_from(self.const_data.len() / 8).unwrap_or(u16::MAX)
    }

    /// Read one constant data slot.
    pub fn const_data_slot(&self, offset: u32) -> Option<Val> {
        let off = usize::try_from(offset).ok()?.checked_mul(8)?;
        let slice = self.const_data.get(off..off.checked_add(8)?)?;
        Some(Val::from_le_bytes(slice.try_into().ok()?))
    }

    pub fn native_import_count(&self) -> u16 {
        u16::try_from(self.native_imports.len() / NATIVE_IMPORT_LEN).unwrap_or(u16::MAX)
    }

    pub fn get_native_import(&self, index: u16) -> Option<NativeImport> {
        let off = usize::from(index).checked_mul(NATIVE_IMPORT_LEN)?;
        let slice = self
            .native_imports
            .get(off..off.checked_add(NATIVE_IMPORT_LEN)?)?;
        Some(NativeImport {
            dependency: read_u16(slice, 0)?,
            local_id: read_u16(slice, 2)?,
            param_slots: read_u16(slice, 4)?,
            ret_slots: read_u16(slice, 6)?,
        })
    }

    /// Watched Models; an entry that does not parse is `None`.
    pub fn iter_model_watch(&self) -> impl Iterator<Item = Option<ModelWatchView<'a>>> {
        let count = read_u16(self.model_watch, 0).unwrap_or(0);
        let mut rest = self.model_watch.get(2..).unwrap_or(&[]);
        (0..count).map(move |_| {
            let revisions = usize::from(read_u16(rest, 4)?) * 2;
            let methods = usize::from(read_u16(rest, 6)?) * 4;
            let view = ModelWatchView {
                model: read_u16(rest, 0)?,
                predicate: read_u16(rest, 2)?,
                revisions: rest.get(8..8 + revisions)?,
                methods: rest.get(8 + revisions..8 + revisions + methods)?,
            };
            rest = &rest[8 + revisions + methods..];
            Some(view)
        })
    }

    /// The module's own event types; an entry that does not parse is `None`.
    pub fn iter_module_events(&self) -> impl Iterator<Item = Option<ModuleEventSchema>> + 'a {
        let bytes = self.module_events;
        let count = read_u16(bytes, 0).unwrap_or(0);
        (0..usize::from(count)).map(move |i| {
            let at = 2 + i * 4;
            Some(ModuleEventSchema {
                name_str_idx: read_u16(bytes, at)?,
                route: mirui_schema::api::RouteKind::from_u8(*bytes.get(at + 2)?)?,
                payload_slots: *bytes.get(at + 3)?,
            })
        })
    }

    /// The views the module declares; an entry that does not parse is
    /// `None`.
    pub fn iter_views(&self) -> impl Iterator<Item = Option<ViewEntry<'a>>> + 'a {
        let bytes = self.views;
        let count = usize::from(read_u16(bytes, 0).unwrap_or(0));
        let mut cursor = 2usize;
        (0..count).map(move |_| {
            let entry = parse_view_entry(bytes, &mut cursor)?;
            Some(entry)
        })
    }

    /// The `index`th view the module declares.
    pub fn view_at(&self, index: u16) -> Option<ViewEntry<'a>> {
        self.iter_views().nth(usize::from(index)).flatten()
    }

    /// The `index`th event type the module declares.
    pub fn module_event(&self, index: u16) -> Option<ModuleEventSchema> {
        self.iter_module_events().nth(usize::from(index)).flatten()
    }

    /// Whether any Model has watches.
    pub fn has_model_watch(&self) -> bool {
        read_u16(self.model_watch, 0).unwrap_or(0) != 0
    }

    /// Persistent Models; an entry that does not parse is `None`.
    pub fn iter_model_persist(&self) -> impl Iterator<Item = Option<ModelPersistView<'a>>> {
        let count = read_u16(self.model_persist, 0).unwrap_or(0);
        let mut rest = self.model_persist.get(2..).unwrap_or(&[]);
        (0..count).map(move |_| {
            let mut view = ModelPersistView {
                model: read_u16(rest, 0)?,
                key_str_idx: read_u16(rest, 2)?,
                root: read_u16(rest, 4)? & 1 != 0,
                field_count: read_u16(rest, 6)?,
                fields: rest.get(8..)?,
            };
            let len = view.byte_len()?;
            view.fields = &view.fields[..len];
            rest = &rest[8 + len..];
            Some(view)
        })
    }

    pub fn native_dep_count(&self) -> u16 {
        u16::try_from(self.native_deps.len() / NATIVE_DEP_LEN).unwrap_or(u16::MAX)
    }

    pub fn get_native_dep(&self, index: u16) -> Option<NativeDep> {
        let off = usize::from(index).checked_mul(NATIVE_DEP_LEN)?;
        let slice = self
            .native_deps
            .get(off..off.checked_add(NATIVE_DEP_LEN)?)?;
        Some(NativeDep {
            namespace_str_idx: read_u16(slice, 0)?,
            version: read_u32(slice, 4)?,
            fingerprint: u64::from_le_bytes(slice.get(8..16)?.try_into().ok()?),
        })
    }

    pub fn function_count(&self) -> u16 {
        u16::try_from(self.functions.len() / FUNCTION_HEADER_LEN).unwrap_or(u16::MAX)
    }

    pub fn get_function(&self, index: u16) -> Option<FunctionHeader> {
        let off = usize::from(index).checked_mul(FUNCTION_HEADER_LEN)?;
        let end = off.checked_add(FUNCTION_HEADER_LEN)?;
        let slice = self.functions.get(off..end)?;
        Some(FunctionHeader {
            name_str_idx: read_u16(slice, 0)?,
            flags: FunctionFlags(read_u16(slice, 2)?),
            param_slots: read_u16(slice, 4)?,
            ret_slots: read_u16(slice, 6)?,
            local_slots: read_u16(slice, 8)?,
            max_stack: read_u16(slice, 10)?,
            code_offset: read_u32(slice, 12)?,
            code_len: read_u32(slice, 16)?,
        })
    }

    pub fn find_function(&self, name: &str) -> Option<u16> {
        for idx in 0..self.function_count() {
            let hdr = self.get_function(idx)?;
            if self.get_str(hdr.name_str_idx) == Some(name) {
                return Some(idx);
            }
        }
        None
    }

    pub fn function_code(&self, hdr: FunctionHeader) -> Option<&'a [u8]> {
        let start = usize::try_from(hdr.code_offset).ok()?;
        let len = usize::try_from(hdr.code_len).ok()?;
        let end = start.checked_add(len)?;
        self.code.get(start..end)
    }

    pub fn import_count(&self) -> u16 {
        u16::try_from(self.imports.len() / 16).unwrap_or(u16::MAX)
    }

    pub fn get_import(&self, index: u16) -> Option<ImportEntry> {
        let off = usize::from(index).checked_mul(16)?;
        let end = off.checked_add(16)?;
        let slice = self.imports.get(off..end)?;
        let kind = match slice[0] {
            0 => ImportKind::HostModel,
            1 => ImportKind::HostResource,
            2 => ImportKind::HostCompose,
            3 => ImportKind::ModuleCompose,
            _ => return None,
        };
        Some(ImportEntry {
            kind,
            namespace_str_idx: read_u16(slice, 2)?,
            name_str_idx: read_u16(slice, 4)?,
            sig_hash: read_u64(slice, 8)?,
        })
    }

    pub fn export_count(&self) -> u16 {
        u16::try_from(self.exports.len() / 16).unwrap_or(u16::MAX)
    }

    pub fn get_export(&self, index: u16) -> Option<ExportEntry> {
        let off = usize::from(index).checked_mul(16)?;
        let end = off.checked_add(16)?;
        let slice = self.exports.get(off..end)?;
        let kind = match slice[0] {
            0 => ExportKind::Model,
            1 => ExportKind::Compose,
            2 => ExportKind::Timer,
            3 => ExportKind::System,
            4 => ExportKind::Install,
            _ => return None,
        };
        Some(ExportEntry {
            kind,
            name_str_idx: read_u16(slice, 2)?,
            target_idx: read_u16(slice, 4)?,
            sig_hash: read_u64(slice, 8)?,
        })
    }

    pub fn model_count(&self) -> u16 {
        if self.models.len() < 2 {
            return 0;
        }
        read_u16(self.models, 0).unwrap_or(0)
    }

    /// Iterate over model schemas in the `Models` section without allocating per field.
    pub fn iter_models(&self) -> ModelIter<'a> {
        let count = self.model_count();
        ModelIter {
            bytes: self.models,
            offset: if self.models.len() >= 2 {
                2
            } else {
                self.models.len()
            },
            remaining: count,
        }
    }

    pub fn format_spec_count(&self) -> u16 {
        if self.format_specs.len() < 2 {
            return 0;
        }
        read_u16(self.format_specs, 0).unwrap_or(0)
    }

    pub fn format_spec_parts(&self, index: u16) -> Option<FormatPartIter<'a>> {
        let count = self.format_spec_count();
        if index >= count {
            return None;
        }
        let table_entry = 2usize.checked_add(usize::from(index).checked_mul(6)?)?;
        let off = usize::try_from(read_u32(self.format_specs, table_entry)?).ok()?;
        let part_count = read_u16(self.format_specs, table_entry.checked_add(4)?)?;
        let data_base = 2usize.checked_add(usize::from(count).checked_mul(6)?)?;
        let byte_len = usize::from(part_count).checked_mul(4)?;
        let start = data_base.checked_add(off)?;
        let end = start.checked_add(byte_len)?;
        let slice = self.format_specs.get(start..end)?;
        Some(FormatPartIter {
            bytes: slice,
            pos: 0,
        })
    }

    pub fn blueprint_count(&self) -> u16 {
        if self.blueprints.len() < 2 {
            return 0;
        }
        read_u16(self.blueprints, 0).unwrap_or(0)
    }

    pub fn blueprint_stream(&self, index: u16) -> Option<BlueprintIter<'a>> {
        let count = self.blueprint_count();
        if index >= count {
            return None;
        }
        let table_entry = 2usize.checked_add(usize::from(index).checked_mul(8)?)?;
        let off = usize::try_from(read_u32(self.blueprints, table_entry)?).ok()?;
        let len = usize::try_from(read_u32(self.blueprints, table_entry.checked_add(4)?)?).ok()?;
        let data_base = 2usize.checked_add(usize::from(count).checked_mul(8)?)?;
        let start = data_base.checked_add(off)?;
        let end = start.checked_add(len)?;
        let slice = self.blueprints.get(start..end)?;
        Some(BlueprintIter {
            bytes: slice,
            pos: 0,
        })
    }

    pub fn bundle_asset_count(&self) -> u16 {
        u16::try_from(self.bundle_assets.len() / 8).unwrap_or(u16::MAX)
    }

    pub fn get_bundle_asset(&self, index: u16) -> Option<BundleAssetEntry> {
        let off = usize::from(index).checked_mul(8)?;
        let end = off.checked_add(8)?;
        let slice = self.bundle_assets.get(off..end)?;
        let kind = match slice[0] {
            0 => BundleAssetKind::Font,
            1 => BundleAssetKind::Image,
            2 => BundleAssetKind::Vector,
            3 => BundleAssetKind::I18n,
            4 => BundleAssetKind::Frames,
            _ => return None,
        };
        Some(BundleAssetEntry {
            kind,
            name_str_idx: read_u16(slice, 2)?,
            mirx_chunk_index: read_u16(slice, 4)?,
            size_hint: read_u16(slice, 6)?,
        })
    }
}

pub struct ModelIter<'a> {
    bytes: &'a [u8],
    offset: usize,
    remaining: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct ModelView<'a> {
    pub name_str_idx: u16,
    pub exported: bool,
    /// As [`ModelSchema::init_fn`].
    pub init_fn: u16,
    pub field_count: u16,
    fields_bytes: &'a [u8],
    pub child_count: u16,
    children_bytes: &'a [u8],
}

impl<'a> ModelView<'a> {
    /// The model index of owned child `index`.
    pub fn get_child(self, index: u16) -> Option<u16> {
        if index >= self.child_count {
            return None;
        }
        read_u16(self.children_bytes, usize::from(index) * 2)
    }

    pub fn children(self) -> impl Iterator<Item = u16> + 'a {
        self.children_bytes
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
    }

    pub fn get_field(self, index: u16) -> Option<ModelFieldSchema> {
        if index >= self.field_count {
            return None;
        }
        let off = usize::from(index).checked_mul(12)?;
        let end = off.checked_add(12)?;
        let slice = self.fields_bytes.get(off..end)?;
        Some(ModelFieldSchema {
            name_str_idx: read_u16(slice, 0)?,
            flags: read_u16(slice, 2)?,
            default_val: Val::from_le_bytes(slice[4..12].try_into().ok()?),
        })
    }
}

impl<'a> Iterator for ModelIter<'a> {
    type Item = Option<ModelView<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        let Some(hdr_end) = self.offset.checked_add(8) else {
            return Some(None);
        };
        let hdr = match self.bytes.get(self.offset..hdr_end) {
            Some(h) => h,
            None => return Some(None),
        };
        let name_str_idx = read_u16(hdr, 0)?;
        let flags = read_u16(hdr, 2)?;
        let field_count = read_u16(hdr, 4)?;
        let init_fn = read_u16(hdr, 6)?;
        let Some(fields_len) = usize::from(field_count).checked_mul(12) else {
            return Some(None);
        };
        let Some(end) = hdr_end.checked_add(fields_len) else {
            return Some(None);
        };
        let fields_bytes = match self.bytes.get(hdr_end..end) {
            Some(b) => b,
            None => return Some(None),
        };
        let Some(child_count) = read_u16(self.bytes, end) else {
            return Some(None);
        };
        let children_start = end + 2;
        let Some(children_end) = children_start.checked_add(usize::from(child_count) * 2) else {
            return Some(None);
        };
        let children_bytes = match self.bytes.get(children_start..children_end) {
            Some(b) => b,
            None => return Some(None),
        };
        self.offset = children_end;
        Some(Some(ModelView {
            name_str_idx,
            exported: (flags & 1) != 0,
            init_fn,
            field_count,
            fields_bytes,
            child_count,
            children_bytes,
        }))
    }
}

pub struct FormatPartIter<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Iterator for FormatPartIter<'_> {
    type Item = FormatPart;

    fn next(&mut self) -> Option<Self::Item> {
        let end = self.pos.checked_add(4)?;
        let slice = self.bytes.get(self.pos..end)?;
        self.pos = end;
        match slice[0] {
            0 => Some(FormatPart::Literal {
                str_idx: u16::from_le_bytes([slice[2], slice[3]]),
            }),
            1 => Some(FormatPart::Arg {
                arg_idx: slice[1],
                width: slice[2],
                flags: slice[3],
            }),
            _ => None,
        }
    }
}

pub struct BlueprintIter<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl BlueprintIter<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let end = self.pos.checked_add(N)?;
        let bytes = self.bytes.get(self.pos..end)?.try_into().ok()?;
        self.pos = end;
        Some(bytes)
    }

    fn read_presence(&mut self) -> Option<BlueprintOp> {
        let [flags, kind_or_ease, pad] = self.take()?;
        let duration_ms = u16::from_le_bytes(self.take()?);
        let param_raw = i32::from_le_bytes(self.take()?);
        let mask = flags & PresenceSpec::ALL_MASK;
        let mut channel = |bit| {
            if mask & bit != 0 {
                Some(i32::from_le_bytes(self.take()?))
            } else {
                Some(0)
            }
        };
        let spec = PresenceSpec {
            transition: AnimTransitionSpec {
                kind_or_ease,
                pad,
                duration_ms,
                param_raw,
            },
            mask,
            translate_x_raw: channel(PresenceSpec::TX)?,
            translate_y_raw: channel(PresenceSpec::TY)?,
            scale_x_raw: channel(PresenceSpec::SX)?,
            scale_y_raw: channel(PresenceSpec::SY)?,
            rotate_deg_raw: channel(PresenceSpec::ROTATE)?,
            opacity: if mask & PresenceSpec::OPACITY != 0 {
                self.take::<1>()?[0]
            } else {
                0
            },
        };
        Some(BlueprintOp::SetPresence {
            spec,
            is_exit: flags & PresenceSpec::IS_EXIT != 0,
            is_ui_layer: flags & PresenceSpec::IS_UI_LAYER != 0,
        })
    }
}

impl Iterator for BlueprintIter<'_> {
    type Item = Result<BlueprintOp, VerifyError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.pos >= self.bytes.len() {
            return None;
        }
        let tag = self.bytes[self.pos];
        self.pos += 1;
        let op = match tag {
            BP_TAG_SPAWN_WIDGET => {
                let Some(widget_id) = read_u16(self.bytes, self.pos) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 2;
                BlueprintOp::SpawnWidget { widget_id }
            }
            BP_TAG_POP_WIDGET => BlueprintOp::PopWidget,
            BP_TAG_SET_CONST_PROP => {
                let (Some(prop_id), Some(const_idx)) = (
                    read_u16(self.bytes, self.pos),
                    read_u16(self.bytes, self.pos + 2),
                ) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 4;
                BlueprintOp::SetConstProp { prop_id, const_idx }
            }
            BP_TAG_SET_ANIM_SLOT => {
                let Some(bytes) = self.bytes.get(self.pos..self.pos + 9) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                let Some(is_ui_layer) = layer_flag(bytes[1]) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 9;
                BlueprintOp::SetAnimSlot {
                    slot: bytes[0],
                    is_ui_layer,
                    kind_or_ease: bytes[2],
                    duration_ms: u16::from_le_bytes([bytes[3], bytes[4]]),
                    param_raw: i32::from_le_bytes([bytes[5], bytes[6], bytes[7], bytes[8]]),
                }
            }
            BP_TAG_SET_ANIM_SLOT_DYNAMIC => {
                let Some(bytes) = self.bytes.get(self.pos..self.pos + 4) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                let Some(is_ui_layer) = layer_flag(bytes[1]) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 4;
                BlueprintOp::SetAnimSlotDynamic {
                    slot: bytes[0],
                    is_ui_layer,
                    fn_idx: u16::from_le_bytes([bytes[2], bytes[3]]),
                }
            }
            BP_TAG_SET_STATIC_TEXT => {
                let (Some(str_idx), Some(capacity)) = (
                    read_u16(self.bytes, self.pos),
                    read_u16(self.bytes, self.pos + 2),
                ) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 4;
                BlueprintOp::SetStaticText { str_idx, capacity }
            }
            BP_TAG_SET_NAMED_ID => {
                let Some(str_idx) = read_u16(self.bytes, self.pos) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 2;
                BlueprintOp::SetNamedId { str_idx }
            }
            BP_TAG_SET_PADDING_PX => {
                let Some(all_px) = read_i16(self.bytes, self.pos) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 2;
                BlueprintOp::SetPaddingPx { all_px }
            }
            BP_TAG_SET_PADDING_HV_PX => {
                let (Some(h_px), Some(v_px)) = (
                    read_i16(self.bytes, self.pos),
                    read_i16(self.bytes, self.pos + 2),
                ) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 4;
                BlueprintOp::SetPaddingHvPx { h_px, v_px }
            }
            BP_TAG_SET_GAP_PX => {
                let Some(gap_px) = read_i16(self.bytes, self.pos) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 2;
                BlueprintOp::SetGapPx { gap_px }
            }
            BP_TAG_SET_GROW => {
                let Some(fixed_raw) = read_i32(self.bytes, self.pos) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 4;
                BlueprintOp::SetGrow { fixed_raw }
            }
            BP_TAG_SET_TEXT_EDITING_CAPACITY => {
                let (Some(capacity), Some(preedit_capacity)) = (
                    read_u16(self.bytes, self.pos),
                    read_u16(self.bytes, self.pos + 2),
                ) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 4;
                BlueprintOp::SetTextEditingCapacity {
                    capacity,
                    preedit_capacity,
                }
            }
            BP_TAG_BIND_TEXT_EDITING => {
                let Some(fn_idx) = read_u16(self.bytes, self.pos) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 2;
                BlueprintOp::BindTextEditing { fn_idx }
            }
            BP_TAG_SET_STYLE_EXPLICIT => {
                let Some(mask) = self.bytes.get(self.pos..self.pos + 8) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                let mut raw = [0; 8];
                raw.copy_from_slice(mask);
                self.pos += 8;
                BlueprintOp::SetStyleExplicit {
                    mask: u64::from_le_bytes(raw),
                }
            }
            BP_TAG_BIND_REACTIVE_PROP => {
                let (Some(prop_id), Some(fn_idx)) = (
                    read_u16(self.bytes, self.pos),
                    read_u16(self.bytes, self.pos + 2),
                ) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 4;
                BlueprintOp::BindReactiveProp { prop_id, fn_idx }
            }
            BP_TAG_BIND_REACTIVE_TEXT => {
                let (Some(fn_idx), Some(capacity)) = (
                    read_u16(self.bytes, self.pos),
                    read_u16(self.bytes, self.pos + 2),
                ) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 4;
                BlueprintOp::BindReactiveText { fn_idx, capacity }
            }
            tag @ (BP_TAG_BIND_RESPONSIVE_PROP | BP_TAG_BIND_NATIVE_LAYOUT_PROP) => {
                // The native form has no prop id.
                let native = tag == BP_TAG_BIND_NATIVE_LAYOUT_PROP;
                let at = if native { 0 } else { 2 };
                let prop_id = if native {
                    Some(0)
                } else {
                    read_u16(self.bytes, self.pos)
                };
                let (Some(prop_id), Some(fn_idx), Some(dep_count)) = (
                    prop_id,
                    read_u16(self.bytes, self.pos + at),
                    self.bytes.get(self.pos + at + 2).copied(),
                ) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                if dep_count == 0 || dep_count > 4 {
                    return Some(Err(VerifyError::InvalidBlueprint));
                }
                self.pos += at + 3;
                let mut dep_axes = [0u8; 4];
                let mut dep_named_strs = [u16::MAX; 4];
                for i in 0..usize::from(dep_count) {
                    let (Some(axis), Some(named_str)) = (
                        self.bytes.get(self.pos).copied(),
                        read_u16(self.bytes, self.pos + 1),
                    ) else {
                        return Some(Err(VerifyError::InvalidBlueprint));
                    };
                    self.pos += 3;
                    dep_axes[i] = axis;
                    dep_named_strs[i] = named_str;
                }
                if native {
                    BlueprintOp::BindNativeLayoutProp {
                        fn_idx,
                        dep_count,
                        dep_axes,
                        dep_named_strs,
                    }
                } else {
                    BlueprintOp::BindResponsiveProp {
                        prop_id,
                        fn_idx,
                        dep_count,
                        dep_axes,
                        dep_named_strs,
                    }
                }
            }
            BP_TAG_BIND_EVENT | BP_TAG_BIND_NAMED_EVENT => {
                let (Some(event_id), Some(fn_idx)) = (
                    read_u16(self.bytes, self.pos),
                    read_u16(self.bytes, self.pos + 2),
                ) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 4;
                let captures = if tag == BP_TAG_BIND_NAMED_EVENT {
                    let Some(&header) = self.bytes.get(self.pos) else {
                        return Some(Err(VerifyError::InvalidBlueprint));
                    };
                    self.pos += 1;
                    let count = header & 0x1f;
                    if count > 4 {
                        return Some(Err(VerifyError::InvalidBlueprint));
                    }
                    let mut captures = EventCaptures::new(header & 0x80 != 0, count, [0; 4]);
                    if header & EVENT_OPTIONS_FLAG != 0 {
                        let Some(&options) = self.bytes.get(self.pos) else {
                            return Some(Err(VerifyError::InvalidBlueprint));
                        };
                        self.pos += 1;
                        if options == 0
                            || usize::from(options) > mirui_schema::api::MAX_EVENT_OPTION_SLOTS
                        {
                            return Some(Err(VerifyError::InvalidBlueprint));
                        }
                        captures.option_count = options;
                    }
                    let (count, options) = (usize::from(count), usize::from(captures.option_count));
                    for function in captures.functions[..count]
                        .iter_mut()
                        .chain(&mut captures.options[..options])
                    {
                        let Some(index) = read_u16(self.bytes, self.pos) else {
                            return Some(Err(VerifyError::InvalidBlueprint));
                        };
                        *function = index;
                        self.pos += 2;
                    }
                    if header & EVENT_RECORD_FLAG != 0 {
                        let (Some(record_fn), Some(&slots)) =
                            (read_u16(self.bytes, self.pos), self.bytes.get(self.pos + 2))
                        else {
                            return Some(Err(VerifyError::InvalidBlueprint));
                        };
                        self.pos += 3;
                        if count != 0 || slots == 0 || slots > MAX_EVENT_RECORD_SLOTS {
                            return Some(Err(VerifyError::InvalidBlueprint));
                        }
                        captures.record_fn = record_fn;
                        captures.record_slots = slots;
                    }
                    Some(captures)
                } else {
                    None
                };
                BlueprintOp::BindEvent {
                    event_id,
                    fn_idx,
                    captures,
                }
            }
            BP_TAG_BIND_CREATE_CELL => {
                let Some(fn_idx) = read_u16(self.bytes, self.pos) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 2;
                BlueprintOp::BindCreateCell { fn_idx }
            }
            BP_TAG_MOUNT_HOST_COMPOSE | BP_TAG_MOUNT_LOCAL_COMPOSE => {
                let (Some(import_idx), Some(arg_count)) = (
                    read_u16(self.bytes, self.pos),
                    self.bytes.get(self.pos + 2).copied(),
                ) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                if arg_count > 4 {
                    return Some(Err(VerifyError::InvalidBlueprint));
                }
                self.pos += 3;
                let mut arg_fns = [0u16; 4];
                for slot in arg_fns.iter_mut().take(usize::from(arg_count)) {
                    let Some(fn_idx) = read_u16(self.bytes, self.pos) else {
                        return Some(Err(VerifyError::InvalidBlueprint));
                    };
                    self.pos += 2;
                    *slot = fn_idx;
                }
                if tag == BP_TAG_MOUNT_HOST_COMPOSE {
                    BlueprintOp::MountHostCompose {
                        import_idx,
                        arg_count,
                        arg_fns,
                    }
                } else {
                    BlueprintOp::MountLocalCompose {
                        name_idx: import_idx,
                        arg_count,
                        arg_fns,
                    }
                }
            }
            BP_TAG_SET_LOCALIZED_TEXT => {
                let Some(str_idx) = read_u16(self.bytes, self.pos) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 2;
                BlueprintOp::SetLocalizedText { str_idx }
            }
            tag @ (BP_TAG_BIND_REACTIVE_WALK | BP_TAG_MOUNT_WALK) => {
                let (Some(count_fn_idx), Some(item_bp_idx), Some(var_arg_idx)) = (
                    read_u16(self.bytes, self.pos),
                    read_u16(self.bytes, self.pos + 2),
                    self.bytes.get(self.pos + 4).copied(),
                ) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 5;
                if tag == BP_TAG_MOUNT_WALK {
                    BlueprintOp::MountWalk {
                        count_fn_idx,
                        item_bp_idx,
                        var_arg_idx,
                    }
                } else {
                    BlueprintOp::BindReactiveWalk {
                        count_fn_idx,
                        item_bp_idx,
                        var_arg_idx,
                    }
                }
            }
            BP_TAG_BIND_LIST_WALK => {
                let Some(bytes) = self.bytes.get(self.pos..self.pos + 7) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 7;
                BlueprintOp::BindListWalk {
                    owner_fn_idx: u16::from_le_bytes([bytes[0], bytes[1]]),
                    list: u16::from_le_bytes([bytes[2], bytes[3]]),
                    item_bp_idx: u16::from_le_bytes([bytes[4], bytes[5]]),
                    var_arg_idx: bytes[6],
                }
            }
            BP_TAG_BIND_ANIMATED_SIGNAL => {
                let Some(bytes) = self.bytes.get(self.pos..self.pos + 6) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 6;
                BlueprintOp::BindAnimatedSignal {
                    arg_idx: bytes[0],
                    transition_fn: u16::from_le_bytes([bytes[1], bytes[2]]),
                    value_fn: u16::from_le_bytes([bytes[3], bytes[4]]),
                    kind: bytes[5],
                }
            }
            BP_TAG_BIND_BRANCH_VISIBILITY => {
                let Some(fn_idx) = read_u16(self.bytes, self.pos) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                self.pos += 2;
                BlueprintOp::BindBranchVisibility { fn_idx }
            }
            BP_TAG_ATTACH_ENCHANT | BP_TAG_ATTACH_ENCHANT_DYNAMIC => {
                let (Some(id), Some([arg_count])) = (self.take(), self.take()) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                let enchant_id = u16::from_le_bytes(id);
                let mut indices = [0; 6];
                let Some(args) = indices.get_mut(..usize::from(arg_count)) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                for arg in args {
                    let Some(bytes) = self.take() else {
                        return Some(Err(VerifyError::InvalidBlueprint));
                    };
                    *arg = u16::from_le_bytes(bytes);
                }
                if tag == BP_TAG_ATTACH_ENCHANT {
                    BlueprintOp::AttachEnchant {
                        enchant_id,
                        arg_count,
                        const_args: indices,
                    }
                } else {
                    BlueprintOp::AttachEnchantDynamic {
                        enchant_id,
                        arg_count,
                        arg_fns: indices,
                    }
                }
            }
            BP_TAG_ATTACH_LOCAL_COMPONENT => {
                let (Some(ty), Some(init)) = (self.take(), self.take()) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                BlueprintOp::AttachLocalComponent {
                    type_id: u16::from_le_bytes(ty),
                    init_fn_idx: u16::from_le_bytes(init),
                }
            }
            BP_TAG_SET_PRESENCE => {
                return Some(self.read_presence().ok_or(VerifyError::InvalidBlueprint));
            }
            BP_TAG_STYLE_CLASS => {
                let Some(name) = self.take() else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                BlueprintOp::StyleClass {
                    name_idx: u16::from_le_bytes(name),
                }
            }
            BP_TAG_SET_CLASS_FIELD => {
                let (Some([raw]), Some(index)) = (self.take(), self.take()) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                let Some(field) = mirui_schema::style::StyleFieldId::from_u8(raw) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                BlueprintOp::SetClassField {
                    field,
                    const_idx: u16::from_le_bytes(index),
                }
            }
            BP_TAG_SPAWN_NATIVE => {
                let Some(index) = self.take() else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                BlueprintOp::SpawnNative {
                    fn_idx: u16::from_le_bytes(index),
                }
            }
            BP_TAG_SET_NATIVE_PROP => {
                let Some(index) = self.take() else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                BlueprintOp::SetNativeProp {
                    fn_idx: u16::from_le_bytes(index),
                }
            }
            tag @ (BP_TAG_BIND_NATIVE_PROP | BP_TAG_BIND_STATEFUL_PROP) => {
                let (Some(index), Some([raw])) = (self.take(), self.take()) else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                let state_slots = if tag == BP_TAG_BIND_STATEFUL_PROP {
                    let Some([n]) = self.take() else {
                        return Some(Err(VerifyError::InvalidBlueprint));
                    };
                    n
                } else {
                    0
                };
                let role = match raw {
                    0 => mirui_schema::prop::PropertyEffectRole::Ordinary,
                    1 => mirui_schema::prop::PropertyEffectRole::Display,
                    2 => mirui_schema::prop::PropertyEffectRole::Maintenance,
                    _ => return Some(Err(VerifyError::InvalidBlueprint)),
                };
                let fn_idx = u16::from_le_bytes(index);
                if tag == BP_TAG_BIND_NATIVE_PROP {
                    BlueprintOp::BindNativeProp { fn_idx, role }
                } else {
                    BlueprintOp::BindStatefulProp {
                        fn_idx,
                        role,
                        state_slots,
                    }
                }
            }
            tag @ (BP_TAG_MOUNT_BRANCH | BP_TAG_BIND_BRANCHES | BP_TAG_REBUILD_BRANCH) => {
                let (Some(select), Some(first), Some([count])) =
                    (self.take(), self.take(), self.take())
                else {
                    return Some(Err(VerifyError::InvalidBlueprint));
                };
                let (select_fn, first_bp) = (u16::from_le_bytes(select), u16::from_le_bytes(first));
                match tag {
                    BP_TAG_MOUNT_BRANCH => BlueprintOp::MountBranch {
                        select_fn,
                        first_bp,
                        count,
                    },
                    BP_TAG_BIND_BRANCHES => BlueprintOp::BindBranches {
                        select_fn,
                        first_bp,
                        count,
                    },
                    _ => BlueprintOp::RebuildBranch {
                        select_fn,
                        first_bp,
                        count,
                    },
                }
            }
            BP_TAG_END => BlueprintOp::End,
            _ => return Some(Err(VerifyError::InvalidBlueprint)),
        };
        Some(Ok(op))
    }
}

/// Re-open a `ModuleView` from bytes already validated by [`verify_module`] (0 alloc, 0 scan).
pub(crate) fn verify_module_unchecked_slice(bytes: &[u8]) -> ModuleView<'_> {
    let format_minor = read_u16(bytes, 6).expect("verified MRVM header");
    let abi_fingerprint = read_u64(bytes, 8).expect("verified MRVM header");
    let capabilities = CapabilityMask(read_u32(bytes, 16).expect("verified MRVM header"));
    let section_count = read_u16(bytes, 20).expect("verified MRVM header");
    let module_name_str_idx = read_u16(bytes, 22).expect("verified MRVM header");

    let mut strings: &[u8] = &[];
    let mut const_pool: &[u8] = &[];
    let mut const_blobs: &[u8] = &[];
    let mut models: &[u8] = &[];
    let mut functions: &[u8] = &[];
    let mut code: &[u8] = &[];
    let mut imports: &[u8] = &[];
    let mut exports: &[u8] = &[];
    let mut format_specs: &[u8] = &[];
    let mut blueprints: &[u8] = &[];
    let mut bundle_assets: &[u8] = &[];
    let mut components: &[u8] = &[];
    let mut systems: &[u8] = &[];
    let mut const_data: &[u8] = &[];
    let mut native_imports: &[u8] = &[];
    let mut native_deps: &[u8] = &[];
    let mut model_persist: &[u8] = &[];
    let mut model_watch: &[u8] = &[];
    let mut module_events: &[u8] = &[];
    let mut views: &[u8] = &[];

    for idx in 0..section_count {
        let entry_off = MRVM_HEADER_LEN + (idx as usize) * SECTION_ENTRY_LEN;
        let kind = read_u16(bytes, entry_off).expect("verified section entry");
        let off = read_u32(bytes, entry_off + 4).expect("verified section entry") as usize;
        let len = read_u32(bytes, entry_off + 8).expect("verified section entry") as usize;
        let slice = &bytes[off..off + len];
        match kind {
            1 => strings = slice,
            2 => const_pool = slice,
            3 => models = slice,
            4 => functions = slice,
            5 => code = slice,
            6 => imports = slice,
            7 => exports = slice,
            8 => format_specs = slice,
            9 => blueprints = slice,
            10 => bundle_assets = slice,
            11 => components = slice,
            12 => systems = slice,
            13 => const_blobs = slice,
            14 => const_data = slice,
            15 => native_imports = slice,
            16 => native_deps = slice,
            17 => model_persist = slice,
            18 => model_watch = slice,
            19 => module_events = slice,
            20 => views = slice,
            _ => {}
        }
    }

    ModuleView {
        bytes,
        format_minor,
        capabilities,
        abi_fingerprint,
        module_name_str_idx,
        strings,
        const_pool,
        const_blobs,
        models,
        functions,
        code,
        imports,
        exports,
        format_specs,
        blueprints,
        bundle_assets,
        components,
        systems,
        const_data,
        native_imports,
        native_deps,
        model_persist,
        model_watch,
        module_events,
        views,
    }
}

/// Each declared event has a unique name and a `BindEvent` id.
fn verify_module_events(view: &ModuleView<'_>) -> Result<(), VerifyError> {
    let mut names: Vec<&str> = Vec::new();
    let count = read_u16(view.module_events, 0).unwrap_or(0);
    if !view.module_events.is_empty() && view.module_events.len() != 2 + usize::from(count) * 4 {
        return Err(VerifyError::InvalidModuleEvent { index: 0 });
    }
    for (index, entry) in view.iter_module_events().enumerate() {
        let invalid = VerifyError::InvalidModuleEvent {
            index: index as u16,
        };
        let entry = entry.ok_or(invalid)?;
        let name = view.get_str(entry.name_str_idx).ok_or(invalid)?;
        if names.contains(&name) || usize::from(ModuleEventSchema::BIND_BASE) + index >= 0x8000 {
            return Err(invalid);
        }
        names.push(name);
    }
    Ok(())
}

fn parse_view_entry<'a>(bytes: &'a [u8], cursor: &mut usize) -> Option<ViewEntry<'a>> {
    let at = *cursor;
    let name_str_idx = read_u16(bytes, at)?;
    let component = read_u16(bytes, at + 2)?;
    let fn_idx = read_u16(bytes, at + 4)?;
    let priority = *bytes.get(at + 6)?;
    let invalidation = *bytes.get(at + 7)?;
    let dep_count = usize::from(read_u16(bytes, at + 8)?);
    let watch_count = usize::from(read_u16(bytes, at + 10)?);
    let deps_start = at.checked_add(ViewSchema::HEADER_LEN)?;
    let deps_len = dep_count.checked_mul(2)?;
    let deps_end = deps_start.checked_add(deps_len)?;
    let watches_len = watch_count.checked_mul(ViewModelWatch::LEN)?;
    let watches_end = deps_end.checked_add(watches_len)?;
    let query_deps = bytes.get(deps_start..deps_end)?;
    let watches = bytes.get(deps_end..watches_end)?;
    for chunk in watches.chunks_exact(ViewModelWatch::LEN) {
        if chunk[1] != 0 {
            return None;
        }
    }
    *cursor = watches_end;
    Some(ViewEntry {
        name_str_idx,
        component,
        fn_idx,
        priority,
        invalidation,
        query_deps,
        watches,
    })
}

/// Each declared view has a unique name, names a component type of the
/// module and a function taking the paint context and the entity, validates
/// its query dependencies and model watches, and says how a change
/// invalidates.
fn verify_views(view: &ModuleView<'_>) -> Result<(), VerifyError> {
    if view.views.is_empty() {
        return Ok(());
    }
    let Some(count) = read_u16(view.views, 0) else {
        return Err(VerifyError::InvalidView { index: 0 });
    };
    let mut names: Vec<&str> = Vec::new();
    let mut cursor = 2usize;
    let component_count = view.component_count();
    let model_count = view.model_count();
    let native_import_count = view.native_import_count();
    let valid_comp = |id: u16| {
        id < component_count
            || mirui_schema::ecs::BuiltinCompId::from_wire(id).is_some()
            || (id & mirui_schema::ecs::BUILTIN_COMP_BIT == 0
                && id & mirui_schema::ecs::NATIVE_COMP_BIT != 0
                && id & !mirui_schema::ecs::NATIVE_COMP_BIT < native_import_count)
    };
    for index in 0..usize::from(count) {
        let invalid = VerifyError::InvalidView {
            index: index as u16,
        };
        let entry = parse_view_entry(view.views, &mut cursor).ok_or(invalid)?;
        let name = view.get_str(entry.name_str_idx).ok_or(invalid)?;
        let function = view.get_function(entry.fn_idx).ok_or(invalid)?;
        let component = view.get_component(entry.component).ok_or(invalid)?;
        if names.contains(&name)
            || function.param_slots != 2
            || function.ret_slots > 1
            || entry.invalidation > ViewSchema::LAYOUT
        {
            return Err(invalid);
        }
        for dep in entry.query_deps() {
            if !valid_comp(dep) {
                return Err(invalid);
            }
        }
        for watch in entry.watches() {
            if watch.flags & !ViewModelWatch::KNOWN_FLAGS != 0 || watch.model >= model_count {
                return Err(invalid);
            }
            let model = view
                .iter_models()
                .nth(usize::from(watch.model))
                .and_then(|item| item)
                .ok_or(invalid)?;
            if watch.field >= model.field_count {
                return Err(invalid);
            }
            if watch.flags & ViewModelWatch::MODULE_MODEL != 0 {
                if watch.flags & ViewModelWatch::OPTIONAL != 0 || watch.source != watch.model {
                    return Err(invalid);
                }
            } else {
                let width = if watch.flags & ViewModelWatch::OPTIONAL != 0 {
                    2usize
                } else {
                    1usize
                };
                if usize::from(watch.source) + width > usize::from(component.field_count) {
                    return Err(invalid);
                }
            }
        }
        names.push(name);
    }
    if cursor != view.views.len() {
        return Err(VerifyError::InvalidView { index: count });
    }
    Ok(())
}

/// A `BindEvent` id in the module-event or native-binding range names an
/// event the module declares or a native import it has.
fn bind_event_id_ok(view: &ModuleView<'_>, event_id: u16) -> bool {
    if (ModuleEventSchema::BIND_BASE..ModuleEventSchema::BIND_LIMIT).contains(&event_id) {
        view.module_event(event_id - ModuleEventSchema::BIND_BASE)
            .is_some()
    } else if (ModuleEventSchema::NATIVE_BIND_BASE..ModuleEventSchema::BIND_BASE)
        .contains(&event_id)
    {
        event_id - ModuleEventSchema::NATIVE_BIND_BASE < view.native_import_count()
    } else {
        true
    }
}

/// Each watched Model is listed once, with revisions inside its schema and
/// functions that exist.
fn verify_model_watch(view: &ModuleView<'_>, field_counts: &[u16]) -> Result<(), VerifyError> {
    let mut listed = Vec::new();
    for (index, entry) in view.iter_model_watch().enumerate() {
        let invalid = VerifyError::InvalidModelWatch {
            index: index as u16,
        };
        let entry = entry.ok_or(invalid)?;
        let count = *field_counts.get(usize::from(entry.model)).ok_or(invalid)?;
        let predicate = view.get_function(entry.predicate).ok_or(invalid)?;
        if listed.contains(&entry.model)
            || predicate.ret_slots != 1
            || entry
                .revisions()
                .any(|field| u32::from(field) + 2 > u32::from(count))
            || entry
                .methods()
                .any(|method| view.get_function(method.function).is_none())
        {
            return Err(invalid);
        }
        listed.push(entry.model);
    }
    Ok(())
}

/// Each model is an owned instance of at most one model (any number of
/// models may own lists of it), and the chains of owned instances and list
/// items below any model are acyclic and at most
/// [`DYN_MAX_DEPTH`](mirui::core::model::DYN_MAX_DEPTH) long, so ownership
/// trees are finite and shallow enough to register.
fn verify_model_children(view: &ModuleView<'_>) -> Result<(), VerifyError> {
    let count = usize::from(view.model_count());
    let models: Vec<_> = view.iter_models().flatten().collect();
    let mut owned = alloc::vec![false; count];
    for (model_idx, model) in models.iter().enumerate() {
        let model_index = model_idx as u16;
        for entry in model.children() {
            let (list, child) = ModelSchema::child_entry(entry);
            let seen = owned
                .get_mut(usize::from(child))
                .ok_or(VerifyError::InvalidModelChild { model_index })?;
            if !list && core::mem::replace(seen, true) {
                return Err(VerifyError::InvalidModelChild { model_index });
            }
        }
    }
    // The longest chain below each model, relaxed until it settles; one
    // that still grows after `count` rounds runs through a cycle.
    let mut below = alloc::vec![0usize; count];
    for round in 0..=count {
        let mut changed = false;
        for (model_idx, model) in models.iter().enumerate() {
            for entry in model.children() {
                let (_, child) = ModelSchema::child_entry(entry);
                let depth = below[usize::from(child)] + 1;
                if depth > below[model_idx] {
                    below[model_idx] = depth;
                    changed = true;
                }
                if depth > mirui::core::model::DYN_MAX_DEPTH {
                    return Err(VerifyError::InvalidModelChild {
                        model_index: model_idx as u16,
                    });
                }
            }
        }
        if !changed {
            break;
        }
        if round == count {
            return Err(VerifyError::InvalidModelChild { model_index: 0 });
        }
    }
    Ok(())
}

/// Each persistent Model is listed once; its fields are sorted, unique and
/// lie inside its schema, and nested records name listed Models.
fn verify_model_persist(view: &ModuleView<'_>, field_counts: &[u16]) -> Result<(), VerifyError> {
    let mut listed = Vec::new();
    for (index, entry) in view.iter_model_persist().enumerate() {
        let invalid = VerifyError::InvalidModelPersist {
            index: index as u16,
        };
        let entry = entry.ok_or(invalid)?;
        let count = *field_counts.get(usize::from(entry.model)).ok_or(invalid)?;
        if listed.contains(&entry.model)
            || (entry.key_str_idx != ModelPersistSchema::NO_KEY
                && view.get_str(entry.key_str_idx).is_none())
        {
            return Err(invalid);
        }
        listed.push(entry.model);
        let mut previous: Option<&str> = None;
        for field in entry.fields() {
            let field = field.ok_or(invalid)?;
            let name = view.get_str(field.name_str_idx).ok_or(invalid)?;
            let (slots, len) = persist_ty::slots(field.ty).ok_or(invalid)?;
            let slots = match (field.form, field.ty[0]) {
                (_, persist_ty::RECORD) => 0,
                (PersistForm::Value, _) => 1,
                (PersistForm::Slots, _) => slots,
            };
            // A list's slot names a child of the model, checked below.
            let fits = field.ty[0] == persist_ty::MODEL_LIST
                || u32::from(field.slot) + slots <= u32::from(count);
            if previous.is_some_and(|previous| previous.as_bytes() >= name.as_bytes())
                || len != field.ty.len()
                || !fits
            {
                return Err(invalid);
            }
            previous = Some(name);
        }
    }
    // Nested records name listed Models the record's Model owns; a list
    // names the record's Model's list of a listed item Model.
    for entry in view.iter_model_persist().flatten() {
        for field in entry.fields().flatten() {
            if field.ty[0] == persist_ty::MODEL_LIST {
                let item = u16::from_le_bytes([field.ty[1], field.ty[2]]);
                let owns = view
                    .iter_models()
                    .nth(usize::from(entry.model))
                    .flatten()
                    .and_then(|model| model.get_child(field.slot))
                    == Some(ModelSchema::CHILD_LIST | item);
                if !listed.contains(&item) || !owns {
                    return Err(VerifyError::InvalidModelPersist { index: entry.model });
                }
            }
            if field.ty[0] == persist_ty::RECORD {
                let child = u16::from_le_bytes([field.ty[1], field.ty[2]]);
                let owned = view
                    .iter_models()
                    .nth(usize::from(entry.model))
                    .flatten()
                    .is_some_and(|model| model.children().any(|c| c == child));
                // A record nests an owned instance, never a list entry.
                if !listed.contains(&child) || !owned {
                    return Err(VerifyError::InvalidModelPersist { index: entry.model });
                }
            }
        }
    }
    Ok(())
}

fn is_class_field(field: mirui_schema::style::StyleFieldId) -> bool {
    use mirui_schema::style::StyleFieldId;
    matches!(
        field,
        StyleFieldId::PressedTextColor
            | StyleFieldId::ClipChildren
            | StyleFieldId::Wrap
            | StyleFieldId::Position
            | StyleFieldId::Shrink
    )
}

fn verify_style_class(
    view: ModuleView<'_>,
    mut stream: BlueprintIter<'_>,
    limit: u16,
) -> Result<(), VerifyError> {
    use mirui_schema::prop::PropId;
    let invalid = VerifyError::InvalidBlueprint;
    let Some(Ok(BlueprintOp::StyleClass { name_idx })) = stream.next() else {
        return Err(invalid);
    };
    if view.get_str(name_idx).is_none() {
        return Err(invalid);
    }
    for _ in 1..limit {
        let valid = match stream.next().ok_or(invalid)?? {
            BlueprintOp::End if stream.pos == stream.bytes.len() => return Ok(()),
            BlueprintOp::SetConstProp { prop_id, const_idx } => {
                view.get_const(const_idx).is_some()
                    && matches!(
                        PropId::from_u16(prop_id),
                        Some(
                            PropId::BackgroundColor
                                | PropId::BorderColor
                                | PropId::BorderRadius
                                | PropId::BorderWidth
                                | PropId::TextColor
                                | PropId::FontSize
                                | PropId::FontFamily
                                | PropId::Direction
                                | PropId::AlignItems
                                | PropId::JustifyContent
                                | PropId::Width
                                | PropId::MinWidth
                                | PropId::MaxWidth
                                | PropId::Height
                                | PropId::MinHeight
                                | PropId::MaxHeight
                                | PropId::Left
                                | PropId::Top
                                | PropId::RowGap
                                | PropId::ColumnGap
                                | PropId::ButtonNormalColor
                                | PropId::ButtonPressedColor
                                | PropId::TranslateX
                                | PropId::TranslateY
                                | PropId::ScaleX
                                | PropId::ScaleY
                                | PropId::RotateDeg
                                | PropId::Opacity
                                | PropId::Paragraph
                        )
                    )
            }
            BlueprintOp::SetClassField { field, const_idx } => {
                view.get_const(const_idx).is_some() && is_class_field(field)
            }
            BlueprintOp::SetGapPx { .. }
            | BlueprintOp::SetGrow { .. }
            | BlueprintOp::SetPaddingPx { .. }
            | BlueprintOp::SetPaddingHvPx { .. } => true,
            BlueprintOp::SetAnimSlot {
                slot,
                kind_or_ease,
                duration_ms,
                param_raw,
                ..
            } => {
                mirui_schema::anim::AnimSlot::from_u8(slot).is_some()
                    && AnimTransitionSpec {
                        kind_or_ease,
                        duration_ms,
                        param_raw,
                        pad: 0,
                    }
                    .is_valid()
            }
            BlueprintOp::SetPresence {
                spec,
                is_ui_layer: false,
                ..
            } => spec.is_valid(),
            _ => false,
        };
        if !valid {
            return Err(invalid);
        }
    }
    Err(VerifyError::LimitExceeded("blueprint ops"))
}

fn verify_enchant(depth: usize, id: u16, count: u8) -> Result<(), VerifyError> {
    use mirui_schema::enchant::enchant_by_id;
    if depth == 0 || count > 6 {
        return Err(VerifyError::InvalidBlueprint);
    }
    match enchant_by_id(id) {
        Some(desc)
            if desc.args.len() == usize::from(count)
                && !(desc.supports_id_ref && desc.run_before_props) =>
        {
            Ok(())
        }
        None if id >= CUSTOM_ID_BASE => Ok(()),
        _ => Err(VerifyError::InvalidBlueprint),
    }
}

fn encode_enchant(data: &mut Vec<u8>, tag: u8, id: u16, count: u8, indices: [u16; 6]) {
    data.push(tag);
    data.extend_from_slice(&id.to_le_bytes());
    data.push(count);
    for index in indices.into_iter().take(usize::from(count)) {
        data.extend_from_slice(&index.to_le_bytes());
    }
}

fn validate_const_val(view: ModuleView<'_>, val: Val) -> bool {
    use crate::val::ValTag;

    // Allow `Result::Err(scalar)` constants/defaults, validating the unwrapped inner scalar.
    let val = if val.is_err() { val.unwrap_err() } else { val };
    match val.tag_enum() {
        Some(
            ValTag::Unit
            | ValTag::None
            | ValTag::I32
            | ValTag::U32
            | ValTag::Fixed
            | ValTag::Color
            | ValTag::Enum
            | ValTag::F32
            | ValTag::Word,
        ) => true,
        Some(ValTag::FnRef) => val.data < u32::from(view.function_count()),
        Some(ValTag::Ref) => matches!(
            val.as_reference(),
            Some((crate::val::RefRegion::Const, 0, offset)) if offset < u32::from(view.const_data_len())
        ),
        Some(ValTag::Bool) => val.data <= 1,
        Some(ValTag::BuiltinColorToken) => crate::val::builtin_color_token(val.aux).is_ok(),
        Some(ValTag::CustomColorToken | ValTag::ConstStr) => view.get_str(val.flags).is_some(),
        Some(ValTag::Dimension) => val.aux <= 3,
        Some(ValTag::ConstBlob) => view.get_const_blob(val.flags).is_some(),
        Some(ValTag::Transition) => val
            .transition_spec()
            .is_some_and(AnimTransitionSpec::is_valid),
        Some(ValTag::EnumPayload) => match ValTag::from_u8(val.aux) {
            Some(ValTag::Unit | ValTag::I32 | ValTag::U32 | ValTag::Fixed | ValTag::Enum) => true,
            Some(ValTag::Bool) => val.data <= 1,
            Some(ValTag::ConstStr) => u16::try_from(val.data)
                .ok()
                .and_then(|idx| view.get_str(idx))
                .is_some(),
            // Never permit Handle/Entity/ScratchStr/TempArena/etc. inside a constant EnumPayload.
            _ => false,
        },
        // Disallow forged runtime-only handles, entities, scratch/arena pointers, and event refs.
        Some(
            ValTag::ScratchStr
            | ValTag::TempArena
            | ValTag::Handle
            | ValTag::EventRef
            | ValTag::Entity
            | ValTag::Vec,
        )
        | None => false,
    }
}

fn validate_document_default(view: ModuleView<'_>, val: Val, limits: &VerifyLimits) -> bool {
    let mut document = mirui::ui::widgets::TextDocument::new();
    val.tag == crate::val::ValTag::ConstStr as u8
        && val.data <= u32::from(limits.max_text_capacity)
        && view.get_str(val.flags).is_some_and(|text| {
            document.set_capacity(val.data as usize).is_ok() && document.set_text(text).is_ok()
        })
}

fn inst_count_of(hdr: FunctionHeader) -> usize {
    usize::try_from(hdr.code_len / 4).unwrap_or(0)
}

/// Largest element of a heap vector, in slots.
pub const MAX_VEC_ELEMENT_SLOTS: u16 = 256;

struct SlotOpCtx<'v, 'a> {
    view: ModuleView<'a>,
    hdr: FunctionHeader,
    fn_idx: u16,
    pc: usize,
    inst: Inst,
    code: &'a [u8],
    switch_table: &'v mut Vec<bool>,
}

/// Operand checks for the slot-model instructions.
fn verify_slot_op(cx: SlotOpCtx<'_, '_>) -> Result<(), VerifyError> {
    use crate::num::{ArithOp, CmpOp, NumKind, UnaryOp};
    let SlotOpCtx {
        view,
        hdr,
        fn_idx,
        pc,
        inst,
        code,
        switch_table,
    } = cx;
    let invalid = VerifyError::InvalidOpcode {
        fn_index: fn_idx,
        pc: pc as u32,
        opcode: inst.op as u8,
    };
    let count = u16::from(inst.aux);
    let local_range = |offset: u16, len: u16| {
        if u32::from(offset) + u32::from(len) <= u32::from(hdr.local_slots) {
            Ok(())
        } else {
            Err(VerifyError::LocalOutOfBounds {
                fn_index: fn_idx,
                local: offset.saturating_add(len),
            })
        }
    };
    let const_range = |offset: u16, len: u16| {
        if u32::from(offset) + u32::from(len) <= u32::from(view.const_data_len()) {
            Ok(())
        } else {
            Err(VerifyError::ConstOutOfBounds {
                fn_index: fn_idx,
                index: offset,
            })
        }
    };
    let kind = NumKind::from_u8(inst.aux & 0x0f);
    let sub = inst.aux >> 4;
    let ok = match inst.op {
        Op::LoadSlots | Op::StoreSlots => return local_range(inst.imm, count),
        Op::LocalRef => return local_range(inst.imm, 1),
        Op::ConstLoad => return const_range(inst.imm, count),
        Op::ConstRef => return const_range(inst.imm, 1),
        Op::RefLoad | Op::RefStore | Op::DupSlots | Op::PopSlots => {
            matches!(inst.op, Op::RefLoad | Op::RefStore) || inst.imm == 0
        }
        Op::IndexRef => inst.aux > 0,
        Op::IndexRefDyn => inst.aux > 0 && inst.imm == 0,
        Op::Arith => kind
            .zip(ArithOp::from_u8(sub))
            .is_some_and(|(k, op)| op.accepts(k)),
        Op::Cmp => kind.is_some() && CmpOp::from_u8(sub).is_some(),
        Op::Unary => kind
            .zip(UnaryOp::from_u8(sub))
            .is_some_and(|(k, op)| op.accepts(k)),
        Op::Cast => kind.is_some() && NumKind::from_u8(sub).is_some(),
        Op::Switch => {
            let entries = usize::from(inst.imm) + 1;
            let inst_count = code.len() / 4;
            if pc + entries >= inst_count {
                return Err(invalid);
            }
            for entry in 1..=entries {
                let at = (pc + entry) * 4;
                let target = u16::from_le_bytes([code[at + 2], code[at + 3]]);
                if code[at] != Op::CaseTarget as u8 || code[at + 1] != 0 {
                    return Err(invalid);
                }
                if usize::from(target) >= inst_count {
                    return Err(VerifyError::JumpOutOfBounds {
                        fn_index: fn_idx,
                        pc: (pc + entry) as u32,
                        target,
                    });
                }
                switch_table[pc + entry] = true;
            }
            true
        }
        Op::CaseTarget => switch_table.get(pc).copied().unwrap_or(false),
        Op::CallN | Op::PushFn => {
            if inst.imm >= view.function_count() {
                return Err(VerifyError::FunctionOutOfBounds {
                    fn_index: fn_idx,
                    target: inst.imm,
                });
            }
            inst.aux == 0
        }
        Op::CallIndirect => true,
        // aux 1: a message string is on the stack.
        Op::Trap => inst.aux <= 1,
        Op::RefOffset => inst.aux == 0,
        Op::Ret => inst.aux == 0 && inst.imm == 0,
        Op::ReturnVal => hdr.ret_slots == 1,
        Op::NativeCall => {
            if inst.imm >= view.native_import_count() {
                return Err(VerifyError::ImportOutOfBounds {
                    fn_index: fn_idx,
                    index: inst.imm,
                });
            }
            inst.aux == 0
        }
        Op::VecNew => {
            inst.aux & !crate::heap::VEC_OWNS_ELEMENTS == 0 && inst.imm <= MAX_VEC_ELEMENT_SLOTS
        }
        Op::VecPush | Op::VecPop | Op::VecInsert | Op::VecRemove => {
            inst.aux == 0 && inst.imm <= MAX_VEC_ELEMENT_SLOTS
        }
        Op::VecLen | Op::VecIndexRef | Op::VecData | Op::VecClear => inst.aux == 0 && inst.imm == 0,
        Op::Drop => inst.imm == 0,
        Op::ModelRef => {
            if inst.aux != 0xff && inst.aux >= 0x80 {
                local_range(u16::from(inst.aux & 0x7f), 1)?;
            } else if inst.aux != 0xff && u16::from(inst.aux) >= view.model_count() {
                return Err(VerifyError::InvalidModelField {
                    model_index: u16::from(inst.aux),
                    field_index: inst.imm,
                });
            }
            true
        }
        _ => true,
    };
    if ok { Ok(()) } else { Err(invalid) }
}

/// What `inst` needs from the World ([`crate::Access`]), which a run's
/// [`crate::WorldAccess`] permits or refuses before it executes.
///
/// Every opcode is listed, so a new one does not compile until it is
/// classified. A store through a reference reads here and is refused at
/// run time when the reference is into a model and the run may not update
/// models; a native call is classified by its callable
/// (`NativeRegistry::access`); a model method refuses an update itself, as
/// for native code.
pub(crate) const fn op_access(inst: Inst) -> crate::Access {
    use crate::Access::{Model, Read, Stage, World};
    match inst.op {
        Op::ModelStoreField | Op::ModelCommit => Model,
        Op::CmdInsertEnchant
        | Op::CmdInsertLocalComp
        | Op::CmdRemoveComp
        | Op::CmdDespawn
        | Op::CmdEmit => Stage,
        Op::ApplyProp
        | Op::ApplyTextScratch
        | Op::MountBlueprint
        | Op::SignalNew
        | Op::SignalSet
        | Op::LocalCompStoreField
        | Op::BuiltinCompStoreField
        | Op::SetupAddSystem
        | Op::SetupAddTimer
        | Op::SetupNewStyleSheet
        | Op::SetupAddStyleClass
        | Op::SetupInstallStyleSheet
        | Op::MotionFromTransition
        | Op::MotionAdvance
        | Op::MotionRetire
        | Op::MotionSetMode
        | Op::CanvasDraw => World,
        // Reads of the document are allowed; its edits are not.
        Op::DocumentOp => {
            if inst.aux >= DocumentOpKind::SetText as u8 {
                World
            } else {
                Read
            }
        }
        // Resolving a color and reading the theme id read; staging a theme
        // registers it.
        Op::ThemeOp => {
            if inst.aux >= 2 {
                World
            } else {
                Read
            }
        }
        Op::Nop
        | Op::PushConst
        | Op::PushUnit
        | Op::PushTrue
        | Op::PushFalse
        | Op::PushSmallI32
        | Op::Pop
        | Op::Dup
        | Op::LoadLocal
        | Op::StoreLocal
        | Op::Add
        | Op::Sub
        | Op::Mul
        | Op::Div
        | Op::Mod
        | Op::Neg
        | Op::BitAnd
        | Op::BitOr
        | Op::BitXor
        | Op::Shl
        | Op::Shr
        | Op::FixedAdd
        | Op::FixedSub
        | Op::FixedMul
        | Op::FixedDiv
        | Op::FixedFromInt
        | Op::FixedToInt
        | Op::Eq
        | Op::Ne
        | Op::Lt
        | Op::Le
        | Op::Gt
        | Op::Ge
        | Op::Not
        | Op::Jump
        | Op::JumpIfFalse
        | Op::JumpIfTrue
        | Op::Call
        | Op::CallImport
        | Op::Return
        | Op::ReturnVal
        | Op::ModelLoadField
        | Op::ModelLoadFieldUntracked
        | Op::HostModelGetField
        | Op::HostModelCallMethod
        | Op::MakeColorRgba
        | Op::MakeTransformTranslate
        | Op::MakeTransformScale
        | Op::MakePaddingAll
        | Op::MakePaddingHv
        | Op::MakeDimensionPx
        | Op::FormatToScratch
        | Op::LoadLayoutValue
        | Op::LoadEventField
        | Op::LoadComposeArg
        | Op::PushNone
        | Op::IsNone
        | Op::IsSome
        | Op::SignalGet
        | Op::WrapErr
        | Op::IsOk
        | Op::IsErr
        | Op::UnwrapErr
        | Op::MakeEnumPayload
        | Op::EnumDiscriminant
        | Op::EnumUnwrapPayload
        | Op::StrNew
        | Op::StrAssign
        | Op::StrPush
        | Op::StrClear
        | Op::StrLen
        | Op::StrEq
        | Op::I32ToU32
        | Op::U32ToI32
        | Op::SaturatingAdd
        | Op::SaturatingSub
        | Op::PushAnimOverride
        | Op::PopAnimOverride
        | Op::MakeOrigin
        | Op::MakeTransform3D
        | Op::ComposeTransform3D
        | Op::MakeTransformRotate
        | Op::MakeTransformSkew
        | Op::ComposeTransform
        | Op::LocalCompLoadField
        | Op::QueryOpen
        | Op::QueryNext
        | Op::QueryClose
        | Op::QueryWith
        | Op::QueryWithout
        | Op::HasComponent
        | Op::BuiltinCompLoadField
        | Op::ReadBuiltinRes
        | Op::QueryTest
        | Op::Swap
        | Op::ReadSelfEntity
        | Op::EcsMissing
        | Op::ReadModelBinding
        | Op::FixedMath
        | Op::LoadSlots
        | Op::StoreSlots
        | Op::LocalRef
        | Op::RefLoad
        | Op::RefStore
        | Op::ConstLoad
        | Op::ConstRef
        | Op::IndexRef
        | Op::IndexRefDyn
        | Op::Arith
        | Op::Cmp
        | Op::Unary
        | Op::Cast
        | Op::Switch
        | Op::CaseTarget
        | Op::CallN
        | Op::PushFn
        | Op::CallIndirect
        | Op::Ret
        | Op::NativeCall
        | Op::Trap
        | Op::DupSlots
        | Op::PopSlots
        | Op::ModelRef
        | Op::VecNew
        | Op::VecLen
        | Op::VecPush
        | Op::VecPop
        | Op::VecIndexRef
        | Op::VecData
        | Op::VecInsert
        | Op::VecRemove
        | Op::VecClear
        | Op::Drop
        | Op::RefOffset
        | Op::LoadEventSlot
        | Op::ReadAnimatedSignal
        | Op::MakeTransition
        | Op::BitNot => Read,
    }
}

pub(crate) fn op_stack_effect(inst: Inst, view: ModuleView<'_>, hdr: FunctionHeader) -> (u16, u16) {
    use crate::num::{ArithOp, NumKind};
    let count = u16::from(inst.aux);
    let kind = NumKind::from_u8(inst.aux & 0x0f).map_or(0, NumKind::slots);
    match inst.op {
        Op::LoadSlots | Op::ConstLoad => (0, count),
        Op::StoreSlots | Op::PopSlots => (count, 0),
        Op::LocalRef | Op::ConstRef | Op::PushFn | Op::ModelRef => (0, 1),
        Op::RefLoad => (1, count),
        Op::RefStore => (1 + count, 0),
        Op::DupSlots => (count, count * 2),
        Op::IndexRef => (2, 1),
        Op::IndexRefDyn => (3, 1),
        Op::Arith => {
            let rhs = match (
                ArithOp::from_u8(inst.aux >> 4),
                NumKind::from_u8(inst.aux & 0x0f),
            ) {
                (Some(op), Some(k)) => op.rhs_slots(k),
                _ => 0,
            };
            (kind + rhs, kind)
        }
        Op::Cmp => (kind * 2, 1),
        Op::Unary => (kind, kind),
        Op::Cast => (
            NumKind::from_u8(inst.aux >> 4).map_or(0, NumKind::slots),
            kind,
        ),
        Op::Switch => (1, 0),
        Op::CaseTarget => (0, 0),
        Op::Trap => (count, 0),
        Op::RefOffset => (1, 1),
        Op::CallN => view
            .get_function(inst.imm)
            .map_or((0, 0), |callee| (callee.param_slots, callee.ret_slots)),
        Op::CallIndirect => (count + 1, inst.imm),
        Op::Ret => (hdr.ret_slots, 0),
        Op::NativeCall => view
            .get_native_import(inst.imm)
            .map_or((0, 0), |import| (import.param_slots, import.ret_slots)),
        Op::VecNew => (0, 1),
        Op::VecLen => (1, 1),
        Op::VecPush => (1 + inst.imm, 0),
        Op::VecPop => (1, 1 + inst.imm),
        Op::VecIndexRef => (2, 1),
        Op::VecData => (1, 2),
        Op::VecInsert => (2 + inst.imm, 0),
        Op::VecRemove => (2, inst.imm),
        Op::VecClear => (1, 0),
        Op::Drop => (count, 0),
        _ => legacy_stack_effect(inst),
    }
}

fn legacy_stack_effect(inst: Inst) -> (u16, u16) {
    match inst.op {
        Op::Nop | Op::Jump | Op::Return | Op::ModelCommit | Op::PopAnimOverride => (0, 0),
        Op::QueryOpen | Op::EcsMissing => (0, 0),
        Op::QueryNext => (0, 1),
        Op::QueryClose => (0, 0),
        Op::QueryWith => (0, 0),
        Op::QueryWithout => (0, 0),
        Op::HasComponent => (1, 1),
        Op::BuiltinCompLoadField => (1, 1),
        Op::BuiltinCompStoreField => (2, 0),
        Op::ReadBuiltinRes | Op::ReadModelBinding => (0, 1),
        Op::SetupNewStyleSheet => (0, 1),
        Op::SetupAddStyleClass => (1, 1),
        Op::SetupInstallStyleSheet => (1, 0),
        Op::FixedMath => (1, 1),
        Op::CanvasDraw => (
            match inst.aux {
                0 => 1,
                1 => 6,
                2 => 7,
                3 => 8,
                4 => 5,
                5 => 6,
                6 => 7,
                7 => 8,
                _ => 0,
            },
            0,
        ),
        Op::ThemeOp => match inst.aux {
            0 => (1, 1),
            1 => (0, 1),
            2 => (1, 0),
            3 => (4, 0),
            4 => (2, 0),
            _ => (0, 0),
        },
        Op::SetupAddSystem | Op::SetupAddTimer => (u16::from(inst.aux), 0),
        Op::DocumentOp => (
            1 + u16::from(DocumentOpKind::from_u8(inst.aux).map_or(0, DocumentOpKind::arity)),
            1,
        ),
        Op::CmdInsertEnchant => (1 + u16::from(inst.aux), 0),
        Op::CmdInsertLocalComp => (1 + u16::from(inst.aux), 0),
        Op::CmdRemoveComp => (1, 0),
        Op::CmdDespawn => (1, 0),
        Op::CmdEmit => (1 + u16::from(inst.aux), 0),
        Op::QueryTest => (1, 1),
        Op::ReadSelfEntity => (0, 1),
        Op::Swap | Op::MotionAdvance => (2, 2),
        Op::MotionFromTransition => (3, 1),
        Op::MotionSetMode => (1, 1),
        Op::MotionRetire => (1, 0),
        Op::LocalCompStoreField => (2, 0),
        Op::LocalCompLoadField => (1, 1),
        Op::PushAnimOverride => (u16::from(inst.aux), 0),
        Op::MakeTransform3D => (
            u16::from(
                crate::val::Transform3DConstructor::from_u8(inst.aux)
                    .map_or(0, |kind| kind.arity()),
            ),
            1,
        ),
        Op::MakeTransformRotate => (1, 1),
        Op::ComposeTransform3D | Op::MakeTransformSkew | Op::ComposeTransform => (2, 1),
        Op::MakeTransition => (1 + u16::from(inst.aux == AnimTransitionSpec::SPRING), 1),
        Op::PushConst
        | Op::PushUnit
        | Op::PushTrue
        | Op::PushFalse
        | Op::PushSmallI32
        | Op::LoadLocal
        | Op::ModelLoadField
        | Op::ModelLoadFieldUntracked
        | Op::HostModelGetField
        | Op::LoadLayoutValue
        | Op::LoadEventField
        | Op::LoadEventSlot
        | Op::LoadComposeArg
        | Op::PushNone => (0, 1),
        Op::ReadAnimatedSignal => (
            0,
            AnimatedKind::from_u16(inst.imm).map_or(1, AnimatedKind::slots),
        ),
        Op::Pop
        | Op::StoreLocal
        | Op::JumpIfFalse
        | Op::JumpIfTrue
        | Op::ReturnVal
        | Op::ModelStoreField
        | Op::StrClear => (1, 0),
        Op::Dup => (1, 2),
        Op::Neg
        | Op::FixedFromInt
        | Op::FixedToInt
        | Op::Not
        | Op::BitNot
        | Op::I32ToU32
        | Op::U32ToI32
        | Op::MakePaddingAll
        | Op::MakeDimensionPx
        | Op::MountBlueprint
        | Op::IsNone
        | Op::IsSome
        | Op::SignalNew
        | Op::SignalGet
        | Op::WrapErr
        | Op::IsOk
        | Op::IsErr
        | Op::UnwrapErr
        | Op::MakeEnumPayload
        | Op::EnumDiscriminant
        | Op::EnumUnwrapPayload
        | Op::StrNew
        | Op::StrLen => (1, 1),
        Op::Add
        | Op::Sub
        | Op::Mul
        | Op::Div
        | Op::Mod
        | Op::SaturatingAdd
        | Op::SaturatingSub
        | Op::BitAnd
        | Op::BitOr
        | Op::BitXor
        | Op::Shl
        | Op::Shr
        | Op::FixedAdd
        | Op::FixedSub
        | Op::FixedMul
        | Op::FixedDiv
        | Op::Eq
        | Op::Ne
        | Op::Lt
        | Op::Le
        | Op::Gt
        | Op::Ge
        | Op::MakeTransformTranslate
        | Op::MakeOrigin
        | Op::MakeTransformScale
        | Op::MakePaddingHv
        | Op::StrAssign
        | Op::StrEq => (2, 1),
        Op::ApplyProp | Op::ApplyTextScratch | Op::SignalSet | Op::StrPush => (2, 0),
        Op::MakeColorRgba => (4, 1),
        Op::Call | Op::CallImport | Op::FormatToScratch => (u16::from(inst.aux), 1),
        Op::HostModelCallMethod => (u16::from(inst.aux >> 5), 1),
        Op::LoadSlots
        | Op::StoreSlots
        | Op::LocalRef
        | Op::RefLoad
        | Op::RefStore
        | Op::ConstLoad
        | Op::ConstRef
        | Op::IndexRef
        | Op::IndexRefDyn
        | Op::Arith
        | Op::Cmp
        | Op::Unary
        | Op::Cast
        | Op::Switch
        | Op::CaseTarget
        | Op::CallN
        | Op::PushFn
        | Op::CallIndirect
        | Op::Ret
        | Op::NativeCall
        | Op::Trap
        | Op::DupSlots
        | Op::PopSlots
        | Op::ModelRef
        | Op::VecNew
        | Op::VecLen
        | Op::VecPush
        | Op::VecPop
        | Op::VecIndexRef
        | Op::VecData
        | Op::VecInsert
        | Op::VecRemove
        | Op::VecClear
        | Op::Drop
        | Op::RefOffset => (0, 0),
    }
}

/// Verifier for `MRVM` bytecode modules.
///
/// Enforces container integrity, section bounds, strict scalar constant/default whitelists,
/// capability derivation & policy checks, static stack bounds, blueprint root protection,
/// and DAG acyclicity on reactive walks.
pub fn verify_module<'a>(
    bytes: &'a [u8],
    limits: &VerifyLimits,
) -> Result<ModuleView<'a>, VerifyError> {
    if bytes.len() < MRVM_HEADER_LEN + 4 {
        return Err(VerifyError::Truncated);
    }
    if bytes[..4] != MODULE_MAGIC {
        return Err(VerifyError::BadMagic);
    }
    let major = read_u16(bytes, 4).ok_or(VerifyError::Truncated)?;
    let minor = read_u16(bytes, 6).ok_or(VerifyError::Truncated)?;
    if major != MODULE_FORMAT_MAJOR || minor != MRVM_FORMAT_MINOR {
        return Err(VerifyError::UnsupportedVersion { major, minor });
    }
    let abi_fingerprint = read_u64(bytes, 8).ok_or(VerifyError::Truncated)?;
    let expected_abi = schema_abi_fingerprint();
    if abi_fingerprint != expected_abi {
        return Err(VerifyError::AbiFingerprintMismatch {
            expected: expected_abi,
            found: abi_fingerprint,
        });
    }
    let payload_end = bytes.len() - 4;
    let stored_crc = read_u32(bytes, payload_end).ok_or(VerifyError::Truncated)?;
    let actual_crc = crc32_ieee(&bytes[..payload_end]);
    if stored_crc != actual_crc {
        return Err(VerifyError::ChecksumMismatch {
            expected: stored_crc,
            actual: actual_crc,
        });
    }
    let capabilities = CapabilityMask(read_u32(bytes, 16).ok_or(VerifyError::Truncated)?);
    if !limits.allowed_capabilities.allows(capabilities) {
        return Err(VerifyError::CapabilityDenied {
            required: capabilities.0,
            allowed: limits.allowed_capabilities.0,
        });
    }
    let section_count = read_u16(bytes, 20).ok_or(VerifyError::Truncated)?;
    let module_name_str_idx = read_u16(bytes, 22).ok_or(VerifyError::Truncated)?;
    let dir_bytes = usize::from(section_count)
        .checked_mul(SECTION_ENTRY_LEN)
        .ok_or(VerifyError::InvalidSectionTable)?;
    let dir_end = MRVM_HEADER_LEN
        .checked_add(dir_bytes)
        .ok_or(VerifyError::InvalidSectionTable)?;
    if dir_end > payload_end {
        return Err(VerifyError::Truncated);
    }

    let mut strings: &'a [u8] = &[];
    let mut const_pool: &'a [u8] = &[];
    let mut const_blobs: &'a [u8] = &[];
    let mut models: &'a [u8] = &[];
    let mut functions: &'a [u8] = &[];
    let mut code: &'a [u8] = &[];
    let mut imports: &'a [u8] = &[];
    let mut exports: &'a [u8] = &[];
    let mut format_specs: &'a [u8] = &[];
    let mut blueprints: &'a [u8] = &[];
    let mut bundle_assets: &'a [u8] = &[];
    let mut components: &'a [u8] = &[];
    let mut systems: &'a [u8] = &[];
    let mut const_data: &'a [u8] = &[];
    let mut native_imports: &'a [u8] = &[];
    let mut native_deps: &'a [u8] = &[];
    let mut model_persist: &'a [u8] = &[];
    let mut model_watch: &'a [u8] = &[];
    let mut module_events: &'a [u8] = &[];
    let mut views: &'a [u8] = &[];
    let mut seen_sections: u32 = 0;

    for idx in 0..section_count {
        let entry_off = MRVM_HEADER_LEN + (idx as usize) * SECTION_ENTRY_LEN;
        let kind = read_u16(bytes, entry_off).ok_or(VerifyError::InvalidSectionTable)?;
        if SectionKind::from_u16(kind).is_some() {
            let bit = 1u32 << kind;
            if (seen_sections & bit) != 0 {
                return Err(VerifyError::DuplicateSection { section: kind });
            }
            seen_sections |= bit;
        } else {
            return Err(VerifyError::InvalidSectionTable);
        }
        let off = usize::try_from(
            read_u32(bytes, entry_off + 4).ok_or(VerifyError::InvalidSectionTable)?,
        )
        .map_err(|_| VerifyError::SectionOutOfBounds { section: kind })?;
        let len = usize::try_from(
            read_u32(bytes, entry_off + 8).ok_or(VerifyError::InvalidSectionTable)?,
        )
        .map_err(|_| VerifyError::SectionOutOfBounds { section: kind })?;
        let end = off
            .checked_add(len)
            .ok_or(VerifyError::SectionOutOfBounds { section: kind })?;
        if off < dir_end || end > payload_end {
            return Err(VerifyError::SectionOutOfBounds { section: kind });
        }
        let slice = &bytes[off..end];
        match kind {
            1 => strings = slice,
            2 => const_pool = slice,
            3 => models = slice,
            4 => functions = slice,
            5 => code = slice,
            6 => imports = slice,
            7 => exports = slice,
            8 => format_specs = slice,
            9 => blueprints = slice,
            10 => bundle_assets = slice,
            11 => components = slice,
            12 => systems = slice,
            13 => const_blobs = slice,
            14 => const_data = slice,
            15 => native_imports = slice,
            16 => native_deps = slice,
            17 => model_persist = slice,
            18 => model_watch = slice,
            19 => module_events = slice,
            20 => views = slice,
            _ => unreachable!(),
        }
    }

    // Validate exact table strides and non-truncating u16 counts.
    if const_blobs.len() % 72 != 0 || u16::try_from(const_blobs.len() / 72).is_err() {
        return Err(VerifyError::InvalidSectionTable);
    }
    if const_pool.len() % 8 != 0 || u16::try_from(const_pool.len() / 8).is_err() {
        return Err(VerifyError::InvalidSectionTable);
    }
    if functions.len() % FUNCTION_HEADER_LEN != 0
        || u16::try_from(functions.len() / FUNCTION_HEADER_LEN).is_err()
    {
        return Err(VerifyError::InvalidSectionTable);
    }
    if imports.len() % 16 != 0 || u16::try_from(imports.len() / 16).is_err() {
        return Err(VerifyError::InvalidSectionTable);
    }
    if exports.len() % 16 != 0 || u16::try_from(exports.len() / 16).is_err() {
        return Err(VerifyError::InvalidSectionTable);
    }
    if bundle_assets.len() % 8 != 0 || u16::try_from(bundle_assets.len() / 8).is_err() {
        return Err(VerifyError::InvalidSectionTable);
    }
    if const_data.len() % 8 != 0 || u16::try_from(const_data.len() / 8).is_err() {
        return Err(VerifyError::InvalidSectionTable);
    }
    if native_imports.len() % NATIVE_IMPORT_LEN != 0
        || u16::try_from(native_imports.len() / NATIVE_IMPORT_LEN).is_err()
    {
        return Err(VerifyError::InvalidSectionTable);
    }
    if native_deps.len() % NATIVE_DEP_LEN != 0
        || u16::try_from(native_deps.len() / NATIVE_DEP_LEN).is_err()
    {
        return Err(VerifyError::InvalidSectionTable);
    }
    if (!strings.is_empty() && strings.len() < 2)
        || (!models.is_empty() && models.len() < 2)
        || (!format_specs.is_empty() && format_specs.len() < 2)
        || (!blueprints.is_empty() && blueprints.len() < 2)
    {
        return Err(VerifyError::InvalidSectionTable);
    }

    let view = ModuleView {
        bytes,
        format_minor: minor,
        capabilities,
        abi_fingerprint,
        module_name_str_idx,
        strings,
        const_pool,
        const_blobs,
        models,
        functions,
        code,
        imports,
        exports,
        format_specs,
        blueprints,
        bundle_assets,
        components,
        systems,
        const_data,
        native_imports,
        native_deps,
        model_persist,
        model_watch,
        module_events,
        views,
    };

    let mut required_caps = CapabilityMask::NONE;

    // 1. Validate UTF-8 string pool and optional module name index.
    let string_count = view.string_count();
    if !strings.is_empty() {
        let min_len = 2usize
            .checked_add(usize::from(string_count) * 6)
            .ok_or(VerifyError::InvalidSectionTable)?;
        if strings.len() < min_len {
            return Err(VerifyError::InvalidSectionTable);
        }
    }
    for i in 0..string_count {
        if view.get_str(i).is_none() {
            return Err(VerifyError::InvalidUtf8 { string_index: i });
        }
    }
    if module_name_str_idx != u16::MAX && view.get_str(module_name_str_idx).is_none() {
        return Err(VerifyError::InvalidUtf8 {
            string_index: module_name_str_idx,
        });
    }

    if view.system_count() > limits.max_systems {
        return Err(VerifyError::LimitExceeded("systems"));
    }
    if !systems.is_empty()
        && systems.len() != 2 + usize::from(view.system_count()) * SystemDesc::LEN
    {
        return Err(VerifyError::Truncated);
    }
    let component_count = view.component_count();
    if component_count >= mirui_schema::ecs::NATIVE_COMP_BIT {
        return Err(VerifyError::LimitExceeded("component ID range"));
    }
    if component_count > limits.max_components {
        return Err(VerifyError::LimitExceeded("components"));
    }
    let mut component_schemas = Vec::with_capacity(usize::from(component_count));
    if !components.is_empty() {
        let mut bytes = components
            .get(2..)
            .ok_or(VerifyError::InvalidComponentSchema)?;
        for _ in 0..component_count {
            let (schema, rest) =
                read_component(bytes).ok_or(VerifyError::InvalidComponentSchema)?;
            bytes = rest;
            let name = view
                .get_str(schema.name_str_idx)
                .ok_or(VerifyError::InvalidComponentSchema)?;
            if component_schemas
                .iter()
                .any(|other: &ComponentView<'_>| view.get_str(other.name_str_idx) == Some(name))
            {
                return Err(VerifyError::InvalidComponentSchema);
            }
            if u16::from(schema.field_count) > limits.max_component_fields {
                return Err(VerifyError::LimitExceeded("component fields"));
            }
            for idx in 0..schema.field_count {
                let field = schema.get_field(idx).expect("bounded component field");
                let name = view
                    .get_str(field.name_str_idx)
                    .ok_or(VerifyError::InvalidComponentSchema)?;
                if (field.enum_hash != 0
                    && (field.ty_tag & !OPTIONAL_COMPONENT_FIELD) != ValTag::Enum as u8)
                    || !matches!(
                        ValTag::from_u8(field.ty_tag & !OPTIONAL_COMPONENT_FIELD),
                        Some(
                            ValTag::Unit
                                | ValTag::Bool
                                | ValTag::I32
                                | ValTag::U32
                                | ValTag::Fixed
                                | ValTag::Color
                                | ValTag::BuiltinColorToken
                                | ValTag::Dimension
                                | ValTag::Enum
                                | ValTag::ConstStr
                                | ValTag::Entity
                                | ValTag::Transition
                                | ValTag::Handle
                        )
                    )
                    || (field.ty_tag & !OPTIONAL_COMPONENT_FIELD == PLAIN_COMPONENT_FIELD
                        && field.ty_tag != PLAIN_COMPONENT_FIELD)
                    || (field.ty_tag & !OPTIONAL_COMPONENT_FIELD == ValTag::Handle as u8
                        && (schema.field_count != 1
                            || field.ty_tag != ValTag::Handle as u8
                            || !field.default_val.is_none()))
                    || (field.ty_tag != ValTag::Handle as u8 && !field.accepts(field.default_val))
                    || !validate_const_val(view, field.default_val)
                    || (0..idx).any(|other| {
                        schema
                            .get_field(other)
                            .and_then(|f| view.get_str(f.name_str_idx))
                            == Some(name)
                    })
                {
                    return Err(VerifyError::InvalidComponentSchema);
                }
            }
            component_schemas.push(schema);
        }
        if !bytes.is_empty() {
            return Err(VerifyError::InvalidComponentSchema);
        }
    }

    // 2. Validate ConstPool (strict scalar-only whitelist; reject forged Entity/Handle/etc.).
    let const_count = view.const_count();
    for i in 0..const_count {
        let val = view
            .get_const(i)
            .ok_or(VerifyError::InvalidConst { index: i })?;
        if !validate_const_val(view, val) {
            return Err(VerifyError::InvalidConst { index: i });
        }
    }

    // 3. Validate Models (bounds, limits, strings, and scalar default values).
    let model_count = view.model_count();
    if model_count > limits.max_models {
        return Err(VerifyError::LimitExceeded("models"));
    }
    if model_count > 0 {
        required_caps = required_caps.union(CapabilityMask::MODELS);
    }
    let mut model_field_counts: Vec<u16> = Vec::with_capacity(usize::from(model_count));
    for (model_idx, model_opt) in view.iter_models().enumerate() {
        let Some(model) = model_opt else {
            return Err(VerifyError::InvalidModelField {
                model_index: model_idx as u16,
                field_index: 0,
            });
        };
        if model.field_count > limits.max_model_fields {
            return Err(VerifyError::LimitExceeded("model fields"));
        }
        if view.get_str(model.name_str_idx).is_none() {
            return Err(VerifyError::InvalidUtf8 {
                string_index: model.name_str_idx,
            });
        }
        if model.init_fn != ModelSchema::NO_INIT
            && view
                .get_function(model.init_fn)
                .is_none_or(|init| init.param_slots != 0 || init.ret_slots != 0)
        {
            return Err(VerifyError::InvalidModelInit {
                model_index: model_idx as u16,
            });
        }
        for field_idx in 0..model.field_count {
            let field = model
                .get_field(field_idx)
                .ok_or(VerifyError::InvalidModelField {
                    model_index: model_idx as u16,
                    field_index: field_idx,
                })?;
            if view.get_str(field.name_str_idx).is_none() {
                return Err(VerifyError::InvalidUtf8 {
                    string_index: field.name_str_idx,
                });
            }
            let document = ModelFieldSchema::inner_tag_flags(field.flags)
                == Some(ModelFieldSchema::DOCUMENT_TAG);
            if !validate_const_val(view, field.default_val)
                || (document
                    && (ModelFieldSchema::is_optional_flags(field.flags)
                        || !validate_document_default(view, field.default_val, limits)))
            {
                return Err(VerifyError::InvalidModelField {
                    model_index: model_idx as u16,
                    field_index: field_idx,
                });
            }
        }
        model_field_counts.push(model.field_count);
    }
    verify_model_children(&view)?;
    verify_model_persist(&view, &model_field_counts)?;
    verify_model_watch(&view, &model_field_counts)?;
    verify_module_events(&view)?;
    verify_views(&view)?;
    if !view.views.is_empty() {
        required_caps = required_caps.union(CapabilityMask::UI_TREE);
    }

    // 4. Validate Imports.
    let import_count = view.import_count();
    for i in 0..import_count {
        let imp = view
            .get_import(i)
            .ok_or(VerifyError::InvalidImport { index: i })?;
        if view.get_str(imp.namespace_str_idx).is_none() {
            return Err(VerifyError::InvalidUtf8 {
                string_index: imp.namespace_str_idx,
            });
        }
        if view.get_str(imp.name_str_idx).is_none() {
            return Err(VerifyError::InvalidUtf8 {
                string_index: imp.name_str_idx,
            });
        }
        match imp.kind {
            ImportKind::HostModel | ImportKind::HostResource => {
                required_caps = required_caps.union(CapabilityMask::HOST_READ);
            }
            ImportKind::HostCompose | ImportKind::ModuleCompose => {
                required_caps = required_caps.union(CapabilityMask::UI_TREE);
            }
        }
    }

    // Native dependencies name a string; native imports name a dependency.
    for i in 0..view.native_dep_count() {
        let dep = view
            .get_native_dep(i)
            .ok_or(VerifyError::InvalidSectionTable)?;
        if view.get_str(dep.namespace_str_idx).is_none() {
            return Err(VerifyError::InvalidUtf8 {
                string_index: dep.namespace_str_idx,
            });
        }
    }
    for i in 0..view.native_import_count() {
        let import = view
            .get_native_import(i)
            .ok_or(VerifyError::InvalidImport { index: i })?;
        if import.dependency >= view.native_dep_count() {
            return Err(VerifyError::InvalidImport { index: i });
        }
        let foreign = view
            .get_native_dep(import.dependency)
            .and_then(|dep| view.get_str(dep.namespace_str_idx))
            .is_some_and(|namespace| namespace != crate::lang::NAMESPACE);
        if foreign
            && usize::from(import.param_slots) + usize::from(import.ret_slots)
                > MAX_NATIVE_CALL_SLOTS
        {
            return Err(VerifyError::LimitExceeded("native call slots"));
        }
    }

    // 5. Validate FormatSpecs (bounds, part tags, string indices, arg indices).
    let fmt_count = view.format_spec_count();
    if !format_specs.is_empty() {
        let min_len = 2usize
            .checked_add(usize::from(fmt_count) * 6)
            .ok_or(VerifyError::InvalidSectionTable)?;
        if format_specs.len() < min_len {
            return Err(VerifyError::InvalidSectionTable);
        }
    }
    let mut fmt_max_arg: Vec<u8> = Vec::with_capacity(usize::from(fmt_count));
    for i in 0..fmt_count {
        let table_entry = 2 + usize::from(i) * 6;
        let expected_parts = read_u16(format_specs, table_entry + 4)
            .ok_or(VerifyError::InvalidFormatSpec { index: i })?;
        let parts = view
            .format_spec_parts(i)
            .ok_or(VerifyError::InvalidFormatSpec { index: i })?;
        let mut parsed = 0u16;
        let mut max_arg_plus_one = 0u8;
        for part in parts {
            parsed = parsed.saturating_add(1);
            match part {
                FormatPart::Literal { str_idx } => {
                    if view.get_str(str_idx).is_none() {
                        return Err(VerifyError::InvalidUtf8 {
                            string_index: str_idx,
                        });
                    }
                }
                FormatPart::Arg { arg_idx, .. } => {
                    if arg_idx >= 8 {
                        return Err(VerifyError::InvalidFormatSpec { index: i });
                    }
                    max_arg_plus_one = max_arg_plus_one.max(arg_idx + 1);
                }
            }
        }
        if parsed != expected_parts {
            return Err(VerifyError::InvalidFormatSpec { index: i });
        }
        fmt_max_arg.push(max_arg_plus_one);
    }

    // 6. Validate BundleAssets.
    let asset_count = view.bundle_asset_count();
    if asset_count > 0 {
        required_caps = required_caps.union(CapabilityMask::BUNDLE_ASSETS);
    }
    for i in 0..asset_count {
        let asset = view
            .get_bundle_asset(i)
            .ok_or(VerifyError::InvalidBundleAsset { index: i })?;
        if view.get_str(asset.name_str_idx).is_none() {
            return Err(VerifyError::InvalidUtf8 {
                string_index: asset.name_str_idx,
            });
        }
        if asset.mirx_chunk_index == 0 {
            return Err(VerifyError::InvalidBundleAsset { index: i });
        }
    }

    // 7. Validate Functions & bytecode instructions (alignment, bounds, opcodes, stack height).
    let fn_count = view.function_count();
    if fn_count > limits.max_functions {
        return Err(VerifyError::FunctionOutOfBounds {
            fn_index: fn_count,
            target: limits.max_functions,
        });
    }
    let bp_count = view.blueprint_count();
    let is_style_class = |index| {
        matches!(
            view.blueprint_stream(index)
                .and_then(|mut stream| stream.next()),
            Some(Ok(BlueprintOp::StyleClass { .. }))
        )
    };
    if (0..bp_count).any(|index| !is_style_class(index)) {
        required_caps = required_caps.union(CapabilityMask::UI_TREE);
    }
    let mut installers = alloc::vec![false; usize::from(fn_count)];

    for i in 0..view.system_count() {
        use mirui_schema::ecs::BuiltinCompId;
        let invalid = VerifyError::InvalidSystem { index: i };
        let desc = view.get_system(i).ok_or(invalid)?;
        let function = view.get_function(desc.fn_idx).ok_or(invalid)?;
        if view.get_str(desc.name_str_idx).is_none()
            || (desc.install && desc.timer)
            || desc.init_param_count > 4
            || function.param_slots != u16::from(desc.init_param_count)
            || desc.required_builtin_count > 8
            || desc.required_local_count > 8
            || (desc.timer
                && (desc.slot > TIMER_MODE_UNTIL
                    || (desc.slot == TIMER_MODE_REPEAT && desc.timer_aux == 0)))
            || (!desc.timer && desc.system_slot().is_none())
        {
            return Err(invalid);
        }
        for n in 0..usize::from(desc.init_param_count) {
            let idx = desc.init_param_models[n];
            let valid = match desc.init_param_types[n] {
                INIT_MODEL_SLOT => idx < model_count,
                INIT_HOST_MODEL => view
                    .get_import(idx)
                    .is_some_and(|import| import.kind == ImportKind::HostModel),
                // Only installers take values; systems and timers take models.
                tag => desc.install && SystemDesc::scalar_param(tag),
            };
            if !valid {
                return Err(invalid);
            }
        }
        if desc.required_builtins[..usize::from(desc.required_builtin_count)]
            .iter()
            .any(|&id| BuiltinCompId::from_u16(u16::from(id)).is_none())
            || desc.required_locals[..usize::from(desc.required_local_count)]
                .iter()
                .any(|&id| id >= component_count)
        {
            return Err(invalid);
        }
        installers[usize::from(desc.fn_idx)] |= desc.install;
        let kind = desc.export_kind();
        let matching = (0..view.export_count())
            .filter_map(|i| view.get_export(i))
            .filter(|export| export.kind == kind && export.target_idx == i)
            .count();
        if matching != usize::from(desc.exported) {
            return Err(invalid);
        }
        required_caps = required_caps.union(CapabilityMask::ECS_SYSTEMS);
    }

    // Validate Exports now that fn_count and model_count are known.
    let export_count = view.export_count();
    for i in 0..export_count {
        let exp = view
            .get_export(i)
            .ok_or(VerifyError::InvalidExport { index: i })?;
        if view.get_str(exp.name_str_idx).is_none() {
            return Err(VerifyError::InvalidUtf8 {
                string_index: exp.name_str_idx,
            });
        }
        match exp.kind {
            ExportKind::Model => {
                if exp.target_idx >= model_count {
                    return Err(VerifyError::InvalidExport { index: i });
                }
                required_caps = required_caps.union(CapabilityMask::MODELS);
            }
            ExportKind::Compose => {
                if exp.target_idx >= fn_count {
                    return Err(VerifyError::InvalidExport { index: i });
                }
                required_caps = required_caps.union(CapabilityMask::UI_TREE);
            }
            ExportKind::Timer | ExportKind::System | ExportKind::Install => {
                if !view.get_system(exp.target_idx).is_some_and(|desc| {
                    desc.exported
                        && desc.name_str_idx == exp.name_str_idx
                        && desc.export_kind() == exp.kind
                }) {
                    return Err(VerifyError::InvalidExport { index: i });
                }
            }
        }
    }

    let mut stack_heights: Vec<Option<u16>> = Vec::new();
    let mut switch_table: Vec<bool> = Vec::new();
    let mut override_depths: Vec<Option<u8>> = Vec::new();
    let mut cursor_masks: Vec<Option<u8>> = Vec::new();
    let mut worklist: Vec<(usize, u16)> = Vec::new();

    for fn_idx in 0..fn_count {
        let hdr = view.get_function(fn_idx).ok_or(VerifyError::Truncated)?;
        if view.get_str(hdr.name_str_idx).is_none() {
            return Err(VerifyError::InvalidUtf8 {
                string_index: hdr.name_str_idx,
            });
        }
        if hdr.max_stack > limits.max_stack {
            return Err(VerifyError::StackOverflow {
                fn_index: fn_idx,
                depth: hdr.max_stack,
            });
        }
        if hdr.local_slots > limits.max_local_slots || hdr.param_slots > hdr.local_slots {
            return Err(VerifyError::LocalOutOfBounds {
                fn_index: fn_idx,
                local: hdr.local_slots.max(hdr.param_slots),
            });
        }
        switch_table.clear();
        switch_table.resize(inst_count_of(hdr), false);
        if hdr.code_offset % 4 != 0 || hdr.code_len % 4 != 0 {
            return Err(VerifyError::UnalignedCode { fn_index: fn_idx });
        }
        let fn_code = view
            .function_code(hdr)
            .ok_or(VerifyError::UnalignedCode { fn_index: fn_idx })?;
        let inst_count = fn_code.len() / 4;
        if inst_count > usize::from(u16::MAX) {
            return Err(VerifyError::LimitExceeded("function code length"));
        }

        let mut has_animation_scope = false;
        let mut active_descriptor = None;
        // First pass: decode and verify every instruction's operands & capabilities.
        for pc in 0..inst_count {
            let off = pc * 4;
            let raw = [
                fn_code[off],
                fn_code[off + 1],
                fn_code[off + 2],
                fn_code[off + 3],
            ];
            let inst = Inst::from_bytes(raw).ok_or(VerifyError::InvalidOpcode {
                fn_index: fn_idx,
                pc: pc as u32,
                opcode: raw[0],
            })?;
            use mirui_schema::ecs::{
                BuiltinCompId, BuiltinResId, MAX_QUERY_CURSORS, MAX_QUERY_FILTERS,
            };
            let native_comp = mirui_schema::ecs::NATIVE_COMP_BIT;
            let valid_comp = |id: u16| {
                id < component_count
                    || BuiltinCompId::from_wire(id).is_some()
                    || (id & mirui_schema::ecs::BUILTIN_COMP_BIT == 0
                        && id & native_comp != 0
                        && id & !native_comp < view.native_import_count())
            };
            let valid_descriptor = || {
                let start = usize::from(inst.imm) * 4;
                fn_code
                    .get(start..start + 4)
                    .is_some_and(|bytes| bytes[0] == Op::QueryOpen as u8)
            };
            if !matches!(inst.op, Op::QueryWith | Op::QueryWithout) {
                active_descriptor = None;
            }
            let valid_ecs = match inst.op {
                Op::QueryOpen => {
                    active_descriptor = Some((inst.aux, 0usize));
                    inst.aux < MAX_QUERY_CURSORS && valid_comp(inst.imm)
                }
                Op::QueryWith | Op::QueryWithout => {
                    active_descriptor.as_mut().is_some_and(|(slot, count)| {
                        *count += 1;
                        *slot == inst.aux && *count <= MAX_QUERY_FILTERS && valid_comp(inst.imm)
                    })
                }
                Op::QueryNext | Op::QueryClose => inst.aux < MAX_QUERY_CURSORS && inst.imm == 0,
                Op::QueryTest => inst.aux == 0 && valid_descriptor(),
                Op::HasComponent => inst.aux == 0 && valid_comp(inst.imm),
                Op::BuiltinCompLoadField | Op::BuiltinCompStoreField => {
                    BuiltinCompId::from_wire(inst.imm)
                        .and_then(|comp| comp.fields().get(usize::from(inst.aux)))
                        .is_some_and(|field| inst.op == Op::BuiltinCompLoadField || field.writable)
                }
                Op::SetupNewStyleSheet => {
                    installers[usize::from(fn_idx)] && inst.aux == 0 && inst.imm == 0
                }
                // aux 0: a sheet from `SetupNewStyleSheet`; aux 1: a native
                // `StyleSheet` handle, moved in.
                Op::SetupInstallStyleSheet => {
                    installers[usize::from(fn_idx)] && inst.aux <= 1 && inst.imm == 0
                }
                Op::SetupAddStyleClass => {
                    installers[usize::from(fn_idx)] && inst.aux == 0 && is_style_class(inst.imm)
                }
                Op::SetupAddSystem | Op::SetupAddTimer => {
                    view.get_system(inst.imm).is_some_and(|desc| {
                        !desc.install
                            && desc.timer == (inst.op == Op::SetupAddTimer)
                            && desc.init_param_count == inst.aux
                    })
                }
                Op::ReadModelBinding => match inst.aux {
                    0 => inst.imm < model_count,
                    1 => view
                        .get_import(inst.imm)
                        .is_some_and(|import| import.kind == ImportKind::HostModel),
                    _ => false,
                },
                Op::ReadBuiltinRes => inst.aux <= 2 && BuiltinResId::from_u16(inst.imm).is_some(),
                Op::ReadSelfEntity | Op::CmdDespawn | Op::EcsMissing => {
                    inst.aux == 0 && inst.imm == 0
                }
                Op::CmdInsertEnchant => {
                    inst.aux <= 6
                        && (mirui_schema::enchant::enchant_by_id(inst.imm)
                            .is_some_and(|desc| desc.args.len() == usize::from(inst.aux))
                            || inst.imm >= CUSTOM_ID_BASE)
                }
                Op::CmdInsertLocalComp => component_schemas
                    .get(usize::from(inst.imm))
                    .is_some_and(|schema| schema.field_count == inst.aux),
                Op::CmdEmit => view
                    .module_event(inst.imm)
                    .is_some_and(|event| event.payload_slots == inst.aux),
                Op::MotionAdvance => inst.aux == 0 && inst.imm == 0,
                Op::MotionRetire => {
                    inst.aux == 0
                        && component_schemas
                            .get(usize::from(inst.imm))
                            .and_then(|s| s.get_field(0))
                            .is_some_and(|f| f.ty_tag == ValTag::Handle as u8)
                }
                Op::CmdRemoveComp => match inst.aux {
                    0 => inst.imm < component_count,
                    1 => mirui_schema::enchant::enchant_by_id(inst.imm).is_some(),
                    _ => false,
                },
                _ => false,
            };
            if matches!(
                inst.op,
                Op::QueryOpen
                    | Op::QueryNext
                    | Op::QueryClose
                    | Op::QueryWith
                    | Op::QueryWithout
                    | Op::QueryTest
                    | Op::HasComponent
                    | Op::BuiltinCompLoadField
                    | Op::BuiltinCompStoreField
                    | Op::ReadBuiltinRes
                    | Op::ReadModelBinding
                    | Op::SetupAddSystem
                    | Op::SetupAddTimer
                    | Op::SetupNewStyleSheet
                    | Op::SetupAddStyleClass
                    | Op::SetupInstallStyleSheet
                    | Op::ReadSelfEntity
                    | Op::EcsMissing
                    | Op::CmdInsertEnchant
                    | Op::CmdInsertLocalComp
                    | Op::CmdRemoveComp
                    | Op::CmdDespawn
                    | Op::CmdEmit
                    | Op::MotionAdvance
                    | Op::MotionRetire
            ) {
                if !valid_ecs {
                    return Err(VerifyError::InvalidOpcode {
                        fn_index: fn_idx,
                        pc: pc as u32,
                        opcode: raw[0],
                    });
                }
                required_caps = required_caps.union(CapabilityMask::ECS_SYSTEMS);
            }
            match inst.op {
                Op::LocalCompStoreField | Op::LocalCompLoadField => {
                    required_caps = required_caps.union(CapabilityMask::UI_TREE);
                    if !component_schemas
                        .get(usize::from(inst.imm))
                        .is_some_and(|schema| inst.aux < schema.field_count)
                    {
                        return Err(VerifyError::InvalidLocalComponentField {
                            type_id: inst.imm,
                            field_idx: inst.aux,
                        });
                    }
                }
                Op::MotionFromTransition | Op::MotionSetMode
                    if inst.imm != 0
                        || inst.aux > 3
                        || (inst.op == Op::MotionSetMode && inst.aux == 0) =>
                {
                    return Err(VerifyError::InvalidOpcode {
                        fn_index: fn_idx,
                        pc: pc as u32,
                        opcode: raw[0],
                    });
                }
                Op::MakeTransform3D
                    if inst.imm != 0
                        || crate::val::Transform3DConstructor::from_u8(inst.aux).is_none() =>
                {
                    return Err(VerifyError::InvalidOpcode {
                        fn_index: fn_idx,
                        pc: pc as u32,
                        opcode: raw[0],
                    });
                }
                Op::ModelCommit
                    if inst.imm & !Inst::COMMIT_RESULT != 0
                        || inst.imm == Inst::COMMIT_RESULT && hdr.ret_slots == 0 =>
                {
                    return Err(VerifyError::InvalidOpcode {
                        fn_index: fn_idx,
                        pc: pc as u32,
                        opcode: raw[0],
                    });
                }
                Op::ComposeTransform3D
                | Op::MakeTransformRotate
                | Op::MakeTransformSkew
                | Op::ComposeTransform
                    if inst.imm != 0 || inst.aux != 0 =>
                {
                    return Err(VerifyError::InvalidOpcode {
                        fn_index: fn_idx,
                        pc: pc as u32,
                        opcode: raw[0],
                    });
                }
                Op::SignalGet | Op::SignalSet if inst.imm != 0 || inst.aux > 1 => {
                    return Err(VerifyError::InvalidOpcode {
                        fn_index: fn_idx,
                        pc: pc as u32,
                        opcode: raw[0],
                    });
                }
                Op::FixedMath if inst.imm != 0 || inst.aux > 8 => {
                    return Err(VerifyError::InvalidOpcode {
                        fn_index: fn_idx,
                        pc: pc as u32,
                        opcode: raw[0],
                    });
                }
                Op::CanvasDraw => {
                    if inst.imm != 0 || inst.aux > 7 {
                        return Err(VerifyError::InvalidOpcode {
                            fn_index: fn_idx,
                            pc: pc as u32,
                            opcode: raw[0],
                        });
                    }
                    required_caps = required_caps.union(CapabilityMask::UI_TREE);
                }
                Op::DocumentOp if inst.imm != 0 || DocumentOpKind::from_u8(inst.aux).is_none() => {
                    return Err(VerifyError::InvalidOpcode {
                        fn_index: fn_idx,
                        pc: pc as u32,
                        opcode: raw[0],
                    });
                }
                Op::ThemeOp => {
                    if inst.imm != 0 || inst.aux > 4 {
                        return Err(VerifyError::InvalidOpcode {
                            fn_index: fn_idx,
                            pc: pc as u32,
                            opcode: raw[0],
                        });
                    }
                    required_caps = required_caps.union(CapabilityMask::UI_TREE);
                }
                Op::ReadAnimatedSignal
                    if inst.aux >= 8
                        || (inst.imm != 0 && AnimatedKind::from_u16(inst.imm).is_none()) =>
                {
                    return Err(VerifyError::InvalidAnimationScope {
                        fn_index: fn_idx,
                        pc: pc as u32,
                    });
                }
                Op::PushAnimOverride | Op::PopAnimOverride | Op::MakeTransition => {
                    has_animation_scope |=
                        matches!(inst.op, Op::PushAnimOverride | Op::PopAnimOverride);
                    let valid = inst.imm == 0
                        && match inst.op {
                            Op::PushAnimOverride => inst.aux <= 1,
                            Op::PopAnimOverride => inst.aux == 0,
                            _ => AnimTransitionSpec {
                                kind_or_ease: inst.aux,
                                pad: 0,
                                duration_ms: 0,
                                param_raw: 0,
                            }
                            .is_valid(),
                        };
                    if !valid {
                        return Err(VerifyError::InvalidAnimationScope {
                            fn_index: fn_idx,
                            pc: pc as u32,
                        });
                    }
                }
                Op::PushConst => {
                    if inst.imm >= const_count {
                        return Err(VerifyError::ConstOutOfBounds {
                            fn_index: fn_idx,
                            index: inst.imm,
                        });
                    }
                }
                Op::LoadLocal | Op::StoreLocal => {
                    if u16::from(inst.aux) >= hdr.local_slots {
                        return Err(VerifyError::LocalOutOfBounds {
                            fn_index: fn_idx,
                            local: u16::from(inst.aux),
                        });
                    }
                }
                Op::Jump | Op::JumpIfFalse | Op::JumpIfTrue => {
                    if usize::from(inst.imm) >= inst_count {
                        return Err(VerifyError::JumpOutOfBounds {
                            fn_index: fn_idx,
                            pc: pc as u32,
                            target: inst.imm,
                        });
                    }
                }
                Op::Call => {
                    if inst.imm >= fn_count {
                        return Err(VerifyError::FunctionOutOfBounds {
                            fn_index: fn_idx,
                            target: inst.imm,
                        });
                    }
                    if inst.aux > 8 {
                        return Err(VerifyError::StackOverflow {
                            fn_index: fn_idx,
                            depth: u16::from(inst.aux),
                        });
                    }
                    if let Some(callee) = view.get_function(inst.imm)
                        && (u16::from(inst.aux) > callee.local_slots || callee.ret_slots > 1)
                    {
                        return Err(VerifyError::LocalOutOfBounds {
                            fn_index: inst.imm,
                            local: u16::from(inst.aux),
                        });
                    }
                }
                Op::CallImport => {
                    if inst.imm >= import_count {
                        return Err(VerifyError::ImportOutOfBounds {
                            fn_index: fn_idx,
                            index: inst.imm,
                        });
                    }
                    if inst.aux > 8 {
                        return Err(VerifyError::StackOverflow {
                            fn_index: fn_idx,
                            depth: u16::from(inst.aux),
                        });
                    }
                    required_caps = required_caps.union(CapabilityMask::HOST_WRITE);
                }
                Op::HostModelGetField => {
                    let imp = u16::from(inst.aux);
                    if imp >= import_count {
                        return Err(VerifyError::ImportOutOfBounds {
                            fn_index: fn_idx,
                            index: imp,
                        });
                    }
                    required_caps = required_caps.union(CapabilityMask::HOST_READ);
                }
                Op::HostModelCallMethod => {
                    let imp = u16::from(inst.aux & 0x1f);
                    if imp >= import_count {
                        return Err(VerifyError::ImportOutOfBounds {
                            fn_index: fn_idx,
                            index: imp,
                        });
                    }
                    required_caps = required_caps.union(CapabilityMask::HOST_WRITE);
                }
                Op::ModelLoadField
                | Op::ModelLoadFieldUntracked
                | Op::ModelStoreField
                | Op::ModelCommit => {
                    required_caps = required_caps.union(CapabilityMask::MODELS);
                    if inst.aux != 0xff {
                        if inst.aux >= 0x80 {
                            let local_idx = inst.aux & 0x7f;
                            if u16::from(local_idx) >= hdr.local_slots {
                                return Err(VerifyError::LocalOutOfBounds {
                                    fn_index: fn_idx,
                                    local: u16::from(local_idx),
                                });
                            }
                        } else {
                            let m_idx = usize::from(inst.aux);
                            let Some(&f_count) = model_field_counts.get(m_idx) else {
                                return Err(VerifyError::InvalidModelField {
                                    model_index: u16::from(inst.aux),
                                    field_index: inst.imm,
                                });
                            };
                            if inst.op != Op::ModelCommit && inst.imm >= f_count {
                                return Err(VerifyError::InvalidModelField {
                                    model_index: u16::from(inst.aux),
                                    field_index: inst.imm,
                                });
                            }
                        }
                    } else if model_count == 0 {
                        return Err(VerifyError::InvalidModelField {
                            model_index: 0,
                            field_index: inst.imm,
                        });
                    }
                }
                Op::FormatToScratch => {
                    if inst.imm >= fmt_count {
                        return Err(VerifyError::FormatSpecOutOfBounds {
                            fn_index: fn_idx,
                            index: inst.imm,
                        });
                    }
                    if inst.aux > 8 || fmt_max_arg[usize::from(inst.imm)] > inst.aux {
                        return Err(VerifyError::FormatSpecOutOfBounds {
                            fn_index: fn_idx,
                            index: inst.imm,
                        });
                    }
                }
                Op::ApplyProp => {
                    required_caps = required_caps.union(CapabilityMask::UI_TREE);
                    if !is_valid_prop_id(inst.imm) {
                        return Err(VerifyError::InvalidPropId {
                            fn_index: fn_idx,
                            prop_id: inst.imm,
                        });
                    }
                }
                Op::ApplyTextScratch => {
                    required_caps = required_caps.union(CapabilityMask::UI_TREE);
                }
                Op::LoadEventSlot if inst.aux != 0 => {
                    return Err(VerifyError::LocalOutOfBounds {
                        fn_index: fn_idx,
                        local: inst.imm,
                    });
                }
                Op::LoadLayoutValue | Op::LoadEventField => {
                    if inst.aux >= if inst.op == Op::LoadEventField { 13 } else { 4 } {
                        return Err(VerifyError::LocalOutOfBounds {
                            fn_index: fn_idx,
                            local: u16::from(inst.aux),
                        });
                    }
                }
                Op::LoadComposeArg => {
                    if inst.aux >= 8 {
                        return Err(VerifyError::LocalOutOfBounds {
                            fn_index: fn_idx,
                            local: u16::from(inst.aux),
                        });
                    }
                }
                Op::MountBlueprint => {
                    required_caps = required_caps.union(CapabilityMask::UI_TREE);
                    if inst.imm >= bp_count || is_style_class(inst.imm) {
                        return Err(VerifyError::BlueprintOutOfBounds {
                            fn_index: fn_idx,
                            index: inst.imm,
                        });
                    }
                    if inst.aux > 8 {
                        return Err(VerifyError::StackOverflow {
                            fn_index: fn_idx,
                            depth: u16::from(inst.aux),
                        });
                    }
                    if inst.aux > 0 && usize::from(inst.aux) + 1 > usize::from(hdr.local_slots) {
                        return Err(VerifyError::LocalOutOfBounds {
                            fn_index: fn_idx,
                            local: u16::from(inst.aux),
                        });
                    }
                }
                _ => verify_slot_op(SlotOpCtx {
                    view,
                    hdr,
                    fn_idx,
                    pc,
                    inst,
                    code: fn_code,
                    switch_table: &mut switch_table,
                })?,
            }
        }

        // Second pass: static control-flow stack-depth verification (no underflow or overflow).
        if inst_count > 0 {
            let max_allowed = hdr.max_stack.min(limits.max_stack);
            stack_heights.clear();
            stack_heights.resize(inst_count, None);
            override_depths.clear();
            override_depths.resize(inst_count, None);
            override_depths[0] = Some(0);
            cursor_masks.clear();
            cursor_masks.resize(inst_count, None);
            cursor_masks[0] = Some(0);
            worklist.clear();
            stack_heights[0] = Some(0);
            worklist.push((0, 0));

            while let Some((pc, depth)) = worklist.pop() {
                let off = pc * 4;
                let inst = Inst::from_bytes([
                    fn_code[off],
                    fn_code[off + 1],
                    fn_code[off + 2],
                    fn_code[off + 3],
                ])
                .expect("decoded in first pass");
                if inst.op == Op::CaseTarget {
                    return Err(VerifyError::InvalidOpcode {
                        fn_index: fn_idx,
                        pc: pc as u32,
                        opcode: inst.op as u8,
                    });
                }
                let (pops, pushes) = op_stack_effect(inst, view, hdr);
                if depth < pops {
                    return Err(VerifyError::StackUnderflow {
                        fn_index: fn_idx,
                        pc: pc as u32,
                    });
                }
                let next_depth = (depth - pops).saturating_add(pushes);
                if next_depth > max_allowed {
                    return Err(VerifyError::StackOverflow {
                        fn_index: fn_idx,
                        depth: next_depth,
                    });
                }
                let bad_scope = || VerifyError::InvalidAnimationScope {
                    fn_index: fn_idx,
                    pc: pc as u32,
                };
                let scope_depth = override_depths[pc].expect("reachable instruction");
                let next_scope_depth = match inst.op {
                    Op::PushAnimOverride if scope_depth < MAX_ANIM_OVERRIDE_DEPTH => {
                        scope_depth + 1
                    }
                    Op::PopAnimOverride if scope_depth > 0 => scope_depth - 1,
                    Op::PushAnimOverride | Op::PopAnimOverride => return Err(bad_scope()),
                    Op::Return | Op::ReturnVal | Op::Ret if scope_depth > 0 => {
                        return Err(bad_scope());
                    }
                    _ => scope_depth,
                };
                let invalid_cursor = || VerifyError::InvalidOpcode {
                    fn_index: fn_idx,
                    pc: pc as u32,
                    opcode: inst.op as u8,
                };
                let mask = cursor_masks[pc].expect("reachable instruction");
                let bit = 1u8.checked_shl(u32::from(inst.aux)).unwrap_or(0);
                let next_mask = match inst.op {
                    Op::QueryOpen if mask & bit == 0 => mask | bit,
                    Op::QueryClose if mask & bit != 0 => mask & !bit,
                    Op::QueryNext | Op::QueryWith | Op::QueryWithout if mask & bit != 0 => mask,
                    Op::QueryOpen
                    | Op::QueryClose
                    | Op::QueryNext
                    | Op::QueryWith
                    | Op::QueryWithout => return Err(invalid_cursor()),
                    Op::Return | Op::ReturnVal | Op::Ret if mask != 0 => {
                        return Err(invalid_cursor());
                    }
                    _ => mask,
                };
                let mut push_succ = |target: usize, d: u16| -> Result<(), VerifyError> {
                    if target >= inst_count && next_mask != 0 {
                        return Err(invalid_cursor());
                    }
                    if target >= inst_count {
                        return if next_scope_depth == 0 {
                            Ok(())
                        } else {
                            Err(bad_scope())
                        };
                    }
                    match cursor_masks[target] {
                        Some(mask) if mask != next_mask => return Err(invalid_cursor()),
                        None => cursor_masks[target] = Some(next_mask),
                        _ => {}
                    }
                    match override_depths[target] {
                        Some(depth) if depth != next_scope_depth => return Err(bad_scope()),
                        None => override_depths[target] = Some(next_scope_depth),
                        _ => {}
                    }
                    match stack_heights[target] {
                        None => {
                            stack_heights[target] = Some(d);
                            worklist.push((target, d));
                        }
                        Some(prev) if has_animation_scope && d != prev => return Err(bad_scope()),
                        Some(prev) if d > prev => {
                            // Propagate maximum reachable height so stack-leaking loops
                            // exceed max_allowed and are rejected statically.
                            stack_heights[target] = Some(d);
                            worklist.push((target, d));
                        }
                        Some(_) => {}
                    }
                    Ok(())
                };
                match inst.op {
                    Op::Return | Op::ReturnVal | Op::Ret | Op::Trap | Op::EcsMissing => {}
                    Op::Switch => {
                        for entry in 0..=usize::from(inst.imm) {
                            let at = (pc + 1 + entry) * 4;
                            let target = u16::from_le_bytes([fn_code[at + 2], fn_code[at + 3]]);
                            push_succ(usize::from(target), next_depth)?;
                        }
                    }
                    Op::Jump => {
                        push_succ(usize::from(inst.imm), next_depth)?;
                    }
                    Op::JumpIfFalse | Op::JumpIfTrue => {
                        push_succ(usize::from(inst.imm), next_depth)?;
                        push_succ(pc + 1, next_depth)?;
                    }
                    _ => {
                        push_succ(pc + 1, next_depth)?;
                    }
                }
            }
        }
    }

    // 8. Validate Blueprints (syntax, bounds, root protection, op limits, and walk DAG cycles).
    if !blueprints.is_empty() {
        let min_len = 2usize
            .checked_add(usize::from(bp_count) * 8)
            .ok_or(VerifyError::InvalidSectionTable)?;
        if blueprints.len() < min_len {
            return Err(VerifyError::InvalidSectionTable);
        }
    }
    let mut walk_edges: Vec<Vec<u16>> = Vec::with_capacity(usize::from(bp_count));
    for bp_idx in 0..bp_count {
        let iter = view
            .blueprint_stream(bp_idx)
            .ok_or(VerifyError::InvalidBlueprint)?;
        if is_style_class(bp_idx) {
            verify_style_class(view, iter, limits.max_blueprint_ops)?;
            walk_edges.push(Vec::new());
            continue;
        }
        let mut depth: usize = 0;
        let mut op_count: u16 = 0;
        let mut edges = Vec::new();
        let mut iter = iter;
        let mut ended = false;
        while let Some(item) = iter.next() {
            let op = item?;
            op_count = op_count.saturating_add(1);
            if op_count > limits.max_blueprint_ops {
                return Err(VerifyError::LimitExceeded("blueprint ops"));
            }
            match op {
                BlueprintOp::StyleClass { .. } => {
                    return Err(VerifyError::InvalidBlueprint);
                }
                BlueprintOp::SetClassField { field, const_idx } => {
                    if depth == 0 || !is_class_field(field) || const_idx >= const_count {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::SetStyleExplicit { .. } => {
                    if depth == 0 {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::SetTextEditingCapacity {
                    capacity,
                    preedit_capacity,
                } => {
                    if depth == 0 {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    if [capacity, preedit_capacity]
                        .iter()
                        .any(|value| *value != u16::MAX && *value > limits.max_text_capacity)
                    {
                        return Err(VerifyError::LimitExceeded("text capacity"));
                    }
                }
                BlueprintOp::BindTextEditing { fn_idx } => {
                    if depth == 0
                        || (fn_idx != u16::MAX
                            && view
                                .get_function(fn_idx)
                                .is_none_or(|function| function.param_slots != 0))
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::SpawnWidget { .. } => {
                    depth = depth.saturating_add(1);
                    // Blueprint runtime parent_stack has 32 slots (slot 0 = host parent).
                    if depth >= 32 {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::SpawnNative { fn_idx } => {
                    if !view.get_function(fn_idx).is_some_and(|function| {
                        function.param_slots == 1 && function.ret_slots == 1
                    }) {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    depth = depth.saturating_add(1);
                    if depth >= 32 {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::SetNativeProp { fn_idx } => {
                    if depth == 0
                        || !view.get_function(fn_idx).is_some_and(|function| {
                            function.param_slots == 1 && function.ret_slots == 0
                        })
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::BindNativeProp { fn_idx, .. } => {
                    if depth == 0
                        || !view.get_function(fn_idx).is_some_and(|function| {
                            function.param_slots == 2 && function.ret_slots == 0
                        })
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::BindStatefulProp {
                    fn_idx,
                    state_slots,
                    ..
                } => {
                    let n = u16::from(state_slots);
                    if depth == 0
                        || !(1..=MAX_BIND_STATE_SLOTS).contains(&state_slots)
                        || !view.get_function(fn_idx).is_some_and(|function| {
                            function.param_slots == 2 + n && function.ret_slots == n
                        })
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::PopWidget => {
                    depth = depth.checked_sub(1).ok_or(VerifyError::InvalidBlueprint)?;
                }
                BlueprintOp::MountBranch {
                    select_fn,
                    first_bp,
                    count,
                }
                | BlueprintOp::BindBranches {
                    select_fn,
                    first_bp,
                    count,
                }
                | BlueprintOp::RebuildBranch {
                    select_fn,
                    first_bp,
                    count,
                } => {
                    let selects = view.get_function(select_fn).is_some_and(|function| {
                        function.param_slots == 0 && function.ret_slots == 1
                    });
                    let end = first_bp.checked_add(u16::from(count));
                    if !selects || count == 0 || end.is_none_or(|end| end > bp_count) {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    for bp in first_bp..first_bp + u16::from(count) {
                        if is_style_class(bp) {
                            return Err(VerifyError::InvalidBlueprint);
                        }
                        edges.push(bp);
                    }
                }
                BlueprintOp::BindBranchVisibility { fn_idx } => {
                    if depth == 0
                        || !view
                            .get_function(fn_idx)
                            .is_some_and(|function| function.param_slots == 0)
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::MountLocalCompose {
                    name_idx,
                    arg_count,
                    arg_fns,
                } => {
                    let count = usize::from(arg_count);
                    let target_fn = view
                        .get_str(name_idx)
                        .and_then(|name| view.find_function(name));
                    if count > 4
                        || !target_fn
                            .and_then(|index| view.get_function(index))
                            .is_some_and(|function| {
                                function.flags.0 & FunctionFlags::COMPOSE.0 != 0
                                    && usize::from(function.param_slots) == count + 1
                            })
                        || arg_fns[..count].iter().any(|&index| {
                            !view
                                .get_function(index)
                                .is_some_and(|function| function.param_slots == 0)
                        })
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    if let Some(fn_idx) = target_fn {
                        let fn_count = view.function_count();
                        let mut worklist = Vec::new();
                        let mut visited = Vec::new();
                        worklist.push(fn_idx);
                        visited.push(fn_idx);
                        while let Some(cur_fn) = worklist.pop() {
                            if let Some(callee) = view.get_function(cur_fn)
                                && let Some(code) = view.function_code(callee)
                            {
                                for raw in code.chunks_exact(4) {
                                    let Some(inst) =
                                        Inst::from_bytes([raw[0], raw[1], raw[2], raw[3]])
                                    else {
                                        continue;
                                    };
                                    if inst.op == Op::MountBlueprint
                                        && inst.imm < bp_count
                                        && !edges.contains(&inst.imm)
                                    {
                                        edges.push(inst.imm);
                                    } else if inst.op == Op::Call
                                        && inst.imm < fn_count
                                        && !visited.contains(&inst.imm)
                                    {
                                        visited.push(inst.imm);
                                        worklist.push(inst.imm);
                                    }
                                }
                            }
                        }
                    }
                }
                BlueprintOp::BindAnimatedSignal {
                    arg_idx,
                    transition_fn,
                    value_fn,
                    kind,
                } => {
                    // A typed form names the slots each function returns.
                    let rets = match kind {
                        0 => None,
                        _ => match AnimatedKind::from_u8(kind) {
                            Some(kind) => Some((AnimatedKind::TRANSITION_SLOTS, kind.slots())),
                            None => return Err(VerifyError::InvalidBlueprint),
                        },
                    };
                    let returns = |idx: u16, slots: Option<u16>| {
                        view.get_function(idx).is_some_and(|function| {
                            function.param_slots == 0
                                && function.flags.0 & FunctionFlags::EFFECT.0 != 0
                                && slots.is_none_or(|slots| function.ret_slots == slots)
                        })
                    };
                    if depth != 1
                        || arg_idx >= 8
                        || !returns(transition_fn, rets.map(|r| r.0))
                        || !returns(value_fn, rets.map(|r| r.1))
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::SetAnimSlot {
                    slot,
                    kind_or_ease,
                    duration_ms,
                    param_raw,
                    ..
                } => {
                    let spec = AnimTransitionSpec {
                        kind_or_ease,
                        pad: 0,
                        duration_ms,
                        param_raw,
                    };
                    if depth == 0 || AnimSlot::from_u8(slot).is_none() || !spec.is_valid() {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::SetAnimSlotDynamic { slot, fn_idx, .. } => {
                    if depth == 0
                        || AnimSlot::from_u8(slot).is_none()
                        || !view
                            .get_function(fn_idx)
                            .is_some_and(|function| function.param_slots == 0)
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::SetConstProp { prop_id, const_idx } => {
                    if depth == 0 || !is_valid_prop_id(prop_id) || const_idx >= const_count {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::SetStaticText { str_idx, capacity } => {
                    if depth == 0 {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    if capacity > limits.max_text_capacity {
                        return Err(VerifyError::LimitExceeded("text capacity"));
                    }
                    if view.get_str(str_idx).is_none() {
                        return Err(VerifyError::InvalidUtf8 {
                            string_index: str_idx,
                        });
                    }
                }
                BlueprintOp::SetNamedId { str_idx } | BlueprintOp::SetLocalizedText { str_idx } => {
                    if depth == 0 {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    if view.get_str(str_idx).is_none() {
                        return Err(VerifyError::InvalidUtf8 {
                            string_index: str_idx,
                        });
                    }
                }
                BlueprintOp::SetPaddingPx { .. }
                | BlueprintOp::SetPaddingHvPx { .. }
                | BlueprintOp::SetGapPx { .. }
                | BlueprintOp::SetGrow { .. } => {
                    if depth == 0 {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::BindReactiveProp { prop_id, fn_idx } => {
                    if depth == 0 || !is_valid_prop_id(prop_id) || fn_idx >= fn_count {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::BindReactiveText { fn_idx, capacity } => {
                    if depth == 0 || fn_idx >= fn_count {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    if capacity > limits.max_text_capacity {
                        return Err(VerifyError::LimitExceeded("text capacity"));
                    }
                }
                BlueprintOp::BindEvent {
                    fn_idx,
                    captures: Some(captures),
                    event_id,
                } => {
                    if !bind_event_id_ok(&view, event_id) {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    let arity_is_zero = |idx| {
                        view.get_function(idx)
                            .is_some_and(|function| function.param_slots == 0)
                    };
                    // A handler with a capture record takes the record's
                    // slots, which its function returns.
                    let slots = u16::from(captures.record_slots);
                    let record_ok = slots == 0
                        || view
                            .get_function(captures.record_fn)
                            .is_some_and(|function| {
                                function.param_slots == 0 && function.ret_slots == slots
                            });
                    let handler_ok = view
                        .get_function(fn_idx)
                        .is_some_and(|function| function.param_slots == slots);
                    if depth == 0
                        || !handler_ok
                        || !record_ok
                        || captures
                            .functions()
                            .iter()
                            .chain(captures.options())
                            .any(|&idx| !arity_is_zero(idx))
                        || (!captures.options().is_empty()
                            && !(ModuleEventSchema::NATIVE_BIND_BASE..ModuleEventSchema::BIND_BASE)
                                .contains(&event_id))
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::BindEvent {
                    fn_idx,
                    captures: None,
                    event_id,
                } if !bind_event_id_ok(&view, event_id) => {
                    let _ = fn_idx;
                    return Err(VerifyError::InvalidBlueprint);
                }
                BlueprintOp::BindEvent {
                    fn_idx,
                    captures: None,
                    ..
                }
                | BlueprintOp::BindCreateCell { fn_idx } => {
                    if depth == 0 || fn_idx >= fn_count {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::BindResponsiveProp {
                    fn_idx,
                    dep_count,
                    dep_axes,
                    dep_named_strs,
                    ..
                }
                | BlueprintOp::BindNativeLayoutProp {
                    fn_idx,
                    dep_count,
                    dep_axes,
                    dep_named_strs,
                    ..
                } => {
                    let prop_id = match op {
                        BlueprintOp::BindResponsiveProp { prop_id, .. } => Some(prop_id),
                        _ => None,
                    };
                    if depth == 0
                        || prop_id.is_some_and(|p| !is_valid_prop_id(p))
                        || fn_idx >= fn_count
                        || dep_count == 0
                        || dep_count > 4
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    for i in 0..usize::from(dep_count) {
                        if dep_axes[i] > 1 {
                            return Err(VerifyError::InvalidBlueprint);
                        }
                        let named = dep_named_strs[i];
                        if named != u16::MAX && view.get_str(named).is_none() {
                            return Err(VerifyError::InvalidUtf8 {
                                string_index: named,
                            });
                        }
                    }
                }
                BlueprintOp::MountHostCompose {
                    import_idx,
                    arg_count,
                    arg_fns,
                } => {
                    let Some(imp) = view.get_import(import_idx) else {
                        return Err(VerifyError::InvalidBlueprint);
                    };
                    if !matches!(
                        imp.kind,
                        ImportKind::HostCompose | ImportKind::ModuleCompose
                    ) || arg_count > 4
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    for &fn_idx in arg_fns.iter().take(usize::from(arg_count)) {
                        if fn_idx >= fn_count {
                            return Err(VerifyError::InvalidBlueprint);
                        }
                    }
                }
                // A walk may stand at the root of a blueprint mounted in
                // place, as a branch may; a `$` one is checked at mount.
                BlueprintOp::BindReactiveWalk {
                    count_fn_idx,
                    item_bp_idx,
                    var_arg_idx,
                }
                | BlueprintOp::MountWalk {
                    count_fn_idx,
                    item_bp_idx,
                    var_arg_idx,
                } => {
                    if count_fn_idx >= fn_count
                        || item_bp_idx >= bp_count
                        || is_style_class(item_bp_idx)
                        || var_arg_idx >= 8
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    edges.push(item_bp_idx);
                }
                BlueprintOp::BindListWalk {
                    owner_fn_idx,
                    item_bp_idx,
                    var_arg_idx,
                    ..
                } => {
                    if depth == 0
                        || owner_fn_idx >= fn_count
                        || item_bp_idx >= bp_count
                        || is_style_class(item_bp_idx)
                        || var_arg_idx >= 8
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    edges.push(item_bp_idx);
                }
                BlueprintOp::AttachEnchant {
                    enchant_id,
                    arg_count,
                    const_args,
                } => {
                    verify_enchant(depth, enchant_id, arg_count)?;
                    if const_args[..usize::from(arg_count)]
                        .iter()
                        .any(|&idx| idx >= view.const_count())
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    if enchant_id == mirui_schema::enchant::EnchantId::OffscreenRender as u16
                        && view
                            .get_const(const_args[0])
                            .and_then(|val| val.as_fixed().ok())
                            .is_none_or(|scale| scale <= mirui::types::Fixed::ZERO)
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::AttachEnchantDynamic {
                    enchant_id,
                    arg_count,
                    arg_fns,
                } => {
                    verify_enchant(depth, enchant_id, arg_count)?;
                    if arg_fns[..usize::from(arg_count)].iter().any(|&idx| {
                        !view
                            .get_function(idx)
                            .is_some_and(|fun| fun.param_slots == 0)
                    }) {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::AttachLocalComponent {
                    type_id,
                    init_fn_idx,
                } => {
                    if depth == 0
                        || type_id >= component_count
                        || (init_fn_idx == u16::MAX
                            && component_schemas[usize::from(type_id)].has_motion())
                        || (init_fn_idx != u16::MAX
                            && !view
                                .get_function(init_fn_idx)
                                .is_some_and(|fun| fun.param_slots == 1))
                    {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::SetPresence { spec, .. } => {
                    if depth == 0 || !spec.is_valid() {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                }
                BlueprintOp::End => {
                    if depth != 0 || iter.pos != iter.bytes.len() {
                        return Err(VerifyError::InvalidBlueprint);
                    }
                    ended = true;
                    break;
                }
            }
        }
        if !ended {
            return Err(VerifyError::InvalidBlueprint);
        }
        walk_edges.push(edges);
    }

    // 9. Reject cyclic reactive walks across blueprints (3-color iterative DFS).
    if !walk_edges.is_empty() {
        // 0 = unvisited, 1 = visiting (on stack), 2 = finished
        let mut color: Vec<u8> = alloc::vec![0; walk_edges.len()];
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for start in 0..walk_edges.len() {
            if color[start] != 0 {
                continue;
            }
            color[start] = 1;
            stack.push((start, 0));
            while let Some((node, edge_pos)) = stack.last_mut() {
                let node_idx = *node;
                if *edge_pos < walk_edges[node_idx].len() {
                    let next = usize::from(walk_edges[node_idx][*edge_pos]);
                    *edge_pos += 1;
                    match color[next] {
                        0 => {
                            color[next] = 1;
                            stack.push((next, 0));
                        }
                        1 => {
                            return Err(VerifyError::BlueprintCycle { index: next as u16 });
                        }
                        _ => {}
                    }
                } else {
                    color[node_idx] = 2;
                    stack.pop();
                }
            }
        }
    }

    // 10. Enforce declared capabilities and host capability policy against derived requirements.
    if !capabilities.allows(required_caps) {
        return Err(VerifyError::CapabilityDenied {
            required: required_caps.0,
            allowed: capabilities.0,
        });
    }
    if !limits.allowed_capabilities.allows(required_caps) {
        return Err(VerifyError::CapabilityDenied {
            required: required_caps.0,
            allowed: limits.allowed_capabilities.0,
        });
    }

    Ok(view)
}

/// Builder that serializes a complete `MRVM` binary payload (and optionally wraps it
/// in a `mirx` container with `ChunkType::MODULE`).
pub struct ModuleBuilder {
    capabilities: CapabilityMask,
    module_name_str_idx: u16,
    strings: Vec<String>,
    consts: Vec<Val>,
    const_blobs: Vec<u8>,
    models: Vec<ModelSchema>,
    components: Vec<(u16, Vec<ComponentFieldSchema>)>,
    systems: Vec<SystemDesc>,
    functions: Vec<(FunctionHeader, Vec<Inst>)>,
    imports: Vec<ImportEntry>,
    exports: Vec<ExportEntry>,
    format_specs: Vec<Vec<FormatPart>>,
    blueprints: Vec<Vec<BlueprintOp>>,
    bundle_assets: Vec<BundleAssetEntry>,
    const_data: Vec<Val>,
    native_imports: Vec<NativeImport>,
    native_deps: Vec<NativeDep>,
    model_persist: Vec<ModelPersistSchema>,
    model_watch: Vec<ModelWatchSchema>,
    module_events: Vec<ModuleEventSchema>,
    views: Vec<ViewSchema>,
}

impl Default for ModuleBuilder {
    fn default() -> Self {
        Self {
            capabilities: CapabilityMask::default(),
            module_name_str_idx: u16::MAX,
            strings: Vec::new(),
            consts: Vec::new(),
            const_blobs: Vec::new(),
            models: Vec::new(),
            components: Vec::new(),
            systems: Vec::new(),
            functions: Vec::new(),
            imports: Vec::new(),
            exports: Vec::new(),
            format_specs: Vec::new(),
            blueprints: Vec::new(),
            bundle_assets: Vec::new(),
            const_data: Vec::new(),
            native_imports: Vec::new(),
            native_deps: Vec::new(),
            model_persist: Vec::new(),
            model_watch: Vec::new(),
            module_events: Vec::new(),
            views: Vec::new(),
        }
    }
}

impl ModuleBuilder {
    pub fn new() -> Self {
        Self {
            capabilities: CapabilityMask::UI_TREE.union(CapabilityMask::MODELS),
            ..Self::default()
        }
    }

    pub fn with_module_name(mut self, name: &str) -> Self {
        self.set_module_name(name);
        self
    }

    pub fn set_module_name(&mut self, name: &str) {
        if name.is_empty() {
            self.module_name_str_idx = u16::MAX;
        } else {
            self.module_name_str_idx = self.add_str(name);
        }
    }

    pub fn with_capabilities(mut self, capabilities: CapabilityMask) -> Self {
        self.capabilities = capabilities;
        self
    }

    pub fn set_capabilities(&mut self, capabilities: CapabilityMask) {
        self.capabilities = capabilities;
    }

    pub fn capabilities(&self) -> CapabilityMask {
        self.capabilities
    }

    pub fn add_str(&mut self, value: &str) -> u16 {
        if let Some(idx) = self.strings.iter().position(|s| s == value) {
            return idx as u16;
        }
        let idx = self.strings.len() as u16;
        self.strings.push(String::from(value));
        idx
    }

    pub fn add_const(&mut self, val: Val) -> u16 {
        if let Some(idx) = self.consts.iter().position(|v| *v == val) {
            return idx as u16;
        }
        let idx = self.consts.len() as u16;
        self.consts.push(val);
        idx
    }

    pub fn add_const_blob(&mut self, blob: [u8; 72]) -> Val {
        if let Some(idx) = self
            .const_blobs
            .chunks_exact(72)
            .position(|item| item == blob)
        {
            return Val::const_blob(idx as u16);
        }
        let idx = u16::try_from(self.const_blobs.len() / 72).expect("constant blob pool full");
        assert!(idx < u16::MAX, "constant blob pool full");
        self.const_blobs.extend_from_slice(&blob);
        Val::const_blob(idx)
    }

    /// Register a component schema and return its module-local type ID.
    pub fn add_component(&mut self, name: &str, fields: Vec<ComponentFieldSchema>) -> u16 {
        let index = u16::try_from(self.components.len()).expect("component type index");
        let name = self.add_str(name);
        self.components.push((name, fields));
        index
    }

    fn encode_components(&self) -> Vec<u8> {
        let mut data = Vec::new();
        let count = u16::try_from(self.components.len()).expect("component type count");
        data.extend_from_slice(&count.to_le_bytes());
        for (name, fields) in &self.components {
            data.extend_from_slice(&name.to_le_bytes());
            data.push(u8::try_from(fields.len()).expect("component field count"));
            data.push(0);
            for field in fields {
                data.extend_from_slice(&field.name_str_idx.to_le_bytes());
                data.extend_from_slice(&[field.ty_tag, field.enum_hash]);
                data.extend_from_slice(&field.default_val.to_le_bytes());
            }
        }
        data
    }

    pub fn add_model(&mut self, name: &str, exported: bool, fields: &[(&str, u16, Val)]) -> u16 {
        let name_str_idx = self.add_str(name);
        let fields = fields
            .iter()
            .map(|(fname, flags, default_val)| ModelFieldSchema {
                name_str_idx: self.add_str(fname),
                flags: *flags,
                default_val: *default_val,
            })
            .collect();
        let idx = self.models.len() as u16;
        self.models.push(ModelSchema {
            name_str_idx,
            exported,
            init_fn: ModelSchema::NO_INIT,
            fields,
            children: Vec::new(),
        });
        idx
    }

    /// Persist model `schema.model` under its key; see [`ModelPersistSchema`].
    pub fn add_model_persist(&mut self, schema: ModelPersistSchema) {
        self.model_persist.push(schema);
    }

    /// Publish the named revisions of `schema.model`; see [`ModelWatchSchema`].
    pub fn add_model_watch(&mut self, schema: ModelWatchSchema) {
        self.model_watch.push(schema);
    }

    /// Declare an event type; returns its index (`BindEvent` id
    /// [`ModuleEventSchema::BIND_BASE`] + index).
    pub fn add_module_event(&mut self, schema: ModuleEventSchema) -> u16 {
        self.module_events.push(schema);
        self.module_events.len() as u16 - 1
    }

    /// Declare a view; see [`ViewSchema`].
    pub fn add_view(&mut self, schema: ViewSchema) {
        self.views.push(schema);
    }

    fn encode_views(&self) -> Vec<u8> {
        if self.views.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        out.extend_from_slice(&(self.views.len() as u16).to_le_bytes());
        for view in &self.views {
            out.extend_from_slice(&view.name_str_idx.to_le_bytes());
            out.extend_from_slice(&view.component.to_le_bytes());
            out.extend_from_slice(&view.fn_idx.to_le_bytes());
            out.push(view.priority);
            out.push(view.invalidation);
            out.extend_from_slice(&(view.query_deps.len() as u16).to_le_bytes());
            out.extend_from_slice(&(view.watches.len() as u16).to_le_bytes());
            for &dep in &view.query_deps {
                out.extend_from_slice(&dep.to_le_bytes());
            }
            for watch in &view.watches {
                out.push(watch.flags);
                out.push(0);
                out.extend_from_slice(&watch.source.to_le_bytes());
                out.extend_from_slice(&watch.model.to_le_bytes());
                out.extend_from_slice(&watch.field.to_le_bytes());
            }
        }
        out
    }

    fn encode_module_events(&self) -> Vec<u8> {
        if self.module_events.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        out.extend_from_slice(&(self.module_events.len() as u16).to_le_bytes());
        for event in &self.module_events {
            out.extend_from_slice(&event.name_str_idx.to_le_bytes());
            out.push(event.route as u8);
            out.push(event.payload_slots);
        }
        out
    }

    fn encode_model_watch(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.model_watch.len() as u16).to_le_bytes());
        for model in &self.model_watch {
            out.extend_from_slice(&model.model.to_le_bytes());
            out.extend_from_slice(&model.predicate.to_le_bytes());
            out.extend_from_slice(&(model.revisions.len() as u16).to_le_bytes());
            out.extend_from_slice(&(model.methods.len() as u16).to_le_bytes());
            for field in &model.revisions {
                out.extend_from_slice(&field.to_le_bytes());
            }
            for method in &model.methods {
                out.extend_from_slice(&method.function.to_le_bytes());
                out.extend_from_slice(&u16::from(method.result).to_le_bytes());
            }
        }
        out
    }

    fn encode_model_persist(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.model_persist.len() as u16).to_le_bytes());
        for model in &self.model_persist {
            out.extend_from_slice(&model.model.to_le_bytes());
            out.extend_from_slice(&model.key_str_idx.to_le_bytes());
            out.extend_from_slice(&u16::from(model.root).to_le_bytes());
            out.extend_from_slice(&(model.fields.len() as u16).to_le_bytes());
            for field in &model.fields {
                out.extend_from_slice(&field.name_str_idx.to_le_bytes());
                out.extend_from_slice(&field.slot.to_le_bytes());
                out.push(field.form as u8);
                out.push(u8::try_from(field.ty.len()).expect("persisted type code length"));
                out.extend_from_slice(&field.ty);
            }
        }
        out
    }

    /// Run `fn_idx` (no parameters, no results) on every new instance of
    /// model `model_idx` to write its initial fields.
    pub fn set_model_init(&mut self, model_idx: u16, fn_idx: u16) {
        self.models[usize::from(model_idx)].init_fn = fn_idx;
    }

    /// Declare the models `model_idx` owns; see [`ModelSchema::children`].
    pub fn set_model_children(&mut self, model_idx: u16, children: Vec<u16>) {
        self.models[usize::from(model_idx)].children = children;
    }

    /// Add a function whose parameters and locals are one slot each and
    /// which returns one slot.
    pub fn add_function(
        &mut self,
        name: &str,
        flags: FunctionFlags,
        arity: u8,
        locals: u8,
        max_stack: u8,
        code: Vec<Inst>,
    ) -> u16 {
        self.add_function_slots(
            name,
            flags,
            FunctionSlots {
                param_slots: u16::from(arity),
                ret_slots: 1,
                local_slots: u16::from(locals),
                max_stack: u16::from(max_stack),
            },
            code,
        )
    }

    /// Add a function with explicit slot widths.
    pub fn add_function_slots(
        &mut self,
        name: &str,
        flags: FunctionFlags,
        slots: FunctionSlots,
        code: Vec<Inst>,
    ) -> u16 {
        let name_str_idx = self.add_str(name);
        let idx = self.functions.len() as u16;
        self.functions.push((
            FunctionHeader {
                name_str_idx,
                flags,
                param_slots: slots.param_slots,
                ret_slots: slots.ret_slots,
                local_slots: slots.local_slots,
                max_stack: slots.max_stack,
                code_offset: 0,
                code_len: (code.len() * 4) as u32,
            },
            code,
        ));
        idx
    }

    /// Append slots to the constant data section; returns their slot offset.
    pub fn add_const_data(&mut self, slots: &[Val]) -> u16 {
        let offset = self.const_data.len() as u16;
        self.const_data.extend_from_slice(slots);
        offset
    }

    /// Declare a dependency on a native API description; returns the
    /// dependency index for [`Self::add_native_import`]. Declaring the same
    /// namespace again returns the existing index.
    pub fn add_native_dependency(
        &mut self,
        namespace: &str,
        version: u32,
        fingerprint: u64,
    ) -> u16 {
        let namespace_str_idx = self.add_str(namespace);
        if let Some(pos) = self
            .native_deps
            .iter()
            .position(|dep| dep.namespace_str_idx == namespace_str_idx)
        {
            return pos as u16;
        }
        self.native_deps.push(NativeDep {
            namespace_str_idx,
            version,
            fingerprint,
        });
        (self.native_deps.len() - 1) as u16
    }

    /// Declare the native callable `local_id` of `dependency`; returns the
    /// operand of `Op::NativeCall`.
    pub fn add_native_import(
        &mut self,
        dependency: u16,
        local_id: u16,
        param_slots: u16,
        ret_slots: u16,
    ) -> u16 {
        let idx = self.native_imports.len() as u16;
        self.native_imports.push(NativeImport {
            dependency,
            local_id,
            param_slots,
            ret_slots,
        });
        idx
    }

    pub fn add_import(
        &mut self,
        kind: ImportKind,
        namespace: &str,
        name: &str,
        sig_hash: u64,
    ) -> u16 {
        let namespace_str_idx = self.add_str(namespace);
        let name_str_idx = self.add_str(name);
        let idx = self.imports.len() as u16;
        self.imports.push(ImportEntry {
            kind,
            namespace_str_idx,
            name_str_idx,
            sig_hash,
        });
        idx
    }

    pub fn add_export(&mut self, kind: ExportKind, name: &str, target_idx: u16, sig_hash: u64) {
        let name_str_idx = self.add_str(name);
        self.exports.push(ExportEntry {
            kind,
            name_str_idx,
            target_idx,
            sig_hash,
        });
    }

    pub fn add_format_spec(&mut self, parts: Vec<FormatPart>) -> u16 {
        let idx = self.format_specs.len() as u16;
        self.format_specs.push(parts);
        idx
    }

    /// The index the next [`Self::add_blueprint`] returns.
    pub fn next_blueprint(&self) -> u16 {
        self.blueprints.len() as u16
    }

    pub fn add_blueprint(&mut self, ops: Vec<BlueprintOp>) -> u16 {
        let idx = self.blueprints.len() as u16;
        self.blueprints.push(ops);
        idx
    }

    pub fn add_bundle_asset(
        &mut self,
        kind: BundleAssetKind,
        name: &str,
        mirx_chunk_index: u16,
        size_hint: u16,
    ) -> u16 {
        let name_str_idx = self.add_str(name);
        let idx = self.bundle_assets.len() as u16;
        self.bundle_assets.push(BundleAssetEntry {
            kind,
            name_str_idx,
            mirx_chunk_index,
            size_hint,
        });
        idx
    }

    pub fn add_system(&mut self, name: &str, mut desc: SystemDesc, signature: u64) -> u16 {
        desc.name_str_idx = self.add_str(name);
        let idx = self.systems.len() as u16;
        if desc.exported {
            let kind = desc.export_kind();
            self.add_export(kind, name, idx, signature);
        }
        self.systems.push(desc);
        self.capabilities = self.capabilities.union(CapabilityMask::ECS_SYSTEMS);
        idx
    }

    pub fn encode(&self) -> Vec<u8> {
        let strings_sec = self.encode_strings();
        let const_sec = self.encode_consts();
        let models_sec = self.encode_models();
        let (funcs_sec, code_sec) = self.encode_functions_and_code();
        let imports_sec = self.encode_imports();
        let exports_sec = self.encode_exports();
        let fmt_sec = self.encode_format_specs();
        let bp_sec = self.encode_blueprints();
        let assets_sec = self.encode_bundle_assets();
        let components_sec = self.encode_components();
        let mut const_data_sec = Vec::with_capacity(self.const_data.len() * 8);
        for val in &self.const_data {
            const_data_sec.extend_from_slice(&val.to_le_bytes());
        }
        let mut native_sec = Vec::with_capacity(self.native_imports.len() * NATIVE_IMPORT_LEN);
        for import in &self.native_imports {
            native_sec.extend_from_slice(&import.dependency.to_le_bytes());
            native_sec.extend_from_slice(&import.local_id.to_le_bytes());
            native_sec.extend_from_slice(&import.param_slots.to_le_bytes());
            native_sec.extend_from_slice(&import.ret_slots.to_le_bytes());
        }
        let mut deps_sec = Vec::with_capacity(self.native_deps.len() * NATIVE_DEP_LEN);
        for dep in &self.native_deps {
            deps_sec.extend_from_slice(&dep.namespace_str_idx.to_le_bytes());
            deps_sec.extend_from_slice(&0u16.to_le_bytes());
            deps_sec.extend_from_slice(&dep.version.to_le_bytes());
            deps_sec.extend_from_slice(&dep.fingerprint.to_le_bytes());
        }
        let mut systems_sec = Vec::with_capacity(2 + self.systems.len() * SystemDesc::LEN);
        systems_sec.extend_from_slice(&(self.systems.len() as u16).to_le_bytes());
        for desc in &self.systems {
            desc.encode(&mut systems_sec);
        }

        let sections = [
            (SectionKind::Strings, strings_sec.as_slice()),
            (SectionKind::ConstPool, &const_sec),
            (SectionKind::Models, &models_sec),
            (SectionKind::Functions, &funcs_sec),
            (SectionKind::Code, &code_sec),
            (SectionKind::Imports, &imports_sec),
            (SectionKind::Exports, &exports_sec),
            (SectionKind::FormatSpecs, &fmt_sec),
            (SectionKind::Blueprints, &bp_sec),
            (SectionKind::BundleAssets, &assets_sec),
            (SectionKind::Components, &components_sec),
            (SectionKind::Systems, &systems_sec),
            (SectionKind::ConstBlobs, &self.const_blobs),
            (SectionKind::ConstData, &const_data_sec),
            (SectionKind::NativeImports, &native_sec),
            (SectionKind::NativeDeps, &deps_sec),
            (SectionKind::ModelPersist, &self.encode_model_persist()),
            (SectionKind::ModelWatch, &self.encode_model_watch()),
            (SectionKind::ModuleEvents, &self.encode_module_events()),
            (SectionKind::Views, &self.encode_views()),
        ];

        let dir_end = MRVM_HEADER_LEN + sections.len() * SECTION_ENTRY_LEN;
        let mut out = Vec::new();
        out.extend_from_slice(&MODULE_MAGIC);
        out.extend_from_slice(&MODULE_FORMAT_MAJOR.to_le_bytes());
        out.extend_from_slice(&MRVM_FORMAT_MINOR.to_le_bytes());
        out.extend_from_slice(&schema_abi_fingerprint().to_le_bytes());
        out.extend_from_slice(&self.capabilities.0.to_le_bytes());
        out.extend_from_slice(&(sections.len() as u16).to_le_bytes());
        out.extend_from_slice(&self.module_name_str_idx.to_le_bytes());

        let mut cursor = dir_end;
        for (kind, data) in &sections {
            // 4-byte align each section offset
            let aligned = (cursor + 3) & !3;
            out.extend_from_slice(&(*kind as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&(aligned as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cursor = aligned + data.len();
        }

        for (_, data) in &sections {
            while out.len() % 4 != 0 {
                out.push(0);
            }
            out.extend_from_slice(data);
        }
        let crc = crc32_ieee(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }

    /// Encode this module into a complete `.mirx` file containing a primary `ChunkType::MODULE`.
    pub fn encode_mirx(&self) -> Result<Vec<u8>, mirx::document::EncodeError> {
        let mut doc = mirx::Document::new();
        let id = doc
            .push_module(self.encode())
            .expect("ModuleBuilder produces valid MRVM header");
        doc.set_primary(id).expect("primary MODULE chunk");
        doc.encode(&mirx::document::EncodeOptions::default())
    }

    fn encode_strings(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.strings.len() as u16).to_le_bytes());
        let mut data = Vec::new();
        for s in &self.strings {
            let off = data.len() as u32;
            let len = s.len() as u16;
            out.extend_from_slice(&off.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
            data.extend_from_slice(s.as_bytes());
        }
        out.extend_from_slice(&data);
        out
    }

    fn encode_consts(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.consts.len() * 8);
        for val in &self.consts {
            out.extend_from_slice(&val.to_le_bytes());
        }
        out
    }

    fn encode_models(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.models.len() as u16).to_le_bytes());
        for model in &self.models {
            out.extend_from_slice(&model.name_str_idx.to_le_bytes());
            out.extend_from_slice(&(u16::from(model.exported)).to_le_bytes());
            out.extend_from_slice(&(model.fields.len() as u16).to_le_bytes());
            out.extend_from_slice(&model.init_fn.to_le_bytes());
            for field in &model.fields {
                out.extend_from_slice(&field.name_str_idx.to_le_bytes());
                out.extend_from_slice(&field.flags.to_le_bytes());
                out.extend_from_slice(&field.default_val.to_le_bytes());
            }
            out.extend_from_slice(&(model.children.len() as u16).to_le_bytes());
            for child in &model.children {
                out.extend_from_slice(&child.to_le_bytes());
            }
        }
        out
    }

    fn encode_functions_and_code(&self) -> (Vec<u8>, Vec<u8>) {
        let mut funcs = Vec::with_capacity(self.functions.len() * FUNCTION_HEADER_LEN);
        let mut code = Vec::new();
        for (hdr, insts) in &self.functions {
            let offset = code.len() as u32;
            let len = (insts.len() * 4) as u32;
            funcs.extend_from_slice(&hdr.name_str_idx.to_le_bytes());
            funcs.extend_from_slice(&hdr.flags.0.to_le_bytes());
            funcs.extend_from_slice(&hdr.param_slots.to_le_bytes());
            funcs.extend_from_slice(&hdr.ret_slots.to_le_bytes());
            funcs.extend_from_slice(&hdr.local_slots.to_le_bytes());
            funcs.extend_from_slice(&hdr.max_stack.to_le_bytes());
            funcs.extend_from_slice(&offset.to_le_bytes());
            funcs.extend_from_slice(&len.to_le_bytes());
            for inst in insts {
                code.extend_from_slice(&inst.to_bytes());
            }
        }
        (funcs, code)
    }

    fn encode_imports(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.imports.len() * 16);
        for imp in &self.imports {
            out.push(imp.kind as u8);
            out.push(0);
            out.extend_from_slice(&imp.namespace_str_idx.to_le_bytes());
            out.extend_from_slice(&imp.name_str_idx.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&imp.sig_hash.to_le_bytes());
        }
        out
    }

    fn encode_exports(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.exports.len() * 16);
        for exp in &self.exports {
            out.push(exp.kind as u8);
            out.push(0);
            out.extend_from_slice(&exp.name_str_idx.to_le_bytes());
            out.extend_from_slice(&exp.target_idx.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&exp.sig_hash.to_le_bytes());
        }
        out
    }

    fn encode_format_specs(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.format_specs.len() as u16).to_le_bytes());
        let mut data = Vec::new();
        for spec in &self.format_specs {
            let off = data.len() as u32;
            let count = spec.len() as u16;
            out.extend_from_slice(&off.to_le_bytes());
            out.extend_from_slice(&count.to_le_bytes());
            for part in spec {
                match *part {
                    FormatPart::Literal { str_idx } => {
                        let [lo, hi] = str_idx.to_le_bytes();
                        data.extend_from_slice(&[0, 0, lo, hi]);
                    }
                    FormatPart::Arg {
                        arg_idx,
                        width,
                        flags,
                    } => {
                        data.extend_from_slice(&[1, arg_idx, width, flags]);
                    }
                }
            }
        }
        out.extend_from_slice(&data);
        out
    }

    fn encode_blueprints(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(self.blueprints.len() as u16).to_le_bytes());
        let mut data = Vec::new();
        for bp in &self.blueprints {
            let off = data.len() as u32;
            let start = data.len();
            for op in bp {
                match *op {
                    BlueprintOp::StyleClass { name_idx } => {
                        data.push(BP_TAG_STYLE_CLASS);
                        data.extend_from_slice(&name_idx.to_le_bytes());
                    }
                    BlueprintOp::SetClassField { field, const_idx } => {
                        data.extend_from_slice(&[BP_TAG_SET_CLASS_FIELD, field as u8]);
                        data.extend_from_slice(&const_idx.to_le_bytes());
                    }
                    BlueprintOp::SpawnWidget { widget_id } => {
                        data.push(BP_TAG_SPAWN_WIDGET);
                        data.extend_from_slice(&widget_id.to_le_bytes());
                    }
                    BlueprintOp::PopWidget => data.push(BP_TAG_POP_WIDGET),
                    BlueprintOp::SpawnNative { fn_idx } => {
                        data.push(BP_TAG_SPAWN_NATIVE);
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                    }
                    BlueprintOp::SetNativeProp { fn_idx } => {
                        data.push(BP_TAG_SET_NATIVE_PROP);
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                    }
                    BlueprintOp::BindNativeProp { fn_idx, role } => {
                        data.push(BP_TAG_BIND_NATIVE_PROP);
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                        data.push(role as u8);
                    }
                    BlueprintOp::BindStatefulProp {
                        fn_idx,
                        role,
                        state_slots,
                    } => {
                        data.push(BP_TAG_BIND_STATEFUL_PROP);
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                        data.push(role as u8);
                        data.push(state_slots);
                    }
                    BlueprintOp::MountBranch {
                        select_fn,
                        first_bp,
                        count,
                    }
                    | BlueprintOp::BindBranches {
                        select_fn,
                        first_bp,
                        count,
                    }
                    | BlueprintOp::RebuildBranch {
                        select_fn,
                        first_bp,
                        count,
                    } => {
                        data.push(match op {
                            BlueprintOp::MountBranch { .. } => BP_TAG_MOUNT_BRANCH,
                            BlueprintOp::BindBranches { .. } => BP_TAG_BIND_BRANCHES,
                            _ => BP_TAG_REBUILD_BRANCH,
                        });
                        data.extend_from_slice(&select_fn.to_le_bytes());
                        data.extend_from_slice(&first_bp.to_le_bytes());
                        data.push(count);
                    }
                    BlueprintOp::SetConstProp { prop_id, const_idx } => {
                        data.push(BP_TAG_SET_CONST_PROP);
                        data.extend_from_slice(&prop_id.to_le_bytes());
                        data.extend_from_slice(&const_idx.to_le_bytes());
                    }
                    BlueprintOp::SetStaticText { str_idx, capacity } => {
                        data.push(BP_TAG_SET_STATIC_TEXT);
                        data.extend_from_slice(&str_idx.to_le_bytes());
                        data.extend_from_slice(&capacity.to_le_bytes());
                    }
                    BlueprintOp::SetNamedId { str_idx } => {
                        data.push(BP_TAG_SET_NAMED_ID);
                        data.extend_from_slice(&str_idx.to_le_bytes());
                    }
                    BlueprintOp::SetPaddingPx { all_px } => {
                        data.push(BP_TAG_SET_PADDING_PX);
                        data.extend_from_slice(&all_px.to_le_bytes());
                    }
                    BlueprintOp::SetPaddingHvPx { h_px, v_px } => {
                        data.push(BP_TAG_SET_PADDING_HV_PX);
                        data.extend_from_slice(&h_px.to_le_bytes());
                        data.extend_from_slice(&v_px.to_le_bytes());
                    }
                    BlueprintOp::SetGapPx { gap_px } => {
                        data.push(BP_TAG_SET_GAP_PX);
                        data.extend_from_slice(&gap_px.to_le_bytes());
                    }
                    BlueprintOp::SetGrow { fixed_raw } => {
                        data.push(BP_TAG_SET_GROW);
                        data.extend_from_slice(&fixed_raw.to_le_bytes());
                    }
                    BlueprintOp::SetTextEditingCapacity {
                        capacity,
                        preedit_capacity,
                    } => {
                        data.push(BP_TAG_SET_TEXT_EDITING_CAPACITY);
                        data.extend_from_slice(&capacity.to_le_bytes());
                        data.extend_from_slice(&preedit_capacity.to_le_bytes());
                    }
                    BlueprintOp::BindTextEditing { fn_idx } => {
                        data.push(BP_TAG_BIND_TEXT_EDITING);
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                    }
                    BlueprintOp::SetStyleExplicit { mask } => {
                        data.push(BP_TAG_SET_STYLE_EXPLICIT);
                        data.extend_from_slice(&mask.to_le_bytes());
                    }
                    BlueprintOp::BindReactiveProp { prop_id, fn_idx } => {
                        data.push(BP_TAG_BIND_REACTIVE_PROP);
                        data.extend_from_slice(&prop_id.to_le_bytes());
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                    }
                    BlueprintOp::BindReactiveText { fn_idx, capacity } => {
                        data.push(BP_TAG_BIND_REACTIVE_TEXT);
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                        data.extend_from_slice(&capacity.to_le_bytes());
                    }
                    BlueprintOp::BindResponsiveProp {
                        fn_idx,
                        dep_count,
                        dep_axes,
                        dep_named_strs,
                        ..
                    }
                    | BlueprintOp::BindNativeLayoutProp {
                        fn_idx,
                        dep_count,
                        dep_axes,
                        dep_named_strs,
                    } => {
                        let count = dep_count.clamp(1, 4);
                        if let BlueprintOp::BindResponsiveProp { prop_id, .. } = op {
                            data.push(BP_TAG_BIND_RESPONSIVE_PROP);
                            data.extend_from_slice(&prop_id.to_le_bytes());
                        } else {
                            data.push(BP_TAG_BIND_NATIVE_LAYOUT_PROP);
                        }
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                        data.push(count);
                        for i in 0..usize::from(count) {
                            data.push(dep_axes[i]);
                            data.extend_from_slice(&dep_named_strs[i].to_le_bytes());
                        }
                    }
                    BlueprintOp::BindEvent {
                        event_id,
                        fn_idx,
                        captures,
                    } => {
                        data.push(if captures.is_some() {
                            BP_TAG_BIND_NAMED_EVENT
                        } else {
                            BP_TAG_BIND_EVENT
                        });
                        data.extend_from_slice(&event_id.to_le_bytes());
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                        if let Some(captures) = captures {
                            let options = captures.options();
                            let mut flag = if options.is_empty() {
                                0
                            } else {
                                EVENT_OPTIONS_FLAG
                            };
                            if captures.record_slots > 0 {
                                flag |= EVENT_RECORD_FLAG;
                            }
                            data.push(captures.count | flag | (u8::from(captures.deferred) << 7));
                            if !options.is_empty() {
                                data.push(captures.option_count);
                            }
                            for index in captures.functions().iter().chain(options) {
                                data.extend_from_slice(&index.to_le_bytes());
                            }
                            if captures.record_slots > 0 {
                                data.extend_from_slice(&captures.record_fn.to_le_bytes());
                                data.push(captures.record_slots);
                            }
                        }
                    }
                    BlueprintOp::BindCreateCell { fn_idx } => {
                        data.push(BP_TAG_BIND_CREATE_CELL);
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                    }
                    BlueprintOp::MountHostCompose {
                        import_idx,
                        arg_count,
                        arg_fns,
                    } => {
                        let count = arg_count.min(4);
                        data.push(BP_TAG_MOUNT_HOST_COMPOSE);
                        data.extend_from_slice(&import_idx.to_le_bytes());
                        data.push(count);
                        for &fn_idx in arg_fns.iter().take(usize::from(count)) {
                            data.extend_from_slice(&fn_idx.to_le_bytes());
                        }
                    }
                    BlueprintOp::SetLocalizedText { str_idx } => {
                        data.push(BP_TAG_SET_LOCALIZED_TEXT);
                        data.extend_from_slice(&str_idx.to_le_bytes());
                    }
                    BlueprintOp::BindReactiveWalk {
                        count_fn_idx,
                        item_bp_idx,
                        var_arg_idx,
                    }
                    | BlueprintOp::MountWalk {
                        count_fn_idx,
                        item_bp_idx,
                        var_arg_idx,
                    } => {
                        data.push(if matches!(op, BlueprintOp::MountWalk { .. }) {
                            BP_TAG_MOUNT_WALK
                        } else {
                            BP_TAG_BIND_REACTIVE_WALK
                        });
                        data.extend_from_slice(&count_fn_idx.to_le_bytes());
                        data.extend_from_slice(&item_bp_idx.to_le_bytes());
                        data.push(var_arg_idx);
                    }
                    BlueprintOp::BindListWalk {
                        owner_fn_idx,
                        list,
                        item_bp_idx,
                        var_arg_idx,
                    } => {
                        data.push(BP_TAG_BIND_LIST_WALK);
                        data.extend_from_slice(&owner_fn_idx.to_le_bytes());
                        data.extend_from_slice(&list.to_le_bytes());
                        data.extend_from_slice(&item_bp_idx.to_le_bytes());
                        data.push(var_arg_idx);
                    }
                    BlueprintOp::SetAnimSlot {
                        slot,
                        kind_or_ease,
                        duration_ms,
                        param_raw,
                        is_ui_layer,
                    } => {
                        data.extend_from_slice(&[
                            BP_TAG_SET_ANIM_SLOT,
                            slot,
                            u8::from(is_ui_layer),
                            kind_or_ease,
                        ]);
                        data.extend_from_slice(&duration_ms.to_le_bytes());
                        data.extend_from_slice(&param_raw.to_le_bytes());
                    }
                    BlueprintOp::SetAnimSlotDynamic {
                        slot,
                        fn_idx,
                        is_ui_layer,
                    } => {
                        data.extend_from_slice(&[
                            BP_TAG_SET_ANIM_SLOT_DYNAMIC,
                            slot,
                            u8::from(is_ui_layer),
                        ]);
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                    }
                    BlueprintOp::BindAnimatedSignal {
                        arg_idx,
                        transition_fn,
                        value_fn,
                        kind,
                    } => {
                        data.extend_from_slice(&[BP_TAG_BIND_ANIMATED_SIGNAL, arg_idx]);
                        data.extend_from_slice(&transition_fn.to_le_bytes());
                        data.extend_from_slice(&value_fn.to_le_bytes());
                        data.push(kind);
                    }
                    BlueprintOp::BindBranchVisibility { fn_idx } => {
                        data.push(BP_TAG_BIND_BRANCH_VISIBILITY);
                        data.extend_from_slice(&fn_idx.to_le_bytes());
                    }
                    BlueprintOp::MountLocalCompose {
                        name_idx,
                        arg_count,
                        arg_fns,
                    } => {
                        data.push(BP_TAG_MOUNT_LOCAL_COMPOSE);
                        data.extend_from_slice(&name_idx.to_le_bytes());
                        data.push(arg_count.min(4));
                        for &fn_idx in arg_fns.iter().take(usize::from(arg_count.min(4))) {
                            data.extend_from_slice(&fn_idx.to_le_bytes());
                        }
                    }
                    BlueprintOp::AttachEnchant {
                        enchant_id,
                        arg_count,
                        const_args,
                    } => {
                        encode_enchant(
                            &mut data,
                            BP_TAG_ATTACH_ENCHANT,
                            enchant_id,
                            arg_count,
                            const_args,
                        );
                    }
                    BlueprintOp::AttachEnchantDynamic {
                        enchant_id,
                        arg_count,
                        arg_fns,
                    } => {
                        encode_enchant(
                            &mut data,
                            BP_TAG_ATTACH_ENCHANT_DYNAMIC,
                            enchant_id,
                            arg_count,
                            arg_fns,
                        );
                    }
                    BlueprintOp::AttachLocalComponent {
                        type_id,
                        init_fn_idx,
                    } => {
                        data.push(BP_TAG_ATTACH_LOCAL_COMPONENT);
                        data.extend_from_slice(&type_id.to_le_bytes());
                        data.extend_from_slice(&init_fn_idx.to_le_bytes());
                    }
                    BlueprintOp::SetPresence {
                        spec,
                        is_exit,
                        is_ui_layer,
                    } => {
                        let flags = spec.mask
                            | if is_exit { PresenceSpec::IS_EXIT } else { 0 }
                            | if is_ui_layer {
                                PresenceSpec::IS_UI_LAYER
                            } else {
                                0
                            };
                        let transition = spec.transition;
                        data.extend_from_slice(&[
                            BP_TAG_SET_PRESENCE,
                            flags,
                            transition.kind_or_ease,
                            transition.pad,
                        ]);
                        data.extend_from_slice(&transition.duration_ms.to_le_bytes());
                        data.extend_from_slice(&transition.param_raw.to_le_bytes());
                        for (bit, channel) in [
                            (PresenceSpec::TX, spec.translate_x_raw),
                            (PresenceSpec::TY, spec.translate_y_raw),
                            (PresenceSpec::SX, spec.scale_x_raw),
                            (PresenceSpec::SY, spec.scale_y_raw),
                            (PresenceSpec::ROTATE, spec.rotate_deg_raw),
                        ] {
                            if spec.mask & bit != 0 {
                                data.extend_from_slice(&channel.to_le_bytes());
                            }
                        }
                        if spec.mask & PresenceSpec::OPACITY != 0 {
                            data.push(spec.opacity);
                        }
                    }
                    BlueprintOp::End => data.push(BP_TAG_END),
                }
            }
            let len = (data.len() - start) as u32;
            out.extend_from_slice(&off.to_le_bytes());
            out.extend_from_slice(&len.to_le_bytes());
        }
        out.extend_from_slice(&data);
        out
    }

    fn encode_bundle_assets(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.bundle_assets.len() * 8);
        for asset in &self.bundle_assets {
            out.push(asset.kind as u8);
            out.push(0);
            out.extend_from_slice(&asset.name_str_idx.to_le_bytes());
            out.extend_from_slice(&asset.mirx_chunk_index.to_le_bytes());
            out.extend_from_slice(&asset.size_hint.to_le_bytes());
        }
        out
    }
}

/// Append bundle asset directory entries to an existing verified `MRVM` binary,
/// preserving all existing string indices, bytecode, models, imports, exports,
/// format specs, and blueprints byte-for-byte.
pub fn append_bundle_assets(
    mrvm_bytes: &[u8],
    additions: &[(BundleAssetKind, &str, u16, u16)],
) -> Result<Vec<u8>, VerifyError> {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let view = verify_module(mrvm_bytes, &limits)?;
    if additions.is_empty() {
        return Ok(mrvm_bytes.to_vec());
    }

    let mut strings: Vec<&str> =
        Vec::with_capacity(usize::from(view.string_count()) + additions.len());
    for i in 0..view.string_count() {
        let s = view
            .get_str(i)
            .ok_or(VerifyError::InvalidUtf8 { string_index: i })?;
        strings.push(s);
    }

    let total_assets = usize::from(view.bundle_asset_count())
        .checked_add(additions.len())
        .ok_or(VerifyError::InvalidSectionTable)?;
    if u16::try_from(total_assets).is_err() {
        return Err(VerifyError::InvalidSectionTable);
    }

    let mut bundle_assets = Vec::with_capacity(view.bundle_assets.len() + additions.len() * 8);
    bundle_assets.extend_from_slice(view.bundle_assets);

    for &(kind, name, mirx_chunk_index, size_hint) in additions {
        if mirx_chunk_index == 0 {
            return Err(VerifyError::InvalidBundleAsset {
                index: (bundle_assets.len() / 8) as u16,
            });
        }
        let name_str_idx = if let Some(pos) = strings.iter().position(|existing| *existing == name)
        {
            u16::try_from(pos).map_err(|_| VerifyError::InvalidSectionTable)?
        } else {
            // Reserve u16::MAX as the anonymous module_name sentinel.
            if strings.len() >= usize::from(u16::MAX) {
                return Err(VerifyError::InvalidSectionTable);
            }
            let idx = strings.len() as u16;
            strings.push(name);
            idx
        };
        bundle_assets.push(kind as u8);
        bundle_assets.push(0);
        bundle_assets.extend_from_slice(&name_str_idx.to_le_bytes());
        bundle_assets.extend_from_slice(&mirx_chunk_index.to_le_bytes());
        bundle_assets.extend_from_slice(&size_hint.to_le_bytes());
    }

    let capabilities = view.capabilities.union(CapabilityMask::BUNDLE_ASSETS);
    let out = reencode_module_sections(view, &strings, &bundle_assets, view.views, capabilities)?;
    verify_module(&out, &limits)?;
    Ok(out)
}

/// Extend a verified executable's string pool while keeping all existing indices.
pub(crate) fn append_module_strings(
    view: ModuleView<'_>,
    additions: &[&str],
) -> Result<Vec<u8>, VerifyError> {
    let mut strings: Vec<_> = (0..view.string_count())
        .map(|idx| view.get_str(idx).expect("verified string"))
        .collect();
    strings.extend_from_slice(additions);
    reencode_module_sections(
        view,
        &strings,
        view.bundle_assets,
        view.views,
        view.capabilities,
    )
}

/// Replace the views of a verified `MRVM` binary with `views`, keeping every
/// other section byte for byte. For tests, until a front end declares views
/// through [`ModuleBuilder::add_view`].
#[doc(hidden)]
pub fn replace_views(mrvm_bytes: &[u8], views: &[ViewSchema]) -> Result<Vec<u8>, VerifyError> {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let view = verify_module(mrvm_bytes, &limits)?;
    let builder = ModuleBuilder {
        views: views.to_vec(),
        ..ModuleBuilder::default()
    };
    let strings: Vec<_> = (0..view.string_count())
        .map(|idx| view.get_str(idx).expect("verified string"))
        .collect();
    let capabilities = if views.is_empty() {
        view.capabilities
    } else {
        view.capabilities.union(CapabilityMask::UI_TREE)
    };
    let out = reencode_module_sections(
        view,
        &strings,
        view.bundle_assets,
        &builder.encode_views(),
        capabilities,
    )?;
    verify_module(&out, &limits)?;
    Ok(out)
}

fn reencode_module_sections(
    view: ModuleView<'_>,
    strings: &[&str],
    bundle_assets: &[u8],
    views: &[u8],
    capabilities: CapabilityMask,
) -> Result<Vec<u8>, VerifyError> {
    // Encode updated Strings section preserving indices 0..old_count.
    let str_count = u16::try_from(strings.len()).map_err(|_| VerifyError::InvalidSectionTable)?;
    let mut strings_sec = Vec::new();
    strings_sec.extend_from_slice(&str_count.to_le_bytes());
    let mut string_data = Vec::new();
    for s in strings {
        let off = u32::try_from(string_data.len()).map_err(|_| VerifyError::InvalidSectionTable)?;
        let len = u16::try_from(s.len()).map_err(|_| VerifyError::InvalidSectionTable)?;
        strings_sec.extend_from_slice(&off.to_le_bytes());
        strings_sec.extend_from_slice(&len.to_le_bytes());
        string_data.extend_from_slice(s.as_bytes());
    }
    strings_sec.extend_from_slice(&string_data);

    let sections = [
        (SectionKind::Strings, strings_sec.as_slice()),
        (SectionKind::ConstPool, view.const_pool),
        (SectionKind::Models, view.models),
        (SectionKind::Functions, view.functions),
        (SectionKind::Code, view.code),
        (SectionKind::Imports, view.imports),
        (SectionKind::Exports, view.exports),
        (SectionKind::FormatSpecs, view.format_specs),
        (SectionKind::Blueprints, view.blueprints),
        (SectionKind::BundleAssets, bundle_assets),
        (SectionKind::Components, view.components),
        (SectionKind::Systems, view.systems),
        (SectionKind::ConstBlobs, view.const_blobs),
        (SectionKind::ConstData, view.const_data),
        (SectionKind::NativeImports, view.native_imports),
        (SectionKind::NativeDeps, view.native_deps),
        (SectionKind::ModelPersist, view.model_persist),
        (SectionKind::ModelWatch, view.model_watch),
        (SectionKind::ModuleEvents, view.module_events),
        (SectionKind::Views, views),
    ];

    let dir_end = MRVM_HEADER_LEN + sections.len() * SECTION_ENTRY_LEN;
    let mut out = Vec::new();
    out.extend_from_slice(&MODULE_MAGIC);
    out.extend_from_slice(&MODULE_FORMAT_MAJOR.to_le_bytes());
    out.extend_from_slice(&view.format_minor.to_le_bytes());
    out.extend_from_slice(&view.abi_fingerprint.to_le_bytes());
    out.extend_from_slice(&capabilities.0.to_le_bytes());
    out.extend_from_slice(&(sections.len() as u16).to_le_bytes());
    out.extend_from_slice(&view.module_name_str_idx.to_le_bytes());

    let mut cursor = dir_end;
    for (kind, data) in &sections {
        let aligned = cursor
            .checked_add(3)
            .map(|c| c & !3)
            .ok_or(VerifyError::InvalidSectionTable)?;
        let off_u32 = u32::try_from(aligned).map_err(|_| VerifyError::InvalidSectionTable)?;
        let len_u32 = u32::try_from(data.len()).map_err(|_| VerifyError::InvalidSectionTable)?;
        out.extend_from_slice(&(*kind as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&off_u32.to_le_bytes());
        out.extend_from_slice(&len_u32.to_le_bytes());
        cursor = aligned
            .checked_add(data.len())
            .ok_or(VerifyError::InvalidSectionTable)?;
    }

    for (_, data) in &sections {
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(data);
    }
    let crc = crc32_ieee(&out);
    out.extend_from_slice(&crc.to_le_bytes());

    Ok(out)
}

fn is_valid_prop_id(raw: u16) -> bool {
    raw >= CUSTOM_ID_BASE || PropId::from_u16(raw).is_some()
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod presence_blueprint_tests {
    use super::*;
    use alloc::vec;
    use mirui_schema::event::EventId;
    use mirui_schema::widget::WidgetId;

    fn encoded(ops: Vec<BlueprintOp>) -> Vec<u8> {
        let mut builder = ModuleBuilder::new();
        builder.add_const(Val::fixed(mirui::types::Fixed::ONE));
        builder.add_const(Val::u32(255));
        builder.add_const(Val::fixed(mirui::types::Fixed::ZERO));
        builder.add_const(Val::fixed(mirui::types::Fixed::from_int(-1)));
        builder.add_function(
            "arg",
            FunctionFlags::EFFECT,
            0,
            0,
            1,
            vec![Inst::op(Op::PushUnit), Inst::op(Op::ReturnVal)],
        );
        builder.add_blueprint(ops);
        builder.encode()
    }

    fn presence(mask: u8) -> BlueprintOp {
        BlueprintOp::SetPresence {
            spec: PresenceSpec {
                transition: AnimTransitionSpec {
                    kind_or_ease: AnimTransitionSpec::SPRING,
                    pad: 0,
                    duration_ms: 200,
                    param_raw: 0,
                },
                mask,
                translate_x_raw: 1,
                translate_y_raw: 2,
                scale_x_raw: 3,
                scale_y_raw: 4,
                rotate_deg_raw: 5,
                opacity: 6,
            },
            is_exit: true,
            is_ui_layer: true,
        }
    }

    fn widget(op: BlueprintOp) -> Vec<BlueprintOp> {
        vec![
            BlueprintOp::SpawnWidget {
                widget_id: WidgetId::View as u16,
            },
            op,
            BlueprintOp::PopWidget,
            BlueprintOp::End,
        ]
    }

    #[test]
    fn every_presence_mask_round_trips_with_only_present_channels() {
        for mask in 0..=PresenceSpec::ALL_MASK {
            let bytes = encoded(widget(presence(mask)));
            let view = verify_module(&bytes, &VerifyLimits::default()).unwrap();
            let mut stream = view.blueprint_stream(0).unwrap();
            stream.next().unwrap().unwrap();
            let before = stream.pos;
            let BlueprintOp::SetPresence {
                spec,
                is_exit,
                is_ui_layer,
            } = stream.next().unwrap().unwrap()
            else {
                panic!("expected a presence operation")
            };
            assert!(is_exit && is_ui_layer);
            assert_eq!(spec.mask, mask);
            assert_eq!(
                stream.pos - before,
                10 + 4 * (mask & 31).count_ones() as usize + usize::from(mask & 32 != 0)
            );
            for (bit, value, raw) in [
                (PresenceSpec::TX, spec.translate_x_raw, 1),
                (PresenceSpec::TY, spec.translate_y_raw, 2),
                (PresenceSpec::SX, spec.scale_x_raw, 3),
                (PresenceSpec::SY, spec.scale_y_raw, 4),
                (PresenceSpec::ROTATE, spec.rotate_deg_raw, 5),
                (PresenceSpec::OPACITY, i32::from(spec.opacity), 6),
            ] {
                assert_eq!(value, if mask & bit != 0 { raw } else { 0 });
            }
        }
    }

    /// A described event binding carries its option functions after the
    /// capture functions; only a described event's binding may have them.
    #[test]
    fn event_options_round_trip_on_described_bindings_only() {
        let captures = || {
            let mut captures = EventCaptures::new(true, 1, [0; 4]);
            captures.option_count = 2;
            captures.options[..2].copy_from_slice(&[0, 0]);
            captures
        };
        let build = |event_id: u16| {
            let mut builder = ModuleBuilder::new();
            let dep = builder.add_native_dependency("mirui", 0, 0);
            builder.add_native_import(dep, 3, 3, 0);
            builder.add_function(
                "arg",
                FunctionFlags::EFFECT,
                0,
                0,
                1,
                vec![Inst::op(Op::PushUnit), Inst::op(Op::ReturnVal)],
            );
            builder.add_blueprint(widget(BlueprintOp::BindEvent {
                event_id,
                fn_idx: 0,
                captures: Some(captures()),
            }));
            builder.encode()
        };
        let bytes = build(ModuleEventSchema::NATIVE_BIND_BASE);
        let view = verify_module(&bytes, &VerifyLimits::default()).unwrap();
        let mut stream = view.blueprint_stream(0).unwrap();
        stream.next().unwrap().unwrap();
        let Some(Ok(BlueprintOp::BindEvent { captures: read, .. })) = stream.next() else {
            panic!("expected an event binding")
        };
        assert_eq!(read, Some(captures()));
        assert_eq!(read.unwrap().options(), &[0, 0]);
        assert!(verify_module(&build(EventId::Tap as u16), &VerifyLimits::default()).is_err());
    }

    /// A capture record follows an event binding's other functions; the
    /// verifier holds its function's results and the handler's parameters
    /// to the record's slot count.
    #[test]
    fn event_capture_records_round_trip_and_match_their_handler() {
        let captures = |slots: u8| {
            let mut captures = EventCaptures::new(false, 0, [0; 4]);
            captures.record_fn = 1;
            captures.record_slots = slots;
            captures
        };
        let build = |record_rets: u16, handler_params: u16| {
            let mut builder = ModuleBuilder::new();
            let slots = |param_slots, ret_slots| FunctionSlots {
                param_slots,
                ret_slots,
                local_slots: param_slots,
                max_stack: ret_slots.max(1),
            };
            let code = |n: u16| {
                let mut code = vec![Inst::op(Op::PushUnit); usize::from(n)];
                code.push(Inst::op(Op::Return));
                code
            };
            builder.add_function_slots(
                "on",
                FunctionFlags::EVENT,
                slots(handler_params, 0),
                code(0),
            );
            builder.add_function_slots(
                "record",
                FunctionFlags::NONE,
                slots(0, record_rets),
                code(record_rets),
            );
            builder.add_blueprint(widget(BlueprintOp::BindEvent {
                event_id: ModuleEventSchema::NATIVE_BIND_BASE,
                fn_idx: 0,
                captures: Some(captures(6)),
            }));
            let dep = builder.add_native_dependency("mirui", 0, 0);
            builder.add_native_import(dep, 3, 1, 0);
            builder.encode()
        };
        let bytes = build(6, 6);
        let view = verify_module(&bytes, &VerifyLimits::default()).unwrap();
        let mut stream = view.blueprint_stream(0).unwrap();
        stream.next().unwrap().unwrap();
        let Some(Ok(BlueprintOp::BindEvent { captures: read, .. })) = stream.next() else {
            panic!("expected an event binding")
        };
        assert_eq!(read, Some(captures(6)));
        // The record function returns other than six slots; the handler
        // takes other than six.
        assert!(verify_module(&build(5, 6), &VerifyLimits::default()).is_err());
        assert!(verify_module(&build(6, 0), &VerifyLimits::default()).is_err());
    }

    #[test]
    fn enchant_stream_encodes_only_present_arguments() {
        let ops = [
            BlueprintOp::AttachEnchant {
                enchant_id: 7,
                arg_count: 2,
                const_args: [0, 1, 0, 0, 0, 0],
            },
            BlueprintOp::AttachEnchantDynamic {
                enchant_id: 25,
                arg_count: 1,
                arg_fns: [0; 6],
            },
            BlueprintOp::AttachEnchant {
                enchant_id: 16,
                arg_count: 0,
                const_args: [0; 6],
            },
        ];
        for (op, size) in ops.into_iter().zip([8, 6, 4]) {
            let bytes = encoded(widget(op));
            let view = verify_module(&bytes, &VerifyLimits::default()).unwrap();
            let mut stream = view.blueprint_stream(0).unwrap();
            stream.next().unwrap().unwrap();
            let start = stream.pos;
            assert_eq!(stream.next().unwrap().unwrap(), op);
            assert_eq!(stream.pos - start, size);
        }
    }

    #[test]
    fn transform_3d_round_trips_through_constants_and_temporary_arena() {
        use crate::val::TempArena;
        use mirui::types::{Fixed, Transform3D};

        let matrix = Transform3D::rotate_y_perspective(25.into(), 120.into())
            .compose(&Transform3D::translate(Fixed::HALF, Fixed::ONE));
        let mut builder = ModuleBuilder::new();
        let val = builder.add_const_blob(Val::encode_transform_3d(matrix));
        let index = builder.add_const(val);
        let bytes = builder.encode();
        let bytes =
            append_bundle_assets(&bytes, &[(BundleAssetKind::Image, "asset", 1, 0)]).unwrap();
        let limits = VerifyLimits {
            allowed_capabilities: CapabilityMask::ALL,
            ..VerifyLimits::default()
        };
        let view = verify_module(&bytes, &limits).unwrap();
        let mut arena = TempArena::new();
        assert_eq!(core::mem::size_of::<Val>(), 8);
        assert_eq!(
            view.get_const(index)
                .unwrap()
                .as_transform_3d(view, &arena)
                .unwrap(),
            matrix
        );
        let temporary = arena.alloc_transform_3d(matrix).unwrap();
        assert_eq!(temporary.as_transform_3d(view, &arena).unwrap(), matrix);
        arena.reset();
        assert!(temporary.as_transform_3d(view, &arena).is_err());
    }

    #[test]
    fn verifier_rejects_truncated_or_invalid_presence_container_and_offscreen_ops() {
        let limits = VerifyLimits::default();
        let container = BlueprintOp::AttachEnchant {
            enchant_id: 16,
            arg_count: 0,
            const_args: [0; 6],
        };
        let offscreen = BlueprintOp::AttachEnchant {
            enchant_id: 7,
            arg_count: 2,
            const_args: [0, 1, 0, 0, 0, 0],
        };
        let dynamic = BlueprintOp::AttachEnchantDynamic {
            enchant_id: 25,
            arg_count: 1,
            arg_fns: [0; 6],
        };
        for op in [
            container,
            offscreen,
            dynamic,
            presence(PresenceSpec::ALL_MASK),
        ] {
            let bytes = encoded(widget(op));
            let entry =
                MRVM_HEADER_LEN + (SectionKind::Blueprints as usize - 1) * SECTION_ENTRY_LEN;
            let section = read_u32(&bytes, entry + 4).unwrap() as usize;
            let stream_len = read_u32(&bytes, section + 6).unwrap();
            for len in 0..stream_len {
                let mut cut = bytes.clone();
                cut[section + 6..section + 10].copy_from_slice(&len.to_le_bytes());
                let payload_end = cut.len() - 4;
                let checksum = crc32_ieee(&cut[..payload_end]);
                cut[payload_end..].copy_from_slice(&checksum.to_le_bytes());
                assert!(
                    matches!(
                        verify_module(&cut, &limits),
                        Err(VerifyError::InvalidBlueprint)
                    ),
                    "prefix {len} of {stream_len}"
                );
            }
        }

        let mut invalid = presence(PresenceSpec::ALL_MASK);
        let BlueprintOp::SetPresence { ref mut spec, .. } = invalid else {
            unreachable!()
        };
        spec.transition.pad = 1;
        for ops in [
            widget(invalid),
            widget(BlueprintOp::AttachEnchant {
                enchant_id: 7,
                arg_count: 2,
                const_args: [2, 1, 0, 0, 0, 0],
            }),
            widget(BlueprintOp::AttachEnchant {
                enchant_id: 7,
                arg_count: 2,
                const_args: [3, 1, 0, 0, 0, 0],
            }),
            widget(BlueprintOp::AttachEnchant {
                enchant_id: 7,
                arg_count: 2,
                const_args: [0, u16::MAX, 0, 0, 0, 0],
            }),
            widget(BlueprintOp::AttachEnchantDynamic {
                enchant_id: 25,
                arg_count: 1,
                arg_fns: [u16::MAX; 6],
            }),
            widget(BlueprintOp::AttachEnchant {
                enchant_id: mirui_schema::enchant::EnchantId::COUNT as u16,
                arg_count: 0,
                const_args: [0; 6],
            }),
            widget(BlueprintOp::AttachEnchant {
                enchant_id: 16,
                arg_count: 7,
                const_args: [0; 6],
            }),
            vec![container, BlueprintOp::End],
            vec![BlueprintOp::End, container],
        ] {
            assert!(matches!(
                verify_module(&encoded(ops), &limits),
                Err(VerifyError::InvalidBlueprint)
            ));
        }
    }
}

#[cfg(test)]
mod local_component_format_tests {
    use super::*;
    use alloc::vec;

    fn component_builder() -> ModuleBuilder {
        let mut builder = ModuleBuilder::new();
        let field = builder.add_str("speed");
        builder.add_component(
            "Speed",
            vec![ComponentFieldSchema {
                name_str_idx: field,
                ty_tag: ValTag::Fixed as u8,
                enum_hash: 0,
                default_val: Val::fixed(mirui::types::Fixed::ZERO),
            }],
        );
        builder
    }

    #[test]
    fn plain_fields_hold_any_slot_and_are_never_optional() {
        let plain = |ty_tag| {
            let mut builder = ModuleBuilder::new();
            let names = [builder.add_str("0"), builder.add_str("1")];
            builder.add_component(
                "Pulse",
                names
                    .iter()
                    .map(|&name_str_idx| ComponentFieldSchema {
                        name_str_idx,
                        ty_tag,
                        enum_hash: 0,
                        default_val: Val::UNIT,
                    })
                    .collect(),
            );
            builder.encode()
        };
        let bytes = plain(PLAIN_COMPONENT_FIELD);
        let view = verify_module(&bytes, &VerifyLimits::default()).unwrap();
        let field = view.get_component(0).unwrap().get_field(1).unwrap();
        for val in [
            Val::i32(-3),
            Val::u32(7),
            Val::fixed(mirui::types::Fixed::ONE),
            Val::NONE,
        ] {
            assert!(field.accepts(val), "{val:?}");
        }
        assert!(!field.accepts(Val::scratch_str(0, 0)));
        assert!(matches!(
            verify_module(
                &plain(PLAIN_COMPONENT_FIELD | OPTIONAL_COMPONENT_FIELD),
                &VerifyLimits::default()
            ),
            Err(VerifyError::InvalidComponentSchema)
        ));
    }

    fn scheduled_builder() -> ModuleBuilder {
        let mut builder = component_builder();
        let fn_idx = builder.add_function(
            "update",
            FunctionFlags::NONE,
            0,
            0,
            1,
            vec![Inst::op(Op::PushUnit), Inst::op(Op::Return)],
        );
        builder.add_system(
            "update",
            SystemDesc {
                fn_idx,
                slot: 3,
                exported: true,
                required_local_count: 1,
                ..SystemDesc::default()
            },
            0,
        );
        builder.add_system(
            "timer",
            SystemDesc {
                fn_idx,
                slot: TIMER_MODE_REPEAT,
                exported: true,
                timer: true,
                timer_period_ms: 32,
                timer_aux: u32::MAX,
                ..SystemDesc::default()
            },
            0,
        );
        builder
    }

    #[test]
    fn pack_keeps_components_and_systems() {
        let original = scheduled_builder().encode();
        let before = verify_module(&original, &VerifyLimits::default()).unwrap();
        let unchecked = verify_module_unchecked_slice(&original);
        assert_eq!(unchecked.components, before.components);
        assert_eq!(unchecked.systems, before.systems);
        let packed = crate::ModulePackage::new(original.as_slice())
            .with_i18n(mirui::core::i18n::Locale::EnUs, "test", "Asset")
            .encode_mirx()
            .unwrap();
        let packaged = crate::Module::from_mirx(packed).unwrap();
        let after = packaged.view().unwrap();
        assert_eq!(after.bundle_asset_count(), 1);
        assert_eq!(before.components, after.components);
        assert_eq!(before.systems, after.systems);
        assert_eq!(after.system_count(), 2);
        assert_eq!(
            after.get_system(0).unwrap().system_slot(),
            Some(mirui::ecs::SystemSlot::Animation)
        );
        assert_eq!(after.get_system(1).unwrap().timer_aux, u32::MAX);
        assert_eq!(after.get_export(1).unwrap().kind, ExportKind::Timer);
    }

    #[test]
    fn pack_preserves_verified_installers_and_rejects_bad_registration_operands() {
        let build = |operation| {
            let mut builder = scheduled_builder();
            let function = builder.add_function(
                "setup",
                FunctionFlags::NONE,
                0,
                0,
                1,
                vec![operation, Inst::op(Op::Return)],
            );
            builder.add_system(
                "setup",
                SystemDesc {
                    fn_idx: function,
                    exported: true,
                    install: true,
                    ..SystemDesc::default()
                },
                0,
            );
            builder.encode()
        };
        let bytes = build(Inst::new(Op::SetupAddSystem, 0, 0));
        let packed = crate::ModulePackage::new(bytes.as_slice())
            .with_i18n(mirui::core::i18n::Locale::EnUs, "test", "Asset")
            .encode_mirx()
            .unwrap();
        let module = crate::Module::from_mirx(packed).unwrap();
        let view = module.view().unwrap();
        assert_eq!(view.get_export(2).unwrap().kind, ExportKind::Install);
        assert!(view.get_system(2).unwrap().install);
        assert_eq!(module.meta().installs, ["setup"]);
        assert_eq!(module.meta().system_count, 1);

        for operation in [
            Inst::new(Op::SetupAddTimer, 0, 0),
            Inst::new(Op::SetupAddSystem, 1, 0),
            Inst::new(Op::SetupAddSystem, 0, 2),
        ] {
            let bytes = build(operation);
            assert!(matches!(
                verify_module(&bytes, &VerifyLimits::default()),
                Err(VerifyError::InvalidOpcode { .. })
            ));
        }
    }

    #[test]
    fn style_class_descriptors_are_constant_and_install_only() {
        let build = |install, class, operations: &[BlueprintOp]| {
            let mut builder = ModuleBuilder::new();
            builder.capabilities = CapabilityMask::ECS_SYSTEMS;
            let name_idx = builder.add_str("accent");
            let mut ops = vec![BlueprintOp::StyleClass { name_idx }];
            ops.extend_from_slice(operations);
            ops.push(BlueprintOp::End);
            builder.add_blueprint(ops);
            let function = builder.add_function(
                "setup",
                FunctionFlags::NONE,
                0,
                0,
                1,
                vec![
                    Inst::op(Op::SetupNewStyleSheet),
                    Inst::new(Op::SetupAddStyleClass, 0, class),
                    Inst::op(Op::SetupInstallStyleSheet),
                    Inst::op(Op::Return),
                ],
            );
            builder.add_system(
                "setup",
                SystemDesc {
                    fn_idx: function,
                    install,
                    ..SystemDesc::default()
                },
                0,
            );
            builder.encode()
        };
        let limits = VerifyLimits::default();
        assert!(verify_module(&build(true, 0, &[]), &limits).is_ok());
        for bytes in [build(false, 0, &[]), build(true, 1, &[])] {
            assert!(matches!(
                verify_module(&bytes, &limits),
                Err(VerifyError::InvalidOpcode { .. })
            ));
        }
        for op in [
            BlueprintOp::SetConstProp {
                prop_id: mirui_schema::prop::PropId::Width as u16,
                const_idx: 0,
            },
            BlueprintOp::SpawnWidget { widget_id: 0 },
        ] {
            assert!(matches!(
                verify_module(&build(true, 0, &[op]), &limits),
                Err(VerifyError::InvalidBlueprint)
            ));
        }
    }

    #[test]
    fn verifier_rejects_invalid_scheduled_metadata_and_truncation() {
        let limits = VerifyLimits::default();
        for mutate in [
            |desc: &mut SystemDesc| desc.fn_idx = u16::MAX,
            |desc: &mut SystemDesc| desc.slot = u8::MAX,
            |desc: &mut SystemDesc| desc.init_param_count = 5,
            |desc: &mut SystemDesc| desc.required_locals[0] = 1,
            |desc: &mut SystemDesc| {
                desc.required_builtin_count = 1;
                desc.required_builtins[0] = u8::MAX;
            },
            |desc: &mut SystemDesc| desc.name_str_idx = u16::MAX,
        ] {
            let mut builder = scheduled_builder();
            mutate(&mut builder.systems[0]);
            assert!(matches!(
                verify_module(&builder.encode(), &limits),
                Err(VerifyError::InvalidSystem { index: 0 })
            ));
        }
        // A system or timer takes no value parameter, even one its function accepts.
        for timer in [false, true] {
            let mut builder = scheduled_builder();
            let takes_value = builder.add_function(
                "takes_value",
                FunctionFlags::NONE,
                1,
                1,
                1,
                vec![Inst::op(Op::PushUnit), Inst::op(Op::Return)],
            );
            let desc = &mut builder.systems[usize::from(timer)];
            desc.fn_idx = takes_value;
            desc.init_param_count = 1;
            desc.init_param_types[0] = crate::val::ValTag::I32 as u8;
            assert!(matches!(
                verify_module(&builder.encode(), &limits),
                Err(VerifyError::InvalidSystem { index }) if index == u16::from(timer)
            ));
        }

        let mut builder = scheduled_builder();
        builder.exports[0].name_str_idx = builder.add_str("wrong");
        assert!(matches!(
            verify_module(&builder.encode(), &limits),
            Err(VerifyError::InvalidExport { index: 0 })
        ));

        let original = scheduled_builder().encode();
        let directory = MRVM_HEADER_LEN + 11 * SECTION_ENTRY_LEN;
        for len in 1..(2 + 2 * SystemDesc::LEN) {
            let mut bytes = original.clone();
            bytes[directory + 8..directory + 12].copy_from_slice(&(len as u32).to_le_bytes());
            let payload_end = bytes.len() - 4;
            let checksum = crc32_ieee(&bytes[..payload_end]);
            bytes[payload_end..].copy_from_slice(&checksum.to_le_bytes());
            assert!(
                matches!(verify_module(&bytes, &limits), Err(VerifyError::Truncated)),
                "descriptor prefix {len}"
            );
        }
    }

    #[test]
    fn verifier_checks_component_count_size_and_defaults() {
        let limits = VerifyLimits::default();
        let bytes = component_builder().encode();
        assert_eq!(
            verify_module(
                &bytes,
                &VerifyLimits {
                    max_components: 0,
                    ..limits
                }
            )
            .unwrap_err(),
            VerifyError::LimitExceeded("components")
        );
        assert_eq!(
            verify_module(
                &bytes,
                &VerifyLimits {
                    max_component_fields: 0,
                    ..limits
                }
            )
            .unwrap_err(),
            VerifyError::LimitExceeded("component fields")
        );

        let entry = MRVM_HEADER_LEN + (SectionKind::Components as usize - 1) * SECTION_ENTRY_LEN;
        let offset = read_u32(&bytes, entry + 4).unwrap() as usize;
        let section_len = read_u32(&bytes, entry + 8).unwrap();
        for len in 1..section_len {
            let mut truncated = bytes.clone();
            truncated[entry + 8..entry + 12].copy_from_slice(&len.to_le_bytes());
            fix_crc(&mut truncated);
            assert_eq!(
                verify_module(&truncated, &limits).unwrap_err(),
                VerifyError::InvalidComponentSchema
            );
        }
        let mut wrong_type = bytes;
        wrong_type[offset + 8] = ValTag::Bool as u8;
        fix_crc(&mut wrong_type);
        assert_eq!(
            verify_module(&wrong_type, &limits).unwrap_err(),
            VerifyError::InvalidComponentSchema
        );
    }

    fn fix_crc(bytes: &mut [u8]) {
        let end = bytes.len() - 4;
        let crc = crc32_ieee(&bytes[..end]);
        bytes[end..].copy_from_slice(&crc.to_le_bytes());
    }

    #[test]
    fn verifies_ecs_capability_operands_cursor_scope_and_truncation() {
        use mirui_schema::ecs::{BuiltinCompId, MAX_QUERY_CURSORS};
        let style = BuiltinCompId::Style.wire();
        let code = vec![
            Inst::new(Op::QueryOpen, 0, style),
            Inst::new(Op::QueryWithout, 0, BuiltinCompId::Hidden.wire()),
            Inst::new(Op::QueryNext, 0, 0),
            Inst::op(Op::Pop),
            Inst::new(Op::QueryClose, 0, 0),
            Inst::op(Op::Return),
        ];
        let encode = |caps, code| {
            let mut builder = ModuleBuilder::new().with_capabilities(caps);
            builder.add_function("query", FunctionFlags::NONE, 0, 0, 2, code);
            builder.encode()
        };
        let limits = VerifyLimits::default();
        let good = encode(CapabilityMask::ECS_SYSTEMS, code.clone());
        verify_module(&good, &limits).unwrap();
        for end in good.len() - 4..good.len() {
            assert!(verify_module(&good[..end], &limits).is_err());
        }
        for body in [
            code.clone(),
            vec![
                Inst::op(Op::PushUnit),
                Inst::op(Op::CmdDespawn),
                Inst::op(Op::Return),
            ],
        ] {
            assert!(matches!(
                verify_module(&encode(CapabilityMask::NONE, body), &limits),
                Err(VerifyError::CapabilityDenied { .. })
            ));
        }
        let denied = VerifyLimits {
            allowed_capabilities: CapabilityMask::UI_TREE,
            ..limits
        };
        assert!(matches!(
            verify_module(&good, &denied),
            Err(VerifyError::CapabilityDenied { .. })
        ));
        for (index, invalid) in [
            (0, Inst::new(Op::QueryOpen, MAX_QUERY_CURSORS, style)),
            (0, Inst::new(Op::QueryOpen, 0, u16::MAX)),
            (1, Inst::new(Op::QueryWithout, 1, style)),
            (2, Inst::new(Op::QueryNext, 1, 0)),
            (4, Inst::op(Op::Nop)),
            (2, Inst::new(Op::QueryTest, 0, 100)),
            (2, Inst::new(Op::BuiltinCompLoadField, 100, style)),
            (
                2,
                Inst::new(
                    Op::BuiltinCompStoreField,
                    0,
                    BuiltinCompId::ComputedRect.wire(),
                ),
            ),
            (2, Inst::new(Op::ReadBuiltinRes, 0, 100)),
            (2, Inst::new(Op::CmdInsertEnchant, 7, 0)),
            (2, Inst::new(Op::CmdInsertLocalComp, 0, 100)),
            (2, Inst::new(Op::CmdRemoveComp, 1, 100)),
        ] {
            let mut bad = code.clone();
            bad[index] = invalid;
            let bytes = encode(CapabilityMask::ECS_SYSTEMS, bad);
            let result = verify_module(&bytes, &limits);
            assert!(
                matches!(result, Err(VerifyError::InvalidOpcode { .. })),
                "{index}: {invalid:?}"
            );
        }
    }

    #[test]
    fn verifier_checks_attachment_and_field_operands() {
        let limits = VerifyLimits::default();
        for (type_id, init_fn_idx) in [(1, u16::MAX), (0, 2), (0, 0)] {
            let mut builder = component_builder();
            builder.add_function(
                "wrong_arity",
                FunctionFlags::EFFECT,
                0,
                0,
                0,
                vec![Inst::op(Op::Return)],
            );
            builder.add_blueprint(vec![
                BlueprintOp::SpawnWidget {
                    widget_id: mirui_schema::widget::WidgetId::View as u16,
                },
                BlueprintOp::AttachLocalComponent {
                    type_id,
                    init_fn_idx,
                },
                BlueprintOp::PopWidget,
                BlueprintOp::End,
            ]);
            assert_eq!(
                verify_module(&builder.encode(), &limits).unwrap_err(),
                VerifyError::InvalidBlueprint
            );
        }
        for op in [Op::LocalCompLoadField, Op::LocalCompStoreField] {
            for (type_id, field_idx) in [(1, 0), (0, 1)] {
                let mut builder = component_builder();
                let mut code = vec![Inst::new(Op::LoadLocal, 0, 0)];
                if op == Op::LocalCompStoreField {
                    code.push(Inst::op(Op::PushUnit));
                }
                code.push(Inst::new(op, field_idx, type_id));
                code.push(Inst::op(if op == Op::LocalCompStoreField {
                    Op::Return
                } else {
                    Op::ReturnVal
                }));
                builder.add_function("field_access", FunctionFlags::EFFECT, 1, 1, 2, code);
                assert_eq!(
                    verify_module(&builder.encode(), &limits).unwrap_err(),
                    VerifyError::InvalidLocalComponentField { type_id, field_idx }
                );
            }
        }
    }
}

#[cfg(test)]
mod module_event_format_tests {
    use super::*;
    use alloc::vec;
    use mirui_schema::api::RouteKind;

    fn with_event(builder: &mut ModuleBuilder, name: &str, slots: u8) -> u16 {
        let name_str_idx = builder.add_str(name);
        builder.add_module_event(ModuleEventSchema {
            name_str_idx,
            route: RouteKind::Notification,
            payload_slots: slots,
        })
    }

    #[test]
    fn declared_events_round_trip_and_bound_their_ops() {
        let limits = VerifyLimits::default();
        let emit = |slots: u8, index: u16| {
            let mut code = vec![Inst::op(Op::ReadSelfEntity)];
            code.extend((0..slots).map(|_| Inst::op(Op::PushTrue)));
            code.push(Inst::new(Op::CmdEmit, slots, index));
            code.push(Inst::new(Op::LoadEventSlot, 0, 9));
            code.push(Inst::op(Op::Pop));
            code.push(Inst::op(Op::Return));
            code
        };
        let encode = |code| {
            let mut builder = ModuleBuilder::new().with_capabilities(CapabilityMask::ECS_SYSTEMS);
            assert_eq!(with_event(&mut builder, "Ping", 0), 0);
            assert_eq!(with_event(&mut builder, "Wide", 6), 1);
            builder.add_function("fire", FunctionFlags::NONE, 0, 0, 8, code);
            builder.encode()
        };
        let bytes = encode(emit(6, 1));
        let view = verify_module(&bytes, &limits).unwrap();
        let events: Vec<_> = view.iter_module_events().map(Option::unwrap).collect();
        assert_eq!(events.len(), 2);
        assert_eq!(view.get_str(events[1].name_str_idx), Some("Wide"));
        assert_eq!(events[1].payload_slots, 6);
        // The payload width must match the declaration, the index must exist.
        for bad in [emit(5, 1), emit(0, 2)] {
            assert!(verify_module(&encode(bad), &limits).is_err());
        }

        let mut twice = ModuleBuilder::new();
        with_event(&mut twice, "Ping", 1);
        with_event(&mut twice, "Ping", 1);
        assert_eq!(
            verify_module(&twice.encode(), &limits).err(),
            Some(VerifyError::InvalidModuleEvent { index: 1 })
        );
    }

    #[test]
    fn declared_views_round_trip_and_are_checked() {
        let limits = VerifyLimits {
            allowed_capabilities: CapabilityMask::ALL,
            ..VerifyLimits::default()
        };
        let encode = |edit: &dyn Fn(&mut ViewSchema), params: u16| {
            let mut builder = ModuleBuilder::new().with_capabilities(
                CapabilityMask::UI_TREE
                    .union(CapabilityMask::MODELS)
                    .union(CapabilityMask::ECS_SYSTEMS),
            );
            let m = builder.add_model(
                "Counter",
                true,
                &[("value", ModelFieldSchema::FLAG_OBSERVED, Val::i32(0))],
            );
            let field_name = builder.add_str("counter");
            let component = builder.add_component(
                "Mark",
                vec![ComponentFieldSchema {
                    name_str_idx: field_name,
                    ty_tag: PLAIN_COMPONENT_FIELD,
                    default_val: Val::UNIT,
                    enum_hash: 0,
                }],
            );
            let slots = FunctionSlots {
                param_slots: params,
                ret_slots: 0,
                local_slots: params,
                max_stack: 1,
            };
            let paint = builder.add_function_slots(
                "mark",
                FunctionFlags::NONE,
                slots,
                vec![Inst::op(Op::Return)],
            );
            let name_str_idx = builder.add_str("Mark");
            let mut view = ViewSchema {
                name_str_idx,
                component,
                fn_idx: paint,
                priority: 70,
                invalidation: ViewSchema::LAYOUT,
                query_deps: vec![component],
                watches: vec![ViewModelWatch {
                    flags: 0,
                    source: 0,
                    model: m,
                    field: 0,
                }],
            };
            edit(&mut view);
            builder.add_view(view);
            builder.encode()
        };
        let bytes = encode(&|_| {}, 2);
        let view = verify_module(&bytes, &limits).unwrap();
        let views: Vec<_> = view.iter_views().map(Option::unwrap).collect();
        assert_eq!(views.len(), 1);
        assert_eq!(view.get_str(views[0].name_str_idx), Some("Mark"));
        assert_eq!(
            (views[0].priority, views[0].invalidation),
            (70, ViewSchema::LAYOUT)
        );
        assert_eq!(views[0].query_deps().collect::<Vec<_>>(), vec![0]);
        assert_eq!(
            views[0].watches().collect::<Vec<_>>(),
            vec![ViewModelWatch {
                flags: 0,
                source: 0,
                model: 0,
                field: 0,
            }]
        );
        // Replacing them keeps the rest.
        let none = replace_views(&bytes, &[]).unwrap();
        assert_eq!(
            verify_module(&none, &limits).unwrap().iter_views().count(),
            0
        );
        let schemas: Vec<_> = views.iter().map(|entry| entry.to_schema()).collect();
        assert_eq!(replace_views(&none, &schemas).unwrap(), bytes);

        let invalid = Some(VerifyError::InvalidView { index: 0 });
        // The function takes the context and the entity.
        assert_eq!(verify_module(&encode(&|_| {}, 1), &limits).err(), invalid);
        for bad in [
            &(|view: &mut ViewSchema| view.component = 1) as &dyn Fn(&mut ViewSchema),
            &|view| view.fn_idx = 1,
            &|view| view.invalidation = 2,
            &|view| view.name_str_idx = 900,
            &|view| view.query_deps.push(1),
            &|view| view.watches[0].flags = 1 << 7,
            &|view| view.watches[0].source = 1,
            &|view| view.watches[0].flags = ViewModelWatch::OPTIONAL,
            &|view| view.watches[0].model = 1,
            &|view| view.watches[0].field = 1,
            &|view| {
                view.watches[0].flags = ViewModelWatch::MODULE_MODEL | ViewModelWatch::OPTIONAL;
            },
        ] {
            assert_eq!(verify_module(&encode(bad, 2), &limits).err(), invalid);
        }
    }
}

#[cfg(test)]
mod component_handle_tests {
    use super::*;
    use crate::model::ModelSlotId;

    #[test]
    fn a_handle_field_holds_a_model_handle_as_a_plain_value() {
        let field = ComponentFieldSchema {
            name_str_idx: 0,
            ty_tag: ValTag::Handle as u8,
            enum_hash: 0,
            default_val: Val::UNIT,
        };
        assert!(field.accepts(ModelSlotId(3).handle(0)));
        assert!(field.accepts(ModelSlotId(3).handle(0x0001_0002)));
        assert!(!field.accepts(Val::handle(crate::val::HandleKind::StringSlot, 3)));
        assert!(!field.accepts(Val::i32(3)));
    }
}

#[cfg(test)]
mod access_tests {
    use super::*;
    use crate::Access;
    use alloc::vec::Vec;

    fn ops(access: Access) -> Vec<Op> {
        (0..=u8::MAX)
            .filter_map(Op::from_u8)
            .filter(|&op| op_access(Inst::new(op, 0, 0)) == access)
            .collect()
    }

    /// The opcodes that need more than reads, whatever their operands. A
    /// new opcode is classified in `op_access` before it compiles; these
    /// lists pin which class each one is in.
    #[test]
    fn every_opcode_is_classified() {
        assert_eq!(ops(Access::Model), [Op::ModelStoreField, Op::ModelCommit]);
        assert_eq!(
            ops(Access::Stage),
            [
                Op::CmdInsertEnchant,
                Op::CmdInsertLocalComp,
                Op::CmdRemoveComp,
                Op::CmdDespawn,
                Op::CmdEmit,
            ]
        );
        assert_eq!(
            ops(Access::World),
            [
                Op::ApplyProp,
                Op::ApplyTextScratch,
                Op::MountBlueprint,
                Op::SignalNew,
                Op::SignalSet,
                Op::LocalCompStoreField,
                Op::BuiltinCompStoreField,
                Op::SetupAddSystem,
                Op::SetupAddTimer,
                Op::MotionFromTransition,
                Op::MotionAdvance,
                Op::MotionRetire,
                Op::MotionSetMode,
                Op::SetupNewStyleSheet,
                Op::SetupAddStyleClass,
                Op::SetupInstallStyleSheet,
                Op::CanvasDraw,
            ]
        );
        // Operand-dependent: document edits and theme staging.
        let doc = |kind: DocumentOpKind| op_access(Inst::new(Op::DocumentOp, kind as u8, 0));
        assert_eq!(doc(DocumentOpKind::Text), Access::Read);
        assert_eq!(doc(DocumentOpKind::SetText), Access::World);
        let theme = |aux| op_access(Inst::new(Op::ThemeOp, aux, 0));
        assert_eq!((theme(0), theme(1)), (Access::Read, Access::Read));
        assert!((2..=4).all(|aux| theme(aux) == Access::World));
    }
}

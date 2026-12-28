//! Binary form of an [`ApiDescription`] for `mircc --extension <file>` and
//! zero-allocation streaming over `mirui-live`.
//!
//! [`encode`] and [`decode`] are lossless: `decode(&encode(d))` compares
//! equal to `d`, including the fingerprint. [`encode_window`] writes any byte
//! range of the exact same binary layout with zero heap allocations and
//! computes its IEEE CRC-32 in one pass.
//!
//! [`decode_checked`] validates input bounds, type nesting depth, list lengths,
//! decoded byte budget, trailing bytes, duplicate widgets, and fingerprint on
//! an owned representation before performing a single `'static` promotion, so
//! malformed inputs leak zero bytes.

#[cfg(feature = "alloc")]
use alloc::boxed::Box;
#[cfg(feature = "alloc")]
use alloc::string::String;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

#[cfg(feature = "alloc")]
use super::{
    AliasDesc, Caps, ComponentDesc, ComponentKind, ComposeDesc, Derives, EventDesc, FieldFlags,
    ImplDesc, ModelDesc, ModelFlags, ModuleDesc, Receiver, ResourceDesc, RouteKind, Shape,
    TraitDesc, TypeAliasDesc, TypePath, VariantDesc, WidgetDesc,
};
use super::{
    ApiDescription, ConstDesc, EventSourceDesc, FieldDesc, FnDesc, ParamDesc, ParamKind, PropDesc,
    TyRef, TypeDesc, TypeKind, TypeParamDesc,
};
#[cfg(feature = "alloc")]
use crate::widget::DefaultStyle;

const MAGIC: &[u8; 8] = b"MIRUIAPI";

/// Default upper bound on input `.mrapi` byte length (`1 MiB`, accommodating the full `mirui` manifest).
pub const MAX_WIRE_BYTES: usize = 1024 * 1024;
/// Default upper bound on recursive [`TyRef`] nesting depth.
pub const MAX_TY_DEPTH: usize = 32;
/// Default upper bound on elements in any single encoded list.
pub const MAX_LIST_LEN: usize = 4096;
/// Default upper bound on cumulative decoded string and collection bytes (`8 MiB`).
pub const MAX_DECODED_BYTES: usize = 8 * 1024 * 1024;

/// Safety limits enforced by [`decode_checked`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeLimits {
    pub max_wire_bytes: usize,
    pub max_ty_depth: usize,
    pub max_list_len: usize,
    pub max_decoded_bytes: usize,
}

impl DecodeLimits {
    pub const DEFAULT: Self = Self {
        max_wire_bytes: MAX_WIRE_BYTES,
        max_ty_depth: MAX_TY_DEPTH,
        max_list_len: MAX_LIST_LEN,
        max_decoded_bytes: MAX_DECODED_BYTES,
    };

    /// Stricter bounds for untrusted / remote third-party extension `.mrapi` imports (`256 KiB` wire / `2 MiB` decoded).
    pub const EXTENSION: Self = Self {
        max_wire_bytes: 256 * 1024,
        max_ty_depth: MAX_TY_DEPTH,
        max_list_len: MAX_LIST_LEN,
        max_decoded_bytes: 2 * 1024 * 1024,
    };
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    BadMagic,
    UnsupportedVersion(u16),
    Truncated,
    BadTag {
        what: &'static str,
        tag: u8,
    },
    BadUtf8,
    /// Two widgets in the description share the same name.
    DuplicateWidget,
    /// The stored fingerprint does not match the decoded contents.
    Fingerprint,
    TrailingBytes,
    InputTooLarge {
        len: usize,
        max: usize,
    },
    NestingTooDeep {
        max: usize,
    },
    ListTooLong {
        len: usize,
        max: usize,
    },
    BudgetExceeded {
        max: usize,
    },
}

/// Summary of one zero-allocation [`encode_window`] pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowResult {
    /// Total serialized length of the [`ApiDescription`] in bytes.
    pub total_len: u32,
    /// Standard IEEE CRC-32 checksum over the complete serialized bytes.
    pub crc32: u32,
    /// Number of bytes written into `dst` starting at `offset`.
    pub written: usize,
}

// ---------------------------------------------------------------------------
// streaming encoding (pure `#![no_std]`, zero alloc)
// ---------------------------------------------------------------------------

trait ByteSink {
    fn write_bytes(&mut self, bytes: &[u8]);
}

#[cfg(feature = "alloc")]
struct VecSink(Vec<u8>);

#[cfg(feature = "alloc")]
impl ByteSink for VecSink {
    #[inline]
    fn write_bytes(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

struct WindowSink<'a> {
    offset: usize,
    dst: &'a mut [u8],
    written: usize,
    total: usize,
    crc: u32,
}

impl WindowSink<'_> {
    fn new(offset: u32, dst: &mut [u8]) -> WindowSink<'_> {
        WindowSink {
            offset: offset as usize,
            dst,
            written: 0,
            total: 0,
            crc: u32::MAX,
        }
    }
}

#[inline]
fn update_crc32(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= u32::from(b);
        let mut i = 0;
        while i < 8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            i += 1;
        }
    }
    crc
}

impl ByteSink for WindowSink<'_> {
    fn write_bytes(&mut self, bytes: &[u8]) {
        let end = self.total.saturating_add(bytes.len());
        let window_end = self.offset.saturating_add(self.dst.len());
        let left = self.offset.max(self.total);
        let right = window_end.min(end);
        if left < right {
            let dst_start = left - self.offset;
            let dst_end = right - self.offset;
            let src_start = left - self.total;
            let src_end = right - self.total;
            self.dst[dst_start..dst_end].copy_from_slice(&bytes[src_start..src_end]);
            if dst_end > self.written {
                self.written = dst_end;
            }
        }
        self.total = end;
        self.crc = update_crc32(self.crc, bytes);
    }
}

struct W<S>(S);

impl<S: ByteSink> W<S> {
    fn bytes(&mut self, data: &[u8]) {
        self.0.write_bytes(data);
    }
    fn u8(&mut self, v: u8) {
        self.bytes(&[v]);
    }
    fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }
    fn bool(&mut self, v: bool) {
        self.u8(v as u8);
    }
    fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.bytes(s.as_bytes());
    }
    fn opt_str(&mut self, s: Option<&str>) {
        match s {
            Some(s) => {
                self.u8(1);
                self.str(s);
            }
            None => self.u8(0),
        }
    }
    fn list<T>(&mut self, items: &[T], mut f: impl FnMut(&mut Self, &T)) {
        self.u32(items.len() as u32);
        for item in items {
            f(self, item);
        }
    }

    fn ty(&mut self, t: &TyRef) {
        match t {
            TyRef::Unit => self.u8(0),
            TyRef::Bool => self.u8(1),
            TyRef::Char => self.u8(2),
            TyRef::I8 => self.u8(3),
            TyRef::I16 => self.u8(4),
            TyRef::I32 => self.u8(5),
            TyRef::I64 => self.u8(6),
            TyRef::Isize => self.u8(7),
            TyRef::U8 => self.u8(8),
            TyRef::U16 => self.u8(9),
            TyRef::U32 => self.u8(10),
            TyRef::U64 => self.u8(11),
            TyRef::Usize => self.u8(12),
            TyRef::F32 => self.u8(13),
            TyRef::F64 => self.u8(14),
            TyRef::Str => self.u8(15),
            TyRef::String => self.u8(16),
            TyRef::Named(p) => {
                self.u8(17);
                self.str(p.namespace);
                self.str(p.name);
                self.list(p.args, |w, t| w.ty(t));
            }
            TyRef::Option(t) => {
                self.u8(18);
                self.ty(t);
            }
            TyRef::Result(a, b) => {
                self.u8(19);
                self.ty(a);
                self.ty(b);
            }
            TyRef::Tuple(list) => {
                self.u8(20);
                self.list(list, |w, t| w.ty(t));
            }
            TyRef::Array(t, n) => {
                self.u8(21);
                self.ty(t);
                self.u32(*n);
            }
            TyRef::Slice(t) => {
                self.u8(22);
                self.ty(t);
            }
            TyRef::Ref(t) => {
                self.u8(23);
                self.ty(t);
            }
            TyRef::RefMut(t) => {
                self.u8(24);
                self.ty(t);
            }
            TyRef::Vec(t) => {
                self.u8(25);
                self.ty(t);
            }
            TyRef::BoundedVec(t, n) => {
                self.u8(26);
                self.ty(t);
                self.u32(*n);
            }
            TyRef::FnPtr(args, ret) => {
                self.u8(27);
                self.list(args, |w, t| w.ty(t));
                self.ty(ret);
            }
            TyRef::Closure(args, ret) => {
                self.u8(28);
                self.list(args, |w, t| w.ty(t));
                self.ty(ret);
            }
            TyRef::Generic(n) => {
                self.u8(29);
                self.u8(*n);
            }
            TyRef::Into(t) => {
                self.u8(30);
                self.ty(t);
            }
            TyRef::Param(n) => {
                self.u8(31);
                self.u8(*n);
            }
            TyRef::IntoIter(t) => {
                self.u8(32);
                self.ty(t);
            }
            TyRef::Cow(t) => {
                self.u8(33);
                self.ty(t);
            }
        }
    }

    fn fields(&mut self, list: &[FieldDesc]) {
        self.list(list, |w, f| {
            w.str(f.name);
            w.ty(&f.ty);
            w.u8(f.flags.0);
        });
    }

    fn params(&mut self, list: &[ParamDesc]) {
        self.list(list, |w, p| {
            w.str(p.name);
            w.ty(&p.ty);
        });
    }

    fn props(&mut self, list: &[PropDesc]) {
        self.list(list, |w, p| {
            w.str(p.name);
            w.ty(&p.ty);
            w.bool(p.reactive);
            w.bool(p.responsive);
            w.u8(p.effect_role as u8);
        });
    }

    fn fn_desc(&mut self, f: &FnDesc) {
        self.str(f.name);
        self.u8(f.receiver as u8);
        self.params(f.params);
        self.ty(&f.ret);
        self.u8(f.caps.0);
        self.bool(f.is_const);
        self.type_params(f.erased);
    }

    fn fns(&mut self, list: &[FnDesc]) {
        self.list(list, |w, f| w.fn_desc(f));
    }

    fn type_params(&mut self, list: &[TypeParamDesc]) {
        self.list(list, |w, g| {
            w.str(g.name);
            match g.kind {
                ParamKind::Value { eq, ord } => {
                    w.u8(0);
                    w.bool(eq);
                    w.bool(ord);
                }
                ParamKind::Model => w.u8(1),
            }
        });
    }

    fn consts(&mut self, list: &[ConstDesc]) {
        self.list(list, |w, c| {
            w.str(c.name);
            w.ty(&c.ty);
            w.bool(c.is_static);
        });
    }

    fn type_desc(&mut self, t: &TypeDesc) {
        self.str(t.name);
        self.type_params(t.generics);
        self.u16(t.derives.0);
        match t.kind {
            TypeKind::Struct { shape, fields } => {
                self.u8(0);
                self.u8(shape as u8);
                self.fields(fields);
            }
            TypeKind::Enum { variants } => {
                self.u8(1);
                self.list(variants, |w, v| {
                    w.str(v.name);
                    w.u64(v.discriminant as u64);
                    w.u8(v.shape as u8);
                    w.fields(v.fields);
                });
            }
            TypeKind::Opaque { slots } => {
                self.u8(2);
                self.u16(slots);
            }
            TypeKind::Packed { slots, fields } => {
                self.u8(3);
                self.u16(slots);
                self.fields(fields);
            }
        }
    }

    fn api_description(&mut self, d: &ApiDescription) {
        self.bytes(MAGIC);
        self.u16(super::API_FORMAT_VERSION);
        self.str(d.namespace);
        self.str(d.mount);
        self.u32(d.version);
        self.u64(d.fingerprint);
        self.list(d.types, |w, t| w.type_desc(t));
        self.list(d.impls, |w, i| {
            w.ty(&i.self_ty);
            w.opt_str(i.trait_name);
            w.consts(i.consts);
            w.fns(i.fns);
        });
        self.list(d.modules, |w, m| {
            w.str(m.path);
            w.consts(m.consts);
            w.fns(m.fns);
        });
        self.list(d.aliases, |w, a| {
            w.str(a.path);
            w.opt_str(a.namespace);
            w.str(a.target);
        });
        self.list(d.type_aliases, |w, a| {
            w.str(a.module);
            w.str(a.name);
            w.list(a.params, |w, p| w.str(p));
            w.ty(&a.target);
        });
        self.list(d.resources, |w, r| {
            w.ty(&r.ty);
            w.bool(r.writable);
            w.bool(r.notify);
        });
        self.fns(d.commands);
        self.list(d.events, |w, e| {
            w.str(e.name);
            w.ty(&e.payload);
            w.u8(e.route as u8);
            w.ty(&e.result);
            w.params(e.options);
            w.bool(e.emittable);
            w.u8(e.source.tag());
            if let EventSourceDesc::Widget(name) = e.source {
                w.str(name);
            }
            w.bool(e.gesture);
        });
        self.list(d.widgets, |w, x| {
            w.str(x.name);
            w.u8(x.default_style as u8);
            w.bool(x.can_spawn);
            w.bool(x.can_insert);
            w.props(x.props);
        });
        self.props(d.common_props);
        self.list(d.components, |w, c| {
            w.str(c.name);
            w.u8(c.kind as u8);
            w.params(c.params);
            w.fns(c.builders);
            w.bool(c.supports_id_ref);
            w.bool(c.run_before_props);
            w.fields(c.fields);
        });
        self.list(d.models, |w, m| {
            w.str(m.name);
            w.type_params(m.generics);
            w.fields(m.fields);
            w.fns(m.methods);
            w.fns(m.constructors);
            w.fns(m.prepared);
            w.u8(m.flags.0);
        });
        self.list(d.composes, |w, c| {
            w.str(c.name);
            w.params(c.params);
        });
        self.list(d.traits, |w, t| {
            w.str(t.name);
            w.list(t.assoc_types, |w, a| w.str(a));
            w.fns(t.methods);
        });
    }
}

/// Serialize a byte window of `d` starting at `offset` directly into `dst`
/// with zero heap allocations, computing total serialized length and IEEE CRC-32
/// over the complete description.
pub fn encode_window(d: &ApiDescription, offset: u32, dst: &mut [u8]) -> WindowResult {
    let mut w = W(WindowSink::new(offset, dst));
    w.api_description(d);
    WindowResult {
        total_len: w.0.total as u32,
        crc32: !w.0.crc,
        written: w.0.written,
    }
}

/// Serialize a description into an owned byte vector.
#[cfg(feature = "alloc")]
pub fn encode(d: &ApiDescription) -> Vec<u8> {
    let mut w = W(VecSink(Vec::new()));
    w.api_description(d);
    w.0.0
}

// ---------------------------------------------------------------------------
// owned intermediate tree & zero-leak decoding (`alloc`)
// ---------------------------------------------------------------------------

#[cfg(feature = "alloc")]
mod owned {
    use super::*;

    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

    #[inline]
    fn fnv_byte(h: u64, b: u8) -> u64 {
        (h ^ u64::from(b)).wrapping_mul(FNV_PRIME)
    }

    fn fnv_u16(h: u64, v: u16) -> u64 {
        let b = v.to_le_bytes();
        fnv_byte(fnv_byte(h, b[0]), b[1])
    }

    fn fnv_u32(mut h: u64, v: u32) -> u64 {
        for b in v.to_le_bytes() {
            h = fnv_byte(h, b);
        }
        h
    }

    fn fnv_u64(h: u64, v: u64) -> u64 {
        fnv_u32(fnv_u32(h, v as u32), (v >> 32) as u32)
    }

    fn fnv_bool(h: u64, v: bool) -> u64 {
        fnv_byte(h, v as u8)
    }

    fn fnv_str(mut h: u64, s: &str) -> u64 {
        h = fnv_u32(h, s.len() as u32);
        for &b in s.as_bytes() {
            h = fnv_byte(h, b);
        }
        h
    }

    fn fnv_opt_str(h: u64, s: Option<&str>) -> u64 {
        match s {
            Some(s) => fnv_str(fnv_byte(h, 1), s),
            None => fnv_byte(h, 0),
        }
    }

    fn leak_str(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }

    fn leak_slice<T>(v: Vec<T>) -> &'static [T] {
        Box::leak(v.into_boxed_slice())
    }

    fn leak_one<T>(v: T) -> &'static T {
        Box::leak(Box::new(v))
    }

    pub(super) struct OwnedTypePath {
        pub namespace: String,
        pub name: String,
        pub args: Vec<OwnedTyRef>,
    }

    pub(super) enum OwnedTyRef {
        Unit,
        Bool,
        Char,
        I8,
        I16,
        I32,
        I64,
        Isize,
        U8,
        U16,
        U32,
        U64,
        Usize,
        F32,
        F64,
        Str,
        String,
        Named(OwnedTypePath),
        Option(Box<OwnedTyRef>),
        Result(Box<OwnedTyRef>, Box<OwnedTyRef>),
        Tuple(Vec<OwnedTyRef>),
        Array(Box<OwnedTyRef>, u32),
        Slice(Box<OwnedTyRef>),
        Ref(Box<OwnedTyRef>),
        RefMut(Box<OwnedTyRef>),
        Vec(Box<OwnedTyRef>),
        BoundedVec(Box<OwnedTyRef>, u32),
        FnPtr(Vec<OwnedTyRef>, Box<OwnedTyRef>),
        Closure(Vec<OwnedTyRef>, Box<OwnedTyRef>),
        Generic(u8),
        Into(Box<OwnedTyRef>),
        Param(u8),
        IntoIter(Box<OwnedTyRef>),
        Cow(Box<OwnedTyRef>),
    }

    impl OwnedTyRef {
        fn hash(&self, h: u64) -> u64 {
            match self {
                Self::Unit => fnv_byte(h, 0),
                Self::Bool => fnv_byte(h, 1),
                Self::Char => fnv_byte(h, 2),
                Self::I8 => fnv_byte(h, 3),
                Self::I16 => fnv_byte(h, 4),
                Self::I32 => fnv_byte(h, 5),
                Self::I64 => fnv_byte(h, 6),
                Self::Isize => fnv_byte(h, 7),
                Self::U8 => fnv_byte(h, 8),
                Self::U16 => fnv_byte(h, 9),
                Self::U32 => fnv_byte(h, 10),
                Self::U64 => fnv_byte(h, 11),
                Self::Usize => fnv_byte(h, 12),
                Self::F32 => fnv_byte(h, 13),
                Self::F64 => fnv_byte(h, 14),
                Self::Str => fnv_byte(h, 15),
                Self::String => fnv_byte(h, 16),
                Self::Named(p) => {
                    let h = fnv_str(fnv_str(fnv_byte(h, 17), &p.namespace), &p.name);
                    hash_tys(h, &p.args)
                }
                Self::Option(t) => t.hash(fnv_byte(h, 18)),
                Self::Result(a, b) => b.hash(a.hash(fnv_byte(h, 19))),
                Self::Tuple(list) => hash_tys(fnv_byte(h, 20), list),
                Self::Array(t, n) => fnv_u32(t.hash(fnv_byte(h, 21)), *n),
                Self::Slice(t) => t.hash(fnv_byte(h, 22)),
                Self::Ref(t) => t.hash(fnv_byte(h, 23)),
                Self::RefMut(t) => t.hash(fnv_byte(h, 24)),
                Self::Vec(t) => t.hash(fnv_byte(h, 25)),
                Self::BoundedVec(t, n) => fnv_u32(t.hash(fnv_byte(h, 26)), *n),
                Self::FnPtr(args, ret) => ret.hash(hash_tys(fnv_byte(h, 27), args)),
                Self::Closure(args, ret) => ret.hash(hash_tys(fnv_byte(h, 28), args)),
                Self::Generic(n) => fnv_byte(fnv_byte(h, 29), *n),
                Self::Into(t) => t.hash(fnv_byte(h, 30)),
                Self::Param(n) => fnv_byte(fnv_byte(h, 31), *n),
                Self::IntoIter(t) => t.hash(fnv_byte(h, 32)),
                Self::Cow(t) => t.hash(fnv_byte(h, 33)),
            }
        }

        fn leak(self) -> TyRef {
            match self {
                Self::Unit => TyRef::Unit,
                Self::Bool => TyRef::Bool,
                Self::Char => TyRef::Char,
                Self::I8 => TyRef::I8,
                Self::I16 => TyRef::I16,
                Self::I32 => TyRef::I32,
                Self::I64 => TyRef::I64,
                Self::Isize => TyRef::Isize,
                Self::U8 => TyRef::U8,
                Self::U16 => TyRef::U16,
                Self::U32 => TyRef::U32,
                Self::U64 => TyRef::U64,
                Self::Usize => TyRef::Usize,
                Self::F32 => TyRef::F32,
                Self::F64 => TyRef::F64,
                Self::Str => TyRef::Str,
                Self::String => TyRef::String,
                Self::Named(p) => TyRef::Named(TypePath {
                    namespace: leak_str(p.namespace),
                    name: leak_str(p.name),
                    args: leak_slice(p.args.into_iter().map(Self::leak).collect()),
                }),
                Self::Option(t) => TyRef::Option(leak_one(t.leak())),
                Self::Result(a, b) => TyRef::Result(leak_one(a.leak()), leak_one(b.leak())),
                Self::Tuple(list) => {
                    TyRef::Tuple(leak_slice(list.into_iter().map(Self::leak).collect()))
                }
                Self::Array(t, n) => TyRef::Array(leak_one(t.leak()), n),
                Self::Slice(t) => TyRef::Slice(leak_one(t.leak())),
                Self::Ref(t) => TyRef::Ref(leak_one(t.leak())),
                Self::RefMut(t) => TyRef::RefMut(leak_one(t.leak())),
                Self::Vec(t) => TyRef::Vec(leak_one(t.leak())),
                Self::BoundedVec(t, n) => TyRef::BoundedVec(leak_one(t.leak()), n),
                Self::FnPtr(args, ret) => TyRef::FnPtr(
                    leak_slice(args.into_iter().map(Self::leak).collect()),
                    leak_one(ret.leak()),
                ),
                Self::Closure(args, ret) => TyRef::Closure(
                    leak_slice(args.into_iter().map(Self::leak).collect()),
                    leak_one(ret.leak()),
                ),
                Self::Generic(n) => TyRef::Generic(n),
                Self::Into(t) => TyRef::Into(leak_one(t.leak())),
                Self::Param(n) => TyRef::Param(n),
                Self::IntoIter(t) => TyRef::IntoIter(leak_one(t.leak())),
                Self::Cow(t) => TyRef::Cow(leak_one(t.leak())),
            }
        }
    }

    fn hash_tys(mut h: u64, list: &[OwnedTyRef]) -> u64 {
        h = fnv_u32(h, list.len() as u32);
        for t in list {
            h = t.hash(h);
        }
        h
    }

    pub(super) struct OwnedFieldDesc {
        pub name: String,
        pub ty: OwnedTyRef,
        pub flags: FieldFlags,
    }

    pub(super) struct OwnedVariantDesc {
        pub name: String,
        pub discriminant: i64,
        pub shape: Shape,
        pub fields: Vec<OwnedFieldDesc>,
    }

    pub(super) enum OwnedTypeKind {
        Struct {
            shape: Shape,
            fields: Vec<OwnedFieldDesc>,
        },
        Enum {
            variants: Vec<OwnedVariantDesc>,
        },
        Opaque {
            slots: u16,
        },
        Packed {
            slots: u16,
            fields: Vec<OwnedFieldDesc>,
        },
    }

    pub(super) struct OwnedTypeParamDesc {
        pub name: String,
        pub kind: ParamKind,
    }

    pub(super) struct OwnedTypeDesc {
        pub name: String,
        pub generics: Vec<OwnedTypeParamDesc>,
        pub kind: OwnedTypeKind,
        pub derives: Derives,
    }

    pub(super) struct OwnedParamDesc {
        pub name: String,
        pub ty: OwnedTyRef,
    }

    pub(super) struct OwnedFnDesc {
        pub name: String,
        pub receiver: Receiver,
        pub params: Vec<OwnedParamDesc>,
        pub ret: OwnedTyRef,
        pub caps: Caps,
        pub is_const: bool,
        pub erased: Vec<OwnedTypeParamDesc>,
    }

    pub(super) struct OwnedConstDesc {
        pub name: String,
        pub ty: OwnedTyRef,
        pub is_static: bool,
    }

    pub(super) struct OwnedImplDesc {
        pub self_ty: OwnedTyRef,
        pub trait_name: Option<String>,
        pub consts: Vec<OwnedConstDesc>,
        pub fns: Vec<OwnedFnDesc>,
    }

    pub(super) struct OwnedModuleDesc {
        pub path: String,
        pub consts: Vec<OwnedConstDesc>,
        pub fns: Vec<OwnedFnDesc>,
    }

    pub(super) struct OwnedAliasDesc {
        pub path: String,
        pub namespace: Option<String>,
        pub target: String,
    }

    pub(super) struct OwnedTypeAliasDesc {
        pub module: String,
        pub name: String,
        pub params: Vec<String>,
        pub target: OwnedTyRef,
    }

    pub(super) struct OwnedResourceDesc {
        pub ty: OwnedTyRef,
        pub writable: bool,
        pub notify: bool,
    }

    pub(super) enum OwnedEventSourceDesc {
        Entity,
        Layout,
        Scroll,
        Input,
        App,
        Widget(String),
    }

    impl OwnedEventSourceDesc {
        fn tag(&self) -> u8 {
            match self {
                Self::Entity => 0,
                Self::Layout => 1,
                Self::Scroll => 2,
                Self::Input => 3,
                Self::App => 4,
                Self::Widget(_) => 5,
            }
        }
    }

    pub(super) struct OwnedEventDesc {
        pub name: String,
        pub payload: OwnedTyRef,
        pub route: RouteKind,
        pub result: OwnedTyRef,
        pub options: Vec<OwnedParamDesc>,
        pub emittable: bool,
        pub source: OwnedEventSourceDesc,
        pub gesture: bool,
    }

    pub(super) struct OwnedPropDesc {
        pub name: String,
        pub ty: OwnedTyRef,
        pub reactive: bool,
        pub responsive: bool,
        pub effect_role: crate::prop::PropertyEffectRole,
    }

    pub(super) struct OwnedWidgetDesc {
        pub name: String,
        pub default_style: DefaultStyle,
        pub can_spawn: bool,
        pub can_insert: bool,
        pub props: Vec<OwnedPropDesc>,
    }

    pub(super) struct OwnedComponentDesc {
        pub name: String,
        pub kind: ComponentKind,
        pub params: Vec<OwnedParamDesc>,
        pub builders: Vec<OwnedFnDesc>,
        pub supports_id_ref: bool,
        pub run_before_props: bool,
        pub fields: Vec<OwnedFieldDesc>,
    }

    pub(super) struct OwnedModelDesc {
        pub name: String,
        pub generics: Vec<OwnedTypeParamDesc>,
        pub fields: Vec<OwnedFieldDesc>,
        pub methods: Vec<OwnedFnDesc>,
        pub constructors: Vec<OwnedFnDesc>,
        pub prepared: Vec<OwnedFnDesc>,
        pub flags: ModelFlags,
    }

    pub(super) struct OwnedComposeDesc {
        pub name: String,
        pub params: Vec<OwnedParamDesc>,
    }

    pub(super) struct OwnedTraitDesc {
        pub name: String,
        pub assoc_types: Vec<String>,
        pub methods: Vec<OwnedFnDesc>,
    }

    pub(super) struct OwnedApiDescription {
        pub namespace: String,
        pub mount: String,
        pub version: u32,
        pub fingerprint: u64,
        pub types: Vec<OwnedTypeDesc>,
        pub impls: Vec<OwnedImplDesc>,
        pub modules: Vec<OwnedModuleDesc>,
        pub aliases: Vec<OwnedAliasDesc>,
        pub type_aliases: Vec<OwnedTypeAliasDesc>,
        pub resources: Vec<OwnedResourceDesc>,
        pub commands: Vec<OwnedFnDesc>,
        pub events: Vec<OwnedEventDesc>,
        pub widgets: Vec<OwnedWidgetDesc>,
        pub common_props: Vec<OwnedPropDesc>,
        pub components: Vec<OwnedComponentDesc>,
        pub models: Vec<OwnedModelDesc>,
        pub composes: Vec<OwnedComposeDesc>,
        pub traits: Vec<OwnedTraitDesc>,
    }

    fn hash_fields(mut h: u64, list: &[OwnedFieldDesc]) -> u64 {
        h = fnv_u32(h, list.len() as u32);
        for f in list {
            h = fnv_byte(f.ty.hash(fnv_str(h, &f.name)), f.flags.0);
        }
        h
    }

    fn hash_params(mut h: u64, list: &[OwnedParamDesc]) -> u64 {
        h = fnv_u32(h, list.len() as u32);
        for p in list {
            h = p.ty.hash(fnv_str(h, &p.name));
        }
        h
    }

    fn hash_type_params(mut h: u64, list: &[OwnedTypeParamDesc]) -> u64 {
        h = fnv_u32(h, list.len() as u32);
        for g in list {
            h = fnv_str(h, &g.name);
            h = match g.kind {
                ParamKind::Value { eq, ord } => {
                    fnv_byte(fnv_byte(fnv_byte(h, 0), eq as u8), ord as u8)
                }
                ParamKind::Model => fnv_byte(h, 1),
            };
        }
        h
    }

    fn hash_fn_desc(mut h: u64, f: &OwnedFnDesc) -> u64 {
        h = fnv_str(h, &f.name);
        h = fnv_byte(h, f.receiver as u8);
        h = hash_params(h, &f.params);
        h = f.ret.hash(h);
        h = fnv_byte(h, f.caps.0);
        h = fnv_bool(h, f.is_const);
        hash_type_params(h, &f.erased)
    }

    fn hash_fns(mut h: u64, list: &[OwnedFnDesc]) -> u64 {
        h = fnv_u32(h, list.len() as u32);
        for f in list {
            h = hash_fn_desc(h, f);
        }
        h
    }

    fn hash_consts(mut h: u64, list: &[OwnedConstDesc]) -> u64 {
        h = fnv_u32(h, list.len() as u32);
        for c in list {
            h = fnv_bool(c.ty.hash(fnv_str(h, &c.name)), c.is_static);
        }
        h
    }

    fn hash_props(mut h: u64, list: &[OwnedPropDesc]) -> u64 {
        h = fnv_u32(h, list.len() as u32);
        for p in list {
            h = p.ty.hash(fnv_str(h, &p.name));
            h = fnv_bool(fnv_bool(h, p.reactive), p.responsive);
            h = fnv_byte(h, p.effect_role as u8);
        }
        h
    }

    impl OwnedApiDescription {
        pub(super) fn has_duplicate_widget(&self) -> bool {
            for i in 0..self.widgets.len() {
                let name = &self.widgets[i].name;
                for j in 0..i {
                    if &self.widgets[j].name == name {
                        return true;
                    }
                }
            }
            false
        }

        pub(super) fn compute_fingerprint(&self) -> u64 {
            let mut h = fnv_u16(FNV_OFFSET_BASIS, super::super::API_FORMAT_VERSION);
            h = fnv_str(h, &self.namespace);
            h = fnv_str(h, &self.mount);
            h = fnv_u32(h, self.version);

            h = fnv_u32(h, self.types.len() as u32);
            for t in &self.types {
                h = fnv_str(h, &t.name);
                h = hash_type_params(h, &t.generics);
                h = fnv_u16(h, t.derives.0);
                h = match &t.kind {
                    OwnedTypeKind::Struct { shape, fields } => {
                        hash_fields(fnv_byte(fnv_byte(h, 0), *shape as u8), fields)
                    }
                    OwnedTypeKind::Enum { variants } => {
                        let mut h = fnv_u32(fnv_byte(h, 1), variants.len() as u32);
                        for v in variants {
                            h = fnv_str(h, &v.name);
                            h = fnv_u64(h, v.discriminant as u64);
                            h = fnv_byte(h, v.shape as u8);
                            h = hash_fields(h, &v.fields);
                        }
                        h
                    }
                    OwnedTypeKind::Opaque { slots } => fnv_u16(fnv_byte(h, 2), *slots),
                    OwnedTypeKind::Packed { slots, fields } => {
                        hash_fields(fnv_u16(fnv_byte(h, 3), *slots), fields)
                    }
                };
            }

            h = fnv_u32(h, self.impls.len() as u32);
            for i in &self.impls {
                h = i.self_ty.hash(h);
                h = fnv_opt_str(h, i.trait_name.as_deref());
                h = hash_consts(h, &i.consts);
                h = hash_fns(h, &i.fns);
            }

            h = fnv_u32(h, self.modules.len() as u32);
            for m in &self.modules {
                h = fnv_str(h, &m.path);
                h = hash_consts(h, &m.consts);
                h = hash_fns(h, &m.fns);
            }

            h = fnv_u32(h, self.aliases.len() as u32);
            for a in &self.aliases {
                h = fnv_str(
                    fnv_opt_str(fnv_str(h, &a.path), a.namespace.as_deref()),
                    &a.target,
                );
            }

            h = fnv_u32(h, self.type_aliases.len() as u32);
            for a in &self.type_aliases {
                h = fnv_str(fnv_str(h, &a.module), &a.name);
                h = fnv_u32(h, a.params.len() as u32);
                for p in &a.params {
                    h = fnv_str(h, p);
                }
                h = a.target.hash(h);
            }

            h = fnv_u32(h, self.resources.len() as u32);
            for r in &self.resources {
                h = fnv_bool(fnv_bool(r.ty.hash(h), r.writable), r.notify);
            }

            h = hash_fns(h, &self.commands);

            h = fnv_u32(h, self.events.len() as u32);
            for e in &self.events {
                h = fnv_str(h, &e.name);
                h = e.payload.hash(h);
                h = fnv_byte(h, e.route as u8);
                h = e.result.hash(h);
                h = hash_params(h, &e.options);
                h = fnv_bool(h, e.emittable);
                h = fnv_byte(h, e.source.tag());
                if let OwnedEventSourceDesc::Widget(name) = &e.source {
                    h = fnv_str(h, name);
                }
                h = fnv_bool(h, e.gesture);
            }

            h = fnv_u32(h, self.widgets.len() as u32);
            for w in &self.widgets {
                h = fnv_str(h, &w.name);
                h = fnv_byte(h, w.default_style as u8);
                h = fnv_bool(h, w.can_spawn);
                h = fnv_bool(h, w.can_insert);
                h = hash_props(h, &w.props);
            }

            h = hash_props(h, &self.common_props);

            h = fnv_u32(h, self.components.len() as u32);
            for c in &self.components {
                h = fnv_str(h, &c.name);
                h = fnv_byte(h, c.kind as u8);
                h = hash_params(h, &c.params);
                h = hash_fns(h, &c.builders);
                h = hash_fields(
                    fnv_bool(fnv_bool(h, c.supports_id_ref), c.run_before_props),
                    &c.fields,
                );
            }

            h = fnv_u32(h, self.models.len() as u32);
            for m in &self.models {
                h = hash_fns(
                    hash_fields(
                        hash_type_params(fnv_str(h, &m.name), &m.generics),
                        &m.fields,
                    ),
                    &m.methods,
                );
                h = fnv_byte(
                    hash_fns(hash_fns(h, &m.constructors), &m.prepared),
                    m.flags.0,
                );
            }

            h = fnv_u32(h, self.composes.len() as u32);
            for c in &self.composes {
                h = hash_params(fnv_str(h, &c.name), &c.params);
            }

            if !self.traits.is_empty() {
                h = fnv_u32(h, self.traits.len() as u32);
                for t in &self.traits {
                    h = fnv_u32(fnv_str(h, &t.name), t.assoc_types.len() as u32);
                    for a in &t.assoc_types {
                        h = fnv_str(h, a);
                    }
                    h = hash_fns(h, &t.methods);
                }
            }

            h
        }

        pub(super) fn leak_static(self) -> &'static ApiDescription {
            fn leak_fields(list: Vec<OwnedFieldDesc>) -> &'static [FieldDesc] {
                leak_slice(
                    list.into_iter()
                        .map(|f| FieldDesc {
                            name: leak_str(f.name),
                            ty: f.ty.leak(),
                            flags: f.flags,
                        })
                        .collect(),
                )
            }
            fn leak_params(list: Vec<OwnedParamDesc>) -> &'static [ParamDesc] {
                leak_slice(
                    list.into_iter()
                        .map(|p| ParamDesc {
                            name: leak_str(p.name),
                            ty: p.ty.leak(),
                        })
                        .collect(),
                )
            }
            fn leak_type_params(list: Vec<OwnedTypeParamDesc>) -> &'static [TypeParamDesc] {
                leak_slice(
                    list.into_iter()
                        .map(|g| TypeParamDesc {
                            name: leak_str(g.name),
                            kind: g.kind,
                        })
                        .collect(),
                )
            }
            fn leak_consts(list: Vec<OwnedConstDesc>) -> &'static [ConstDesc] {
                leak_slice(
                    list.into_iter()
                        .map(|c| ConstDesc {
                            name: leak_str(c.name),
                            ty: c.ty.leak(),
                            is_static: c.is_static,
                        })
                        .collect(),
                )
            }
            fn leak_fns(list: Vec<OwnedFnDesc>) -> &'static [FnDesc] {
                leak_slice(
                    list.into_iter()
                        .map(|f| FnDesc {
                            name: leak_str(f.name),
                            receiver: f.receiver,
                            params: leak_params(f.params),
                            ret: f.ret.leak(),
                            caps: f.caps,
                            is_const: f.is_const,
                            erased: leak_type_params(f.erased),
                        })
                        .collect(),
                )
            }
            fn leak_props(list: Vec<OwnedPropDesc>) -> &'static [PropDesc] {
                leak_slice(
                    list.into_iter()
                        .map(|p| PropDesc {
                            name: leak_str(p.name),
                            ty: p.ty.leak(),
                            reactive: p.reactive,
                            responsive: p.responsive,
                            effect_role: p.effect_role,
                        })
                        .collect(),
                )
            }

            let desc = ApiDescription {
                namespace: leak_str(self.namespace),
                mount: leak_str(self.mount),
                version: self.version,
                fingerprint: self.fingerprint,
                types: leak_slice(
                    self.types
                        .into_iter()
                        .map(|t| TypeDesc {
                            name: leak_str(t.name),
                            generics: leak_type_params(t.generics),
                            kind: match t.kind {
                                OwnedTypeKind::Struct { shape, fields } => TypeKind::Struct {
                                    shape,
                                    fields: leak_fields(fields),
                                },
                                OwnedTypeKind::Enum { variants } => TypeKind::Enum {
                                    variants: leak_slice(
                                        variants
                                            .into_iter()
                                            .map(|v| VariantDesc {
                                                name: leak_str(v.name),
                                                discriminant: v.discriminant,
                                                shape: v.shape,
                                                fields: leak_fields(v.fields),
                                            })
                                            .collect(),
                                    ),
                                },
                                OwnedTypeKind::Opaque { slots } => TypeKind::Opaque { slots },
                                OwnedTypeKind::Packed { slots, fields } => TypeKind::Packed {
                                    slots,
                                    fields: leak_fields(fields),
                                },
                            },
                            derives: t.derives,
                        })
                        .collect(),
                ),
                impls: leak_slice(
                    self.impls
                        .into_iter()
                        .map(|i| ImplDesc {
                            self_ty: i.self_ty.leak(),
                            trait_name: i.trait_name.map(leak_str),
                            consts: leak_consts(i.consts),
                            fns: leak_fns(i.fns),
                        })
                        .collect(),
                ),
                modules: leak_slice(
                    self.modules
                        .into_iter()
                        .map(|m| ModuleDesc {
                            path: leak_str(m.path),
                            consts: leak_consts(m.consts),
                            fns: leak_fns(m.fns),
                        })
                        .collect(),
                ),
                aliases: leak_slice(
                    self.aliases
                        .into_iter()
                        .map(|a| AliasDesc {
                            path: leak_str(a.path),
                            namespace: a.namespace.map(leak_str),
                            target: leak_str(a.target),
                        })
                        .collect(),
                ),
                type_aliases: leak_slice(
                    self.type_aliases
                        .into_iter()
                        .map(|a| TypeAliasDesc {
                            module: leak_str(a.module),
                            name: leak_str(a.name),
                            params: leak_slice(a.params.into_iter().map(leak_str).collect()),
                            target: a.target.leak(),
                        })
                        .collect(),
                ),
                resources: leak_slice(
                    self.resources
                        .into_iter()
                        .map(|r| ResourceDesc {
                            ty: r.ty.leak(),
                            writable: r.writable,
                            notify: r.notify,
                        })
                        .collect(),
                ),
                commands: leak_fns(self.commands),
                events: leak_slice(
                    self.events
                        .into_iter()
                        .map(|e| EventDesc {
                            name: leak_str(e.name),
                            payload: e.payload.leak(),
                            route: e.route,
                            result: e.result.leak(),
                            options: leak_params(e.options),
                            emittable: e.emittable,
                            source: match e.source {
                                OwnedEventSourceDesc::Entity => EventSourceDesc::Entity,
                                OwnedEventSourceDesc::Layout => EventSourceDesc::Layout,
                                OwnedEventSourceDesc::Scroll => EventSourceDesc::Scroll,
                                OwnedEventSourceDesc::Input => EventSourceDesc::Input,
                                OwnedEventSourceDesc::App => EventSourceDesc::App,
                                OwnedEventSourceDesc::Widget(n) => {
                                    EventSourceDesc::Widget(leak_str(n))
                                }
                            },
                            gesture: e.gesture,
                        })
                        .collect(),
                ),
                widgets: leak_slice(
                    self.widgets
                        .into_iter()
                        .map(|w| WidgetDesc {
                            name: leak_str(w.name),
                            default_style: w.default_style,
                            can_spawn: w.can_spawn,
                            can_insert: w.can_insert,
                            props: leak_props(w.props),
                        })
                        .collect(),
                ),
                common_props: leak_props(self.common_props),
                components: leak_slice(
                    self.components
                        .into_iter()
                        .map(|c| ComponentDesc {
                            name: leak_str(c.name),
                            kind: c.kind,
                            params: leak_params(c.params),
                            builders: leak_fns(c.builders),
                            supports_id_ref: c.supports_id_ref,
                            run_before_props: c.run_before_props,
                            fields: leak_fields(c.fields),
                        })
                        .collect(),
                ),
                models: leak_slice(
                    self.models
                        .into_iter()
                        .map(|m| ModelDesc {
                            name: leak_str(m.name),
                            generics: leak_type_params(m.generics),
                            fields: leak_fields(m.fields),
                            methods: leak_fns(m.methods),
                            constructors: leak_fns(m.constructors),
                            prepared: leak_fns(m.prepared),
                            flags: m.flags,
                        })
                        .collect(),
                ),
                composes: leak_slice(
                    self.composes
                        .into_iter()
                        .map(|c| ComposeDesc {
                            name: leak_str(c.name),
                            params: leak_params(c.params),
                        })
                        .collect(),
                ),
                traits: leak_slice(
                    self.traits
                        .into_iter()
                        .map(|t| TraitDesc {
                            name: leak_str(t.name),
                            assoc_types: leak_slice(
                                t.assoc_types.into_iter().map(leak_str).collect(),
                            ),
                            methods: leak_fns(t.methods),
                        })
                        .collect(),
                ),
            };
            debug_assert!(desc.is_sealed());
            leak_one(desc)
        }
    }
}

#[cfg(feature = "alloc")]
struct R<'a> {
    bytes: &'a [u8],
    at: usize,
    limits: DecodeLimits,
    budget_remaining: usize,
}

#[cfg(feature = "alloc")]
type Res<T> = Result<T, WireError>;

#[cfg(feature = "alloc")]
impl R<'_> {
    fn charge(&mut self, bytes: usize) -> Res<()> {
        self.budget_remaining =
            self.budget_remaining
                .checked_sub(bytes)
                .ok_or(WireError::BudgetExceeded {
                    max: self.limits.max_decoded_bytes,
                })?;
        Ok(())
    }

    fn take(&mut self, n: usize) -> Res<&[u8]> {
        let end = self.at.checked_add(n).ok_or(WireError::Truncated)?;
        let out = self.bytes.get(self.at..end).ok_or(WireError::Truncated)?;
        self.at = end;
        Ok(out)
    }

    fn u8(&mut self) -> Res<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Res<u16> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().expect("2 bytes"),
        ))
    }

    fn u32(&mut self) -> Res<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }

    fn u64(&mut self) -> Res<u64> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("8 bytes"),
        ))
    }

    fn bool(&mut self) -> Res<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            tag => Err(WireError::BadTag { what: "bool", tag }),
        }
    }

    fn str(&mut self) -> Res<String> {
        let len = self.u32()? as usize;
        if len > self.bytes.len() - self.at {
            return Err(WireError::Truncated);
        }
        self.charge(len.saturating_add(core::mem::size_of::<String>()))?;
        let bytes = self.take(len)?;
        let s = core::str::from_utf8(bytes).map_err(|_| WireError::BadUtf8)?;
        Ok(String::from(s))
    }

    fn opt_str(&mut self) -> Res<Option<String>> {
        match self.u8()? {
            0 => Ok(None),
            1 => self.str().map(Some),
            tag => Err(WireError::BadTag {
                what: "option",
                tag,
            }),
        }
    }

    fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        let len = self.u32()? as usize;
        if len > self.limits.max_list_len {
            return Err(WireError::ListTooLong {
                len,
                max: self.limits.max_list_len,
            });
        }
        // Every entry takes at least one byte; reject truncated lengths early.
        if len > self.bytes.len() - self.at {
            return Err(WireError::Truncated);
        }
        let alloc_bytes =
            len.checked_mul(core::mem::size_of::<T>().max(1))
                .ok_or(WireError::BudgetExceeded {
                    max: self.limits.max_decoded_bytes,
                })?;
        self.charge(alloc_bytes)?;
        let mut out = Vec::with_capacity(len);
        for _ in 0..len {
            out.push(f(self)?);
        }
        Ok(out)
    }

    fn ty(&mut self, depth: usize) -> Res<owned::OwnedTyRef> {
        if depth > self.limits.max_ty_depth {
            return Err(WireError::NestingTooDeep {
                max: self.limits.max_ty_depth,
            });
        }
        self.charge(core::mem::size_of::<owned::OwnedTyRef>())?;
        let next = depth + 1;
        Ok(match self.u8()? {
            0 => owned::OwnedTyRef::Unit,
            1 => owned::OwnedTyRef::Bool,
            2 => owned::OwnedTyRef::Char,
            3 => owned::OwnedTyRef::I8,
            4 => owned::OwnedTyRef::I16,
            5 => owned::OwnedTyRef::I32,
            6 => owned::OwnedTyRef::I64,
            7 => owned::OwnedTyRef::Isize,
            8 => owned::OwnedTyRef::U8,
            9 => owned::OwnedTyRef::U16,
            10 => owned::OwnedTyRef::U32,
            11 => owned::OwnedTyRef::U64,
            12 => owned::OwnedTyRef::Usize,
            13 => owned::OwnedTyRef::F32,
            14 => owned::OwnedTyRef::F64,
            15 => owned::OwnedTyRef::Str,
            16 => owned::OwnedTyRef::String,
            17 => owned::OwnedTyRef::Named(owned::OwnedTypePath {
                namespace: self.str()?,
                name: self.str()?,
                args: self.list(|r| r.ty(next))?,
            }),
            18 => owned::OwnedTyRef::Option(Box::new(self.ty(next)?)),
            19 => {
                let a = Box::new(self.ty(next)?);
                owned::OwnedTyRef::Result(a, Box::new(self.ty(next)?))
            }
            20 => owned::OwnedTyRef::Tuple(self.list(|r| r.ty(next))?),
            21 => {
                let t = Box::new(self.ty(next)?);
                owned::OwnedTyRef::Array(t, self.u32()?)
            }
            22 => owned::OwnedTyRef::Slice(Box::new(self.ty(next)?)),
            23 => owned::OwnedTyRef::Ref(Box::new(self.ty(next)?)),
            24 => owned::OwnedTyRef::RefMut(Box::new(self.ty(next)?)),
            25 => owned::OwnedTyRef::Vec(Box::new(self.ty(next)?)),
            26 => {
                let t = Box::new(self.ty(next)?);
                owned::OwnedTyRef::BoundedVec(t, self.u32()?)
            }
            27 => {
                let args = self.list(|r| r.ty(next))?;
                owned::OwnedTyRef::FnPtr(args, Box::new(self.ty(next)?))
            }
            28 => {
                let args = self.list(|r| r.ty(next))?;
                owned::OwnedTyRef::Closure(args, Box::new(self.ty(next)?))
            }
            29 => owned::OwnedTyRef::Generic(self.u8()?),
            30 => owned::OwnedTyRef::Into(Box::new(self.ty(next)?)),
            31 => owned::OwnedTyRef::Param(self.u8()?),
            32 => owned::OwnedTyRef::IntoIter(Box::new(self.ty(next)?)),
            33 => owned::OwnedTyRef::Cow(Box::new(self.ty(next)?)),
            tag => return Err(WireError::BadTag { what: "type", tag }),
        })
    }

    fn fields(&mut self) -> Res<Vec<owned::OwnedFieldDesc>> {
        self.list(|r| {
            Ok(owned::OwnedFieldDesc {
                name: r.str()?,
                ty: r.ty(0)?,
                flags: FieldFlags(r.u8()?),
            })
        })
    }

    fn params(&mut self) -> Res<Vec<owned::OwnedParamDesc>> {
        self.list(|r| {
            Ok(owned::OwnedParamDesc {
                name: r.str()?,
                ty: r.ty(0)?,
            })
        })
    }

    fn props(&mut self) -> Res<Vec<owned::OwnedPropDesc>> {
        self.list(|r| {
            Ok(owned::OwnedPropDesc {
                name: r.str()?,
                ty: r.ty(0)?,
                reactive: r.bool()?,
                responsive: r.bool()?,
                effect_role: {
                    let tag = r.u8()?;
                    crate::prop::PropertyEffectRole::from_u8(tag).ok_or(WireError::BadTag {
                        what: "effect role",
                        tag,
                    })?
                },
            })
        })
    }

    fn shape(&mut self) -> Res<Shape> {
        match self.u8()? {
            0 => Ok(Shape::Named),
            1 => Ok(Shape::Tuple),
            2 => Ok(Shape::Unit),
            tag => Err(WireError::BadTag { what: "shape", tag }),
        }
    }

    fn fn_desc(&mut self) -> Res<owned::OwnedFnDesc> {
        Ok(owned::OwnedFnDesc {
            name: self.str()?,
            receiver: match self.u8()? {
                0 => Receiver::None,
                1 => Receiver::Value,
                2 => Receiver::Ref,
                3 => Receiver::RefMut,
                tag => {
                    return Err(WireError::BadTag {
                        what: "receiver",
                        tag,
                    });
                }
            },
            params: self.params()?,
            ret: self.ty(0)?,
            caps: Caps(self.u8()?),
            is_const: self.bool()?,
            erased: self.type_params()?,
        })
    }

    fn type_params(&mut self) -> Res<Vec<owned::OwnedTypeParamDesc>> {
        self.list(|r| {
            let name = r.str()?;
            let kind = match r.u8()? {
                0 => ParamKind::Value {
                    eq: r.bool()?,
                    ord: r.bool()?,
                },
                1 => ParamKind::Model,
                tag => return Err(WireError::BadTag { what: "param", tag }),
            };
            Ok(owned::OwnedTypeParamDesc { name, kind })
        })
    }

    fn consts(&mut self) -> Res<Vec<owned::OwnedConstDesc>> {
        self.list(|r| {
            Ok(owned::OwnedConstDesc {
                name: r.str()?,
                ty: r.ty(0)?,
                is_static: r.bool()?,
            })
        })
    }

    fn fns(&mut self) -> Res<Vec<owned::OwnedFnDesc>> {
        self.list(|r| r.fn_desc())
    }

    fn type_desc(&mut self) -> Res<owned::OwnedTypeDesc> {
        let name = self.str()?;
        let generics = self.type_params()?;
        let derives = Derives(self.u16()?);
        let kind = match self.u8()? {
            0 => owned::OwnedTypeKind::Struct {
                shape: self.shape()?,
                fields: self.fields()?,
            },
            1 => owned::OwnedTypeKind::Enum {
                variants: self.list(|r| {
                    Ok(owned::OwnedVariantDesc {
                        name: r.str()?,
                        discriminant: r.u64()? as i64,
                        shape: r.shape()?,
                        fields: r.fields()?,
                    })
                })?,
            },
            2 => owned::OwnedTypeKind::Opaque { slots: self.u16()? },
            3 => owned::OwnedTypeKind::Packed {
                slots: self.u16()?,
                fields: self.fields()?,
            },
            tag => {
                return Err(WireError::BadTag {
                    what: "type kind",
                    tag,
                });
            }
        };
        Ok(owned::OwnedTypeDesc {
            name,
            generics,
            kind,
            derives,
        })
    }
}

/// Deserialize a description with explicit safety limits and zero leaked bytes on error.
#[cfg(feature = "alloc")]
pub fn decode_checked(
    bytes: &[u8],
    limits: DecodeLimits,
) -> Result<&'static ApiDescription, WireError> {
    if bytes.len() > limits.max_wire_bytes {
        return Err(WireError::InputTooLarge {
            len: bytes.len(),
            max: limits.max_wire_bytes,
        });
    }
    let mut r = R {
        bytes,
        at: 0,
        limits,
        budget_remaining: limits.max_decoded_bytes,
    };
    if r.take(MAGIC.len())? != MAGIC {
        return Err(WireError::BadMagic);
    }
    let version = r.u16()?;
    if version != super::API_FORMAT_VERSION {
        return Err(WireError::UnsupportedVersion(version));
    }
    let desc = owned::OwnedApiDescription {
        namespace: r.str()?,
        mount: r.str()?,
        version: r.u32()?,
        fingerprint: r.u64()?,
        types: r.list(|r| r.type_desc())?,
        impls: r.list(|r| {
            Ok(owned::OwnedImplDesc {
                self_ty: r.ty(0)?,
                trait_name: r.opt_str()?,
                consts: r.consts()?,
                fns: r.fns()?,
            })
        })?,
        modules: r.list(|r| {
            Ok(owned::OwnedModuleDesc {
                path: r.str()?,
                consts: r.consts()?,
                fns: r.fns()?,
            })
        })?,
        aliases: r.list(|r| {
            Ok(owned::OwnedAliasDesc {
                path: r.str()?,
                namespace: r.opt_str()?,
                target: r.str()?,
            })
        })?,
        type_aliases: r.list(|r| {
            Ok(owned::OwnedTypeAliasDesc {
                module: r.str()?,
                name: r.str()?,
                params: r.list(|r| r.str())?,
                target: r.ty(0)?,
            })
        })?,
        resources: r.list(|r| {
            Ok(owned::OwnedResourceDesc {
                ty: r.ty(0)?,
                writable: r.bool()?,
                notify: r.bool()?,
            })
        })?,
        commands: r.fns()?,
        events: r.list(|r| {
            Ok(owned::OwnedEventDesc {
                name: r.str()?,
                payload: r.ty(0)?,
                route: {
                    let tag = r.u8()?;
                    RouteKind::from_u8(tag).ok_or(WireError::BadTag { what: "route", tag })?
                },
                result: r.ty(0)?,
                options: r.params()?,
                emittable: r.bool()?,
                source: match r.u8()? {
                    0 => owned::OwnedEventSourceDesc::Entity,
                    1 => owned::OwnedEventSourceDesc::Layout,
                    2 => owned::OwnedEventSourceDesc::Scroll,
                    3 => owned::OwnedEventSourceDesc::Input,
                    4 => owned::OwnedEventSourceDesc::App,
                    5 => owned::OwnedEventSourceDesc::Widget(r.str()?),
                    tag => {
                        return Err(WireError::BadTag {
                            what: "event source",
                            tag,
                        });
                    }
                },
                gesture: r.bool()?,
            })
        })?,
        widgets: r.list(|r| {
            Ok(owned::OwnedWidgetDesc {
                name: r.str()?,
                default_style: {
                    let tag = r.u8()?;
                    DefaultStyle::from_raw(tag).ok_or(WireError::BadTag {
                        what: "widget default style",
                        tag,
                    })?
                },
                can_spawn: r.bool()?,
                can_insert: r.bool()?,
                props: r.props()?,
            })
        })?,
        common_props: r.props()?,
        components: r.list(|r| {
            Ok(owned::OwnedComponentDesc {
                name: r.str()?,
                kind: match r.u8()? {
                    0 => ComponentKind::Component,
                    1 => ComponentKind::Enchant,
                    tag => {
                        return Err(WireError::BadTag {
                            what: "component",
                            tag,
                        });
                    }
                },
                params: r.params()?,
                builders: r.fns()?,
                supports_id_ref: r.bool()?,
                run_before_props: r.bool()?,
                fields: r.fields()?,
            })
        })?,
        models: r.list(|r| {
            Ok(owned::OwnedModelDesc {
                name: r.str()?,
                generics: r.type_params()?,
                fields: r.fields()?,
                methods: r.fns()?,
                constructors: r.fns()?,
                prepared: r.fns()?,
                flags: ModelFlags(r.u8()?),
            })
        })?,
        composes: r.list(|r| {
            Ok(owned::OwnedComposeDesc {
                name: r.str()?,
                params: r.params()?,
            })
        })?,
        traits: r.list(|r| {
            Ok(owned::OwnedTraitDesc {
                name: r.str()?,
                assoc_types: r.list(|r| r.str())?,
                methods: r.fns()?,
            })
        })?,
    };
    if r.at != bytes.len() {
        return Err(WireError::TrailingBytes);
    }
    if desc.has_duplicate_widget() {
        return Err(WireError::DuplicateWidget);
    }
    if desc.compute_fingerprint() != desc.fingerprint {
        return Err(WireError::Fingerprint);
    }
    Ok(desc.leak_static())
}

/// Deserialize a description with [`DecodeLimits::DEFAULT`] and check its fingerprint.
#[cfg(feature = "alloc")]
pub fn decode(bytes: &[u8]) -> Result<&'static ApiDescription, WireError> {
    decode_checked(bytes, DecodeLimits::DEFAULT)
}

#[cfg(test)]
#[path = "../../tests/unit/api/wire.rs"]
mod tests;

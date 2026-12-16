//! Native namespace `lang` (version 0, fingerprint 0): the standard-library
//! operations the typed pipeline lowers to imports — strings, characters,
//! `Vec` on the module heap, float math and formatting.
//!
//! The local id of an intrinsic is its index in [`INTRINSICS`], sorted by
//! name; the compiler resolves names through the same table. Each thunk
//! decodes its slots and calls the `core` / `alloc` implementation; inputs
//! on which that implementation would panic are checked first and trap.
//!
//! Operands follow the slot layout: `&str` is one string slot (a constant
//! or a string slot handle), `String` / `Vec<T>` one handle, `&T` / `&mut T`
//! a reference, `i64` / `u64` / `f64` two words (low first), `Option<T>` a
//! tag slot (0 `None`, 1 `Some`) and the payload. A string or vector
//! operand may also come as a reference to its handle; it is loaded first.
//! Element widths of the generic `Vec` operations come from the import's
//! slot counts. A `&str` result that is not the whole input is a new string
//! slot owned by the calling frame.

mod fmt;
pub(crate) mod model_collection;
pub(crate) mod model_list;

use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use mirui::types::Fixed;

use crate::error::{TrapCode, VmError};
use crate::exec::{note_string_moved, ref_read, ref_write};
use crate::format::ModuleView;
use crate::num::{Num, NumKind};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{Val, ValTag};

/// Namespace of every intrinsic import.
pub const NAMESPACE: &str = "lang";

/// Link indices at or above this bit name `lang` intrinsics.
pub(crate) const LINK_BIT: u32 = 1 << 31;

type R<T = ()> = Result<T, TrapCode>;
type Thunk = fn(&mut LangCx<'_>, &[Val], &mut [Val]) -> R;

const BAD: TrapCode = TrapCode::BadOperand;

/// What a `lang` thunk may touch: the calling frame's module, its strings,
/// its heap and the references it passes.
pub(crate) struct LangCx<'a> {
    pub rt: &'a mut VmRuntime,
    pub view: ModuleView<'a>,
    pub module: ModuleId,
    /// Strings and vectors created here belong to the calling frame.
    pub scoped: bool,
    /// First local slot of the calling frame.
    pub frame_base: usize,
    /// End of the locals stack references may name.
    pub live_end: usize,
}

/// One `NativeCall` of a `lang` import: intrinsic `id` takes the `params`
/// slots at `rt.vstack[start..]`, and its `rets` result slots replace them.
pub(crate) struct Call {
    pub id: u32,
    pub start: usize,
    pub params: usize,
    pub rets: usize,
}

/// Run a `lang` call for the interpreter; kept out of line so its locals do
/// not widen the interpreter's frame.
#[inline(never)]
pub(crate) fn run(
    rt: &mut VmRuntime,
    view: ModuleView<'_>,
    module: ModuleId,
    scoped: bool,
    frame_base: usize,
    live_end: usize,
    call: Call,
) -> R {
    let mut cx = LangCx {
        rt,
        view,
        module,
        scoped,
        frame_base,
        live_end,
    };
    invoke(&mut cx, call)
}

fn invoke(cx: &mut LangCx<'_>, call: Call) -> R {
    let Call {
        id,
        start,
        params,
        rets,
    } = call;
    let thunk = TABLE.get(id as usize).ok_or(BAD)?.1;
    let end = start.checked_add(params.max(rets)).ok_or(BAD)?;
    if end > cx.rt.vstack.len() {
        return Err(TrapCode::StackExhausted);
    }
    const INLINE: usize = 16;
    let mut small_args = [Val::UNIT; INLINE];
    let mut small_out = [Val::UNIT; INLINE];
    let mut big_args = Vec::new();
    let mut big_out = Vec::new();
    let args: &mut [Val] = if params <= INLINE {
        &mut small_args[..params]
    } else {
        big_args.resize(params, Val::UNIT);
        &mut big_args
    };
    args.copy_from_slice(&cx.rt.vstack[start..start + params]);
    let out: &mut [Val] = if rets <= INLINE {
        &mut small_out[..rets]
    } else {
        big_out.resize(rets, Val::UNIT);
        &mut big_out
    };
    thunk(cx, args, out)?;
    cx.rt.vstack[start..start + rets].copy_from_slice(out);
    Ok(())
}

/// Local id of an intrinsic.
pub fn intrinsic_id(name: &str) -> Option<u16> {
    INTRINSICS
        .binary_search(&name)
        .ok()
        .and_then(|i| u16::try_from(i).ok())
}

const fn names<const N: usize>(table: &[(&'static str, Thunk)]) -> [&'static str; N] {
    let mut out = [""; N];
    let mut i = 0;
    while i < N {
        out[i] = table[i].0;
        i += 1;
    }
    out
}

/// All intrinsic names, sorted. Index = local id in namespace `lang`.
pub const INTRINSICS: &[&str] = &names::<{ TABLE.len() }>(TABLE);

/// The intrinsics that change a model's lists, which a read-only run
/// (a paint function) refuses. The other model intrinsics only read
/// ([`MODEL_READS`]); the rest work on the module's own strings, vectors
/// and numbers.
const MODEL_WRITES: &[&str] = &[
    "ModelList::clear",
    "ModelList::move_to",
    "ModelList::remove",
    "ModelList::reserve",
    "ModelList::retain",
    "ModelList::rotate_left",
    "ModelList::swap",
    "ModelList::try_insert",
    "ModelList::try_push",
    "ModelMap::clear",
    "ModelMap::insert",
    "ModelMap::remove",
    "ModelMap::reserve",
    "ModelMap::retain",
    "ModelMap::try_insert",
    "ModelSet::clear",
    "ModelSet::insert",
    "ModelSet::remove",
    "ModelSet::reserve",
    "ModelSet::retain",
    "ModelSet::try_insert",
];

/// The intrinsics that change the string or vector their first argument
/// names in place. Reached through a model field, they update that model.
const RECEIVER_WRITES: &[&str] = &[
    "String::clear",
    "String::insert",
    "String::insert_str",
    "String::pop",
    "String::push",
    "String::push_str",
    "String::remove",
    "String::truncate",
    "Vec::clear",
    "Vec::drain_settle",
    "Vec::extend_from_slice",
    "Vec::index_mut",
    "Vec::insert",
    "Vec::pop",
    "Vec::push",
    "Vec::remove",
    "Vec::swap_remove",
    "Vec::take_at",
    "Vec::truncate",
];

/// The model field intrinsic `id` changes in place: the first model
/// reference on the way from its first argument `receiver` to the string or
/// vector it names. `None` for intrinsics that change no receiver and for a
/// receiver not reached through a model.
pub(crate) fn model_receiver(
    rt: &VmRuntime,
    view: ModuleView<'_>,
    module: ModuleId,
    live_end: usize,
    id: u32,
    receiver: Val,
) -> Option<(crate::model::ModelSlotId, u16)> {
    if !INTRINSICS
        .get(id as usize)
        .is_some_and(|name| RECEIVER_WRITES.contains(name))
    {
        return None;
    }
    let mut v = receiver;
    for _ in 0..8 {
        let (region, key, offset) = v.as_reference()?;
        if region == crate::val::RefRegion::Model {
            return Some((
                crate::model::ModelSlotId(u32::from(key)),
                u16::try_from(offset).ok()?,
            ));
        }
        v = ref_read(rt, view, module, live_end, v, 0)?;
    }
    None
}

/// The model intrinsics a read-only run may call.
#[cfg(test)]
const MODEL_READS: &[&str] = &[
    "Model::child",
    "ModelList::get",
    "ModelList::get_by_id",
    "ModelList::id_of",
    "ModelList::items",
    "ModelList::len",
    "ModelMap::capacity",
    "ModelMap::contains_key",
    "ModelMap::entries",
    "ModelMap::get",
    "ModelMap::get_by_id",
    "ModelMap::id_of",
    "ModelMap::is_empty",
    "ModelMap::items",
    "ModelMap::key_at",
    "ModelMap::keys",
    "ModelMap::len",
    "ModelMap::value_at",
    "ModelMap::values",
    "ModelSet::capacity",
    "ModelSet::contains",
    "ModelSet::is_empty",
    "ModelSet::key_at",
    "ModelSet::keys",
    "ModelSet::len",
    "ModelSet::values",
];

/// What intrinsic `id` needs from the World: a model update for the
/// [`MODEL_WRITES`], reads for the rest.
pub(crate) fn access(id: u32) -> crate::Access {
    match INTRINSICS.get(id as usize) {
        Some(name) if !MODEL_WRITES.contains(name) => crate::Access::Read,
        _ => crate::Access::Model,
    }
}

// ---------------------------------------------------------------- operands

fn word(v: Val) -> R<u32> {
    match v.tag_enum() {
        Some(
            ValTag::Bool | ValTag::I32 | ValTag::U32 | ValTag::F32 | ValTag::Fixed | ValTag::Word,
        ) => Ok(v.data),
        _ => Err(BAD),
    }
}

fn at(args: &[Val], i: usize) -> R<Val> {
    args.get(i).copied().ok_or(BAD)
}

fn u32_at(args: &[Val], i: usize) -> R<u32> {
    word(at(args, i)?)
}

fn usize_at(args: &[Val], i: usize) -> R<usize> {
    Ok(u32_at(args, i)? as usize)
}

fn char_at(args: &[Val], i: usize) -> R<char> {
    char::from_u32(u32_at(args, i)?).ok_or(BAD)
}

fn num_at(args: &[Val], i: usize, kind: NumKind) -> R<Num> {
    Num::read(kind, args.get(i..).ok_or(BAD)?).map_err(|_| BAD)
}

fn put(out: &mut [Val], i: usize, v: Val) -> R {
    *out.get_mut(i).ok_or(BAD)? = v;
    Ok(())
}

fn put_num(out: &mut [Val], i: usize, n: Num) -> R {
    let width = usize::from(n.kind().slots());
    n.write(out.get_mut(i..i + width).ok_or(BAD)?);
    Ok(())
}

fn put_usize(out: &mut [Val], i: usize, n: usize) -> R {
    put(out, i, Val::u32(u32::try_from(n).map_err(|_| BAD)?))
}

fn put_char(out: &mut [Val], i: usize, c: char) -> R {
    put(out, i, Val::u32(c as u32))
}

/// `Option<T>` with a payload of `some.len()` slots, or `None`.
fn put_option(out: &mut [Val], some: Option<&[Val]>) -> R {
    out.fill(Val::UNIT);
    match some {
        None => put(out, 0, Val::u32(0)),
        Some(payload) => {
            put(out, 0, Val::u32(1))?;
            out.get_mut(1..1 + payload.len())
                .ok_or(BAD)?
                .copy_from_slice(payload);
            Ok(())
        }
    }
}

fn string_error(error: VmError) -> TrapCode {
    match error {
        VmError::ResourceLimitExceeded => TrapCode::StringBudget,
        _ => BAD,
    }
}

/// Text of a string operand: borrowed from the module's constants or
/// copied out of a string slot, so the runtime can be changed while it is
/// held.
enum Text<'a> {
    Const(&'a str),
    Owned(String),
}

impl core::ops::Deref for Text<'_> {
    type Target = str;
    fn deref(&self) -> &str {
        match self {
            Text::Const(s) => s,
            Text::Owned(s) => s,
        }
    }
}

impl<'a> LangCx<'a> {
    fn read_ref(&self, reference: Val, extra: u32) -> R<Val> {
        ref_read(
            self.rt,
            self.view,
            self.module,
            self.live_end,
            reference,
            extra,
        )
        .ok_or(TrapCode::BadReference)
    }

    fn write_ref(&mut self, reference: Val, extra: u32, value: Val) -> R {
        if ref_write(
            self.rt,
            self.module,
            self.frame_base,
            self.live_end,
            reference,
            extra,
            value,
        ) {
            Ok(())
        } else {
            Err(TrapCode::BadReference)
        }
    }

    /// The value behind any number of references.
    fn deref(&self, mut v: Val) -> R<Val> {
        for _ in 0..8 {
            if v.tag != ValTag::Ref as u8 {
                return Ok(v);
            }
            v = self.read_ref(v, 0)?;
        }
        Err(TrapCode::BadReference)
    }

    fn str(&self, v: Val) -> R<&str> {
        let v = self.deref(v)?;
        if v.tag == ValTag::ConstStr as u8 {
            return self.view.get_str(v.flags).ok_or(BAD);
        }
        let slot = v.as_string_slot().map_err(|_| BAD)?;
        self.rt.string_get(self.module, slot).map_err(|_| BAD)
    }

    fn text(&self, v: Val) -> R<Text<'a>> {
        let v = self.deref(v)?;
        if v.tag == ValTag::ConstStr as u8 {
            return self.view.get_str(v.flags).map(Text::Const).ok_or(BAD);
        }
        self.str(v).map(|s| Text::Owned(String::from(s)))
    }

    /// The string slot a `&mut String` / `String` operand names.
    fn string_slot(&self, v: Val) -> R<u32> {
        self.deref(v)?.as_string_slot().map_err(|_| BAD)
    }

    fn buf(&mut self, slot: u32) -> R<&mut String> {
        let module = self.module;
        self.rt
            .string_slots
            .get_mut(slot as usize)
            .and_then(Option::as_mut)
            .filter(|s| s.owner_module == module)
            .map(|s| &mut s.buf)
            .ok_or(BAD)
    }

    /// Room for `added` more bytes in the module's string budget.
    fn grow(&self, added: usize) -> R {
        self.rt
            .check_string_budget(self.module, 0, added)
            .map_err(string_error)
    }

    fn new_string(&mut self, text: &str) -> R<Val> {
        let id = self
            .rt
            .alloc_string_slot(self.module, text)
            .map_err(string_error)?;
        if self.scoped {
            self.rt.string_scope.push(id);
        }
        Ok(Val::string_slot(id))
    }

    /// `&s[range]` of the string operand `s`: `s` itself when the range
    /// covers it, else a new string.
    fn sub(&mut self, s: Val, range: Range<usize>) -> R<Val> {
        let text = self.text(s)?;
        if range.start == 0 && range.end == text.len() {
            return self.deref(s);
        }
        let part = text.get(range.clone()).ok_or(TrapCode::OutOfBounds {
            index: range.end as u32,
            len: text.len() as u32,
        })?;
        self.new_string(part)
    }

    fn vec(&self, v: Val) -> R<Val> {
        let handle = self.deref(v)?;
        handle.as_vec_handle().ok_or(BAD)?;
        Ok(handle)
    }

    fn heap_budget(&self) -> u32 {
        self.rt.vm_limits.heap_bytes
    }

    /// Values stored into an owning vector stop belonging to the frame.
    fn moved(&mut self, values: &[Val]) {
        if !self.rt.string_scope.is_empty() {
            for &v in values {
                note_string_moved(self.rt, v);
            }
        }
    }

    /// Values taken out of an owning vector belong to the frame.
    fn adopt(&mut self, values: &[Val]) {
        if self.scoped {
            for &v in values {
                if let Some(entry) = VmRuntime::scope_entry(v) {
                    self.rt.string_scope.push(entry);
                }
            }
        }
    }

    fn new_vec(&mut self, elem_slots: u16, owns: bool) -> R<Val> {
        let budget = self.heap_budget();
        let handle = self.rt.heap.alloc(self.module, elem_slots, owns, budget)?;
        if self.scoped {
            self.adopt(&[handle]);
        }
        Ok(handle)
    }

    /// A copy of one slot the way `Clone` copies an owned value: strings and
    /// vectors are duplicated, everything else is copied.
    fn clone_slot(&mut self, v: Val, depth: u32) -> R<Val> {
        if depth > 32 {
            return Err(BAD);
        }
        if v.as_string_slot().is_ok() {
            let text = self.text(v)?;
            let id = self
                .rt
                .alloc_string_slot(self.module, &text)
                .map_err(string_error)?;
            return Ok(Val::string_slot(id));
        }
        if v.tag == ValTag::EnumPayload as u8 && v.aux == ValTag::Handle as u8 {
            let text = self.text(Val::string_slot(v.data))?;
            let id = self
                .rt
                .alloc_string_slot(self.module, &text)
                .map_err(string_error)?;
            return Ok(Val { data: id, ..v });
        }
        if crate::handles::decode(v).is_some() {
            let rc = self
                .rt
                .native_handles
                .value_of(self.module, v)
                .ok_or(TrapCode::BadReference)?;
            return self
                .rt
                .native_handles
                .lend(self.module, rc)
                .map_err(|_| TrapCode::HeapBudget);
        }
        if v.as_vec_handle().is_none() {
            return Ok(v);
        }
        let (_, elem_slots, owns) = self.rt.heap.shape(self.module, v)?;
        let data: Vec<Val> = self.rt.heap.elements(self.module, v).ok_or(BAD)?.to_vec();
        let budget = self.heap_budget();
        let copy = self.rt.heap.alloc(self.module, elem_slots, owns, budget)?;
        let mut elem = Vec::with_capacity(usize::from(elem_slots));
        for chunk in data.chunks(usize::from(elem_slots).max(1)) {
            elem.clear();
            for &slot in chunk {
                let cloned = if owns {
                    match self.clone_slot(slot, depth + 1) {
                        Ok(c) => c,
                        Err(err) => {
                            for prev in elem.drain(..) {
                                self.rt.drop_value(self.module, prev);
                            }
                            self.rt.drop_value(self.module, copy);
                            return Err(err);
                        }
                    }
                } else {
                    slot
                };
                elem.push(cloned);
            }
            if let Err(err) = self.rt.heap.push(self.module, copy, &elem, budget) {
                if owns {
                    for prev in elem.drain(..) {
                        self.rt.drop_value(self.module, prev);
                    }
                }
                self.rt.drop_value(self.module, copy);
                return Err(err);
            }
        }
        Ok(copy)
    }
}

// ---------------------------------------------------------------- strings

fn s_as_bytes(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner = cx.deref(at(a, 0)?)?;
    let len = cx.str(owner)?.len();
    let reference = if owner.tag == ValTag::ConstStr as u8 {
        Val::reference(crate::val::RefRegion::LiteralBytes, owner.flags, 0)
    } else {
        let slot = owner.as_string_slot().map_err(|_| BAD)?;
        cx.rt.borrow_bytes(cx.module, slot)?
    };
    put(o, 0, reference)?;
    put_usize(o, 1, len)
}

fn s_len(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    put_usize(o, 0, cx.str(at(a, 0)?)?.len())
}

fn s_is_empty(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    put(o, 0, Val::bool(cx.str(at(a, 0)?)?.is_empty()))
}

/// `(self, other: &str) -> bool` methods of `str`.
macro_rules! str_pred {
    ($($name:ident => $method:ident;)*) => {$(
        fn $name(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
            let other = cx.text(at(a, 1)?)?;
            let value = cx.str(at(a, 0)?)?.$method(&*other);
            put(o, 0, Val::bool(value))
        }
    )*};
}

str_pred! {
    s_contains => contains;
    s_starts_with => starts_with;
    s_ends_with => ends_with;
    s_eq_ignore_ascii_case => eq_ignore_ascii_case;
}

fn s_eq(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let other = cx.text(at(a, 1)?)?;
    let value = cx.str(at(a, 0)?)? == &*other;
    put(o, 0, Val::bool(value))
}

fn s_compare(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let other = cx.text(at(a, 1)?)?;
    let order = cx.str(at(a, 0)?)?.cmp(&*other);
    put(o, 0, Val::i32(order as i32))
}

fn s_find(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let pat = cx.text(at(a, 1)?)?;
    let found = cx.str(at(a, 0)?)?.find(&*pat);
    let payload = found.map(|i| [Val::u32(i as u32)]);
    put_option(o, payload.as_ref().map(|p| &p[..]))
}

fn s_rfind(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let pat = cx.text(at(a, 1)?)?;
    let found = cx.str(at(a, 0)?)?.rfind(&*pat);
    let payload = found.map(|i| [Val::u32(i as u32)]);
    put_option(o, payload.as_ref().map(|p| &p[..]))
}

fn s_is_char_boundary(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let index = usize_at(a, 1)?;
    put(o, 0, Val::bool(cx.str(at(a, 0)?)?.is_char_boundary(index)))
}

fn s_byte_at(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let index = usize_at(a, 1)?;
    let s = cx.str(at(a, 0)?)?;
    let byte = *s.as_bytes().get(index).ok_or(TrapCode::OutOfBounds {
        index: index as u32,
        len: s.len() as u32,
    })?;
    put(o, 0, Val::u32(u32::from(byte)))
}

/// `(self, at: &mut usize) -> Option<char>`: the character starting at
/// `*at`; advances `*at` past it.
fn s_next_char(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let cursor = at(a, 1)?;
    let pos = word(cx.read_ref(cursor, 0)?)? as usize;
    let s = cx.str(at(a, 0)?)?;
    let Some(rest) = s.get(pos..) else {
        if pos >= s.len() {
            return put_option(o, None);
        }
        return Err(TrapCode::OutOfBounds {
            index: pos as u32,
            len: s.len() as u32,
        });
    };
    let Some(c) = rest.chars().next() else {
        return put_option(o, None);
    };
    cx.write_ref(cursor, 0, Val::u32((pos + c.len_utf8()) as u32))?;
    put_option(o, Some(&[Val::u32(c as u32)]))
}

/// `(self, at: &mut usize) -> Option<char>`: the character ending at
/// `*at`; moves `*at` before it.
fn s_prev_char(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let cursor = at(a, 1)?;
    let pos = word(cx.read_ref(cursor, 0)?)? as usize;
    let s = cx.str(at(a, 0)?)?;
    let head = s.get(..pos).ok_or(TrapCode::OutOfBounds {
        index: pos as u32,
        len: s.len() as u32,
    })?;
    let Some(c) = head.chars().next_back() else {
        return put_option(o, None);
    };
    cx.write_ref(cursor, 0, Val::u32((pos - c.len_utf8()) as u32))?;
    put_option(o, Some(&[Val::u32(c as u32)]))
}

/// `(self, start, end) -> &str`.
fn s_slice(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let (start, end) = (usize_at(a, 1)?, usize_at(a, 2)?);
    let len = cx.str(at(a, 0)?)?.len();
    if start > end {
        return Err(TrapCode::OutOfBounds {
            index: start as u32,
            len: end as u32,
        });
    }
    if end > len {
        return Err(TrapCode::OutOfBounds {
            index: end as u32,
            len: len as u32,
        });
    }
    let v = cx.sub(at(a, 0)?, start..end)?;
    put(o, 0, v)
}

/// `&str` results that are a sub-range of the receiver.
macro_rules! str_part {
    ($($name:ident => $method:ident;)*) => {$(
        fn $name(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
            let s = cx.str(at(a, 0)?)?;
            let part = s.$method();
            let start = part.as_ptr() as usize - s.as_ptr() as usize;
            let range = start..start + part.len();
            let v = cx.sub(at(a, 0)?, range)?;
            put(o, 0, v)
        }
    )*};
}

str_part! {
    s_trim => trim;
    s_trim_start => trim_start;
    s_trim_end => trim_end;
}

fn s_strip_prefix(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let prefix = cx.text(at(a, 1)?)?;
    let s = cx.str(at(a, 0)?)?;
    let Some(rest) = s.strip_prefix(&*prefix) else {
        return put_option(o, None);
    };
    let range = s.len() - rest.len()..s.len();
    let v = cx.sub(at(a, 0)?, range)?;
    put_option(o, Some(&[v]))
}

fn s_strip_suffix(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let suffix = cx.text(at(a, 1)?)?;
    let s = cx.str(at(a, 0)?)?;
    let Some(rest) = s.strip_suffix(&*suffix) else {
        return put_option(o, None);
    };
    let range = 0..rest.len();
    let v = cx.sub(at(a, 0)?, range)?;
    put_option(o, Some(&[v]))
}

fn s_split_at(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let mid = usize_at(a, 1)?;
    let s = cx.str(at(a, 0)?)?;
    let len = s.len();
    if s.split_at_checked(mid).is_none() {
        return Err(TrapCode::OutOfBounds {
            index: mid as u32,
            len: len as u32,
        });
    }
    let head = cx.sub(at(a, 0)?, 0..mid)?;
    let tail = cx.sub(at(a, 0)?, mid..len)?;
    put(o, 0, head)?;
    put(o, 1, tail)
}

/// `String` results computed from the receiver.
macro_rules! str_owned {
    ($($name:ident => |$s:ident| $body:expr;)*) => {$(
        fn $name(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
            let $s = cx.str(at(a, 0)?)?;
            let text: String = $body;
            let v = cx.new_string(&text)?;
            put(o, 0, v)
        }
    )*};
}

str_owned! {
    s_to_lowercase => |s| s.to_lowercase();
    s_to_uppercase => |s| s.to_uppercase();
    s_to_ascii_lowercase => |s| s.to_ascii_lowercase();
    s_to_ascii_uppercase => |s| s.to_ascii_uppercase();
}

/// `to_string` / `to_owned` / `String::from` / `String::clone`.
fn s_to_string(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let text = cx.text(at(a, 0)?)?;
    let v = cx.new_string(&text)?;
    put(o, 0, v)
}

fn s_repeat(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let n = usize_at(a, 1)?;
    let s = cx.str(at(a, 0)?)?;
    let bytes = s.len().checked_mul(n).ok_or(TrapCode::StringBudget)?;
    cx.grow(bytes)?;
    let text = s.repeat(n);
    let v = cx.new_string(&text)?;
    put(o, 0, v)
}

fn s_replace(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let from = cx.text(at(a, 1)?)?;
    let to = cx.text(at(a, 2)?)?;
    let s = cx.str(at(a, 0)?)?;
    let count = s.matches(&*from).count();
    let bytes = count
        .checked_mul(to.len())
        .and_then(|added| (s.len() - count * from.len()).checked_add(added))
        .ok_or(TrapCode::StringBudget)?;
    cx.grow(bytes)?;
    let text = s.replace(&*from, &to);
    let v = cx.new_string(&text)?;
    put(o, 0, v)
}

/// `(self) -> Option<i32>`.
fn s_parse_i32(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let parsed = cx.str(at(a, 0)?)?.parse::<i32>().ok();
    put_option(o, parsed.map(Val::i32).as_ref().map(core::slice::from_ref))
}

/// `(self) -> Option<f32>`.
fn s_parse_f32(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let parsed = cx.str(at(a, 0)?)?.parse::<f32>().ok();
    put_option(o, parsed.map(Val::f32).as_ref().map(core::slice::from_ref))
}

fn string_new(cx: &mut LangCx<'_>, _: &[Val], o: &mut [Val]) -> R {
    let v = cx.new_string("")?;
    put(o, 0, v)
}

fn string_with_capacity(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    usize_at(a, 0)?;
    string_new(cx, a, o)
}

/// `(&String) -> &str`: the same string slot.
fn string_as_str(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let v = cx.deref(at(a, 0)?)?;
    cx.str(v)?;
    put(o, 0, v)
}

fn string_capacity(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let slot = cx.string_slot(at(a, 0)?)?;
    let capacity = cx.buf(slot)?.capacity();
    put_usize(o, 0, capacity)
}

fn string_push(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let c = char_at(a, 1)?;
    let slot = cx.string_slot(at(a, 0)?)?;
    cx.grow(c.len_utf8())?;
    cx.buf(slot)?.push(c);
    o.fill(Val::UNIT);
    Ok(())
}

fn push_text(cx: &mut LangCx<'_>, dst: Val, src: Val) -> R {
    let text = cx.text(src)?;
    let slot = cx.string_slot(dst)?;
    cx.grow(text.len())?;
    cx.buf(slot)?.push_str(&text);
    Ok(())
}

fn string_push_str(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    push_text(cx, at(a, 0)?, at(a, 1)?)?;
    o.fill(Val::UNIT);
    Ok(())
}

/// `String + &str`: appends to the left operand and returns it.
fn string_add(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let left = at(a, 0)?;
    push_text(cx, left, at(a, 1)?)?;
    put(o, 0, left)
}

fn string_pop(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let slot = cx.string_slot(at(a, 0)?)?;
    let popped = cx.buf(slot)?.pop();
    put_option(
        o,
        popped
            .map(|c| [Val::u32(c as u32)])
            .as_ref()
            .map(|p| &p[..]),
    )
}

fn string_clear(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let slot = cx.string_slot(at(a, 0)?)?;
    cx.buf(slot)?.clear();
    o.fill(Val::UNIT);
    Ok(())
}

/// Trap unless `index` is a character boundary of `s`.
fn boundary(s: &str, index: usize) -> R {
    if s.is_char_boundary(index) {
        Ok(())
    } else {
        Err(TrapCode::OutOfBounds {
            index: index as u32,
            len: s.len() as u32,
        })
    }
}

fn string_truncate(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let len = usize_at(a, 1)?;
    let slot = cx.string_slot(at(a, 0)?)?;
    let buf = cx.buf(slot)?;
    if len <= buf.len() {
        boundary(buf, len)?;
    }
    buf.truncate(len);
    o.fill(Val::UNIT);
    Ok(())
}

fn string_insert(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let (index, c) = (usize_at(a, 1)?, char_at(a, 2)?);
    let slot = cx.string_slot(at(a, 0)?)?;
    cx.grow(c.len_utf8())?;
    let buf = cx.buf(slot)?;
    boundary(buf, index)?;
    buf.insert(index, c);
    o.fill(Val::UNIT);
    Ok(())
}

fn string_insert_str(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let index = usize_at(a, 1)?;
    let text = cx.text(at(a, 2)?)?;
    let slot = cx.string_slot(at(a, 0)?)?;
    cx.grow(text.len())?;
    let buf = cx.buf(slot)?;
    boundary(buf, index)?;
    buf.insert_str(index, &text);
    o.fill(Val::UNIT);
    Ok(())
}

fn string_remove(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let index = usize_at(a, 1)?;
    let slot = cx.string_slot(at(a, 0)?)?;
    let buf = cx.buf(slot)?;
    if index >= buf.len() {
        return Err(TrapCode::OutOfBounds {
            index: index as u32,
            len: buf.len() as u32,
        });
    }
    boundary(buf, index)?;
    let c = buf.remove(index);
    put_char(o, 0, c)
}

// ---------------------------------------------------------------- chars

macro_rules! char_pred {
    ($($name:ident => $method:ident;)*) => {$(
        fn $name(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
            put(o, 0, Val::bool(char_at(a, 0)?.$method()))
        }
    )*};
}

char_pred! {
    c_is_alphabetic => is_alphabetic;
    c_is_alphanumeric => is_alphanumeric;
    c_is_lowercase => is_lowercase;
    c_is_numeric => is_numeric;
    c_is_uppercase => is_uppercase;
    c_is_whitespace => is_whitespace;
}

fn c_from_u32(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let c = char::from_u32(u32_at(a, 0)?);
    put_option(o, c.map(|c| [Val::u32(c as u32)]).as_ref().map(|p| &p[..]))
}

fn c_from_digit(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let (num, radix) = (u32_at(a, 0)?, u32_at(a, 1)?);
    if radix > 36 {
        return Err(BAD);
    }
    let c = char::from_digit(num, radix);
    put_option(o, c.map(|c| [Val::u32(c as u32)]).as_ref().map(|p| &p[..]))
}

// ---------------------------------------------------------------- to_string

/// The value of a `&self` operand of `kind`.
fn self_num(cx: &LangCx<'_>, a: &[Val], kind: NumKind) -> R<Num> {
    let v = at(a, 0)?;
    if v.tag != ValTag::Ref as u8 {
        return num_at(a, 0, kind);
    }
    let mut slots = [Val::UNIT; 2];
    for (i, slot) in slots.iter_mut().enumerate().take(usize::from(kind.slots())) {
        *slot = cx.read_ref(v, i as u32)?;
    }
    Num::read(kind, &slots).map_err(|_| BAD)
}

fn display(cx: &mut LangCx<'_>, o: &mut [Val], value: &dyn core::fmt::Display) -> R {
    use core::fmt::Write;
    let mut text = core::mem::take(&mut cx.rt.string_tmp);
    text.clear();
    let written = write!(text, "{value}");
    let v = match written {
        Ok(()) => cx.new_string(&text),
        Err(_) => Err(BAD),
    };
    cx.rt.string_tmp = text;
    put(o, 0, v?)
}

macro_rules! num_to_string {
    ($($name:ident => $kind:ident;)*) => {$(
        fn $name(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
            match self_num(cx, a, NumKind::$kind)? {
                Num::I8(v) => display(cx, o, &v),
                Num::I16(v) => display(cx, o, &v),
                Num::I32(v) => display(cx, o, &v),
                Num::I64(v) => display(cx, o, &v),
                Num::U8(v) => display(cx, o, &v),
                Num::U16(v) => display(cx, o, &v),
                Num::U32(v) => display(cx, o, &v),
                Num::U64(v) => display(cx, o, &v),
                Num::F32(v) => display(cx, o, &v),
                Num::F64(v) => display(cx, o, &v),
                Num::Fixed(v) => display(cx, o, &v),
            }
        }
    )*};
}

num_to_string! {
    i8_to_string => I8;
    i16_to_string => I16;
    i32_to_string => I32;
    i64_to_string => I64;
    u8_to_string => U8;
    u16_to_string => U16;
    u32_to_string => U32;
    u64_to_string => U64;
    f32_to_string => F32;
    f64_to_string => F64;
}

fn bool_to_string(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let v = cx.deref(at(a, 0)?)?;
    display(cx, o, &(word(v)? != 0))
}

fn char_to_string(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let v = cx.deref(at(a, 0)?)?;
    let c = char::from_u32(word(v)?).ok_or(BAD)?;
    display(cx, o, &c)
}

// ---------------------------------------------------------------- floats

/// Float functions not in `core`: `std` when available, else `libm`.
#[cfg(feature = "std")]
macro_rules! math {
    (f32, $std:ident, $libm:ident, $($x:expr),+) => { f32::$std($($x),+) };
    (f64, $std:ident, $libm:ident, $($x:expr),+) => { f64::$std($($x),+) };
}

#[cfg(not(feature = "std"))]
macro_rules! math {
    ($t:ident, $std:ident, $libm:ident, $($x:expr),+) => { libm::$libm($($x),+) };
}

/// `(self) -> Self` float functions.
macro_rules! float_unary {
    ($t:ident, $($name:ident => $std:ident, $libm:ident;)*) => {$(
        pub(super) fn $name(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
            ret(o, math!($t, $std, $libm, arg(a, 0)?))
        }
    )*};
}

/// `(self, other: Self) -> Self` float functions.
macro_rules! float_binary {
    ($t:ident, $($name:ident => $std:ident, $libm:ident;)*) => {$(
        pub(super) fn $name(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
            ret(o, math!($t, $std, $libm, arg(a, 0)?, arg(a, 1)?))
        }
    )*};
}

/// The float intrinsics of one type. `$ln`, `$pow`, `$fma` and `$trunc`
/// name the `libm` functions used outside the shared lists.
macro_rules! float_fns {
    ($m:ident, $t:ident, $num:ident, $bits:ident,
     ln = $ln:ident, pow = $pow:ident, fma = $fma:ident, trunc = $trunc:ident,
     unary { $($un:ident => $un_libm:ident),* },
     binary { $($bin:ident => $bin_libm:ident),* }) => {
        pub(super) mod $m {
            use super::*;

            const SLOTS: usize = NumKind::$num.slots() as usize;

            fn arg(a: &[Val], i: usize) -> R<$t> {
                match num_at(a, i * SLOTS, NumKind::$num)? {
                    Num::$num(v) => Ok(v),
                    _ => Err(BAD),
                }
            }

            fn ret(o: &mut [Val], v: $t) -> R {
                put_num(o, 0, Num::$num(v))
            }

            float_unary!($t, $($un => $un, $un_libm;)*);
            float_binary!($t, $($bin => $bin, $bin_libm;)*);

            pub(super) fn log(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
                let (x, base) = (arg(a, 0)?, arg(a, 1)?);
                #[cfg(feature = "std")]
                let v = x.log(base);
                #[cfg(not(feature = "std"))]
                let v = libm::$ln(x) / libm::$ln(base);
                ret(o, v)
            }

            pub(super) fn powi(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
                let x = arg(a, 0)?;
                let n = u32_at(a, SLOTS)? as i32;
                #[cfg(feature = "std")]
                let v = x.powi(n);
                #[cfg(not(feature = "std"))]
                let v = libm::$pow(x, n as $t);
                ret(o, v)
            }

            pub(super) fn mul_add(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
                ret(o, math!($t, mul_add, $fma, arg(a, 0)?, arg(a, 1)?, arg(a, 2)?))
            }

            pub(super) fn min(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
                ret(o, arg(a, 0)?.min(arg(a, 1)?))
            }

            pub(super) fn max(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
                ret(o, arg(a, 0)?.max(arg(a, 1)?))
            }

            pub(super) fn rem_euclid(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
                let (x, rhs) = (arg(a, 0)?, arg(a, 1)?);
                #[cfg(feature = "std")]
                let v = x.rem_euclid(rhs);
                // `std`'s definition.
                #[cfg(not(feature = "std"))]
                let v = {
                    let r = x % rhs;
                    if r < 0.0 { r + rhs.abs() } else { r }
                };
                ret(o, v)
            }

            pub(super) fn div_euclid(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
                let (x, rhs) = (arg(a, 0)?, arg(a, 1)?);
                #[cfg(feature = "std")]
                let v = x.div_euclid(rhs);
                // `std`'s definition.
                #[cfg(not(feature = "std"))]
                let v = {
                    let q = libm::$trunc(x / rhs);
                    if x % rhs < 0.0 {
                        if rhs > 0.0 { q - 1.0 } else { q + 1.0 }
                    } else {
                        q
                    }
                };
                ret(o, v)
            }

            pub(super) fn max_value(_: &mut LangCx<'_>, _: &[Val], o: &mut [Val]) -> R {
                ret(o, $t::MAX)
            }

            pub(super) fn epsilon(_: &mut LangCx<'_>, _: &[Val], o: &mut [Val]) -> R {
                ret(o, $t::EPSILON)
            }

            pub(super) fn min_positive(_: &mut LangCx<'_>, _: &[Val], o: &mut [Val]) -> R {
                ret(o, $t::MIN_POSITIVE)
            }

            pub(super) fn to_bits(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
                put_num(o, 0, Num::$bits(arg(a, 0)?.to_bits()))
            }

            pub(super) fn from_bits(_: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
                let Num::$bits(bits) = num_at(a, 0, NumKind::$bits)? else {
                    return Err(BAD);
                };
                ret(o, $t::from_bits(bits))
            }

            pub(super) fn fmt(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
                let v = arg_at(a, 1)?;
                format_with(cx, a, o, 1 + SLOTS, |out, s| super::fmt::float(out, v, s))
            }

            /// The value at slot `i` (not argument `i`).
            fn arg_at(a: &[Val], i: usize) -> R<$t> {
                match num_at(a, i, NumKind::$num)? {
                    Num::$num(v) => Ok(v),
                    _ => Err(BAD),
                }
            }
        }
    };
}

float_fns!(f32m, f32, F32, U32,
    ln = logf, pow = powf, fma = fmaf, trunc = truncf,
    unary {
        abs => fabsf, sqrt => sqrtf, cbrt => cbrtf, sin => sinf, cos => cosf, tan => tanf,
        asin => asinf, acos => acosf, atan => atanf, sinh => sinhf, cosh => coshf,
        tanh => tanhf, exp => expf, exp2 => exp2f, ln => logf, log2 => log2f,
        log10 => log10f, floor => floorf, ceil => ceilf, round => roundf, trunc => truncf
    },
    binary { atan2 => atan2f, powf => powf, hypot => hypotf, copysign => copysignf });
float_fns!(f64m, f64, F64, U64,
    ln = log, pow = pow, fma = fma, trunc = trunc,
    unary {
        abs => fabs, sqrt => sqrt, cbrt => cbrt, sin => sin, cos => cos, tan => tan,
        asin => asin, acos => acos, atan => atan, sinh => sinh, cosh => cosh,
        tanh => tanh, exp => exp, exp2 => exp2, ln => log, log2 => log2,
        log10 => log10, floor => floor, ceil => ceil, round => round, trunc => trunc
    },
    binary { atan2 => atan2, powf => pow, hypot => hypot, copysign => copysign });

// ---------------------------------------------------------------- fmt

/// Shared part of `fmt::<ty>(out: &mut String, value, fill, flags, width,
/// precision)`: decode the options after the value (`spec_at` = their first
/// slot), render with `render` and append to `out`.
fn format_with(
    cx: &mut LangCx<'_>,
    a: &[Val],
    o: &mut [Val],
    spec_at: usize,
    render: impl FnOnce(&mut String, &fmt::Spec) -> bool,
) -> R {
    let spec = fmt::Spec::decode(
        u32_at(a, spec_at)?,
        u32_at(a, spec_at + 1)?,
        u32_at(a, spec_at + 2)?,
        u32_at(a, spec_at + 3)?,
    )
    .ok_or(BAD)?;
    // Rendered into the runtime's reusable buffer: formatting every frame
    // allocates nothing once warm.
    let mut text = core::mem::take(&mut cx.rt.string_tmp);
    text.clear();
    let result = if render(&mut text, &spec) {
        append_rendered(cx, a, &text)
    } else {
        Err(BAD)
    };
    cx.rt.string_tmp = text;
    result?;
    o.fill(Val::UNIT);
    Ok(())
}

fn append_rendered(cx: &mut LangCx<'_>, a: &[Val], text: &str) -> R {
    let slot = cx.string_slot(at(a, 0)?)?;
    cx.grow(text.len())?;
    cx.buf(slot)?.push_str(text);
    Ok(())
}

macro_rules! fmt_int {
    ($($name:ident => $kind:ident, $t:ident;)*) => {$(
        fn $name(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
            let Num::$kind(v) = num_at(a, 1, NumKind::$kind)? else {
                return Err(BAD);
            };
            let v: $t = v;
            format_with(cx, a, o, 1 + usize::from(NumKind::$kind.slots()), |out, s| {
                fmt::int(out, v, s)
            })
        }
    )*};
}

fmt_int! {
    fmt_i32 => I32, i32;
    fmt_u32 => U32, u32;
    fmt_i64 => I64, i64;
    fmt_u64 => U64, u64;
}

fn fmt_bool(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let v = u32_at(a, 1)? != 0;
    format_with(cx, a, o, 2, |out, s| fmt::bool(out, v, s))
}

fn fmt_char(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let v = char_at(a, 1)?;
    format_with(cx, a, o, 2, |out, s| fmt::char(out, v, s))
}

fn fmt_str(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let v = cx.text(at(a, 1)?)?;
    format_with(cx, a, o, 2, |out, s| fmt::str(out, &v, s))
}

fn fmt_fixed(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let v = Fixed::from_bits(u32_at(a, 1)? as i32);
    format_with(cx, a, o, 2, |out, s| fmt::fixed(out, v, s))
}

// ---------------------------------------------------------------- Vec

/// `Vec::new()`: the element width is taken from the first element.
fn vec_new(cx: &mut LangCx<'_>, _: &[Val], o: &mut [Val]) -> R {
    let v = cx.new_vec(0, false)?;
    put(o, 0, v)
}

fn vec_len(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let (len, _, _) = cx.rt.heap.shape(cx.module, handle)?;
    put(o, 0, Val::u32(len))
}

fn vec_capacity(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let (len, elem_slots, _) = cx.rt.heap.shape(cx.module, handle)?;
    let slots = cx.rt.heap.capacity(cx.module, handle)?;
    let capacity = if elem_slots == 0 {
        len as usize
    } else {
        slots / usize::from(elem_slots)
    };
    put_usize(o, 0, capacity)
}

/// `(vec, additional: usize, elem_slots: u32) -> bool`: `Vec::try_reserve`
/// and `try_reserve_exact`, `false` past the module's heap budget, as a
/// native reservation fails when memory runs out.
fn vec_try_reserve(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let additional = u32_at(a, 1)?;
    let elem_slots = u16::try_from(u32_at(a, 2)?).map_err(|_| BAD)?;
    let budget = cx.heap_budget();
    let ok = cx
        .rt
        .heap
        .try_reserve(cx.module, handle, additional, elem_slots, budget)?;
    put(o, 0, Val::bool(ok))
}

/// `(vec, elem..)`: `vec::push_handle` and `Vec::push`.
fn vec_push(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let elem = &a[1..];
    let width = u16::try_from(elem.len()).map_err(|_| BAD)?;
    cx.rt.heap.bind_elem_slots(cx.module, handle, width)?;
    let budget = cx.heap_budget();
    cx.rt.heap.push(cx.module, handle, elem, budget)?;
    if cx.rt.heap.owns_elements(cx.module, handle) {
        cx.moved(elem);
    }
    o.fill(Val::UNIT);
    Ok(())
}

/// `(vec, index, elem..)`.
fn vec_insert(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let index = u32_at(a, 1)?;
    let elem = &a[2..];
    let width = u16::try_from(elem.len()).map_err(|_| BAD)?;
    cx.rt.heap.bind_elem_slots(cx.module, handle, width)?;
    let budget = cx.heap_budget();
    cx.rt.heap.insert(cx.module, handle, index, elem, budget)?;
    if cx.rt.heap.owns_elements(cx.module, handle) {
        cx.moved(elem);
    }
    o.fill(Val::UNIT);
    Ok(())
}

/// `(vec) -> Option<T>`.
fn vec_pop(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    if o.is_empty() {
        return Err(BAD);
    }
    cx.rt.heap.pop(cx.module, handle, o)?;
    if cx.rt.heap.owns_elements(cx.module, handle) {
        cx.adopt(&o[1..]);
    }
    Ok(())
}

/// `(vec, index) -> T`.
fn vec_remove(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let index = u32_at(a, 1)?;
    cx.rt.heap.remove(cx.module, handle, index, o)?;
    if cx.rt.heap.owns_elements(cx.module, handle) {
        cx.adopt(o);
    }
    Ok(())
}

/// `(vec, index) -> T`: moves element `index` out of a drained range,
/// leaving unit slots that `Vec::drain_settle` removes.
fn vec_take_at(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let index = u32_at(a, 1)?;
    let (len, elem_slots, owns) = cx.rt.heap.shape(cx.module, handle)?;
    if index >= len {
        return Err(TrapCode::OutOfBounds { index, len });
    }
    if o.len() != usize::from(elem_slots) {
        return Err(BAD);
    }
    let (key, _) = handle.as_vec_handle().ok_or(BAD)?;
    let base = index * o.len() as u32;
    for (i, slot) in o.iter_mut().enumerate() {
        *slot = cx
            .rt
            .heap
            .write(cx.module, key, base + i as u32, Val::UNIT)
            .ok_or(TrapCode::BadReference)?;
    }
    if owns {
        cx.adopt(o);
    }
    Ok(())
}

/// `(vec, start, end)`: removes a drained range once its chain ends,
/// releasing the elements the chain did not move out.
fn vec_drain_settle(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let lo = u32_at(a, 1)?;
    let hi = u32_at(a, 2)?;
    let (len, elem_slots, owns) = cx.rt.heap.shape(cx.module, handle)?;
    if lo > hi || hi > len {
        return Err(TrapCode::OutOfBounds { index: hi, len });
    }
    if owns {
        let (key, _) = handle.as_vec_handle().ok_or(BAD)?;
        let e = u32::from(elem_slots);
        for at in lo * e..hi * e {
            if let Some(v) = cx.rt.heap.read(cx.module, key, at) {
                cx.rt.drop_value(cx.module, v);
            }
        }
    }
    cx.rt.heap.remove_range(cx.module, handle, lo, hi)?;
    o.fill(Val::UNIT);
    Ok(())
}

/// `(vec, index) -> T`: the last element takes the removed one's place.
fn vec_swap_remove(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let index = u32_at(a, 1)?;
    let (len, _, owns) = cx.rt.heap.shape(cx.module, handle)?;
    if index >= len {
        return Err(TrapCode::OutOfBounds { index, len });
    }
    cx.rt.heap.remove(cx.module, handle, len - 1, o)?;
    if index != len - 1 {
        let (key, _) = handle.as_vec_handle().ok_or(BAD)?;
        let base = index * o.len() as u32;
        for (i, slot) in o.iter_mut().enumerate() {
            let old = cx
                .rt
                .heap
                .write(cx.module, key, base + i as u32, *slot)
                .ok_or(TrapCode::BadReference)?;
            *slot = old;
        }
    }
    if owns {
        cx.adopt(o);
    }
    Ok(())
}

fn vec_clear(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    cx.rt.vec_clear(cx.module, handle)?;
    o.fill(Val::UNIT);
    Ok(())
}

/// `(vec, len)`: drops the elements past `len`.
fn vec_truncate(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let keep = u32_at(a, 1)?;
    let (len, elem_slots, owns) = cx.rt.heap.shape(cx.module, handle)?;
    let mut popped = alloc::vec![Val::UNIT; 1 + usize::from(elem_slots)];
    for _ in keep..len {
        cx.rt.heap.pop(cx.module, handle, &mut popped)?;
        if owns {
            for &v in &popped[1..] {
                cx.rt.drop_value(cx.module, v);
            }
        }
    }
    o.fill(Val::UNIT);
    Ok(())
}

/// `(&mut vec, index) -> &mut T`: [`vec_index_ref`] for a write, with the
/// vector by reference so a write through a model field updates the model
/// ([`RECEIVER_WRITES`]).
fn vec_index_mut(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    vec_index_ref(cx, a, o)
}

/// `(vec, index) -> &T`.
fn vec_index_ref(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let index = u32_at(a, 1)?;
    let r = cx.rt.heap.element_ref(cx.module, handle, index)?;
    put(o, 0, r)
}

/// `(&Vec) -> Vec`: clones the elements a vector owns.
fn vec_clone(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let copy = cx.clone_slot(handle, 0)?;
    cx.adopt(&[copy]);
    put(o, 0, copy)
}

/// `(vec, slice: &[T] as (ref, len))`: appends clones of the slice.
fn vec_extend_from_slice(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let handle = cx.vec(at(a, 0)?)?;
    let (reference, count) = (at(a, 1)?, u32_at(a, 2)?);
    let (_, elem_slots, owns) = cx.rt.heap.shape(cx.module, handle)?;
    let width = usize::from(elem_slots);
    if width == 0 && count > cx.heap_budget() {
        return Err(TrapCode::HeapBudget);
    }
    let total = (count as usize).checked_mul(width).ok_or(BAD)?;
    // Not preallocated: `count` comes from the module; reading stops at the
    // end of the referenced region.
    let mut elems = Vec::new();
    for i in 0..total {
        let v = cx.read_ref(reference, i as u32)?;
        elems.push(if owns { cx.clone_slot(v, 0)? } else { v });
    }
    let budget = cx.heap_budget();
    for i in 0..count as usize {
        let elem = &elems[i * width..(i + 1) * width];
        cx.rt.heap.push(cx.module, handle, elem, budget)?;
    }
    o.fill(Val::UNIT);
    Ok(())
}

/// Build a vector of `elem_slots`-slot elements from `values`; an owning
/// vector takes over the values' strings and vectors.
fn vec_of(cx: &mut LangCx<'_>, values: &[Val], elem_slots: u16, owns: bool) -> R<Val> {
    let handle = cx.new_vec(elem_slots, owns)?;
    let budget = cx.heap_budget();
    if elem_slots > 0 {
        for elem in values.chunks(usize::from(elem_slots)) {
            cx.rt.heap.push(cx.module, handle, elem, budget)?;
        }
    }
    if owns {
        cx.moved(values);
    }
    Ok(handle)
}

/// `(array.., elem_slots: u32, owns: bool) -> Vec<T>`.
fn vec_from_array(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let n = a.len().checked_sub(2).ok_or(BAD)?;
    let elem_slots = u16::try_from(u32_at(a, n)?).map_err(|_| BAD)?;
    let owns = u32_at(a, n + 1)? != 0;
    if (elem_slots == 0 && n != 0) || (elem_slots != 0 && n % usize::from(elem_slots) != 0) {
        return Err(BAD);
    }
    let v = vec_of(cx, &a[..n], elem_slots, owns)?;
    put(o, 0, v)
}

// ---------------------------------------------------------------- generic Signal<T>

const INLINE_SIGNAL_SLOTS: usize = 8;

/// Payload storage for type-erased `Signal<T>` values: inline for up to 8 slots
/// (covering scalars, tuples, handles, strings, and small structs with zero heap
/// allocations on `get`/`set`), spilling to `Vec<Val>` for larger payloads.
pub(crate) enum SignalSlots {
    Inline {
        data: [Val; INLINE_SIGNAL_SLOTS],
        len: u8,
    },
    Spilled(Vec<Val>),
}

impl Default for SignalSlots {
    fn default() -> Self {
        Self::Inline {
            data: [Val::UNIT; INLINE_SIGNAL_SLOTS],
            len: 0,
        }
    }
}

impl SignalSlots {
    fn from_slice(vals: &[Val]) -> Self {
        if vals.len() <= INLINE_SIGNAL_SLOTS {
            let mut data = [Val::UNIT; INLINE_SIGNAL_SLOTS];
            data[..vals.len()].copy_from_slice(vals);
            Self::Inline {
                data,
                len: vals.len() as u8,
            }
        } else {
            Self::Spilled(vals.to_vec())
        }
    }

    pub(crate) fn as_slice(&self) -> &[Val] {
        match self {
            Self::Inline { data, len } => &data[..usize::from(*len)],
            Self::Spilled(vec) => vec,
        }
    }
}

pub(crate) type ErasedSignal = mirui::core::reactive::Signal<SignalSlots>;

fn read_erased_signal_rc(cx: &LangCx<'_>, raw: Val) -> R<alloc::rc::Rc<dyn core::any::Any>> {
    let handle = if raw.tag == ValTag::Ref as u8 {
        cx.read_ref(raw, 0)?
    } else {
        raw
    };
    let rc = cx
        .rt
        .native_handles
        .value_of(cx.module, handle)
        .ok_or(TrapCode::BadReference)?;
    if rc.is::<ErasedSignal>() {
        Ok(rc)
    } else {
        Err(BAD)
    }
}

fn read_erased_signal(cx: &LangCx<'_>, raw: Val) -> R<ErasedSignal> {
    let rc = read_erased_signal_rc(cx, raw)?;
    rc.downcast_ref::<ErasedSignal>().cloned().ok_or(BAD)
}

fn signal_new_any(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    if o.is_empty() {
        return Err(BAD);
    }
    let sig = ErasedSignal::new(SignalSlots::from_slice(a));
    let handle = cx
        .rt
        .native_handles
        .lend(cx.module, alloc::rc::Rc::new(sig))
        .map_err(|_| TrapCode::HeapBudget)?;
    cx.moved(a);
    cx.adopt(&[handle]);
    put(o, 0, handle)
}

fn signal_clone_any(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let rc = read_erased_signal_rc(cx, at(a, 0)?)?;
    let handle = cx
        .rt
        .native_handles
        .lend(cx.module, rc)
        .map_err(|_| TrapCode::HeapBudget)?;
    cx.adopt(&[handle]);
    put(o, 0, handle)
}

fn signal_get_impl(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val], tracked: bool) -> R {
    let sig = read_erased_signal(cx, at(a, 0)?)?;
    let run = |slots: &SignalSlots| -> R {
        let vals = slots.as_slice();
        if vals.len() != o.len() {
            return Err(BAD);
        }
        for (i, (dst, &src)) in o.iter_mut().zip(vals).enumerate() {
            match cx.clone_slot(src, 0) {
                Ok(cloned) => {
                    *dst = cloned;
                    cx.adopt(core::slice::from_ref(&cloned));
                }
                Err(err) => {
                    if !cx.scoped {
                        for &prev in &o[..i] {
                            cx.rt.drop_value(cx.module, prev);
                        }
                    }
                    return Err(err);
                }
            }
        }
        Ok(())
    };
    if tracked {
        sig.with(run)
    } else {
        sig.with_untracked(run)
    }
}

fn signal_get_any(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    signal_get_impl(cx, a, o, true)
}

fn signal_get_untracked_any(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    signal_get_impl(cx, a, o, false)
}

fn signal_set_any(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let sig = read_erased_signal(cx, at(a, 0)?)?;
    let new_vals = &a[1..];
    cx.moved(new_vals);
    let mut old_inline = [Val::UNIT; INLINE_SIGNAL_SLOTS];
    let mut old_len = 0usize;
    let mut old_spilled: Vec<Val> = Vec::new();
    sig.update(|slots| match slots {
        SignalSlots::Inline { data, len } if new_vals.len() <= INLINE_SIGNAL_SLOTS => {
            old_len = usize::from(*len);
            old_inline[..old_len].copy_from_slice(&data[..old_len]);
            data[..new_vals.len()].copy_from_slice(new_vals);
            *len = new_vals.len() as u8;
        }
        SignalSlots::Spilled(vec) if new_vals.len() > INLINE_SIGNAL_SLOTS => {
            if vec.iter().any(|&v| VmRuntime::needs_drop(v)) {
                old_spilled.extend_from_slice(vec);
            }
            vec.clear();
            vec.extend_from_slice(new_vals);
        }
        slots => {
            let prev = core::mem::replace(slots, SignalSlots::from_slice(new_vals));
            match prev {
                SignalSlots::Inline { data, len } => {
                    old_len = usize::from(len);
                    old_inline[..old_len].copy_from_slice(&data[..old_len]);
                }
                SignalSlots::Spilled(vec) => old_spilled = vec,
            }
        }
    });
    for &old_val in &old_inline[..old_len] {
        if VmRuntime::needs_drop(old_val) {
            cx.rt.drop_value(cx.module, old_val);
        }
    }
    for old_val in old_spilled {
        if VmRuntime::needs_drop(old_val) {
            cx.rt.drop_value(cx.module, old_val);
        }
    }
    o.fill(Val::UNIT);
    Ok(())
}

/// `(slice_ref, slice_len, expected_len: u32) -> Result<[T; N], ()>`.
fn slice_try_into_array(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let reference = at(a, 0)?;
    let len = u32_at(a, 1)?;
    let want_len = u32_at(a, 2)?;
    if o.is_empty() {
        return Err(BAD);
    }
    if len != want_len {
        o.fill(Val::UNIT);
        o[0] = Val::u32(1);
        return Ok(());
    }
    o[0] = Val::u32(0);
    for (i, dst) in o[1..].iter_mut().enumerate() {
        let src = cx.read_ref(reference, i as u32)?;
        *dst = cx.clone_slot(src, 0)?;
    }
    cx.adopt(&o[1..]);
    Ok(())
}

/// `(elem.., count: usize, owns: bool) -> Vec<T>` for `vec![elem; count]`:
/// `count - 1` clones and the element itself.
fn vec_from_elem(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let n = a.len().checked_sub(2).ok_or(BAD)?;
    let count = u32_at(a, n)?;
    let owns = u32_at(a, n + 1)? != 0;
    let elem = &a[..n];
    let elem_slots = u16::try_from(n).map_err(|_| BAD)?;
    // Empty elements cost no heap bytes, so the budget cannot stop the loop.
    if elem_slots == 0 && count > cx.heap_budget() {
        return Err(TrapCode::HeapBudget);
    }
    let handle = cx.new_vec(elem_slots, owns)?;
    let budget = cx.heap_budget();
    if count == 0 {
        if owns {
            for &v in elem {
                cx.rt.drop_value(cx.module, v);
            }
        }
        return put(o, 0, handle);
    }
    let mut copy = Vec::with_capacity(n);
    for _ in 1..count {
        copy.clear();
        for &v in elem {
            copy.push(if owns { cx.clone_slot(v, 0)? } else { v });
        }
        cx.rt.heap.push(cx.module, handle, &copy, budget)?;
    }
    cx.rt.heap.push(cx.module, handle, elem, budget)?;
    if owns {
        cx.moved(elem);
    }
    put(o, 0, handle)
}

// ---------------------------------------------------------------- table

/// Every intrinsic, sorted by name.
const TABLE: &[(&str, Thunk)] = &[
    ("Model::child", model_list::child),
    ("ModelList::clear", model_list::clear),
    ("ModelList::get", model_list::get),
    ("ModelList::get_by_id", model_list::get_by_id),
    ("ModelList::id_of", model_list::id_of),
    ("ModelList::items", model_list::items),
    ("ModelList::len", model_list::len),
    ("ModelList::move_to", model_list::move_to),
    ("ModelList::remove", model_list::remove),
    ("ModelList::reserve", model_list::reserve),
    ("ModelList::retain", model_list::retain),
    ("ModelList::rotate_left", model_list::rotate_left),
    ("ModelList::swap", model_list::swap),
    ("ModelList::try_insert", model_list::try_insert),
    ("ModelList::try_push", model_list::try_push),
    ("ModelMap::capacity", model_collection::map_capacity),
    ("ModelMap::clear", model_collection::map_clear),
    ("ModelMap::contains_key", model_collection::map_contains_key),
    ("ModelMap::entries", model_collection::map_entries),
    ("ModelMap::get", model_collection::map_get),
    ("ModelMap::get_by_id", model_collection::map_get_by_id),
    ("ModelMap::id_of", model_collection::map_id_of),
    ("ModelMap::insert", model_collection::map_insert),
    ("ModelMap::is_empty", model_collection::map_is_empty),
    ("ModelMap::items", model_collection::map_items),
    ("ModelMap::key_at", model_collection::map_key_at),
    ("ModelMap::keys", model_collection::map_keys),
    ("ModelMap::len", model_collection::map_len),
    ("ModelMap::remove", model_collection::map_remove),
    ("ModelMap::reserve", model_collection::map_reserve),
    ("ModelMap::retain", model_collection::map_retain),
    ("ModelMap::try_insert", model_collection::map_try_insert),
    ("ModelMap::value_at", model_collection::map_value_at),
    ("ModelMap::values", model_collection::map_values),
    ("ModelSet::capacity", model_collection::set_capacity),
    ("ModelSet::clear", model_collection::set_clear),
    ("ModelSet::contains", model_collection::set_contains),
    ("ModelSet::insert", model_collection::set_insert),
    ("ModelSet::is_empty", model_collection::set_is_empty),
    ("ModelSet::key_at", model_collection::set_key_at),
    ("ModelSet::keys", model_collection::set_keys),
    ("ModelSet::len", model_collection::set_len),
    ("ModelSet::remove", model_collection::set_remove),
    ("ModelSet::reserve", model_collection::set_reserve),
    ("ModelSet::retain", model_collection::set_retain),
    ("ModelSet::try_insert", model_collection::set_try_insert),
    ("ModelSet::values", model_collection::set_keys),
    ("Signal::clone_any", signal_clone_any),
    ("Signal::get_any", signal_get_any),
    ("Signal::get_untracked_any", signal_get_untracked_any),
    ("Signal::new_any", signal_new_any),
    ("Signal::set_any", signal_set_any),
    ("String::add", string_add),
    ("String::as_str", string_as_str),
    ("String::capacity", string_capacity),
    ("String::clear", string_clear),
    ("String::clone", s_to_string),
    ("String::from", s_to_string),
    ("String::insert", string_insert),
    ("String::insert_str", string_insert_str),
    ("String::is_empty", s_is_empty),
    ("String::len", s_len),
    ("String::new", string_new),
    ("String::pop", string_pop),
    ("String::push", string_push),
    ("String::push_str", string_push_str),
    ("String::remove", string_remove),
    ("String::truncate", string_truncate),
    ("String::with_capacity", string_with_capacity),
    ("Vec::capacity", vec_capacity),
    ("Vec::clear", vec_clear),
    ("Vec::clone", vec_clone),
    ("Vec::drain_settle", vec_drain_settle),
    ("Vec::extend_from_slice", vec_extend_from_slice),
    ("Vec::from_array", vec_from_array),
    ("Vec::index_mut", vec_index_mut),
    ("Vec::index_ref", vec_index_ref),
    ("Vec::insert", vec_insert),
    ("Vec::len", vec_len),
    ("Vec::new", vec_new),
    ("Vec::pop", vec_pop),
    ("Vec::push", vec_push),
    ("Vec::remove", vec_remove),
    ("Vec::swap_remove", vec_swap_remove),
    ("Vec::take_at", vec_take_at),
    ("Vec::truncate", vec_truncate),
    ("Vec::try_reserve", vec_try_reserve),
    ("bool::to_string", bool_to_string),
    ("char::from_digit", c_from_digit),
    ("char::from_u32", c_from_u32),
    ("char::is_alphabetic", c_is_alphabetic),
    ("char::is_alphanumeric", c_is_alphanumeric),
    ("char::is_lowercase", c_is_lowercase),
    ("char::is_numeric", c_is_numeric),
    ("char::is_uppercase", c_is_uppercase),
    ("char::is_whitespace", c_is_whitespace),
    ("char::to_string", char_to_string),
    ("f32::__epsilon", f32m::epsilon),
    ("f32::__max", f32m::max_value),
    ("f32::__min_positive", f32m::min_positive),
    ("f32::abs", f32m::abs),
    ("f32::acos", f32m::acos),
    ("f32::asin", f32m::asin),
    ("f32::atan", f32m::atan),
    ("f32::atan2", f32m::atan2),
    ("f32::cbrt", f32m::cbrt),
    ("f32::ceil", f32m::ceil),
    ("f32::copysign", f32m::copysign),
    ("f32::cos", f32m::cos),
    ("f32::cosh", f32m::cosh),
    ("f32::div_euclid", f32m::div_euclid),
    ("f32::exp", f32m::exp),
    ("f32::exp2", f32m::exp2),
    ("f32::floor", f32m::floor),
    ("f32::from_bits", f32m::from_bits),
    ("f32::hypot", f32m::hypot),
    ("f32::ln", f32m::ln),
    ("f32::log", f32m::log),
    ("f32::log10", f32m::log10),
    ("f32::log2", f32m::log2),
    ("f32::max", f32m::max),
    ("f32::min", f32m::min),
    ("f32::mul_add", f32m::mul_add),
    ("f32::powf", f32m::powf),
    ("f32::powi", f32m::powi),
    ("f32::rem_euclid", f32m::rem_euclid),
    ("f32::round", f32m::round),
    ("f32::sin", f32m::sin),
    ("f32::sinh", f32m::sinh),
    ("f32::sqrt", f32m::sqrt),
    ("f32::tan", f32m::tan),
    ("f32::tanh", f32m::tanh),
    ("f32::to_bits", f32m::to_bits),
    ("f32::to_string", f32_to_string),
    ("f32::trunc", f32m::trunc),
    ("f64::__epsilon", f64m::epsilon),
    ("f64::__max", f64m::max_value),
    ("f64::__min_positive", f64m::min_positive),
    ("f64::abs", f64m::abs),
    ("f64::acos", f64m::acos),
    ("f64::asin", f64m::asin),
    ("f64::atan", f64m::atan),
    ("f64::atan2", f64m::atan2),
    ("f64::cbrt", f64m::cbrt),
    ("f64::ceil", f64m::ceil),
    ("f64::copysign", f64m::copysign),
    ("f64::cos", f64m::cos),
    ("f64::cosh", f64m::cosh),
    ("f64::div_euclid", f64m::div_euclid),
    ("f64::exp", f64m::exp),
    ("f64::exp2", f64m::exp2),
    ("f64::floor", f64m::floor),
    ("f64::from_bits", f64m::from_bits),
    ("f64::hypot", f64m::hypot),
    ("f64::ln", f64m::ln),
    ("f64::log", f64m::log),
    ("f64::log10", f64m::log10),
    ("f64::log2", f64m::log2),
    ("f64::max", f64m::max),
    ("f64::min", f64m::min),
    ("f64::mul_add", f64m::mul_add),
    ("f64::powf", f64m::powf),
    ("f64::powi", f64m::powi),
    ("f64::rem_euclid", f64m::rem_euclid),
    ("f64::round", f64m::round),
    ("f64::sin", f64m::sin),
    ("f64::sinh", f64m::sinh),
    ("f64::sqrt", f64m::sqrt),
    ("f64::tan", f64m::tan),
    ("f64::tanh", f64m::tanh),
    ("f64::to_bits", f64m::to_bits),
    ("f64::to_string", f64_to_string),
    ("f64::trunc", f64m::trunc),
    ("fmt::Fixed", fmt_fixed),
    ("fmt::bool", fmt_bool),
    ("fmt::char", fmt_char),
    ("fmt::f32", f32m::fmt),
    ("fmt::f64", f64m::fmt),
    ("fmt::i32", fmt_i32),
    ("fmt::i64", fmt_i64),
    ("fmt::str", fmt_str),
    ("fmt::u32", fmt_u32),
    ("fmt::u64", fmt_u64),
    ("i16::to_string", i16_to_string),
    ("i32::to_string", i32_to_string),
    ("i64::to_string", i64_to_string),
    ("i8::to_string", i8_to_string),
    ("isize::to_string", i32_to_string),
    ("slice::try_into_array", slice_try_into_array),
    ("str::__byte_at", s_byte_at),
    ("str::__compare", s_compare),
    ("str::__next_char", s_next_char),
    ("str::__prev_char", s_prev_char),
    ("str::__slice", s_slice),
    ("str::as_bytes", s_as_bytes),
    ("str::contains", s_contains),
    ("str::ends_with", s_ends_with),
    ("str::eq", s_eq),
    ("str::eq_ignore_ascii_case", s_eq_ignore_ascii_case),
    ("str::find", s_find),
    ("str::is_char_boundary", s_is_char_boundary),
    ("str::is_empty", s_is_empty),
    ("str::len", s_len),
    ("str::parse_f32", s_parse_f32),
    ("str::parse_i32", s_parse_i32),
    ("str::repeat", s_repeat),
    ("str::replace", s_replace),
    ("str::rfind", s_rfind),
    ("str::slice", s_slice),
    ("str::split_at", s_split_at),
    ("str::starts_with", s_starts_with),
    ("str::strip_prefix", s_strip_prefix),
    ("str::strip_suffix", s_strip_suffix),
    ("str::to_ascii_lowercase", s_to_ascii_lowercase),
    ("str::to_ascii_uppercase", s_to_ascii_uppercase),
    ("str::to_lowercase", s_to_lowercase),
    ("str::to_owned", s_to_string),
    ("str::to_string", s_to_string),
    ("str::to_uppercase", s_to_uppercase),
    ("str::trim", s_trim),
    ("str::trim_end", s_trim_end),
    ("str::trim_start", s_trim_start),
    ("u16::to_string", u16_to_string),
    ("u32::to_string", u32_to_string),
    ("u64::to_string", u64_to_string),
    ("u8::to_string", u8_to_string),
    ("usize::to_string", u32_to_string),
    ("vec::from_elem", vec_from_elem),
    ("vec::push_handle", vec_push),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sorted_and_unique() {
        for pair in INTRINSICS.windows(2) {
            assert!(pair[0] < pair[1], "{} !< {}", pair[0], pair[1]);
        }
        assert_eq!(INTRINSICS.len(), TABLE.len());
        // Every model intrinsic is classified for read-only runs.
        for name in INTRINSICS.iter().filter(|n| n.starts_with("Model")) {
            assert!(
                MODEL_WRITES.contains(name) != MODEL_READS.contains(name),
                "{name} is classified once"
            );
        }
    }

    #[test]
    fn ids_resolve_by_name() {
        assert_eq!(intrinsic_id("Model::child"), Some(0));
        assert_eq!(
            intrinsic_id("vec::push_handle"),
            Some(TABLE.len() as u16 - 1)
        );
        assert_eq!(intrinsic_id("str::nope"), None);
    }
}

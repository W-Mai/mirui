//! Deterministic zero-value auto-stubbing for custom `.mrapi` native extensions
//! during local preview.
//!
//! When a module references hardware or device-specific extensions via
//! `-e device.mrapi` (or `mirvm.toml` `[module].extensions`), `mircc preview`
//! synthesizes typed stub thunks by default so the UI can be styled and
//! animated offline without requiring the target firmware. Pass
//! `--strict-extensions` to disable auto-stubbing.

use std::path::Path;

use mirui::types::{Color, Fixed};
use mirui_schema::api::{ApiDescription, CallableRef, TyRef, TypePath};
use mirvm::Val;
use mirvm::native::{NativeCx, NativeThunk, Trap};

/// Decoded extension description ready for registration as auto-stubbed thunks.
pub struct StubbedExtension {
    pub namespace: String,
    pub description: &'static ApiDescription,
    pub thunks: Vec<NativeThunk>,
}

/// Load a `.mrapi` file and synthesize deterministic zero-value thunks for every callable.
pub fn load_stubbed_extension(path: &Path) -> Result<StubbedExtension, String> {
    let bytes = std::fs::read(path)
        .map_err(|err| format!("failed to read extension `{}`: {err}", path.display()))?;
    let desc = mirui_schema::api::wire::decode(&bytes)
        .map_err(|err| format!("invalid extension `{}`: {err:?}", path.display()))?;
    Ok(stub_extension_from_description(desc))
}

/// Build deterministic zero-value thunks for an already-decoded [`ApiDescription`].
pub fn stub_extension_from_description(desc: &'static ApiDescription) -> StubbedExtension {
    let mut thunks = Vec::with_capacity(desc.callable_count());
    for (_, callable) in desc.callables() {
        thunks.push(thunk_for_callable(callable));
    }
    StubbedExtension {
        namespace: desc.namespace.to_string(),
        description: desc,
        thunks,
    }
}

fn thunk_for_callable(callable: CallableRef) -> NativeThunk {
    match callable {
        CallableRef::Const { item, .. } | CallableRef::ModuleConst { item, .. } => {
            thunk_for_ty(&item.ty)
        }
        CallableRef::Method { item, .. }
        | CallableRef::Fn { item, .. }
        | CallableRef::Command(item)
        | CallableRef::ComponentBuilder { item, .. } => thunk_for_ty(&item.ret),
        CallableRef::ResourceGet(res) => thunk_for_ty(&res.ty),
        CallableRef::ResourceTryGet(_) => stub_none,
        CallableRef::ResourceSet(_)
        | CallableRef::EventEmit(_)
        | CallableRef::EventBind(_)
        | CallableRef::PropApply { .. }
        | CallableRef::CommonPropApply(_)
        | CallableRef::WidgetInsert(_)
        | CallableRef::ComponentInsert(_)
        | CallableRef::ComponentRemove(_)
        | CallableRef::ComponentWrite(_) => stub_unit,
        CallableRef::EventPayload(ev) => thunk_for_ty(&ev.payload),
        CallableRef::WidgetSpawn(_) => stub_entity,
        CallableRef::ComponentNew(_) | CallableRef::ComponentGet(_) => stub_zero_slots,
        _ => stub_zero_slots,
    }
}

fn thunk_for_ty(ty: &TyRef) -> NativeThunk {
    match ty {
        TyRef::Unit => stub_unit,
        TyRef::Bool => stub_bool,
        TyRef::Char | TyRef::U8 | TyRef::U16 | TyRef::U32 | TyRef::Usize => stub_u32,
        TyRef::I8 | TyRef::I16 | TyRef::I32 | TyRef::Isize => stub_i32,
        TyRef::I64 | TyRef::U64 | TyRef::F64 => stub_word2,
        TyRef::F32 => stub_f32,
        TyRef::Str | TyRef::String => stub_str,
        TyRef::Option(_) => stub_none,
        TyRef::Named(TypePath {
            namespace: "mirui",
            name: "Fixed",
            ..
        }) => stub_fixed,
        TyRef::Named(TypePath {
            namespace: "mirui",
            name: "Color",
            ..
        }) => stub_color,
        TyRef::Named(TypePath {
            namespace: "mirui",
            name: "Entity",
            ..
        }) => stub_entity,
        _ => stub_zero_slots,
    }
}

fn stub_unit(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    for slot in out {
        *slot = Val::UNIT;
    }
    Ok(())
}

fn stub_bool(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    if let Some(first) = out.first_mut() {
        *first = Val::bool(false);
    }
    Ok(())
}

fn stub_i32(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    if let Some(first) = out.first_mut() {
        *first = Val::i32(0);
    }
    Ok(())
}

fn stub_u32(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    if let Some(first) = out.first_mut() {
        *first = Val::u32(0);
    }
    Ok(())
}

fn stub_word2(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    for slot in out {
        *slot = Val::word(0);
    }
    Ok(())
}

fn stub_f32(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    if let Some(first) = out.first_mut() {
        *first = Val::f32(0.0);
    }
    Ok(())
}

fn stub_fixed(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    if let Some(first) = out.first_mut() {
        *first = Val::fixed(Fixed::ZERO);
    }
    Ok(())
}

fn stub_color(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    if let Some(first) = out.first_mut() {
        *first = Val::color(Color::rgba(0, 0, 0, 0));
    }
    Ok(())
}

fn stub_str(cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    if let Some(first) = out.first_mut() {
        *first = cx.strings()?.alloc("")?;
    }
    Ok(())
}

fn stub_none(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    if let Some((first, rest)) = out.split_first_mut() {
        *first = Val::NONE;
        for slot in rest {
            *slot = Val::UNIT;
        }
    }
    Ok(())
}

fn stub_entity(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    if let Some(first) = out.first_mut() {
        *first = Val::entity(0, 0);
    }
    Ok(())
}

fn stub_zero_slots(_cx: &mut NativeCx<'_>, _args: &[Val], out: &mut [Val]) -> Result<(), Trap> {
    for slot in out {
        *slot = Val::i32(0);
    }
    Ok(())
}

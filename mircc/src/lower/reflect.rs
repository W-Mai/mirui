//! Lowers THIR `#[model]` declarations into [`FieldStorage`]-aligned
//! `ModelFieldSchema` entries and strippable [`ModelTypesSchema`] reflection.

use std::collections::{BTreeMap, HashMap, HashSet};

use miril::thir::{AdtKind, FloatTy, IntTy, Ty};
use mirui::types::{Color, Fixed};
use mirui_schema::api::TypeKind;
use mirvm::format::{ModelFieldSchema, ModuleBuilder};
use mirvm::reflect::{
    ModelChildReflect, ModelLogicalField, ModelReflectEntry, ModelTypesSchema, NO_REFLECT_STR,
    NO_REFLECT_TYPE, ReflectField, ReflectType, ReflectVariant, ReflectVariantStyle, field_flags,
};
use mirvm::val::{Val, ValTag};

use super::types::fnv1a64;
use crate::codegen::boundary::{FieldStorage, Repr, field_storage};
use crate::layout::Layout;

/// Result of lowering one declared `#[model]` value field through canonical [`FieldStorage`].
pub(super) struct LoweredModelField {
    pub storage: FieldStorage,
    /// Schema slot entries `(slot_name, flags, default_val)` to append to `ModelSchema::fields`.
    pub schema_slots: Vec<(String, u16, Val)>,
    /// True when the field cannot be exposed as a single-`Val` scalar getter in `.bind.rs`.
    pub bind_export_skipped: bool,
    /// True when `ModelPersist` must encode this field with `PersistForm::Slots` instead of `Value`.
    pub persist_as_slots: bool,
}

/// Lower a single declared `#[model]` value field using the exact [`FieldStorage`] shared with codegen.
#[allow(clippy::too_many_arguments)]
pub(super) fn lower_model_value_field<F>(
    builder: &mut ModuleBuilder,
    layout: &Layout<'_>,
    enum_ids: &BTreeMap<String, u16>,
    field_name: &str,
    observed: bool,
    export_skipped: bool,
    is_framework_model: bool,
    ty: &Ty,
    enum_hash_fn: F,
) -> Result<LoweredModelField, String>
where
    F: Fn(u16) -> u8,
{
    let storage = field_storage(layout, enum_ids, ty)?;
    let mut base_flags = 0u16;
    if observed {
        base_flags |= ModelFieldSchema::FLAG_OBSERVED;
    }
    if export_skipped {
        base_flags |= ModelFieldSchema::FLAG_EXPORT_SKIPPED;
    }

    if !is_framework_model
        && let FieldStorage::Boxed(repr) = &storage
        && let Some((optional, inner_tag, enum_hash7, default_val)) =
            wire_export_meta(builder, ty, repr, &enum_hash_fn)
    {
        let flags = ModelFieldSchema::with_type_meta(base_flags, optional, inner_tag, enum_hash7);
        return Ok(LoweredModelField {
            storage,
            schema_slots: vec![(field_name.to_string(), flags, default_val)],
            bind_export_skipped: export_skipped,
            persist_as_slots: false,
        });
    }

    let slots = storage.slot_count();
    let is_boxed_opt = matches!(storage, FieldStorage::Boxed(Repr::Option(..)));
    let is_vec = slots == 1 && matches!(ty, Ty::Vec(_));
    let ty_key = ty.to_string();
    let mut schema_slots = Vec::with_capacity(usize::from(slots));
    for j in 0..slots {
        let name = if j == 0 {
            field_name.to_string()
        } else {
            format!("{field_name}#{j}")
        };
        let tag = if is_vec {
            ValTag::Vec as u8
        } else {
            ModelFieldSchema::TYPED_SLOT_TAG
        };
        let hash = fnv1a64(format!("{ty_key}#{j}").as_bytes());
        let hash7 = 1 + (hash % 127) as u8;
        let slot_flags = ModelFieldSchema::with_type_meta(
            base_flags | ModelFieldSchema::FLAG_EXPORT_SKIPPED,
            is_boxed_opt,
            tag,
            hash7,
        );
        let default_val = if is_boxed_opt { Val::NONE } else { Val::UNIT };
        schema_slots.push((name, slot_flags, default_val));
    }
    let persist_as_slots = matches!(storage, FieldStorage::RawSlots(_));
    Ok(LoweredModelField {
        storage,
        schema_slots,
        bind_export_skipped: true,
        persist_as_slots,
    })
}

fn wire_export_meta<F>(
    builder: &mut ModuleBuilder,
    ty: &Ty,
    repr: &Repr,
    enum_hash_fn: &F,
) -> Option<(bool, u8, u8, Val)>
where
    F: Fn(u16) -> u8,
{
    match (ty, repr) {
        (Ty::Option(inner), Repr::Option(inner_repr, 1)) => {
            let (_, tag, hash7, _) = wire_export_meta(builder, inner, inner_repr, enum_hash_fn)?;
            Some((true, tag, hash7, Val::NONE))
        }
        (_, Repr::Enum { type_id, .. }) => {
            let hash7 = enum_hash_fn(*type_id);
            Some((false, ValTag::Enum as u8, hash7, Val::enum_val(*type_id, 0)))
        }
        (Ty::Bool, Repr::Direct) => Some((false, ValTag::Bool as u8, 0, Val::bool(false))),
        (Ty::Int(IntTy::I8 | IntTy::I16 | IntTy::I32 | IntTy::Isize), Repr::Direct) => {
            Some((false, ValTag::I32 as u8, 0, Val::i32(0)))
        }
        (Ty::Int(IntTy::U8 | IntTy::U16 | IntTy::U32 | IntTy::Usize), Repr::Direct) => {
            Some((false, ValTag::U32 as u8, 0, Val::u32(0)))
        }
        (Ty::String, Repr::Direct) => {
            let empty = builder.add_str("");
            Some((false, ValTag::ConstStr as u8, 0, Val::const_str(empty)))
        }
        (Ty::Ref(false, inner), Repr::Direct) if matches!(inner.as_ref(), Ty::Str) => {
            let empty = builder.add_str("");
            Some((false, ValTag::ConstStr as u8, 0, Val::const_str(empty)))
        }
        (Ty::Extern(e), Repr::Direct) if e.desc.name == "Fixed" => {
            Some((false, ValTag::Fixed as u8, 0, Val::fixed(Fixed::ZERO)))
        }
        (Ty::Extern(e), Repr::Direct) if e.desc.name == "Color" => Some((
            false,
            ValTag::Color as u8,
            0,
            Val::color(Color::rgba(0, 0, 0, 0)),
        )),
        (Ty::Extern(e), Repr::Direct) if e.desc.name == "Entity" => {
            Some((false, ValTag::Entity as u8, 0, Val::UNIT))
        }
        _ => None,
    }
}

/// Topologically interned reflection table builder for `SectionKind::ModelTypes`.
pub(super) struct ReflectBuilder<'a> {
    layout: Layout<'a>,
    enum_ids: &'a BTreeMap<String, u16>,
    schema: ModelTypesSchema,
    cache: HashMap<(Ty, bool), u16>,
    in_progress: HashSet<(Ty, bool)>,
    deferred_indirects: Vec<(u16, Ty)>,
}

impl<'a> ReflectBuilder<'a> {
    pub(super) fn new(layout: Layout<'a>, enum_ids: &'a BTreeMap<String, u16>) -> Self {
        Self {
            layout,
            enum_ids,
            schema: ModelTypesSchema::default(),
            cache: HashMap::new(),
            in_progress: HashSet::new(),
            deferred_indirects: Vec::new(),
        }
    }

    /// Intern a top-level model value field type using its [`FieldStorage`].
    pub(super) fn intern_field_ty(
        &mut self,
        builder: &mut ModuleBuilder,
        ty: &Ty,
        storage: &FieldStorage,
    ) -> Result<u16, String> {
        let allow_boxed = matches!(storage, FieldStorage::Boxed(_));
        self.intern_ty(builder, ty, allow_boxed)
    }

    /// Intern a `ModelMap` / `ModelSet` key type (always unboxed raw key layout).
    pub(super) fn intern_key_ty(
        &mut self,
        builder: &mut ModuleBuilder,
        ty: &Ty,
    ) -> Result<u16, String> {
        self.intern_ty(builder, ty, false)
    }

    pub(super) fn push_model(&mut self, entry: ModelReflectEntry) {
        self.schema.models.push(entry);
    }

    pub(super) fn finish(
        mut self,
        builder: &mut ModuleBuilder,
    ) -> Result<ModelTypesSchema, String> {
        // Resolve any indirect `Vec<T>` / `Cow<'static, [T]>` cycle-breaking placeholders.
        while let Some((vec_idx, elem_ty)) = self.deferred_indirects.pop() {
            let elem_id = self.intern_ty(builder, &elem_ty, false)?;
            match &mut self.schema.types[usize::from(vec_idx)] {
                ReflectType::Vec { elem, .. } | ReflectType::CowSlice { elem, .. } => {
                    *elem = elem_id;
                }
                _ => {}
            }
        }
        Ok(self.schema)
    }

    fn push_type(&mut self, key: (Ty, bool), ty: ReflectType) -> Result<u16, String> {
        let id = u16::try_from(self.schema.types.len())
            .map_err(|_| String::from("module has more than 65535 reflected types"))?;
        self.schema.types.push(ty);
        self.cache.insert(key, id);
        Ok(id)
    }

    fn intern_ty(
        &mut self,
        builder: &mut ModuleBuilder,
        ty: &Ty,
        allow_boxed: bool,
    ) -> Result<u16, String> {
        let effective_boxed = allow_boxed
            && matches!(ty, Ty::Option(_) | Ty::Adt(_))
            && matches!(
                field_storage(&self.layout, self.enum_ids, ty)?,
                FieldStorage::Boxed(Repr::Option(..) | Repr::Enum { .. })
            );
        let key = (ty.clone(), effective_boxed);
        if let Some(&id) = self.cache.get(&key) {
            return Ok(id);
        }

        match ty {
            Ty::Vec(elem) => {
                let elem_slots = self.layout.slots(elem)?;
                let elem_owns = self.layout.owns_heap(elem)?;
                let elem_key = ((**elem).clone(), false);
                if self.in_progress.contains(&elem_key) {
                    let id = self.push_type(
                        key,
                        ReflectType::Vec {
                            elem: 0,
                            elem_slots,
                            elem_owns,
                        },
                    )?;
                    self.deferred_indirects.push((id, (**elem).clone()));
                    return Ok(id);
                }
                let elem_id = self.intern_ty(builder, elem, false)?;
                return self.push_type(
                    key,
                    ReflectType::Vec {
                        elem: elem_id,
                        elem_slots,
                        elem_owns,
                    },
                );
            }
            Ty::Cow(elem) => {
                let elem_slots = self.layout.slots(elem)?;
                let elem_key = ((**elem).clone(), false);
                if self.in_progress.contains(&elem_key) {
                    let id = self.push_type(
                        key,
                        ReflectType::CowSlice {
                            elem: 0,
                            elem_slots,
                        },
                    )?;
                    self.deferred_indirects.push((id, (**elem).clone()));
                    return Ok(id);
                }
                let elem_id = self.intern_ty(builder, elem, false)?;
                return self.push_type(
                    key,
                    ReflectType::CowSlice {
                        elem: elem_id,
                        elem_slots,
                    },
                );
            }
            _ => {}
        }

        self.in_progress.insert(key.clone());
        let res = self.build_reflect_type(builder, ty, effective_boxed);
        self.in_progress.remove(&key);
        let reflect_ty = res?;
        self.push_type(key, reflect_ty)
    }

    fn build_reflect_type(
        &mut self,
        builder: &mut ModuleBuilder,
        ty: &Ty,
        boxed: bool,
    ) -> Result<ReflectType, String> {
        Ok(match ty {
            Ty::Unit | Ty::Never => ReflectType::Unit,
            Ty::Bool => ReflectType::Bool,
            Ty::Char => ReflectType::Char,
            Ty::Int(i) => match i {
                IntTy::I8 => ReflectType::I8,
                IntTy::I16 => ReflectType::I16,
                IntTy::I32 => ReflectType::I32,
                IntTy::I64 => ReflectType::I64,
                IntTy::Isize => ReflectType::Isize,
                IntTy::U8 => ReflectType::U8,
                IntTy::U16 => ReflectType::U16,
                IntTy::U32 => ReflectType::U32,
                IntTy::U64 => ReflectType::U64,
                IntTy::Usize => ReflectType::Usize,
                IntTy::I128 | IntTy::U128 => {
                    let name_str = builder.add_str(&ty.to_string());
                    let slots = self.layout.slots(ty)?;
                    ReflectType::Opaque { name_str, slots }
                }
            },
            Ty::Float(FloatTy::F32) => ReflectType::F32,
            Ty::Float(FloatTy::F64) => ReflectType::F64,
            Ty::String => ReflectType::String,
            Ty::Ref(_, inner) if matches!(inner.as_ref(), Ty::Str) => ReflectType::StaticStr,
            Ty::Option(inner) => {
                // Inside a 1-slot boxed `Option<T>`, `T` itself is held in its 1-slot wire form.
                let inner_id = self.intern_ty(builder, inner, boxed)?;
                let slots = if boxed { 1 } else { self.layout.slots(ty)? };
                ReflectType::Option {
                    inner: inner_id,
                    boxed,
                    slots,
                }
            }
            Ty::Result(ok, err) => {
                let ok_id = self.intern_ty(builder, ok, false)?;
                let err_id = self.intern_ty(builder, err, false)?;
                let slots = self.layout.slots(ty)?;
                ReflectType::Result {
                    ok: ok_id,
                    err: err_id,
                    boxed: false,
                    slots,
                }
            }
            Ty::Array(elem, len) => {
                let elem_id = self.intern_ty(builder, elem, false)?;
                let elem_slots = self.layout.slots(elem)?;
                ReflectType::Array {
                    elem: elem_id,
                    len: *len,
                    elem_slots,
                }
            }
            Ty::Tuple(ts) => {
                let slots = self.layout.slots(ty)?;
                let mut elems = Vec::with_capacity(ts.len());
                for (i, elem_ty) in ts.iter().enumerate() {
                    let e_id = self.intern_ty(builder, elem_ty, false)?;
                    let off = self.layout.field_offset(ty, 0, i as u32)?;
                    elems.push((e_id, off));
                }
                ReflectType::Tuple { elems, slots }
            }
            Ty::Range(elem, inclusive) => {
                let name = if *inclusive {
                    "RangeInclusive"
                } else {
                    "Range"
                };
                let name_str = builder.add_str(name);
                let slots = self.layout.slots(ty)?;
                let elem_id = self.intern_ty(builder, elem, false)?;
                let start_name = builder.add_str("start");
                let end_name = builder.add_str("end");
                let end_off = self.layout.slots(elem)?;
                ReflectType::Struct {
                    name_str,
                    slots,
                    fields: vec![
                        ReflectField {
                            name_str: start_name,
                            ty: elem_id,
                            slot_offset: 0,
                        },
                        ReflectField {
                            name_str: end_name,
                            ty: elem_id,
                            slot_offset: end_off,
                        },
                    ],
                }
            }
            Ty::Signal(_) => {
                let name_str = builder.add_str("Signal");
                ReflectType::Opaque { name_str, slots: 1 }
            }
            Ty::Model(m) => {
                let name_str = builder.add_str(m.desc.name);
                ReflectType::Opaque { name_str, slots: 1 }
            }
            Ty::Adt(def) => {
                let adt = self
                    .layout
                    .program()
                    .adt(*def)
                    .ok_or_else(|| format!("unknown ADT #{}", def.0))?
                    .clone();
                let name_str = builder.add_str(&adt.name);
                match adt.kind {
                    AdtKind::Struct => {
                        let slots = self.layout.slots(ty)?;
                        let mut fields = Vec::with_capacity(adt.variants[0].fields.len());
                        for (i, f) in adt.variants[0].fields.iter().enumerate() {
                            let f_ty = self.intern_ty(builder, &f.ty, false)?;
                            let off = self.layout.field_offset(ty, 0, i as u32)?;
                            let raw_name = f.name.strip_prefix("r#").unwrap_or(&f.name);
                            let fname_str = if is_tuple_field_name(raw_name) {
                                NO_REFLECT_STR
                            } else {
                                builder.add_str(raw_name)
                            };
                            fields.push(ReflectField {
                                name_str: fname_str,
                                ty: f_ty,
                                slot_offset: off,
                            });
                        }
                        ReflectType::Struct {
                            name_str,
                            slots,
                            fields,
                        }
                    }
                    AdtKind::Enum => {
                        let slots = if boxed { 1 } else { self.layout.slots(ty)? };
                        let enum_type_id = if boxed {
                            crate::codegen::boundary::resolve_enum_type_id(self.enum_ids, &adt.name)
                                .unwrap_or(u16::MAX)
                        } else {
                            u16::MAX
                        };
                        let mut variants = Vec::with_capacity(adt.variants.len());
                        for (v_idx, v) in adt.variants.iter().enumerate() {
                            let vname_str =
                                builder.add_str(v.name.strip_prefix("r#").unwrap_or(&v.name));
                            let style = if v.fields.is_empty() {
                                ReflectVariantStyle::Unit
                            } else if v.fields.iter().all(|f| is_tuple_field_name(&f.name)) {
                                ReflectVariantStyle::Tuple
                            } else {
                                ReflectVariantStyle::Struct
                            };
                            let mut fields = Vec::with_capacity(v.fields.len());
                            for (f_idx, f) in v.fields.iter().enumerate() {
                                // In a boxed 1-slot payload enum, the 1-slot payload itself may be a boxed unit enum.
                                let f_ty = self.intern_ty(builder, &f.ty, boxed)?;
                                let off = if boxed {
                                    0
                                } else {
                                    self.layout.field_offset(ty, v_idx as u32, f_idx as u32)?
                                };
                                let raw_name = f.name.strip_prefix("r#").unwrap_or(&f.name);
                                let fname_str = if style == ReflectVariantStyle::Struct {
                                    builder.add_str(raw_name)
                                } else {
                                    NO_REFLECT_STR
                                };
                                fields.push(ReflectField {
                                    name_str: fname_str,
                                    ty: f_ty,
                                    slot_offset: off,
                                });
                            }
                            variants.push(ReflectVariant {
                                name_str: vname_str,
                                disc: v_idx as u32,
                                style,
                                fields,
                            });
                        }
                        ReflectType::Enum {
                            name_str,
                            boxed,
                            enum_type_id,
                            slots,
                            variants,
                        }
                    }
                }
            }
            Ty::Extern(e) => self.build_extern_reflect_type(builder, ty, e)?,
            _ => {
                let name_str = builder.add_str(&ty.to_string());
                let slots = self.layout.slots(ty)?;
                ReflectType::Opaque { name_str, slots }
            }
        })
    }

    fn build_extern_reflect_type(
        &mut self,
        builder: &mut ModuleBuilder,
        ty: &Ty,
        e: &miril::thir::ExternTy,
    ) -> Result<ReflectType, String> {
        let slots = self.layout.slots(ty)?;
        match (e.namespace, e.desc.name) {
            ("mirui", "Fixed") if slots == 1 => return Ok(ReflectType::Fixed),
            ("mirui" | "mirx", "Color") if slots == 1 => return Ok(ReflectType::Color),
            ("mirui", "Entity") if slots == 1 => return Ok(ReflectType::Entity),
            ("mirui", "ColorToken") => return Ok(ReflectType::ColorToken { slots }),
            ("mirui", "Dimension") => return Ok(ReflectType::Dimension { slots }),
            ("mirui", "Transition") => {
                let inner_ty = self.build_extern_adt_entry(builder, ty, e)?;
                return Ok(ReflectType::Transition { inner_ty, slots });
            }
            _ => {}
        }
        match e.desc.kind {
            TypeKind::Struct { .. } | TypeKind::Enum { .. } => {
                self.build_extern_adt(builder, ty, e)
            }
            TypeKind::Opaque { .. } | TypeKind::Packed { .. } => {
                let name_str = builder.add_str(e.desc.name);
                Ok(ReflectType::Opaque { name_str, slots })
            }
        }
    }

    fn build_extern_adt_entry(
        &mut self,
        builder: &mut ModuleBuilder,
        ty: &Ty,
        e: &miril::thir::ExternTy,
    ) -> Result<u16, String> {
        let adt = self.build_extern_adt(builder, ty, e)?;
        let id = u16::try_from(self.schema.types.len())
            .map_err(|_| String::from("module has more than 65535 reflected types"))?;
        self.schema.types.push(adt);
        Ok(id)
    }

    fn build_extern_adt(
        &mut self,
        builder: &mut ModuleBuilder,
        ty: &Ty,
        e: &miril::thir::ExternTy,
    ) -> Result<ReflectType, String> {
        let slots = self.layout.slots(ty)?;
        let name_str = builder.add_str(e.desc.name);
        let variants_tys = self.layout.variants(ty)?;
        match e.desc.kind {
            TypeKind::Struct {
                fields: desc_fields,
                ..
            } => {
                let field_tys = &variants_tys[0];
                let mut fields = Vec::with_capacity(desc_fields.len());
                for (i, (df, fty)) in desc_fields.iter().zip(field_tys).enumerate() {
                    let f_ty = self.intern_ty(builder, fty, false)?;
                    let off = self.layout.field_offset(ty, 0, i as u32)?;
                    let fname_str = if is_tuple_field_name(df.name) {
                        NO_REFLECT_STR
                    } else {
                        builder.add_str(df.name)
                    };
                    fields.push(ReflectField {
                        name_str: fname_str,
                        ty: f_ty,
                        slot_offset: off,
                    });
                }
                Ok(ReflectType::Struct {
                    name_str,
                    slots,
                    fields,
                })
            }
            TypeKind::Enum {
                variants: desc_variants,
            } => {
                let mut variants = Vec::with_capacity(desc_variants.len());
                for (v_idx, (dv, field_tys)) in desc_variants.iter().zip(&variants_tys).enumerate()
                {
                    let vname_str = builder.add_str(dv.name);
                    let style = if dv.fields.is_empty() {
                        ReflectVariantStyle::Unit
                    } else if dv.fields.iter().all(|f| is_tuple_field_name(f.name)) {
                        ReflectVariantStyle::Tuple
                    } else {
                        ReflectVariantStyle::Struct
                    };
                    let mut fields = Vec::with_capacity(dv.fields.len());
                    for (f_idx, (df, fty)) in dv.fields.iter().zip(field_tys).enumerate() {
                        let f_ty = self.intern_ty(builder, fty, false)?;
                        let off = self.layout.field_offset(ty, v_idx as u32, f_idx as u32)?;
                        let fname_str = if style == ReflectVariantStyle::Struct {
                            builder.add_str(df.name)
                        } else {
                            NO_REFLECT_STR
                        };
                        fields.push(ReflectField {
                            name_str: fname_str,
                            ty: f_ty,
                            slot_offset: off,
                        });
                    }
                    variants.push(ReflectVariant {
                        name_str: vname_str,
                        disc: v_idx as u32,
                        style,
                        fields,
                    });
                }
                Ok(ReflectType::Enum {
                    name_str,
                    boxed: false,
                    enum_type_id: u16::MAX,
                    slots,
                    variants,
                })
            }
            _ => Ok(ReflectType::Opaque { name_str, slots }),
        }
    }
}

fn is_tuple_field_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit())
}

/// Build a [`ModelLogicalField`] for a declared value field.
#[allow(clippy::too_many_arguments)]
pub(super) fn make_logical_field(
    builder: &mut ModuleBuilder,
    name: &str,
    observed: bool,
    persisted: bool,
    synthetic: bool,
    slot_offset: u16,
    slot_count: u16,
    ty: u16,
) -> ModelLogicalField {
    let mut flags = 0u8;
    if observed {
        flags |= field_flags::OBSERVED;
    }
    if persisted {
        flags |= field_flags::PERSISTED;
    }
    if synthetic {
        flags |= field_flags::SYNTHETIC;
    }
    ModelLogicalField {
        name_str: builder.add_str(name),
        flags,
        slot_offset,
        slot_count,
        ty,
    }
}

/// Build a [`ModelChildReflect`] for an owned child or collection.
pub(super) fn make_child_reflect(
    builder: &mut ModuleBuilder,
    field_name: &str,
    key_ty: Option<u16>,
) -> ModelChildReflect {
    ModelChildReflect {
        field_name_str: builder.add_str(field_name),
        key_ty: key_ty.unwrap_or(NO_REFLECT_TYPE),
    }
}

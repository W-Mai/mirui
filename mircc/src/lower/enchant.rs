//! Registration of module-local `#[component]` and `#[animate]` motion component
//! wire schemas for the typed compiler pipeline.

use miril::module::ComponentStructIr;
use mirui_schema::anim::AnimTransitionSpec;
use mirvm::format::{ComponentFieldSchema, OPTIONAL_COMPONENT_FIELD};
use mirvm::val::{Val, ValTag};
use syn::{GenericArgument, PathArguments, Type};

use super::Lowerer;
use super::types::{ExprTy, default_val_for_ty, path_to_string};
use crate::error::CompileError;

#[derive(Clone, Copy)]
pub(super) struct LocalComponentMeta {
    pub(super) type_id: u16,
}

fn local_component_key(module: &str, name: &str) -> String {
    if module.is_empty() {
        name.into()
    } else {
        format!("{module}::{name}")
    }
}

impl Lowerer {
    pub(super) fn register_motion_components(
        &mut self,
        animates: &[(String, miril::module::AnimateFnIr)],
    ) -> Result<(), CompileError> {
        for (prefix, animation) in animates {
            let component = &animation.component_name;
            let item: syn::ItemStruct =
                syn::parse_quote!(struct #component(::mirui::anim::Motion););
            let ir = miril::module::ComponentStructIr {
                name: component.clone(),
                fields: item.fields,
            };
            self.register_local_components(&[(prefix.clone(), ir)])?;
        }
        Ok(())
    }

    /// The slot count of field `index` of component `name` when the typed
    /// pipeline holds that field as consecutive plain slots
    /// (`PLAIN_COMPONENT_FIELD`): any zero-slot, multi-slot, handle, container,
    /// `Option`, `Result`, user `Adt`, tuple, array, or non-legacy scalar field.
    ///
    /// Legacy one-slot scalars (`bool`, `i32`, `u32`, `String`, `Fixed`,
    /// `Color`, `ColorToken`, `Dimension`, `Entity`) keep their typed `ValTag`
    /// schema entries when written directly as a path.
    fn typed_plain_field_slots(&self, name: &str, index: usize, syn_ty: &Type) -> Option<u16> {
        let (tp, apis) = &self.typed;
        let adt = tp.adts.iter().find(|a| {
            a.kind == miril::thir::AdtKind::Struct
                && name.rsplit("::").next() == Some(a.name.as_str())
        })?;
        let ty = &adt.variants.first()?.fields.get(index)?.ty;
        let catalog = mirui_schema::api::SliceCatalog(apis);
        let slots = crate::layout::Layout::new(tp)
            .with_catalog(&catalog)
            .slots(ty)
            .ok()?;
        let legacy_path_tail = match syn_ty {
            Type::Path(p) => p
                .path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .unwrap_or_default(),
            _ => String::new(),
        };
        let is_legacy_scalar = slots == 1
            && matches!(
                (ty, legacy_path_tail.as_str()),
                (miril::thir::Ty::Bool, "bool")
                    | (miril::thir::Ty::Int(miril::thir::IntTy::I32), "i32")
                    | (miril::thir::Ty::Int(miril::thir::IntTy::U32), "u32")
                    | (miril::thir::Ty::String, "String")
            )
            || (slots == 1
                && matches!(
                    (ty, legacy_path_tail.as_str()),
                    (miril::thir::Ty::Extern(e), tail)
                        if e.namespace == "mirui"
                            && e.desc.name == tail
                            && matches!(
                                e.desc.name,
                                "Fixed" | "Color" | "ColorToken" | "Dimension" | "Entity"
                            )
                ));
        (!is_legacy_scalar).then_some(slots)
    }

    /// One plain schema field per slot of a value the typed pipeline holds.
    fn plain_component_slots(
        &mut self,
        field_name: &str,
        slots: u16,
        wire: &mut Vec<ComponentFieldSchema>,
    ) {
        for k in 0..slots {
            let slot_name = if k == 0 {
                field_name.to_string()
            } else {
                format!("{field_name}#{k}")
            };
            wire.push(ComponentFieldSchema {
                name_str_idx: self.builder.add_str(&slot_name),
                ty_tag: mirvm::format::PLAIN_COMPONENT_FIELD,
                enum_hash: 0,
                default_val: Val::UNIT,
            });
        }
    }

    pub(super) fn register_local_components(
        &mut self,
        components: &[(String, ComponentStructIr)],
    ) -> Result<(), CompileError> {
        if components.len() > usize::from(u16::MAX) {
            return Err(CompileError::Unsupported {
                detail: "too many module-local components".into(),
            });
        }
        for (prefix, component) in components {
            let name = local_component_key(prefix, &component.name.to_string());
            let invalid = |detail: &str| CompileError::Unsupported {
                detail: format!("module-local component `{name}` {detail}"),
            };
            if self.components.contains_key(&name) {
                return Err(invalid("is declared more than once"));
            }
            if component.fields.len() > usize::from(u8::MAX) {
                return Err(invalid("has more than 255 fields"));
            }
            let mut wire = Vec::new();
            for (index, field) in component.fields.iter().enumerate() {
                let field_name = field
                    .ident
                    .as_ref()
                    .map_or_else(|| index.to_string(), ToString::to_string);
                if let Some(slots) = self.typed_plain_field_slots(&name, index, &field.ty) {
                    self.plain_component_slots(&field_name, slots, &mut wire);
                    continue;
                }
                let Type::Path(field_path) = &field.ty else {
                    return Err(invalid("requires scalar fields"));
                };
                let optional = field_path
                    .path
                    .segments
                    .last()
                    .is_some_and(|part| part.ident == "Option");
                let mut path = &field_path.path;
                if optional {
                    let segment = &path.segments[path.segments.len() - 1];
                    if let PathArguments::AngleBracketed(args) = &segment.arguments
                        && let Some(GenericArgument::Type(Type::Path(inner))) = args.args.first()
                    {
                        path = &inner.path;
                    }
                }
                let scalar = path_to_string(path);
                let tail = path
                    .segments
                    .last()
                    .map(|segment| segment.ident.to_string())
                    .unwrap_or_default();
                let ty = match tail.as_str() {
                    "bool" | "i32" | "u32" | "Fixed" | "Color" | "ColorToken" | "Dimension"
                    | "Entity" | "Transition" | "Str" | "String" => {
                        if tail == "String" {
                            ExprTy::Str
                        } else {
                            self.resolve_expr_ty(&tail)
                        }
                    }
                    _ => self
                        .enums
                        .get(&local_component_key(prefix, &scalar))
                        .or_else(|| {
                            self.enums
                                .get(scalar.strip_prefix("crate::").unwrap_or(&scalar))
                        })
                        .map_or(ExprTy::Unknown, |meta| ExprTy::Enum(meta.type_id)),
                };
                let wire_tag = match ty {
                    ExprTy::Bool => ValTag::Bool,
                    ExprTy::I32 => ValTag::I32,
                    ExprTy::U32 => ValTag::U32,
                    ExprTy::Fixed => ValTag::Fixed,
                    ExprTy::Color => ValTag::Color,
                    ExprTy::ColorToken => ValTag::BuiltinColorToken,
                    ExprTy::Dimension => ValTag::Dimension,
                    ExprTy::Entity => ValTag::Entity,
                    ExprTy::Transition => ValTag::Transition,
                    ExprTy::Str => ValTag::ConstStr,
                    ExprTy::Enum(_) => ValTag::Enum,
                    _ => {
                        return Err(invalid(&format!(
                            "has unsupported field type `{}` on `{field_name}`",
                            quote::quote!(#path)
                        )));
                    }
                };
                let default = if optional || ty == ExprTy::Entity {
                    Val::NONE
                } else {
                    match ty {
                        ExprTy::Str => Val::const_str(self.builder.add_str("")),
                        ExprTy::Transition => Val::transition(AnimTransitionSpec {
                            kind_or_ease: mirui_schema::ease::EaseId::Linear as u8,
                            pad: 0,
                            duration_ms: 0,
                            param_raw: 0,
                        }),
                        _ => default_val_for_ty(ty),
                    }
                };
                let enum_hash = match ty {
                    ExprTy::Enum(type_id) => 1 + (self.enum_schema_hash(type_id) % 255) as u8,
                    _ => 0,
                };
                wire.push(ComponentFieldSchema {
                    name_str_idx: self.builder.add_str(&field_name),
                    ty_tag: wire_tag as u8
                        | if optional {
                            OPTIONAL_COMPONENT_FIELD
                        } else {
                            0
                        },
                    enum_hash,
                    default_val: default,
                });
            }
            if wire.len() > usize::from(u8::MAX) {
                return Err(invalid("exceeds 255 component slots"));
            }
            let type_id = self.builder.add_component(&name, wire);
            self.components.insert(name, LocalComponentMeta { type_id });
        }
        Ok(())
    }
}

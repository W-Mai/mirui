//! Registration of module-declared events (`#[event] struct Ping { .. }`, or
//! a struct with `impl Event for Ping { .. }`).

use mirui_schema::api::RouteKind;
use mirvm::format::ModuleEventSchema;
use syn::Type;

use super::Lowerer;
use super::types::{ExprTy, path_to_string, type_short_name};
use crate::error::CompileError;

fn invalid(detail: impl Into<String>) -> CompileError {
    CompileError::Unsupported {
        detail: detail.into(),
    }
}

/// A module event's section index.
#[derive(Clone, Copy, Debug)]
pub(super) struct ModuleEventMeta {
    pub index: u16,
}

fn has_event_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path()
            .segments
            .last()
            .is_some_and(|s| s.ident == "event")
    })
}

impl Lowerer {
    /// Register the `#[event]` structs of the program as module events.
    pub(super) fn register_module_events(
        &mut self,
        structs: &[(String, syn::ItemStruct)],
        event_impls: &[(String, String)],
    ) -> Result<(), CompileError> {
        for (prefix, name) in event_impls {
            let declared = structs
                .iter()
                .find(|(p, s)| p == prefix && s.ident == name)
                .ok_or_else(|| {
                    invalid(format!(
                        "`impl Event for {name}` needs a struct `{name}` beside it"
                    ))
                })?;
            if has_event_attr(&declared.1.attrs) {
                return Err(invalid(format!(
                    "event `{name}` has both `#[event]` and `impl Event`"
                )));
            }
        }
        let declared = structs.iter().filter(|(prefix, s)| {
            has_event_attr(&s.attrs)
                || event_impls
                    .iter()
                    .any(|(p, name)| p == prefix && s.ident == name)
        });
        for (_, item) in declared {
            let name = item.ident.to_string();
            let fail = |detail: &str| invalid(format!("event `{name}` {detail}"));
            if self.module_events.contains_key(&name) {
                return Err(fail("is declared more than once"));
            }
            if !item.generics.params.is_empty() {
                return Err(fail("cannot be generic"));
            }
            let mut field_count = 0usize;
            for (index, field) in item.fields.iter().enumerate() {
                let field_name = field
                    .ident
                    .as_ref()
                    .map_or_else(|| index.to_string(), ToString::to_string);
                let ty = match &field.ty {
                    Type::Path(path) => {
                        let tail = type_short_name(&field.ty);
                        match tail.as_str() {
                            "bool" | "i32" | "u32" | "Fixed" | "Color" | "Entity" => {
                                self.resolve_expr_ty(&tail)
                            }
                            _ => self
                                .enums
                                .get(&path_to_string(&path.path))
                                .filter(|meta| !meta.has_payloads)
                                .map_or(ExprTy::Unknown, |meta| ExprTy::Enum(meta.type_id)),
                        }
                    }
                    _ => ExprTy::Unknown,
                };
                if ty == ExprTy::Unknown {
                    return Err(fail(&format!(
                        "has an unsupported field type on `{field_name}`; help: event \
                         payloads hold `bool`, `i32`, `u32`, `Fixed`, `Color`, `Entity` and \
                         field-less enums"
                    )));
                }
                field_count += 1;
            }
            let payload_slots =
                u8::try_from(field_count).map_err(|_| fail("has more than 255 payload fields"))?;
            let name_str_idx = self.builder.add_str(&name);
            let index = self.builder.add_module_event(ModuleEventSchema {
                name_str_idx,
                route: RouteKind::Notification,
                payload_slots,
            });
            if usize::from(ModuleEventSchema::BIND_BASE) + usize::from(index)
                >= usize::from(mirui_schema::extension::EXTENSION_ID_BASE)
            {
                return Err(fail("exceeds the number of events a module declares"));
            }
            self.module_events.insert(name, ModuleEventMeta { index });
        }
        Ok(())
    }
}

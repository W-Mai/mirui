//! Native [`TextDocument`] storage for module `model!(owned TextDocument)` fields
//! and the document operations of `MRVM` functions.

use alloc::vec::Vec;

use mirui::core::model::{BindType, Model, ModelHandle, ModelRegistration};
use mirui::ecs::{Entity, World};
use mirui::ui::property::{PropertyChange, invalidate_for_change};
use mirui::ui::widgets::text_editing::TextEditing;
use mirui::ui::widgets::{TextDocument, TextEditError};

use crate::ecs_bridge::in_query_scope;
use crate::error::VmError;
use crate::exec::{ExecContext, decode_entity_with_ctx, resolve_str_val};
use crate::format::{DocumentOpKind, ModuleView};
use crate::runtime::{ModuleId, VmRuntime, is_entity_owned_by_module};
use crate::val::{Val, ValTag};

/// The shared handle `TextEditing::new` accepts.
pub(crate) type DocumentHandle = <TextDocument as BindType>::Shared;

/// Registered documents. A released slot keeps its registration and is cleared
/// and reused, so loading and unloading modules does not accumulate documents.
#[derive(Default)]
pub(crate) struct DocumentSlots(Vec<(Option<ModuleId>, DocumentHandle)>);

impl DocumentSlots {
    pub(crate) fn alloc(
        &mut self,
        world: &mut World,
        module: ModuleId,
        capacity: usize,
        text: &str,
    ) -> Val {
        let free = self.0.iter().position(|(owner, _)| owner.is_none());
        let index = match free {
            Some(index) => {
                let (owner, handle) = &mut self.0[index];
                // A retired document may reject the reset while an editor still
                // composes into it; the next owner then inherits its text.
                let _ = handle.set_text("");
                *owner = Some(module);
                index
            }
            None => {
                let handle = <<TextDocument as Model>::Persistence as ModelRegistration<
                    TextDocument,
                >>::register(world, TextDocument::new(), None);
                self.0.push((Some(module), handle));
                self.0.len() - 1
            }
        };
        // The verifier has applied both to a fresh document.
        let handle = &self.0[index].1;
        let _ = handle.set_capacity(capacity);
        let _ = handle.set_text(text);
        Val::text_document(index as u32)
    }

    pub(crate) fn get(&self, module: ModuleId, value: Val) -> Result<DocumentHandle, VmError> {
        self.0
            .get(value.as_text_document()? as usize)
            .filter(|(owner, _)| *owner == Some(module))
            .map(|(_, handle)| handle.clone())
            .ok_or(VmError::ModelSlotNotFound)
    }

    /// Release the module's documents that no value in `live` refers to.
    pub(crate) fn retain(&mut self, module: ModuleId, live: impl Iterator<Item = Val> + Clone) {
        for (index, (owner, _)) in self.0.iter_mut().enumerate() {
            if *owner == Some(module)
                && !live.clone().any(|value| {
                    value
                        .as_text_document()
                        .is_ok_and(|id| id as usize == index)
                })
            {
                *owner = None;
            }
        }
    }
}

fn edit_result(result: Result<(), TextEditError>) -> Result<Val, VmError> {
    match result {
        Ok(()) => Ok(Val::UNIT),
        // Modules can test for failure; the error value carries no fields.
        Err(_) => Ok(Val::wrap_err(Val::UNIT)),
    }
}

fn as_len(value: Val) -> Result<usize, VmError> {
    match value.tag_enum() {
        Some(ValTag::U32) => Ok(value.as_u32()? as usize),
        _ => usize::try_from(value.as_i32()?).map_err(|_| VmError::TypeMismatch),
    }
}

fn count(value: usize) -> Result<Val, VmError> {
    u32::try_from(value)
        .map(Val::u32)
        .map_err(|_| VmError::ScratchBufferOverflow)
}

fn scratch_text(rt: &mut VmRuntime, text: &str) -> Result<Val, VmError> {
    let offset = u16::try_from(rt.scratch.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
    let length = u16::try_from(text.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
    rt.scratch.push_str_bounded(text)?;
    Ok(Val::scratch_str(offset, length))
}

/// Run one document operation. `receiver` is a module document, or an entity
/// whose `TextEditing` component a query reached.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    rt: &mut VmRuntime,
    world: &mut World,
    module: ModuleId,
    view: ModuleView<'_>,
    ctx: ExecContext,
    kind: DocumentOpKind,
    receiver: Val,
    args: &[Val],
) -> Result<Val, VmError> {
    if receiver.as_text_document().is_ok() {
        let handle = rt.documents.get(module, receiver)?;
        return document_op(rt, module, view, &handle, kind, args);
    }
    let entity: Entity = decode_entity_with_ctx(receiver, ctx)?;
    if !in_query_scope(world, module, entity) {
        return Err(VmError::PermissionDenied);
    }
    match kind {
        DocumentOpKind::SetText => {
            if !is_entity_owned_by_module(world, entity, module) {
                return Err(VmError::PermissionDenied);
            }
            let text = resolve_str_val(module, args[0], view, &rt.scratch, &rt.string_slots)?;
            let editing = world
                .get_mut::<TextEditing>(entity)
                .ok_or(VmError::TypeMismatch)?;
            let result = editing.set_text(text);
            invalidate_for_change(world, entity, PropertyChange::Layout);
            edit_result(result)
        }
        _ => {
            let editing = world
                .get::<TextEditing>(entity)
                .ok_or(VmError::TypeMismatch)?;
            match kind {
                DocumentOpKind::Text => editing.read(|text| scratch_text(rt, text)),
                DocumentOpKind::Len => count(editing.len()),
                DocumentOpKind::IsEmpty => Ok(Val::bool(editing.is_empty())),
                DocumentOpKind::Capacity => count(editing.capacity()),
                _ => Err(VmError::TypeMismatch),
            }
        }
    }
}

fn document_op(
    rt: &mut VmRuntime,
    module: ModuleId,
    view: ModuleView<'_>,
    handle: &DocumentHandle,
    kind: DocumentOpKind,
    args: &[Val],
) -> Result<Val, VmError> {
    match kind {
        DocumentOpKind::Text => ModelHandle::read(handle, |document| {
            document.read(|text| scratch_text(rt, text))
        }),
        DocumentOpKind::Len => count(ModelHandle::read(handle, TextDocument::len)),
        DocumentOpKind::IsEmpty => Ok(Val::bool(ModelHandle::read(handle, TextDocument::is_empty))),
        // `revision` and `capacity` subscribe the active effect, as natively.
        DocumentOpKind::Revision => Ok(Val::u32(handle.revision() as u32)),
        DocumentOpKind::Capacity => count(handle.capacity()),
        DocumentOpKind::SetText => {
            let text = resolve_str_val(module, args[0], view, &rt.scratch, &rt.string_slots)?;
            edit_result(handle.set_text(text))
        }
        DocumentOpKind::SetCapacity => {
            let capacity = as_len(args[0])?;
            let maximum = usize::from(rt.limits.max_text_capacity);
            if capacity > maximum {
                return edit_result(Err(TextEditError::CapacityLimit { capacity, maximum }));
            }
            edit_result(handle.set_capacity(capacity))
        }
        DocumentOpKind::Replace => {
            let range = as_len(args[0])?..as_len(args[1])?;
            let text = resolve_str_val(module, args[2], view, &rt.scratch, &rt.string_slots)?;
            edit_result(handle.replace(range, text))
        }
    }
}

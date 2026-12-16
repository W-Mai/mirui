//! State that can outlive a preview's World while its replacement is in flight.

use alloc::string::String;
use alloc::vec::Vec;
use mirui::core::resource::SharedBytes;

use mirui::ecs::World;
use mirvm::{ModuleId, Val, VmError, VmRuntime, format::ModelFieldSchema, val::ValTag};

pub(super) struct Checkpoint {
    fields: Vec<Field>,
    names: String,
    module: Option<usize>,
    pub(super) preview: u16,
}

struct Field {
    model: core::ops::Range<usize>,
    name: core::ops::Range<usize>,
    flags: u16,
    value: Val,
}

// Never copy an index into the outgoing VM's heap, handle or literal tables.
fn portable(value: Val) -> bool {
    match value.tag_enum() {
        Some(ValTag::EnumPayload) => value.enum_unwrap_payload().is_ok_and(portable),
        Some(
            ValTag::Unit
            | ValTag::Bool
            | ValTag::I32
            | ValTag::U32
            | ValTag::F32
            | ValTag::Fixed
            | ValTag::Color
            | ValTag::BuiltinColorToken
            | ValTag::Dimension
            | ValTag::Enum
            | ValTag::None,
        ) => true,
        _ => false,
    }
}

impl Checkpoint {
    pub(super) fn capture(
        world: &World,
        mid: ModuleId,
        module: Option<&str>,
        preview: u16,
    ) -> Option<Self> {
        let rt = world.resource::<VmRuntime>()?;
        let slots = rt.module_model_slots(mid)?;
        let mut count = 0;
        let mut bytes = module.map_or(0, str::len);
        for &id in slots {
            let slot = rt.get_model_slot(id)?;
            if rt.find_model_slot(mid, &slot.name) != Some(id) {
                return None;
            }
            count += slot.fields.len();
            bytes += slot.name.len();
            for field in &slot.fields {
                if !portable(field.value) {
                    return None;
                }
                bytes += field.name.len();
            }
        }
        // Two fallible allocations per suspended upload, none per tick or field.
        let mut names = String::new();
        let mut fields = Vec::new();
        names.try_reserve_exact(bytes).ok()?;
        fields.try_reserve_exact(count).ok()?;
        if let Some(module) = module {
            names.push_str(module);
        }
        for &id in slots {
            let slot = rt.get_model_slot(id)?;
            let start = names.len();
            names.push_str(&slot.name);
            let model = start..names.len();
            for field in &slot.fields {
                let start = names.len();
                names.push_str(&field.name);
                fields.push(Field {
                    model: model.clone(),
                    name: start..names.len(),
                    flags: field.schema_flags,
                    value: field.value,
                });
            }
        }
        Some(Self {
            fields,
            names,
            module: module.map(str::len),
            preview,
        })
    }

    pub(super) fn module_name(&self) -> Option<&str> {
        self.module.map(|len| &self.names[..len])
    }

    pub(super) fn restore(&self, world: &mut World, mid: ModuleId) -> Result<(), VmError> {
        for saved in &self.fields {
            let rt = world
                .resource::<VmRuntime>()
                .ok_or(VmError::ModuleNotFound)?;
            let Some(id) = rt.find_model_slot(mid, &self.names[saved.model.clone()]) else {
                continue;
            };
            let slot = rt.get_model_slot(id).ok_or(VmError::ModelSlotNotFound)?;
            let Some(index) = slot.field_index(&self.names[saved.name.clone()]) else {
                continue;
            };
            let field = &slot.fields[usize::from(index)];
            // The schema carries optional and enum identity even when the
            // current value is None or a different variant has a payload.
            if field.schema_flags != saved.flags
                || (field.value.tag != saved.value.tag
                    && ModelFieldSchema::inner_tag_flags(saved.flags).is_none())
            {
                continue;
            }
            let mut value = saved.value;
            if value.tag_enum() == Some(ValTag::Enum)
                && field.value.tag_enum() == Some(ValTag::Enum)
            {
                value.flags = field.value.flags;
            }
            VmRuntime::set_model_field(world, id, index, value)?;
        }
        Ok(())
    }
}

/// A suspended program needs contiguous memory to run, but not to wait.
/// Keep its bytes in small blocks if the incoming allocation cannot fit.
pub(super) struct ParkedPackage {
    blocks: Vec<Vec<u8>>,
}

impl ParkedPackage {
    const BLOCK: usize = 4096;

    pub(super) fn save(bytes: &[u8]) -> Option<Self> {
        let mut blocks = Vec::new();
        blocks
            .try_reserve_exact(bytes.len().div_ceil(Self::BLOCK))
            .ok()?;
        for chunk in bytes.chunks(Self::BLOCK) {
            let mut block = Vec::new();
            block.try_reserve_exact(chunk.len()).ok()?;
            block.extend_from_slice(chunk);
            blocks.push(block);
        }
        Some(Self { blocks })
    }

    pub(super) fn restore(self, mut buffer: Vec<u8>) -> Option<SharedBytes> {
        buffer.clear();
        buffer
            .try_reserve_exact(self.blocks.iter().map(Vec::len).sum())
            .ok()?;
        for block in self.blocks {
            buffer.extend_from_slice(&block);
        }
        Some(buffer.into())
    }
}

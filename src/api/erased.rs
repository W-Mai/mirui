//! The stand-ins an erased generic callable is instantiated at: one native
//! instantiation serves every type a module fills the parameter with.

use mirui_schema::api::{MAX_ERASED_SLOTS, TyRef};

use super::abi::{ApiType, ApiValue, NativeAbi};

const SLOTS: usize = MAX_ERASED_SLOTS as usize;

/// A value of a module type filling erased type parameter `I` of kind
/// [`ParamKind::Value`](mirui_schema::api::ParamKind::Value): its slots,
/// padded to [`MAX_ERASED_SLOTS`], kept without looking inside. Two values
/// are equal when their slots are, which is the derived equality of the
/// plain values the parameter takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DynValue<const I: u8> {
    slots: [u64; SLOTS],
}

impl<const I: u8> DynValue<I> {
    /// The value whose first slots are `slots`, padded with zero bits.
    pub fn from_raw(slots: &[u64]) -> Self {
        let mut raw = [0; SLOTS];
        let n = slots.len().min(SLOTS);
        raw[..n].copy_from_slice(&slots[..n]);
        Self { slots: raw }
    }

    /// The value's slots, padding included.
    pub fn raw(&self) -> &[u64; SLOTS] {
        &self.slots
    }
}

impl<const I: u8> ApiType for DynValue<I> {
    const TY: TyRef = TyRef::Param(I);
    const SLOTS: usize = SLOTS;
}

impl<const I: u8> ApiValue for DynValue<I> {
    fn read<A: NativeAbi>(
        _cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        _base: usize,
    ) -> Result<Self, A::Trap> {
        let mut raw = [0; SLOTS];
        for (bits, slot) in raw.iter_mut().zip(slots) {
            *bits = A::get_raw(*slot);
        }
        Ok(Self { slots: raw })
    }

    fn write<A: NativeAbi>(self, _cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap> {
        for (slot, bits) in out.iter_mut().zip(self.slots) {
            *slot = A::put_raw(bits);
        }
        Ok(())
    }
}

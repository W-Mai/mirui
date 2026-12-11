//! Bidirectional scalar conversions between `mirvm::Val` and `WireVal`.

use mirui::types::Fixed;
use mirvm::Val;
use mirvm::val::ValTag;

use crate::wire::WireVal;

pub(super) fn vm_val_to_wire(val: Val) -> Option<WireVal<'static>> {
    match val.tag_enum()? {
        ValTag::Bool => Some(WireVal::Bool(val.as_bool().ok()?)),
        ValTag::I32 => Some(WireVal::I32(val.as_i32().ok()?)),
        ValTag::U32 => Some(WireVal::I32(val.as_u32().ok()? as i32)),
        ValTag::Fixed => Some(WireVal::FixedBits(val.as_fixed().ok()?.to_bits())),
        ValTag::F32 => Some(WireVal::FixedBits(
            Fixed::from_f32(val.as_f32().ok()?).to_bits(),
        )),
        _ => None,
    }
}

pub(super) fn wire_val_to_vm(val: WireVal<'_>, existing_tag: Option<ValTag>) -> Option<Val> {
    match val {
        WireVal::Bool(b) => Some(Val::bool(b)),
        WireVal::I32(n) => match existing_tag {
            Some(ValTag::U32) => Some(Val::u32(n.max(0) as u32)),
            Some(ValTag::Fixed) => Some(Val::fixed(Fixed::from_int(n))),
            Some(ValTag::F32) => Some(Val::f32(n as f32)),
            _ => Some(Val::i32(n)),
        },
        WireVal::FixedBits(bits) => {
            let fx = Fixed::from_bits(bits);
            match existing_tag {
                Some(ValTag::F32) => Some(Val::f32(fx.to_f32())),
                Some(ValTag::I32) => Some(Val::i32(fx.to_int())),
                _ => Some(Val::fixed(fx)),
            }
        }
        WireVal::Str(raw) => {
            let s = raw.trim();
            if s == "true" {
                return Some(Val::bool(true));
            }
            if s == "false" {
                return Some(Val::bool(false));
            }
            if matches!(existing_tag, Some(ValTag::Fixed))
                && let Ok(f) = s.parse::<f32>()
            {
                return Some(Val::fixed(Fixed::from_f32(f)));
            }
            if let Ok(n) = s.parse::<i32>() {
                return wire_val_to_vm(WireVal::I32(n), existing_tag);
            }
            s.parse::<f32>()
                .ok()
                .map(|f| Val::fixed(Fixed::from_f32(f)))
        }
    }
}

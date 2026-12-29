//! Zero-heap-alloc bidirectional conversions between `mirvm::Val` (and live string slots) and `WireVal`.

use core::fmt;

use mirui::types::{Color, Fixed};
use mirvm::inspect::{HostFieldValue, parse_hex_color, string_field_fingerprint};
use mirvm::val::{HandleKind, ValTag};
use mirvm::{Val, VmRuntime};

use crate::wire::WireVal;

/// Stack scratch buffer for formatting short wire scalar texts (`#rrggbbaa`, `#disc`, `u32`, `f32`)
/// without touching the MCU heap during `ModelDelta` scans.
pub(super) struct WireScratch {
    buf: [u8; 32],
    len: usize,
}

impl WireScratch {
    pub(super) const fn new() -> Self {
        Self {
            buf: [0u8; 32],
            len: 0,
        }
    }

    pub(super) fn fmt(&mut self, args: fmt::Arguments<'_>) -> Option<&str> {
        self.len = 0;
        fmt::write(self, args).ok()?;
        core::str::from_utf8(&self.buf[..self.len]).ok()
    }
}

impl fmt::Write for WireScratch {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let bytes = s.as_bytes();
        let next = self.len.checked_add(bytes.len()).ok_or(fmt::Error)?;
        if next > self.buf.len() {
            return Err(fmt::Error);
        }
        self.buf[self.len..next].copy_from_slice(bytes);
        self.len = next;
        Ok(())
    }
}

/// Returns `true` if `val` can be mirrored over `ModelDelta`.
pub(super) fn is_wire_mirrorable(rt: &VmRuntime, val: Val) -> bool {
    if HostFieldValue::from_scalar_val(val).is_some() {
        return true;
    }
    val.tag == ValTag::Handle as u8
        && val.aux == HandleKind::StringSlot as u8
        && rt.read_string_slot(val.data).is_some()
}

/// Fingerprint of a slot's logical value for delta detection (hashes `StringSlot` contents
/// so in-place string mutations whose handle `Val` bits stay constant still emit `ModelDelta`).
pub(super) fn field_fingerprint(rt: &VmRuntime, val: Val) -> u64 {
    if val.tag == ValTag::Handle as u8
        && val.aux == HandleKind::StringSlot as u8
        && let Some(s) = rt.read_string_slot(val.data)
    {
        return string_field_fingerprint(s);
    }
    val.to_bits()
}

pub(super) fn host_val_to_wire<'a>(
    val: HostFieldValue<'a>,
    scratch: &'a mut WireScratch,
) -> Option<WireVal<'a>> {
    match val {
        HostFieldValue::Bool(b) => Some(WireVal::Bool(b)),
        HostFieldValue::I32(n) => Some(WireVal::I32(n)),
        HostFieldValue::U32(u) => {
            if let Ok(i) = i32::try_from(u) {
                Some(WireVal::I32(i))
            } else {
                Some(WireVal::Str(scratch.fmt(format_args!("{u}"))?))
            }
        }
        HostFieldValue::Fixed(fx) => Some(WireVal::FixedBits(fx.to_bits())),
        HostFieldValue::F32(f) => Some(WireVal::Str(scratch.fmt(format_args!("{f}"))?)),
        HostFieldValue::Color(c) => Some(WireVal::Str(scratch.fmt(format_args!(
            "#{:02x}{:02x}{:02x}{:02x}",
            c.r, c.g, c.b, c.a
        ))?)),
        HostFieldValue::Enum(tag) => Some(WireVal::Str(scratch.fmt(format_args!("#{tag}"))?)),
        HostFieldValue::Str(s) => Some(WireVal::Str(s)),
    }
}

pub(super) fn vm_val_to_wire<'a>(
    rt: &'a VmRuntime,
    val: Val,
    scratch: &'a mut WireScratch,
) -> Option<WireVal<'a>> {
    let field_val = if let Some(scalar) = HostFieldValue::from_scalar_val(val) {
        scalar
    } else if val.tag == ValTag::Handle as u8 && val.aux == HandleKind::StringSlot as u8 {
        HostFieldValue::Str(rt.read_string_slot(val.data)?)
    } else {
        return None;
    };
    host_val_to_wire(field_val, scratch)
}

pub(super) fn wire_val_to_vm(val: WireVal<'_>, existing: Option<Val>) -> Option<Val> {
    let existing_tag = existing.and_then(Val::tag_enum);
    match val {
        WireVal::Bool(b) => Some(Val::bool(b)),
        WireVal::I32(n) => match existing_tag {
            Some(ValTag::U32) => Some(Val::u32(n as u32)),
            Some(ValTag::Fixed) => Some(Val::fixed(Fixed::from_int(n))),
            Some(ValTag::F32) => Some(Val::f32(n as f32)),
            Some(ValTag::Enum) => {
                let mut next = existing?;
                next.data = n.max(0) as u32;
                Some(next)
            }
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
            match existing_tag {
                Some(ValTag::Color) => {
                    return parse_hex_color(s)
                        .map(|(r, g, b, a)| Val::color(Color::rgba(r, g, b, a)));
                }
                Some(ValTag::Bool) => {
                    return match s {
                        "true" | "1" => Some(Val::bool(true)),
                        "false" | "0" => Some(Val::bool(false)),
                        _ => None,
                    };
                }
                Some(ValTag::I32) => return s.parse::<i32>().ok().map(Val::i32),
                Some(ValTag::Enum) => {
                    let disc = s.strip_prefix('#').unwrap_or(s).parse::<u32>().ok()?;
                    let mut next = existing?;
                    next.data = disc;
                    return Some(next);
                }
                Some(ValTag::U32) => return s.parse::<u32>().ok().map(Val::u32),
                Some(ValTag::F32) => {
                    return s
                        .parse::<f32>()
                        .ok()
                        .filter(|f| f.is_finite())
                        .map(Val::f32);
                }
                Some(ValTag::Fixed) => {
                    return s
                        .parse::<f32>()
                        .ok()
                        .filter(|f| f.is_finite())
                        .map(|f| Val::fixed(Fixed::from_f32(f)));
                }
                _ => {}
            }
            if s == "true" {
                return Some(Val::bool(true));
            }
            if s == "false" {
                return Some(Val::bool(false));
            }
            if s.starts_with('#')
                && let Some((r, g, b, a)) = parse_hex_color(s)
            {
                return Some(Val::color(Color::rgba(r, g, b, a)));
            }
            if let Ok(n) = s.parse::<i32>() {
                return wire_val_to_vm(WireVal::I32(n), existing);
            }
            s.parse::<f32>()
                .ok()
                .filter(|f| f.is_finite())
                .map(|f| Val::fixed(Fixed::from_f32(f)))
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/device/mirror/val.rs"]
mod tests;

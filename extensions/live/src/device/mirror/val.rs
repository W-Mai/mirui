//! Zero-heap-alloc bidirectional conversions between `mirvm::Val` (and live string slots) and `WireVal`.

use core::fmt;

use mirui::types::{Color, Fixed};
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

pub(super) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Returns `true` if `val` can be mirrored over `ModelDelta`.
pub(super) fn is_wire_mirrorable(rt: &VmRuntime, val: Val) -> bool {
    match val.tag_enum() {
        Some(
            ValTag::Bool
            | ValTag::I32
            | ValTag::U32
            | ValTag::Fixed
            | ValTag::F32
            | ValTag::Color
            | ValTag::Enum,
        ) => true,
        Some(ValTag::Handle) if val.aux == HandleKind::StringSlot as u8 => {
            rt.read_string_slot(val.data).is_some()
        }
        _ => false,
    }
}

/// Fingerprint of a slot's logical value for delta detection (hashes `StringSlot` contents
/// so in-place string mutations whose handle `Val` bits stay constant still emit `ModelDelta`).
pub(super) fn field_fingerprint(rt: &VmRuntime, val: Val) -> u64 {
    if val.tag == ValTag::Handle as u8
        && val.aux == HandleKind::StringSlot as u8
        && let Some(s) = rt.read_string_slot(val.data)
    {
        return fnv1a64(s.as_bytes()) ^ 0x5354_525f_534c_4f54;
    }
    val.to_bits()
}

pub(super) fn scalar_val_to_wire<'a>(
    val: Val,
    scratch: &'a mut WireScratch,
) -> Option<WireVal<'a>> {
    match val.tag_enum()? {
        ValTag::Bool => Some(WireVal::Bool(val.as_bool().ok()?)),
        ValTag::I32 => Some(WireVal::I32(val.as_i32().ok()?)),
        ValTag::U32 => {
            let u = val.as_u32().ok()?;
            if let Ok(i) = i32::try_from(u) {
                Some(WireVal::I32(i))
            } else {
                Some(WireVal::Str(scratch.fmt(format_args!("{u}"))?))
            }
        }
        ValTag::Fixed => Some(WireVal::FixedBits(val.as_fixed().ok()?.to_bits())),
        ValTag::F32 => Some(WireVal::Str(
            scratch.fmt(format_args!("{}", val.as_f32().ok()?))?,
        )),
        ValTag::Color => {
            let [r, g, b, a] = val.data.to_le_bytes();
            Some(WireVal::Str(
                scratch.fmt(format_args!("#{r:02x}{g:02x}{b:02x}{a:02x}"))?,
            ))
        }
        ValTag::Enum => Some(WireVal::Str(scratch.fmt(format_args!("#{}", val.data))?)),
        _ => None,
    }
}

pub(super) fn vm_val_to_wire<'a>(
    rt: &'a VmRuntime,
    val: Val,
    scratch: &'a mut WireScratch,
) -> Option<WireVal<'a>> {
    if val.tag == ValTag::Handle as u8 && val.aux == HandleKind::StringSlot as u8 {
        return Some(WireVal::Str(rt.read_string_slot(val.data)?));
    }
    scalar_val_to_wire(val, scratch)
}

pub(super) fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.trim().strip_prefix('#')?;
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(Color::rgba(r, g, b, 255))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(Color::rgba(r, g, b, a))
        }
        _ => None,
    }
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
                Some(ValTag::Color) => return parse_hex_color(s).map(Val::color),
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
            if let Some(color) = parse_hex_color(s) {
                return Some(Val::color(color));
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

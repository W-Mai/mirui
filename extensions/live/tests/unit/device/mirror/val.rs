use super::*;

#[test]
fn wire_val_to_vm_does_not_misparse_numeric_strings_as_hex_colors() {
    let i32_slot = Some(Val::i32(0));
    let bool_slot = Some(Val::bool(false));

    // 3-, 4-, 6-, and 8-digit decimals must parse as integers, never colors.
    assert_eq!(
        wire_val_to_vm(WireVal::Str("100"), i32_slot),
        Some(Val::i32(100))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("255"), i32_slot),
        Some(Val::i32(255))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("1000"), i32_slot),
        Some(Val::i32(1000))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("123456"), i32_slot),
        Some(Val::i32(123456))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("12345678"), i32_slot),
        Some(Val::i32(12345678))
    );
    assert_eq!(wire_val_to_vm(WireVal::Str("1e5"), i32_slot), None);
    assert_eq!(wire_val_to_vm(WireVal::Str("#ff00aa"), i32_slot), None);

    // Bool slots reject non-boolean strings instead of corrupting the slot tag.
    assert_eq!(
        wire_val_to_vm(WireVal::Str("true"), bool_slot),
        Some(Val::bool(true))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("0"), bool_slot),
        Some(Val::bool(false))
    );
    assert_eq!(wire_val_to_vm(WireVal::Str("100"), bool_slot), None);
    assert_eq!(wire_val_to_vm(WireVal::Str("1e5"), bool_slot), None);

    // Untyped fallback still parses numeric strings as numbers and `#`-prefixed strings as colors.
    assert_eq!(
        wire_val_to_vm(WireVal::Str("100"), None),
        Some(Val::i32(100))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("255"), None),
        Some(Val::i32(255))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("1000"), None),
        Some(Val::i32(1000))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("123456"), None),
        Some(Val::i32(123456))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("1e5"), None),
        Some(Val::fixed(Fixed::from_f32(1e5)))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("#ff8800"), None),
        Some(Val::color(Color::rgba(0xff, 0x88, 0x00, 0xff)))
    );
    assert_eq!(
        wire_val_to_vm(WireVal::Str("#ff880080"), None),
        Some(Val::color(Color::rgba(0xff, 0x88, 0x00, 0x80)))
    );
    assert_eq!(
        wire_val_to_vm(
            WireVal::Str("ff8800"),
            Some(Val::color(Color::rgba(0, 0, 0, 255)))
        ),
        Some(Val::color(Color::rgba(0xff, 0x88, 0x00, 0xff)))
    );
}

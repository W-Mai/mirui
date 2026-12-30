use super::*;

#[test]
fn parse_typed_wire_val_handles_explicit_and_inferred_scalars() {
    assert_eq!(
        parse_typed_wire_val("bool", "true"),
        mirui_live::wire::WireVal::Bool(true)
    );
    assert_eq!(
        parse_typed_wire_val("u8", "42"),
        mirui_live::wire::WireVal::I32(42)
    );
    assert_eq!(
        parse_typed_wire_val("fixed", "1.5"),
        mirui_live::wire::WireVal::FixedBits(384)
    );
    assert_eq!(
        parse_typed_wire_val("str", "123"),
        mirui_live::wire::WireVal::Str("123")
    );
    assert_eq!(
        parse_typed_wire_val("", "false"),
        mirui_live::wire::WireVal::Bool(false)
    );
    assert_eq!(
        parse_typed_wire_val("", "99"),
        mirui_live::wire::WireVal::I32(99)
    );
}

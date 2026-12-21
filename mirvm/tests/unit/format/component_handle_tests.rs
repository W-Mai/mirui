use super::*;
use crate::model::ModelSlotId;

#[test]
fn a_handle_field_holds_a_model_handle_as_a_plain_value() {
    let field = ComponentFieldSchema {
        name_str_idx: 0,
        ty_tag: ValTag::Handle as u8,
        enum_hash: 0,
        default_val: Val::UNIT,
    };
    assert!(field.accepts(ModelSlotId(3).handle(0)));
    assert!(field.accepts(ModelSlotId(3).handle(0x0001_0002)));
    assert!(!field.accepts(Val::handle(crate::val::HandleKind::StringSlot, 3)));
    assert!(!field.accepts(Val::i32(3)));
}

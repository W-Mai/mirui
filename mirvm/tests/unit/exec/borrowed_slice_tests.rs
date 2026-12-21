use super::*;
use crate::format::{ModuleBuilder, verify_module_unchecked_slice};

#[test]
fn byte_slice_checks_bounds_owner_and_recycled_string_slots() {
    let mut rt = VmRuntime::new();
    let module = ModuleId(0);
    let mut builder = ModuleBuilder::new();
    let literal = builder.add_str("α");
    let bytes = builder.encode();
    let view = verify_module_unchecked_slice(&bytes);
    let slot = rt.alloc_string_slot(module, "α").unwrap();
    let dynamic = rt.borrow_bytes(module, slot).unwrap();
    assert_eq!(rt.borrow_bytes(module, slot).unwrap(), dynamic);
    assert_eq!(rt.borrow_arena.len(), 1);
    for reference in [Val::reference(RefRegion::LiteralBytes, literal, 0), dynamic] {
        assert_eq!(
            ref_read(&rt, view, module, 0, reference, 1),
            Some(Val::u32(0xb1))
        );
        assert_eq!(ref_read(&rt, view, module, 0, reference, 2), None);
        assert!(!ref_write(&mut rt, module, 0, 0, reference, 0, Val::u32(1)));
    }
    assert_eq!(ref_read(&rt, view, ModuleId(1), 0, dynamic, 0), None);
    rt.drop_value(module, Val::string_slot(slot));
    assert_eq!(rt.alloc_string_slot(module, "new").unwrap(), slot);
    assert_eq!(ref_read(&rt, view, module, 0, dynamic, 0), None);
    rt.close_borrow_arena(0);
    assert_eq!(rt.read_string_slot(slot), Some("new"));
}

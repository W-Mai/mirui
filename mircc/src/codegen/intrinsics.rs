//! Intrinsic table: `Callee::Intrinsic(name)` → `NativeCall` into namespace `lang`.
//!
//! The table is the VM's own ([`mirvm::lang::INTRINSICS`]), so a local ID
//! always names the thunk the VM runs for it. Unknown names are a
//! code-generation error (a front-end bug).
//!
//! Slot widths come from the call site (argument and result types), so one
//! generic intrinsic such as `Vec::push` may be imported several times with
//! different widths; the import entry records `param_slots` / `ret_slots`.
//!
//! Names follow `Type::method` as produced by the front end. Entries the code
//! generator uses itself:
//!
//! - `vec::push_handle(handle: Vec<T>, elem)` appends to the handle, for
//!   `vec![..]` literals;
//! - `vec::from_elem(elem, n: usize, owns: bool) -> Vec<T>` for `vec![x; n]`;
//! - `Vec::from_array(array, elem_slots: u32, owns: bool) -> Vec<T>`.
//!
//! `owns` tells the VM that the elements hold strings or vectors the
//! vector releases when it is dropped.

pub use mirvm::lang::{INTRINSICS, NAMESPACE as LANG_NAMESPACE, intrinsic_id};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup() {
        assert_eq!(intrinsic_id("Model::child"), Some(0));
        assert!(intrinsic_id("String::add").is_some());
        assert!(intrinsic_id("str::len").is_some());
        assert!(INTRINSICS.contains(&"fmt::Fixed"));
        assert_eq!(intrinsic_id("nope::nope"), None);
    }
}

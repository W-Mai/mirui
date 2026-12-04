//! Intrinsic table: `Callee::Intrinsic(name)` → `NativeCall` into namespace `lang`.
//!
//! The local ID of an intrinsic is its index in [`INTRINSICS`], which is sorted
//! by name (byte order) so IDs are stable when the list only grows at the
//! end of a group; changing the list changes the IDs, so the VM side's `lang`
//! thunk table must be generated from the same list. Unknown names are a
//! code-generation error (a front-end bug).
//!
//! Slot widths come from the call site (argument and result types), so one
//! generic intrinsic such as `Vec::push` may be imported several times with
//! different widths; the import entry records `param_slots` / `ret_slots`.
//!
//! Names follow `Type::method` as produced by the front end. The two
//! lower-case `vec::*` entries are used by the code generator itself for
//! `vec![..]` literals:
//!
//! - `vec::from_elem(elem, n: usize) -> Vec<T>` for `vec![x; n]`;
//! - `vec::push_handle(handle: Vec<T>, elem)` appends to the handle.

/// Namespace of every intrinsic import.
pub const LANG_NAMESPACE: &str = "lang";

/// All intrinsic names, sorted. Index = local ID in namespace `lang`.
pub const INTRINSICS: &[&str] = &[
    "String::as_str",
    "String::clear",
    "String::from",
    "String::is_empty",
    "String::len",
    "String::new",
    "String::push",
    "String::push_str",
    "Vec::clear",
    "Vec::contains",
    "Vec::get",
    "Vec::index_ref",
    "Vec::insert",
    "Vec::is_empty",
    "Vec::len",
    "Vec::new",
    "Vec::pop",
    "Vec::push",
    "Vec::remove",
    "Vec::with_capacity",
    "char::is_alphabetic",
    "char::is_alphanumeric",
    "char::is_ascii_digit",
    "char::is_whitespace",
    "char::to_ascii_lowercase",
    "char::to_ascii_uppercase",
    "char::to_digit",
    "f32::abs",
    "f32::atan2",
    "f32::ceil",
    "f32::clamp",
    "f32::cos",
    "f32::floor",
    "f32::max",
    "f32::min",
    "f32::powf",
    "f32::powi",
    "f32::round",
    "f32::sin",
    "f32::sqrt",
    "f32::tan",
    "f64::abs",
    "f64::ceil",
    "f64::floor",
    "f64::round",
    "f64::sqrt",
    "fmt::bool",
    "fmt::char",
    "fmt::f32",
    "fmt::f64",
    "fmt::i32",
    "fmt::i64",
    "fmt::str",
    "fmt::u32",
    "fmt::u64",
    "str::chars",
    "str::cmp",
    "str::contains",
    "str::ends_with",
    "str::eq",
    "str::find",
    "str::is_empty",
    "str::len",
    "str::parse_f32",
    "str::parse_i32",
    "str::slice",
    "str::starts_with",
    "str::to_lowercase",
    "str::to_string",
    "str::to_uppercase",
    "str::trim",
    "vec::from_elem",
    "vec::push_handle",
];

/// Local ID of an intrinsic in namespace [`LANG_NAMESPACE`].
pub fn intrinsic_id(name: &str) -> Option<u16> {
    INTRINSICS
        .binary_search(&name)
        .ok()
        .and_then(|i| u16::try_from(i).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sorted_and_unique() {
        for pair in INTRINSICS.windows(2) {
            assert!(pair[0] < pair[1], "{} !< {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn lookup() {
        assert_eq!(intrinsic_id("String::as_str"), Some(0));
        assert!(intrinsic_id("str::len").is_some());
        assert_eq!(intrinsic_id("nope::nope"), None);
    }
}

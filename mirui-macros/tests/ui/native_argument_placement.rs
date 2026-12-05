use mirui::native;

/// A second role.
#[native(namespace = "placement", event, resource)]
#[derive(Clone, Copy)]
pub struct TwoRoles;

/// A second representation.
#[native(namespace = "placement", opaque, packed)]
#[derive(Clone, Copy)]
pub struct TwoReprs;

/// A role option outside its role.
#[native(namespace = "placement", widget, direction = "row")]
#[derive(Clone, Copy, Default)]
pub struct LooseOption;

/// A role option inside another role.
#[native(namespace = "placement", event(writable))]
#[derive(Clone, Copy)]
pub struct WrongRole;

/// Component builders written as an impl option.
#[native(namespace = "placement", component, builders)]
#[derive(Clone, Copy)]
pub struct LooseBuilders;

fn main() {}

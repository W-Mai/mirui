//! Static schema descriptors for external widget/property/event extensions.
//!
//! External crates (such as `mirui-sprite-stack` or host engines) describe their
//! widgets and properties through [`ExtensionSchema`] rather than hardcoding
//! widget names into `mirui-macros`, `mircc`, or `mirvm`.

use crate::enchant::EnchantArgDesc;
use crate::event::EventRouteKind;
use crate::prop::PropValueKind;
use crate::widget::DefaultDirection;

/// Base numeric ID reserved for external plugin widgets, properties, and events
/// so extension IDs never collide with built-in schema IDs (`0..0x7FFF`).
pub const EXTENSION_ID_BASE: u16 = 0x8000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionPropDesc {
    pub local_id: u16,
    pub attr_name: &'static str,
    pub value_kind: PropValueKind,
    pub supports_reactive: bool,
    pub supports_responsive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionEventDesc {
    pub local_id: u16,
    pub name: &'static str,
    pub route: EventRouteKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionWidgetDesc {
    pub local_id: u16,
    pub name: &'static str,
    pub primary_attr: Option<&'static str>,
    pub default_direction: DefaultDirection,
    pub greedy_viewport: bool,
    pub props: &'static [ExtensionPropDesc],
    pub events: &'static [ExtensionEventDesc],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionEnchantDesc {
    pub local_id: u16,
    pub name: &'static str,
    pub args: &'static [EnchantArgDesc],
    pub supports_id_ref: bool,
    pub run_before_props: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensionSchema {
    pub namespace: &'static str,
    pub version: u16,
    pub widgets: &'static [ExtensionWidgetDesc],
    pub enchants: &'static [ExtensionEnchantDesc],
}

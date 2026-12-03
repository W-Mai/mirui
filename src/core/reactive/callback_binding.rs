//! Roles in the authoring schema for callback parameters.

/// A parameter's source and access mode in a callback declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BindingRole {
    ModelRead,
    ModelMut,
    ResourceRead,
    ResourceMut,
    ResourceOptional,
    Prop,
    EventPayload,
    EntityRef,
}

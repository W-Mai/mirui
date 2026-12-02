//! Function/callback parameter binding roles shared across macros, IR, compiler, and VM.

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BindingRole {
    ModelRead = 0,
    ModelMut = 1,
    ResourceRead = 2,
    ResourceMut = 3,
    ResourceOptional = 4,
    Prop = 5,
    EventPayload = 6,
    EntityRef = 7,
}

pub const BUILTIN_BINDING_ROLES: &[(BindingRole, &str)] = &[
    (BindingRole::ModelRead, "ModelRead"),
    (BindingRole::ModelMut, "ModelMut"),
    (BindingRole::ResourceRead, "ResourceRead"),
    (BindingRole::ResourceMut, "ResourceMut"),
    (BindingRole::ResourceOptional, "ResourceOptional"),
    (BindingRole::Prop, "Prop"),
    (BindingRole::EventPayload, "EventPayload"),
    (BindingRole::EntityRef, "EntityRef"),
];

//! Static call metadata shared by generated manifests and manual registrations.

use super::{ApiDescription, CallableRef as C, Caps, Receiver, TyRef};

/// Generated together by a native manifest. Firmware can project the policy
/// slice and dependency identity without retaining the full description.
#[doc(hidden)]
pub struct NativeBinding {
    pub description: &'static ApiDescription,
    pub policies: &'static [CallPolicy],
}

impl NativeBinding {
    /// Registration evaluates this at compile time. A handwritten binding must
    /// agree with the same description as the one used by the compiler.
    pub const fn is_sealed(&self) -> bool {
        if !self.description.is_sealed() {
            return false;
        }
        let mut cursor = self.description.callables();
        let mut at = 0;
        while let Some((_, call)) = cursor.next_entry() {
            if at >= self.policies.len() || self.policies[at].0 != CallPolicy::for_call(call).0 {
                return false;
            }
            at += 1;
        }
        at == self.policies.len()
    }
}

/// The strongest operation an instruction or native call needs from the World.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Access {
    /// Reads the World or works on the module's own values.
    Read = 0,
    /// Stages a command that applies after the run.
    Stage = 1,
    /// Updates a model.
    Model = 2,
    /// Changes the World directly or registers something with it.
    World = 3,
}

/// Runtime checks for one callable. The bits are internal to the host and are
/// never serialized into a module or mixed into its fingerprint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallPolicy(u8);

impl CallPolicy {
    const ACCESS: u8 = 0b11;
    const IO: u8 = 1 << 2;
    const READS_ENTITY: u8 = 1 << 3;
    const AMBIENT: u8 = 1 << 4;
    const QUERY: u8 = 1 << 5;

    /// Classify every kind explicitly so that a new callable cannot silently
    /// inherit read-only access.
    pub const fn for_call(call: C) -> Self {
        use Access::{Model, Read, Stage, World};
        let mut flags = 0;
        let access = match call {
            C::Method { item, .. }
            | C::Fn { item, .. }
            | C::ComponentBuilder { item, .. }
            | C::ModelNew { item, .. }
            | C::ModelPrepared { item, .. }
            | C::ModelMethod { item, .. }
            | C::Command(item) => {
                if item.caps.contains(Caps::IO) {
                    flags |= Self::IO;
                }
                if matches!(call, C::Fn { .. } | C::Method { .. }) && item.caps.is_pure() {
                    let mut i = 0;
                    while i < item.params.len() && !ty_has_closure(&item.params[i].ty) {
                        i += 1;
                    }
                    if i == item.params.len() {
                        flags |= Self::AMBIENT;
                    }
                }
                if matches!(call, C::Command(_)) {
                    Stage
                } else if matches!(call, C::ModelMethod { .. })
                    && matches!(item.receiver, Receiver::RefMut)
                {
                    Model
                } else if item.caps.contains(Caps::WRITE_WORLD) {
                    World
                } else if item.caps.contains(Caps::COMMANDS) {
                    Stage
                } else {
                    Read
                }
            }
            C::ComponentGet(_) | C::ComponentField { write: false, .. } => {
                flags |= Self::READS_ENTITY;
                Read
            }
            C::ComponentQuery(_) => {
                flags |= Self::QUERY;
                Read
            }
            C::ModelAdopt(_) => Model,
            C::Const { .. }
            | C::ModuleConst { .. }
            | C::ResourceGet(_)
            | C::ResourceTryGet(_)
            | C::EventPayload(_)
            | C::ComponentNew(_)
            | C::ModelGet { .. }
            | C::ModelSingleton(_) => Read,
            C::EventEmit(_) | C::ComponentInsert(_) | C::ComponentRemove(_) => Stage,
            C::ResourceSet(_)
            | C::EventBind(_)
            | C::WidgetSpawn(_)
            | C::WidgetInsert(_)
            | C::PropApply { .. }
            | C::CommonPropApply(_)
            | C::ComponentWrite(_)
            | C::ComponentAttach(_)
            | C::ComponentField { write: true, .. }
            | C::ComposeMount(_)
            | C::ComposePropSet { .. } => World,
        };
        Self(flags | access as u8)
    }

    pub const fn access(self) -> Access {
        match self.0 & Self::ACCESS {
            0 => Access::Read,
            1 => Access::Stage,
            2 => Access::Model,
            _ => Access::World,
        }
    }

    /// Capabilities the caller must check even if the thunk never requests World access.
    pub const fn required_caps(self) -> Caps {
        if self.0 & Self::IO != 0 {
            Caps::IO
        } else {
            Caps::PURE
        }
    }

    /// Whether a component is read from the entity in the first argument.
    pub const fn reads_entity_arg(self) -> bool {
        self.0 & Self::READS_ENTITY != 0
    }

    /// Pure functions without a closure argument can reuse an active World scope.
    pub const fn ambient_world(self) -> bool {
        self.0 & Self::AMBIENT != 0
    }

    pub const fn is_component_query(self) -> bool {
        self.0 & Self::QUERY != 0
    }
}

impl ApiDescription {
    /// Build a dense table in the same local ID order used by the compiler.
    pub const fn call_policies<const N: usize>(&self) -> [CallPolicy; N] {
        assert!(N <= u16::MAX as usize + 1, "too many native callables");
        let mut cursor = self.callables();
        let mut policies = [CallPolicy(Access::World as u8); N];
        let mut at = 0;
        while let Some((_, call)) = cursor.next_entry() {
            policies[at] = CallPolicy::for_call(call);
            at += 1;
        }
        assert!(at == N, "native manifest and policy table differ in length");
        policies
    }
}

const fn ty_has_closure(ty: &TyRef) -> bool {
    match ty {
        TyRef::Closure(..) => true,
        TyRef::Option(t)
        | TyRef::Array(t, _)
        | TyRef::Slice(t)
        | TyRef::Ref(t)
        | TyRef::RefMut(t)
        | TyRef::Vec(t)
        | TyRef::BoundedVec(t, _)
        | TyRef::Into(t) => ty_has_closure(t),
        TyRef::Result(a, b) => ty_has_closure(a) || ty_has_closure(b),
        TyRef::Tuple(ts) => {
            let mut i = 0;
            while i < ts.len() {
                if ty_has_closure(&ts[i]) {
                    return true;
                }
                i += 1;
            }
            false
        }
        _ => false,
    }
}

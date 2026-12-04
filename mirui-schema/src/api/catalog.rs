//! Callable ordering and the read-only [`ApiCatalog`] lookup.

use super::{
    ApiDescription, ComponentDesc, ComposeDesc, ConstDesc, EventDesc, FieldDesc, FnDesc, ImplDesc,
    ModelDesc, PropDesc, ResourceDesc, TyRef, TypeDesc, WidgetDesc,
};

/// One callable entry of a description. Its position in
/// [`ApiDescription::callables`] is its local ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallableRef {
    /// Reads an associated constant; no arguments.
    Const {
        owner: &'static ImplDesc,
        item: &'static ConstDesc,
    },
    /// Method or associated function; arguments are the receiver (if any)
    /// followed by the parameters.
    Method {
        owner: &'static ImplDesc,
        item: &'static FnDesc,
    },
    /// Free function.
    Fn(&'static FnDesc),
    /// Returns the resource value.
    ResourceGet(&'static ResourceDesc),
    /// Replaces the resource value; argument is the new value.
    ResourceSet(&'static ResourceDesc),
    /// `commands.<name>(..)`; staged until the callback ends.
    Command(&'static FnDesc),
    /// Returns the payload of the event being dispatched.
    EventPayload(&'static EventDesc),
    /// Emits the event; arguments are the target entity and the payload.
    EventEmit(&'static EventDesc),
    /// Spawns the widget under a parent; argument is the parent entity,
    /// result is the new entity.
    WidgetSpawn(&'static WidgetDesc),
    /// Applies one prop; arguments are the entity and the value.
    PropApply {
        widget: &'static WidgetDesc,
        prop: &'static PropDesc,
    },
    /// Builds the component value from its constructor parameters.
    ComponentNew(&'static ComponentDesc),
    /// Builder method on a component value.
    ComponentBuilder {
        component: &'static ComponentDesc,
        item: &'static FnDesc,
    },
    /// Inserts a component value; arguments are the entity and the value.
    ComponentInsert(&'static ComponentDesc),
    /// Removes the component; argument is the entity.
    ComponentRemove(&'static ComponentDesc),
    /// Reads a field of the exported model instance.
    ModelGet {
        model: &'static ModelDesc,
        field: &'static FieldDesc,
    },
    /// Writes a field of the exported model instance.
    ModelSet {
        model: &'static ModelDesc,
        field: &'static FieldDesc,
    },
    ModelMethod {
        model: &'static ModelDesc,
        item: &'static FnDesc,
    },
    /// Mounts the compose under a parent; arguments are the parent entity and
    /// the parameters, result is the root entity.
    ComposeMount(&'static ComposeDesc),
}

pub(super) fn callables(d: &ApiDescription) -> impl Iterator<Item = (u16, CallableRef)> + 'static {
    let impls = d.impls.iter().flat_map(|owner| {
        owner
            .consts
            .iter()
            .map(move |item| CallableRef::Const { owner, item })
            .chain(
                owner
                    .fns
                    .iter()
                    .map(move |item| CallableRef::Method { owner, item }),
            )
    });
    let fns = d.fns.iter().map(CallableRef::Fn);
    let resources = d.resources.iter().flat_map(|r| {
        core::iter::once(CallableRef::ResourceGet(r))
            .chain(r.writable.then_some(CallableRef::ResourceSet(r)))
    });
    let commands = d.commands.iter().map(CallableRef::Command);
    let events = d.events.iter().flat_map(|e| {
        core::iter::once(CallableRef::EventPayload(e))
            .chain(e.emittable.then_some(CallableRef::EventEmit(e)))
    });
    let widgets = d.widgets.iter().flat_map(|widget| {
        core::iter::once(CallableRef::WidgetSpawn(widget)).chain(
            widget
                .props
                .iter()
                .map(move |prop| CallableRef::PropApply { widget, prop }),
        )
    });
    let components = d.components.iter().flat_map(|component| {
        core::iter::once(CallableRef::ComponentNew(component))
            .chain(
                component
                    .builders
                    .iter()
                    .map(move |item| CallableRef::ComponentBuilder { component, item }),
            )
            .chain([
                CallableRef::ComponentInsert(component),
                CallableRef::ComponentRemove(component),
            ])
    });
    let models = d.models.iter().flat_map(|model| {
        model
            .fields
            .iter()
            .flat_map(move |field| {
                [
                    CallableRef::ModelGet { model, field },
                    CallableRef::ModelSet { model, field },
                ]
            })
            .chain(
                model
                    .methods
                    .iter()
                    .map(move |item| CallableRef::ModelMethod { model, item }),
            )
    });
    let composes = d.composes.iter().map(CallableRef::ComposeMount);
    impls
        .chain(fns)
        .chain(resources)
        .chain(commands)
        .chain(events)
        .chain(widgets)
        .chain(components)
        .chain(models)
        .chain(composes)
        .enumerate()
        .map(|(i, c)| (i as u16, c))
}

/// A catalog hit: the item, the namespace it came from, and its callable
/// local ID when the item is callable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogEntry<T> {
    pub namespace: &'static str,
    pub id: Option<u16>,
    pub item: T,
}

fn named(t: &TyRef) -> Option<(&'static str, &'static str)> {
    match t {
        TyRef::Named(p) => Some((p.namespace, p.name)),
        _ => None,
    }
}

/// Read-only lookup over the descriptions visible to one compilation.
///
/// Implementors provide [`descriptions`](Self::descriptions); every lookup has
/// a default implementation over that list. Lookups take the namespace
/// explicitly: the front end resolves `use sprite_stack::X` and
/// `use mirui::prelude::*` to namespaces before asking.
pub trait ApiCatalog {
    fn descriptions(&self) -> &[&'static ApiDescription];

    fn description(&self, namespace: &str) -> Option<&'static ApiDescription> {
        self.descriptions()
            .iter()
            .copied()
            .find(|d| d.namespace == namespace)
    }

    fn find_type(&self, namespace: &str, name: &str) -> Option<&'static TypeDesc> {
        self.description(namespace)?
            .types
            .iter()
            .find(|t| t.name == name)
    }

    /// Methods and associated functions on `namespace::self_ty`, searched over
    /// every description (an extension may annotate an impl on its own type
    /// only, but trait impls for foreign types live in the trait's crate).
    fn find_method(
        &self,
        self_ns: &str,
        self_ty: &str,
        name: &str,
    ) -> Option<CatalogEntry<CallableRef>> {
        self.descriptions().iter().find_map(|d| {
            d.callables().find_map(|(id, c)| match c {
                CallableRef::Method { owner, item }
                    if item.name == name && named(&owner.self_ty) == Some((self_ns, self_ty)) =>
                {
                    Some(CatalogEntry {
                        namespace: d.namespace,
                        id: Some(id),
                        item: c,
                    })
                }
                _ => None,
            })
        })
    }

    fn find_const(
        &self,
        self_ns: &str,
        self_ty: &str,
        name: &str,
    ) -> Option<CatalogEntry<CallableRef>> {
        self.descriptions().iter().find_map(|d| {
            d.callables().find_map(|(id, c)| match c {
                CallableRef::Const { owner, item }
                    if item.name == name && named(&owner.self_ty) == Some((self_ns, self_ty)) =>
                {
                    Some(CatalogEntry {
                        namespace: d.namespace,
                        id: Some(id),
                        item: c,
                    })
                }
                _ => None,
            })
        })
    }

    /// Any callable of `namespace` matching `pred`.
    fn find_callable(
        &self,
        namespace: &str,
        pred: &mut dyn FnMut(&CallableRef) -> bool,
    ) -> Option<CatalogEntry<CallableRef>> {
        let d = self.description(namespace)?;
        d.callables()
            .find(|(_, c)| pred(c))
            .map(|(id, item)| CatalogEntry {
                namespace: d.namespace,
                id: Some(id),
                item,
            })
    }

    fn callable(&self, namespace: &str, id: u16) -> Option<CallableRef> {
        self.description(namespace)?
            .callables()
            .find(|(i, _)| *i == id)
            .map(|(_, c)| c)
    }

    fn find_fn(&self, namespace: &str, name: &str) -> Option<CatalogEntry<CallableRef>> {
        self.find_callable(
            namespace,
            &mut |c| matches!(c, CallableRef::Fn(f) if f.name == name),
        )
    }

    fn find_command(&self, namespace: &str, name: &str) -> Option<CatalogEntry<CallableRef>> {
        self.find_callable(
            namespace,
            &mut |c| matches!(c, CallableRef::Command(f) if f.name == name),
        )
    }

    fn find_resource(
        &self,
        namespace: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static ResourceDesc>> {
        let d = self.description(namespace)?;
        d.callables().find_map(|(id, c)| match c {
            CallableRef::ResourceGet(r) if named(&r.ty).map(|n| n.1) == Some(name) => {
                Some(CatalogEntry {
                    namespace: d.namespace,
                    id: Some(id),
                    item: r,
                })
            }
            _ => None,
        })
    }

    fn find_event(&self, namespace: &str, name: &str) -> Option<CatalogEntry<&'static EventDesc>> {
        let d = self.description(namespace)?;
        d.callables().find_map(|(id, c)| match c {
            CallableRef::EventPayload(e) if e.name == name => Some(CatalogEntry {
                namespace: d.namespace,
                id: Some(id),
                item: e,
            }),
            _ => None,
        })
    }

    fn find_widget(
        &self,
        namespace: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static WidgetDesc>> {
        let d = self.description(namespace)?;
        d.callables().find_map(|(id, c)| match c {
            CallableRef::WidgetSpawn(w) if w.name == name => Some(CatalogEntry {
                namespace: d.namespace,
                id: Some(id),
                item: w,
            }),
            _ => None,
        })
    }

    fn find_component(
        &self,
        namespace: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static ComponentDesc>> {
        let d = self.description(namespace)?;
        d.callables().find_map(|(id, c)| match c {
            CallableRef::ComponentNew(x) if x.name == name => Some(CatalogEntry {
                namespace: d.namespace,
                id: Some(id),
                item: x,
            }),
            _ => None,
        })
    }

    fn find_model(&self, namespace: &str, name: &str) -> Option<&'static ModelDesc> {
        self.description(namespace)?
            .models
            .iter()
            .find(|m| m.name == name)
    }

    fn find_compose(
        &self,
        namespace: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static ComposeDesc>> {
        let d = self.description(namespace)?;
        d.callables().find_map(|(id, c)| match c {
            CallableRef::ComposeMount(x) if x.name == name => Some(CatalogEntry {
                namespace: d.namespace,
                id: Some(id),
                item: x,
            }),
            _ => None,
        })
    }
}

/// [`ApiCatalog`] over a borrowed list of descriptions.
#[derive(Clone, Copy, Debug)]
pub struct SliceCatalog<'a>(pub &'a [&'static ApiDescription]);

impl ApiCatalog for SliceCatalog<'_> {
    fn descriptions(&self) -> &[&'static ApiDescription] {
        self.0
    }
}

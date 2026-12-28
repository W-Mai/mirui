//! Callable ordering and the read-only [`ApiCatalog`] lookup.

use super::{
    ApiDescription, ComponentDesc, ComposeDesc, ConstDesc, EventDesc, FieldDesc, FnDesc, ImplDesc,
    ModelDesc, ModuleDesc, ParamDesc, PropDesc, ResourceDesc, TraitDesc, TyRef, TypeAliasDesc,
    TypeDesc, WidgetDesc,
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
    /// Reads a module-level `const` or the address of a `static`; no
    /// arguments.
    ModuleConst {
        module: &'static ModuleDesc,
        item: &'static ConstDesc,
    },
    /// Free function of a module.
    Fn {
        module: &'static ModuleDesc,
        item: &'static FnDesc,
    },
    /// Returns the resource value.
    ResourceGet(&'static ResourceDesc),
    /// Replaces the resource value; argument is the new value.
    ResourceSet(&'static ResourceDesc),
    /// Returns the resource value as an `Option`: `None` when the world
    /// has no such resource (`res!(optional T)`).
    ResourceTryGet(&'static ResourceDesc),
    /// `commands.<name>(..)`; staged until the callback ends.
    Command(&'static FnDesc),
    /// Returns the payload of the event being dispatched.
    EventPayload(&'static EventDesc),
    /// Emits the event; arguments are the target entity and the payload.
    EventEmit(&'static EventDesc),
    /// Installs the handler the VM supplies for this event on an entity, as
    /// a native `on Event { .. }` does; the argument is the entity.
    EventBind(&'static EventDesc),
    /// Spawns the widget under a parent; argument is the parent entity,
    /// result is the new entity.
    WidgetSpawn(&'static WidgetDesc),
    /// Applies one prop; arguments are the entity and the value.
    PropApply {
        widget: &'static WidgetDesc,
        prop: &'static PropDesc,
    },
    /// Applies a prop every widget accepts; arguments are the entity and
    /// the value.
    CommonPropApply(&'static PropDesc),
    /// Inserts the widget's component, at its default value, into an entity
    /// a widget is being built on, as native `ui!` inserts it after the
    /// builder steps; the argument is the entity. Traps for a widget with a
    /// spawn of its own.
    WidgetInsert(&'static WidgetDesc),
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
    /// Reads the component on an entity; argument is the entity, result is
    /// a copy of the value. Traps when the entity has none.
    ComponentGet(&'static ComponentDesc),
    /// Replaces the component on an entity in place, immediately (unlike the
    /// deferred insert); arguments are the entity and the value. Traps when
    /// the entity has none. A `RefMut` method called on a value read from
    /// a component returns the updated receiver first; writing it back here
    /// right after the call makes the change visible as native in-place
    /// mutation is.
    ComponentWrite(&'static ComponentDesc),
    /// Names the component's native type for queries; it does no work per
    /// row. Called once when the runtime registers the description, it
    /// reports the type through `NativeAbi::component_type`.
    ComponentQuery(&'static ComponentDesc),
    /// Inserts a component value into the World now, as `ui!` construction
    /// inserts components before it attaches the widget; arguments are the
    /// entity and the value. [`Self::ComponentInsert`] stages the insert
    /// in the callback's command queue instead.
    ComponentAttach(&'static ComponentDesc),
    /// Reads (`write: false`; argument is the entity, result is the field)
    /// or replaces in place (`write: true`; arguments are the entity and the
    /// value) one field of the component on an entity. Traps when the entity
    /// has none.
    ComponentField {
        component: &'static ComponentDesc,
        field: &'static FieldDesc,
        write: bool,
    },
    /// Reads a field of an exported model; the argument is the model handle.
    /// Writes go through the model's methods so that observers see them.
    ModelGet {
        model: &'static ModelDesc,
        field: &'static FieldDesc,
    },
    /// Reads the host-registered singleton handle of a model from `World`;
    /// no arguments, result is the model handle.
    ModelSingleton(&'static ModelDesc),
    /// Calls a model method; the receiver is the model handle.
    ModelMethod {
        model: &'static ModelDesc,
        item: &'static FnDesc,
    },
    /// Framework model constructor; result is the prepared local's handle.
    ModelNew {
        model: &'static ModelDesc,
        item: &'static FnDesc,
    },
    /// Method on a prepared local; the receiver is the local's handle.
    ModelPrepared {
        model: &'static ModelDesc,
        item: &'static FnDesc,
    },
    /// Installs a prepared local as a framework model; argument is the
    /// local's handle, result is the model handle.
    ModelAdopt(&'static ModelDesc),
    /// Mounts the compose under a parent; arguments are the parent entity and
    /// the parameters, result is the root entity.
    ComposeMount(&'static ComposeDesc),
    /// Updates a reactive `prop!(T)` parameter of a mounted compose; arguments
    /// are `(entity, mode, slot, value)`, result is the claimed `slot` (`u32`).
    ComposePropSet {
        compose: &'static ComposeDesc,
        param: &'static ParamDesc,
    },
}

/// Inner type `T` when a compose parameter is encoded as `mirui::Prop<T>`.
pub const fn prop_inner(ty: &TyRef) -> Option<&'static TyRef> {
    match ty {
        TyRef::Named(p)
            if p.args.len() == 1
                && const_str_eq(p.namespace, "mirui")
                && const_str_eq(p.name, "Prop") =>
        {
            Some(&p.args[0])
        }
        _ => None,
    }
}

const fn const_str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Callable entries in local-ID order. The compiler iterates these directly.
/// Native manifests can run the same traversal during constant evaluation.
#[derive(Clone)]
pub struct Callables<'a> {
    api: &'a ApiDescription,
    section: Section,
    row: usize,
    slot: usize,
    id: usize,
}

#[derive(Clone, Copy)]
enum Section {
    Impls,
    Modules,
    Resources,
    Commands,
    Events,
    Widgets,
    CommonProps,
    Components,
    Models,
    Composes,
    End,
}

impl<'a> Callables<'a> {
    pub(super) const fn new(api: &'a ApiDescription) -> Self {
        Self {
            api,
            section: Section::Impls,
            row: 0,
            slot: 0,
            id: 0,
        }
    }

    /// Advance the same cursor as `Iterator::next`, including in a const context.
    pub const fn next_entry(&mut self) -> Option<(u16, CallableRef)> {
        use CallableRef as C;
        // Each description row contributes a variable number of adjacent IDs.
        // An exhausted row advances without consuming an ID.
        loop {
            macro_rules! row {
                ($field:ident, $next:ident) => {{
                    if self.row >= self.api.$field.len() {
                        self.section = Section::$next;
                        self.row = 0;
                        continue;
                    }
                    &self.api.$field[self.row]
                }};
            }
            let i = self.slot;
            let entry = match self.section {
                Section::Impls => {
                    let owner = row!(impls, Modules);
                    if i < owner.consts.len() {
                        Some(C::Const {
                            owner,
                            item: &owner.consts[i],
                        })
                    } else if i - owner.consts.len() < owner.fns.len() {
                        Some(C::Method {
                            owner,
                            item: &owner.fns[i - owner.consts.len()],
                        })
                    } else {
                        None
                    }
                }
                Section::Modules => {
                    let module = row!(modules, Resources);
                    if i < module.consts.len() {
                        Some(C::ModuleConst {
                            module,
                            item: &module.consts[i],
                        })
                    } else if i - module.consts.len() < module.fns.len() {
                        Some(C::Fn {
                            module,
                            item: &module.fns[i - module.consts.len()],
                        })
                    } else {
                        None
                    }
                }
                Section::Resources => {
                    let r = row!(resources, Commands);
                    match (i, r.writable) {
                        (0, _) => Some(C::ResourceGet(r)),
                        (1, true) => Some(C::ResourceSet(r)),
                        (1, false) | (2, true) => Some(C::ResourceTryGet(r)),
                        _ => None,
                    }
                }
                Section::Commands => {
                    let command = row!(commands, Events);
                    if i == 0 {
                        Some(C::Command(command))
                    } else {
                        None
                    }
                }
                Section::Events => {
                    let e = row!(events, Widgets);
                    match (i, e.emittable) {
                        (0, _) => Some(C::EventPayload(e)),
                        (1, true) => Some(C::EventEmit(e)),
                        (1, false) | (2, true) => Some(C::EventBind(e)),
                        _ => None,
                    }
                }
                Section::Widgets => {
                    let widget = row!(widgets, CommonProps);
                    if i == 0 && widget.can_spawn {
                        Some(C::WidgetSpawn(widget))
                    } else {
                        let index = i - widget.can_spawn as usize;
                        if index < widget.props.len() {
                            Some(C::PropApply {
                                widget,
                                prop: &widget.props[index],
                            })
                        } else if index == widget.props.len() && widget.can_insert {
                            Some(C::WidgetInsert(widget))
                        } else {
                            None
                        }
                    }
                }
                Section::CommonProps => {
                    let prop = row!(common_props, Components);
                    if i == 0 {
                        Some(C::CommonPropApply(prop))
                    } else {
                        None
                    }
                }
                Section::Components => component_entry(row!(components, Models), i),
                Section::Models => model_entry(row!(models, Composes), i),
                Section::Composes => {
                    let compose = row!(composes, End);
                    if i == 0 {
                        Some(C::ComposeMount(compose))
                    } else if i <= compose.params.len() {
                        let param = &compose.params[i - 1];
                        if prop_inner(&param.ty).is_none() {
                            self.slot += 1;
                            continue;
                        }
                        Some(C::ComposePropSet { compose, param })
                    } else {
                        None
                    }
                }
                Section::End => return None,
            };
            if let Some(entry) = entry {
                let id = self.id;
                self.id += 1;
                self.slot += 1;
                return Some((id as u16, entry));
            }
            self.row += 1;
            self.slot = 0;
        }
    }
}

impl Iterator for Callables<'_> {
    type Item = (u16, CallableRef);

    fn next(&mut self) -> Option<Self::Item> {
        self.next_entry()
    }
}

const fn component_entry(component: &'static ComponentDesc, i: usize) -> Option<CallableRef> {
    use CallableRef as C;
    if i == 0 {
        return Some(C::ComponentNew(component));
    }
    if i <= component.builders.len() {
        return Some(C::ComponentBuilder {
            component,
            item: &component.builders[i - 1],
        });
    }
    match i - component.builders.len() {
        1 => Some(C::ComponentInsert(component)),
        2 => Some(C::ComponentRemove(component)),
        3 => Some(C::ComponentGet(component)),
        4 => Some(C::ComponentWrite(component)),
        5 => Some(C::ComponentQuery(component)),
        6 => Some(C::ComponentAttach(component)),
        offset @ 7.. if (offset - 7) / 2 < component.fields.len() => Some(C::ComponentField {
            component,
            field: &component.fields[(offset - 7) / 2],
            write: (offset - 7) % 2 != 0,
        }),
        _ => None,
    }
}

const fn model_entry(model: &'static ModelDesc, mut i: usize) -> Option<CallableRef> {
    use CallableRef as C;
    if i < model.fields.len() {
        return Some(C::ModelGet {
            model,
            field: &model.fields[i],
        });
    }
    i -= model.fields.len();
    if model.is_host_singleton() {
        if i == 0 {
            return Some(C::ModelSingleton(model));
        }
        i -= 1;
    }
    if i < model.methods.len() {
        return Some(C::ModelMethod {
            model,
            item: &model.methods[i],
        });
    }
    i -= model.methods.len();
    if i < model.constructors.len() {
        return Some(C::ModelNew {
            model,
            item: &model.constructors[i],
        });
    }
    i -= model.constructors.len();
    if i < model.prepared.len() {
        return Some(C::ModelPrepared {
            model,
            item: &model.prepared[i],
        });
    }
    if i == model.prepared.len() && model.adoptable() {
        return Some(C::ModelAdopt(model));
    }
    None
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

/// One VM slot of a native value produced at compile time, as the VM stores
/// it (`tag`, `aux`, `flags`, `data`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RawSlot {
    pub tag: u8,
    pub aux: u8,
    pub flags: u16,
    pub data: u32,
}

/// A value crossing [`ApiCatalog::const_call`].
#[cfg(feature = "alloc")]
#[derive(Clone, Debug, PartialEq)]
pub enum ConstNative {
    Unit,
    Bool(bool),
    Int(i128),
    Float(f64),
    Char(char),
    Str(alloc::string::String),
    /// A value of a described native type, as its slots.
    Raw(alloc::vec::Vec<RawSlot>),
}

/// Read-only lookup over the descriptions visible to one compilation.
///
/// Implementors provide [`descriptions`](Self::descriptions); every lookup has
/// a default implementation over that list. Lookups take the namespace
/// explicitly: the front end resolves `use sprite_stack::X` and
/// `use mirui::prelude::*` to namespaces before asking.
pub trait ApiCatalog {
    fn descriptions(&self) -> &[&'static ApiDescription];

    #[cfg(feature = "alloc")]
    /// Run the native implementation of a `const` callable at compile time
    /// (`const` initialisers, array lengths). `None`: the catalog cannot run
    /// it here (no implementation linked, or a value that has no constant
    /// form); `Some(Err(message))`: running it failed.
    fn const_call(
        &self,
        _namespace: &str,
        _id: u16,
        _item: &CallableRef,
        _args: &[ConstNative],
    ) -> Option<Result<ConstNative, alloc::string::String>> {
        None
    }

    fn description(&self, namespace: &str) -> Option<&'static ApiDescription> {
        self.descriptions()
            .iter()
            .copied()
            .find(|d| d.namespace == namespace)
    }

    /// The namespace mounted at `path` inside `namespace` (see
    /// [`ApiDescription::mount`]): `("mirui", "audio")` → `"mirui_audio"`.
    fn mounted_at(&self, namespace: &str, path: &str) -> Option<&'static str> {
        self.descriptions().iter().find_map(|d| {
            let rest = d.mount.strip_prefix(namespace)?.strip_prefix("::")?;
            (rest == path).then_some(d.namespace)
        })
    }

    fn find_type(&self, namespace: &str, name: &str) -> Option<&'static TypeDesc> {
        self.description(namespace)?
            .types
            .iter()
            .find(|t| t.name == name)
    }

    fn find_trait(&self, namespace: &str, name: &str) -> Option<&'static TraitDesc> {
        self.description(namespace)?
            .traits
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

    /// Public `type` alias at `path` inside `namespace`: `"types::Opa"`, or
    /// `"Opa"` for one at the crate root.
    fn find_type_alias(&self, namespace: &str, path: &str) -> Option<&'static TypeAliasDesc> {
        let (module, name) = path.rsplit_once("::").unwrap_or(("", path));
        self.description(namespace)?
            .type_aliases
            .iter()
            .find(|a| a.module == module && a.name == name)
    }

    /// Method or associated function `name` whose impl is for exactly
    /// `self_ty`, generic arguments included (`Signal<i32>` and
    /// `Signal<u32>` are different owners), and whose signature satisfies
    /// `pred`. Picks one overload among impls of the same name, such as
    /// `Fixed::eq(&Fixed)` and `Fixed::eq(&i32)`.
    fn find_method_of(
        &self,
        self_ty: &TyRef,
        name: &str,
        pred: &mut dyn FnMut(&FnDesc) -> bool,
    ) -> Option<CatalogEntry<CallableRef>> {
        self.descriptions().iter().find_map(|d| {
            d.callables().find_map(|(id, c)| match c {
                CallableRef::Method { owner, item }
                    if item.name == name && owner.self_ty == *self_ty && pred(item) =>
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

    /// Associated constant `name` of an impl for exactly `self_ty`.
    fn find_const_of(&self, self_ty: &TyRef, name: &str) -> Option<CatalogEntry<CallableRef>> {
        self.descriptions().iter().find_map(|d| {
            d.callables().find_map(|(id, c)| match c {
                CallableRef::Const { owner, item }
                    if item.name == name && owner.self_ty == *self_ty =>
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

    /// Free function at `path` inside `namespace`: `"locale"` at the crate
    /// root, `"core::i18n::locale"` in a module.
    fn find_fn(&self, namespace: &str, path: &str) -> Option<CatalogEntry<CallableRef>> {
        let (module_path, name) = self.resolve_alias(namespace, path).split();
        self.find_callable(namespace, &mut |c| {
            matches!(c, CallableRef::Fn { module, item }
                if item.name == name && module_path.is(module.path))
        })
    }

    /// Module-level `const` or `static` at `path`, e.g. `"anim::ease::OUT"`.
    fn find_module_const(&self, namespace: &str, path: &str) -> Option<CatalogEntry<CallableRef>> {
        let (module_path, name) = self.resolve_alias(namespace, path).split();
        self.find_callable(namespace, &mut |c| {
            matches!(c, CallableRef::ModuleConst { module, item }
                if item.name == name && module_path.is(module.path))
        })
    }

    /// `path` with a re-export prefix replaced by its defining path:
    /// `"prelude::SNAPPY"` → `"anim::SNAPPY"`. Other paths are kept, and so
    /// are re-exports of another namespace's items, which the front end
    /// follows into that namespace.
    fn resolve_alias<'p>(&self, namespace: &str, path: &'p str) -> ApiPath<'p> {
        if let Some(d) = self.description(namespace) {
            for a in d.aliases.iter().filter(|a| a.namespace.is_none()) {
                if path == a.path {
                    return ApiPath {
                        head: a.target,
                        tail: "",
                    };
                }
                if let Some(rest) = path.strip_prefix(a.path)
                    && rest.starts_with("::")
                {
                    return ApiPath {
                        head: a.target,
                        tail: rest,
                    };
                }
            }
        }
        ApiPath {
            head: path,
            tail: "",
        }
    }

    /// Whether `path` names a module with described items (or an ancestor of
    /// one), so the front end can resolve `mirui::anim::ease` as a module.
    fn has_module(&self, namespace: &str, path: &str) -> bool {
        let path = self.resolve_alias(namespace, path);
        self.description(namespace).is_some_and(|d| {
            d.modules
                .iter()
                .any(|m| path.is_empty() || path.is(m.path) || path.is_prefix_of(m.path))
                || d.aliases.iter().any(|a| path.is_prefix_of(a.path))
        })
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
        let item = d.widgets.iter().find(|w| w.name == name)?;
        let id = if item.can_spawn {
            d.callables().find_map(|(id, c)| match c {
                CallableRef::WidgetSpawn(w) if w.name == name => Some(id),
                _ => None,
            })
        } else {
            None
        };
        Some(CatalogEntry {
            namespace: d.namespace,
            id,
            item,
        })
    }

    /// The callable applying prop `name` on `widget`: the widget's own prop,
    /// else a common prop of the widget's namespace.
    fn find_prop(
        &self,
        namespace: &str,
        widget: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static PropDesc>> {
        let d = self.description(namespace)?;
        let own = d.callables().find_map(|(id, c)| match c {
            CallableRef::PropApply { widget: w, prop } if w.name == widget && prop.name == name => {
                Some(CatalogEntry {
                    namespace: d.namespace,
                    id: Some(id),
                    item: prop,
                })
            }
            _ => None,
        });
        own.or_else(|| {
            d.widgets.iter().find(|w| w.name == widget)?;
            d.callables().find_map(|(id, c)| match c {
                CallableRef::CommonPropApply(prop) if prop.name == name => Some(CatalogEntry {
                    namespace: d.namespace,
                    id: Some(id),
                    item: prop,
                }),
                _ => None,
            })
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

    fn find_model_singleton(
        &self,
        namespace: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static ModelDesc>> {
        let d = self.description(namespace)?;
        d.callables().find_map(|(id, c)| match c {
            CallableRef::ModelSingleton(m) if m.name == name => Some(CatalogEntry {
                namespace: d.namespace,
                id: Some(id),
                item: m,
            }),
            _ => None,
        })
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

    fn find_compose_prop_set(
        &self,
        namespace: &str,
        compose_name: &str,
        param_name: &str,
    ) -> Option<CatalogEntry<CallableRef>> {
        let d = self.description(namespace)?;
        d.callables().find_map(|(id, c)| match c {
            CallableRef::ComposePropSet { compose, param }
                if compose.name == compose_name && param.name == param_name =>
            {
                Some(CatalogEntry {
                    namespace: d.namespace,
                    id: Some(id),
                    item: c,
                })
            }
            _ => None,
        })
    }
}

/// A path inside a crate as `head` followed by `tail` (empty, or starting
/// with `::`), so a re-export can be rewritten without allocating.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApiPath<'a> {
    head: &'a str,
    tail: &'a str,
}

impl<'a> ApiPath<'a> {
    pub fn is_empty(&self) -> bool {
        self.head.is_empty() && self.tail.is_empty()
    }

    /// Whether this path spells `other`.
    pub fn is(&self, other: &str) -> bool {
        other
            .strip_prefix(self.head)
            .is_some_and(|rest| rest == self.tail)
    }

    /// Whether `other` lies inside the module this path names.
    pub fn is_prefix_of(&self, other: &str) -> bool {
        other
            .strip_prefix(self.head)
            .and_then(|rest| rest.strip_prefix(self.tail))
            .is_some_and(|rest| rest.starts_with("::"))
    }

    /// The module part and the last segment.
    pub fn split(self) -> (ApiPath<'a>, &'a str) {
        match self.tail.rfind("::") {
            Some(at) => (
                ApiPath {
                    head: self.head,
                    tail: &self.tail[..at],
                },
                &self.tail[at + 2..],
            ),
            None => {
                let (module, name) = split_path(self.head);
                (
                    ApiPath {
                        head: module,
                        tail: "",
                    },
                    name,
                )
            }
        }
    }
}

/// `"a::b::name"` → `("a::b", "name")`; `"name"` → `("", "name")`.
pub fn split_path(path: &str) -> (&str, &str) {
    match path.rfind("::") {
        Some(at) => (&path[..at], &path[at + 2..]),
        None => ("", path),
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

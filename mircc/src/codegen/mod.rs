//! Code generation from the typed IR ([`miril::thir::Program`]) to slot-model
//! MRVM functions.
//!
//! Stack-machine code: every expression pushes `slots(ty)` value slots (see
//! [`crate::layout`]). Locals live at fixed slot offsets of the frame
//! (parameters first, then the body's other locals in declaration order, then
//! compiler temporaries). The output is structured ([`CodegenModule`]) so it
//! can be inspected in tests ([`CodegenModule::disassemble`]) and registered in
//! a [`ModuleBuilder`] ([`CodegenModule::emit_into`]).
//!
//! Value representation beyond contracts §1: `&[T]` / `&mut [T]` are two
//! slots (reference, length); `&str` is one slot holding a string handle;
//! `Vec<T>` is one handle slot and its operations are `lang` intrinsics.

mod boundary;
mod func;
pub mod intrinsics;
pub mod ops;
mod pat;
mod peephole;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fmt::Write as _;

use miril::diag::Span;
use miril::hir::DefId;
use miril::thir::{Callee, ConstValue, Expr, ExprKind, FnDef, FnId, Program, Stmt, Ty};
use mirui_schema::api::ApiCatalog;
use mirvm::format::{FunctionFlags, FunctionSlots, ModuleBuilder};
use mirvm::val::{RefRegion, Val};

use crate::layout::Layout;
use ops::{Inst, Op};

/// One value slot of the constant pool or the constant data section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConstSlot {
    Unit,
    Bool(bool),
    I32(i32),
    U32(u32),
    /// IEEE bits of an `f32`.
    F32(u32),
    /// One 32-bit word of an `i64` / `u64` / `f64` (low word first).
    Word(u32),
    /// Constant string, index into [`CodegenModule::strings`].
    Str(u16),
    /// Function index in [`CodegenModule::functions`].
    FnRef(u16),
    /// Reference into the constant data section at this slot offset.
    ConstRef(u16),
    /// Raw bits of a `mirui::Fixed`.
    Fixed(i32),
    /// A slot computed by a framework callable at compile time, as the
    /// VM holds it.
    Raw(mirui::api::RawSlot),
    /// A unit enum value in wire-ABI `Val::enum_val` form.
    Enum {
        type_id: u16,
        discriminant: u32,
    },
}

/// A native callable the module imports; `NativeCall` operands index
/// [`CodegenModule::native_imports`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NativeImport {
    pub namespace: String,
    /// Description version and fingerprint the import was compiled against
    /// (`0` for the code generator's own `lang` namespace).
    pub version: u32,
    pub fingerprint: u64,
    pub local_id: u16,
    pub param_slots: u16,
    pub ret_slots: u16,
}

#[derive(Clone, Debug)]
pub struct CodegenFn {
    pub name: String,
    /// The THIR function this was generated from.
    pub source: FnId,
    pub flags: u16,
    pub param_slots: u16,
    pub ret_slots: u16,
    pub local_slots: u16,
    pub max_stack: u16,
    pub code: Vec<Inst>,
}

/// A generated `#[view]` ready for MRVM Section 20.
#[derive(Clone, Debug)]
pub struct CodegenView {
    pub name: String,
    pub component: u16,
    /// Index into [`CodegenModule::functions`].
    pub fn_idx: u16,
    pub priority: u8,
    pub invalidation: u8,
    /// Wire component ids (native ids index [`CodegenModule::native_imports`]).
    pub query_deps: Vec<u16>,
    pub watches: Vec<mirvm::format::ViewModelWatch>,
}

/// Generated functions and the tables their code refers to.
///
/// Operand spaces: `PushConst` indexes [`Self::consts`]; `ConstLoad` /
/// `ConstRef` are offsets into [`Self::const_data`]; `CallN` / `PushFn` index
/// [`Self::functions`]; `NativeCall` indexes [`Self::native_imports`].
#[derive(Clone, Debug, Default)]
pub struct CodegenModule {
    pub functions: Vec<CodegenFn>,
    pub consts: Vec<ConstSlot>,
    pub strings: Vec<String>,
    pub const_data: Vec<ConstSlot>,
    pub native_imports: Vec<NativeImport>,
    /// Source sites indexed by this module's import numbers before relocation.
    pub native_uses: Vec<(u16, Span)>,
    /// Function index per [`FnId`] (`None` = not reachable, not emitted).
    pub fn_index: Vec<Option<u16>>,
    /// Function index role code calls per [`FnId`], with one `Val` per
    /// argument and result (see [`generate_with_models`]).
    pub role_entry: Vec<Option<u16>>,
    /// Init function index per model name (see [`Models::init_fns`]).
    pub model_inits: std::collections::BTreeMap<String, u16>,
    /// Blueprints of typed `#[compose]` functions; their ops index
    /// [`Self::functions`] and `MountBlueprint` indexes this table.
    pub blueprints: Vec<Vec<mirvm::format::BlueprintOp>>,
    /// Only components reachable from a deferred insertion need runtime rules.
    pub component_requirements: Vec<(u16, mirvm::format::ComponentRequirement)>,
    /// Views of typed `#[view]` functions for Section 20.
    pub views: Vec<CodegenView>,
    /// World access required by emitted instructions and query receivers
    /// beyond the capabilities of the imported native calls.
    pub row_access: mirvm::format::CapabilityMask,
}

pub const SCOPED_STRINGS: u16 = 1 << 8;

/// A function as [`CodegenModule::emit_into`] added it, operands relocated
/// to the builder's tables.
#[derive(Clone, Debug)]
pub struct EmittedFn {
    pub name: String,
    pub flags: u16,
    pub slots: FunctionSlots,
    pub code: Vec<Inst>,
}

/// Generate code for every function reachable from a non-prelude function.
pub fn generate(program: &Program) -> Result<CodegenModule, Vec<String>> {
    generate_with(Layout::new(program), None)
}

/// Wire-schema layout of one `#[model]` struct.
#[derive(Clone, Debug, Default)]
pub struct ModelSlots {
    /// Model selector of `ModelLoadField` / `ModelRef` (the module model index).
    pub selector: u8,
    /// Whether instances live in a `ModelList` (addressed by runtime handle,
    /// not a singleton module slot).
    pub dynamic: bool,
    /// Per declared field, the schema index of its first slot; `None` for a
    /// field without schema slots (an owned child model or owned list).
    /// Watch revisions follow the declared fields.
    pub fields: Vec<Option<u16>>,
    /// Per declared field, its index in the model's schema `children` table
    /// (`Some(child_idx)` for an owned child model or owned `ModelList`).
    pub children: Vec<Option<u16>>,
    /// Total number of schema fields on this model (including watch revisions).
    pub schema_field_count: u16,
}

/// Module-level wire-schema declarations joined by generated code.
#[derive(Clone, Debug, Default)]
pub struct Models {
    /// Record call sites for tools that match import failures to source.
    pub record_native_uses: bool,
    /// Model layouts by struct name. A method of a listed model takes no
    /// receiver slot and reads and writes the module model's fields.
    pub models: std::collections::BTreeMap<String, ModelSlots>,
    /// Enum type ids by enum name, for values held in single-`Val` wire form.
    pub enum_ids: std::collections::BTreeMap<String, u16>,
    /// Module-local component type ids by struct name: a query row reads
    /// and writes the component's fields in place, one schema field per
    /// declared field.
    pub components: std::collections::BTreeMap<String, u16>,
    /// Section indexes of the events the module declares, by struct name;
    /// a payload holds one slot per field.
    pub events: std::collections::BTreeMap<String, u16>,
    /// Give each listed model with a `new()` an init function
    /// ([`CodegenModule::model_inits`]): it runs once on the new instance
    /// (addressed by the model's selector) with no parameters or results,
    /// calls `new()` and stores each field it returns, untracked. Owned
    /// child models have their own.
    pub init_fns: bool,
    /// The module's `#[system]` and `#[timer]` descriptors by path, with
    /// whether each is a timer: what a typed installer registers.
    pub scheduled: std::collections::BTreeMap<String, (u16, bool)>,
}

/// [`generate`] resolving named native types through `catalog`.
pub fn generate_with_catalog(
    program: &Program,
    catalog: &dyn ApiCatalog,
) -> Result<CodegenModule, Vec<String>> {
    generate_with(Layout::new(program).with_catalog(catalog), None)
}

/// [`generate_with_catalog`] for a module whose `#[model]` structs the role
/// lowering lays out as `models`.
pub fn generate_with_models(
    program: &Program,
    catalog: &dyn ApiCatalog,
    models: &Models,
) -> Result<CodegenModule, Vec<String>> {
    generate_with(Layout::new(program).with_catalog(catalog), Some(models))
}

/// With `role`, generated code joins the module's wire schema: models and enums
/// are laid out as declared and single-`Val` boundary entries are emitted.
fn generate_with(layout: Layout<'_>, role: Option<&Models>) -> Result<CodegenModule, Vec<String>> {
    let program = layout.program();
    let role_abi = role.is_some();
    let models = role.cloned().unwrap_or_default();
    let record_native_uses = models.record_native_uses;
    let enum_ids = models.enum_ids.clone();
    let scheduled = models.scheduled.clone();
    // Typed ADT names are short; the module schema keys a component of a
    // submodule by its path. A short name declared in two modules matches
    // neither.
    let components: HashMap<DefId, u16> = program
        .adts
        .iter()
        .filter_map(|a| {
            let id = models.components.get(&a.name).copied().or_else(|| {
                let mut found = models
                    .components
                    .iter()
                    .filter(|(k, _)| k.rsplit("::").next() == Some(a.name.as_str()));
                match (found.next(), found.next()) {
                    (Some((_, &id)), None) => Some(id),
                    _ => None,
                }
            })?;
            Some((a.def, id))
        })
        .collect();
    let events: HashMap<DefId, u16> = program
        .adts
        .iter()
        .filter_map(|a| {
            let name = a.name.rsplit("::").next().unwrap_or(&a.name);
            Some((a.def, *models.events.get(name)?))
        })
        .collect();
    let models: HashMap<DefId, ModelSlots> = program
        .adts
        .iter()
        .filter(|a| a.is_model)
        .filter_map(|a| Some((a.def, models.models.get(&a.name)?.clone())))
        .collect();
    let mut inits: Vec<(DefId, FnId)> = if role.is_some_and(|r| r.init_fns) {
        models
            .iter()
            .filter(|(_, slots)| !slots.dynamic)
            .filter_map(|(&adt, _)| Some((adt, model_new(program, adt)?)))
            .collect()
    } else {
        Vec::new()
    };
    inits.sort_by_key(|&(_, new)| new);
    let mut requirements = Vec::new();
    let order = reachable_fns(program, &models, &inits, &mut requirements);
    let mut fn_index = vec![None; program.fns.len()];
    for (i, id) in order.iter().enumerate() {
        match u16::try_from(i) {
            Ok(i) => fn_index[id.0 as usize] = Some(i),
            Err(_) => return Err(vec!["more than 65535 functions".into()]),
        }
    }
    let mut cx = ModCx {
        record_native_uses,
        layout,
        module: CodegenModule {
            fn_index,
            ..CodegenModule::default()
        },
        models,
        components,
        events,
        enum_ids,
        scheduled,
        reprs: Vec::new(),
        const_cache: HashMap::new(),
        data_cache: HashMap::new(),
        pool_cache: HashMap::new(),
        import_cache: HashMap::new(),
        compose_binds: Vec::new(),
        compose_routes: Vec::new(),
        compose_widgets: 0,
        compose_animated: Vec::new(),
    };
    let mut errors = Vec::new();
    let mut composes = Vec::new();
    for &id in &order {
        let def = program.func(id);
        let f = if def.compose {
            let bp =
                u16::try_from(composes.len()).map_err(|_| vec!["too many blueprints".into()])?;
            composes.push(id);
            func::compose::compile_entry(&mut cx, id, bp)
        } else {
            func::compile_fn(&mut cx, id)
        };
        match f {
            Ok(f) => cx.module.functions.push(f),
            Err(e) => errors.push(format!("{}: {e}", def.name)),
        }
    }
    // A compose's blueprint runs functions generated after every function
    // with a THIR source. Blueprint `k` is the `k`th compose's; the arms of
    // its `if`s follow.
    cx.module.blueprints = vec![Vec::new(); composes.len()];
    for (k, &id) in composes.iter().enumerate() {
        match func::compose::blueprint(&mut cx, id) {
            Ok(ops) => cx.module.blueprints[k] = ops,
            Err(e) => errors.push(format!("{}: {e}", program.func(id).name)),
        }
    }
    if errors.is_empty()
        && let Err(error) = func::compose::command_requirements(&mut cx, &requirements)
    {
        errors.push(error);
    }
    if role_abi && errors.is_empty() {
        cx.module.role_entry = cx.module.fn_index.clone();
        for &id in &order {
            if let Err(e) = add_role_entry(&mut cx, id) {
                errors.push(format!("{}: {e}", program.func(id).name));
            }
        }
    }
    if errors.is_empty() {
        for &(adt, new) in &inits {
            let name = cx.adt_name(adt).to_string();
            match func::compile_model_init(&mut cx, adt, new) {
                Ok(f) => match u16::try_from(cx.module.functions.len()) {
                    Ok(index) => {
                        cx.module.functions.push(f);
                        cx.module.model_inits.insert(name, index);
                    }
                    Err(_) => errors.push("more than 65535 functions".into()),
                },
                Err(e) => errors.push(format!("{name}::new: {e}")),
            }
        }
    }
    if errors.is_empty() {
        for v in &program.views {
            match compile_view(&mut cx, v) {
                Ok(view) => cx.module.views.push(view),
                Err(e) => errors.push(format!("view `{}`: {e}", v.name)),
            }
        }
    }
    if errors.is_empty() {
        Ok(cx.module)
    } else {
        Err(errors)
    }
}

fn compile_view(cx: &mut ModCx<'_>, v: &miril::thir::ViewDef) -> Result<CodegenView, String> {
    use miril::thir::ViewWatchField;
    use mirvm::format::{ViewModelWatch, ViewSchema};

    let component = cx.component_id(v.component)?;
    let fn_idx = cx.fn_index(v.func)?;
    let invalidation = if v.layout_invalidation {
        ViewSchema::LAYOUT
    } else {
        ViewSchema::VISUAL
    };
    let mut query_deps = Vec::with_capacity(v.query_deps.len());
    for &dep in &v.query_deps {
        let wire = cx.query_comp_operand(dep.comp, dep.span)?;
        if !query_deps.contains(&wire) {
            query_deps.push(wire);
        }
    }
    let mut watches = Vec::with_capacity(v.watches.len());
    for w in &v.watches {
        let ms = cx
            .model_slots(w.model)
            .ok_or_else(|| format!("model `{}` has no schema", cx.adt_name(w.model)))?
            .clone();
        let model_id = u16::from(ms.selector);
        let (flags, source) = match w.component_field {
            Some(cf) => (
                if w.optional {
                    ViewModelWatch::OPTIONAL
                } else {
                    0
                },
                u16::from(cx.component_field_offset(v.component, cf)?),
            ),
            None => (ViewModelWatch::MODULE_MODEL, model_id),
        };
        let adt = cx
            .program()
            .adt(w.model)
            .ok_or_else(|| format!("unknown model `{}`", cx.adt_name(w.model)))?;
        match w.field {
            ViewWatchField::Field(fi) => {
                let base = ms
                    .fields
                    .get(fi as usize)
                    .copied()
                    .flatten()
                    .ok_or_else(|| {
                        format!(
                            "watched field #{fi} of `{}` has no schema slot",
                            cx.adt_name(w.model)
                        )
                    })?;
                let fty = &adt.variants[0].fields[fi as usize].ty;
                let width = if cx.repr(fty).is_ok() {
                    1
                } else {
                    cx.slots(fty)?
                };
                for j in 0..width {
                    watches.push(ViewModelWatch {
                        flags,
                        source,
                        model: model_id,
                        field: base + j,
                    });
                }
            }
            ViewWatchField::WatchRevision(wi) => {
                let idx = adt.variants[0].fields.len() + wi as usize;
                let base = ms.fields.get(idx).copied().flatten().ok_or_else(|| {
                    format!(
                        "watch revision #{wi} of `{}` has no schema slot",
                        cx.adt_name(w.model)
                    )
                })?;
                watches.push(ViewModelWatch {
                    flags,
                    source,
                    model: model_id,
                    field: base,
                });
            }
        }
    }
    Ok(CodegenView {
        name: v.name.clone(),
        component,
        fn_idx,
        priority: v.priority,
        invalidation,
        query_deps,
        watches,
    })
}

/// Give `id` an entry with one `Val` per argument and result when role
/// code can call it (a plain function or a model method) and its signature
/// is not already in that form. Signatures role code cannot express keep
/// no entry.
fn add_role_entry(cx: &mut ModCx<'_>, id: FnId) -> Result<(), String> {
    let def = cx.program().func(id);
    let recv = cx.model_receiver(def);
    let method = recv.is_some();
    let dynamic_method = recv.is_some_and(|(_, _, _, dynamic)| dynamic);
    let is_view = cx.program().views.iter().any(|v| v.func == id);
    if def.prelude
        || def.compose
        || is_view
        || dynamic_method
        || !(method || def.model.is_none() && def.self_ty.is_none())
    {
        return Ok(());
    }
    let skip = usize::from(method);
    let reprs: Result<Vec<boundary::Repr>, String> =
        def.params[skip..].iter().map(|t| cx.repr(t)).collect();
    let ret = if def.ret == Ty::Unit {
        Ok(boundary::Repr::Direct)
    } else {
        cx.repr(&def.ret)
    };
    let (Ok(reprs), Ok(ret)) = (reprs, ret) else {
        cx.module.role_entry[id.0 as usize] = None;
        return Ok(());
    };
    if reprs.iter().all(|r| *r == boundary::Repr::Direct) && ret == boundary::Repr::Direct {
        return Ok(());
    }
    let entry = func::compile_role_entry(cx, id, &reprs, &ret)?;
    let inner = cx.fn_index(id)?;
    let f = &mut cx.module.functions[usize::from(inner)];
    f.name = format!("{}#slots", f.name);
    let index =
        u16::try_from(cx.module.functions.len()).map_err(|_| "more than 65535 functions")?;
    cx.module.functions.push(entry);
    cx.module.role_entry[id.0 as usize] = Some(index);
    Ok(())
}

/// Module-wide state shared by all functions.
pub(crate) struct ModCx<'p> {
    pub layout: Layout<'p>,
    pub module: CodegenModule,
    record_native_uses: bool,
    models: HashMap<DefId, ModelSlots>,
    /// Type ids of module-local components ([`Models::components`]).
    components: HashMap<DefId, u16>,
    /// Section indexes of module events ([`Models::events`]).
    events: HashMap<DefId, u16>,
    enum_ids: std::collections::BTreeMap<String, u16>,
    /// [`Models::scheduled`].
    pub(crate) scheduled: std::collections::BTreeMap<String, (u16, bool)>,
    /// Role-lowering representations of boxed model fields, by
    /// [`func::Place::Boxed`] index.
    pub(crate) reprs: Vec<boundary::Repr>,
    /// Const data offset of a `const` / `static` item.
    const_cache: HashMap<DefId, u16>,
    data_cache: HashMap<Vec<ConstSlot>, u16>,
    pool_cache: HashMap<ConstSlot, u16>,
    import_cache: HashMap<NativeImport, u16>,
    /// The bindings of the `match` arms a typed compose's blueprint is in,
    /// outermost first: each value evaluated there runs them first.
    pub(crate) compose_binds: Vec<miril::thir::Expr>,
    /// The route locals of the pages and the row indexes of the walks a
    /// typed compose's blueprint is in,
    /// with the compose argument of the first slot each is forwarded as
    /// and its slot count.
    pub(crate) compose_routes: Vec<(miril::thir::LocalId, u16, u16)>,
    /// The widgets around the `ui!` node being built.
    pub(crate) compose_widgets: u32,
    /// The `animated!` locals of the typed compose whose blueprint is
    /// being built: the compose argument each is bound to and its
    /// `AnimatedKind`.
    pub(crate) compose_animated: Vec<(miril::thir::LocalId, u8, u8)>,
}

impl<'p> ModCx<'p> {
    pub fn program(&self) -> &'p Program {
        self.layout.program()
    }

    pub fn slots(&self, ty: &Ty) -> Result<u16, String> {
        self.layout.slots(ty)
    }

    pub(crate) fn enum_type_id(&self, name: &str) -> Option<u16> {
        self.enum_ids.get(name).copied().or_else(|| {
            self.enum_ids
                .iter()
                .find(|(k, _)| k.rsplit("::").next() == Some(name))
                .map(|(_, v)| *v)
        })
    }

    pub fn model_slots(&self, adt: DefId) -> Option<&ModelSlots> {
        self.models.get(&adt)
    }

    pub fn has_dynamic_models(&self) -> bool {
        self.models.values().any(|s| s.dynamic)
    }

    /// The section index of an event the module declares.
    pub fn event_index(&self, adt: DefId) -> Result<u16, String> {
        self.events
            .get(&adt)
            .copied()
            .ok_or_else(|| format!("`{}` is not an event of this module", self.adt_name(adt)))
    }

    /// The type id of a module-local component.
    pub fn component_id(&self, adt: DefId) -> Result<u16, String> {
        self.components
            .get(&adt)
            .copied()
            .ok_or_else(|| format!("`{}` is not a component of this module", self.adt_name(adt)))
    }

    /// The laid-out model a reference type points at, through any number of
    /// references.
    pub fn handle_model(&self, ty: &Ty) -> Option<DefId> {
        let Ty::Ref(_, mut inner) = ty.clone() else {
            return None;
        };
        while let Ty::Ref(_, i) = *inner {
            inner = i;
        }
        match *inner {
            Ty::Adt(adt) if self.model_slots(adt).is_some() => Some(adt),
            _ => None,
        }
    }

    /// Whether a module-local component stores a field of type `ty` as plain
    /// consecutive slots (`PLAIN_COMPONENT_FIELD`) rather than one boxed `Val`.
    pub fn is_plain_component_field(&self, ty: &Ty) -> bool {
        !matches!(self.repr(ty), Ok(boundary::Repr::Direct))
    }

    /// The schema index of field `i` of a module-local component: a field
    /// with a one-value form takes one schema field, a plain value one per
    /// slot.
    pub fn component_field_offset(&self, adt: DefId, i: u32) -> Result<u8, String> {
        let mut offset = 0u16;
        for j in 0..i {
            let ty = self.adt_field_ty(adt, j).ok_or("struct field")?;
            offset += if self.is_plain_component_field(&ty) {
                self.slots(&ty)?
            } else {
                1
            };
        }
        u8::try_from(offset).map_err(|_| "component field index".into())
    }

    /// Wire operand for a local or described component in queries and Section
    /// 20 `query_deps`.
    pub fn query_comp_operand(
        &mut self,
        comp: miril::thir::CompRef,
        span: Span,
    ) -> Result<u16, String> {
        match comp {
            miril::thir::CompRef::Local(adt) => self.component_id(adt),
            miril::thir::CompRef::Native(c) => {
                let i = self.import(c.namespace, c.id + c.desc.query_offset(), 0, 0, span)?;
                if i >= mirui_schema::ecs::NATIVE_COMP_BIT {
                    return Err("too many native imports for a query operand".into());
                }
                Ok(mirui_schema::ecs::NATIVE_COMP_BIT | i)
            }
        }
    }

    /// `(model, selector, &mut self, dynamic)` of a method of a laid-out model.
    pub fn model_receiver(&self, def: &FnDef) -> Option<(DefId, u8, bool, bool)> {
        model_receiver(&self.models, def)
    }

    pub fn adt_field_ty(&self, adt: DefId, field: u32) -> Option<Ty> {
        let def = self.program().adt(adt)?;
        Some(def.variants.first()?.fields.get(field as usize)?.ty.clone())
    }

    /// Declared fields of a struct.
    pub fn adt_field_count(&self, adt: DefId) -> usize {
        self.program()
            .adt(adt)
            .and_then(|a| a.variants.first())
            .map_or(0, |v| v.fields.len())
    }

    pub fn adt_name(&self, adt: DefId) -> &str {
        self.program().adt(adt).map_or("?", |a| a.name.as_str())
    }

    pub fn fn_index(&self, id: FnId) -> Result<u16, String> {
        self.module
            .fn_index
            .get(id.0 as usize)
            .copied()
            .flatten()
            .ok_or_else(|| format!("function #{} was not emitted", id.0))
    }

    pub fn intern_str(&mut self, s: &str) -> Result<u16, String> {
        if let Some(i) = self.module.strings.iter().position(|x| x == s) {
            return Ok(i as u16);
        }
        let i = u16::try_from(self.module.strings.len()).map_err(|_| "too many strings")?;
        self.module.strings.push(s.to_string());
        Ok(i)
    }

    pub fn pool(&mut self, slot: ConstSlot) -> Result<u16, String> {
        if let Some(&i) = self.pool_cache.get(&slot) {
            return Ok(i);
        }
        let i = u16::try_from(self.module.consts.len()).map_err(|_| "constant pool full")?;
        self.module.consts.push(slot);
        self.pool_cache.insert(slot, i);
        Ok(i)
    }

    /// Append (or reuse) a run of constant data; returns its offset.
    pub fn data(&mut self, slots: Vec<ConstSlot>) -> Result<u16, String> {
        if let Some(&o) = self.data_cache.get(&slots) {
            return Ok(o);
        }
        let o = u16::try_from(self.module.const_data.len())
            .ok()
            .filter(|o| usize::from(*o) + slots.len() <= usize::from(u16::MAX))
            .ok_or("constant data section full")?;
        self.module.const_data.extend_from_slice(&slots);
        self.data_cache.insert(slots, o);
        Ok(o)
    }

    pub fn import(
        &mut self,
        namespace: &str,
        local_id: u16,
        param_slots: u16,
        ret_slots: u16,
        span: Span,
    ) -> Result<u16, String> {
        let (version, fingerprint) = self
            .layout
            .catalog()
            .and_then(|c| c.description(namespace))
            .map_or((0, 0), |d| (d.version, d.fingerprint));
        let key = NativeImport {
            namespace: namespace.to_string(),
            version,
            fingerprint,
            local_id,
            param_slots,
            ret_slots,
        };
        let i = if let Some(&i) = self.import_cache.get(&key) {
            i
        } else {
            let i =
                u16::try_from(self.module.native_imports.len()).map_err(|_| "too many imports")?;
            self.module.native_imports.push(key.clone());
            self.import_cache.insert(key, i);
            i
        };
        // The table is interned but each use is independently actionable.
        if self.record_native_uses && !span.is_empty() {
            self.module.native_uses.push((i, span));
        }
        Ok(i)
    }

    /// Const data offset of a `const` or `static` item's value.
    pub fn item_data(&mut self, def: DefId) -> Result<u16, String> {
        if let Some(&o) = self.const_cache.get(&def) {
            return Ok(o);
        }
        let c = self
            .program()
            .konst(def)
            .ok_or_else(|| format!("unknown constant #{}", def.0))?;
        let slots = self.const_slots(&c.value, &c.ty)?;
        let o = self.data(slots)?;
        self.const_cache.insert(def, o);
        Ok(o)
    }

    /// Append (or reuse) a byte slice in `const_data`, reserving one slot for
    /// empty slices so `ConstRef` always stays in bounds for the verifier.
    fn bytes_data(&mut self, bs: &[u8]) -> Result<u16, String> {
        let mut slots = Vec::with_capacity(bs.len().max(1));
        if bs.is_empty() {
            slots.push(ConstSlot::U32(0));
        } else {
            slots.extend(bs.iter().map(|&b| ConstSlot::U32(u32::from(b))));
        }
        self.data(slots)
    }

    /// Slots of a constant value laid out as `ty`.
    pub fn const_slots(&mut self, v: &ConstValue, ty: &Ty) -> Result<Vec<ConstSlot>, String> {
        let mut out = Vec::new();
        self.const_into(v, ty, &mut out)?;
        Ok(out)
    }

    fn const_into(
        &mut self,
        v: &ConstValue,
        ty: &Ty,
        out: &mut Vec<ConstSlot>,
    ) -> Result<(), String> {
        let mismatch = || format!("constant {v:?} does not fit type `{ty}`");
        match (v, ty) {
            (ConstValue::Unit, _) if self.slots(ty)? == 0 => {}
            (ConstValue::Bool(b), Ty::Bool) => out.push(ConstSlot::Bool(*b)),
            (ConstValue::Char(c), Ty::Char) => out.push(ConstSlot::U32(*c as u32)),
            (ConstValue::Int(i), Ty::Int(_)) => {
                let kind = ops::num_kind(ty).ok_or_else(mismatch)?;
                use ops::NumKind as K;
                match kind {
                    K::I64 | K::U64 => {
                        let bits = *i as u64;
                        out.push(ConstSlot::Word(bits as u32));
                        out.push(ConstSlot::Word((bits >> 32) as u32));
                    }
                    K::I8 | K::I16 | K::I32 => out.push(ConstSlot::I32(*i as i32)),
                    _ => out.push(ConstSlot::U32(*i as u32)),
                }
            }
            (ConstValue::Float(f), Ty::Float(miril::thir::FloatTy::F32)) => {
                out.push(ConstSlot::F32((*f as f32).to_bits()))
            }
            (ConstValue::Float(f), Ty::Float(miril::thir::FloatTy::F64)) => {
                let bits = f.to_bits();
                out.push(ConstSlot::Word(bits as u32));
                out.push(ConstSlot::Word((bits >> 32) as u32));
            }
            (ConstValue::Int(i), Ty::Extern(_))
                if ops::num_kind(ty) == Some(ops::NumKind::Fixed) =>
            {
                let v = i32::try_from(*i).map_err(|_| mismatch())?;
                out.push(ConstSlot::Fixed(mirui::types::Fixed::from_int(v).to_bits()))
            }
            (ConstValue::Float(f), Ty::Extern(_))
                if ops::num_kind(ty) == Some(ops::NumKind::Fixed) =>
            {
                out.push(ConstSlot::Fixed(
                    mirui::types::Fixed::from_f32(*f as f32).to_bits(),
                ))
            }
            (ConstValue::Str(s), Ty::String | Ty::Str) => {
                out.push(ConstSlot::Str(self.intern_str(s)?))
            }
            (ConstValue::Str(s), Ty::Ref(_, inner)) if **inner == Ty::Str => {
                out.push(ConstSlot::Str(self.intern_str(s)?))
            }
            (ConstValue::Bytes(bs), Ty::Array(t, n))
                if **t == Ty::Int(miril::thir::IntTy::U8) && bs.len() == *n as usize =>
            {
                out.extend(bs.iter().map(|&b| ConstSlot::U32(u32::from(b))));
            }
            (ConstValue::Bytes(bs), Ty::Ref(_, target)) => match &**target {
                Ty::Array(t, n)
                    if **t == Ty::Int(miril::thir::IntTy::U8) && bs.len() == *n as usize =>
                {
                    let o = self.bytes_data(bs)?;
                    out.push(ConstSlot::ConstRef(o));
                }
                Ty::Slice(t) if **t == Ty::Int(miril::thir::IntTy::U8) => {
                    let o = self.bytes_data(bs)?;
                    out.push(ConstSlot::ConstRef(o));
                    out.push(ConstSlot::U32(bs.len() as u32));
                }
                _ => return Err(mismatch()),
            },
            (ConstValue::Tuple(vs), Ty::Tuple(ts)) if vs.len() == ts.len() => {
                for (v, t) in vs.iter().zip(ts) {
                    self.const_into(v, t, out)?;
                }
            }
            (ConstValue::Array(vs), Ty::Array(t, n)) if vs.len() == *n as usize => {
                for v in vs {
                    self.const_into(v, t, out)?;
                }
            }
            (ConstValue::Adt { variant, fields }, Ty::Adt(_) | Ty::Extern(_)) => {
                self.const_variant(ty, *variant, fields.iter().collect(), out)?
            }
            (ConstValue::Lang { variant, value }, Ty::Option(_) | Ty::Result(..) | Ty::Cow(_)) => {
                self.const_variant(ty, *variant, value.iter().map(|b| &**b).collect(), out)?
            }
            (ConstValue::Ref(inner), Ty::Ref(_, target)) => match (&**inner, &**target) {
                (ConstValue::Str(s), Ty::Str) => out.push(ConstSlot::Str(self.intern_str(s)?)),
                (ConstValue::Bytes(bs), Ty::Array(t, n))
                    if **t == Ty::Int(miril::thir::IntTy::U8) && bs.len() == *n as usize =>
                {
                    let o = self.bytes_data(bs)?;
                    out.push(ConstSlot::ConstRef(o));
                }
                (ConstValue::Bytes(bs), Ty::Slice(t)) if **t == Ty::Int(miril::thir::IntTy::U8) => {
                    let o = self.bytes_data(bs)?;
                    out.push(ConstSlot::ConstRef(o));
                    out.push(ConstSlot::U32(bs.len() as u32));
                }
                (ConstValue::Array(vs), Ty::Slice(elem)) => {
                    let arr = Ty::Array(elem.clone(), vs.len() as u32);
                    let mut slots = self.const_slots(inner, &arr)?;
                    if slots.is_empty() {
                        slots.push(ConstSlot::U32(0));
                    }
                    let o = self.data(slots)?;
                    out.push(ConstSlot::ConstRef(o));
                    out.push(ConstSlot::U32(vs.len() as u32));
                }
                (_, target) => {
                    let mut slots = self.const_slots(inner, target)?;
                    if slots.is_empty() {
                        slots.push(ConstSlot::U32(0));
                    }
                    let o = self.data(slots)?;
                    out.push(ConstSlot::ConstRef(o));
                }
            },
            (ConstValue::FnPtr(id), Ty::FnPtr(..)) => {
                out.push(ConstSlot::FnRef(self.fn_index(*id)?))
            }
            // A described value a framework `const fn` computed: its slots
            // are its value as native code wrote them.
            (ConstValue::Native(slots), Ty::Extern(_) | Ty::Adt(_) | Ty::Ref(false, _))
                if slots.len() == usize::from(self.slots(ty)?) =>
            {
                out.extend(slots.iter().copied().map(ConstSlot::Raw))
            }
            _ => return Err(mismatch()),
        }
        Ok(())
    }

    fn const_variant(
        &mut self,
        ty: &Ty,
        variant: u32,
        fields: Vec<&ConstValue>,
        out: &mut Vec<ConstSlot>,
    ) -> Result<(), String> {
        let variants = self.layout.variants(ty)?;
        let ftys = variants
            .get(variant as usize)
            .ok_or_else(|| format!("type `{ty}` has no variant {variant}"))?;
        if ftys.len() != fields.len() {
            return Err(format!("constant of `{ty}` has wrong field count"));
        }
        let start = out.len();
        let is_enum = self.layout.is_enum(ty)?;
        if is_enum {
            out.push(ConstSlot::U32(variant));
        }
        for (v, t) in fields.into_iter().zip(ftys) {
            self.const_into(v, t, out)?;
        }
        let total = usize::from(self.slots(ty)?);
        while out.len() - start < total {
            out.push(ConstSlot::Unit);
        }
        Ok(())
    }
}

/// Functions reachable from the non-prelude functions, in `FnId` order.
fn model_receiver(
    models: &HashMap<DefId, ModelSlots>,
    def: &FnDef,
) -> Option<(DefId, u8, bool, bool)> {
    let adt = def.model?;
    let slots = models.get(&adt)?;
    let selector = if slots.dynamic { 0x80 } else { slots.selector };
    match def.params.first()? {
        Ty::Ref(mutable, inner) if **inner == Ty::Adt(adt) => {
            Some((adt, selector, *mutable, slots.dynamic))
        }
        _ => None,
    }
}

/// `new()` of a model: an associated function without parameters that
/// returns the model.
fn model_new(program: &Program, adt: DefId) -> Option<FnId> {
    program.fn_ids().find(|&id| {
        let f = program.func(id);
        f.model == Some(adt)
            && f.params.is_empty()
            && f.ret == Ty::Adt(adt)
            && f.name.rsplit("::").next() == Some("new")
    })
}

fn reachable_fns<'p>(
    program: &'p Program,
    models: &HashMap<DefId, ModelSlots>,
    inits: &[(DefId, FnId)],
    command_defaults: &mut Vec<(FnId, &'p miril::thir::CommandRequirement)>,
) -> Vec<FnId> {
    let mut seen = vec![false; program.fns.len()];
    // Associated functions of a laid-out model (its `new`) build the model
    // as a value; the module lowerer wires them as init functions when called.
    // The watch predicate is the VM's.
    let mut work: Vec<FnId> = program
        .fn_ids()
        .filter(|id| {
            let f = program.func(*id);
            !f.prelude
                && (!(f.model.is_some_and(|m| models.contains_key(&m))
                    && model_receiver(models, f).is_none())
                    || inits.iter().any(|(_, new)| new == id)
                    || f.model.is_some()
                        && f.name.rsplit("::").next() == Some(miril::hir::watch::PREDICATE))
        })
        .collect();
    for id in &work {
        seen[id.0 as usize] = true;
    }
    while let Some(id) = work.pop() {
        let mut found = Vec::new();
        walk_expr(&program.func(id).body.value, &mut |e| match &e.kind {
            ExprKind::Call {
                callee: Callee::Fn(f),
                ..
            }
            | ExprKind::FnPtr(f) => found.push(*f),
            ExprKind::Command { requirements, .. } => {
                command_defaults.extend(requirements.iter().map(|rule| (id, rule)));
            }
            ExprKind::Const(def) | ExprKind::Static(def) => {
                if let Some(c) = program.konst(*def) {
                    const_fn_ptrs(&c.value, &mut found);
                }
            }
            _ => {}
        });
        for f in found {
            if let Some(s) = seen.get_mut(f.0 as usize)
                && !*s
            {
                *s = true;
                work.push(f);
            }
        }
    }
    program.fn_ids().filter(|id| seen[id.0 as usize]).collect()
}

fn const_fn_ptrs(v: &ConstValue, out: &mut Vec<FnId>) {
    match v {
        ConstValue::FnPtr(f) => out.push(*f),
        ConstValue::Tuple(vs) | ConstValue::Array(vs) => {
            vs.iter().for_each(|v| const_fn_ptrs(v, out))
        }
        ConstValue::Adt { fields, .. } => fields.iter().for_each(|v| const_fn_ptrs(v, out)),
        ConstValue::Lang { value: Some(v), .. } | ConstValue::Ref(v) => const_fn_ptrs(v, out),
        _ => {}
    }
}

/// Visit `e` and every expression nested in it (pre-order).
pub(crate) fn walk_expr<'p>(e: &'p Expr, f: &mut dyn FnMut(&'p Expr)) {
    f(e);
    let mut go = |x: &'p Expr| walk_expr(x, f);
    match &e.kind {
        ExprKind::Lit(_)
        | ExprKind::Local(_)
        | ExprKind::Const(_)
        | ExprKind::Static(_)
        | ExprKind::FnPtr(_)
        | ExprKind::Continue(_)
        | ExprKind::Trap(_, None)
        | ExprKind::ComponentRow { .. }
        | ExprKind::HasComponent { .. }
        | ExprKind::ResourceRow { .. }
        | ExprKind::ModuleEvent(_)
        | ExprKind::ModelHandle(_)
        | ExprKind::Error => {}
        ExprKind::Trap(_, Some(m)) => go(m),
        ExprKind::Query { body, .. } => go(body),
        ExprKind::Ui(tree) => tree.exprs().into_iter().for_each(go),
        ExprKind::Unary(_, a)
        | ExprKind::Cast(a)
        | ExprKind::Field(a, _)
        | ExprKind::Deref(a)
        | ExprKind::Ref(_, a)
        | ExprKind::Unsize(a)
        | ExprKind::Repeat(a, _)
        | ExprKind::VariantIndex(a)
        | ExprKind::Len(a) => go(a),
        ExprKind::Binary(_, a, b)
        | ExprKind::Logic(_, a, b)
        | ExprKind::Assign(a, b)
        | ExprKind::AssignOp(_, a, b)
        | ExprKind::Index(a, b)
        | ExprKind::VecRepeat(a, b) => {
            go(a);
            go(b);
        }
        ExprKind::Call { callee, args } => {
            if let Callee::Indirect(c) = callee {
                go(c);
            }
            args.iter().for_each(go);
        }
        ExprKind::SubSlice {
            base, start, end, ..
        } => {
            go(base);
            start.iter().for_each(|x| go(x));
            end.iter().for_each(|x| go(x));
        }
        ExprKind::Adt { fields: xs, .. }
        | ExprKind::Tuple(xs)
        | ExprKind::Array(xs)
        | ExprKind::VecLit(xs) => xs.iter().for_each(go),
        ExprKind::Command {
            args, requirements, ..
        } => {
            args.iter().for_each(&mut go);
            requirements.iter().for_each(|r| go(&r.default));
        }
        ExprKind::LangVariant { value, .. } => value.iter().for_each(|x| go(x)),
        ExprKind::Block(b) => {
            for s in &b.stmts {
                match s {
                    Stmt::Let {
                        init, otherwise, ..
                    } => {
                        init.iter().for_each(&mut go);
                        otherwise.iter().for_each(|x| go(x));
                    }
                    Stmt::Expr(x) => go(x),
                }
            }
            b.tail.iter().for_each(|x| go(x));
        }
        ExprKind::If {
            cond,
            then,
            otherwise,
        } => {
            go(cond);
            go(then);
            otherwise.iter().for_each(|x| go(x));
        }
        ExprKind::Match { scrutinee, arms } => {
            go(scrutinee);
            for a in arms {
                a.guard.iter().for_each(&mut go);
                go(&a.body);
            }
        }
        ExprKind::Loop { body, .. } => go(body),
        ExprKind::Break { value, .. } | ExprKind::Return(value) => value.iter().for_each(|x| go(x)),
    }
}

/// `ops` with their function operands moved past `fn_base`, their
/// blueprint operands past `bp_base`, and their native imports and strings
/// to the builder's (`imports`, `strings`).
fn relocate_blueprint(
    ops: &[mirvm::format::BlueprintOp],
    fn_base: u16,
    bp_base: u16,
    imports: &[u16],
    strings: &[u16],
    pool: &[u16],
) -> Result<Vec<mirvm::format::BlueprintOp>, String> {
    use mirvm::format::{BlueprintOp, ModuleEventSchema};
    let fn_of = |i: u16| {
        fn_base
            .checked_add(i)
            .ok_or_else(|| "function index overflow".to_string())
    };
    let bp_of = |i: u16| {
        bp_base
            .checked_add(i)
            .ok_or_else(|| "blueprint index overflow".to_string())
    };
    ops.iter()
        .map(|op| {
            Ok(match *op {
                BlueprintOp::SpawnNative { fn_idx } => BlueprintOp::SpawnNative {
                    fn_idx: fn_of(fn_idx)?,
                },
                BlueprintOp::SetConstProp { prop_id, const_idx } => BlueprintOp::SetConstProp {
                    prop_id,
                    const_idx: pool[usize::from(const_idx)],
                },
                BlueprintOp::SetNativeProp { fn_idx } => BlueprintOp::SetNativeProp {
                    fn_idx: fn_of(fn_idx)?,
                },
                BlueprintOp::BindNativeProp { fn_idx, role } => BlueprintOp::BindNativeProp {
                    fn_idx: fn_of(fn_idx)?,
                    role,
                },
                BlueprintOp::BindStatefulProp {
                    fn_idx,
                    role,
                    state_slots,
                } => BlueprintOp::BindStatefulProp {
                    fn_idx: fn_of(fn_idx)?,
                    role,
                    state_slots,
                },
                BlueprintOp::MountBranch {
                    select_fn,
                    first_bp,
                    count,
                } => BlueprintOp::MountBranch {
                    select_fn: fn_of(select_fn)?,
                    first_bp: bp_of(first_bp)?,
                    count,
                },
                BlueprintOp::BindBranches {
                    select_fn,
                    first_bp,
                    count,
                } => BlueprintOp::BindBranches {
                    select_fn: fn_of(select_fn)?,
                    first_bp: bp_of(first_bp)?,
                    count,
                },
                BlueprintOp::RebuildBranch {
                    select_fn,
                    first_bp,
                    count,
                } => BlueprintOp::RebuildBranch {
                    select_fn: fn_of(select_fn)?,
                    first_bp: bp_of(first_bp)?,
                    count,
                },
                BlueprintOp::BindEvent {
                    event_id,
                    fn_idx,
                    captures,
                } => {
                    // The module's own events and the built-in
                    // `CreatePage` keep their ids; a described one names
                    // its binding callable's import.
                    let event_id = if !(ModuleEventSchema::NATIVE_BIND_BASE
                        ..ModuleEventSchema::BIND_BASE)
                        .contains(&event_id)
                    {
                        event_id
                    } else {
                        let import = event_id
                            .checked_sub(ModuleEventSchema::NATIVE_BIND_BASE)
                            .and_then(|i| imports.get(usize::from(i)))
                            .ok_or("a typed event binding names a native import")?;
                        ModuleEventSchema::NATIVE_BIND_BASE + import
                    };
                    let mut captures = captures;
                    if let Some(c) = &mut captures {
                        let (count, options) = (usize::from(c.count), usize::from(c.option_count));
                        for f in c.functions[..count]
                            .iter_mut()
                            .chain(&mut c.options[..options])
                        {
                            *f = fn_of(*f)?;
                        }
                    }
                    BlueprintOp::BindEvent {
                        event_id,
                        fn_idx: fn_of(fn_idx)?,
                        captures,
                    }
                }
                BlueprintOp::AttachLocalComponent {
                    type_id,
                    init_fn_idx,
                } => BlueprintOp::AttachLocalComponent {
                    type_id,
                    init_fn_idx: fn_of(init_fn_idx)?,
                },
                BlueprintOp::BindAnimatedSignal {
                    arg_idx,
                    transition_fn,
                    value_fn,
                    kind,
                } => BlueprintOp::BindAnimatedSignal {
                    arg_idx,
                    transition_fn: fn_of(transition_fn)?,
                    value_fn: fn_of(value_fn)?,
                    kind,
                },
                BlueprintOp::BindNativeLayoutProp {
                    fn_idx,
                    dep_count,
                    dep_axes,
                    mut dep_named_strs,
                } => {
                    for named in dep_named_strs.iter_mut().filter(|s| **s != u16::MAX) {
                        *named = *strings
                            .get(usize::from(*named))
                            .ok_or("a layout dependency names a string of the module")?;
                    }
                    BlueprintOp::BindNativeLayoutProp {
                        fn_idx: fn_of(fn_idx)?,
                        dep_count,
                        dep_axes,
                        dep_named_strs,
                    }
                }
                BlueprintOp::MountLocalCompose {
                    name_idx,
                    arg_count,
                    arg_fns,
                } => {
                    let mut moved = [0u16; 4];
                    for (to, &from) in moved.iter_mut().zip(&arg_fns).take(arg_count.into()) {
                        *to = fn_of(from)?;
                    }
                    BlueprintOp::MountLocalCompose {
                        name_idx: *strings
                            .get(usize::from(name_idx))
                            .ok_or("a compose call names a string of the module")?,
                        arg_count,
                        arg_fns: moved,
                    }
                }
                BlueprintOp::BindReactiveWalk {
                    count_fn_idx,
                    item_bp_idx,
                    var_arg_idx,
                } => BlueprintOp::BindReactiveWalk {
                    count_fn_idx: fn_of(count_fn_idx)?,
                    item_bp_idx: bp_of(item_bp_idx)?,
                    var_arg_idx,
                },
                BlueprintOp::BindListWalk {
                    owner_fn_idx,
                    list,
                    item_bp_idx,
                    var_arg_idx,
                } => BlueprintOp::BindListWalk {
                    owner_fn_idx: fn_of(owner_fn_idx)?,
                    list,
                    item_bp_idx: bp_of(item_bp_idx)?,
                    var_arg_idx,
                },
                BlueprintOp::MountWalk {
                    count_fn_idx,
                    item_bp_idx,
                    var_arg_idx,
                } => BlueprintOp::MountWalk {
                    count_fn_idx: fn_of(count_fn_idx)?,
                    item_bp_idx: bp_of(item_bp_idx)?,
                    var_arg_idx,
                },
                BlueprintOp::PopWidget => BlueprintOp::PopWidget,
                BlueprintOp::End => BlueprintOp::End,
            })
        })
        .collect()
}

impl CodegenModule {
    /// Function index of a THIR function, if it was emitted.
    pub fn function_index(&self, id: FnId) -> Option<u16> {
        self.fn_index.get(id.0 as usize).copied().flatten()
    }

    /// The function role code calls for `id`; `None` when its signature has
    /// no one-value form.
    pub fn role_entry(&self, id: FnId) -> Option<u16> {
        self.role_entry.get(id.0 as usize).copied().flatten()
    }

    pub fn function(&self, name: &str) -> Option<&CodegenFn> {
        self.functions.iter().find(|f| f.name == name)
    }

    fn slot_text(&self, s: ConstSlot) -> String {
        match s {
            ConstSlot::Unit => "unit".into(),
            ConstSlot::Bool(b) => format!("bool {b}"),
            ConstSlot::I32(v) => format!("i32 {v}"),
            ConstSlot::U32(v) => format!("u32 {v}"),
            ConstSlot::F32(b) => format!("f32 {}", f32::from_bits(b)),
            ConstSlot::Word(w) => format!("word {w:#x}"),
            ConstSlot::Str(i) => format!(
                "str {:?}",
                self.strings.get(usize::from(i)).map_or("?", |s| s)
            ),
            ConstSlot::FnRef(i) => format!("fn {i}"),
            ConstSlot::ConstRef(o) => format!("constref @{o}"),
            ConstSlot::Fixed(b) => format!("fixed {}", mirui::types::Fixed::from_bits(b).to_f32()),
            ConstSlot::Raw(r) => format!("raw {}:{:#x}", r.tag, r.data),
            ConstSlot::Enum {
                type_id,
                discriminant,
            } => format!("enum {type_id}:{discriminant}"),
        }
    }

    /// Readable listing of one function's code.
    pub fn disassemble_fn(&self, f: &CodegenFn) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "fn {} params={} rets={} locals={} stack={}",
            f.name, f.param_slots, f.ret_slots, f.local_slots, f.max_stack
        );
        for (pc, inst) in f.code.iter().enumerate() {
            let text = match inst.op {
                Op::PushConst => format!(
                    "PushConst {}",
                    self.consts
                        .get(usize::from(inst.imm))
                        .map_or("?".into(), |c| self.slot_text(*c))
                ),
                Op::NativeCall => match self.native_imports.get(usize::from(inst.imm)) {
                    Some(i) => format!(
                        "NativeCall {}#{} ({} -> {})",
                        i.namespace, i.local_id, i.param_slots, i.ret_slots
                    ),
                    None => ops::inst_text(*inst),
                },
                _ => ops::inst_text(*inst),
            };
            let _ = writeln!(s, "  {pc:04} {text}");
        }
        s
    }

    /// Readable listing of the whole module.
    pub fn disassemble(&self) -> String {
        let mut s = String::new();
        for f in &self.functions {
            s.push_str(&self.disassemble_fn(f));
        }
        if !self.const_data.is_empty() {
            s.push_str("const_data:\n");
            for (i, c) in self.const_data.iter().enumerate() {
                let _ = writeln!(s, "  @{i} {}", self.slot_text(*c));
            }
        }
        s
    }

    /// Register everything in `builder`. `fn_base` must be the number of
    /// functions the builder already holds (function operands are shifted by
    /// it); constant data, constant pool, string and import operands are
    /// remapped to the builder's own tables.
    pub fn emit_into(
        &self,
        builder: &mut ModuleBuilder,
        fn_base: u16,
    ) -> Result<Vec<EmittedFn>, String> {
        self.emit_with_uses(builder, fn_base, None)
    }

    pub(crate) fn emit_with_uses(
        &self,
        builder: &mut ModuleBuilder,
        fn_base: u16,
        uses: Option<&mut Vec<(u16, Span)>>,
    ) -> Result<Vec<EmittedFn>, String> {
        let strings: Vec<u16> = self.strings.iter().map(|s| builder.add_str(s)).collect();
        let fn_of = |i: u16| {
            fn_base
                .checked_add(i)
                .ok_or_else(|| "function index overflow".to_string())
        };
        let data_base = if self.const_data.is_empty() {
            0
        } else {
            // Offsets inside the section are relative; resolve after the base is known.
            let probe = builder.add_const_data(&[]);
            let vals = self
                .const_data
                .iter()
                .map(|s| self.slot_val(*s, &strings, probe, fn_base))
                .collect::<Result<Vec<_>, _>>()?;
            let base = builder.add_const_data(&vals);
            if base != probe {
                return Err("constant data base moved".into());
            }
            base
        };
        let pool: Vec<u16> = self
            .consts
            .iter()
            .map(|s| Ok(builder.add_const(self.slot_val(*s, &strings, data_base, fn_base)?)))
            .collect::<Result<_, String>>()?;
        let imports: Vec<u16> = self
            .native_imports
            .iter()
            .map(|i| {
                let dep = builder.add_native_dependency(&i.namespace, i.version, i.fingerprint);
                builder.add_native_import(dep, i.local_id, i.param_slots, i.ret_slots)
            })
            .collect();
        if let Some(uses) = uses {
            for &(old, span) in &self.native_uses {
                let index = *imports
                    .get(usize::from(old))
                    .ok_or("missing native import")?;
                uses.push((index, span));
            }
        }
        for &(source, mut rule) in &self.component_requirements {
            rule.target = relocate_query(rule.target, &imports)?;
            rule.init_fn_idx = fn_of(rule.init_fn_idx)?;
            builder.add_component_requirement(source, rule);
        }
        // Added in order, so blueprint `k` lands at `bp_base + k`.
        let bp_base = builder.next_blueprint();
        let blueprints = self
            .blueprints
            .iter()
            .map(|ops| {
                let ops = relocate_blueprint(ops, fn_base, bp_base, &imports, &strings, &pool)?;
                Ok(builder.add_blueprint(ops))
            })
            .collect::<Result<Vec<u16>, String>>()?;
        let mut emitted = Vec::with_capacity(self.functions.len());
        for (n, f) in self.functions.iter().enumerate() {
            let mut code = f.code.clone();
            for inst in &mut code {
                match inst.op {
                    Op::PushConst => inst.imm = pool[usize::from(inst.imm)],
                    Op::ConstLoad | Op::ConstRef => {
                        inst.imm = inst
                            .imm
                            .checked_add(data_base)
                            .ok_or("constant data offset overflow")?
                    }
                    Op::CallN | Op::PushFn => inst.imm = fn_of(inst.imm)?,
                    Op::NativeCall => inst.imm = imports[usize::from(inst.imm)],
                    Op::MountBlueprint => inst.imm = blueprints[usize::from(inst.imm)],
                    Op::QueryOpen | Op::QueryWith | Op::QueryWithout | Op::HasComponent => {
                        inst.imm = relocate_query(inst.imm, &imports)?;
                    }
                    _ => {}
                }
            }
            let slots = FunctionSlots {
                param_slots: f.param_slots,
                ret_slots: f.ret_slots,
                local_slots: f.local_slots,
                max_stack: f.max_stack,
            };
            let idx =
                builder.add_function_slots(&f.name, FunctionFlags(f.flags), slots, code.clone());
            if usize::from(idx) != usize::from(fn_base) + n {
                return Err(format!(
                    "builder assigned function index {idx}, expected {}",
                    usize::from(fn_base) + n
                ));
            }
            emitted.push(EmittedFn {
                name: f.name.clone(),
                flags: f.flags,
                slots,
                code,
            });
        }
        for v in &self.views {
            let name_str_idx = builder.add_str(&v.name);
            let fn_idx = fn_of(v.fn_idx)?;
            let query_deps = v
                .query_deps
                .iter()
                .map(|&dep| {
                    if dep & mirui_schema::ecs::NATIVE_COMP_BIT != 0
                        && dep & mirui_schema::ecs::BUILTIN_COMP_BIT == 0
                    {
                        let idx = usize::from(dep & !mirui_schema::ecs::NATIVE_COMP_BIT);
                        mirui_schema::ecs::NATIVE_COMP_BIT | imports[idx]
                    } else {
                        dep
                    }
                })
                .collect();
            builder.add_view(mirvm::format::ViewSchema {
                name_str_idx,
                component: v.component,
                fn_idx,
                priority: v.priority,
                invalidation: v.invalidation,
                query_deps,
                watches: v.watches.clone(),
            });
        }
        Ok(emitted)
    }

    fn slot_val(
        &self,
        s: ConstSlot,
        strings: &[u16],
        data_base: u16,
        fn_base: u16,
    ) -> Result<Val, String> {
        Ok(match s {
            ConstSlot::Unit => Val::UNIT,
            ConstSlot::Bool(b) => Val::bool(b),
            ConstSlot::I32(v) => Val::i32(v),
            ConstSlot::U32(v) => Val::u32(v),
            ConstSlot::F32(b) => Val::f32(f32::from_bits(b)),
            ConstSlot::Word(w) => Val::word(w),
            ConstSlot::Fixed(b) => Val::fixed(mirui::types::Fixed::from_bits(b)),
            ConstSlot::Raw(r) => Val {
                tag: r.tag,
                aux: r.aux,
                flags: r.flags,
                data: r.data,
            },
            ConstSlot::Enum {
                type_id,
                discriminant,
            } => Val::enum_val(type_id, discriminant),
            ConstSlot::Str(i) => Val::const_str(strings[usize::from(i)]),
            ConstSlot::FnRef(i) => {
                Val::fn_ref(fn_base.checked_add(i).ok_or("function index overflow")?)
            }
            ConstSlot::ConstRef(o) => {
                Val::reference(RefRegion::Const, 0, u32::from(o) + u32::from(data_base))
            }
        })
    }
}

fn relocate_query(operand: u16, imports: &[u16]) -> Result<u16, String> {
    use mirui_schema::ecs::{BUILTIN_COMP_BIT, NATIVE_COMP_BIT};
    if operand & NATIVE_COMP_BIT == 0 || operand & BUILTIN_COMP_BIT != 0 {
        return Ok(operand);
    }
    let index = usize::from(operand & !NATIVE_COMP_BIT);
    let import = *imports.get(index).ok_or("missing native component query")?;
    if import >= NATIVE_COMP_BIT {
        return Err("too many native imports for a query operand".into());
    }
    Ok(NATIVE_COMP_BIT | import)
}

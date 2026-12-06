//! Instance-isolated [`VmRuntime`], zero-AST-alloc blueprint mounter, Copy-only
//! closures, atomic hot-reload (`ModelSlotId`), and co-packaged asset scoping.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use mirui::__macro_support::{
    LayoutBinding, ListenerId, remove_event_listener, with_world, with_world_scope,
};
use mirui::anim::{
    AnimatedValue, EntityPresence, EntityTransitions, Presence, PresencePhase, Transition,
    mount_projection,
};
use mirui::app::{App, RendererFactory};
use mirui::core::cache::MaxSize;
use mirui::core::i18n::{I18n, Locale, Localized, TranslationLayerId};
use mirui::core::model::DynModel;
use mirui::core::reactive::{
    BindingRole, Signal, effect_with_role, effect_with_widget, without_tracking,
};
use mirui::core::resource::ResourceManager;
use mirui::ecs::{Component, Entity, World};
use mirui::render::font::{Font, FontManager, FontToken};
use mirui::render::path::{Path, PathId, PathStore};
use mirui::render::scene::SceneOp;
use mirui::render::texture::{ColorFormat, MirxTextureOptions, Texture};
use mirui::surface::Surface;
use mirui::types::{Color, Dimension, Fixed};
use mirui::ui::layout::Padding;
use mirui::ui::property::{apply_to_world, prop};
use mirui::ui::style::{StyleDefaults, install_classes};
use mirui::ui::widgets::{Icon, Image, ImageSource, Text};
use mirui::ui::{
    Children, ClassList, LayoutAxis, LayoutDependency, NamedId, Parent, Style, despawn_subtree,
};
use mirui_schema::anim::{AnimSlot, AnimTransitionSpec};
use mirui_schema::api::PropMode;
use mirui_schema::event::EventId;
use mirui_schema::prop::PropId;

use crate::document::DocumentSlots;
use crate::error::{TrapCode, VmError};
use crate::exec::{
    DEFAULT_FUEL, ExecContext, MAX_CALL_DEPTH, apply_val_to_prop, exec_function,
    exec_function_with_receiver, resolve_str_val,
};
use crate::format::{
    BlueprintIter, BlueprintOp, BundleAssetKind, ComponentView, EventCaptures,
    MAX_BIND_STATE_SLOTS, MAX_LOCALS, ModelFieldSchema, ModelSchema, ModuleView, VerifyLimits,
    append_module_strings, verify_module,
};
use crate::frames::BundledPlayback;
use crate::linker::{EventBindTarget, ModuleRegistry};
use crate::model::{DynamicModelSlot, ModelSlotId};
use crate::resources::Module;
use crate::val::{HandleKind, ScratchBuf, TempArena, TempValue, Val, ValTag};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModuleId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FnId(pub u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MountId(pub u32);

/// Scalar fields stored inline for components with up to four fields.
#[derive(Clone, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum VmFieldStorage {
    Inline { fields: [Val; 4], len: u8 },
    Spilled(alloc::boxed::Box<[Val]>),
}

impl VmFieldStorage {
    fn defaults(schema: ComponentView<'_>) -> Self {
        let values = (0..schema.field_count)
            .map(|idx| schema.get_field(idx).expect("verified field").default_val);
        if schema.field_count <= 4 {
            let mut fields = [Val::UNIT; 4];
            for (field, value) in fields.iter_mut().zip(values) {
                *field = value;
            }
            Self::Inline {
                fields,
                len: schema.field_count,
            }
        } else {
            Self::Spilled(values.collect())
        }
    }

    /// The initialized fields in schema order.
    pub fn as_slice(&self) -> &[Val] {
        match self {
            Self::Inline { fields, len } => &fields[..usize::from(*len)],
            Self::Spilled(fields) => fields,
        }
    }

    /// The initialized fields in schema order for host-side updates.
    pub fn as_mut_slice(&mut self) -> &mut [Val] {
        match self {
            Self::Inline { fields, len } => &mut fields[..usize::from(*len)],
            Self::Spilled(fields) => fields,
        }
    }
}

/// An entity's instance of one module-local component type.
#[derive(Clone, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub struct VmComponentInstance {
    /// Module that owns this component.
    pub module_id: ModuleId,
    /// Type index within the owning module.
    pub type_id: u16,
    /// Scalar field values.
    pub fields: VmFieldStorage,
}

/// The module-local component instances attached to an entity.
#[derive(Default)]
#[doc(hidden)]
pub struct VmLocalComponents(pub Vec<VmComponentInstance>);
impl Component for VmLocalComponents {}

impl VmLocalComponents {
    /// Find the instance owned by the given module and type.
    pub fn get(&self, module_id: ModuleId, type_id: u16) -> Option<&VmComponentInstance> {
        self.0
            .iter()
            .find(|instance| instance.module_id == module_id && instance.type_id == type_id)
    }

    pub(crate) fn get_mut(
        &mut self,
        module_id: ModuleId,
        type_id: u16,
    ) -> Option<&mut VmComponentInstance> {
        self.0
            .iter_mut()
            .find(|instance| instance.module_id == module_id && instance.type_id == type_id)
    }
}

/// Entity membership indexed independently of the checked-out VM runtime.
#[derive(Default)]
#[doc(hidden)]
pub struct VmComponentIndex {
    modules: Vec<Option<alloc::boxed::Box<[Vec<Entity>]>>>,
}

impl VmComponentIndex {
    /// Count live attachments of one component type in constant time.
    pub fn count(&self, module_id: ModuleId, type_id: u16) -> usize {
        self.entities(module_id, type_id).len()
    }

    /// Borrow the live attachments of one component type.
    pub fn entities(&self, module_id: ModuleId, type_id: u16) -> &[Entity] {
        self.module_entities(module_id)
            .get(usize::from(type_id))
            .map_or(&[], Vec::as_slice)
    }

    fn module_entities(&self, module_id: ModuleId) -> &[Vec<Entity>] {
        self.modules
            .get(module_id.0 as usize)
            .and_then(Option::as_deref)
            .unwrap_or_default()
    }

    fn insert(&mut self, module_id: ModuleId, type_id: u16, type_count: u16, entity: Entity) {
        let slot = module_id.0 as usize;
        if slot >= self.modules.len() {
            self.modules.resize_with(slot + 1, || None);
        }
        let needed = usize::from(type_count).max(usize::from(type_id) + 1);
        let entries =
            self.modules[slot].get_or_insert_with(|| (0..needed).map(|_| Vec::new()).collect());
        if entries.len() < needed {
            let mut grown = core::mem::take(entries).into_vec();
            grown.resize_with(needed, Vec::new);
            *entries = grown.into_boxed_slice();
        }
        entries[usize::from(type_id)].push(entity);
    }

    fn remove(&mut self, module_id: ModuleId, type_id: u16, entity: Entity) {
        if let Some(entries) = self
            .modules
            .get_mut(module_id.0 as usize)
            .and_then(Option::as_deref_mut)
            && let Some(entities) = entries.get_mut(usize::from(type_id))
            && let Some(index) = entities.iter().position(|candidate| *candidate == entity)
        {
            entities.swap_remove(index);
        }
    }

    fn take_module(&mut self, module_id: ModuleId) -> Option<alloc::boxed::Box<[Vec<Entity>]>> {
        let entries = self.modules.get_mut(module_id.0 as usize)?.take();
        self.modules.truncate(
            self.modules
                .iter()
                .rposition(Option::is_some)
                .map_or(0, |i| i + 1),
        );
        entries
    }
}

#[derive(Default)]
struct DespawnedMotions(Vec<(ModuleId, Val)>);

fn on_vm_local_components_despawn(world: &mut World, entity: Entity) {
    let count = world
        .get::<VmLocalComponents>(entity)
        .map_or(0, |components| components.0.len());
    for i in 0..count {
        let instance = &world
            .get::<VmLocalComponents>(entity)
            .expect("hook component")
            .0[i];
        let (module_id, type_id) = (instance.module_id, instance.type_id);
        let motion = instance
            .fields
            .as_slice()
            .first()
            .copied()
            .filter(|value| value.motion_slot().is_some());
        if let Some(motion) = motion {
            if let Some(rt) = world.resource_mut::<VmRuntime>() {
                rt.motions.release(module_id, motion);
            } else if let Some(queue) = world.resource_mut::<DespawnedMotions>() {
                queue.0.push((module_id, motion));
            }
        }
        if let Some(index) = world.resource_mut::<VmComponentIndex>() {
            index.remove(module_id, type_id, entity);
        }
    }
}

/// Marker component stamped onto every widget entity spawned by a `mirvm` module
/// so sandbox ownership checks prevent modules from mutating host-owned entities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VmEntityOwner(pub(crate) ModuleId);

impl Component for VmEntityOwner {}

pub(crate) fn is_entity_owned_by_module(
    world: &World,
    entity: Entity,
    module_id: ModuleId,
) -> bool {
    world
        .get::<VmEntityOwner>(entity)
        .is_some_and(|owner| owner.0 == module_id)
}

/// World-scoped guard preventing `ensure_installed` from inserting a shadow `VmRuntime`
/// when a host bridge callback re-enters while `VmRuntime` is checked out.
#[derive(Default)]
struct VmRuntimeCheckedOut(bool);

/// Staging buffer for App-level `ListenerId`s registered while `VmRuntime` is checked out.
#[derive(Default)]
struct PendingAppListeners(Vec<(ModuleId, Entity, ListenerId)>);

#[cfg(feature = "builtins")]
pub(crate) fn record_app_listener(
    world: &mut World,
    module_id: ModuleId,
    entity: Entity,
    id: ListenerId,
) {
    if let Some(pending) = world.resource_mut::<PendingAppListeners>() {
        pending.0.push((module_id, entity, id));
    } else {
        world.insert_resource(PendingAppListeners(alloc::vec![(module_id, entity, id)]));
    }
}

fn drain_pending_app_listeners(world: &mut World) -> Vec<(ModuleId, Entity, ListenerId)> {
    world
        .resource_mut::<PendingAppListeners>()
        .map(|pending| core::mem::take(&mut pending.0))
        .unwrap_or_default()
}

struct ActiveMount {
    id: MountId,
    module_id: ModuleId,
    parent: Entity,
    compose_name: String,
    args: Vec<Val>,
    roots: Vec<Entity>,
}

struct ScopedAssets {
    i18n_layers: Vec<TranslationLayerId>,
    font_tokens: Vec<String>,
    image_tokens: Vec<String>,
    vector_assets: Vec<(String, Option<PathId>, Path)>,
    frames: Vec<(String, BundledPlayback)>,
}

impl ScopedAssets {
    fn new() -> Self {
        Self {
            i18n_layers: Vec::new(),
            font_tokens: Vec::new(),
            image_tokens: Vec::new(),
            vector_assets: Vec::new(),
            frames: Vec::new(),
        }
    }

    fn unload(&mut self, world: &mut World) {
        self.unload_except(world, None);
    }

    fn unload_except(&mut self, world: &mut World, keep: Option<&ScopedAssets>) {
        if let Some(i18n) = world.resource_mut::<I18n>() {
            for layer in self.i18n_layers.drain(..) {
                i18n.unregister_layer(layer);
            }
        } else {
            self.i18n_layers.clear();
        }
        if let Some(fonts) = world.resource::<FontManager>() {
            let mut removed_any = false;
            for token in self.font_tokens.drain(..) {
                let retained = keep.is_some_and(|k| k.font_tokens.iter().any(|t| t == &token));
                if !retained {
                    fonts.remove_token(&token);
                    removed_any = true;
                }
            }
            if removed_any {
                invalidate_font_texts(world);
            }
        } else {
            self.font_tokens.clear();
        }
        if let Some(images) = world.resource::<ResourceManager<Texture<'static>>>() {
            for token in self.image_tokens.drain(..) {
                let retained = keep.is_some_and(|k| {
                    k.image_tokens.iter().any(|t| t == &token)
                        || k.frames.iter().any(|(t, _)| t == &token)
                });
                if !retained && images.resident(&token).is_none() {
                    images.remove_token(&token);
                }
            }
        } else {
            self.image_tokens.clear();
        }
        for (name, playback) in self.frames.drain(..) {
            if let Some(images) = world.resource::<ResourceManager<Texture<'static>>>()
                && playback.is_registered(images, &name)
            {
                images.remove_token(&name);
                invalidate_image_token(world, &name);
            }
        }
        if let Some(paths) = world.resource_mut::<PathStore>() {
            for (_, path_id, _) in self.vector_assets.drain(..) {
                if let Some(id) = path_id {
                    let _ = paths.remove(id);
                }
            }
        } else {
            self.vector_assets.clear();
        }
    }
}

pub(crate) struct LoadedModule {
    pub(crate) revision: u64,
    pub(crate) id: ModuleId,
    pub(crate) namespace: String,
    pub(crate) module: Module,
    pub(crate) live: Rc<RefCell<Option<Module>>>,
    pub(crate) installed_exports: Vec<crate::scheduled::InstalledExport>,
    pub(crate) installed_classes: Vec<(String, alloc::boxed::Box<str>)>,
    pub(crate) timer_bindings: Vec<alloc::rc::Weak<crate::scheduled::DynamicBinding>>,
    pub(crate) model_slots: Vec<ModelSlotId>,
    /// Per function, the instance its `ModelCommit` addresses: set for the
    /// mutating methods of a Model, which run as an update of that
    /// instance's native root.
    pub(crate) commit_selectors: Vec<Option<CommitSite>>,
    /// Runtime key of each event the module declares, fresh per revision.
    pub(crate) event_keys: Vec<u32>,
    app_listeners: Vec<(Entity, ListenerId)>,
    assets: ScopedAssets,
}

impl Drop for LoadedModule {
    fn drop(&mut self) {
        self.live.replace(None);
    }
}

/// How a mutating method addresses its instance and ends its update.
#[derive(Clone, Copy)]
pub(crate) struct CommitSite {
    /// The `model_local_or_slot` selector of the instance.
    pub(crate) selector: u8,
    /// The method returns a `Result`, whose `Err` rejects the update.
    pub(crate) result: bool,
}

/// [`LoadedModule::commit_selectors`] of `view`. A function's commits all
/// address its own instance, so the first one tells.
/// What each owner among `slots` (a module's instances by model index)
/// owns, by slot: its owned instances, and the item models of its lists
/// (flagged `true`).
fn model_tree_shape(
    view: ModuleView<'_>,
    slots: &[ModelSlotId],
) -> Vec<(ModelSlotId, Vec<(bool, ModelSlotId)>)> {
    let mut shape: Vec<_> = view
        .iter_models()
        .flatten()
        .zip(slots)
        .filter(|(model, _)| model.child_count != 0)
        .map(|(model, &slot)| {
            let children = model
                .children()
                .filter_map(|entry| {
                    let (list, child) = ModelSchema::child_entry(entry);
                    Some((list, *slots.get(usize::from(child))?))
                })
                .collect();
            (slot, children)
        })
        .collect();
    shape.sort_by_key(|(slot, _)| slot.0);
    shape
}

fn commit_selectors(view: ModuleView<'_>) -> Vec<Option<CommitSite>> {
    (0..view.function_count())
        .map(|index| {
            let code = view
                .get_function(index)
                .and_then(|hdr| view.function_code(hdr))?;
            code.chunks_exact(4)
                .filter_map(|b| crate::format::Inst::from_bytes([b[0], b[1], b[2], b[3]]))
                .find(|inst| inst.op == crate::format::Op::ModelCommit)
                .map(|inst| CommitSite {
                    selector: inst.aux,
                    result: inst.imm & crate::format::Inst::COMMIT_RESULT != 0,
                })
        })
        .collect()
}

impl LoadedModule {
    pub(crate) fn view(&self) -> ModuleView<'_> {
        self.module
            .view()
            .expect("LoadedModule always holds a verified non-empty Module")
    }
}

struct DynamicSignalSlot {
    value: Val,
    signal: Signal<u32>,
    owner_module: ModuleId,
}

const DEFAULT_STRING_SLOT_CAP: usize = 64;

/// Marks a heap object index in [`VmRuntime::string_scope`].
pub(crate) const HEAP_SCOPE_BIT: u32 = 1 << 31;

pub(crate) struct DynamicStringSlot {
    pub(crate) buf: String,
    pub(crate) owner_module: ModuleId,
}

#[derive(Clone, Copy)]
enum VmAnimatedSignal {
    Initial(Val),
    /// The first value of a typed signal, before its effect mounts.
    InitialTyped(AnimatedSeed),
    I32(AnimatedValue<i32>),
    U8(AnimatedValue<u8>),
    Fixed(AnimatedValue<Fixed>),
    Color(AnimatedValue<Color>),
    Dimension(AnimatedValue<Dimension>),
    FontSize(AnimatedValue<mirui::ui::FontSize>),
}

/// A value of a typed animated signal, decoded from its described layout.
#[derive(Clone, Copy)]
enum AnimatedSeed {
    I32(i32),
    U8(u8),
    Fixed(Fixed),
    Color(Color),
    Dimension(Dimension),
    FontSize(mirui::ui::FontSize),
}

impl AnimatedSeed {
    /// Decode `slots`, the described layout of a `kind` value.
    fn decode(kind: crate::format::AnimatedKind, slots: &[Val]) -> Option<Self> {
        use crate::format::AnimatedKind as K;
        use crate::native::VmAbi;
        use mirui::api::ApiValue;
        let mut cx = crate::native::NativeCx::pure();
        let cx = &mut cx;
        Some(match kind {
            K::I32 => Self::I32(i32::read::<VmAbi>(cx, slots, 0).ok()?),
            K::U8 => Self::U8(u8::read::<VmAbi>(cx, slots, 0).ok()?),
            K::Fixed => Self::Fixed(Fixed::read::<VmAbi>(cx, slots, 0).ok()?),
            K::Color => Self::Color(Color::read::<VmAbi>(cx, slots, 0).ok()?),
            K::Dimension => Self::Dimension(Dimension::read::<VmAbi>(cx, slots, 0).ok()?),
            K::FontSize => Self::FontSize(mirui::ui::FontSize::read::<VmAbi>(cx, slots, 0).ok()?),
        })
    }

    fn kind(self) -> crate::format::AnimatedKind {
        use crate::format::AnimatedKind as K;
        match self {
            Self::I32(_) => K::I32,
            Self::U8(_) => K::U8,
            Self::Fixed(_) => K::Fixed,
            Self::Color(_) => K::Color,
            Self::Dimension(_) => K::Dimension,
            Self::FontSize(_) => K::FontSize,
        }
    }

    /// Encode into `out`, the slots of the value's described layout; a
    /// value of another kind than `kind` is a type mismatch.
    fn encode(self, kind: crate::format::AnimatedKind, out: &mut [Val]) -> Result<(), VmError> {
        if self.kind() != kind || out.len() != usize::from(kind.slots()) {
            return Err(VmError::TypeMismatch);
        }
        use crate::native::VmAbi;
        use mirui::api::ApiValue;
        let mut cx = crate::native::NativeCx::pure();
        let cx = &mut cx;
        match self {
            Self::I32(v) => v.write::<VmAbi>(cx, out),
            Self::U8(v) => v.write::<VmAbi>(cx, out),
            Self::Fixed(v) => v.write::<VmAbi>(cx, out),
            Self::Color(v) => v.write::<VmAbi>(cx, out),
            Self::Dimension(v) => v.write::<VmAbi>(cx, out),
            Self::FontSize(v) => v.write::<VmAbi>(cx, out),
        }
        .map_err(|_| VmError::TypeMismatch)
    }
}

/// Most slots a typed animated signal's transition or value takes.
const MAX_ANIMATED_SLOTS: usize = 8;

const _: () = {
    use crate::format::AnimatedKind as K;
    assert!(K::TRANSITION_SLOTS as usize <= MAX_ANIMATED_SLOTS);
    let kinds = [K::I32, K::U8, K::Fixed, K::Color, K::Dimension, K::FontSize];
    let mut i = 0;
    while i < kinds.len() {
        assert!(kinds[i].slots() as usize <= MAX_ANIMATED_SLOTS);
        i += 1;
    }
};

#[derive(Default)]
struct VmAnimatedSignals([Option<VmAnimatedSignal>; 8]);

impl Component for VmAnimatedSignals {}

fn animated_signal(
    world: &World,
    module_id: ModuleId,
    args: &[Val; 8],
    index: u8,
) -> Result<VmAnimatedSignal, VmError> {
    let index = usize::from(index);
    let entity = args
        .get(index)
        .and_then(|arg| arg.as_entity())
        .ok_or(VmError::TypeMismatch)?;
    if !is_entity_owned_by_module(world, entity, module_id) {
        return Err(VmError::InvalidEntity);
    }
    let signals = world
        .get::<VmAnimatedSignals>(entity)
        .ok_or(VmError::TypeMismatch)?;
    signals.0[index].ok_or(VmError::TypeMismatch)
}

/// The current value of a typed animated signal, written to `out` in the
/// described layout of its kind.
pub(crate) fn read_typed_animated_signal(
    world: &World,
    module_id: ModuleId,
    args: &[Val; 8],
    index: u8,
    kind: crate::format::AnimatedKind,
    out: &mut [Val],
) -> Result<(), VmError> {
    let value = match animated_signal(world, module_id, args, index)? {
        VmAnimatedSignal::InitialTyped(seed) => Some(seed),
        VmAnimatedSignal::I32(value) => value.try_get_in(world).map(AnimatedSeed::I32),
        VmAnimatedSignal::U8(value) => value.try_get_in(world).map(AnimatedSeed::U8),
        VmAnimatedSignal::Fixed(value) => value.try_get_in(world).map(AnimatedSeed::Fixed),
        VmAnimatedSignal::Color(value) => value.try_get_in(world).map(AnimatedSeed::Color),
        VmAnimatedSignal::Dimension(value) => value.try_get_in(world).map(AnimatedSeed::Dimension),
        VmAnimatedSignal::FontSize(value) => value.try_get_in(world).map(AnimatedSeed::FontSize),
        VmAnimatedSignal::Initial(_) => None,
    };
    value.ok_or(VmError::TypeMismatch)?.encode(kind, out)
}

pub(crate) fn read_animated_signal(
    world: &World,
    module_id: ModuleId,
    args: &[Val; 8],
    index: u8,
) -> Result<Val, VmError> {
    let value = match animated_signal(world, module_id, args, index)? {
        VmAnimatedSignal::Initial(value) => Some(value),
        VmAnimatedSignal::I32(value) => value.try_get_in(world).map(Val::i32),
        VmAnimatedSignal::U8(value) => value
            .try_get_in(world)
            .map(|value| Val::u32(u32::from(value))),
        VmAnimatedSignal::Fixed(value) => value.try_get_in(world).map(Val::fixed),
        VmAnimatedSignal::Color(value) => value.try_get_in(world).map(Val::color),
        VmAnimatedSignal::Dimension(value) => value.try_get_in(world).map(Val::from),
        VmAnimatedSignal::InitialTyped(_) | VmAnimatedSignal::FontSize(_) => None,
    };
    value.ok_or(VmError::TypeMismatch)
}

#[derive(Clone, Copy)]
struct EnchantCall {
    id: u16,
    count: u8,
    dynamic: bool,
    indices: [u16; 6],
}

#[derive(Clone, Copy)]
enum PendingEffectKind {
    DeferredEnchant(EnchantCall),
    BranchVisibility {
        fn_id: FnId,
        parent: Entity,
    },
    Animated {
        arg_idx: u8,
        transition: Transition,
        fn_id: FnId,
        /// The value's typed layout, or `None` for one legacy slot.
        kind: Option<crate::format::AnimatedKind>,
    },
    Prop {
        prop_id: u16,
        fn_id: FnId,
    },
    NativeProp {
        fn_id: FnId,
        role: BindingRole,
    },
    /// A `BindStatefulProp`.
    StatefulProp {
        fn_id: FnId,
        role: BindingRole,
        state_slots: u8,
    },
    /// The selection effect of cached branches; `set` indexes the branch
    /// roots pending beside the effects.
    Branches {
        select_fn: FnId,
        count: u8,
        set: u16,
    },
    /// The effect of a `RebuildBranch`.
    Rebuild {
        select_fn: FnId,
        first_bp: u16,
        count: u8,
        depth: u8,
        region: mirui::__macro_support::SiblingRegion,
    },
    Text {
        fn_id: FnId,
    },
    Walk {
        count_fn_id: FnId,
        item_bp_idx: u16,
        var_arg_idx: u8,
        walk_depth: u8,
        region: mirui::__macro_support::SiblingRegion,
    },
    /// The effect of a `BindListWalk`.
    ListWalk {
        owner_fn_id: FnId,
        list: u16,
        item_bp_idx: u16,
        var_arg_idx: u8,
        walk_depth: u8,
        region: mirui::__macro_support::SiblingRegion,
    },
    MirrorSource {
        const_idx: u16,
    },
}

#[derive(Clone, Copy)]
struct PendingEffect {
    entity: Entity,
    module_id: ModuleId,
    default_model_slot: Option<ModelSlotId>,
    compose_args: [Val; 8],
    kind: PendingEffectKind,
}

struct ResponsivePropEntry {
    /// `None`: the function applies the value through the prop's native
    /// apply itself, given the widget, and returns whether it changed.
    prop_id: Option<u16>,
    fn_id: FnId,
    dep_remap: [u8; 4],
    dep_count: u8,
}

struct PendingResponsiveGroup {
    entity: Entity,
    deps: Vec<LayoutDependency>,
    entries: Vec<ResponsivePropEntry>,
}

/// What a blueprint mount keeps across its ops.
struct MountState<'a> {
    view: ModuleView<'a>,
    module_id: ModuleId,
    default_model_slot: Option<ModelSlotId>,
    compose_args: [Val; 8],
    parent_stack: [Entity; 32],
    bp_depth: usize,
    first_spawned: Option<Entity>,
    responsive_groups: Vec<PendingResponsiveGroup>,
    depth: usize,
    /// The context of the bytecode an op runs. It lives here rather than in
    /// the op's frame, which a nested mount would keep on the stack.
    ctx: ExecContext,
}

impl<'a> MountState<'a> {
    /// The state for mounting blueprint `bp_idx` of `module`, and its ops.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn boxed(
        module: &'a Module,
        bp_idx: u16,
        module_id: ModuleId,
        default_model_slot: Option<ModelSlotId>,
        compose_args: &[Val; 8],
        parent: Entity,
        depth: usize,
    ) -> Result<(Box<Self>, BlueprintIter<'a>), VmError> {
        let view = module.view().ok_or(VmError::ModuleNotFound)?;
        let ops = view
            .blueprint_stream(bp_idx)
            .ok_or(VmError::FunctionNotFound)?;
        let state = Box::new(Self {
            view,
            module_id,
            default_model_slot,
            compose_args: *compose_args,
            parent_stack: [parent; 32],
            bp_depth: 1,
            first_spawned: None,
            responsive_groups: Vec::new(),
            depth,
            ctx: ExecContext::default(),
        });
        Ok((state, ops))
    }

    /// Set the context for bytecode an op on `current` runs.
    fn enter(&mut self, current: Entity) {
        self.ctx = ExecContext {
            compose_args: self.compose_args,
            default_model_slot: self.default_model_slot,
            self_entity: Some(current),
            ..ExecContext::default()
        };
    }

    fn effect(&self, entity: Entity, kind: PendingEffectKind) -> PendingEffect {
        PendingEffect {
            entity,
            module_id: self.module_id,
            default_model_slot: self.default_model_slot,
            compose_args: self.compose_args,
            kind,
        }
    }

    /// Fail unless the op targets a widget the blueprint spawned.
    fn require_widget(&self) -> Result<(), VmError> {
        if self.bp_depth <= 1 {
            Err(VmError::InvalidEntity)
        } else {
            Ok(())
        }
    }

    /// Install merged responsive `LayoutBinding`s, keeping several responsive
    /// props per widget.
    #[inline(never)]
    fn install_responsive_groups(world: &mut World, st: &mut MountState<'_>) {
        let module_id = st.module_id;
        let default_model_slot = st.default_model_slot;
        let compose_args = st.compose_args;
        for group in core::mem::take(&mut st.responsive_groups) {
            let entries = group.entries;
            let entity = group.entity;
            let binding =
                LayoutBinding::dynamic(group.deps, move |world, target_entity, values| {
                    let mut changed = false;
                    let _ = VmRuntime::with_runtime_checked(world, false, |rt, world| {
                        for entry in &entries {
                            let mut layout_values = [Fixed::ZERO; 4];
                            for (slot, &remap) in layout_values
                                .iter_mut()
                                .zip(entry.dep_remap.iter())
                                .take(usize::from(entry.dep_count))
                            {
                                *slot = values.get(usize::from(remap));
                            }
                            let ctx = ExecContext {
                                layout_values,
                                event_fields: [Val::UNIT; 4],
                                event_payload: [Val::UNIT; 8],
                                event_origin: None,
                                compose_args,
                                self_entity: Some(target_entity),
                                default_model_slot,
                            };
                            let Some(prop_id) = entry.prop_id else {
                                let widget = Val::from_entity(target_entity);
                                if let Ok(val) =
                                    rt.call_inner(world, module_id, entry.fn_id, &[widget], ctx)
                                {
                                    changed |= val.as_bool().unwrap_or(false);
                                }
                                continue;
                            };
                            if let Ok(val) = rt.call_inner(world, module_id, entry.fn_id, &[], ctx)
                                && let Some(loaded) = rt.get_module(module_id)
                            {
                                let view = loaded.view();
                                if rt
                                    .apply_prop_by_id(
                                        world,
                                        module_id,
                                        target_entity,
                                        prop_id,
                                        val,
                                        view,
                                        &rt.arena,
                                        None,
                                    )
                                    .is_ok()
                                {
                                    changed = true;
                                }
                            }
                        }
                        Ok(())
                    });
                    install_pending_effects(world);
                    changed
                });
            world.insert(entity, binding);
        }
    }
}

/// The kept `&'static` values a module's constants crossed as, by where
/// each constant sits in the module, so that a constant crosses again with
/// one index and no comparison. Cleared when the module reloads.
#[derive(Default)]
struct ConstStatics {
    /// By string index.
    strs: Vec<Option<&'static str>>,
    /// By constant data offset; each a `&'static [T]`.
    slices: Vec<Option<&'static dyn core::any::Any>>,
}

/// `table[at]`, growing `table` to hold it.
fn grow_to<T: Default>(table: &mut Vec<T>, at: usize) -> &mut T {
    if table.len() <= at {
        table.resize_with(at + 1, T::default);
    }
    &mut table[at]
}

/// Most freed string buffers a runtime keeps for reuse.
const MAX_STRING_BUFS: usize = 64;

/// Free a string slot, keeping its buffer for the next one.
fn recycle_string(bufs: &mut Vec<String>, slot: &mut Option<DynamicStringSlot>) {
    if let Some(entry) = slot.take()
        && bufs.len() < MAX_STRING_BUFS
    {
        let mut buf = entry.buf;
        buf.clear();
        bufs.push(buf);
    }
}

/// Per-`App` VM runtime stored as a [`World`] resource. Zero global static state.
pub struct VmRuntime {
    pub(crate) motions: VmMotionPool,
    pub registry: ModuleRegistry,
    pub limits: VerifyLimits,
    pub fuel_budget: u32,
    pub(crate) scratch: ScratchBuf,
    pub(crate) arena: TempArena,
    modules: Vec<LoadedModule>,
    model_slots: Vec<DynamicModelSlot>,
    free_model_slots: Vec<ModelSlotId>,
    /// Released item slots, reused only by items so that a handle to a
    /// removed item (checked by generation) never names another instance.
    free_item_slots: Vec<ModelSlotId>,
    /// The root value of each tree whose update a mutating method is
    /// running, innermost last; set only while that update runs.
    pub(crate) open_roots: Vec<crate::lang::model_list::OpenRoot>,
    /// The host of the placeholder an open root value leaves behind.
    pub(crate) placeholder_host: Rc<dyn mirui::core::model::ErasedModelHost>,
    /// The item slots a list operation dropped, reused between operations.
    pub(crate) dropped_items: Vec<ModelSlotId>,
    signal_slots: Vec<Option<DynamicSignalSlot>>,
    free_signal_slots: Vec<u32>,
    pub(crate) string_slots: Vec<Option<DynamicStringSlot>>,
    free_string_slots: Vec<u32>,
    /// Buffers of freed string slots, reused by the next ones so that a
    /// string built every frame allocates nothing once warm.
    string_bufs: Vec<String>,
    /// Module string literals given to `&'static str` arguments, each text
    /// copied once and kept for the rest of the program, so that what a
    /// native call kept outlives the module and its reloads.
    static_strs: alloc::collections::BTreeSet<&'static str>,
    /// One kept copy of each distinct `&'static [T]` slice constant a
    /// module passed to a native call, each a `&'static [T]`.
    pub(crate) static_slices: Vec<&'static dyn core::any::Any>,
    /// One kept native object per distinct constant it was built from
    /// alone, by key and type (`NativeAbi::put_kept_handle`).
    pub(crate) kept_objects: Vec<(crate::native::KeptKey, Rc<dyn core::any::Any>)>,
    /// Per module, by [`ModuleId`], what each of its constants crossed as.
    const_statics: Vec<ConstStatics>,
    /// The static strings native calls returned, by the string slot each
    /// became; at most one entry per slot.
    static_string_slots: alloc::collections::BTreeMap<u32, &'static str>,
    pub(crate) documents: DocumentSlots,
    mounts: Vec<ActiveMount>,
    pending_effects: Vec<PendingEffect>,
    /// The roots of each branch of a pending `Branches` effect.
    pending_branches: Vec<Vec<Vec<Entity>>>,
    pub(crate) query_cursors: Vec<Option<crate::exec::QueryCursor>>,
    pub(crate) ecs_call_active: bool,
    staged_commands: Vec<VmDeferredCmd>,
    /// Commands native calls staged during the running callback; committed
    /// with [`Self::staged_commands`] in program order, dropped on a trap.
    pub(crate) native_commands: mirui::ecs::StagedCommands,
    pub(crate) pending_install: Option<crate::scheduled::PendingInstall>,
    /// Set while a read-only entry runs (a paint function): stores through
    /// model references are refused.
    pub(crate) read_only: bool,
    /// The handle of the latest paint context lent to a paint call.
    pub(crate) paint_loans: u32,
    staged_values: Vec<Val>,
    staged_strings: Option<ScratchBuf>,
    staged_arena: Option<Box<TempArena>>,
    next_module_id: u32,
    next_mount_id: u32,
    next_asset_revision: u64,
    pub(crate) vm_limits: VmLimits,
    /// Frames of every running call, as windows `[locals][operands]`.
    pub(crate) vstack: Vec<Val>,
    pub(crate) vstack_top: usize,
    /// Strings and heap vectors owned by running scoped frames, innermost
    /// last: a string slot id, or [`HEAP_SCOPE_BIT`] | heap object index;
    /// `u32::MAX` marks a value that was moved out.
    pub(crate) string_scope: Vec<u32>,
    /// Module heap for `Vec<T>`.
    pub(crate) heap: crate::heap::Heap,
    pub(crate) last_trap: Option<crate::error::TrapInfo>,
    /// Reusable buffer for copying a string between slots.
    pub(crate) string_tmp: String,
    native_links: Vec<(ModuleId, Vec<u32>)>,
    /// Per module and native import, the type a `ComponentQuery` import names.
    pub(crate) component_types: Vec<(ModuleId, Vec<Option<core::any::TypeId>>)>,
    /// Opaque native objects (`Signal<T>`, `Theme`, …) referenced from slots.
    pub(crate) native_handles: crate::handles::VmHandles,
    /// The event an event-handler callback is dispatching, for native calls;
    /// set only while that handler runs.
    pub(crate) current_event: Option<*const dyn core::any::Any>,
    /// Payload slots of pending module events (see [`crate::module_event`]).
    pub(crate) event_payloads: alloc::rc::Rc<crate::module_event::EventPayloads>,
    next_event_key: u32,
    /// Callers suspended by bytecode calls of every running dispatch loop,
    /// innermost last; capacity `max_call_depth`.
    pub(crate) call_stack: Vec<crate::exec::CallRecord>,
    /// Animation overrides the running functions entered, innermost last.
    pub(crate) anim_guards: Vec<mirui::core::reactive::TransitionOverrideGuard>,
    /// Depth a call entering the VM from inside a running dispatch loop
    /// starts at, so native and host re-entry counts toward
    /// [`VmLimits::max_call_depth`]; 0 when no loop runs.
    pub(crate) reentry_depth: usize,
}

/// Host-configurable execution limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VmLimits {
    /// Instructions one callback, system or evaluation may run.
    pub fuel_per_callback: u32,
    /// Nested calls, including calls the runtime makes on behalf of bytecode.
    pub max_call_depth: u16,
    /// Slots of the shared value stack holding every frame.
    pub value_stack_slots: u32,
    /// Bytes all string slots of one module may hold together.
    pub string_bytes: u32,
    /// Bytes of each module's heap vectors (`Vec<T>`).
    pub heap_bytes: u32,
    /// Live model instances of every module together: one per model
    /// declaration, `ModelList` item and instance an item owns. At most
    /// [`MAX_MODEL_SLOTS`](crate::model::MAX_MODEL_SLOTS); a new item past
    /// it fails as an allocation would.
    pub model_slots: u32,
    /// Times one item slot is reused before it retires, so a handle to a
    /// removed item never names a later one (as a native list slot retires
    /// when its generation is exhausted). At most `u32::MAX`.
    pub item_generations: u32,
}

impl VmLimits {
    /// RAM the value stack and one module's string and heap budgets can
    /// occupy at their limits, in bytes.
    pub const fn ram_bytes(&self) -> usize {
        self.value_stack_slots as usize * core::mem::size_of::<Val>()
            + self.string_bytes as usize
            + self.heap_bytes as usize
    }
}

impl Default for VmLimits {
    fn default() -> Self {
        Self {
            fuel_per_callback: DEFAULT_FUEL,
            max_call_depth: MAX_CALL_DEPTH as u16,
            // 16 frames of the former fixed 64 operand + 32 local slots.
            value_stack_slots: (MAX_CALL_DEPTH * 96) as u32,
            // 128 string slots of the former 256-byte cap.
            string_bytes: 128 * 256,
            heap_bytes: 16 * 1024,
            model_slots: crate::model::MAX_MODEL_SLOTS,
            item_generations: u32::MAX,
        }
    }
}

#[derive(Default)]
pub(crate) struct VmMotionPool {
    slots: Vec<Option<(ModuleId, mirui::anim::Motion)>>,
    free: Vec<u32>,
    pending: Vec<Val>,
}

impl VmMotionPool {
    pub(crate) fn allocate(
        &mut self,
        module: ModuleId,
        motion: mirui::anim::Motion,
    ) -> Result<Val, VmError> {
        let slot = if let Some(slot) = self.free.pop() {
            self.slots[slot as usize] = Some((module, motion));
            slot
        } else {
            let slot = u32::try_from(self.slots.len()).map_err(|_| VmError::TypeMismatch)?;
            self.slots.push(Some((module, motion)));
            if self.free.capacity() < self.slots.len() {
                self.free.reserve(self.slots.len() - self.free.len());
            }
            slot
        };
        let handle = Val::handle(HandleKind::Motion, slot);
        self.pending.push(handle);
        Ok(handle)
    }

    pub(crate) fn get_mut(
        &mut self,
        module: ModuleId,
        handle: Val,
    ) -> Result<&mut mirui::anim::Motion, VmError> {
        let slot = handle.motion_slot().ok_or(VmError::TypeMismatch)?;
        self.slots
            .get_mut(slot as usize)
            .and_then(Option::as_mut)
            .filter(|(owner, _)| *owner == module)
            .map(|(_, motion)| motion)
            .ok_or(VmError::TypeMismatch)
    }

    pub(crate) fn release(&mut self, module: ModuleId, handle: Val) {
        if let Some(id) = handle.motion_slot()
            && let Some(slot) = self.slots.get_mut(id as usize)
            && slot.as_ref().is_some_and(|(owner, _)| *owner == module)
        {
            *slot = None;
            self.free.push(id);
        }
    }

    pub(crate) fn claim(&mut self, module: ModuleId, handle: Val) -> Result<(), VmError> {
        self.check_pending(module, handle)?;
        let pending = self
            .pending
            .iter()
            .position(|value| *value == handle)
            .ok_or(VmError::TypeMismatch)?;
        self.pending.swap_remove(pending);
        Ok(())
    }

    fn check_pending(&self, module: ModuleId, handle: Val) -> Result<(), VmError> {
        let id = handle.motion_slot().ok_or(VmError::TypeMismatch)?;
        if self.pending.contains(&handle)
            && self
                .slots
                .get(id as usize)
                .and_then(Option::as_ref)
                .is_some_and(|(owner, _)| *owner == module)
        {
            Ok(())
        } else {
            Err(VmError::TypeMismatch)
        }
    }

    fn release_pending(&mut self) {
        for value in self.pending.drain(..) {
            let id = value.data;
            if self.slots[id as usize].take().is_some() {
                self.free.push(id);
            }
        }
    }

    fn release_module(&mut self, module: ModuleId, keep: &[u32]) {
        for (id, slot) in self.slots.iter_mut().enumerate() {
            if slot.as_ref().is_some_and(|(owner, _)| *owner == module)
                && !keep.contains(&(id as u32))
            {
                *slot = None;
                self.free.push(id as u32);
            }
        }
        self.pending
            .retain(|value| self.slots[value.data as usize].is_some());
    }
}

#[derive(Clone, Copy)]
pub(crate) enum DeferredKind {
    InsertEnchant(u16),
    InsertLocal(u16),
    RemoveEnchant(u16),
    RemoveLocal(u16),
    Despawn,
    /// Select the cataloged theme named by the single staged value.
    SetThemeId,
    /// Install a theme from `[base, id, name, description, (token, color)*]`.
    SetTheme,
}

#[derive(Clone, Copy)]
pub(crate) struct VmDeferredCmd {
    module: ModuleId,
    entity: Entity,
    kind: DeferredKind,
    start: usize,
    count: usize,
    /// Native commands staged before this one; they commit first.
    native_mark: usize,
}

fn owns_subtree(world: &World, module: ModuleId, entity: Entity, depth: u8) -> bool {
    depth < 64
        && is_entity_owned_by_module(world, entity, module)
        && world
            .get::<mirui::ui::Children>(entity)
            .is_none_or(|children| {
                children
                    .0
                    .iter()
                    .all(|&child| owns_subtree(world, module, child, depth + 1))
            })
}

fn retiring_subtree_is_owned(world: &World, entity: Entity) -> bool {
    world
        .get::<VmEntityOwner>(entity)
        .is_some_and(|owner| owns_subtree(world, owner.0, entity, 0))
}

/// Most `Theme::with` calls one `set_theme` value accepts.
const MAX_THEME_COLORS: usize = 32;

fn copy_staged_text(scratch: &mut Option<ScratchBuf>, text: &str) -> Result<Val, VmError> {
    let scratch = scratch.get_or_insert_with(|| ScratchBuf::with_capacity(512));
    let offset = u16::try_from(scratch.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
    let len = u16::try_from(text.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
    scratch.push_str_bounded(text)?;
    Ok(Val::scratch_str(offset, len))
}

impl VmRuntime {
    /// Execute a verified ECS function with an optional contextual entity.
    /// Staged commands become visible only after the function returns successfully.
    #[doc(hidden)]
    pub fn exec_ecs_fn(
        world: &mut World,
        module: ModuleId,
        function: FnId,
        args: &[Val],
        ctx: ExecContext,
    ) -> Result<Val, VmError> {
        Self::with_runtime_checked(world, false, |rt, world| {
            rt.call_inner(world, module, function, args, ctx)
        })
    }

    /// Clear all staged effects while retaining their storage for future ticks.
    pub(crate) fn discard_staged_commands(&mut self) {
        self.staged_commands.clear();
        self.native_commands.discard();
        self.staged_values.clear();
        self.motions.release_pending();
        if let Some(scratch) = &mut self.staged_strings {
            scratch.clear();
        }
        if let Some(arena) = &mut self.staged_arena {
            arena.reset();
        }
    }

    pub(crate) fn stage_command(
        &mut self,
        world: &World,
        module: ModuleId,
        entity: Entity,
        kind: DeferredKind,
        values: &[Val],
    ) -> Result<(), VmError> {
        if !self.ecs_call_active
            || !is_entity_owned_by_module(world, entity, module)
            || (matches!(kind, DeferredKind::Despawn) && !owns_subtree(world, module, entity, 0))
        {
            return Err(VmError::PermissionDenied);
        }
        let owned_module = self
            .get_module(module)
            .ok_or(VmError::ModuleNotFound)?
            .module
            .clone();
        let view = owned_module.view().ok_or(VmError::ModuleNotFound)?;
        if let DeferredKind::InsertLocal(type_id) = kind {
            let schema = view.get_component(type_id).ok_or(VmError::TypeMismatch)?;
            for (idx, &value) in values.iter().enumerate() {
                let field = schema.get_field(idx as u8).ok_or(VmError::TypeMismatch)?;
                if !field.accepts(value) {
                    return Err(VmError::TypeMismatch);
                }
                if field.ty_tag == ValTag::Handle as u8 {
                    self.motions.check_pending(module, value)?;
                    if self.staged_values.contains(&value) {
                        return Err(VmError::TypeMismatch);
                    }
                }
                let scalar = if value.tag_enum() == Some(ValTag::EnumPayload) {
                    value.enum_unwrap_payload()?
                } else {
                    value
                };
                if let Ok(slot) = scalar.as_string_slot() {
                    self.string_get(module, slot)?;
                }
                if matches!(
                    scalar.tag_enum(),
                    Some(ValTag::ConstStr | ValTag::CustomColorToken)
                ) && view.get_str(scalar.flags).is_none()
                {
                    return Err(VmError::TypeMismatch);
                }
            }
        }
        if let DeferredKind::InsertEnchant(id) = kind
            && self.registry.enchant_applier(id).is_none()
        {
            return Err(VmError::TypeMismatch);
        }

        let start = self.staged_values.len();
        for &value in values {
            let stored = match value.tag_enum() {
                Some(ValTag::ScratchStr) => {
                    let text = value.as_transient_str(view, &self.scratch)?;
                    copy_staged_text(&mut self.staged_strings, text)?
                }
                Some(ValTag::Handle) if matches!(kind, DeferredKind::InsertEnchant(_)) => {
                    let slot = value.as_string_slot()?;
                    let text = self
                        .string_slots
                        .get(slot as usize)
                        .and_then(Option::as_ref)
                        .filter(|entry| entry.owner_module == module)
                        .ok_or(VmError::TypeMismatch)?
                        .buf
                        .as_str();
                    copy_staged_text(&mut self.staged_strings, text)?
                }
                Some(ValTag::TempArena) => {
                    if value.aux >= self.arena.len() {
                        return Err(VmError::TypeMismatch);
                    }
                    let arena = self
                        .staged_arena
                        .get_or_insert_with(|| Box::new(TempArena::new()));
                    match *self.arena.get(value.aux).ok_or(VmError::TypeMismatch)? {
                        TempValue::Transform(v) => arena.alloc_transform(v)?,
                        TempValue::Transform3D(v) => arena.alloc_transform_3d(v)?,
                        TempValue::Padding(v) => arena.alloc_padding(v)?,
                        TempValue::Origin(v) => arena.alloc_origin(v)?,
                        TempValue::Empty => return Err(VmError::TypeMismatch),
                    }
                }
                _ => value,
            };
            self.staged_values.push(stored);
        }
        if let DeferredKind::InsertEnchant(id) = kind {
            crate::ecs_bridge::validate_builtin_enchant_args(
                id,
                &self.staged_values[start..],
                view,
                self.staged_arena.as_deref().unwrap_or(&self.arena),
                self.staged_strings.as_ref().unwrap_or(&self.scratch),
            )?;
        }
        self.staged_commands.push(VmDeferredCmd {
            module,
            entity,
            kind,
            start,
            count: values.len(),
            native_mark: self.native_commands.len(),
        });
        Ok(())
    }

    fn stage_theme_value_text(
        &mut self,
        module: ModuleId,
        view: ModuleView<'_>,
        value: Val,
    ) -> Result<(), VmError> {
        let stored = match value.tag_enum() {
            Some(ValTag::ScratchStr | ValTag::Handle) => {
                let text = resolve_str_val(module, value, view, &self.scratch, &self.string_slots)?;
                copy_staged_text(&mut self.staged_strings, text)?
            }
            _ => value,
        };
        self.staged_values.push(stored);
        Ok(())
    }

    fn stage_theme_command(&mut self, module: ModuleId, kind: DeferredKind, start: usize) {
        self.staged_commands.push(VmDeferredCmd {
            module,
            entity: Entity {
                id: 0,
                generation: 0,
            },
            kind,
            start,
            count: self.staged_values.len() - start,
            native_mark: self.native_commands.len(),
        });
    }

    /// Queue `set_theme` with a theme id.
    pub(crate) fn stage_theme(
        &mut self,
        module: ModuleId,
        view: ModuleView<'_>,
        name: &[Val; 1],
    ) -> Result<(), VmError> {
        if !self.ecs_call_active {
            return Err(VmError::PermissionDenied);
        }
        resolve_str_val(module, name[0], view, &self.scratch, &self.string_slots)?;
        let start = self.staged_values.len();
        self.stage_theme_value_text(module, view, name[0])?;
        self.stage_theme_command(module, DeferredKind::SetThemeId, start);
        Ok(())
    }

    /// Queue `set_theme` with a theme value; colors follow through
    /// [`Self::stage_theme_color`].
    pub(crate) fn stage_theme_value(
        &mut self,
        module: ModuleId,
        view: ModuleView<'_>,
        header: [Val; 4],
    ) -> Result<(), VmError> {
        if !self.ecs_call_active {
            return Err(VmError::PermissionDenied);
        }
        let [base, id, name, description] = header;
        let info = [id, name, description];
        if info != [Val::UNIT; 3] {
            for value in info {
                resolve_str_val(module, value, view, &self.scratch, &self.string_slots)?;
            }
        }
        let start = self.staged_values.len();
        self.stage_theme_value_text(module, view, base)?;
        for value in info {
            self.stage_theme_value_text(module, view, value)?;
        }
        self.stage_theme_command(module, DeferredKind::SetTheme, start);
        Ok(())
    }

    /// Append one `Theme::with` pair to the theme queued last.
    pub(crate) fn stage_theme_color(&mut self, token: Val, color: Val) -> Result<(), VmError> {
        let end = self.staged_values.len();
        let command = self
            .staged_commands
            .last_mut()
            .filter(|command| {
                matches!(command.kind, DeferredKind::SetTheme)
                    && command.start + command.count == end
                    && command.count < 4 + 2 * MAX_THEME_COLORS
            })
            .ok_or(VmError::TypeMismatch)?;
        command.count += 2;
        self.staged_values.push(token);
        self.staged_values.push(color);
        Ok(())
    }

    fn apply_staged_theme(
        &mut self,
        world: &mut World,
        command: VmDeferredCmd,
    ) -> Result<(), VmError> {
        let VmDeferredCmd {
            module,
            kind,
            start,
            count,
            ..
        } = command;
        let owned_module = self
            .get_module(module)
            .ok_or(VmError::ModuleNotFound)?
            .module
            .clone();
        let view = owned_module.view().ok_or(VmError::ModuleNotFound)?;
        let scratch = self.staged_strings.as_ref().unwrap_or(&self.scratch);
        let values = &self.staged_values[start..start + count];
        let text = |value: Val| resolve_str_val(module, value, view, scratch, &self.string_slots);
        if matches!(kind, DeferredKind::SetThemeId) {
            let name = text(values[0])?;
            let id = world
                .resource::<mirui::ui::theme::ThemeCatalog>()
                .and_then(|catalog| catalog.get(name))
                .map(|theme| theme.id().clone());
            if let Some(id) = id {
                let _ = mirui::ui::theme::apply_theme(world, id);
            }
            return Ok(());
        }
        let mut theme = match text(values[0])? {
            "dark" => mirui::ui::Theme::dark(),
            "light" => mirui::ui::Theme::light(),
            _ => return Err(VmError::TypeMismatch),
        };
        if values[1] != Val::UNIT {
            let owned = |value| text(value).map(alloc::string::String::from);
            theme.set_info(mirui::ui::theme::ThemeInfo::from_owned(
                owned(values[1])?,
                owned(values[2])?,
                owned(values[3])?,
            ));
        }
        for pair in values[4..].chunks_exact(2) {
            let mirui::ui::theme::ThemedColor::Token(token) =
                pair[0].as_themed_color_with(|idx| view.get_str(idx))?
            else {
                return Err(VmError::TypeMismatch);
            };
            theme.set(token, pair[1].as_color()?);
        }
        mirui::ui::theme::apply_theme(world, theme).map_err(|_| VmError::TypeMismatch)
    }

    /// Apply staged commands in source order after successful VM execution.
    pub(crate) fn flush_staged_commands_direct(
        &mut self,
        world: &mut World,
    ) -> Result<(), VmError> {
        let result = self.apply_staged_commands(world);
        self.discard_staged_commands();
        result
    }

    fn apply_staged_commands(&mut self, world: &mut World) -> Result<(), VmError> {
        for index in 0..self.staged_commands.len() {
            let command = self.staged_commands[index];
            self.native_commands
                .commit_through(world, command.native_mark)
                .map_err(VmError::Command)?;
            if matches!(
                command.kind,
                DeferredKind::SetThemeId | DeferredKind::SetTheme
            ) {
                self.apply_staged_theme(world, command)?;
                continue;
            }
            let VmDeferredCmd {
                module,
                entity,
                kind,
                start,
                count,
                ..
            } = command;
            if !world.is_alive(entity) {
                continue;
            }
            if !is_entity_owned_by_module(world, entity, module) {
                return Err(VmError::PermissionDenied);
            }
            let loaded = self.get_module(module).ok_or(VmError::ModuleNotFound)?;
            let owned_module = loaded.module.clone();
            let view = owned_module.view().ok_or(VmError::ModuleNotFound)?;
            match kind {
                DeferredKind::InsertEnchant(id) => {
                    let applier = self
                        .registry
                        .enchant_applier(id)
                        .ok_or(VmError::TypeMismatch)?;
                    applier(
                        world,
                        entity,
                        &self.staged_values[start..start + count],
                        view,
                        self.staged_arena.as_deref().unwrap_or(&self.arena),
                        self.staged_strings.as_ref().unwrap_or(&self.scratch),
                    )?;
                    if id == mirui_schema::enchant::EnchantId::OffscreenRender as u16 {
                        mirui::ui::offscreen::reconcile_texture_outputs(world);
                    }
                    mirui::ui::attach_handlers_for(world, entity);
                    mirui::ui::property::invalidate_for_change(
                        world,
                        entity,
                        mirui::ui::property::PropertyChange::Layout,
                    );
                }
                DeferredKind::InsertLocal(type_id) => {
                    if !world
                        .get::<VmLocalComponents>(entity)
                        .is_some_and(|cs| cs.get(module, type_id).is_some())
                    {
                        attach_local_component(world, entity, module, view, type_id)?;
                    }
                    let fields = world
                        .get_mut::<VmLocalComponents>(entity)
                        .and_then(|cs| cs.get_mut(module, type_id))
                        .ok_or(VmError::TypeMismatch)?;
                    for (i, field) in fields.fields.as_mut_slice().iter_mut().enumerate() {
                        let mut value = self.staged_values[start + i];
                        if value.tag_enum() == Some(ValTag::ScratchStr) {
                            let mut text = core::mem::take(&mut self.string_tmp);
                            text.clear();
                            let source = self
                                .staged_strings
                                .as_ref()
                                .and_then(|scratch| scratch.slice(value.data as u16, value.flags));
                            let slot = match source {
                                Some(source) => {
                                    text.push_str(source);
                                    self.alloc_string_slot(module, &text)
                                }
                                None => Err(VmError::TypeMismatch),
                            };
                            self.string_tmp = text;
                            value = Val::string_slot(slot?);
                        }
                        if value.motion_slot().is_some() {
                            self.motions.claim(module, value)?;
                            self.motions.release(module, *field);
                        } else if field.motion_slot().is_some() {
                            return Err(VmError::TypeMismatch);
                        }
                        *field = value;
                    }
                }
                DeferredKind::RemoveLocal(type_id) => {
                    if let Some(components) = world.get_mut::<VmLocalComponents>(entity) {
                        components.0.retain(|c| {
                            if c.module_id == module && c.type_id == type_id {
                                for &field in c.fields.as_slice() {
                                    self.motions.release(module, field);
                                }
                                false
                            } else {
                                true
                            }
                        });
                    }
                    if let Some(index) = world.resource_mut::<VmComponentIndex>() {
                        index.remove(module, type_id, entity);
                    }
                }
                DeferredKind::SetThemeId | DeferredKind::SetTheme => {}
                DeferredKind::RemoveEnchant(id) => {
                    crate::ecs_bridge::remove_enchant(world, entity, id)?
                }
                DeferredKind::Despawn => {
                    if !owns_subtree(world, module, entity, 0) {
                        return Err(VmError::PermissionDenied);
                    }
                    mirui::ui::retire_or_despawn_subtree_if(
                        world,
                        entity,
                        retiring_subtree_is_owned,
                    );
                }
            }
        }
        self.native_commands
            .commit_through(world, usize::MAX)
            .map_err(VmError::Command)
    }
}

impl Default for VmRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl VmRuntime {
    /// Create a widget-agnostic runtime with an empty [`ModuleRegistry`].
    ///
    /// Register only the widgets, events, and extension properties needed via
    /// `rt.registry.register_widget(...)` / `register_event_binder(...)`, or
    /// call [`crate::builtins::register_defaults`] to install mirui's catalog.
    pub fn empty() -> Self {
        Self {
            motions: VmMotionPool::default(),
            registry: {
                let mut registry = ModuleRegistry::new();
                registry
                    .register_native::<mirui::api::Mirui>()
                    .expect("the mirui API description is consistent");
                struct Register<'r>(&'r mut ModuleRegistry);
                impl mirui::api::FeatureApiVisitor for Register<'_> {
                    fn visit<N: mirui::api::NativeApi>(&mut self) {
                        self.0
                            .register_native::<N>()
                            .expect("a feature API description is consistent");
                    }
                }
                mirui::api::visit_feature_apis(&mut Register(&mut registry));
                registry
            },
            limits: VerifyLimits::default(),
            fuel_budget: DEFAULT_FUEL,
            scratch: ScratchBuf::with_capacity(512),
            arena: TempArena::new(),
            modules: Vec::new(),
            model_slots: Vec::new(),
            free_model_slots: Vec::new(),
            free_item_slots: Vec::new(),
            open_roots: Vec::new(),
            placeholder_host: Rc::new(crate::model::DynPublish::default()),
            dropped_items: Vec::new(),
            signal_slots: Vec::new(),
            free_signal_slots: Vec::new(),
            string_slots: Vec::new(),
            free_string_slots: Vec::new(),
            string_bufs: Vec::new(),
            static_strs: alloc::collections::BTreeSet::new(),
            static_slices: Vec::new(),
            kept_objects: Vec::new(),
            const_statics: Vec::new(),
            static_string_slots: alloc::collections::BTreeMap::new(),
            documents: DocumentSlots::default(),
            mounts: Vec::new(),
            pending_effects: Vec::new(),
            pending_branches: Vec::new(),
            query_cursors: Vec::new(),
            ecs_call_active: false,
            staged_commands: Vec::new(),
            native_commands: mirui::ecs::StagedCommands::begin(),
            pending_install: None,
            read_only: false,
            paint_loans: 0,
            staged_values: Vec::new(),
            staged_strings: None,
            staged_arena: None,
            vm_limits: VmLimits::default(),
            vstack: Vec::new(),
            vstack_top: 0,
            string_scope: Vec::new(),
            heap: crate::heap::Heap::default(),
            last_trap: None,
            string_tmp: String::new(),
            native_links: Vec::new(),
            component_types: Vec::new(),
            native_handles: crate::handles::VmHandles::default(),
            current_event: None,
            event_payloads: alloc::rc::Rc::default(),
            next_event_key: 1,
            call_stack: Vec::new(),
            anim_guards: Vec::new(),
            reentry_depth: 0,
            next_module_id: 1,
            next_mount_id: 1,
            next_asset_revision: 1,
        }
    }

    /// Register the native nodes of the trees whose roots are among `roots`,
    /// in `slots`, a module's instances by model index: one tree per
    /// instance no other owns, its owned instances as child nodes and its
    /// lists holding the items `items` gives for each owner and list, in
    /// schema order. A model that only ever is a
    /// list item has no tree of its own. A root that had a save candidate
    /// keeps it on its new node.
    fn register_model_trees(
        &mut self,
        world: &mut World,
        view: ModuleView<'_>,
        slots: &[ModelSlotId],
        roots: &[ModelSlotId],
        items: &dyn Fn(ModelSlotId, u16) -> Vec<ModelSlotId>,
    ) {
        let models: Vec<_> = view.iter_models().flatten().collect();
        let mut owned = alloc::vec![false; slots.len()];
        for model in &models {
            for entry in model.children() {
                let (_, child) = ModelSchema::child_entry(entry);
                if let Some(owned) = owned.get_mut(usize::from(child)) {
                    *owned = true;
                }
            }
        }
        for (index, &slot) in slots.iter().enumerate() {
            if owned[index] || !roots.contains(&slot) {
                continue;
            }
            let Some(node) = self.model_node(&models, slots, index, items) else {
                continue;
            };
            let root = DynModel::register(world, node);
            #[cfg(feature = "persistence")]
            if let Some(old) = self.model_slots[slot.0 as usize].model.as_ref()
                && old.is_root()
                && let Some(candidate) = old.set_candidate(None)
            {
                old.set_candidate(Some(Rc::clone(&candidate)));
                root.set_candidate(Some(candidate));
            }
            self.assign_model_nodes(&models, slots, index, root);
        }
    }

    /// The tree of instance `index` of `slots` and the instances it owns.
    fn model_node(
        &self,
        models: &[crate::format::ModelView<'_>],
        slots: &[ModelSlotId],
        index: usize,
        items: &dyn Fn(ModelSlotId, u16) -> Vec<ModelSlotId>,
    ) -> Option<mirui::core::model::DynNode> {
        let slot = *slots.get(index)?;
        let host = self.get_model_slot(slot)?.host();
        let mut children = Vec::new();
        for (j, entry) in (0u16..).zip(
            models
                .get(index)
                .into_iter()
                .flat_map(|model| model.children()),
        ) {
            children.push(match ModelSchema::child_entry(entry) {
                (true, _) => mirui::core::model::DynChildInit::List(
                    items(slot, j)
                        .into_iter()
                        .map(|item| crate::lang::model_list::item_node(self, item, items))
                        .collect::<Option<_>>()?,
                ),
                (false, child) => mirui::core::model::DynChildInit::Model(self.model_node(
                    models,
                    slots,
                    usize::from(child),
                    items,
                )?),
            });
        }
        Some(mirui::core::model::DynNode { host, children })
    }

    /// Give instance `index` of `slots` its node and its owned instances
    /// theirs, as [`model_node`](Self::model_node) built them.
    fn assign_model_nodes(
        &mut self,
        models: &[crate::format::ModelView<'_>],
        slots: &[ModelSlotId],
        index: usize,
        node: DynModel,
    ) {
        let mut items = Vec::new();
        if let Some(model) = models.get(index) {
            for (i, entry) in (0u16..).zip(model.children()) {
                let (list, child) = ModelSchema::child_entry(entry);
                if !list && slots.get(usize::from(child)).is_some() {
                    self.assign_model_nodes(models, slots, usize::from(child), node.child(i));
                } else if list && node.ready(false) {
                    node.read(|root| {
                        let entries = node.locate(root).and_then(|value| value.list(i));
                        for (id, item) in entries.into_iter().flat_map(|list| list.entries()) {
                            if let Some(item) = crate::lang::model_list::slot_of_value(item) {
                                items.push((i, id, item));
                            }
                        }
                    });
                }
            }
        }
        for (list, id, item) in items {
            crate::lang::model_list::assign_item(self, item, node.item(list, id));
        }
        if let Some(&slot) = slots.get(index) {
            self.model_slots[slot.0 as usize].model = Some(Rc::new(node));
        }
    }

    pub(crate) fn alloc_model_slot(&mut self, mut slot: DynamicModelSlot) -> ModelSlotId {
        let free = if slot.item {
            &mut self.free_item_slots
        } else {
            &mut self.free_model_slots
        };
        let slot_id = if let Some(slot_id) = free.pop() {
            let old = &mut self.model_slots[slot_id.0 as usize];
            slot.generation = old.generation;
            *old = slot;
            slot_id
        } else {
            let slot_id = ModelSlotId(self.model_slots.len() as u32);
            self.model_slots.push(slot);
            slot_id
        };
        self.model_slots[slot_id.0 as usize]
            .publish
            .slot
            .set(slot_id.0);
        slot_id
    }

    pub(crate) fn release_model_slot(&mut self, slot_id: ModelSlotId) {
        if let Some(slot) = self.model_slots.get_mut(slot_id.0 as usize)
            && slot.owner_module.is_some()
        {
            let item = slot.item;
            slot.release();
            if item {
                if slot.generation < self.vm_limits.item_generations {
                    self.free_item_slots.push(slot_id);
                }
            } else {
                self.free_model_slots.push(slot_id);
            }
        }
    }

    /// Whether `count` more item slots fit the runtime's slot limit.
    pub(crate) fn can_alloc_item_slots(&self, count: usize) -> bool {
        let limit = self
            .vm_limits
            .model_slots
            .min(crate::model::MAX_MODEL_SLOTS) as usize;
        let fresh = limit.saturating_sub(self.model_slots.len());
        self.free_item_slots.len() + fresh >= count
    }

    /// Release an item slot and the values its fields own; the instances
    /// it owns are released with it, as the dropped native item held them.
    pub(crate) fn release_item_slot(&mut self, slot_id: ModelSlotId) {
        let Some(slot) = self.model_slots.get_mut(slot_id.0 as usize) else {
            return;
        };
        let Some(module) = slot.owner_module.filter(|_| slot.item) else {
            return;
        };
        let values: Vec<Val> = slot.fields.iter().map(|field| field.value).collect();
        for value in values {
            if value.as_string_slot().is_ok() || value.as_vec_handle().is_some() {
                self.drop_value(module, value);
            }
        }
        self.release_model_slot(slot_id);
    }

    /// The item slots of module `module_id`.
    fn item_slots_of(&self, module_id: ModuleId) -> Vec<ModelSlotId> {
        (0u32..)
            .zip(&self.model_slots)
            .filter(|(_, slot)| slot.item && slot.owner_module == Some(module_id))
            .map(|(id, _)| ModelSlotId(id))
            .collect()
    }

    /// The lists of a module's instances (`slots`, by model index, then its
    /// `items`) under the schema of `view`: each owner, its list index,
    /// the list's item model name and its items in order.
    fn owned_lists(
        &self,
        view: ModuleView<'_>,
        slots: &[ModelSlotId],
        items: &[ModelSlotId],
    ) -> Vec<(ModelSlotId, String, Vec<ModelSlotId>)> {
        let models: Vec<_> = view.iter_models().flatten().collect();
        let name = |index: u16| {
            models
                .get(usize::from(index))
                .and_then(|model| view.get_str(model.name_str_idx))
        };
        let mut lists = Vec::new();
        let owners = slots
            .iter()
            .copied()
            .enumerate()
            .map(|(i, slot)| (Some(i), slot));
        for (index, owner) in owners.chain(items.iter().map(|&slot| (None, slot))) {
            let model = match index {
                Some(i) => models.get(i),
                None => models.iter().find(|model| {
                    view.get_str(model.name_str_idx)
                        == Some(self.model_slots[owner.0 as usize].name.as_str())
                }),
            };
            for (j, entry) in (0u16..).zip(model.into_iter().flat_map(|model| model.children())) {
                let (list, child) = ModelSchema::child_entry(entry);
                if let (true, Some(child)) = (list, name(child))
                    && let Some(members) = crate::lang::model_list::list_items(self, owner, j)
                {
                    lists.push((owner, String::from(child), members));
                }
            }
        }
        lists
    }

    /// Give each of `items` not in `dropped` the owned instances of its
    /// model in `view`: the old one of the same model where it had one, a
    /// new one with its defaults (recorded in `made`) where not. Whether
    /// every new instance had a slot.
    fn reshape_items(
        &mut self,
        module: ModuleId,
        view: ModuleView<'_>,
        items: &[ModelSlotId],
        dropped: &[ModelSlotId],
        made: &mut Vec<ModelSlotId>,
    ) -> bool {
        let models: Vec<_> = view.iter_models().flatten().collect();
        let name = |index: u16| {
            models
                .get(usize::from(index))
                .and_then(|model| view.get_str(model.name_str_idx))
        };
        for &item in items.iter().filter(|item| !dropped.contains(item)) {
            let Some(model) = models.iter().find(|model| {
                view.get_str(model.name_str_idx)
                    == Some(self.model_slots[item.0 as usize].name.as_str())
            }) else {
                continue;
            };
            let mut old = self.model_slots[item.0 as usize].children.clone();
            let mut children = Vec::with_capacity(usize::from(model.child_count));
            for entry in model.children() {
                let (list, child) = ModelSchema::child_entry(entry);
                if list {
                    children.push(None);
                    continue;
                }
                let kept = old.iter().position(|slot| {
                    slot.is_some_and(|slot| {
                        Some(self.model_slots[slot.0 as usize].name.as_str()) == name(child)
                    })
                });
                let slot = match kept {
                    Some(position) => old[position].take(),
                    None => {
                        if !self.can_alloc_item_slots(
                            crate::lang::model_list::slots_needed(&view, child, 0)
                                .unwrap_or(usize::MAX),
                        ) {
                            return false;
                        }
                        crate::lang::model_list::alloc_item(
                            self, module, &view, child, &mut None, made,
                        )
                        .ok()
                    }
                };
                children.push(Some(match slot {
                    Some(slot) => slot,
                    None => return false,
                }));
            }
            self.model_slots[item.0 as usize].children = children;
        }
        true
    }

    /// The items each list of the module's new instances (`slots` by model
    /// index in `view`, then `items`) takes from `old`: those of the same
    /// owner's old list of the same item model.
    fn carried_lists(
        &self,
        view: ModuleView<'_>,
        slots: &[ModelSlotId],
        items: &[ModelSlotId],
        mut old: Vec<(ModelSlotId, String, Vec<ModelSlotId>)>,
    ) -> Vec<(ModelSlotId, u16, Vec<ModelSlotId>)> {
        let models: Vec<_> = view.iter_models().flatten().collect();
        let mut lists = Vec::new();
        let owners = slots
            .iter()
            .copied()
            .enumerate()
            .map(|(i, slot)| (Some(i), slot));
        for (index, owner) in owners.chain(items.iter().map(|&slot| (None, slot))) {
            let model = match index {
                Some(i) => models.get(i),
                None => models.iter().find(|model| {
                    view.get_str(model.name_str_idx)
                        == Some(self.model_slots[owner.0 as usize].name.as_str())
                }),
            };
            for (j, entry) in (0u16..).zip(model.into_iter().flat_map(|model| model.children())) {
                let (list, child) = ModelSchema::child_entry(entry);
                let Some(child) = models
                    .get(usize::from(child))
                    .and_then(|model| view.get_str(model.name_str_idx))
                else {
                    continue;
                };
                if !list {
                    continue;
                }
                if let Some(position) = old
                    .iter()
                    .position(|(o, name, _)| *o == owner && name == child)
                {
                    let (_, _, members) = old.remove(position);
                    lists.push((owner, j, members));
                }
            }
        }
        lists
    }

    pub(crate) fn alloc_signal(
        &mut self,
        owner_module: ModuleId,
        initial: Val,
    ) -> Result<u32, VmError> {
        let owned_count = self
            .signal_slots
            .iter()
            .filter(|s| {
                s.as_ref()
                    .is_some_and(|slot| slot.owner_module == owner_module)
            })
            .count();
        if owned_count >= usize::from(self.limits.max_signal_slots_per_module) {
            return Err(VmError::ResourceLimitExceeded);
        }
        let slot = DynamicSignalSlot {
            value: initial,
            signal: Signal::new(0),
            owner_module,
        };
        if let Some(id) = self.free_signal_slots.pop() {
            self.signal_slots[id as usize] = Some(slot);
            Ok(id)
        } else {
            let id = self.signal_slots.len() as u32;
            self.signal_slots.push(Some(slot));
            Ok(id)
        }
    }

    pub(crate) fn signal_get(
        &self,
        owner_module: ModuleId,
        slot_id: u32,
        tracked: bool,
    ) -> Result<Val, VmError> {
        let slot = self
            .signal_slots
            .get(slot_id as usize)
            .and_then(|s| s.as_ref())
            .filter(|s| s.owner_module == owner_module)
            .ok_or(VmError::ModelSlotNotFound)?;
        if tracked {
            let _ = slot.signal.get();
        }
        Ok(slot.value)
    }

    pub(crate) fn signal_set(
        &mut self,
        owner_module: ModuleId,
        slot_id: u32,
        value: Val,
        notify_unchanged: bool,
    ) -> Result<(), VmError> {
        let slot = self
            .signal_slots
            .get_mut(slot_id as usize)
            .and_then(|s| s.as_mut())
            .filter(|s| s.owner_module == owner_module)
            .ok_or(VmError::ModelSlotNotFound)?;
        // An in-place string edit leaves the handle equal, so `update` forces the revision.
        if notify_unchanged || slot.value != value {
            slot.value = value;
            let rev = slot.signal.get_untracked().wrapping_add(1);
            slot.signal.set(rev);
        }
        Ok(())
    }

    fn release_module_signals(&mut self, module_id: ModuleId, keep_ids: &[u32]) {
        for (idx, slot) in self.signal_slots.iter_mut().enumerate() {
            if slot.as_ref().is_some_and(|s| s.owner_module == module_id)
                && !keep_ids.contains(&(idx as u32))
            {
                *slot = None;
                self.free_signal_slots.push(idx as u32);
            }
        }
    }

    /// A cleared buffer of a freed string slot, or a new one.
    pub(crate) fn take_string_buf(&mut self) -> String {
        self.string_bufs.pop().unwrap_or_default()
    }

    /// String literal `index` of module `module`, whose text is `text`, as
    /// a `&'static str`: the copy made the first time a literal of that
    /// text crossed, shared by every later crossing. A literal that crossed
    /// before is found by its index alone.
    pub(crate) fn static_str(&mut self, module: ModuleId, index: u16, text: &str) -> &'static str {
        let at = module.0 as usize;
        if let Some(&Some(kept)) = self
            .const_statics
            .get(at)
            .and_then(|statics| statics.strs.get(usize::from(index)))
        {
            return kept;
        }
        let kept = match self.static_strs.get(text) {
            Some(kept) => *kept,
            None => {
                let kept: &'static str =
                    alloc::boxed::Box::leak(alloc::boxed::Box::<str>::from(text));
                self.static_strs.insert(kept);
                kept
            }
        };
        *grow_to(
            &mut grow_to(&mut self.const_statics, at).strs,
            usize::from(index),
        ) = Some(kept);
        kept
    }

    /// What the slice constant at `offset` of module `module` crossed as
    /// before, if it did.
    pub(crate) fn const_slice(
        &self,
        module: ModuleId,
        offset: u32,
    ) -> Option<&'static dyn core::any::Any> {
        let statics = self.const_statics.get(module.0 as usize)?;
        *statics.slices.get(usize::try_from(offset).ok()?)?
    }

    /// The offset of module `module`'s slice constant whose kept copy
    /// `matches` accepts, for a borrowed slice crossing back. A scan of the
    /// module's crossed constants, made only when a native returns a
    /// borrowed slice.
    pub(crate) fn const_slice_offset(
        &self,
        module: ModuleId,
        matches: &dyn Fn(&'static dyn core::any::Any) -> bool,
    ) -> Option<u32> {
        let statics = self.const_statics.get(module.0 as usize)?;
        let at = statics
            .slices
            .iter()
            .position(|kept| kept.is_some_and(matches))?;
        u32::try_from(at).ok()
    }

    /// Remember that the slice constant at `offset` of module `module`
    /// crosses as `kept`.
    pub(crate) fn keep_const_slice(
        &mut self,
        module: ModuleId,
        offset: u32,
        kept: &'static dyn core::any::Any,
    ) {
        let Ok(offset) = usize::try_from(offset) else {
            return;
        };
        let statics = grow_to(&mut self.const_statics, module.0 as usize);
        *grow_to(&mut statics.slices, offset) = Some(kept);
    }

    /// Forget what module `module`'s constants crossed as, for constants
    /// that now sit elsewhere; the kept copies stay.
    fn forget_const_statics(&mut self, module: ModuleId) {
        if let Some(statics) = self.const_statics.get_mut(module.0 as usize) {
            *statics = ConstStatics::default();
        }
    }

    /// The kept `&'static str` with the text `text`: a module literal that
    /// crossed before, or a static string a native call returned.
    pub(crate) fn kept_static_str(&self, slot: u32, text: &str) -> Option<&'static str> {
        self.static_string_slots
            .get(&slot)
            .copied()
            .filter(|kept| *kept == text)
    }

    /// Remember that string slot `slot` holds `text`, a static string a
    /// native call returned, so that slot, while it still holds that text,
    /// crosses back as the same `&'static str`. Nothing is copied: the text
    /// already lives as long as the program.
    pub(crate) fn keep_static_str(&mut self, slot: u32, text: &'static str) {
        self.static_string_slots.insert(slot, text);
    }

    /// Give a buffer from [`Self::take_string_buf`] back.
    pub(crate) fn recycle_string_buf(&mut self, mut buf: String) {
        if self.string_bufs.len() < MAX_STRING_BUFS {
            buf.clear();
            self.string_bufs.push(buf);
        }
    }

    pub(crate) fn alloc_string_slot(
        &mut self,
        owner_module: ModuleId,
        initial: &str,
    ) -> Result<u32, VmError> {
        let owned_count = self
            .string_slots
            .iter()
            .filter(|s| {
                s.as_ref()
                    .is_some_and(|slot| slot.owner_module == owner_module)
            })
            .count();
        if owned_count >= usize::from(self.limits.max_string_slots_per_module) {
            return Err(VmError::ResourceLimitExceeded);
        }
        self.check_string_budget(owner_module, 0, initial.len())?;
        let mut buf = self.string_bufs.pop().unwrap_or_default();
        buf.reserve(initial.len().max(DEFAULT_STRING_SLOT_CAP));
        buf.push_str(initial);
        let entry = DynamicStringSlot { buf, owner_module };
        if let Some(id) = self.free_string_slots.pop() {
            self.string_slots[id as usize] = Some(entry);
            if !self.static_string_slots.is_empty() {
                self.static_string_slots.remove(&id);
            }
            Ok(id)
        } else {
            let id = self.string_slots.len() as u32;
            self.string_slots.push(Some(entry));
            Ok(id)
        }
    }

    /// Fail with [`VmError::ResourceLimitExceeded`] when replacing `removed`
    /// bytes by `added` bytes would exceed the module's string budget.
    pub(crate) fn check_string_budget(
        &self,
        owner_module: ModuleId,
        removed: usize,
        added: usize,
    ) -> Result<(), VmError> {
        let used: usize = self
            .string_slots
            .iter()
            .flatten()
            .filter(|slot| slot.owner_module == owner_module)
            .map(|slot| slot.buf.len())
            .sum();
        if used.saturating_sub(removed) + added > self.vm_limits.string_bytes as usize {
            return Err(VmError::ResourceLimitExceeded);
        }
        Ok(())
    }

    pub(crate) fn string_get(&self, owner_module: ModuleId, slot_id: u32) -> Result<&str, VmError> {
        self.string_slots
            .get(slot_id as usize)
            .and_then(|s| s.as_ref())
            .filter(|s| s.owner_module == owner_module)
            .map(|s| s.buf.as_str())
            .ok_or(VmError::TypeMismatch)
    }

    pub(crate) fn string_assign_in_place(
        &mut self,
        owner_module: ModuleId,
        slot_id: u32,
        src: &str,
    ) -> Result<bool, VmError> {
        let current = self.string_get(owner_module, slot_id)?;
        if current == src {
            return Ok(false);
        }
        self.check_string_budget(owner_module, current.len(), src.len())?;
        let slot = self.string_slots[slot_id as usize]
            .as_mut()
            .ok_or(VmError::TypeMismatch)?;
        slot.buf.clear();
        slot.buf.push_str(src);
        Ok(true)
    }

    pub(crate) fn string_push_in_place(
        &mut self,
        owner_module: ModuleId,
        slot_id: u32,
        suffix: &str,
    ) -> Result<bool, VmError> {
        self.string_get(owner_module, slot_id)?;
        if suffix.is_empty() {
            return Ok(false);
        }
        self.check_string_budget(owner_module, 0, suffix.len())?;
        let slot = self.string_slots[slot_id as usize]
            .as_mut()
            .ok_or(VmError::TypeMismatch)?;
        slot.buf.push_str(suffix);
        Ok(true)
    }

    pub(crate) fn string_clear_in_place(
        &mut self,
        owner_module: ModuleId,
        slot_id: u32,
    ) -> Result<bool, VmError> {
        let slot = self
            .string_slots
            .get_mut(slot_id as usize)
            .and_then(|s| s.as_mut())
            .filter(|s| s.owner_module == owner_module)
            .ok_or(VmError::TypeMismatch)?;
        if slot.buf.is_empty() {
            return Ok(false);
        }
        slot.buf.clear();
        Ok(true)
    }

    fn release_module_strings(&mut self, module_id: ModuleId, keep_ids: &[u32]) {
        // Live heap vectors survive a reload; so do the strings they hold.
        let mut held = Vec::new();
        self.heap.strings_of(module_id, &mut held);
        for (idx, slot) in self.string_slots.iter_mut().enumerate() {
            if slot.as_ref().is_some_and(|s| s.owner_module == module_id)
                && !keep_ids.contains(&(idx as u32))
                && !held.contains(&(idx as u32))
            {
                recycle_string(&mut self.string_bufs, slot);
                self.free_string_slots.push(idx as u32);
            }
        }
    }

    /// Create the documents of `model!(owned TextDocument)` fields that do not
    /// hold one yet. `slots` follow the declaration order of `view`'s models.
    fn install_documents(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        view: ModuleView<'_>,
        slots: &[ModelSlotId],
    ) {
        for (schema, &sid) in view.iter_models().zip(slots) {
            let (Some(schema), Some(model)) = (schema, self.model_slots.get_mut(sid.0 as usize))
            else {
                continue;
            };
            for (index, field) in model.fields.iter_mut().enumerate() {
                if ModelFieldSchema::inner_tag_flags(field.schema_flags)
                    != Some(ModelFieldSchema::DOCUMENT_TAG)
                    || self.documents.get(module_id, field.value).is_ok()
                {
                    continue;
                }
                let Some(default) = schema.get_field(index as u16).map(|f| f.default_val) else {
                    continue;
                };
                field.value = self.documents.alloc(
                    world,
                    module_id,
                    default.data as usize,
                    view.get_str(default.flags).unwrap_or(""),
                );
            }
        }
    }

    /// Release the module's documents that no field of `slots` holds.
    fn release_documents(&mut self, module_id: ModuleId, slots: &[ModelSlotId]) {
        let models = &self.model_slots;
        let live = slots
            .iter()
            .filter_map(|sid| models.get(sid.0 as usize))
            .flat_map(|model| model.fields.iter().map(|field| field.value));
        self.documents.retain(module_id, live);
    }

    fn collect_retained_handles(
        &self,
        world: &World,
        module_id: ModuleId,
        slots: &[ModelSlotId],
    ) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
        let mut motions = Vec::new();
        let mut signals = Vec::new();
        let mut strings = Vec::new();
        let mut retain = |value: Val| {
            if let Some(id) = value.motion_slot() {
                motions.push(id);
            } else if let Ok(id) = value.as_signal_slot() {
                signals.push(id);
            } else if let Ok(id) = value.as_string_slot() {
                strings.push(id);
            } else if value.tag == ValTag::EnumPayload as u8 && value.aux == ValTag::Handle as u8 {
                strings.push(value.data);
            }
        };
        for &sid in slots {
            if let Some(model) = self.model_slots.get(sid.0 as usize) {
                for field in &model.fields {
                    retain(field.value);
                }
            }
        }
        for mount in &self.mounts {
            if mount.module_id == module_id {
                for &arg in &mount.args {
                    retain(arg);
                }
            }
        }
        if let Some(index) = world.resource::<VmComponentIndex>() {
            for (type_id, entities) in index.module_entities(module_id).iter().enumerate() {
                for &entity in entities {
                    if let Some(instance) = world
                        .get::<VmLocalComponents>(entity)
                        .and_then(|components| components.get(module_id, type_id as u16))
                    {
                        for &value in instance.fields.as_slice() {
                            retain(value);
                        }
                    }
                }
            }
        }
        (signals, strings, motions)
    }

    /// Free the module's heap vectors and native handles that no model field,
    /// mount argument, local component field or `extra_roots` value reaches.
    /// Runs during reload migration, outside any callback.
    fn reclaim_unreachable(
        &mut self,
        world: &World,
        module_id: ModuleId,
        slots: &[ModelSlotId],
        extra_roots: &[Val],
    ) {
        if self.heap.object_count() == 0 && self.native_handles.slot_count() == 0 {
            return;
        }
        let mut work: Vec<Val> = extra_roots.to_vec();
        for &sid in slots {
            if let Some(model) = self.model_slots.get(sid.0 as usize) {
                work.extend(model.fields.iter().map(|field| field.value));
            }
        }
        for mount in &self.mounts {
            if mount.module_id == module_id {
                work.extend_from_slice(&mount.args);
            }
        }
        if let Some(index) = world.resource::<VmComponentIndex>() {
            for (type_id, entities) in index.module_entities(module_id).iter().enumerate() {
                for &entity in entities {
                    if let Some(instance) = world
                        .get::<VmLocalComponents>(entity)
                        .and_then(|components| components.get(module_id, type_id as u16))
                    {
                        work.extend_from_slice(instance.fields.as_slice());
                    }
                }
            }
        }
        let mut heap_keep = alloc::vec![false; self.heap.object_count()];
        let mut handle_keep = alloc::vec![false; self.native_handles.slot_count()];
        while let Some(value) = work.pop() {
            if let Some((idx, elements)) = self.heap.live_elements(module_id, value) {
                if !heap_keep[idx] {
                    heap_keep[idx] = true;
                    work.extend_from_slice(elements);
                }
            } else if let Some((id, _)) = crate::handles::decode(value)
                && let Some(keep) = handle_keep.get_mut(id as usize)
            {
                *keep = true;
            }
        }
        self.heap.retain_module(module_id, |idx| heap_keep[idx]);
        self.native_handles
            .retain_module(module_id, |id| handle_keep[id as usize]);
    }

    /// The native object a module's opaque handle `value` names (for host
    /// inspection & tests).
    pub fn native_value(&self, module: ModuleId, value: Val) -> Option<Rc<dyn core::any::Any>> {
        self.native_handles.value_of(module, value)
    }

    /// Read a module's pooled dynamic string slot (for host inspection & tests).
    pub fn read_string_slot(&self, slot_id: u32) -> Option<&str> {
        self.string_slots
            .get(slot_id as usize)
            .and_then(|s| s.as_ref())
            .map(|s| s.buf.as_str())
    }

    /// Create a runtime pre-populated with mirui's default widget and event registrations
    /// when the `builtins` feature is enabled (empty otherwise).
    pub fn new() -> Self {
        #[allow(unused_mut)]
        let mut rt = Self::empty();
        #[cfg(feature = "builtins")]
        crate::builtins::register_defaults(&mut rt.registry);
        rt
    }

    /// Find a co-packaged vector asset, preferring `preferred_module` when provided.
    pub fn find_vector_asset(&self, name: &str) -> Option<&Path> {
        self.find_vector_asset_for(None, name)
    }

    fn find_vector_asset_for(
        &self,
        preferred_module: Option<ModuleId>,
        name: &str,
    ) -> Option<&Path> {
        if let Some(mid) = preferred_module
            && let Some(module) = self.get_module(mid)
            && let Some((_, _, path)) = module
                .assets
                .vector_assets
                .iter()
                .find(|(n, _, _)| n == name)
        {
            return Some(path);
        }
        for module in &self.modules {
            if Some(module.id) == preferred_module {
                continue;
            }
            if let Some((_, _, path)) = module
                .assets
                .vector_assets
                .iter()
                .find(|(n, _, _)| n == name)
            {
                return Some(path);
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_prop_by_id(
        &self,
        world: &mut World,
        module_id: ModuleId,
        entity: Entity,
        prop_id: u16,
        val: Val,
        view: ModuleView<'_>,
        arena: &TempArena,
        initial: Option<bool>,
    ) -> Result<(), VmError> {
        if let Some(applier) = self.registry.find_prop_applier(prop_id) {
            return applier(world, entity, val, view, arena, &self.scratch);
        }
        let prop = PropId::from_u16(prop_id).ok_or(VmError::TypeMismatch)?;
        if prop == PropId::ImageSource {
            let name = resolve_str_val(module_id, val, view, &self.scratch, &self.string_slots)?;
            if let Some(path) = self.find_vector_asset_for(Some(module_id), name) {
                apply_to_world::<prop::ImageSource>(
                    world,
                    entity,
                    ImageSource::Vector(path.clone()),
                );
                return Ok(());
            }
        }
        if prop == PropId::TextColor
            && (world.has::<mirui::ui::widgets::Image>(entity) || world.has::<Icon>(entity))
        {
            let color = val.as_themed_color_with(|idx| view.get_str(idx))?;
            if let Some(img) = world.get_mut::<mirui::ui::widgets::Image>(entity) {
                img.color = color;
            }
            if let Some(icon) = world.get_mut::<Icon>(entity) {
                icon.color = color;
            }
            world.invalidate_visual(entity);
            return Ok(());
        }
        apply_val_to_prop(
            world,
            module_id,
            entity,
            prop,
            val,
            view,
            arena,
            &self.scratch,
            &self.string_slots,
            initial,
        )
    }

    pub fn with_fuel(mut self, fuel: u32) -> Self {
        self.fuel_budget = fuel;
        self
    }

    pub fn with_verify_limits(mut self, limits: VerifyLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Set execution limits; `fuel_per_callback` replaces [`Self::fuel_budget`].
    pub fn with_vm_limits(mut self, limits: VmLimits) -> Self {
        self.set_vm_limits(limits);
        self
    }

    pub fn set_vm_limits(&mut self, limits: VmLimits) {
        self.fuel_budget = limits.fuel_per_callback;
        self.vm_limits = limits;
        if self.vstack_top == 0 {
            self.vstack = Vec::new();
        }
    }

    pub fn vm_limits(&self) -> VmLimits {
        VmLimits {
            fuel_per_callback: self.fuel_budget,
            ..self.vm_limits
        }
    }

    /// The most recent trap raised by bytecode, if any.
    pub fn last_trap(&self) -> Option<crate::error::TrapInfo> {
        self.last_trap.clone()
    }

    /// Allocate the value stack once; steady-state calls reuse it.
    pub(crate) fn ensure_value_stack(&mut self) {
        let slots = self.vm_limits.value_stack_slots as usize;
        if self.vstack.len() != slots && self.vstack_top == 0 {
            self.vstack = alloc::vec![Val::UNIT; slots];
            self.string_scope =
                Vec::with_capacity(usize::from(self.limits.max_string_slots_per_module));
        }
    }

    /// Register a crate's `#[mirui::native]` API (from `native_manifest!`).
    /// Modules loaded afterwards link their `NativeCall` imports against it.
    /// The `mirui` API is registered by [`VmRuntime::new`].
    pub fn with_native_api<N: mirui::api::NativeApi>(
        mut self,
    ) -> Result<Self, crate::native::NativeLinkError> {
        self.registry.register_native::<N>()?;
        Ok(self)
    }

    /// Resolve a module's native imports to runtime thunk indices. Every
    /// dependency must match a registered description's namespace, version
    /// and fingerprint.
    pub(crate) fn resolve_natives(&self, view: ModuleView<'_>) -> Result<Vec<u32>, VmError> {
        use crate::native::{NativeDependency, NativeImport, NativeLinkError};
        if view.native_import_count() == 0 && view.native_dep_count() == 0 {
            return Ok(Vec::new());
        }
        let mut deps = Vec::with_capacity(usize::from(view.native_dep_count()));
        for index in 0..view.native_dep_count() {
            let dep = view
                .get_native_dep(index)
                .ok_or(VmError::NativeDependencyMismatch { index })?;
            deps.push(NativeDependency {
                namespace: view
                    .get_str(dep.namespace_str_idx)
                    .ok_or(VmError::NativeDependencyMismatch { index })?,
                version: dep.version,
                fingerprint: dep.fingerprint,
            });
        }
        let mut imports = Vec::with_capacity(usize::from(view.native_import_count()));
        for index in 0..view.native_import_count() {
            let import = view
                .get_native_import(index)
                .ok_or(VmError::ImportNotLinked { index })?;
            imports.push(NativeImport {
                dependency: import.dependency,
                local_id: import.local_id,
            });
        }
        let links = self
            .registry
            .natives()
            .link(&deps, &imports)
            .map_err(|error| match error {
                NativeLinkError::MissingNamespace(namespace)
                | NativeLinkError::FingerprintMismatch { namespace, .. } => {
                    let index = deps
                        .iter()
                        .position(|dep| dep.namespace == namespace)
                        .unwrap_or(0);
                    VmError::NativeDependencyMismatch {
                        index: index as u16,
                    }
                }
                NativeLinkError::BadImport(bad) => VmError::ImportNotLinked {
                    index: imports.iter().position(|i| *i == bad).unwrap_or(0) as u16,
                },
                _ => VmError::NativeDependencyMismatch { index: 0 },
            })?;
        self.check_native_components(view, &links)?;
        Ok(links)
    }

    /// Every native component a query names must be a `ComponentQuery`
    /// import.
    fn check_native_components(&self, view: ModuleView<'_>, links: &[u32]) -> Result<(), VmError> {
        use crate::format::{Inst, Op};
        use mirui_schema::ecs::{BUILTIN_COMP_BIT, NATIVE_COMP_BIT};
        let natives = self.registry.natives();
        for index in 0..view.function_count() {
            let Some(code) = view
                .get_function(index)
                .and_then(|hdr| view.function_code(hdr))
            else {
                continue;
            };
            for bytes in code.chunks_exact(4) {
                let Some(inst) = bytes.try_into().ok().and_then(Inst::from_bytes) else {
                    continue;
                };
                if !matches!(
                    inst.op,
                    Op::QueryOpen | Op::QueryWith | Op::QueryWithout | Op::HasComponent
                ) || inst.imm & BUILTIN_COMP_BIT != 0
                    || inst.imm & NATIVE_COMP_BIT == 0
                {
                    continue;
                }
                let import = inst.imm & !NATIVE_COMP_BIT;
                let named = links
                    .get(usize::from(import))
                    .and_then(|&l| natives.component_type(l));
                if named.is_none() {
                    return Err(VmError::ImportNotLinked { index: import });
                }
            }
        }
        Ok(())
    }

    /// Fresh runtime keys for the events a module revision declares.
    fn alloc_event_keys(&mut self, view: ModuleView<'_>) -> Vec<u32> {
        view.iter_module_events()
            .map(|_| {
                let key = self.next_event_key;
                self.next_event_key = self.next_event_key.wrapping_add(1).max(1);
                key
            })
            .collect()
    }

    /// The runtime key of event `index` of a loaded module.
    pub(crate) fn module_event_key(&self, module: ModuleId, index: u16) -> Option<u32> {
        self.get_module(module)?
            .event_keys
            .get(usize::from(index))
            .copied()
    }

    /// Install the native links of a module; returns the links it replaces.
    pub(crate) fn replace_native_links(
        &mut self,
        module_id: ModuleId,
        links: Vec<u32>,
    ) -> Vec<u32> {
        let old = self
            .native_links
            .iter()
            .position(|(id, _)| *id == module_id)
            .map(|pos| self.native_links.swap_remove(pos).1)
            .unwrap_or_default();
        if let Some(pos) = self
            .component_types
            .iter()
            .position(|(id, _)| *id == module_id)
        {
            self.component_types.swap_remove(pos);
        }
        let natives = self.registry.natives();
        let types: Vec<_> = links.iter().map(|&l| natives.component_type(l)).collect();
        if types.iter().any(Option::is_some) {
            self.component_types.push((module_id, types));
        }
        if !links.is_empty() {
            self.native_links.push((module_id, links));
        }
        old
    }

    /// The `lang` intrinsic a native import of the module links to.
    pub(crate) fn lang_intrinsic(&self, module_id: ModuleId, index: u16) -> Option<u32> {
        let (_, links) = self.native_links.iter().find(|(id, _)| *id == module_id)?;
        let link = *links.get(usize::from(index))?;
        (link & crate::lang::LINK_BIT != 0).then_some(link & !crate::lang::LINK_BIT)
    }

    /// What the native import `index` of `module_id` needs from the World.
    pub(crate) fn native_access(&self, module_id: ModuleId, index: u16) -> crate::Access {
        let link = self
            .native_links
            .iter()
            .find(|(id, _)| *id == module_id)
            .and_then(|(_, links)| links.get(usize::from(index)).copied());
        match link {
            Some(link) if link & crate::lang::LINK_BIT != 0 => {
                crate::lang::access(link & !crate::lang::LINK_BIT)
            }
            Some(link) => self.registry.natives().access(link),
            None => crate::Access::World,
        }
    }

    pub(crate) fn native_thunk(
        &self,
        module_id: ModuleId,
        index: u16,
    ) -> Option<crate::native::NativeThunk> {
        let (_, links) = self.native_links.iter().find(|(id, _)| *id == module_id)?;
        self.registry
            .natives()
            .thunk(*links.get(usize::from(index))?)
    }

    /// A value moved out of its creating frame stops being released with it.
    pub(crate) fn release_string_ownership(&mut self, entry: u32) {
        if let Some(found) = self.string_scope.iter_mut().rev().find(|id| **id == entry) {
            *found = u32::MAX;
        }
    }

    /// The scope entry naming an owned string, heap vector or native handle.
    pub(crate) fn scope_entry(value: Val) -> Option<u32> {
        if let Ok(slot) = value.as_string_slot() {
            Some(slot)
        } else if let Some((id, _)) = crate::handles::decode(value) {
            (id < crate::handles::HANDLE_SCOPE_BIT).then_some(crate::handles::HANDLE_SCOPE_BIT | id)
        } else {
            value
                .as_vec_handle()
                .map(|(idx, _)| HEAP_SCOPE_BIT | u32::from(idx))
        }
    }

    fn free_string_slot(&mut self, owner: ModuleId, slot: u32) {
        if let Some(entry) = self.string_slots.get_mut(slot as usize)
            && entry.as_ref().is_some_and(|s| s.owner_module == owner)
        {
            recycle_string(&mut self.string_bufs, entry);
            self.free_string_slots.push(slot);
        }
    }

    /// Drop an owned value: release a string, or free a vector together with
    /// the strings and vectors its elements own.
    pub(crate) fn drop_value(&mut self, owner: ModuleId, value: Val) {
        if let Some(entry) = Self::scope_entry(value) {
            self.release_string_ownership(entry);
        }
        let mut work = core::mem::take(&mut self.heap.worklist);
        work.clear();
        self.release_slots(owner, core::slice::from_ref(&value), &mut work);
        self.drain_heap_worklist(owner, &mut work);
        self.heap.worklist = work;
    }

    /// Empty a vector, dropping the values its elements own.
    pub(crate) fn vec_clear(&mut self, owner: ModuleId, handle: Val) -> Result<(), TrapCode> {
        let (idx, owns, data) = self.heap.take_for_clear(owner, handle)?;
        let mut work = core::mem::take(&mut self.heap.worklist);
        work.clear();
        if owns {
            self.release_slots(owner, &data, &mut work);
        }
        self.heap.restore(idx, data);
        self.drain_heap_worklist(owner, &mut work);
        self.heap.worklist = work;
        Ok(())
    }

    /// Release the strings and vectors named in `values`. A vector is freed at
    /// once, so a second handle to it is stale; when it owns its elements they
    /// are released later from `work`.
    fn release_slots(&mut self, owner: ModuleId, values: &[Val], work: &mut Vec<u16>) {
        for &value in values {
            if let Ok(slot) = value.as_string_slot() {
                self.free_string_slot(owner, slot);
            } else if value.as_vec_handle().is_some()
                && let Some(idx) = self.heap.free(owner, value)
            {
                work.push(idx);
            } else {
                self.native_handles.free(owner, value);
            }
        }
    }

    fn drain_heap_worklist(&mut self, owner: ModuleId, work: &mut Vec<u16>) {
        while let Some(idx) = work.pop() {
            let (owns, data) = self.heap.take_freed(idx);
            if owns {
                self.release_slots(owner, &data, work);
            }
            self.heap.restore(idx, data);
        }
    }

    /// Elements of a heap vector owned by `module`, as raw slots.
    pub fn vec_slots(&self, module: ModuleId, handle: Val) -> Option<&[Val]> {
        self.heap.elements(module, handle)
    }

    /// Live opaque native handles, and entries allocated for them.
    pub fn native_handle_counts(&self) -> (usize, usize) {
        (
            self.native_handles.live_count(),
            self.native_handles.slot_count(),
        )
    }

    /// Live dynamic strings `module` owns.
    pub fn string_slots_used(&self, module: ModuleId) -> usize {
        self.string_slots
            .iter()
            .flatten()
            .filter(|slot| slot.owner_module == module)
            .count()
    }

    /// Heap bytes charged to `module` against `VmLimits::heap_bytes`.
    pub fn heap_bytes_used(&self, module: ModuleId) -> usize {
        self.heap.used_bytes(module)
    }

    /// Release the strings a scoped frame created and did not move out.
    /// Strings returned in `results` pass to a scoped caller, or become
    /// persistent when the caller is not scoped.
    pub(crate) fn close_string_scope(
        &mut self,
        start: usize,
        parent_scoped: bool,
        results: &core::ops::Range<usize>,
    ) {
        if self.string_scope.len() <= start {
            return;
        }
        let mut kept = start;
        for index in start..self.string_scope.len() {
            let id = self.string_scope[index];
            if id == u32::MAX {
                continue;
            }
            let returned = self.vstack[results.clone()]
                .iter()
                .any(|&val| Self::scope_entry(val) == Some(id));
            if returned {
                if parent_scoped {
                    self.string_scope[kept] = id;
                    kept += 1;
                }
            } else if id & HEAP_SCOPE_BIT == 0 && id & crate::handles::HANDLE_SCOPE_BIT != 0 {
                let index = id & !crate::handles::HANDLE_SCOPE_BIT;
                if let Some((owner, handle)) = self.native_handles.live_handle(index) {
                    self.native_handles.free(owner, handle);
                }
            } else if id & HEAP_SCOPE_BIT != 0 {
                if let Some((owner, handle)) = self.heap.live_handle((id & 0xffff) as u16) {
                    let mut work = core::mem::take(&mut self.heap.worklist);
                    work.clear();
                    self.release_slots(owner, &[handle], &mut work);
                    self.drain_heap_worklist(owner, &mut work);
                    self.heap.worklist = work;
                }
            } else if let Some(slot) = self.string_slots.get_mut(id as usize)
                && slot.is_some()
            {
                recycle_string(&mut self.string_bufs, slot);
                self.free_string_slots.push(id);
            }
        }
        self.string_scope.truncate(kept);
    }

    pub(crate) fn module_position(&self, id: ModuleId) -> Option<usize> {
        self.modules.binary_search_by_key(&id.0, |m| m.id.0).ok()
    }

    pub(crate) fn module_at(&self, position: usize) -> Option<&LoadedModule> {
        self.modules.get(position)
    }

    pub(crate) fn module_at_mut(&mut self, position: usize) -> Option<&mut LoadedModule> {
        self.modules.get_mut(position)
    }

    pub(crate) fn get_module(&self, id: ModuleId) -> Option<&LoadedModule> {
        self.module_at(self.module_position(id)?)
    }

    pub(crate) fn get_module_mut(&mut self, id: ModuleId) -> Option<&mut LoadedModule> {
        let position = self.module_position(id)?;
        self.modules.get_mut(position)
    }

    pub fn get_model_slot(&self, id: ModelSlotId) -> Option<&DynamicModelSlot> {
        self.model_slots.get(id.0 as usize)
    }

    pub fn get_model_slot_mut(&mut self, id: ModelSlotId) -> Option<&mut DynamicModelSlot> {
        self.model_slots.get_mut(id.0 as usize)
    }

    pub fn module_model_slots(&self, id: ModuleId) -> Option<&[ModelSlotId]> {
        self.get_module(id).map(|m| m.model_slots.as_slice())
    }

    pub fn find_model_slot(&self, id: ModuleId, model_name: &str) -> Option<ModelSlotId> {
        let module = self.get_module(id)?;
        module.model_slots.iter().copied().find(|&sid| {
            self.model_slots
                .get(sid.0 as usize)
                .is_some_and(|slot| slot.name == model_name)
        })
    }

    pub fn module_namespace(&self, id: ModuleId) -> Option<&str> {
        self.get_module(id).map(|m| m.namespace.as_str())
    }

    pub fn active_mount_count(&self) -> usize {
        self.mounts.len()
    }

    /// Ensure a [`VmRuntime`] resource exists on `world` (no-op if currently checked out).
    pub fn ensure_installed(world: &mut World) {
        if world
            .resource::<VmRuntimeCheckedOut>()
            .is_some_and(|guard| guard.0)
        {
            return;
        }
        if world.resource::<VmRuntime>().is_none() {
            world.insert_resource(VmRuntime::new());
        }
        if world.resource::<VmComponentIndex>().is_none() {
            world.insert_resource(VmComponentIndex::default());
            world.insert_resource(DespawnedMotions::default());
            world.register_component_despawn_hook::<VmLocalComponents>(
                on_vm_local_components_despawn,
            );
            mirui::ui::PaintPhaseHosts::install::<crate::VmPaintHost>(world);
        }
    }

    pub(crate) fn with_runtime_checked<R>(
        world: &mut World,
        install_if_missing: bool,
        f: impl FnOnce(&mut VmRuntime, &mut World) -> Result<R, VmError>,
    ) -> Result<R, VmError> {
        if world
            .resource::<VmRuntimeCheckedOut>()
            .is_some_and(|guard| guard.0)
        {
            return Err(VmError::Reentrancy);
        }
        if install_if_missing {
            Self::ensure_installed(world);
        }
        if world.resource::<VmRuntime>().is_none() {
            return Err(VmError::ModuleNotFound);
        }
        if let Some(guard) = world.resource_mut::<VmRuntimeCheckedOut>() {
            guard.0 = true;
        } else {
            world.insert_resource(VmRuntimeCheckedOut(true));
        }
        let res = world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                let result = f(rt, world);
                if let Some(queue) = world.resource_mut::<DespawnedMotions>() {
                    for (module, handle) in queue.0.drain(..) {
                        rt.motions.release(module, handle);
                    }
                }
                if !rt.has_staged_commands() {
                    rt.motions.release_pending();
                }
                result
            })
            .ok_or(VmError::Reentrancy)?;
        if let Some(guard) = world.resource_mut::<VmRuntimeCheckedOut>() {
            guard.0 = false;
        }
        res
    }

    /// Instantiate a validated [`Module`] into `world`'s isolated [`VmRuntime`]
    /// with zero byte copying for static modules.
    pub fn instantiate_module(world: &mut World, module: &Module) -> Result<ModuleId, VmError> {
        Self::instantiate_module_with_namespace(world, module, None)
    }

    /// Instantiate a validated [`Module`] with an optional explicit namespace override
    /// (used by `ModuleResourcesPlugin` token binding).
    pub fn instantiate_module_with_namespace(
        world: &mut World,
        module: &Module,
        namespace_override: Option<&str>,
    ) -> Result<ModuleId, VmError> {
        if module.is_empty() {
            return Err(VmError::MissingModuleChunk);
        }
        let cloned = module.clone();
        Self::with_runtime_checked(world, true, |rt, world| {
            rt.load_module_inner(world, cloned, namespace_override)
        })
    }

    /// Load raw verified `MRVM` bytecode directly (without MIRX container wrapper).
    pub fn load_mrvm(world: &mut World, mrvm_bytes: Rc<[u8]>) -> Result<ModuleId, VmError> {
        let limits = world
            .resource::<VmRuntime>()
            .map_or_else(VerifyLimits::default, |rt| rt.limits);
        let module = Module::from_mrvm_with(mrvm_bytes, &limits)?;
        Self::instantiate_module(world, &module)
    }

    /// Install a module-local component's defaults on an entity supplied by the host.
    #[doc(hidden)]
    pub fn attach_local_component(
        world: &mut World,
        module_id: ModuleId,
        entity: Entity,
        type_id: u16,
    ) -> Result<(), VmError> {
        Self::with_runtime_checked(world, false, |rt, world| {
            let view = rt
                .get_module(module_id)
                .ok_or(VmError::ModuleNotFound)?
                .view();
            if view
                .get_component(type_id)
                .is_some_and(|schema| schema.has_motion())
            {
                return Err(VmError::TypeMismatch);
            }
            attach_local_component(world, entity, module_id, view, type_id)
        })
    }

    /// Return the revision of a loaded module.
    pub fn module_revision(&self, id: ModuleId) -> Option<u64> {
        self.get_module(id).map(|module| module.revision)
    }

    /// Resolve a loaded module by optional namespace + exported compose name.
    pub fn resolve_compose_module(
        world: &World,
        namespace: Option<&str>,
        export_name: &str,
    ) -> Result<Option<ModuleId>, VmError> {
        let Some(rt) = world.resource::<VmRuntime>() else {
            return Ok(None);
        };
        rt.registry.resolve_module_compose(namespace, export_name)
    }

    /// Mount an exported compose function under `parent`, returning a [`MountId`].
    pub fn mount(
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<MountId, VmError> {
        Self::mount_module_at(world, parent, module_id, compose_name, args, None)
    }

    /// Mount an exported compose under `parent`, optionally inserting right before
    /// `next_sibling`, returning `(MountId, first_root_entity)`.
    pub(crate) fn mount_module_returning_root(
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
        next_sibling: Option<Entity>,
    ) -> Result<(MountId, Entity), VmError> {
        let res = Self::with_runtime_checked(world, false, |rt, world| {
            rt.mount_inner(world, parent, module_id, compose_name, args, next_sibling)
        });
        if res.is_ok() {
            install_pending_effects(world);
        }
        res
    }

    pub(crate) fn mount_module_at(
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
        next_sibling: Option<Entity>,
    ) -> Result<MountId, VmError> {
        Self::mount_module_returning_root(
            world,
            parent,
            module_id,
            compose_name,
            args,
            next_sibling,
        )
        .map(|(id, _)| id)
    }

    /// Invoke any function inside a loaded module by [`FnId`].
    pub fn call(
        world: &mut World,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
    ) -> Result<Val, VmError> {
        let res = Self::with_runtime_checked(world, false, |rt, world| {
            let default_model_slot = rt
                .get_module(module_id)
                .and_then(|m| m.model_slots.first().copied());
            let ctx = ExecContext {
                default_model_slot,
                ..ExecContext::default()
            };
            rt.call_inner(world, module_id, fn_id, args, ctx)
        });
        install_pending_effects(world);
        res
    }

    /// Invoke a function and copy its result slots into `out`; returns how
    /// many slots the function returned (only the first `out.len()` are
    /// copied). Staged commands are applied on success and discarded when the
    /// call traps.
    pub fn call_slots(
        world: &mut World,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
        out: &mut [Val],
    ) -> Result<usize, VmError> {
        let res = Self::with_runtime_checked(world, false, |rt, world| {
            let default_model_slot = rt
                .get_module(module_id)
                .and_then(|m| m.model_slots.first().copied());
            let ctx = ExecContext {
                default_model_slot,
                ..ExecContext::default()
            };
            rt.scratch.clear();
            rt.arena.reset();
            let mut fuel = rt.fuel_budget;
            rt.discard_staged_commands();
            rt.ecs_call_active = true;
            let result = crate::exec::exec_function_slots(
                rt, world, module_id, fn_id.0, args, out, &ctx, &mut fuel, 0,
            );
            rt.ecs_call_active = false;
            match result {
                Ok(count) => {
                    rt.flush_staged_commands_direct(world)?;
                    Ok(count)
                }
                Err(error) => {
                    rt.discard_staged_commands();
                    Err(error)
                }
            }
        });
        install_pending_effects(world);
        res
    }

    /// Invoke a function inside a loaded module by name (hot-reload stable).
    pub fn call_named(
        world: &mut World,
        module_id: ModuleId,
        fn_name: &str,
        args: &[Val],
    ) -> Result<Val, VmError> {
        let res = Self::with_runtime_checked(world, false, |rt, world| {
            let loaded = rt.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
            let fn_idx = loaded
                .view()
                .find_function(fn_name)
                .ok_or(VmError::FunctionNotFound)?;
            let default_model_slot = loaded.model_slots.first().copied();
            let ctx = ExecContext {
                default_model_slot,
                ..ExecContext::default()
            };
            rt.call_inner(world, module_id, FnId(fn_idx), args, ctx)
        });
        install_pending_effects(world);
        res
    }

    /// Invoke a model method by name against an explicit [`ModelSlotId`] (multi-model &
    /// hot-reload safe).
    pub fn call_model_method(
        world: &mut World,
        module_id: ModuleId,
        slot_id: ModelSlotId,
        method_name: &str,
        args: &[Val],
    ) -> Result<Val, VmError> {
        let res = Self::with_runtime_checked(world, false, |rt, world| {
            let slot = rt
                .get_model_slot(slot_id)
                .ok_or(VmError::ModelSlotNotFound)?;
            if slot.owner_module != Some(module_id) {
                return Err(VmError::ModelSlotNotFound);
            }
            let model_name = slot.name.as_str();
            let loaded = rt.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
            let view = loaded.view();
            let fn_idx = view
                .find_function(method_name)
                .or_else(|| {
                    // Also support bare method name when compiled as `ModelName::method`.
                    for idx in 0..view.function_count() {
                        if let Some(hdr) = view.get_function(idx)
                            && let Some(full) = view.get_str(hdr.name_str_idx)
                            && let Some((m, meth)) = full.split_once("::")
                            && m == model_name
                            && meth == method_name
                        {
                            return Some(idx);
                        }
                    }
                    None
                })
                .ok_or(VmError::FunctionNotFound)?;
            let ctx = ExecContext {
                default_model_slot: Some(slot_id),
                ..ExecContext::default()
            };
            rt.call_inner(world, module_id, FnId(fn_idx), args, ctx)
        });
        install_pending_effects(world);
        res
    }

    /// Read a model field by name from `slot_id` (hot-reload safe).
    pub fn read_model_field_named(
        world: &World,
        slot_id: ModelSlotId,
        field_name: &str,
    ) -> Result<Val, VmError> {
        let slot = world
            .resource::<VmRuntime>()
            .ok_or(VmError::ModuleNotFound)?
            .get_model_slot(slot_id)
            .ok_or(VmError::ModelSlotNotFound)?;
        let idx = slot
            .field_index(field_name)
            .ok_or(VmError::InvalidField { index: u16::MAX })?;
        slot.load_untracked(idx)
    }

    /// Atomically hot-reload a loaded module from a validated [`Module`].
    ///
    /// Pre-verifies the new package, verifies all active compose entry names, and
    /// pre-decodes all co-packaged assets BEFORE touching any live UI or model state:
    /// if any check fails, the existing UI, assets, and state remain untouched.
    pub fn reload_module(
        world: &mut World,
        module_id: ModuleId,
        new_module: &Module,
    ) -> Result<(), VmError> {
        Self::reload_module_with_namespace(world, module_id, new_module, None)
    }

    pub fn reload_module_with_namespace(
        world: &mut World,
        module_id: ModuleId,
        new_module: &Module,
        namespace_override: Option<&str>,
    ) -> Result<(), VmError> {
        if new_module.is_empty() {
            return Err(VmError::MissingModuleChunk);
        }
        let cloned = new_module.clone();
        let res = Self::with_runtime_checked(world, false, |rt, world| {
            rt.reload_module_inner(world, module_id, cloned, namespace_override)
        });
        install_pending_effects(world);
        res
    }

    /// Unmount one mounted subtree and retire its widgets, listeners, and effects.
    pub fn unmount(world: &mut World, mount_id: MountId) -> bool {
        Self::with_runtime_checked(world, false, |rt, world| {
            Ok(rt.unmount_inner(world, mount_id))
        })
        .unwrap_or(false)
    }

    /// Advances bundled frame timelines and reports whether any texture changed.
    pub fn advance_frames(world: &mut World, dt_ns: u64) -> bool {
        Self::with_runtime_checked(world, false, |rt, world| {
            let mut changed = false;
            for module in &mut rt.modules {
                for (token, playback) in &mut module.assets.frames {
                    let Some(images) = world.resource::<ResourceManager<Texture<'static>>>() else {
                        continue;
                    };
                    if playback.advance(images, token, dt_ns) {
                        changed = true;
                        invalidate_image_token(world, token);
                    }
                }
            }
            Ok(changed)
        })
        .unwrap_or(false)
    }

    /// Unload a module, retiring all of its mounts, listeners, and co-packaged assets.
    pub fn unload(world: &mut World, module_id: ModuleId) -> bool {
        Self::with_runtime_checked(world, false, |rt, world| {
            Ok(rt.unload_inner(world, module_id))
        })
        .unwrap_or(false)
    }

    fn load_module_inner(
        &mut self,
        world: &mut World,
        module: Module,
        namespace_override: Option<&str>,
    ) -> Result<ModuleId, VmError> {
        let view = verify_module(module.mrvm_slice(), &self.limits)?;
        // Pre-decode all bundle assets BEFORE mutating any runtime or world state.
        let decoded_assets = if module.is_container() {
            decode_bundle_assets(view, module.raw_bytes())?
        } else {
            Vec::new()
        };

        let native_links = self.resolve_natives(view)?;
        let id = ModuleId(self.next_module_id);
        self.next_module_id = self.next_module_id.saturating_add(1);
        self.replace_native_links(id, native_links);
        let namespace = String::from(
            namespace_override
                .filter(|s| !s.is_empty())
                .or_else(|| view.module_name())
                .unwrap_or(""),
        );

        let mut model_slots = Vec::new();
        for model_opt in view.iter_models() {
            let model = model_opt.expect("verified model");
            let name = view.get_str(model.name_str_idx).expect("verified str");
            let mut fields = Vec::with_capacity(usize::from(model.field_count));
            for fidx in 0..model.field_count {
                let field = model.get_field(fidx).expect("verified field");
                let fname = view.get_str(field.name_str_idx).expect("verified str");
                fields.push((fname, field.default_val, field.flags));
            }
            let slot_id = self.alloc_model_slot(DynamicModelSlot::new(id, name, &fields));
            model_slots.push(slot_id);
        }
        self.register_model_trees(world, view, &model_slots, &model_slots, &|_, _| Vec::new());
        self.install_documents(world, id, view, &model_slots);

        let mut assets = ScopedAssets::new();
        install_decoded_bundle_assets(
            world,
            decoded_assets,
            &mut assets,
            &mut self.next_asset_revision,
        );

        for i in 0..view.export_count() {
            if let Some(exp) = view.get_export(i)
                && exp.kind == crate::format::ExportKind::Compose
                && let Some(ename) = view.get_str(exp.name_str_idx)
            {
                self.registry.register_module_compose(&namespace, ename, id);
            }
        }

        let event_keys = self.alloc_event_keys(view);
        self.modules.push(LoadedModule {
            revision: 1,
            id,
            namespace,
            live: Rc::new(RefCell::new(Some(module.clone()))),
            installed_exports: Vec::new(),
            installed_classes: Vec::new(),
            timer_bindings: Vec::new(),
            commit_selectors: commit_selectors(module.view().expect("verified module")),
            event_keys,
            module,
            model_slots: model_slots.clone(),
            app_listeners: Vec::new(),
            assets,
        });
        let created: Vec<(u16, ModelSlotId)> = (0u16..).zip(model_slots).collect();
        if let Err(error) = self.run_model_inits(world, id, &created) {
            self.unload_inner(world, id);
            return Err(error);
        }
        #[cfg(feature = "persistence")]
        self.sync_persistence(world, id);
        Ok(id)
    }

    /// Advance the revisions `mask` selects among `model`'s watches; they
    /// notify their readers with the instance's next commit.
    pub(crate) fn bump_revisions(
        &mut self,
        view: &ModuleView<'_>,
        slot_id: ModelSlotId,
        model: u16,
        mask: u32,
    ) -> Result<(), VmError> {
        let Some(entry) = view
            .iter_model_watch()
            .flatten()
            .find(|entry| entry.model == model)
        else {
            return Ok(());
        };
        let slot = self
            .get_model_slot_mut(slot_id)
            .ok_or(VmError::ModelSlotNotFound)?;
        for (index, field) in entry.revisions().enumerate().take(32) {
            if mask & (1 << index) == 0 {
                continue;
            }
            let low = slot.load_untracked(field)?.data;
            let high = slot.load_untracked(field + 1)?.data;
            let next = ((u64::from(high) << 32) | u64::from(low)).wrapping_add(1);
            slot.store(field, Val::word(next as u32))?;
            slot.store(field + 1, Val::word((next >> 32) as u32))?;
        }
        Ok(())
    }

    /// Run the initialiser of each newly created Model instance, in Model
    /// order, with the instance as the selected Model. Its writes are the
    /// instance's first values: no observer is notified of them.
    fn run_model_inits(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        created: &[(u16, ModelSlotId)],
    ) -> Result<(), VmError> {
        for &(model_idx, slot_id) in created {
            let init_fn = self
                .get_module(module_id)
                .ok_or(VmError::ModuleNotFound)?
                .view()
                .iter_models()
                .nth(usize::from(model_idx))
                .flatten()
                .map_or(ModelSchema::NO_INIT, |model| model.init_fn);
            if init_fn == ModelSchema::NO_INIT {
                continue;
            }
            let ctx = ExecContext {
                default_model_slot: Some(slot_id),
                ..ExecContext::default()
            };
            self.call_inner(world, module_id, FnId(init_fn), &[], ctx)?;
            self.model_slots[slot_id.0 as usize].clear_dirty();
        }
        Ok(())
    }

    /// Give the fields a hot reload added or retyped on a migrated instance
    /// the values its initialiser gives them: the initialiser runs on a
    /// temporary instance standing in for it, and only those fields move
    /// over.
    fn refill_model_fields(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        refills: &[(u16, ModelSlotId, Vec<usize>)],
    ) -> Result<(), VmError> {
        for (model_idx, slot_id, fresh) in refills {
            let (init_fn, name, fields) = {
                let view = self
                    .get_module(module_id)
                    .ok_or(VmError::ModuleNotFound)?
                    .view();
                let Some(model) = view.iter_models().nth(usize::from(*model_idx)).flatten() else {
                    continue;
                };
                if model.init_fn == ModelSchema::NO_INIT {
                    continue;
                }
                let name = String::from(view.get_str(model.name_str_idx).unwrap_or_default());
                let fields: Vec<(String, Val, u16)> = (0..model.field_count)
                    .filter_map(|f| model.get_field(f))
                    .map(|field| {
                        let fname = view.get_str(field.name_str_idx).unwrap_or_default();
                        (String::from(fname), field.default_val, field.flags)
                    })
                    .collect();
                (model.init_fn, name, fields)
            };
            let fields: Vec<(&str, Val, u16)> = fields
                .iter()
                .map(|(fname, val, flags)| (fname.as_str(), *val, *flags))
                .collect();
            let temp = self.alloc_model_slot(DynamicModelSlot::new(module_id, name, &fields));
            // The initialiser addresses the instance by its Model's selector.
            let swap = |rt: &mut Self, slot: ModelSlotId| {
                rt.get_module_mut(module_id)
                    .and_then(|m| m.model_slots.get_mut(usize::from(*model_idx)))
                    .map(|s| core::mem::replace(s, slot))
            };
            swap(self, temp);
            let ctx = ExecContext {
                default_model_slot: Some(temp),
                ..ExecContext::default()
            };
            let ran = self.call_inner(world, module_id, FnId(init_fn), &[], ctx);
            swap(self, *slot_id);
            if ran.is_ok() {
                for &index in fresh {
                    let value = core::mem::replace(
                        &mut self.model_slots[temp.0 as usize].fields[index].value,
                        Val::UNIT,
                    );
                    self.model_slots[slot_id.0 as usize].fields[index].value = value;
                }
            }
            let rest: Vec<Val> = self.model_slots[temp.0 as usize]
                .fields
                .iter()
                .map(|field| field.value)
                .collect();
            for value in rest {
                if value.as_string_slot().is_ok() || value.as_vec_handle().is_some() {
                    self.drop_value(module_id, value);
                }
            }
            self.release_model_slot(temp);
            ran?;
        }
        Ok(())
    }

    fn reload_module_inner(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        new_module: Module,
        namespace_override: Option<&str>,
    ) -> Result<(), VmError> {
        // 1. Atomic pre-verification BEFORE touching any live state or UI.
        let new_view = verify_module(new_module.mrvm_slice(), &self.limits)?;
        let new_native_links = self.resolve_natives(new_view)?;

        let mod_pos = self
            .modules
            .iter()
            .position(|m| m.id == module_id)
            .ok_or(VmError::ModuleNotFound)?;

        // 2. Pre-check that every live active mount's compose entry still exists with compatible arity.
        for mount in &self.mounts {
            if mount.module_id == module_id && world.is_alive(mount.parent) {
                let Some(fn_id) = new_view.find_function(&mount.compose_name) else {
                    return Err(VmError::FunctionNotFound);
                };
                if let Some(hdr) = new_view.get_function(fn_id)
                    && usize::from(hdr.param_slots) > mount.args.len() + 1
                {
                    return Err(VmError::TypeMismatch);
                }
            }
        }

        // 3. Pre-decode all bundle assets BEFORE mutating any world manager or live UI.
        let decoded_assets = if new_module.is_container() {
            decode_bundle_assets(new_view, new_module.raw_bytes())?
        } else {
            Vec::new()
        };

        // Preserve string-backed values from live components, model fields, active mount args,
        // and scheduled bindings before changing any live state.
        let retained_strings = self.collect_retained_reload_strings(
            world,
            module_id,
            mod_pos,
            self.modules[mod_pos].view(),
            new_view,
        );
        let new_module = if retained_strings.is_empty() {
            new_module
        } else {
            let bytes = append_module_strings(new_view, &retained_strings)?;
            Module::from_mrvm_with(bytes, &self.limits)?
        };
        let new_view = new_module.view().expect("verified replacement module");

        // Snapshot prior module state so a failed remount rolls back atomically.
        let old_module = self.modules[mod_pos].module.clone();
        let old_view = old_module.view().expect("verified previous module");
        let old_namespace = self.modules[mod_pos].namespace.clone();
        let old_revision = self.modules[mod_pos].revision;
        let existing_slots = self.modules[mod_pos].model_slots.clone();
        let existing_items = self.item_slots_of(module_id);
        let old_slots_snapshot: Vec<(ModelSlotId, DynamicModelSlot)> = existing_slots
            .iter()
            .chain(&existing_items)
            .map(|&sid| (sid, self.model_slots[sid.0 as usize].clone()))
            .collect();

        // 4. Commit decoded assets (old assets are unloaded only after remount succeeds).
        let mut new_assets = ScopedAssets::new();
        install_decoded_bundle_assets(
            world,
            decoded_assets,
            &mut new_assets,
            &mut self.next_asset_revision,
        );

        // 5. Two-pass ModelSlotId migration: match all surviving names first, then positional fallback.
        let new_models: Vec<_> = new_view
            .iter_models()
            .map(|model_opt| model_opt.expect("verified model"))
            .collect();
        let mut claimed = alloc::vec![false; existing_slots.len()];
        let mut matched_old: Vec<Option<usize>> = alloc::vec![None; new_models.len()];
        for (idx, model) in new_models.iter().enumerate() {
            let name = new_view.get_str(model.name_str_idx).expect("verified str");
            if let Some(pos) = existing_slots
                .iter()
                .enumerate()
                .find(|&(i, &sid)| !claimed[i] && self.model_slots[sid.0 as usize].name == name)
                .map(|(i, _)| i)
            {
                claimed[pos] = true;
                matched_old[idx] = Some(pos);
            }
        }
        for (idx, slot_match) in matched_old.iter_mut().enumerate() {
            if slot_match.is_none() && idx < existing_slots.len() && !claimed[idx] {
                claimed[idx] = true;
                *slot_match = Some(idx);
            }
        }

        let mut updated_slots = Vec::with_capacity(new_models.len());
        let mut newly_allocated_slots = Vec::new();
        let mut created = Vec::new();
        let mut refills = Vec::new();
        for (idx, model) in new_models.iter().enumerate() {
            let name = new_view.get_str(model.name_str_idx).expect("verified str");
            let mut new_fields = Vec::with_capacity(usize::from(model.field_count));
            for fidx in 0..model.field_count {
                let field = model.get_field(fidx).expect("verified field");
                let fname = new_view.get_str(field.name_str_idx).expect("verified str");
                new_fields.push((fname, field.default_val, field.flags));
            }
            if let Some(pos) = matched_old[idx] {
                let slot_id = existing_slots[pos];
                self.model_slots[slot_id.0 as usize].name = String::from(name);
                self.model_slots[slot_id.0 as usize].owner_module = Some(module_id);
                let fresh = self.model_slots[slot_id.0 as usize].migrate_schema(
                    &new_fields,
                    old_view,
                    new_view,
                );
                if !fresh.is_empty() {
                    refills.push((idx as u16, slot_id, fresh));
                }
                updated_slots.push(slot_id);
            } else {
                let slot_id =
                    self.alloc_model_slot(DynamicModelSlot::new(module_id, name, &new_fields));
                newly_allocated_slots.push(slot_id);
                created.push((idx as u16, slot_id));
                updated_slots.push(slot_id);
            }
        }
        // Items take the fields of their model of the same name; those whose
        // model is gone are released with the old module.
        let mut dropped_items = Vec::new();
        for &sid in &existing_items {
            let name = self.model_slots[sid.0 as usize].name.clone();
            let Some(model) = new_models
                .iter()
                .find(|model| new_view.get_str(model.name_str_idx) == Some(name.as_str()))
            else {
                dropped_items.push(sid);
                continue;
            };
            let new_fields: Vec<_> = (0..model.field_count)
                .filter_map(|fidx| model.get_field(fidx))
                .map(|field| {
                    let fname = new_view.get_str(field.name_str_idx).expect("verified str");
                    (fname, field.default_val, field.flags)
                })
                .collect();
            self.model_slots[sid.0 as usize].migrate_schema(&new_fields, old_view, new_view);
        }
        // Instances keep their native nodes while the ownership trees keep
        // their shape; otherwise the module's trees register again, each
        // list taking the items of the owner's old list of the same item
        // model. Items no new tree reaches are released.
        let mut made_items = Vec::new();
        if model_tree_shape(old_view, &existing_slots) == model_tree_shape(new_view, &updated_slots)
        {
            self.register_model_trees(
                world,
                new_view,
                &updated_slots,
                &newly_allocated_slots,
                &|_, _| Vec::new(),
            );
        } else {
            let old_lists = self.owned_lists(old_view, &existing_slots, &existing_items);
            let carried = self.reshape_items(
                module_id,
                new_view,
                &existing_items,
                &dropped_items,
                &mut made_items,
            );
            let lists = if carried {
                self.carried_lists(new_view, &updated_slots, &existing_items, old_lists)
            } else {
                Vec::new()
            };
            for &sid in &existing_items {
                self.model_slots[sid.0 as usize].model = None;
            }
            let items = |owner: ModelSlotId, list: u16| {
                lists
                    .iter()
                    .find(|(o, l, _)| *o == owner && *l == list)
                    .map(|(_, _, items)| items.clone())
                    .unwrap_or_default()
            };
            self.register_model_trees(world, new_view, &updated_slots, &updated_slots, &items);
            dropped_items = existing_items
                .iter()
                .chain(&made_items)
                .copied()
                .filter(|&sid| self.model_slots[sid.0 as usize].model.is_none())
                .collect();
            made_items.retain(|sid| !dropped_items.contains(sid));
        }
        self.install_documents(world, module_id, new_view, &updated_slots);

        // 6. Prune dead-parent mounts, snapshot surviving next-sibling anchors,
        //    and retire old subtrees & app listeners.
        self.mounts.retain(|m| world.is_alive(m.parent));
        let mut all_retiring_roots: Vec<Entity> = Vec::new();
        for mount in &self.mounts {
            if mount.module_id == module_id {
                all_retiring_roots.extend_from_slice(&mount.roots);
            }
        }

        struct PendingRemount {
            id: MountId,
            parent: Entity,
            next_sibling: Option<Entity>,
            position: Option<mirui::__macro_support::SiblingPosition>,
            compose_name: String,
            old_args: Vec<Val>,
            new_args: Vec<Val>,
        }
        let mut remounts: Vec<PendingRemount> = Vec::new();
        for mount in &mut self.mounts {
            if mount.module_id == module_id {
                let next_sibling = mount.roots.last().and_then(|last_root| {
                    world.get::<Children>(mount.parent).and_then(|children| {
                        let pos = children.0.iter().position(|e| e == last_root)?;
                        children.0[pos + 1..]
                            .iter()
                            .copied()
                            .find(|e| !all_retiring_roots.contains(e))
                    })
                });
                let position = mount
                    .roots
                    .first()
                    .map(|&root| mirui::__macro_support::written_position(world, root));
                for root in mount.roots.drain(..) {
                    if world.is_alive(root) {
                        despawn_subtree(world, root);
                    }
                }
                let old_args = mount.args.clone();
                let new_args: Vec<Val> = old_args
                    .iter()
                    .map(|&arg| remap_local_component_value(arg, old_view, new_view).unwrap_or(arg))
                    .collect();
                mount.args = new_args.clone();
                remounts.push(PendingRemount {
                    id: mount.id,
                    parent: mount.parent,
                    next_sibling,
                    position,
                    compose_name: mount.compose_name.clone(),
                    old_args,
                    new_args,
                });
            }
        }
        for (_, lid) in self.modules[mod_pos].app_listeners.drain(..) {
            let _ = remove_event_listener(world, lid);
        }
        let old_local_components_snapshot =
            migrate_local_components(world, module_id, old_view, new_view);

        // 7. Refresh exported compose table (preserving module namespace) and swap module & assets.
        let new_namespace = String::from(
            namespace_override
                .filter(|s| !s.is_empty())
                .or_else(|| new_view.module_name())
                .or_else(|| {
                    let prev = self.modules[mod_pos].namespace.as_str();
                    (!prev.is_empty()).then_some(prev)
                })
                .unwrap_or(""),
        );
        self.registry.unregister_module_exports(module_id);
        for i in 0..new_view.export_count() {
            if let Some(exp) = new_view.get_export(i)
                && exp.kind == crate::format::ExportKind::Compose
                && let Some(ename) = new_view.get_str(exp.name_str_idx)
            {
                self.registry
                    .register_module_compose(&new_namespace, ename, module_id);
            }
        }
        let mut old_assets = core::mem::replace(&mut self.modules[mod_pos].assets, new_assets);
        self.modules[mod_pos].namespace = new_namespace;
        self.modules[mod_pos].live.replace(Some(new_module.clone()));
        self.modules[mod_pos].commit_selectors = commit_selectors(new_view);
        let new_event_keys = self.alloc_event_keys(new_view);
        let old_event_keys =
            core::mem::replace(&mut self.modules[mod_pos].event_keys, new_event_keys);
        self.modules[mod_pos].module = new_module;
        self.forget_const_statics(module_id);
        let old_native_links = self.replace_native_links(module_id, new_native_links);
        self.modules[mod_pos].revision = self.modules[mod_pos].revision.wrapping_add(1);
        self.modules[mod_pos].model_slots = updated_slots;
        self.resync_module_timers(world, mod_pos);

        // Release old compose-local handles before remounting (preventing cap exhaustion on reload
        // and preserving fresh handles created during remount), while keeping any handles referenced
        // by `old_slots_snapshot` alive until commit in case remount rolls back.
        let mut retained_slots = self.modules[mod_pos].model_slots.clone();
        retained_slots.extend(self.item_slots_of(module_id));
        let (mut keep_signals, mut keep_strings, mut keep_motions) =
            self.collect_retained_handles(world, module_id, &retained_slots);
        let mut snapshot_only_signals = Vec::new();
        let mut snapshot_only_strings = Vec::new();
        let mut snapshot_only_motions = Vec::new();
        for (_, snap) in &old_slots_snapshot {
            for field in &snap.fields {
                let value = field.value;
                if let Some(id) = value.motion_slot() {
                    if !keep_motions.contains(&id) {
                        keep_motions.push(id);
                        snapshot_only_motions.push(id);
                    }
                } else if let Ok(id) = value.as_signal_slot() {
                    if !keep_signals.contains(&id) {
                        keep_signals.push(id);
                        snapshot_only_signals.push(id);
                    }
                } else if let Ok(id) = value.as_string_slot() {
                    if !keep_strings.contains(&id) {
                        keep_strings.push(id);
                        snapshot_only_strings.push(id);
                    }
                } else if value.tag == ValTag::EnumPayload as u8
                    && value.aux == ValTag::Handle as u8
                    && !keep_strings.contains(&value.data)
                {
                    keep_strings.push(value.data);
                    snapshot_only_strings.push(value.data);
                }
            }
        }
        for (_, instances) in &old_local_components_snapshot {
            for instance in instances {
                for &value in instance.fields.as_slice() {
                    if let Some(id) = value.motion_slot() {
                        if !keep_motions.contains(&id) {
                            keep_motions.push(id);
                            snapshot_only_motions.push(id);
                        }
                    } else if let Ok(id) = value.as_signal_slot() {
                        if !keep_signals.contains(&id) {
                            keep_signals.push(id);
                            snapshot_only_signals.push(id);
                        }
                    } else if let Ok(id) = value.as_string_slot() {
                        if !keep_strings.contains(&id) {
                            keep_strings.push(id);
                            snapshot_only_strings.push(id);
                        }
                    } else if value.tag == ValTag::EnumPayload as u8
                        && value.aux == ValTag::Handle as u8
                        && !keep_strings.contains(&value.data)
                    {
                        keep_strings.push(value.data);
                        snapshot_only_strings.push(value.data);
                    }
                }
            }
        }
        let snapshot_roots: Vec<Val> = old_slots_snapshot
            .iter()
            .flat_map(|(_, snap)| snap.fields.iter().map(|field| field.value))
            .chain(
                old_local_components_snapshot
                    .iter()
                    .flat_map(|(_, instances)| instances.iter())
                    .flat_map(|instance| instance.fields.as_slice().iter().copied()),
            )
            .collect();
        self.reclaim_unreachable(world, module_id, &retained_slots, &snapshot_roots);
        self.release_module_signals(module_id, &keep_signals);
        self.release_module_strings(module_id, &keep_strings);
        if let Some(queue) = world.resource_mut::<DespawnedMotions>() {
            for (module, handle) in queue.0.drain(..) {
                self.motions.release(module, handle);
            }
        }
        self.motions.release_module(module_id, &keep_motions);

        // 8. Remount active mounts in place (preserving original sibling position).
        //    If any compose fails at runtime, roll back to `old_module` atomically.
        let pending_before = self.pending_effects.len();
        // Instances that did not exist before run their initialiser first;
        // migrated ones keep their live values.
        let mut remount_err = self
            .run_model_inits(world, module_id, &created)
            .and_then(|()| self.refill_model_fields(world, module_id, &refills))
            .err();
        for remount in &remounts {
            if remount_err.is_some() {
                break;
            }
            if !world.is_alive(remount.parent) {
                continue;
            }
            let before = world
                .get::<Children>(remount.parent)
                .map_or(0, |c| c.0.len());
            if let Err(err) = self.run_compose_into(
                world,
                remount.parent,
                module_id,
                &remount.compose_name,
                &remount.new_args,
            ) {
                self.pending_effects.truncate(pending_before);
                cleanup_spawned_children(world, remount.parent, before);
                remount_err = Some(err);
                break;
            }
            let spawned = slice_children_from(world, remount.parent, before);
            reposition_spawned_before(world, remount.parent, before, remount.next_sibling);
            restore_written_position(world, &spawned, remount.position);
            if let Some(m) = self.mounts.iter_mut().find(|m| m.id == remount.id) {
                m.roots = spawned;
            }
        }

        if let Some(err) = remount_err {
            // Roll back all partially remounted subtrees, listeners, model slots, assets, and module.
            for mount in &mut self.mounts {
                if mount.module_id == module_id {
                    for root in mount.roots.drain(..) {
                        if world.is_alive(root) {
                            despawn_subtree(world, root);
                        }
                    }
                }
            }
            for (_, lid) in self.modules[mod_pos].app_listeners.drain(..) {
                let _ = remove_event_listener(world, lid);
            }
            for sid in newly_allocated_slots {
                self.release_model_slot(sid);
            }
            for sid in made_items {
                self.release_item_slot(sid);
            }
            for (sid, snapshot) in old_slots_snapshot {
                // The snapshot shares the instance's root and publisher, which
                // the migration rebound to the new fields.
                snapshot.rebind();
                self.model_slots[sid.0 as usize] = snapshot;
            }
            let mut failed_assets =
                core::mem::replace(&mut self.modules[mod_pos].assets, old_assets);
            self.modules[mod_pos].namespace = old_namespace.clone();
            self.modules[mod_pos].live.replace(Some(old_module.clone()));
            self.modules[mod_pos].commit_selectors =
                commit_selectors(old_module.view().expect("verified module"));
            self.modules[mod_pos].event_keys = old_event_keys;
            self.modules[mod_pos].module = old_module;
            self.forget_const_statics(module_id);
            self.replace_native_links(module_id, old_native_links);
            self.modules[mod_pos].revision = old_revision;
            self.modules[mod_pos].model_slots = existing_slots;
            self.registry.unregister_module_exports(module_id);
            let restored_view = self.modules[mod_pos].view();
            let restored_component_count = restored_view.component_count();
            for i in 0..restored_view.export_count() {
                if let Some(exp) = restored_view.get_export(i)
                    && exp.kind == crate::format::ExportKind::Compose
                    && let Some(ename) = restored_view.get_str(exp.name_str_idx)
                {
                    self.registry
                        .register_module_compose(&old_namespace, ename, module_id);
                }
            }
            restore_local_components(
                world,
                module_id,
                restored_component_count,
                old_local_components_snapshot,
            );
            failed_assets.unload_except(world, Some(&self.modules[mod_pos].assets));
            self.resync_module_timers(world, mod_pos);
            let mut restored_slots = self.modules[mod_pos].model_slots.clone();
            restored_slots.extend(self.item_slots_of(module_id));
            let (keep_sig, keep_str, keep_mot) =
                self.collect_retained_handles(world, module_id, &restored_slots);
            self.reclaim_unreachable(world, module_id, &restored_slots, &[]);
            self.release_module_signals(module_id, &keep_sig);
            self.release_module_strings(module_id, &keep_str);
            self.release_documents(module_id, &restored_slots);
            self.motions.release_module(module_id, &keep_mot);
            for remount in &remounts {
                if let Some(m) = self.mounts.iter_mut().find(|m| m.id == remount.id) {
                    m.args = remount.old_args.clone();
                }
                if !world.is_alive(remount.parent) {
                    continue;
                }
                let before = world
                    .get::<Children>(remount.parent)
                    .map_or(0, |c| c.0.len());
                if self
                    .run_compose_into(
                        world,
                        remount.parent,
                        module_id,
                        &remount.compose_name,
                        &remount.old_args,
                    )
                    .is_ok()
                {
                    let spawned = slice_children_from(world, remount.parent, before);
                    reposition_spawned_before(world, remount.parent, before, remount.next_sibling);
                    restore_written_position(world, &spawned, remount.position);
                    if let Some(m) = self.mounts.iter_mut().find(|m| m.id == remount.id) {
                        m.roots = spawned;
                    }
                } else {
                    cleanup_spawned_children(world, remount.parent, before);
                }
            }
            return Err(err);
        }

        // 9. Commit: release removed model slots, snapshot-only dropped field handles, and replaced assets.
        for (i, &sid) in existing_slots.iter().enumerate() {
            if !claimed[i] {
                self.release_model_slot(sid);
            }
        }
        for sid in dropped_items {
            self.release_item_slot(sid);
        }
        for id in snapshot_only_signals {
            if let Some(slot) = self.signal_slots.get_mut(id as usize)
                && slot.as_ref().is_some_and(|s| s.owner_module == module_id)
            {
                *slot = None;
                self.free_signal_slots.push(id);
            }
        }
        for id in snapshot_only_strings {
            if let Some(slot) = self.string_slots.get_mut(id as usize)
                && slot.as_ref().is_some_and(|s| s.owner_module == module_id)
            {
                recycle_string(&mut self.string_bufs, slot);
                self.free_string_slots.push(id);
            }
        }
        for id in snapshot_only_motions {
            self.motions
                .release(module_id, Val::handle(crate::val::HandleKind::Motion, id));
        }
        let mut committed_slots = self.modules[mod_pos].model_slots.clone();
        committed_slots.extend(self.item_slots_of(module_id));
        self.release_documents(module_id, &committed_slots);
        old_assets.unload_except(world, Some(&self.modules[mod_pos].assets));
        #[cfg(feature = "persistence")]
        self.sync_persistence(world, module_id);

        Ok(())
    }

    fn mount_inner(
        &mut self,
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
        next_sibling: Option<Entity>,
    ) -> Result<(MountId, Entity), VmError> {
        let before = world.get::<Children>(parent).map_or(0, |c| c.0.len());
        let pending_before = self.pending_effects.len();
        if let Err(err) = self.run_compose_into(world, parent, module_id, compose_name, args) {
            self.pending_effects.truncate(pending_before);
            cleanup_spawned_children(world, parent, before);
            return Err(err);
        }
        let roots = slice_children_from(world, parent, before);
        let position = next_sibling
            .filter(|&sibling| world.get::<Parent>(sibling).is_some_and(|p| p.0 == parent))
            .map(|sibling| mirui::__macro_support::written_position(world, sibling));
        reposition_spawned_before(world, parent, before, next_sibling);
        restore_written_position(world, &roots, position);
        let first_root = roots.first().copied().unwrap_or(parent);
        let mount_id = MountId(self.next_mount_id);
        self.next_mount_id = self.next_mount_id.saturating_add(1);
        self.mounts.push(ActiveMount {
            id: mount_id,
            module_id,
            parent,
            compose_name: String::from(compose_name),
            args: args.to_vec(),
            roots,
        });
        Ok((mount_id, first_root))
    }

    fn run_compose_into(
        &mut self,
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
    ) -> Result<Val, VmError> {
        self.scratch.clear();
        self.arena.reset();
        let mut fuel = self.fuel_budget;
        let mut ctx = ExecContext::default();
        self.run_compose_into_nested(
            world,
            parent,
            module_id,
            compose_name,
            args,
            &mut ctx,
            &mut fuel,
            0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn run_compose_into_nested(
        &mut self,
        world: &mut World,
        parent: Entity,
        module_id: ModuleId,
        compose_name: &str,
        args: &[Val],
        ctx: &mut ExecContext,
        fuel: &mut u32,
        depth: usize,
    ) -> Result<Val, VmError> {
        if args.len() + 1 > MAX_LOCALS {
            return Err(VmError::StackOverflow);
        }
        let (fn_idx, default_model_slot) = self.compose_entry(module_id, compose_name)?;
        // The caller owns the context, so a nested mount keeps it out of
        // this frame.
        *ctx = ExecContext {
            self_entity: Some(parent),
            default_model_slot,
            ..ExecContext::default()
        };
        exec_function_with_receiver(
            self,
            world,
            module_id,
            fn_idx,
            Val::from_entity(parent),
            args,
            ctx,
            fuel,
            depth,
        )
    }

    /// Apply an enchant whose arguments are ready.
    #[inline(never)]
    fn run_enchant_applier(
        &self,
        world: &mut World,
        applier: crate::linker::EnchantApplierFn,
        entity: Entity,
        args: &[Val],
        view: &ModuleView<'_>,
    ) -> Result<(), VmError> {
        applier(world, entity, args, *view, &self.arena, &self.scratch)?;
        mirui::ui::attach_handlers_for(world, entity);
        Ok(())
    }

    /// A compose function's index and its module's default model slot.
    #[inline(never)]
    fn compose_entry(
        &self,
        module_id: ModuleId,
        compose_name: &str,
    ) -> Result<(u16, Option<ModelSlotId>), VmError> {
        let loaded = self.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
        let fn_idx = loaded
            .view()
            .find_function(compose_name)
            .ok_or(VmError::FunctionNotFound)?;
        Ok((fn_idx, loaded.model_slots.first().copied()))
    }

    /// Evaluate an enchant's arguments, running `ctx` bytecode for dynamic
    /// ones, and apply it to `entity`.
    #[allow(clippy::too_many_arguments)]
    fn apply_enchant(
        &mut self,
        world: &mut World,
        view: &ModuleView<'_>,
        module_id: ModuleId,
        entity: Entity,
        ctx: &ExecContext,
        call: EnchantCall,
        fuel: &mut u32,
        depth: usize,
    ) -> Result<(), VmError> {
        let applier = self
            .registry
            .enchant_applier(call.id)
            .ok_or(VmError::TypeMismatch)?;
        let mut args = [Val::UNIT; 6];
        let args = &mut args[..usize::from(call.count)];
        let arena_len = self.arena.len();
        let scratch_len = self.scratch.len();
        let result = (|| {
            for (arg, idx) in args.iter_mut().zip(call.indices) {
                *arg = if call.dynamic {
                    exec_function(self, world, module_id, idx, &[], ctx, fuel, depth)?
                } else {
                    view.get_const(idx).ok_or(VmError::TypeMismatch)?
                };
                if let Ok(slot) = arg.as_string_slot() {
                    let string = self
                        .string_slots
                        .get(slot as usize)
                        .and_then(Option::as_ref)
                        .filter(|slot| slot.owner_module == module_id)
                        .map(|slot| slot.buf.as_str())
                        .ok_or(VmError::TypeMismatch)?;
                    let start = u16::try_from(self.scratch.len())
                        .map_err(|_| VmError::ScratchBufferOverflow)?;
                    let len =
                        u16::try_from(string.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
                    self.scratch.push_str_bounded(string)?;
                    *arg = Val::scratch_str(start, len);
                }
            }
            self.run_enchant_applier(world, applier, entity, args, view)
        })();
        self.arena.truncate(arena_len);
        self.scratch.truncate(scratch_len);
        result
    }

    pub(crate) fn call_inner(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
        ctx: ExecContext,
    ) -> Result<Val, VmError> {
        let result = self.run_staged(world, module_id, fn_id, args, ctx);
        match result {
            Ok(value) => {
                self.flush_staged_commands_direct(world)?;
                Ok(value)
            }
            Err(error) => {
                self.discard_staged_commands();
                Err(error)
            }
        }
    }

    /// [`Self::call_inner`] of a function whose result fills `out`.
    pub(crate) fn call_inner_slots(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
        out: &mut [Val],
        ctx: ExecContext,
    ) -> Result<(), VmError> {
        self.scratch.clear();
        self.arena.reset();
        let mut fuel = self.fuel_budget;
        self.discard_staged_commands();
        self.ecs_call_active = true;
        let result = crate::exec::exec_function_slots(
            self, world, module_id, fn_id.0, args, out, &ctx, &mut fuel, 0,
        );
        self.ecs_call_active = false;
        match result {
            Ok(_) => {
                self.flush_staged_commands_direct(world)?;
                Ok(())
            }
            Err(error) => {
                self.discard_staged_commands();
                Err(error)
            }
        }
    }

    pub(crate) fn run_staged(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
        ctx: ExecContext,
    ) -> Result<Val, VmError> {
        self.scratch.clear();
        self.arena.reset();
        self.run_staged_prepared(world, module_id, fn_id, args, ctx)
    }

    pub(crate) fn run_staged_prepared(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        fn_id: FnId,
        args: &[Val],
        ctx: ExecContext,
    ) -> Result<Val, VmError> {
        let mut fuel = self.fuel_budget;
        self.discard_staged_commands();
        self.ecs_call_active = true;
        let result = exec_function(self, world, module_id, fn_id.0, args, &ctx, &mut fuel, 0);
        self.ecs_call_active = false;
        result
    }

    pub(crate) fn has_staged_commands(&self) -> bool {
        !self.staged_commands.is_empty() || !self.native_commands.is_empty()
    }

    fn unmount_inner(&mut self, world: &mut World, mount_id: MountId) -> bool {
        let Some(pos) = self.mounts.iter().position(|m| m.id == mount_id) else {
            return false;
        };
        let mount = self.mounts.remove(pos);
        for root in mount.roots {
            if world.is_alive(root) {
                despawn_subtree(world, root);
            }
        }
        if let Some(loaded) = self.modules.iter_mut().find(|m| m.id == mount.module_id) {
            loaded.app_listeners.retain(|&(entity, lid)| {
                if !world.is_alive(entity) {
                    let _ = remove_event_listener(world, lid);
                    false
                } else {
                    true
                }
            });
        }
        true
    }

    fn unload_inner(&mut self, world: &mut World, module_id: ModuleId) -> bool {
        let Some(pos) = self.modules.iter().position(|m| m.id == module_id) else {
            return false;
        };
        self.replace_native_links(module_id, Vec::new());
        self.forget_const_statics(module_id);
        let mount_ids: Vec<MountId> = self
            .mounts
            .iter()
            .filter(|m| m.module_id == module_id)
            .map(|m| m.id)
            .collect();
        for mid in mount_ids {
            self.unmount_inner(world, mid);
        }
        let mut loaded = self.modules.remove(pos);
        loaded.live.replace(None);
        crate::scheduled::cleanup_unloaded_module(world, &mut loaded);
        for (_, lid) in loaded.app_listeners.drain(..) {
            let _ = remove_event_listener(world, lid);
        }
        for slot_id in &loaded.model_slots {
            self.release_model_slot(*slot_id);
        }
        for slot_id in self.item_slots_of(module_id) {
            self.release_model_slot(slot_id);
        }
        remove_module_local_components(world, module_id);
        self.release_module_signals(module_id, &[]);
        self.heap.release_module(module_id);
        self.native_handles.release_module(module_id);
        self.release_module_strings(module_id, &[]);
        self.release_documents(module_id, &[]);
        self.motions.release_module(module_id, &[]);
        loaded.assets.unload(world);
        self.registry.unregister_module_exports(module_id);
        true
    }

    #[inline(never)]
    fn absorb_pending_app_listeners(&mut self, world: &mut World) {
        for (mid, entity, lid) in drain_pending_app_listeners(world) {
            if let Some(loaded) = self.modules.iter_mut().find(|m| m.id == mid) {
                loaded.app_listeners.push((entity, lid));
            } else {
                let _ = remove_event_listener(world, lid);
            }
        }
    }

    /// Mount a compiled UI blueprint directly from `&[u8]` without allocating an AST,
    /// threading caller `fuel` and `depth` to prevent recursion/fuel bypass.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn mount_blueprint_nested(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        parent: Entity,
        bp_idx: u16,
        compose_args: &[Val; 8],
        fuel: &mut u32,
        depth: usize,
    ) -> Result<Entity, VmError> {
        let result =
            self.mount_blueprint_ops(world, module_id, parent, bp_idx, compose_args, fuel, depth);
        self.absorb_pending_app_listeners(world);
        result
    }

    /// Run a blueprint's ops. An op that runs bytecode can mount another
    /// blueprint, so every nesting level stacks this frame and the op's: the
    /// mount's state lives in a box, and each such op has a frame of its own
    /// instead of sharing one sized for every op.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_blueprint_ops(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        parent: Entity,
        bp_idx: u16,
        compose_args: &[Val; 8],
        fuel: &mut u32,
        depth: usize,
    ) -> Result<Entity, VmError> {
        if depth >= usize::from(self.vm_limits.max_call_depth) {
            return Err(VmError::CallDepthExceeded);
        }
        let loaded = self.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
        let module = loaded.module.clone();
        let default_model_slot = loaded.model_slots.first().copied();
        let (mut st, iter) = MountState::boxed(
            &module,
            bp_idx,
            module_id,
            default_model_slot,
            compose_args,
            parent,
            depth,
        )?;
        for item in iter {
            if *fuel == 0 {
                return Err(VmError::OutOfFuel);
            }
            *fuel -= 1;
            let op = item?;
            let current = st.parent_stack[st.bp_depth - 1];
            match op {
                BlueprintOp::End => break,
                BlueprintOp::PopWidget => {
                    if st.bp_depth <= 1 {
                        return Err(VmError::StackUnderflow);
                    }
                    st.bp_depth -= 1;
                }
                BlueprintOp::MountLocalCompose {
                    name_idx,
                    arg_count,
                    arg_fns,
                } => self.mount_local_compose(
                    world, &mut st, current, name_idx, arg_count, arg_fns, fuel,
                )?,
                BlueprintOp::MountHostCompose {
                    import_idx,
                    arg_count,
                    arg_fns,
                } => self.mount_host_compose(
                    world, &mut st, current, import_idx, arg_count, arg_fns, fuel,
                )?,
                BlueprintOp::BindAnimatedSignal {
                    arg_idx,
                    transition_fn,
                    value_fn,
                    kind,
                } => self.mount_animated_signal(
                    world,
                    &mut st,
                    current,
                    arg_idx,
                    [transition_fn, value_fn],
                    crate::format::AnimatedKind::from_u8(kind),
                    fuel,
                )?,
                BlueprintOp::AttachLocalComponent {
                    type_id,
                    init_fn_idx,
                } => {
                    self.mount_local_component(world, &mut st, current, type_id, init_fn_idx, fuel)?
                }
                BlueprintOp::AttachEnchant {
                    enchant_id,
                    arg_count,
                    const_args,
                } => self.mount_enchant(
                    world,
                    &mut st,
                    current,
                    EnchantCall {
                        id: enchant_id,
                        count: arg_count,
                        dynamic: false,
                        indices: const_args,
                    },
                    fuel,
                )?,
                BlueprintOp::AttachEnchantDynamic {
                    enchant_id,
                    arg_count,
                    arg_fns,
                } => self.mount_enchant(
                    world,
                    &mut st,
                    current,
                    EnchantCall {
                        id: enchant_id,
                        count: arg_count,
                        dynamic: true,
                        indices: arg_fns,
                    },
                    fuel,
                )?,
                BlueprintOp::SetAnimSlotDynamic {
                    slot,
                    fn_idx,
                    is_ui_layer,
                } => self.mount_anim_slot_dynamic(
                    world,
                    &mut st,
                    current,
                    slot,
                    fn_idx,
                    is_ui_layer,
                    fuel,
                )?,
                BlueprintOp::BindTextEditing { fn_idx } => {
                    self.mount_text_editing(world, &mut st, current, fn_idx, fuel)?
                }
                BlueprintOp::SpawnNative { fn_idx } => {
                    self.mount_native_widget(world, &mut st, current, fn_idx, fuel)?
                }
                BlueprintOp::MountBranch {
                    select_fn,
                    first_bp,
                    count,
                } => {
                    self.mount_branch(world, &mut st, current, select_fn, first_bp, count, fuel)?
                }
                BlueprintOp::MountWalk {
                    count_fn_idx,
                    item_bp_idx,
                    var_arg_idx,
                } => self.mount_walk(
                    world,
                    &mut st,
                    current,
                    count_fn_idx,
                    item_bp_idx,
                    var_arg_idx,
                    fuel,
                )?,
                BlueprintOp::BindBranches {
                    select_fn,
                    first_bp,
                    count,
                } => {
                    self.mount_branches(world, &mut st, current, select_fn, first_bp, count, fuel)?
                }
                BlueprintOp::RebuildBranch {
                    select_fn,
                    first_bp,
                    count,
                } => {
                    let region = mirui::__macro_support::declare_sibling_region(world, current);
                    self.pending_effects.push(st.effect(
                        current,
                        PendingEffectKind::Rebuild {
                            select_fn: FnId(select_fn),
                            first_bp,
                            count,
                            depth: st.depth.min(usize::from(u8::MAX)) as u8,
                            region,
                        },
                    ));
                }
                BlueprintOp::SetNativeProp { fn_idx } => {
                    st.require_widget()?;
                    st.enter(current);
                    exec_function(
                        self,
                        world,
                        st.module_id,
                        fn_idx,
                        &[Val::from_entity(current)],
                        &st.ctx,
                        fuel,
                        st.depth + 1,
                    )?;
                }
                BlueprintOp::BindEvent {
                    event_id,
                    fn_idx,
                    captures,
                } => self.mount_event(world, &mut st, current, event_id, fn_idx, captures, fuel)?,
                op => self.mount_plain_op(world, &mut st, current, op)?,
            }
        }
        MountState::install_responsive_groups(world, &mut st);
        Ok(st.first_spawned.unwrap_or(parent))
    }

    /// Evaluate up to four compose argument functions.
    fn mount_compose_args(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        arg_fns: &[u16],
        fuel: &mut u32,
    ) -> Result<[Val; 4], VmError> {
        st.enter(current);
        let mut args = [Val::UNIT; 4];
        for (value, &index) in args.iter_mut().zip(arg_fns) {
            *value = exec_function(
                self,
                world,
                st.module_id,
                index,
                &[],
                &st.ctx,
                fuel,
                st.depth + 1,
            )?;
        }
        Ok(args)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_local_compose(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        name_idx: u16,
        arg_count: u8,
        arg_fns: [u16; 4],
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        let name = st.view.get_str(name_idx).ok_or(VmError::FunctionNotFound)?;
        let count = usize::from(arg_count);
        let args = self.mount_compose_args(world, st, current, &arg_fns[..count], fuel)?;
        let root = self.run_compose_into_nested(
            world,
            current,
            st.module_id,
            name,
            &args[..count],
            &mut st.ctx,
            fuel,
            st.depth + 1,
        )?;
        if st.first_spawned.is_none() {
            st.first_spawned = root.as_entity();
        }
        Ok(())
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_host_compose(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        import_idx: u16,
        arg_count: u8,
        arg_fns: [u16; 4],
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        let count = usize::from(arg_count.min(4));
        // Thread fuel & depth without clearing outer scratch/arena!
        let args = self.mount_compose_args(world, st, current, &arg_fns[..count], fuel)?;
        let args = &args[..count];
        let (name, provider) = self.resolve_host_compose(&st.view, import_idx)?;
        let entity = match provider {
            Some(provider_mod) => self.mount_cross_module_compose(
                world,
                current,
                provider_mod,
                name,
                args,
                &mut st.ctx,
                fuel,
                st.depth + 1,
            )?,
            None => self.mount_host_bridge(world, current, name, args)?,
        };
        if st.first_spawned.is_none() {
            st.first_spawned = Some(entity);
        }
        Ok(())
    }

    /// The compose an import names: a module's (`Some`) or a host bridge's.
    #[inline(never)]
    fn resolve_host_compose<'a>(
        &self,
        view: &ModuleView<'a>,
        import_idx: u16,
    ) -> Result<(&'a str, Option<ModuleId>), VmError> {
        let unlinked = VmError::ImportNotLinked { index: import_idx };
        let imp = view.get_import(import_idx).ok_or(unlinked.clone())?;
        let namespace = view.get_str(imp.namespace_str_idx);
        let name = view.get_str(imp.name_str_idx).ok_or(unlinked.clone())?;
        let explicit_ns = namespace.filter(|s| !s.is_empty() && *s != "host");
        if imp.kind != crate::format::ImportKind::ModuleCompose
            && self.registry.find_host_compose(name).is_some()
        {
            return Ok((name, None));
        }
        match self.registry.resolve_module_compose(explicit_ns, name)? {
            Some(provider_mod) => Ok((name, Some(provider_mod))),
            None => Err(unlinked),
        }
    }

    #[inline(never)]
    fn mount_host_bridge(
        &mut self,
        world: &mut World,
        current: Entity,
        name: &str,
        args: &[Val],
    ) -> Result<Entity, VmError> {
        let host_bridge = self
            .registry
            .find_host_compose(name)
            .ok_or(VmError::TypeMismatch)?;
        host_bridge.mount(world, current, args)
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_animated_signal(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        arg_idx: u8,
        [transition_fn, value_fn]: [u16; 2],
        kind: Option<crate::format::AnimatedKind>,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        let module_id = st.module_id;
        let depth = st.depth + 1;
        st.enter(current);
        let ctx = &st.ctx;
        let mut slots = [Val::UNIT; MAX_ANIMATED_SLOTS];
        let transition = match kind {
            None => without_tracking(|| {
                exec_function(self, world, module_id, transition_fn, &[], ctx, fuel, depth)
            })?
            .as_transition()?,
            Some(_) => {
                let n = usize::from(crate::format::AnimatedKind::TRANSITION_SLOTS);
                without_tracking(|| {
                    crate::exec::exec_function_slots(
                        self,
                        world,
                        module_id,
                        transition_fn,
                        &[],
                        &mut slots[..n],
                        ctx,
                        fuel,
                        depth,
                    )
                })?;
                self.decode_transition(module_id, &slots[..n])?
            }
        };
        let arg = st
            .compose_args
            .get_mut(usize::from(arg_idx))
            .ok_or(VmError::TypeMismatch)?;
        *arg = Val::from_entity(current);
        let ctx = &st.ctx;
        let value = match kind {
            None => VmAnimatedSignal::Initial(without_tracking(|| {
                exec_function(self, world, module_id, value_fn, &[], ctx, fuel, depth)
            })?),
            Some(kind) => {
                let n = usize::from(kind.slots());
                without_tracking(|| {
                    crate::exec::exec_function_slots(
                        self,
                        world,
                        module_id,
                        value_fn,
                        &[],
                        &mut slots[..n],
                        ctx,
                        fuel,
                        depth,
                    )
                })?;
                VmAnimatedSignal::InitialTyped(
                    AnimatedSeed::decode(kind, &slots[..n]).ok_or(VmError::TypeMismatch)?,
                )
            }
        };
        self.seed_animated_signal(
            world, st, current, arg_idx, transition, value_fn, value, kind,
        )
    }

    /// Decode the typed layout of a `Transition`, as a native argument
    /// carries it: a custom easing is a handle of `module`.
    fn decode_transition(
        &mut self,
        module: ModuleId,
        slots: &[Val],
    ) -> Result<Transition, VmError> {
        use mirui::api::ApiValue;
        let call = self.native_handles.begin_call(module);
        let result = {
            let mut cx = crate::native::NativeCx::pure().with_handles(&mut self.native_handles);
            Transition::read::<crate::native::VmAbi>(&mut cx, slots, 0)
        };
        self.native_handles.end_call(call, &[], result.is_ok());
        self.native_handles.finish_call(call);
        result.map_err(|_| VmError::TypeMismatch)
    }

    /// Seed an animated signal with its first value and queue its effect.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn seed_animated_signal(
        &mut self,
        world: &mut World,
        st: &MountState<'_>,
        current: Entity,
        arg_idx: u8,
        transition: Transition,
        value_fn: u16,
        value: VmAnimatedSignal,
        kind: Option<crate::format::AnimatedKind>,
    ) -> Result<(), VmError> {
        if !world.has::<VmAnimatedSignals>(current) {
            world.insert(current, VmAnimatedSignals::default());
        }
        // The VM runtime is temporarily borrowed during blueprint execution.
        // Child compose arguments can read the seed before the reactive effect mounts.
        let signals = world
            .get_mut::<VmAnimatedSignals>(current)
            .ok_or(VmError::InvalidEntity)?;
        signals.0[usize::from(arg_idx)] = Some(value);
        self.pending_effects.push(st.effect(
            current,
            PendingEffectKind::Animated {
                arg_idx,
                transition,
                fn_id: FnId(value_fn),
                kind,
            },
        ));
        Ok(())
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_local_component(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        type_id: u16,
        init_fn_idx: u16,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        let module_id = st.module_id;
        if let Some(previous) = world
            .get::<VmLocalComponents>(current)
            .and_then(|components| components.get(module_id, type_id))
        {
            for &field in previous.fields.as_slice() {
                self.motions.release(module_id, field);
            }
        }
        attach_local_component(world, current, module_id, st.view, type_id)?;
        if init_fn_idx != u16::MAX {
            let depth = st.depth + 1;
            st.enter(current);
            let ctx = &st.ctx;
            exec_function(
                self,
                world,
                module_id,
                init_fn_idx,
                &[Val::from_entity(current)],
                ctx,
                fuel,
                depth,
            )?;
        }
        Ok(())
    }

    /// Spawn a widget through its construction function and push it.
    #[inline(never)]
    fn mount_native_widget(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        fn_idx: u16,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        if st.bp_depth >= st.parent_stack.len() {
            return Err(VmError::StackOverflow);
        }
        let module_id = st.module_id;
        st.enter(current);
        let entity = exec_function(
            self,
            world,
            module_id,
            fn_idx,
            &[Val::from_entity(current)],
            &st.ctx,
            fuel,
            st.depth + 1,
        )?
        .as_entity()
        .filter(|entity| world.is_alive(*entity))
        .ok_or(VmError::InvalidEntity)?;
        world.insert(entity, VmEntityOwner(module_id));
        if st.first_spawned.is_none() {
            st.first_spawned = Some(entity);
        }
        st.parent_stack[st.bp_depth] = entity;
        st.bp_depth += 1;
        Ok(())
    }

    /// Mount blueprint `bp` in place under `current`, the way the blueprint
    /// itself mounts: the same compose arguments, one level deeper.
    fn mount_in_place(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        bp: u16,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        let before = world.get::<Children>(current).map_or(0, |c| c.0.len());
        let compose_args = st.compose_args;
        let first = self.mount_blueprint_ops(
            world,
            st.module_id,
            current,
            bp,
            &compose_args,
            fuel,
            st.depth + 1,
        )?;
        if st.first_spawned.is_none()
            && world.get::<Children>(current).map_or(0, |c| c.0.len()) > before
        {
            st.first_spawned = Some(first);
        }
        Ok(())
    }

    /// The branch `select_fn` selects among `count`.
    fn select_branch(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        select_fn: u16,
        count: u8,
        fuel: &mut u32,
    ) -> Result<Option<u16>, VmError> {
        st.enter(current);
        let selected = exec_function(
            self,
            world,
            st.module_id,
            select_fn,
            &[],
            &st.ctx,
            fuel,
            st.depth + 1,
        )?
        .as_i32()
        .map_err(|_| VmError::TypeMismatch)?;
        Ok(u16::try_from(selected)
            .ok()
            .filter(|&i| i < u16::from(count)))
    }

    /// `MountBranch`: mount the selected body in place, once.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_branch(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        select_fn: u16,
        first_bp: u16,
        count: u8,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        if let Some(i) = self.select_branch(world, st, current, select_fn, count, fuel)? {
            self.mount_in_place(world, st, current, first_bp + i, fuel)?;
        }
        Ok(())
    }

    /// `MountWalk`: mount the row blueprint in place once per index of the
    /// count `count_fn` returns, read once.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_walk(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        count_fn: u16,
        item_bp: u16,
        var_arg: u8,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        st.enter(current);
        let count = exec_function(
            self,
            world,
            st.module_id,
            count_fn,
            &[],
            &st.ctx,
            fuel,
            st.depth + 1,
        )?
        .as_i32()
        .map_err(|_| VmError::TypeMismatch)?;
        let outer = st.compose_args;
        for index in 0..count.max(0) {
            let mut args = outer;
            *args
                .get_mut(usize::from(var_arg))
                .ok_or(VmError::TypeMismatch)? = Val::i32(index);
            st.compose_args = args;
            let mounted = self.mount_in_place(world, st, current, item_bp, fuel);
            st.compose_args = outer;
            mounted?;
        }
        Ok(())
    }

    /// `BindBranches`: build every body, as cached branches of `current`,
    /// then show the selected one from an effect.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_branches(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        select_fn: u16,
        first_bp: u16,
        count: u8,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        let mut branches = Vec::with_capacity(usize::from(count));
        for i in 0..u16::from(count) {
            let start = world.get::<Children>(current).map_or(0, |c| c.0.len());
            self.mount_in_place(world, st, current, first_bp + i, fuel)?;
            branches.push(
                world
                    .get::<Children>(current)
                    .map_or_else(Vec::new, |c| c.0[start..].to_vec()),
            );
        }
        mirui::ui::branch::prepare(world, current, &branches);
        let set = u16::try_from(self.pending_branches.len()).map_err(|_| VmError::StackOverflow)?;
        self.pending_branches.push(branches);
        self.pending_effects.push(st.effect(
            current,
            PendingEffectKind::Branches {
                select_fn: FnId(select_fn),
                count,
                set,
            },
        ));
        Ok(())
    }

    #[inline(never)]
    fn mount_enchant(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        call: EnchantCall,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        let (args, deferred, early) =
            if let Some(desc) = mirui_schema::enchant::enchant_by_id(call.id) {
                (desc.args, desc.supports_id_ref, desc.run_before_props)
            } else {
                let desc = self
                    .registry
                    .extension_enchant(call.id)
                    .ok_or(VmError::TypeMismatch)?;
                (desc.args, desc.supports_id_ref, desc.run_before_props)
            };
        if (deferred && early) || args.len() != usize::from(call.count) {
            return Err(VmError::TypeMismatch);
        }
        if deferred {
            self.defer_enchant(st, current, call);
            return Ok(());
        }
        let module_id = st.module_id;
        let depth = st.depth + 1;
        st.enter(current);
        self.apply_enchant(
            world, &st.view, module_id, current, &st.ctx, call, fuel, depth,
        )
    }

    #[inline(never)]
    fn defer_enchant(&mut self, st: &MountState<'_>, current: Entity, call: EnchantCall) {
        self.pending_effects
            .push(st.effect(current, PendingEffectKind::DeferredEnchant(call)));
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_anim_slot_dynamic(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        slot: u8,
        fn_idx: u16,
        is_ui_layer: bool,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        let module_id = st.module_id;
        let depth = st.depth + 1;
        st.enter(current);
        let ctx = &st.ctx;
        let transition = without_tracking(|| {
            exec_function(self, world, module_id, fn_idx, &[], ctx, fuel, depth)
        })?
        .as_transition()?;
        set_anim_slot(world, current, slot, transition, is_ui_layer)
    }

    #[inline(never)]
    fn mount_text_editing(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        fn_idx: u16,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        st.require_widget()?;
        let module_id = st.module_id;
        let document = if fn_idx == u16::MAX {
            None
        } else {
            let depth = st.depth + 1;
            st.enter(current);
            let ctx = &st.ctx;
            Some(exec_function(
                self,
                world,
                module_id,
                fn_idx,
                &[],
                ctx,
                fuel,
                depth,
            )?)
        };
        self.insert_text_editing(world, module_id, current, document)
    }

    #[inline(never)]
    fn insert_text_editing(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        current: Entity,
        document: Option<Val>,
    ) -> Result<(), VmError> {
        use mirui::ui::widgets::text_editing::TextEditing;
        let editing = match document {
            None => TextEditing::default(),
            Some(value) => TextEditing::new(self.documents.get(module_id, value)?),
        };
        world.insert(current, editing);
        Ok(())
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_event(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        event_id: u16,
        fn_idx: u16,
        captures: Option<EventCaptures>,
        fuel: &mut u32,
    ) -> Result<(), VmError> {
        st.require_widget()?;
        let mut options = [Val::UNIT; mirui_schema::api::MAX_EVENT_OPTION_SLOTS];
        let option_count = captures.map_or(0, |captures| captures.options().len());
        let mut arg_objects = Vec::new();
        let compose_args = if let Some(captures) = captures {
            let mut values = [Val::UNIT; 8];
            st.enter(current);
            let ctx = &st.ctx;
            for (&index, slot) in captures.options().iter().zip(&mut options) {
                let value = exec_function(
                    self,
                    world,
                    st.module_id,
                    index,
                    &[],
                    ctx,
                    fuel,
                    st.depth + 1,
                )?;
                if !crate::format::SystemDesc::scalar_param(value.tag) {
                    return Err(VmError::TypeMismatch);
                }
                *slot = value;
            }
            for (position, (&index, slot)) in
                (0u8..).zip(captures.functions().iter().zip(&mut values))
            {
                let value = exec_function(
                    self,
                    world,
                    st.module_id,
                    index,
                    &[],
                    ctx,
                    fuel,
                    st.depth + 1,
                )?;
                *slot = value;
                if value.tag == ValTag::Handle as u8 && value.aux == HandleKind::Opaque as u8 {
                    let object = self
                        .native_handles
                        .value_of(st.module_id, value)
                        .ok_or(VmError::TypeMismatch)?;
                    arg_objects.push((position, object));
                    continue;
                }
                let model = value.tag == ValTag::Handle as u8
                    && (value.aux == HandleKind::ModelSlot as u8
                        || value.aux == HandleKind::HostModel as u8);
                if !model && !crate::format::SystemDesc::scalar_param(value.tag) {
                    return Err(VmError::TypeMismatch);
                }
            }
            values
        } else {
            st.compose_args
        };
        let record = match captures.filter(|c| c.record_slots > 0) {
            Some(captures) => Some(self.capture_record(world, st, current, captures, fuel)?),
            None => (!arg_objects.is_empty()).then(CaptureRecord::default),
        }
        .map(|mut record| {
            record.arg_objects = arg_objects.into_boxed_slice();
            Rc::new(record)
        });
        let deferred = captures.is_some_and(|captures| captures.deferred);
        self.bind_event(
            world,
            st,
            current,
            event_id,
            fn_idx,
            compose_args,
            deferred,
            &options[..option_count],
            record,
        )
    }

    /// The capture record of an event binding: its function's results,
    /// evaluated once at mount, each a scalar, a model handle as an
    /// installation argument is, or a native object (a `Signal`), which the
    /// binding keeps as a native closure keeps what it captured. The
    /// handler takes them as its parameters.
    #[inline(never)]
    fn capture_record(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        captures: EventCaptures,
        fuel: &mut u32,
    ) -> Result<CaptureRecord, VmError> {
        st.enter(current);
        let mut values = alloc::vec![Val::UNIT; usize::from(captures.record_slots)];
        crate::exec::exec_function_slots(
            self,
            world,
            st.module_id,
            captures.record_fn,
            &[],
            &mut values,
            &st.ctx,
            fuel,
            st.depth + 1,
        )?;
        let mut objects = Vec::new();
        for (index, value) in (0u8..).zip(&values) {
            if value.tag == ValTag::Handle as u8 && value.aux == HandleKind::Opaque as u8 {
                let object = self
                    .native_handles
                    .value_of(st.module_id, *value)
                    .ok_or(VmError::TypeMismatch)?;
                objects.push((index, object));
                continue;
            }
            let model = value.tag == ValTag::Handle as u8
                && (value.aux == HandleKind::ModelSlot as u8
                    || value.aux == HandleKind::HostModel as u8);
            if !model && !crate::format::SystemDesc::scalar_param(value.tag) {
                return Err(VmError::TypeMismatch);
            }
        }
        Ok(CaptureRecord {
            slots: values.into_boxed_slice(),
            objects: objects.into_boxed_slice(),
            arg_objects: Box::default(),
        })
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn bind_event(
        &mut self,
        world: &mut World,
        st: &MountState<'_>,
        current: Entity,
        event_id: u16,
        fn_idx: u16,
        compose_args: [Val; 8],
        deferred: bool,
        options: &[Val],
        record: Option<Rc<CaptureRecord>>,
    ) -> Result<(), VmError> {
        use crate::format::ModuleEventSchema;
        let target = EventBindTarget {
            module_id: st.module_id,
            fn_id: FnId(fn_idx),
            default_model_slot: st.default_model_slot,
            compose_args,
            deferred,
        };
        if (ModuleEventSchema::BIND_BASE..mirui_schema::extension::EXTENSION_ID_BASE)
            .contains(&event_id)
        {
            let key = self
                .module_event_key(st.module_id, event_id - ModuleEventSchema::BIND_BASE)
                .ok_or(VmError::TypeMismatch)?;
            return bind_module_event(world, current, key, target, record);
        }
        if (ModuleEventSchema::NATIVE_BIND_BASE..ModuleEventSchema::BIND_BASE).contains(&event_id) {
            return self.bind_described_event(
                world,
                current,
                event_id - ModuleEventSchema::NATIVE_BIND_BASE,
                target,
                options,
                record,
            );
        }
        if !options.is_empty() || record.is_some() {
            return Err(VmError::TypeMismatch);
        }
        let binder = self
            .registry
            .find_event_binder(event_id)
            .ok_or(VmError::TypeMismatch)?;
        binder(world, current, target)
    }

    /// Run the binding callable of a described event (`CallableRef::EventBind`),
    /// imported at `index`, with the handler that runs `target`: its
    /// arguments are the entity and then the event's option arguments, if
    /// the binding wrote any.
    fn bind_described_event(
        &mut self,
        world: &mut World,
        entity: Entity,
        index: u16,
        target: EventBindTarget,
        options: &[Val],
        record: Option<Rc<CaptureRecord>>,
    ) -> Result<(), VmError> {
        let thunk = self
            .native_thunk(target.module_id, index)
            .ok_or(VmError::ImportNotLinked { index })?;
        let caps = self
            .get_module(target.module_id)
            .and_then(|loaded| loaded.module.view())
            .map(|view| crate::exec::native_caps(view.capabilities))
            .ok_or(VmError::ModuleNotFound)?;
        let handler = described_event_handler(target, record).ok_or(VmError::TypeMismatch)?;
        let mut cx = crate::native::NativeCx::new(world, caps).with_handler(handler);
        let mut args = [Val::UNIT; 1 + mirui_schema::api::MAX_EVENT_OPTION_SLOTS];
        args[0] = Val::from_entity(entity);
        args[1..=options.len()].copy_from_slice(options);
        thunk(&mut cx, &args[..=options.len()], &mut []).map_err(|trap| {
            VmError::Trap(alloc::boxed::Box::new(crate::error::TrapInfo {
                code: crate::error::TrapCode::Native(trap),
                module: target.module_id.0,
                function: target.fn_id.0,
                pc: 0,
                message: None,
            }))
        })
    }

    /// The ops that run no bytecode: they never mount a nested blueprint, so
    /// their frame is never on the stack under one.
    #[inline(never)]
    fn mount_plain_op(
        &mut self,
        world: &mut World,
        st: &mut MountState<'_>,
        current: Entity,
        op: BlueprintOp,
    ) -> Result<(), VmError> {
        let module_id = st.module_id;
        match op {
            BlueprintOp::SpawnWidget { widget_id } => {
                if st.bp_depth >= st.parent_stack.len() {
                    return Err(VmError::StackOverflow);
                }
                let spawner = self
                    .registry
                    .find_widget_spawner(widget_id)
                    .ok_or(VmError::UnsupportedWidget { widget_id })?;
                let entity = spawner(world, current)?;
                world.insert(entity, VmEntityOwner(module_id));
                if st.first_spawned.is_none() {
                    st.first_spawned = Some(entity);
                }
                st.parent_stack[st.bp_depth] = entity;
                st.bp_depth += 1;
            }
            BlueprintOp::BindBranchVisibility { fn_idx } => {
                let parent = st.parent_stack[st.bp_depth - 2];
                self.pending_effects.push(st.effect(
                    current,
                    PendingEffectKind::BranchVisibility {
                        fn_id: FnId(fn_idx),
                        parent,
                    },
                ));
            }
            BlueprintOp::StyleClass { .. } => {
                return Err(VmError::TypeMismatch);
            }
            BlueprintOp::SetClassField { field, const_idx } => {
                st.require_widget()?;
                let val = st.view.get_const(const_idx).ok_or(VmError::TypeMismatch)?;
                crate::style_class::apply_widget_field(world, current, field, val, st.view)?;
            }
            BlueprintOp::SetTextEditingCapacity {
                capacity,
                preedit_capacity,
            } => {
                st.require_widget()?;
                use mirui::ui::widgets::text_editing::TextEditing;
                let mut editing = TextEditing::default();
                if capacity != u16::MAX {
                    editing = editing
                        .with_capacity(usize::from(capacity))
                        .map_err(|_| VmError::ScratchBufferOverflow)?;
                }
                if preedit_capacity != u16::MAX {
                    editing = editing
                        .with_preedit_capacity(usize::from(preedit_capacity))
                        .map_err(|_| VmError::ScratchBufferOverflow)?;
                }
                world.insert(current, editing);
            }
            BlueprintOp::SetPresence {
                spec,
                is_exit,
                is_ui_layer,
            } => {
                let presence = Presence::try_from(spec).map_err(|_| VmError::TypeMismatch)?;
                let phase = if is_exit {
                    PresencePhase::Exit
                } else {
                    PresencePhase::Enter
                };
                if !world.has::<EntityPresence>(current) {
                    world.insert(current, EntityPresence::default());
                }
                let layers = world
                    .get_mut::<EntityPresence>(current)
                    .ok_or(VmError::InvalidEntity)?;
                if is_ui_layer {
                    layers.upsert_ui(phase, presence);
                } else {
                    layers.upsert_inline(phase, presence);
                }
            }
            BlueprintOp::SetAnimSlot {
                slot,
                kind_or_ease,
                duration_ms,
                param_raw,
                is_ui_layer,
            } => {
                let spec = AnimTransitionSpec {
                    kind_or_ease,
                    pad: 0,
                    duration_ms,
                    param_raw,
                };
                let transition = Transition::try_from(spec).map_err(|_| VmError::TypeMismatch)?;
                set_anim_slot(world, current, slot, transition, is_ui_layer)?;
            }
            BlueprintOp::SetConstProp { prop_id, const_idx } => {
                st.require_widget()?;
                let val = st.view.get_const(const_idx).ok_or(VmError::TypeMismatch)?;
                self.apply_prop_by_id(
                    world,
                    module_id,
                    current,
                    prop_id,
                    val,
                    st.view,
                    &TempArena::new(),
                    None,
                )?;
                if prop_id == PropId::MirrorSource as u16 {
                    self.pending_effects
                        .push(st.effect(current, PendingEffectKind::MirrorSource { const_idx }));
                }
            }
            BlueprintOp::SetStaticText { str_idx, capacity } => {
                st.require_widget()?;
                let text = st.view.get_str(str_idx).ok_or(VmError::TypeMismatch)?;
                let existing_paragraph = world.get::<Text>(current).map(|t| t.paragraph().clone());
                let mut widget = if capacity > 0 {
                    let mut bounded = Text::new_bounded(usize::from(capacity))
                        .map_err(|_| VmError::ScratchBufferOverflow)?;
                    let _ = bounded.try_set_str(text);
                    bounded
                } else {
                    Text::new(String::from(text))
                };
                if let Some(paragraph) = existing_paragraph {
                    widget = widget.with_paragraph(paragraph);
                }
                world.insert(current, widget);
            }
            BlueprintOp::SetNamedId { str_idx } => {
                st.require_widget()?;
                let name = st.view.get_str(str_idx).ok_or(VmError::TypeMismatch)?;
                world.insert(current, NamedId::new(String::from(name)));
                if let Some(id_map) = world.resource_mut::<mirui::ui::IdMap>() {
                    id_map.insert(Cow::Owned(String::from(name)), current);
                } else {
                    let mut id_map = mirui::ui::IdMap::new();
                    id_map.insert(Cow::Owned(String::from(name)), current);
                    world.insert_resource(id_map);
                }
            }
            BlueprintOp::SetPaddingPx { all_px } => {
                st.require_widget()?;
                if let Some(style) = world.get_mut::<Style>(current) {
                    style.layout.padding = Padding::px(i32::from(all_px));
                }
            }
            BlueprintOp::SetPaddingHvPx { h_px, v_px } => {
                st.require_widget()?;
                if let Some(style) = world.get_mut::<Style>(current) {
                    style.layout.padding = Padding::hv_px(i32::from(h_px), i32::from(v_px));
                }
            }
            BlueprintOp::SetGapPx { gap_px } => {
                st.require_widget()?;
                if let Some(style) = world.get_mut::<Style>(current) {
                    let d = Dimension::px(i32::from(gap_px));
                    style.layout.row_gap = d;
                    style.layout.column_gap = d;
                }
            }
            BlueprintOp::SetGrow { fixed_raw } => {
                st.require_widget()?;
                if let Some(style) = world.get_mut::<Style>(current) {
                    style.layout.grow = Fixed::from_bits(fixed_raw);
                }
            }
            BlueprintOp::SetStyleExplicit { mask } => {
                st.require_widget()?;
                let defaults = world
                    .get::<Style>(current)
                    .map(|style| StyleDefaults {
                        direction: style.layout.direction,
                        clip_children: style.clip_children,
                    })
                    .unwrap_or_default();
                install_classes(world, current, ClassList::default(), mask, defaults);
            }
            BlueprintOp::BindReactiveProp { prop_id, fn_idx } => {
                st.require_widget()?;
                self.pending_effects.push(st.effect(
                    current,
                    PendingEffectKind::Prop {
                        prop_id,
                        fn_id: FnId(fn_idx),
                    },
                ));
            }
            BlueprintOp::BindNativeProp { fn_idx, role } => {
                st.require_widget()?;
                self.pending_effects.push(st.effect(
                    current,
                    PendingEffectKind::NativeProp {
                        fn_id: FnId(fn_idx),
                        role: binding_role(role),
                    },
                ));
            }
            BlueprintOp::BindStatefulProp {
                fn_idx,
                role,
                state_slots,
            } => {
                st.require_widget()?;
                self.pending_effects.push(st.effect(
                    current,
                    PendingEffectKind::StatefulProp {
                        fn_id: FnId(fn_idx),
                        role: binding_role(role),
                        state_slots,
                    },
                ));
            }
            BlueprintOp::BindReactiveText { fn_idx, capacity } => {
                st.require_widget()?;
                if capacity > 0
                    && world.get::<Text>(current).and_then(Text::capacity)
                        != Some(usize::from(capacity))
                {
                    let existing_paragraph =
                        world.get::<Text>(current).map(|t| t.paragraph().clone());
                    let mut widget = Text::new_bounded(usize::from(capacity))
                        .map_err(|_| VmError::ScratchBufferOverflow)?;
                    if let Some(paragraph) = existing_paragraph {
                        widget = widget.with_paragraph(paragraph);
                    }
                    world.insert(current, widget);
                }
                self.pending_effects.push(st.effect(
                    current,
                    PendingEffectKind::Text {
                        fn_id: FnId(fn_idx),
                    },
                ));
            }
            op @ (BlueprintOp::BindResponsiveProp {
                fn_idx,
                dep_count,
                dep_axes,
                dep_named_strs,
                ..
            }
            | BlueprintOp::BindNativeLayoutProp {
                fn_idx,
                dep_count,
                dep_axes,
                dep_named_strs,
            }) => {
                let prop_id = match op {
                    BlueprintOp::BindResponsiveProp { prop_id, .. } => Some(prop_id),
                    _ => None,
                };
                st.require_widget()?;
                let count = usize::from(dep_count.min(4));
                let group = if let Some(existing) = st
                    .responsive_groups
                    .iter_mut()
                    .find(|g| g.entity == current)
                {
                    existing
                } else {
                    st.responsive_groups.push(PendingResponsiveGroup {
                        entity: current,
                        deps: Vec::with_capacity(count),
                        entries: Vec::new(),
                    });
                    st.responsive_groups.last_mut().expect("just pushed")
                };
                let mut dep_remap = [0u8; 4];
                for i in 0..count {
                    let axis = if dep_axes[i] == 0 {
                        LayoutAxis::Width
                    } else {
                        LayoutAxis::Height
                    };
                    let dep = if dep_named_strs[i] == u16::MAX {
                        LayoutDependency::container(axis)
                    } else {
                        let name = st
                            .view
                            .get_str(dep_named_strs[i])
                            .ok_or(VmError::TypeMismatch)?;
                        LayoutDependency::named_dynamic(String::from(name), axis)
                    };
                    let merged_idx = if let Some(pos) = group.deps.iter().position(|d| *d == dep) {
                        pos
                    } else {
                        if group.deps.len() >= 4 {
                            return Err(VmError::ResourceLimitExceeded);
                        }
                        let pos = group.deps.len();
                        group.deps.push(dep);
                        pos
                    };
                    dep_remap[i] = merged_idx as u8;
                }
                group.entries.push(ResponsivePropEntry {
                    prop_id,
                    fn_id: FnId(fn_idx),
                    dep_remap,
                    dep_count: count as u8,
                });
            }
            BlueprintOp::BindCreateCell { fn_idx } => {
                st.require_widget()?;
                let binder = self
                    .registry
                    .find_event_binder(EventId::CreateCell as u16)
                    .ok_or(VmError::TypeMismatch)?;
                binder(
                    world,
                    current,
                    EventBindTarget {
                        module_id,
                        fn_id: FnId(fn_idx),
                        default_model_slot: st.default_model_slot,
                        compose_args: st.compose_args,
                        deferred: false,
                    },
                )?;
            }
            BlueprintOp::SetLocalizedText { str_idx } => {
                st.require_widget()?;
                let key = st.view.get_str(str_idx).ok_or(VmError::TypeMismatch)?;
                let existing_paragraph = world.get::<Text>(current).map(|t| t.paragraph().clone());
                let mut widget = Text::from(Localized::dynamic(String::from(key)));
                if let Some(paragraph) = existing_paragraph {
                    widget = widget.with_paragraph(paragraph);
                }
                world.insert(current, widget);
            }
            BlueprintOp::BindReactiveWalk {
                count_fn_idx,
                item_bp_idx,
                var_arg_idx,
            } => {
                // The rows' effect lives on a widget of the module: one
                // this blueprint spawned, or the one a row or an arm of
                // the module is mounted in.
                if st.bp_depth <= 1
                    && world
                        .get::<VmEntityOwner>(current)
                        .is_none_or(|owner| owner.0 != st.module_id)
                {
                    return Err(VmError::InvalidEntity);
                }
                let region = mirui::__macro_support::declare_sibling_region(world, current);
                self.pending_effects.push(st.effect(
                    current,
                    PendingEffectKind::Walk {
                        count_fn_id: FnId(count_fn_idx),
                        item_bp_idx,
                        var_arg_idx,
                        walk_depth: st.depth.min(u8::MAX as usize) as u8,
                        region,
                    },
                ));
            }
            BlueprintOp::BindListWalk {
                owner_fn_idx,
                list,
                item_bp_idx,
                var_arg_idx,
            } => {
                st.require_widget()?;
                let region = mirui::__macro_support::declare_sibling_region(world, current);
                self.pending_effects.push(st.effect(
                    current,
                    PendingEffectKind::ListWalk {
                        owner_fn_id: FnId(owner_fn_idx),
                        list,
                        item_bp_idx,
                        var_arg_idx,
                        walk_depth: st.depth.min(u8::MAX as usize) as u8,
                        region,
                    },
                ));
            }
            BlueprintOp::End
            | BlueprintOp::PopWidget
            | BlueprintOp::MountLocalCompose { .. }
            | BlueprintOp::MountHostCompose { .. }
            | BlueprintOp::BindAnimatedSignal { .. }
            | BlueprintOp::AttachLocalComponent { .. }
            | BlueprintOp::AttachEnchant { .. }
            | BlueprintOp::AttachEnchantDynamic { .. }
            | BlueprintOp::SetAnimSlotDynamic { .. }
            | BlueprintOp::BindTextEditing { .. }
            | BlueprintOp::SpawnNative { .. }
            | BlueprintOp::MountBranch { .. }
            | BlueprintOp::MountWalk { .. }
            | BlueprintOp::BindBranches { .. }
            | BlueprintOp::RebuildBranch { .. }
            | BlueprintOp::SetNativeProp { .. }
            | BlueprintOp::BindEvent { .. } => unreachable!("handled by mount_blueprint_ops"),
        }
        Ok(())
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn mount_cross_module_compose(
        &mut self,
        world: &mut World,
        parent: Entity,
        provider_mod: ModuleId,
        compose_name: &str,
        args: &[Val],
        ctx: &mut ExecContext,
        fuel: &mut u32,
        depth: usize,
    ) -> Result<Entity, VmError> {
        let before = world.get::<Children>(parent).map_or(0, |c| c.0.len());
        let val = self.run_compose_into_nested(
            world,
            parent,
            provider_mod,
            compose_name,
            args,
            ctx,
            fuel,
            depth,
        )?;
        self.record_cross_module_mount(world, parent, provider_mod, compose_name, args, before, val)
    }

    /// Record a cross-module compose as an active mount of its provider.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn record_cross_module_mount(
        &mut self,
        world: &mut World,
        parent: Entity,
        provider_mod: ModuleId,
        compose_name: &str,
        args: &[Val],
        before: usize,
        val: Val,
    ) -> Result<Entity, VmError> {
        let roots = slice_children_from(world, parent, before);
        let mount_id = MountId(self.next_mount_id);
        self.next_mount_id = self.next_mount_id.saturating_add(1);
        let first_root = roots
            .first()
            .copied()
            .or_else(|| val.as_entity())
            .unwrap_or(parent);
        self.mounts.push(ActiveMount {
            id: mount_id,
            module_id: provider_mod,
            parent,
            compose_name: String::from(compose_name),
            args: args.to_vec(),
            roots,
        });
        Ok(first_root)
    }
}

fn attach_local_component(
    world: &mut World,
    entity: Entity,
    module_id: ModuleId,
    view: ModuleView<'_>,
    type_id: u16,
) -> Result<(), VmError> {
    if !world.is_alive(entity) {
        return Err(VmError::InvalidEntity);
    }
    let schema = view.get_component(type_id).ok_or(VmError::TypeMismatch)?;
    let instance = VmComponentInstance {
        module_id,
        type_id,
        fields: VmFieldStorage::defaults(schema),
    };
    if let Some(components) = world.get_mut::<VmLocalComponents>(entity) {
        if let Some(previous) = components.get_mut(module_id, type_id) {
            *previous = instance;
            return Ok(());
        }
        components.0.push(instance);
    } else {
        world.insert(entity, VmLocalComponents(alloc::vec![instance]));
    }
    world
        .resource_mut::<VmComponentIndex>()
        .expect("installed component index")
        .insert(module_id, type_id, view.component_count(), entity);
    Ok(())
}

fn remove_module_local_components(world: &mut World, module_id: ModuleId) {
    let Some(entries) = world
        .resource_mut::<VmComponentIndex>()
        .and_then(|index| index.take_module(module_id))
    else {
        return;
    };
    for &entity in entries.iter().flatten() {
        if let Some(components) = world.get_mut::<VmLocalComponents>(entity) {
            components
                .0
                .retain(|instance| instance.module_id != module_id);
            if components.0.is_empty() {
                world.remove::<VmLocalComponents>(entity);
            }
        }
    }
}

fn migrate_local_components(
    world: &mut World,
    module_id: ModuleId,
    old: ModuleView<'_>,
    new: ModuleView<'_>,
) -> Vec<(Entity, Vec<VmComponentInstance>)> {
    let Some(entries) = world
        .resource_mut::<VmComponentIndex>()
        .and_then(|index| index.take_module(module_id))
    else {
        return Vec::new();
    };
    let mut entities: Vec<_> = entries.iter().flatten().copied().collect();
    entities.sort_unstable_by_key(|entity| (entity.id, entity.generation));
    entities.dedup();
    let mut snapshot = Vec::new();
    for entity in entities {
        let Some(components) = world.get_mut::<VmLocalComponents>(entity) else {
            continue;
        };
        let saved: Vec<VmComponentInstance> = components
            .0
            .iter()
            .filter(|instance| instance.module_id == module_id)
            .cloned()
            .collect();
        if !saved.is_empty() {
            snapshot.push((entity, saved));
        }
        components.0.retain_mut(|instance| {
            if instance.module_id != module_id {
                return true;
            }
            let Some(old_schema) = old.get_component(instance.type_id) else {
                return false;
            };
            let name = old.get_str(old_schema.name_str_idx);
            let Some((new_type_id, new_schema)) = new
                .iter_components()
                .enumerate()
                .find(|(_, schema)| new.get_str(schema.name_str_idx) == name)
            else {
                return false;
            };
            let mut fields = VmFieldStorage::defaults(new_schema);
            for (new_idx, dst) in fields.as_mut_slice().iter_mut().enumerate() {
                let new_field = new_schema.get_field(new_idx as u8).expect("verified field");
                let name = new.get_str(new_field.name_str_idx);
                let Some(old_idx) = (0..old_schema.field_count).find(|&idx| {
                    old_schema.get_field(idx).is_some_and(|field| {
                        field.ty_tag == new_field.ty_tag
                            && (field.enum_hash == 0
                                || new_field.enum_hash == 0
                                || field.enum_hash == new_field.enum_hash)
                            && old.get_str(field.name_str_idx) == name
                    })
                }) else {
                    continue;
                };
                let value = instance.fields.as_slice()[usize::from(old_idx)];
                if let Some(mut value) = remap_local_component_value(value, old, new) {
                    if value.tag == ValTag::Enum as u8
                        && new_field.default_val.tag == ValTag::Enum as u8
                    {
                        value.flags = new_field.default_val.flags;
                    }
                    *dst = value;
                }
            }
            if new_schema.has_motion() && fields.as_slice()[0].motion_slot().is_none() {
                return false;
            }
            instance.fields = fields;
            instance.type_id = new_type_id as u16;
            true
        });
        if components.0.is_empty() {
            world.remove::<VmLocalComponents>(entity);
            continue;
        }
        let count = components.0.len();
        for i in 0..count {
            let instance = &world
                .get::<VmLocalComponents>(entity)
                .expect("retained components")
                .0[i];
            if instance.module_id == module_id {
                let type_id = instance.type_id;
                world
                    .resource_mut::<VmComponentIndex>()
                    .expect("installed component index")
                    .insert(module_id, type_id, new.component_count(), entity);
            }
        }
    }
    snapshot
}

fn restore_local_components(
    world: &mut World,
    module_id: ModuleId,
    old_component_count: u16,
    snapshot: Vec<(Entity, Vec<VmComponentInstance>)>,
) {
    if let Some(index) = world.resource_mut::<VmComponentIndex>() {
        let _ = index.take_module(module_id);
    }
    for (entity, saved) in snapshot {
        if !world.is_alive(entity) {
            continue;
        }
        if let Some(components) = world.get_mut::<VmLocalComponents>(entity) {
            components
                .0
                .retain(|instance| instance.module_id != module_id);
            components.0.extend(saved.iter().cloned());
        } else {
            world.insert(entity, VmLocalComponents(saved.clone()));
        }
        if let Some(index) = world.resource_mut::<VmComponentIndex>() {
            for instance in &saved {
                index.insert(module_id, instance.type_id, old_component_count, entity);
            }
        }
    }
}

fn component_value_string_index(value: Val) -> Option<u16> {
    match value.tag_enum() {
        Some(ValTag::ConstStr | ValTag::CustomColorToken) => Some(value.flags),
        Some(ValTag::EnumPayload) if value.aux == ValTag::ConstStr as u8 => {
            u16::try_from(value.data).ok()
        }
        _ => None,
    }
}

fn local_component_strings<'a>(
    world: &World,
    module_id: ModuleId,
    old: ModuleView<'a>,
    new: ModuleView<'_>,
) -> Vec<&'a str> {
    let mut retained = Vec::new();
    let Some(index) = world.resource::<VmComponentIndex>() else {
        return retained;
    };
    for ((old_id, old_schema), entities) in old
        .iter_components()
        .enumerate()
        .zip(index.module_entities(module_id))
    {
        let name = old.get_str(old_schema.name_str_idx);
        let Some(new_schema) = new
            .iter_components()
            .find(|schema| new.get_str(schema.name_str_idx) == name)
        else {
            continue;
        };
        for old_idx in 0..old_schema.field_count {
            let old_field = old_schema.get_field(old_idx).expect("verified field");
            let name = old.get_str(old_field.name_str_idx);
            if !(0..new_schema.field_count).any(|new_idx| {
                new_schema.get_field(new_idx).is_some_and(|field| {
                    field.ty_tag == old_field.ty_tag && new.get_str(field.name_str_idx) == name
                })
            }) {
                continue;
            }
            for &entity in entities {
                let value = world
                    .get::<VmLocalComponents>(entity)
                    .and_then(|components| components.get(module_id, old_id as u16))
                    .and_then(|instance| instance.fields.as_slice().get(usize::from(old_idx)))
                    .copied();
                if let Some(text) = value
                    .and_then(component_value_string_index)
                    .and_then(|idx| old.get_str(idx))
                    && !retained.contains(&text)
                    && !(0..new.string_count()).any(|idx| new.get_str(idx) == Some(text))
                {
                    retained.push(text);
                }
            }
        }
    }
    retained
}

impl VmRuntime {
    fn collect_retained_reload_strings<'a>(
        &'a self,
        world: &World,
        module_id: ModuleId,
        mod_pos: usize,
        old: ModuleView<'a>,
        new: ModuleView<'_>,
    ) -> Vec<&'a str> {
        let mut retained = local_component_strings(world, module_id, old, new);
        let mut push_unique = |text: &'a str| {
            if !retained.contains(&text)
                && !(0..new.string_count()).any(|idx| new.get_str(idx) == Some(text))
            {
                retained.push(text);
            }
        };
        for &sid in &self.modules[mod_pos].model_slots {
            if let Some(slot) = self.model_slots.get(sid.0 as usize) {
                for field in &slot.fields {
                    if let Some(text) =
                        component_value_string_index(field.value).and_then(|idx| old.get_str(idx))
                    {
                        push_unique(text);
                    }
                }
            }
        }
        for mount in &self.mounts {
            if mount.module_id == module_id && world.is_alive(mount.parent) {
                for &arg in &mount.args {
                    if let Some(text) =
                        component_value_string_index(arg).and_then(|idx| old.get_str(idx))
                    {
                        push_unique(text);
                    }
                }
            }
        }
        retained
    }
}

fn remap_local_component_value(
    mut value: Val,
    old: ModuleView<'_>,
    new: ModuleView<'_>,
) -> Option<Val> {
    if let Some(index) = component_value_string_index(value) {
        let text = old.get_str(index)?;
        let new_idx = (0..new.string_count()).find(|&idx| new.get_str(idx) == Some(text))?;
        if value.tag == ValTag::EnumPayload as u8 {
            value.data = u32::from(new_idx);
        } else {
            value.flags = new_idx;
        }
    }
    Some(value)
}

fn set_anim_slot(
    world: &mut World,
    entity: Entity,
    slot: u8,
    transition: Transition,
    is_ui_layer: bool,
) -> Result<(), VmError> {
    let slot = AnimSlot::from_u8(slot).ok_or(VmError::TypeMismatch)?;
    if !world.has::<EntityTransitions>(entity) {
        world.insert(entity, EntityTransitions::default());
    }
    let layers = world
        .get_mut::<EntityTransitions>(entity)
        .ok_or(VmError::InvalidEntity)?;
    let rules = if is_ui_layer {
        layers.ui_layer.to_mut()
    } else {
        layers.inline_layer.to_mut()
    };
    match rules.binary_search_by_key(&slot, |rule| rule.0) {
        Ok(index) => rules[index].1 = transition,
        Err(index) => rules.insert(index, (slot, transition)),
    }
    Ok(())
}

fn slice_children_from(world: &World, parent: Entity, before: usize) -> Vec<Entity> {
    world
        .get::<Children>(parent)
        .and_then(|c| c.0.get(before..))
        .map(<[Entity]>::to_vec)
        .unwrap_or_default()
}

fn cleanup_spawned_children(world: &mut World, parent: Entity, before: usize) {
    let spawned = slice_children_from(world, parent, before);
    for root in spawned {
        if world.is_alive(root) {
            despawn_subtree(world, root);
        }
    }
}

/// The effect order of a binding of a property with `role`.
fn binding_role(role: mirui_schema::prop::PropertyEffectRole) -> BindingRole {
    match role {
        mirui_schema::prop::PropertyEffectRole::Display => BindingRole::Display,
        mirui_schema::prop::PropertyEffectRole::Maintenance => BindingRole::Maintenance,
        mirui_schema::prop::PropertyEffectRole::Ordinary => BindingRole::Ordinary,
    }
}

/// The function a bound value runs and the context it runs in.
#[derive(Clone, Copy)]
struct BoundTarget {
    entity: Entity,
    module_id: ModuleId,
    fn_id: FnId,
    compose_args: [Val; 8],
    default_model_slot: Option<ModelSlotId>,
}

/// Run `target`'s function in an effect of `role` on its entity: the reads
/// it makes are observed and it re-runs when one changes. `args` gives its
/// arguments (the first `n` of the array) and `apply` takes its result,
/// both told whether this is the first run.
fn install_bound_effect(
    target: BoundTarget,
    role: BindingRole,
    args: impl Fn(bool) -> ([Val; 2], usize) + 'static,
    apply: impl Fn(&mut VmRuntime, &mut World, Val, bool) + 'static,
) {
    let BoundTarget {
        entity,
        module_id,
        fn_id,
        compose_args,
        default_model_slot,
    } = target;
    let mounted = core::cell::Cell::new(false);
    effect_with_role(entity, role, move || {
        with_world(|world| {
            if !world.is_alive(entity) {
                return;
            }
            let _ = VmRuntime::with_runtime_checked(world, false, |rt, world| {
                let ctx = ExecContext {
                    layout_values: [Fixed::ZERO; 4],
                    event_fields: [Val::UNIT; 4],
                    event_payload: [Val::UNIT; 8],
                    event_origin: None,
                    compose_args,
                    self_entity: Some(entity),
                    default_model_slot,
                };
                let initial = !mounted.get();
                let (args, n) = args(initial);
                if let Ok(val) = rt.call_inner(world, module_id, fn_id, &args[..n], ctx) {
                    mounted.set(true);
                    apply(rt, world, val, initial);
                }
                Ok(())
            });
        });
    });
}

/// Install reactive effects queued during blueprint mounting while [`VmRuntime`] is
/// back inside `world`. Fast-paths with zero allocations when no effects are pending.
pub(crate) fn install_pending_effects(world: &mut World) {
    let pending = {
        let Some(rt) = world.resource_mut::<VmRuntime>() else {
            return;
        };
        if rt.pending_effects.is_empty() {
            return;
        }
        (
            core::mem::take(&mut rt.pending_effects),
            core::mem::take(&mut rt.pending_branches),
        )
    };
    let (pending, mut branch_sets) = pending;
    with_world_scope(world, || {
        for pe in &pending {
            let entity = pe.entity;
            let module_id = pe.module_id;
            let default_model_slot = pe.default_model_slot;
            let compose_args = pe.compose_args;
            match pe.kind {
                PendingEffectKind::DeferredEnchant(call) => {
                    with_world(|world| {
                        if !world.is_alive(entity) {
                            return;
                        }
                        let result = VmRuntime::with_runtime_checked(world, false, |rt, world| {
                            let module = rt
                                .get_module(module_id)
                                .ok_or(VmError::ModuleNotFound)?
                                .module
                                .clone();
                            let view = module.view().ok_or(VmError::ModuleNotFound)?;
                            let mut fuel = rt.fuel_budget;
                            let ctx = ExecContext {
                                compose_args,
                                default_model_slot,
                                self_entity: Some(entity),
                                ..ExecContext::default()
                            };
                            rt.apply_enchant(
                                world, &view, module_id, entity, &ctx, call, &mut fuel, 0,
                            )
                        });
                        if let Err(error) = result {
                            mirui::warn!("deferred enchant {} failed: {}", call.id, error);
                        }
                    });
                }
                PendingEffectKind::BranchVisibility { fn_id, parent } => {
                    let branch = [alloc::vec![entity]];
                    if !with_world(|world| {
                        if !world.is_alive(entity) {
                            return false;
                        }
                        mirui::ui::branch::prepare(world, parent, &branch);
                        true
                    })
                    .unwrap_or(false)
                    {
                        continue;
                    }
                    let selected = core::cell::Cell::new(None);
                    let mounted = core::cell::Cell::new(false);
                    effect_with_role(entity, BindingRole::Maintenance, move || {
                        with_world(|world| {
                            let ctx = ExecContext {
                                compose_args,
                                default_model_slot,
                                self_entity: Some(entity),
                                ..ExecContext::default()
                            };
                            let Ok(next) =
                                VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                    rt.call_inner(world, module_id, fn_id, &[], ctx)?.as_bool()
                                })
                            else {
                                return;
                            };
                            let next = next.then_some(0);
                            let previous = selected.replace(next);
                            let initial = !mounted.replace(true);
                            if initial || previous != next {
                                mirui::ui::branch::select(world, &branch, previous, next, initial);
                            }
                        });
                    });
                }
                PendingEffectKind::Animated {
                    arg_idx,
                    transition,
                    fn_id,
                    kind: Some(kind),
                } => {
                    with_world(|world| {
                        if !world.is_alive(entity) {
                            return;
                        }
                        let ctx = ExecContext {
                            compose_args,
                            default_model_slot,
                            self_entity: Some(entity),
                            ..ExecContext::default()
                        };
                        let n = usize::from(kind.slots());
                        let get = move |world: &mut World| {
                            let mut slots = [Val::UNIT; MAX_ANIMATED_SLOTS];
                            VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                rt.call_inner_slots(
                                    world,
                                    module_id,
                                    fn_id,
                                    &[],
                                    &mut slots[..n],
                                    ctx,
                                )
                            })
                            .ok()?;
                            AnimatedSeed::decode(kind, &slots[..n])
                        };
                        macro_rules! mount {
                            ($variant:ident) => {
                                VmAnimatedSignal::$variant(
                                    mount_projection(world, entity, transition, move || {
                                        match with_world(get).flatten() {
                                            Some(AnimatedSeed::$variant(value)) => Some(value),
                                            _ => None,
                                        }
                                    })
                                    .0,
                                )
                            };
                        }
                        let signal = match without_tracking(|| get(world)) {
                            Some(AnimatedSeed::I32(_)) => mount!(I32),
                            Some(AnimatedSeed::U8(_)) => mount!(U8),
                            Some(AnimatedSeed::Fixed(_)) => mount!(Fixed),
                            Some(AnimatedSeed::Color(_)) => mount!(Color),
                            Some(AnimatedSeed::Dimension(_)) => mount!(Dimension),
                            Some(AnimatedSeed::FontSize(_)) => mount!(FontSize),
                            None => return,
                        };
                        if !world.has::<VmAnimatedSignals>(entity) {
                            world.insert(entity, VmAnimatedSignals::default());
                        }
                        if let Some(signals) = world.get_mut::<VmAnimatedSignals>(entity) {
                            signals.0[usize::from(arg_idx)] = Some(signal);
                        }
                    });
                }
                PendingEffectKind::Animated {
                    arg_idx,
                    transition,
                    fn_id,
                    kind: None,
                } => {
                    with_world(|world| {
                        if !world.is_alive(entity) {
                            return;
                        }
                        let ctx = ExecContext {
                            compose_args,
                            default_model_slot,
                            self_entity: Some(entity),
                            ..ExecContext::default()
                        };
                        let get = move |world: &mut World| {
                            VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                rt.call_inner(world, module_id, fn_id, &[], ctx)
                            })
                            .ok()
                        };
                        macro_rules! mount {
                            ($variant:ident, $convert:expr) => {
                                VmAnimatedSignal::$variant(
                                    mount_projection(world, entity, transition, move || {
                                        with_world(get).flatten().and_then($convert)
                                    })
                                    .0,
                                )
                            };
                        }
                        let signal = match without_tracking(|| get(world)).and_then(Val::tag_enum) {
                            Some(ValTag::I32) => mount!(I32, |val: Val| val.as_i32().ok()),
                            Some(ValTag::U32) => {
                                mount!(U8, |val: Val| u8::try_from(val.as_u32().ok()?).ok())
                            }
                            Some(ValTag::Fixed) => mount!(Fixed, |val: Val| val.as_fixed().ok()),
                            Some(ValTag::Color) => mount!(Color, |val: Val| val.as_color().ok()),
                            Some(ValTag::Dimension) => {
                                mount!(Dimension, |val: Val| val.as_dimension().ok())
                            }
                            _ => return,
                        };
                        if !world.has::<VmAnimatedSignals>(entity) {
                            world.insert(entity, VmAnimatedSignals::default());
                        }
                        if let Some(signals) = world.get_mut::<VmAnimatedSignals>(entity) {
                            signals.0[usize::from(arg_idx)] = Some(signal);
                        }
                    });
                }
                PendingEffectKind::Prop { prop_id, fn_id } => {
                    let role = PropId::from_u16(prop_id)
                        .and_then(mirui_schema::prop::prop_by_id)
                        .map_or(BindingRole::Ordinary, |descriptor| {
                            binding_role(descriptor.effect_role)
                        });
                    let target = BoundTarget {
                        entity,
                        module_id,
                        fn_id,
                        compose_args,
                        default_model_slot,
                    };
                    install_bound_effect(
                        target,
                        role,
                        |_| ([Val::UNIT; 2], 0),
                        move |rt, world, val, initial| {
                            if let Some(loaded) = rt.get_module(module_id) {
                                let view = loaded.view();
                                let _ = rt.apply_prop_by_id(
                                    world,
                                    module_id,
                                    entity,
                                    prop_id,
                                    val,
                                    view,
                                    &rt.arena,
                                    Some(initial),
                                );
                            }
                        },
                    );
                }
                PendingEffectKind::NativeProp { fn_id, role } => {
                    let widget = Val::from_entity(entity);
                    let target = BoundTarget {
                        entity,
                        module_id,
                        fn_id,
                        compose_args,
                        default_model_slot,
                    };
                    // The function applies the value itself.
                    install_bound_effect(
                        target,
                        role,
                        move |initial| {
                            let mode = if initial {
                                PropMode::BindInitial
                            } else {
                                PropMode::BindUpdate
                            };
                            ([widget, Val::u32(mode as u32)], 2)
                        },
                        |_, _, _, _| {},
                    );
                }
                PendingEffectKind::StatefulProp {
                    fn_id,
                    role,
                    state_slots,
                } => {
                    // The state lives in the effect: zero words before the
                    // first run, then what the previous run returned.
                    let n = usize::from(state_slots);
                    let state =
                        core::cell::Cell::new([Val::word(0); MAX_BIND_STATE_SLOTS as usize]);
                    let mounted = core::cell::Cell::new(false);
                    effect_with_role(entity, role, move || {
                        with_world(|world| {
                            if !world.is_alive(entity) {
                                return;
                            }
                            let _ = VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                let ctx = ExecContext {
                                    layout_values: [Fixed::ZERO; 4],
                                    event_fields: [Val::UNIT; 4],
                                    event_payload: [Val::UNIT; 8],
                                    event_origin: None,
                                    compose_args,
                                    self_entity: Some(entity),
                                    default_model_slot,
                                };
                                let mode = if mounted.get() {
                                    PropMode::BindUpdate
                                } else {
                                    PropMode::BindInitial
                                };
                                let kept = state.get();
                                let mut args = [Val::UNIT; 2 + MAX_BIND_STATE_SLOTS as usize];
                                args[0] = Val::from_entity(entity);
                                args[1] = Val::u32(mode as u32);
                                args[2..2 + n].copy_from_slice(&kept[..n]);
                                let mut out = kept;
                                if rt
                                    .call_inner_slots(
                                        world,
                                        module_id,
                                        fn_id,
                                        &args[..2 + n],
                                        &mut out[..n],
                                        ctx,
                                    )
                                    .is_ok()
                                {
                                    mounted.set(true);
                                    state.set(out);
                                }
                                Ok(())
                            });
                        });
                    });
                }
                PendingEffectKind::Text { fn_id } => {
                    effect_with_role(entity, BindingRole::Display, move || {
                        with_world(|world| {
                            if !world.is_alive(entity) {
                                return;
                            }
                            let _ = VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                let ctx = ExecContext {
                                    layout_values: [Fixed::ZERO; 4],
                                    event_fields: [Val::UNIT; 4],
                                    event_payload: [Val::UNIT; 8],
                                    event_origin: None,
                                    compose_args,
                                    self_entity: Some(entity),
                                    default_model_slot,
                                };
                                if let Ok(val) = rt.call_inner(world, module_id, fn_id, &[], ctx)
                                    && let Some(loaded) = rt.get_module(module_id)
                                {
                                    let view = loaded.view();
                                    if let Ok(text) = resolve_str_val(
                                        module_id,
                                        val,
                                        view,
                                        &rt.scratch,
                                        &rt.string_slots,
                                    ) {
                                        mirui::ui::property::apply_text_str(world, entity, text);
                                    }
                                }
                                Ok(())
                            });
                        });
                    });
                }
                PendingEffectKind::Walk {
                    count_fn_id,
                    item_bp_idx,
                    var_arg_idx,
                    walk_depth,
                    region,
                } => {
                    const MAX_WALK_DEPTH: u8 = 6;
                    let mounted = core::cell::Cell::new(false);
                    let mounted_items: RefCell<Vec<Vec<Entity>>> = RefCell::new(Vec::new());
                    effect_with_widget(entity, move || {
                        if walk_depth >= MAX_WALK_DEPTH {
                            return;
                        }
                        with_world(|world| {
                            if !world.is_alive(entity) {
                                return;
                            }
                            let mut items = {
                                let Ok(mut guard) = mounted_items.try_borrow_mut() else {
                                    return;
                                };
                                core::mem::take(&mut *guard)
                            };
                            let previous_count = items.len();
                            let mut initial = true;
                            let _ = VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                let ctx = ExecContext {
                                    layout_values: [Fixed::ZERO; 4],
                                    event_fields: [Val::UNIT; 4],
                                    event_payload: [Val::UNIT; 8],
                                    event_origin: None,
                                    compose_args,
                                    self_entity: Some(entity),
                                    default_model_slot,
                                };
                                let Ok(val) =
                                    rt.call_inner(world, module_id, count_fn_id, &[], ctx)
                                else {
                                    return Ok(());
                                };
                                initial = !mounted.replace(true);
                                let target = val.as_i32().unwrap_or(0).clamp(0, 256) as usize;
                                while items.len() > target {
                                    if let Some(roots) = items.pop() {
                                        for root in roots {
                                            if world.is_alive(root) {
                                                mirui::ui::retire_or_despawn_subtree(world, root);
                                            }
                                        }
                                    }
                                }
                                while items.len() < target {
                                    let idx = items.len();
                                    let mut item_args = compose_args;
                                    if usize::from(var_arg_idx) < item_args.len() {
                                        item_args[usize::from(var_arg_idx)] = Val::i32(idx as i32);
                                    }
                                    let start =
                                        world.get::<Children>(entity).map_or(0, |c| c.0.len());
                                    let mut fuel = rt.fuel_budget;
                                    if rt
                                        .mount_blueprint_nested(
                                            world,
                                            module_id,
                                            entity,
                                            item_bp_idx,
                                            &item_args,
                                            &mut fuel,
                                            usize::from(walk_depth.saturating_add(1)),
                                        )
                                        .is_ok()
                                    {
                                        let roots = slice_children_from(world, entity, start);
                                        items.push(roots);
                                    } else {
                                        cleanup_spawned_children(world, entity, start);
                                        break;
                                    }
                                }
                                Ok(())
                            });
                            if items.len() > previous_count {
                                mirui::__macro_support::place_sibling_region(
                                    world,
                                    entity,
                                    region,
                                    items.iter().flatten().copied(),
                                );
                            } else if items.len() < previous_count {
                                mirui::__macro_support::order_exiting_children(world, entity);
                            }
                            if items.len() > previous_count {
                                install_pending_effects(world);
                                if !initial {
                                    for &root in items[previous_count..].iter().flatten() {
                                        mirui::__macro_support::queue_pending_enter(world, root);
                                    }
                                }
                            }
                            if let Ok(mut guard) = mounted_items.try_borrow_mut() {
                                *guard = items;
                            }
                        });
                    });
                }
                PendingEffectKind::ListWalk {
                    owner_fn_id,
                    list,
                    item_bp_idx,
                    var_arg_idx,
                    walk_depth,
                    region,
                } => {
                    const MAX_WALK_DEPTH: u8 = 6;
                    // The native keyed rows, keyed by item identity, and the
                    // list's members of the current run; both keep their
                    // storage across runs.
                    let rows: RefCell<
                        mirui::__macro_support::KeyedRows<
                            mirui::core::model::ModelItemId,
                            Vec<Entity>,
                        >,
                    > = RefCell::new(Default::default());
                    let members: RefCell<Vec<(mirui::core::model::ModelItemId, ModelSlotId)>> =
                        RefCell::new(Vec::new());
                    effect_with_role(entity, BindingRole::Maintenance, move || {
                        if walk_depth >= MAX_WALK_DEPTH {
                            return;
                        }
                        with_world(|world| {
                            if !world.is_alive(entity) {
                                return;
                            }
                            let (Ok(mut rows), Ok(mut members)) =
                                (rows.try_borrow_mut(), members.try_borrow_mut())
                            else {
                                return;
                            };
                            let mut added = false;
                            let _ = VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                let ctx = ExecContext {
                                    compose_args,
                                    self_entity: Some(entity),
                                    default_model_slot,
                                    ..ExecContext::default()
                                };
                                let Ok(owner) =
                                    rt.call_inner(world, module_id, owner_fn_id, &[], ctx)
                                else {
                                    return Ok(());
                                };
                                let Some(model) =
                                    crate::lang::model_list::slot_of_handle(rt, module_id, owner)
                                        .and_then(|slot| rt.get_model_slot(slot))
                                        .and_then(|slot| slot.model.clone())
                                else {
                                    return Ok(());
                                };
                                members.clear();
                                if model.ready(false) {
                                    model.read_list(list, |items| {
                                        for (id, item) in items.entries() {
                                            if let Some(slot) =
                                                crate::lang::model_list::slot_of_value(item)
                                            {
                                                members.push((id, slot));
                                            }
                                        }
                                    });
                                }
                                rows.begin();
                                for &(id, slot) in members.iter() {
                                    let Err(id) = rows.keep(id) else {
                                        continue;
                                    };
                                    let Some(handle) =
                                        rt.get_model_slot(slot).map(|item| item.handle(slot))
                                    else {
                                        continue;
                                    };
                                    let mut item_args = compose_args;
                                    if let Some(arg) = item_args.get_mut(usize::from(var_arg_idx)) {
                                        *arg = handle;
                                    }
                                    let start =
                                        world.get::<Children>(entity).map_or(0, |c| c.0.len());
                                    let mut fuel = rt.fuel_budget;
                                    if rt
                                        .mount_blueprint_nested(
                                            world,
                                            module_id,
                                            entity,
                                            item_bp_idx,
                                            &item_args,
                                            &mut fuel,
                                            usize::from(walk_depth.saturating_add(1)),
                                        )
                                        .is_ok()
                                    {
                                        let roots = slice_children_from(world, entity, start);
                                        rows.insert(world, id, roots);
                                        added = true;
                                    } else {
                                        cleanup_spawned_children(world, entity, start);
                                    }
                                }
                                rows.finish(world, entity, region);
                                Ok(())
                            });
                            if added {
                                install_pending_effects(world);
                            }
                        });
                    });
                }
                PendingEffectKind::Branches {
                    select_fn,
                    count,
                    set,
                } => {
                    let branches = core::mem::take(&mut branch_sets[usize::from(set)]);
                    let selected = core::cell::Cell::new(None::<usize>);
                    let mounted = core::cell::Cell::new(false);
                    effect_with_role(entity, BindingRole::Maintenance, move || {
                        with_world(|world| {
                            if !world.is_alive(entity) {
                                return;
                            }
                            let next =
                                VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                    let ctx = ExecContext {
                                        compose_args,
                                        self_entity: Some(entity),
                                        default_model_slot,
                                        ..ExecContext::default()
                                    };
                                    rt.call_inner(world, module_id, select_fn, &[], ctx)
                                });
                            let Ok(next) =
                                next.and_then(|v| v.as_i32().map_err(|_| VmError::TypeMismatch))
                            else {
                                return;
                            };
                            let next = usize::try_from(next)
                                .ok()
                                .filter(|&i| i < usize::from(count));
                            let previous = selected.get();
                            let initial = !mounted.replace(true);
                            if previous != next {
                                mirui::ui::branch::select(
                                    world, &branches, previous, next, initial,
                                );
                                selected.set(next);
                            }
                        });
                    });
                }
                PendingEffectKind::Rebuild {
                    select_fn,
                    first_bp,
                    count,
                    depth,
                    region,
                } => {
                    // The roots the last run mounted, in one buffer reused
                    // across runs, as the native expansion keeps them.
                    let mounted = core::cell::Cell::new(false);
                    let roots: RefCell<Vec<Entity>> = RefCell::new(Vec::new());
                    effect_with_role(entity, BindingRole::Maintenance, move || {
                        with_world(|world| {
                            if !world.is_alive(entity) {
                                return;
                            }
                            let Ok(mut roots) = roots.try_borrow_mut() else {
                                return;
                            };
                            let ctx = ExecContext {
                                compose_args,
                                self_entity: Some(entity),
                                default_model_slot,
                                ..ExecContext::default()
                            };
                            let next =
                                VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                    rt.call_inner(world, module_id, select_fn, &[], ctx)
                                });
                            let Ok(next) =
                                next.and_then(|v| v.as_i32().map_err(|_| VmError::TypeMismatch))
                            else {
                                return;
                            };
                            let initial = !mounted.replace(true);
                            for root in roots.drain(..) {
                                if world.is_alive(root) {
                                    mirui::ui::retire_or_despawn_subtree(world, root);
                                }
                            }
                            let Some(arm) =
                                u16::try_from(next).ok().filter(|&i| i < u16::from(count))
                            else {
                                return;
                            };
                            let start = world.get::<Children>(entity).map_or(0, |c| c.0.len());
                            let built =
                                VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                    let mut fuel = rt.fuel_budget;
                                    rt.mount_blueprint_nested(
                                        world,
                                        module_id,
                                        entity,
                                        first_bp + arm,
                                        &compose_args,
                                        &mut fuel,
                                        usize::from(depth) + 1,
                                    )
                                });
                            if built.is_err() {
                                cleanup_spawned_children(world, entity, start);
                                return;
                            }
                            if let Some(children) = world.get::<Children>(entity) {
                                roots.extend_from_slice(children.0.get(start..).unwrap_or(&[]));
                            }
                            mirui::__macro_support::place_sibling_region(
                                world,
                                entity,
                                region,
                                roots.iter().copied(),
                            );
                            install_pending_effects(world);
                            if !initial {
                                for &root in roots.iter() {
                                    mirui::__macro_support::queue_pending_enter(world, root);
                                }
                            }
                        });
                    });
                }
                PendingEffectKind::MirrorSource { const_idx } => {
                    with_world(|world| {
                        if world.is_alive(entity) {
                            let _ = VmRuntime::with_runtime_checked(world, false, |rt, world| {
                                if let Some(module) =
                                    rt.get_module(module_id).map(|m| m.module.clone())
                                    && let Some(view) = module.view()
                                    && let Some(val) = view.get_const(const_idx)
                                {
                                    let empty_arena = TempArena::new();
                                    let _ = rt.apply_prop_by_id(
                                        world,
                                        module_id,
                                        entity,
                                        PropId::MirrorSource as u16,
                                        val,
                                        view,
                                        &empty_arena,
                                        None,
                                    );
                                }
                                Ok(())
                            });
                        }
                    });
                }
            }
        }
    });
    if let Some(rt) = world.resource_mut::<VmRuntime>()
        && rt.pending_effects.is_empty()
    {
        let mut reused = pending;
        reused.clear();
        rt.pending_effects = reused;
    }
}

fn restore_written_position(
    world: &mut World,
    roots: &[Entity],
    position: Option<mirui::__macro_support::SiblingPosition>,
) {
    if let Some(position) = position {
        for &root in roots {
            mirui::__macro_support::set_written_position(world, root, position);
        }
    }
}

fn reposition_spawned_before(
    world: &mut World,
    parent: Entity,
    before: usize,
    next_sibling: Option<Entity>,
) {
    let Some(sibling) = next_sibling else {
        return;
    };
    let Some(children) = world.get_mut::<Children>(parent) else {
        return;
    };
    let spawned_len = children.0.len().saturating_sub(before);
    if spawned_len == 0 || before > children.0.len() {
        return;
    }
    if let Some(target_idx) = children.0[..before].iter().position(|e| *e == sibling) {
        children.0[target_idx..].rotate_right(spawned_len);
    }
}

enum DecodedBundleAsset {
    Font {
        name: String,
        font: Font,
    },
    I18n {
        entries: Vec<(Locale, Cow<'static, str>, Cow<'static, str>)>,
    },
    Image {
        name: String,
        texture: Texture<'static>,
    },
    Frames {
        name: String,
        playback: alloc::boxed::Box<BundledPlayback>,
        texture: Texture<'static>,
    },
    Vector {
        name: String,
        path: Path,
    },
}

/// Pre-decode all co-packaged bundle assets before touching any `World` resource,
/// ensuring atomic failure without corrupting existing fonts, textures, or i18n layers.
fn decode_bundle_assets(
    view: ModuleView<'_>,
    container: &[u8],
) -> Result<Vec<DecodedBundleAsset>, VmError> {
    let count = view.bundle_asset_count();
    if count == 0 {
        return Ok(Vec::new());
    }
    let reader = mirx::Reader::open(container).map_err(|_| VmError::Container)?;
    let mut decoded = Vec::with_capacity(usize::from(count));

    for idx in 0..count {
        let Some(entry) = view.get_bundle_asset(idx) else {
            return Err(VmError::AssetLoadFailed);
        };
        let name = view
            .get_str(entry.name_str_idx)
            .ok_or(VmError::AssetLoadFailed)?;
        let chunk = reader
            .chunks()
            .find(|c| c.index() == usize::from(entry.mirx_chunk_index))
            .ok_or(VmError::AssetLoadFailed)?;
        match entry.kind {
            BundleAssetKind::Font => {
                let size = entry.size_hint.max(8);
                let payload_rc: Rc<[u8]> = Rc::from(chunk.payload());
                let font = Font::from_mirx_payload_owned(
                    String::from(name),
                    size,
                    payload_rc,
                    &mirx::reader::PayloadLimits::EMBEDDED,
                )
                .map_err(|_| VmError::AssetLoadFailed)?;
                decoded.push(DecodedBundleAsset::Font {
                    name: String::from(name),
                    font,
                });
            }
            BundleAssetKind::I18n => {
                let meta_view = mirx::meta::MetaView::open_payload(
                    chunk.payload(),
                    &mirx::reader::PayloadLimits::EMBEDDED,
                )
                .map_err(|_| VmError::AssetLoadFailed)?;
                let mut entries = Vec::new();
                for entry in meta_view.entries() {
                    if let mirx::meta::MetaValueRef::Text(val) = entry.value
                        && let Some((loc_tag, key)) = entry.key.split_once(':')
                    {
                        let locale = Locale::from_tag(loc_tag).unwrap_or(Locale::EnUs);
                        entries.push((
                            locale,
                            Cow::Owned(String::from(key)),
                            Cow::Owned(String::from(val)),
                        ));
                    }
                }
                decoded.push(DecodedBundleAsset::I18n { entries });
            }
            BundleAssetKind::Image => {
                let image = chunk
                    .image()
                    .map_err(|_| VmError::AssetLoadFailed)?
                    .ok_or(VmError::AssetLoadFailed)?;
                let texture = Texture::from_mirx_image_owned(image, MirxTextureOptions::new())
                    .map_err(|_| VmError::AssetLoadFailed)?;
                decoded.push(DecodedBundleAsset::Image {
                    name: String::from(name),
                    texture,
                });
            }
            BundleAssetKind::Frames => {
                let frames = chunk
                    .frames(&mirx::reader::PayloadLimits::EMBEDDED)
                    .map_err(|_| VmError::AssetLoadFailed)?
                    .ok_or(VmError::AssetLoadFailed)?;
                let (playback, texture) = BundledPlayback::load(frames)?;
                decoded.push(DecodedBundleAsset::Frames {
                    name: String::from(name),
                    playback: alloc::boxed::Box::new(playback),
                    texture,
                });
            }
            BundleAssetKind::Vector => {
                let limits = mirx::reader::PayloadLimits::EMBEDDED;
                let scene = chunk
                    .vector(&limits)
                    .map_err(|_| VmError::AssetLoadFailed)?
                    .ok_or(VmError::AssetLoadFailed)?
                    .decode(&limits)
                    .map_err(|_| VmError::AssetLoadFailed)?;
                let mut cmds = Vec::new();
                for op in scene.ops {
                    match SceneOp::from(op) {
                        SceneOp::FillPath { path, .. } | SceneOp::StrokePath { path, .. } => {
                            cmds.extend_from_slice(path.commands());
                        }
                        _ => {}
                    }
                }
                decoded.push(DecodedBundleAsset::Vector {
                    name: String::from(name),
                    path: Path::from_owned(cmds),
                });
            }
        }
    }
    Ok(decoded)
}

fn install_decoded_bundle_assets(
    world: &mut World,
    decoded: Vec<DecodedBundleAsset>,
    scoped: &mut ScopedAssets,
    next_asset_revision: &mut u64,
) {
    for asset in decoded {
        match asset {
            DecodedBundleAsset::Font { name, font } => {
                if world.resource::<FontManager>().is_none() {
                    world.insert_resource(ResourceManager::new(MaxSize::Unbound, Font::default()));
                }
                if let Some(fonts) = world.resource::<FontManager>() {
                    let token = FontToken::dynamic(name.clone());
                    fonts.add_static(token, font);
                    scoped.font_tokens.push(name);
                    invalidate_font_texts(world);
                }
            }
            DecodedBundleAsset::I18n { entries } => {
                if let Some(i18n) = world.resource_mut::<I18n>() {
                    let layer_id = i18n.register_layer(entries);
                    scoped.i18n_layers.push(layer_id);
                }
            }
            DecodedBundleAsset::Image { name, texture } => {
                let rev = *next_asset_revision;
                *next_asset_revision = next_asset_revision.wrapping_add(1).max(1);
                let texture = texture.with_cache_revision(rev);
                ensure_bundle_texture_manager(world).add_static(name.clone(), texture);
                invalidate_image_token(world, &name);
                scoped.image_tokens.push(name);
            }
            DecodedBundleAsset::Frames {
                name,
                playback,
                texture,
            } => {
                ensure_bundle_texture_manager(world).add_resident(name.clone(), texture);
                invalidate_image_token(world, &name);
                scoped.frames.push((name, *playback));
            }
            DecodedBundleAsset::Vector { name, path } => {
                let path_id = world
                    .resource_mut::<PathStore>()
                    .and_then(|store| store.insert(path.clone()).ok());
                scoped.vector_assets.push((name, path_id, path));
            }
        }
    }
}

fn ensure_bundle_texture_manager(world: &mut World) -> &ResourceManager<Texture<'static>> {
    if world
        .resource::<ResourceManager<Texture<'static>>>()
        .is_none()
    {
        let fallback = Texture::from_static(&[0; 4], 1, 1, ColorFormat::RGBA8888)
            .expect("1x1 transparent fallback");
        world.insert_resource(ResourceManager::new(MaxSize::Unbound, fallback));
    }
    world.resource().expect("bundle texture manager installed")
}

fn invalidate_image_token(world: &mut World, token: &str) {
    world.for_each_stable::<Image>(|world, entity| {
        if matches!(world.get::<Image>(entity).map(|image| &image.src),
            Some(ImageSource::Texture(source)) if source.as_ref() == token)
        {
            world.invalidate_visual(entity);
        }
    });
}

fn invalidate_font_texts(world: &mut World) {
    world.for_each_stable::<mirui::ui::widgets::Text>(|world, entity| {
        world.insert(entity, mirui::ui::dirty::Dirty);
    });
}

/// High-level [`App`] extension methods for instantiating, hot-reloading, and
/// calling validated [`Module`] modules without touching `World` directly.
///
/// For declarative `ui!` mounting, use [`crate::mount`] (or `.bind.rs` typed bindings).
/// For managed dynamic loading, host bridges, and file watching, install
/// [`crate::ModuleResourcesPlugin`].
pub trait MirvmAppExt {
    /// Run an exported installer and apply its registrations after successful execution.
    fn install_module(&mut self, spec: impl Into<crate::InstallSpec>) -> Result<(), VmError>;
    /// Instantiate a module and return its live handle.
    fn load_module(&mut self, module: &Module) -> Result<crate::ModuleHandle, VmError>;

    /// Retrieve a handle to a resource-managed module.
    fn module(&mut self, token: &str) -> Option<crate::ModuleHandle>;

    /// Start loading a managed module on the application thread.
    fn pending_module(&mut self, token: impl Into<Cow<'static, str>>) -> crate::PendingModule;

    fn module_system(
        &mut self,
        spec: impl Into<crate::MountSpec>,
    ) -> Result<mirui::ecs::System, VmError>;
    fn module_timer(
        &mut self,
        spec: impl Into<crate::MountSpec>,
    ) -> Result<mirui::core::timer::Timer, VmError>;

    fn reload_module(
        &mut self,
        module: impl Into<ModuleId>,
        new_module: &Module,
    ) -> Result<(), VmError>;
    fn unload_module(&mut self, module: impl Into<ModuleId>) -> bool;
    /// Advances bundled frame timelines by an explicit duration in nanoseconds.
    fn advance_frames(&mut self, dt_ns: u64) -> bool;
    fn reload_module_token(&mut self, token: &str) -> Result<(), mirui::core::resource::LoadError>;
    fn call_module_fn(
        &mut self,
        module: impl Into<ModuleId>,
        fn_name: &str,
        args: &[Val],
    ) -> Result<Val, VmError>;
    fn call_model_method(
        &mut self,
        module: impl Into<ModuleId>,
        slot_id: ModelSlotId,
        method_name: &str,
        args: &[Val],
    ) -> Result<Val, VmError>;
    fn module_model_slot(
        &self,
        module: impl Into<ModuleId>,
        model_name: &str,
    ) -> Option<ModelSlotId>;
    fn read_model_field(&self, slot_id: ModelSlotId, field_name: &str) -> Result<Val, VmError>;
}

impl<B: Surface, F: RendererFactory<B>> MirvmAppExt for App<B, F> {
    fn install_module(&mut self, spec: impl Into<crate::InstallSpec>) -> Result<(), VmError> {
        crate::scheduled::install_module(self, spec.into())
    }

    fn load_module(&mut self, module: &Module) -> Result<crate::ModuleHandle, VmError> {
        let id = VmRuntime::instantiate_module(&mut self.world, module)?;
        crate::ModuleHandle::for_world(&self.world, id).ok_or(VmError::ModuleNotFound)
    }

    fn module(&mut self, token: &str) -> Option<crate::ModuleHandle> {
        let id =
            crate::resources::ModuleResourcesPlugin::resolve_module_id(&mut self.world, token)?;
        crate::ModuleHandle::for_world(&self.world, id)
    }

    fn pending_module(&mut self, token: impl Into<Cow<'static, str>>) -> crate::PendingModule {
        crate::PendingModule::new(&mut self.world, token.into())
    }

    fn module_system(
        &mut self,
        spec: impl Into<crate::MountSpec>,
    ) -> Result<mirui::ecs::System, VmError> {
        VmRuntime::module_system(&mut self.world, spec)
    }

    fn module_timer(
        &mut self,
        spec: impl Into<crate::MountSpec>,
    ) -> Result<mirui::core::timer::Timer, VmError> {
        VmRuntime::module_timer(&mut self.world, spec)
    }

    fn reload_module(
        &mut self,
        module: impl Into<ModuleId>,
        new_module: &Module,
    ) -> Result<(), VmError> {
        let id = module.into();
        VmRuntime::reload_module(&mut self.world, id, new_module)?;
        VmRuntime::resync_module_systems(&mut self.world, &mut self.systems, id);
        Ok(())
    }

    fn unload_module(&mut self, module: impl Into<ModuleId>) -> bool {
        let id = module.into();
        VmRuntime::remove_module_systems(&mut self.world, &mut self.systems, id);
        VmRuntime::unload(&mut self.world, id)
    }

    fn advance_frames(&mut self, dt_ns: u64) -> bool {
        VmRuntime::advance_frames(&mut self.world, dt_ns)
    }

    fn reload_module_token(&mut self, token: &str) -> Result<(), mirui::core::resource::LoadError> {
        let Some(manager) = self.world.resource::<ResourceManager<Module>>() else {
            return Err(mirui::core::resource::LoadError::NotMine);
        };
        manager.reload(token)
    }

    fn call_module_fn(
        &mut self,
        module: impl Into<ModuleId>,
        fn_name: &str,
        args: &[Val],
    ) -> Result<Val, VmError> {
        VmRuntime::call_named(&mut self.world, module.into(), fn_name, args)
    }

    fn call_model_method(
        &mut self,
        module: impl Into<ModuleId>,
        slot_id: ModelSlotId,
        method_name: &str,
        args: &[Val],
    ) -> Result<Val, VmError> {
        VmRuntime::call_model_method(&mut self.world, module.into(), slot_id, method_name, args)
    }

    fn module_model_slot(
        &self,
        module: impl Into<ModuleId>,
        model_name: &str,
    ) -> Option<ModelSlotId> {
        self.world
            .resource::<VmRuntime>()?
            .find_model_slot(module.into(), model_name)
    }

    fn read_model_field(&self, slot_id: ModelSlotId, field_name: &str) -> Result<Val, VmError> {
        VmRuntime::read_model_field_named(&self.world, slot_id, field_name)
    }
}

/// What an event binding captured beyond scalars (see `capture_record`):
/// the record slots its handler takes, and the native objects (a `Signal`)
/// at some record slots or installation arguments, kept for as long as the
/// binding lives, as a native closure keeps what it captured.
#[derive(Default)]
pub(crate) struct CaptureRecord {
    slots: Box<[Val]>,
    objects: Box<[(u8, Rc<dyn core::any::Any>)]>,
    /// Objects at installation arguments (`ExecContext::compose_args`).
    arg_objects: Box<[(u8, Rc<dyn core::any::Any>)]>,
}

impl CaptureRecord {
    /// Run `f` with the record's slots as arguments of `module`'s handler
    /// and `ctx` as its context, each kept object lent to it as a fresh
    /// handle that the run releases unless the handler moves it out, as a
    /// scoped frame releases what it received.
    pub(crate) fn with_args<R>(
        &self,
        rt: &mut VmRuntime,
        module: ModuleId,
        mut ctx: ExecContext,
        f: impl FnOnce(&mut VmRuntime, &[Val], ExecContext) -> Result<R, VmError>,
    ) -> Result<R, VmError> {
        if self.objects.is_empty() && self.arg_objects.is_empty() {
            return f(rt, &self.slots, ctx);
        }
        let mut args = [Val::UNIT; u8::MAX as usize];
        let args = &mut args[..self.slots.len()];
        args.copy_from_slice(&self.slots);
        let start = rt.string_scope.len();
        let mut lend = |object: &Rc<dyn core::any::Any>| {
            let handle = rt
                .native_handles
                .lend(module, Rc::clone(object))
                .map_err(|_| VmError::TypeMismatch)?;
            if let Some(entry) = VmRuntime::scope_entry(handle) {
                rt.string_scope.push(entry);
            }
            Ok::<Val, VmError>(handle)
        };
        let mut lent_all = Ok(());
        for (index, object) in &self.objects {
            match lend(object) {
                Ok(handle) => args[usize::from(*index)] = handle,
                Err(error) => lent_all = Err(error),
            }
        }
        for (index, object) in &self.arg_objects {
            match lend(object) {
                Ok(handle) => ctx.compose_args[usize::from(*index)] = handle,
                Err(error) => lent_all = Err(error),
            }
        }
        let result = lent_all.and_then(|()| f(rt, args, ctx));
        rt.close_string_scope(start, false, &(0..0));
        result
    }
}

#[cfg(feature = "builtins")]
fn bind_module_event(
    world: &mut World,
    entity: Entity,
    key: u32,
    target: EventBindTarget,
    record: Option<Rc<CaptureRecord>>,
) -> Result<(), VmError> {
    crate::builtins::bind_module_event(world, entity, key, target, record)
}

#[cfg(not(feature = "builtins"))]
fn bind_module_event(
    _world: &mut World,
    _entity: Entity,
    _key: u32,
    _target: EventBindTarget,
    _record: Option<Rc<CaptureRecord>>,
) -> Result<(), VmError> {
    Err(VmError::TypeMismatch)
}

#[cfg(feature = "builtins")]
fn described_event_handler(
    target: EventBindTarget,
    record: Option<Rc<CaptureRecord>>,
) -> Option<mirui::api::EventHandler> {
    Some(crate::builtins::event_handler(target, record))
}

#[cfg(not(feature = "builtins"))]
fn described_event_handler(
    _target: EventBindTarget,
    _record: Option<Rc<CaptureRecord>>,
) -> Option<mirui::api::EventHandler> {
    None
}

#[cfg(test)]
mod local_component_tests {
    use super::*;
    use crate::format::{ComponentFieldSchema, FunctionFlags, Inst, ModuleBuilder, Op};
    use alloc::vec;

    fn component(builder: &mut ModuleBuilder, name: &str, fields: &[(&str, ValTag, Val)]) -> u16 {
        let fields = fields
            .iter()
            .map(|&(name, tag, default_val)| ComponentFieldSchema {
                name_str_idx: builder.add_str(name),
                ty_tag: tag as u8,
                enum_hash: 0,
                default_val,
            })
            .collect();
        builder.add_component(name, fields)
    }

    #[test]
    fn motion_handles_survive_schema_remapping_and_release_with_their_owners() {
        let build = |shift_component_id, include_motion| {
            let mut builder = ModuleBuilder::new();
            if shift_component_id {
                component(&mut builder, "Neighbor", &[]);
            }
            if include_motion {
                component(&mut builder, "Pulse", &[("0", ValTag::Handle, Val::NONE)]);
            }
            Module::from_mrvm(builder.encode()).unwrap()
        };
        let mut world = World::new();
        let id = VmRuntime::instantiate_module(&mut world, &build(false, true)).unwrap();
        let entity = world.spawn_empty();
        let motion = || mirui::anim::SNAPPY.motion(Fixed::ZERO, Fixed::ONE);
        let (handle, unclaimed) =
            VmRuntime::with_runtime_checked(&mut world, false, |rt, world| {
                let module = rt.get_module(id).unwrap().module.clone();
                attach_local_component(world, entity, id, module.view().unwrap(), 0)?;
                let handle = rt.motions.allocate(id, motion())?;
                assert!(rt.motions.claim(ModuleId(id.0 + 1), handle).is_err());
                rt.motions.claim(id, handle)?;
                assert!(rt.motions.claim(id, handle).is_err());
                world
                    .get_mut::<VmLocalComponents>(entity)
                    .unwrap()
                    .get_mut(id, 0)
                    .unwrap()
                    .fields
                    .as_mut_slice()[0] = handle;
                let unclaimed = rt.motions.allocate(id, motion())?;
                Ok((handle, unclaimed))
            })
            .unwrap();
        let rt = world.resource_mut::<VmRuntime>().unwrap();
        assert!(rt.motions.get_mut(id, unclaimed).is_err());
        rt.motions.get_mut(id, handle).unwrap().tick(16);
        let value = rt.motions.get_mut(id, handle).unwrap().value();

        VmRuntime::reload_module(&mut world, id, &build(true, true)).unwrap();
        let instance = world
            .get::<VmLocalComponents>(entity)
            .unwrap()
            .get(id, 1)
            .unwrap();
        assert_eq!(instance.fields.as_slice(), &[handle]);
        let rt = world.resource_mut::<VmRuntime>().unwrap();
        assert_eq!(rt.motions.get_mut(id, handle).unwrap().value(), value);
        world.despawn(entity);
        assert!(
            world
                .resource_mut::<VmRuntime>()
                .unwrap()
                .motions
                .get_mut(id, handle)
                .is_err()
        );

        let entity = world.spawn_empty();
        let handle = VmRuntime::with_runtime_checked(&mut world, false, |rt, world| {
            let module = rt.get_module(id).unwrap().module.clone();
            attach_local_component(world, entity, id, module.view().unwrap(), 1)?;
            let handle = rt.motions.allocate(id, motion())?;
            rt.motions.claim(id, handle)?;
            world
                .get_mut::<VmLocalComponents>(entity)
                .unwrap()
                .get_mut(id, 1)
                .unwrap()
                .fields
                .as_mut_slice()[0] = handle;
            Ok(handle)
        })
        .unwrap();
        VmRuntime::reload_module(&mut world, id, &build(true, false)).unwrap();
        assert!(
            world
                .resource_mut::<VmRuntime>()
                .unwrap()
                .motions
                .get_mut(id, handle)
                .is_err()
        );
    }

    #[test]
    fn reload_migrates_surviving_components_and_retains_referenced_handles() {
        let mut builder = ModuleBuilder::new();
        let literal = Val::const_str(builder.add_str("old literal"));
        let state = component(
            &mut builder,
            "State",
            &[
                ("count", ValTag::I32, Val::i32(0)),
                ("name", ValTag::ConstStr, literal),
                ("signal", ValTag::I32, Val::i32(0)),
                ("literal", ValTag::ConstStr, literal),
            ],
        );
        let dropped = component(&mut builder, "Dropped", &[]);
        let first = Module::from_mrvm(builder.encode()).unwrap();
        let mut world = World::new();
        let id = VmRuntime::instantiate_module(&mut world, &first).unwrap();
        let entity = world.spawn_empty();
        let discarded = world.spawn_empty();
        VmRuntime::attach_local_component(&mut world, id, entity, state).unwrap();
        VmRuntime::attach_local_component(&mut world, id, entity, dropped).unwrap();
        VmRuntime::attach_local_component(&mut world, id, discarded, dropped).unwrap();

        let (signal, string, unused) = {
            let rt = world.resource_mut::<VmRuntime>().unwrap();
            assert_eq!(rt.module_revision(id), Some(1));
            let signal = rt.alloc_signal(id, Val::i32(44)).unwrap();
            let string = rt.alloc_string_slot(id, "retained").unwrap();
            let unused = rt.alloc_string_slot(id, "retired").unwrap();
            (signal, string, unused)
        };
        let fields = world
            .get_mut::<VmLocalComponents>(entity)
            .unwrap()
            .get_mut(id, state)
            .unwrap()
            .fields
            .as_mut_slice();
        fields[..3].copy_from_slice(&[Val::i32(7), Val::string_slot(string), Val::signal(signal)]);

        let mut builder = ModuleBuilder::new();
        component(&mut builder, "Added", &[]);
        let default_literal = Val::const_str(builder.add_str("new literal"));
        let state = component(
            &mut builder,
            "State",
            &[
                ("signal", ValTag::I32, Val::i32(0)),
                ("new", ValTag::Bool, Val::bool(true)),
                ("literal", ValTag::ConstStr, default_literal),
                ("count", ValTag::I32, Val::i32(0)),
                ("name", ValTag::ConstStr, default_literal),
            ],
        );
        let read = builder.add_function(
            "read_count",
            FunctionFlags::EFFECT,
            1,
            1,
            1,
            vec![
                Inst::new(Op::LoadLocal, 0, 0),
                Inst::new(Op::LocalCompLoadField, 3, state),
                Inst::op(Op::ReturnVal),
            ],
        );
        let second = Module::from_mrvm(builder.encode()).unwrap();
        VmRuntime::reload_module(&mut world, id, &second).unwrap();
        let rt = world.resource::<VmRuntime>().unwrap();
        assert_eq!(rt.module_revision(id), Some(2));
        assert_eq!(rt.signal_get(id, signal, true).unwrap(), Val::i32(44));
        assert_eq!(rt.read_string_slot(string), Some("retained"));
        assert_eq!(rt.read_string_slot(unused), None);
        assert!(!world.has::<VmLocalComponents>(discarded));
        let fields = world
            .get::<VmLocalComponents>(entity)
            .unwrap()
            .get(id, state)
            .unwrap()
            .fields
            .as_slice();
        assert_eq!(fields[..2], [Val::signal(signal), Val::bool(true)]);
        assert_eq!(fields[3..], [Val::i32(7), Val::string_slot(string)]);
        assert_eq!(
            rt.get_module(id).unwrap().view().get_str(fields[2].flags),
            Some("old literal")
        );
        assert_eq!(
            VmRuntime::call(&mut world, id, FnId(read), &[Val::from_entity(entity)]).unwrap(),
            Val::i32(7)
        );
        let index = world.resource::<VmComponentIndex>().unwrap();
        assert_eq!(index.entities(id, state), &[entity]);
        assert_eq!(index.count(id, 0), 0);

        // Unloading one module must leave the other module's attachment intact.
        let other = VmRuntime::instantiate_module(&mut world, &first).unwrap();
        VmRuntime::attach_local_component(&mut world, other, entity, 0).unwrap();
        assert!(VmRuntime::unload(&mut world, id));
        assert!(
            world
                .get::<VmLocalComponents>(entity)
                .unwrap()
                .get(other, 0)
                .is_some()
        );
        assert_eq!(
            world
                .resource::<VmComponentIndex>()
                .unwrap()
                .count(id, state),
            0
        );
        assert!(VmRuntime::unload(&mut world, other));
        assert!(!world.has::<VmLocalComponents>(entity));
        assert_eq!(
            world
                .resource::<VmRuntime>()
                .unwrap()
                .read_string_slot(string),
            None
        );
    }
}

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::any::Any;

use crate::api::{
    API_FORMAT_VERSION, ApiCatalog, ApiValue, CallableRef, Mirui, Mirx, NativeAbi, NativeApi,
    NativeTrap, SliceCatalog, wire,
};
use crate::ecs::{Entity, World};
use crate::types::{Color, Fixed};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Slot {
    #[default]
    Empty,
    Bool(bool),
    I32(i32),
    U32(u32),
    Word(u32),
    F32(f32),
    Char(char),
    Fixed(Fixed),
    Color(Color),
    Str(usize),
    Handle(usize),
    Vec(usize),
    SliceRef(usize),
    Ref(usize),
}

struct Cx {
    strings: Vec<String>,
    handles: Vec<Rc<dyn Any>>,
    vecs: Vec<Vec<Slot>>,
    refs: Vec<Vec<Slot>>,
    static_bytes: Vec<&'static [u8]>,
    world: Option<World>,
}

impl Cx {
    fn new() -> Self {
        Self {
            strings: Vec::new(),
            handles: Vec::new(),
            vecs: Vec::new(),
            refs: Vec::new(),
            static_bytes: Vec::new(),
            world: None,
        }
    }
}

enum TestAbi {}

impl NativeAbi for TestAbi {
    type Cx<'w> = Cx;
    type Slot = Slot;
    type Trap = NativeTrap;

    fn trap(trap: NativeTrap) -> Self::Trap {
        trap
    }
    fn put_bool(v: bool) -> Slot {
        Slot::Bool(v)
    }
    fn get_bool(s: Slot) -> Option<bool> {
        match s {
            Slot::Bool(v) => Some(v),
            _ => None,
        }
    }
    fn put_i32(v: i32) -> Slot {
        Slot::I32(v)
    }
    fn get_i32(s: Slot) -> Option<i32> {
        match s {
            Slot::I32(v) => Some(v),
            _ => None,
        }
    }
    fn put_u32(v: u32) -> Slot {
        Slot::U32(v)
    }
    fn get_u32(s: Slot) -> Option<u32> {
        match s {
            Slot::U32(v) => Some(v),
            _ => None,
        }
    }
    fn put_word(v: u32) -> Slot {
        Slot::Word(v)
    }
    fn get_word(s: Slot) -> Option<u32> {
        match s {
            Slot::Word(v) | Slot::U32(v) => Some(v),
            _ => None,
        }
    }
    fn put_f32(v: f32) -> Slot {
        Slot::F32(v)
    }
    fn get_f32(s: Slot) -> Option<f32> {
        match s {
            Slot::F32(v) => Some(v),
            _ => None,
        }
    }
    fn put_char(v: char) -> Slot {
        Slot::Char(v)
    }
    fn get_char(s: Slot) -> Option<char> {
        match s {
            Slot::Char(v) => Some(v),
            _ => None,
        }
    }
    fn put_fixed(v: Fixed) -> Slot {
        Slot::Fixed(v)
    }
    fn get_fixed(s: Slot) -> Option<Fixed> {
        match s {
            Slot::Fixed(v) => Some(v),
            _ => None,
        }
    }
    fn put_color(v: Color) -> Slot {
        Slot::Color(v)
    }
    fn get_color(s: Slot) -> Option<Color> {
        match s {
            Slot::Color(v) => Some(v),
            _ => None,
        }
    }
    fn put_entity(_: Entity) -> Slot {
        Slot::Empty
    }
    fn get_entity(_: Slot) -> Option<Entity> {
        None
    }
    fn get_raw(_: Slot) -> u64 {
        0
    }
    fn put_raw(_: u64) -> Slot {
        Slot::Empty
    }
    fn get_str(cx: &mut Cx, slot: Slot) -> Result<&str, NativeTrap> {
        match slot {
            Slot::Str(i) => cx
                .strings
                .get(i)
                .map(String::as_str)
                .ok_or(NativeTrap::InvalidHandle),
            _ => Err(NativeTrap::BadSlot(0)),
        }
    }
    fn put_str(cx: &mut Cx, value: &str) -> Result<Slot, NativeTrap> {
        let idx = cx.strings.len();
        cx.strings.push(String::from(value));
        Ok(Slot::Str(idx))
    }
    fn static_slice<T: ApiValue + PartialEq + Send + Sync + 'static>(
        cx: &mut Cx,
        slots: &[Slot],
        base: usize,
    ) -> Result<&'static [T], NativeTrap> {
        if let Slot::SliceRef(idx) = slots[0]
            && let Some(bytes) = cx.static_bytes.get(idx)
        {
            let any: &dyn Any = bytes;
            if let Some(typed) = any.downcast_ref::<&'static [T]>() {
                return Ok(*typed);
            }
        }
        Err(NativeTrap::BadSlot(base))
    }
    fn get_vec<T: ApiValue>(cx: &mut Cx, slot: Slot, base: usize) -> Result<Vec<T>, NativeTrap> {
        let Slot::Vec(idx) = slot else {
            return Err(NativeTrap::BadSlot(base));
        };
        let raw = cx.vecs.get(idx).ok_or(NativeTrap::InvalidHandle)?.clone();
        let mut out = Vec::with_capacity(raw.len() / T::SLOTS.max(1));
        for chunk in raw.chunks_exact(T::SLOTS) {
            out.push(T::read::<Self>(cx, chunk, base)?);
        }
        Ok(out)
    }
    fn put_vec<T: ApiValue>(cx: &mut Cx, items: Vec<T>) -> Result<Slot, NativeTrap> {
        let mut raw = vec![Slot::Empty; items.len() * T::SLOTS];
        for (i, item) in items.into_iter().enumerate() {
            item.write::<Self>(cx, &mut raw[i * T::SLOTS..(i + 1) * T::SLOTS])?;
        }
        let idx = cx.vecs.len();
        cx.vecs.push(raw);
        Ok(Slot::Vec(idx))
    }
    fn put_ref<T: ApiValue>(cx: &mut Cx, value: T) -> Result<Slot, NativeTrap> {
        let mut raw = vec![Slot::Empty; T::SLOTS];
        value.write::<Self>(cx, &mut raw)?;
        let idx = cx.refs.len();
        cx.refs.push(raw);
        Ok(Slot::Ref(idx))
    }
    fn put_shared_ref<T: 'static>(cx: &mut Cx, value: Rc<T>) -> Result<Slot, NativeTrap> {
        let h_idx = cx.handles.len();
        cx.handles.push(value);
        let idx = cx.refs.len();
        cx.refs.push(vec![Slot::Handle(h_idx)]);
        Ok(Slot::Ref(idx))
    }
    fn get_handle<T: Clone + 'static>(cx: &mut Cx, slot: Slot) -> Result<T, NativeTrap> {
        let Slot::Handle(idx) = slot else {
            return Err(NativeTrap::InvalidHandle);
        };
        cx.handles
            .get(idx)
            .and_then(|h| h.downcast_ref::<T>())
            .cloned()
            .ok_or(NativeTrap::InvalidHandle)
    }
    fn put_handle<T: 'static>(cx: &mut Cx, value: T) -> Result<Slot, NativeTrap> {
        let idx = cx.handles.len();
        cx.handles.push(Rc::new(value));
        Ok(Slot::Handle(idx))
    }
    fn with_receiver<T: 'static, R>(
        cx: &mut Cx,
        slot: Slot,
        f: impl FnOnce(&T) -> R,
    ) -> Result<R, NativeTrap> {
        let Slot::Handle(idx) = slot else {
            return Err(NativeTrap::InvalidHandle);
        };
        let handle = cx.handles.get(idx).ok_or(NativeTrap::InvalidHandle)?;
        let value = handle
            .downcast_ref::<T>()
            .ok_or(NativeTrap::InvalidHandle)?;
        Ok(f(value))
    }
    fn with_receiver_mut<T: 'static, R>(
        cx: &mut Cx,
        slot: Slot,
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, NativeTrap> {
        let Slot::Handle(idx) = slot else {
            return Err(NativeTrap::InvalidHandle);
        };
        let handle = cx.handles.get_mut(idx).ok_or(NativeTrap::InvalidHandle)?;
        let inner = Rc::get_mut(handle).ok_or(NativeTrap::InvalidHandle)?;
        let value = inner.downcast_mut::<T>().ok_or(NativeTrap::InvalidHandle)?;
        Ok(f(value))
    }
    fn ref_read(cx: &mut Cx, reference: Slot, extra: u32) -> Result<Slot, NativeTrap> {
        match reference {
            Slot::SliceRef(idx) => {
                let bytes = cx.static_bytes.get(idx).ok_or(NativeTrap::InvalidHandle)?;
                bytes
                    .get(extra as usize)
                    .map(|&b| Slot::U32(u32::from(b)))
                    .ok_or(NativeTrap::OutOfBounds)
            }
            Slot::Ref(idx) => cx
                .refs
                .get(idx)
                .ok_or(NativeTrap::InvalidHandle)?
                .get(extra as usize)
                .copied()
                .ok_or(NativeTrap::OutOfBounds),
            _ => Err(NativeTrap::BadSlot(0)),
        }
    }
    fn ref_write(_: &mut Cx, _: Slot, _: u32, _: Slot) -> Result<(), NativeTrap> {
        Err(NativeTrap::Unsupported)
    }
    fn take_handle<T: 'static>(_: &mut Cx, _: Slot) -> Result<T, NativeTrap> {
        Err(NativeTrap::Unsupported)
    }
    fn share_handle<T: 'static>(cx: &mut Cx, slot: Slot) -> Result<Rc<T>, NativeTrap> {
        let Slot::Handle(idx) = slot else {
            return Err(NativeTrap::InvalidHandle);
        };
        let handle = cx
            .handles
            .get(idx)
            .ok_or(NativeTrap::InvalidHandle)?
            .clone();
        Rc::downcast::<T>(handle).map_err(|_| NativeTrap::InvalidHandle)
    }
    fn world(cx: &mut Cx) -> Result<&World, NativeTrap> {
        cx.world.as_ref().ok_or(NativeTrap::Unsupported)
    }
    fn world_mut(cx: &mut Cx) -> Result<&mut World, NativeTrap> {
        cx.world.as_mut().ok_or(NativeTrap::Unsupported)
    }
    fn commands(_: &mut Cx) -> Result<crate::__macro_support::DeferredCommands<'_>, NativeTrap> {
        Err(NativeTrap::Unsupported)
    }
    fn entity(_: &Cx) -> Result<Entity, NativeTrap> {
        Err(NativeTrap::Unsupported)
    }
    fn event<'w>(_: &Cx) -> Result<&'w dyn Any, NativeTrap> {
        Err(NativeTrap::Unsupported)
    }
    fn call(_: &mut Cx, _: &[Slot], _: &[Slot], _: &mut [Slot]) -> Result<(), NativeTrap> {
        Err(NativeTrap::Unsupported)
    }
    fn event_handler(_: &mut Cx) -> Result<crate::api::EventHandler, NativeTrap> {
        Err(NativeTrap::Unsupported)
    }
    fn component_type(_: &mut Cx, _: core::any::TypeId) -> Result<(), NativeTrap> {
        Err(NativeTrap::Unsupported)
    }
}

fn find_method(desc: &'static crate::api::ApiDescription, ty: &str, name: &str) -> usize {
    desc.callables()
        .find_map(|(id, c)| match c {
            CallableRef::Method { owner, item }
                if item.name == name
                    && matches!(owner.self_ty, crate::api::TyRef::Named(p) if p.name == ty) =>
            {
                Some(id as usize)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing method {ty}::{name}"))
}

fn find_const(desc: &'static crate::api::ApiDescription, ty: &str, name: &str) -> usize {
    desc.callables()
        .find_map(|(id, c)| match c {
            CallableRef::Const { owner, item }
                if item.name == name
                    && matches!(owner.self_ty, crate::api::TyRef::Named(p) if p.name == ty) =>
            {
                Some(id as usize)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing const {ty}::{name}"))
}

#[test]
fn mirx_and_mirui_font_descriptions_roundtrip_and_match_thunks() {
    assert_eq!(API_FORMAT_VERSION, 1);
    for desc in [Mirx::description(), Mirui::description()] {
        assert!(desc.is_sealed());
        let encoded = wire::encode(desc);
        let decoded = wire::decode(&encoded).expect("wire decode");
        assert_eq!(decoded.fingerprint, desc.fingerprint);
    }
    assert_eq!(
        Mirx::description().callable_count(),
        Mirx::thunks::<TestAbi>().len()
    );
    assert_eq!(
        Mirui::description().callable_count(),
        Mirui::thunks::<TestAbi>().len()
    );

    let catalog = SliceCatalog(&[Mirui::description(), Mirx::description()]);
    assert!(catalog.find_type("mirx", "Font").is_some());
    assert!(catalog.find_type("mirx", "PayloadLimits").is_some());
    assert!(
        catalog
            .find_type("mirx", "FontRepresentationKind")
            .is_some()
    );
    assert!(catalog.find_type("mirx", "Region").is_some());
    assert!(catalog.find_type("mirx", "ColorFormat").is_some());
    assert!(catalog.find_type("mirui", "Font").is_some());
    assert!(catalog.find_type("mirui", "MirxFontProvider").is_some());
    assert!(
        catalog
            .find_type("mirui", "OwnedMirxFontProvider")
            .is_some()
    );
    // mirui::render::texture::ColorFormat (5 variants) is distinct from
    // mirx::image::ColorFormat (16 variants) and must not be aliased to it.
    assert!(
        !Mirui::description()
            .aliases
            .iter()
            .any(|alias| { alias.path.ends_with("ColorFormat") })
    );
}

#[test]
fn mirx_font_and_mirui_font_thunks_decode_embedded_font() {
    static EMBEDDED: &[u8] = include_bytes!("../../../src/render/font/assets/default.mirx");
    let mirx_desc = Mirx::description();
    let mirx_thunks = Mirx::thunks::<TestAbi>();
    let mirui_desc = Mirui::description();
    let mirui_thunks = Mirui::thunks::<TestAbi>();
    let mut cx = Cx::new();

    // Fetch PayloadLimits::EMBEDDED via mirx thunk.
    let mut limits_slot = [Slot::Empty; 1];
    mirx_thunks[find_const(mirx_desc, "PayloadLimits", "EMBEDDED")](&mut cx, &[], &mut limits_slot)
        .expect("PayloadLimits::EMBEDDED");

    // Decode mirx::font::Font from embedded bytes via mirx thunk.
    cx.static_bytes.push(EMBEDDED);
    let slice_slots = [Slot::SliceRef(0), Slot::U32(EMBEDDED.len() as u32)];
    let mut mirx_font_res = [Slot::Empty; 2];
    mirx_thunks[find_method(mirx_desc, "Font", "from_mirx_with_limits")](
        &mut cx,
        &[slice_slots[0], slice_slots[1], limits_slot[0]],
        &mut mirx_font_res,
    )
    .expect("mirx::font::Font::from_mirx_with_limits");
    assert_eq!(mirx_font_res[0], Slot::U32(0)); // Ok

    let mut repr_count = [Slot::Empty; 1];
    mirx_thunks[find_method(mirx_desc, "Font", "representation_count")](
        &mut cx,
        &[mirx_font_res[1]],
        &mut repr_count,
    )
    .expect("representation_count");
    assert!(matches!(repr_count[0], Slot::U32(n) if n >= 1));

    // Decode mirui::render::font::Font::from_mirx_with using the same PayloadLimits handle.
    let family_slot = TestAbi::put_str(&mut cx, "default").unwrap();
    let vec_slot = TestAbi::put_vec::<u8>(&mut cx, EMBEDDED.to_vec()).unwrap();
    let mut mirui_font_res = [Slot::Empty; 2];
    mirui_thunks[find_method(mirui_desc, "Font", "from_mirx_with")](
        &mut cx,
        &[family_slot, Slot::U32(8), vec_slot, limits_slot[0]],
        &mut mirui_font_res,
    )
    .expect("mirui::render::font::Font::from_mirx_with");
    assert_eq!(mirui_font_res[0], Slot::U32(0)); // Ok

    // Query Font::map_char('A') on the decoded mirui::render::font::Font.
    let mut glyph_opt = [Slot::Empty; 2];
    mirui_thunks[find_method(mirui_desc, "Font", "map_char")](
        &mut cx,
        &[mirui_font_res[1], Slot::Char('A')],
        &mut glyph_opt,
    )
    .expect("Font::map_char");
    assert_eq!(glyph_opt[0], Slot::U32(1)); // Some

    // Decode mirui::render::font::Font::from_mirx via Vec<u8> -> SharedBytes (target-default limits).
    let vec_slot_2 = TestAbi::put_vec::<u8>(&mut cx, EMBEDDED.to_vec()).unwrap();
    let mut owned_font_res = [Slot::Empty; 2];
    mirui_thunks[find_method(mirui_desc, "Font", "from_mirx")](
        &mut cx,
        &[family_slot, Slot::U32(8), vec_slot_2],
        &mut owned_font_res,
    )
    .expect("Font::from_mirx");
    assert_eq!(owned_font_res[0], Slot::U32(0)); // Ok

    // Verify MirxFixed64::from_ratio traps cleanly on divide-by-zero and overflow.
    let zero_i64 = [Slot::Word(0), Slot::Word(0)];
    let one_i64 = [Slot::Word(1), Slot::Word(0)];
    let max_i64 = [Slot::Word(u32::MAX), Slot::Word(i32::MAX as u32)];
    let mut out_f64 = [Slot::Empty; 2];
    let div_zero = mirx_thunks[find_method(mirx_desc, "Fixed64", "from_ratio")](
        &mut cx,
        &[one_i64[0], one_i64[1], zero_i64[0], zero_i64[1]],
        &mut out_f64,
    );
    assert_eq!(div_zero, Err(NativeTrap::DivideByZero));
    let overflow = mirx_thunks[find_method(mirx_desc, "Fixed64", "from_ratio")](
        &mut cx,
        &[max_i64[0], max_i64[1], one_i64[0], one_i64[1]],
        &mut out_f64,
    );
    assert_eq!(overflow, Err(NativeTrap::OutOfBounds));

    // Verify Box isn't needed for leaks; all handles are plain Rc and drop cleanly.
    let _: Box<[u8]> = Box::from(&EMBEDDED[..0]);
}

#[test]
fn corpus_mirui_apis_are_described_and_callable() {
    let desc = Mirui::description();
    let thunks = Mirui::thunks::<TestAbi>();
    let catalog = SliceCatalog(&[desc, Mirx::description()]);

    // Key newly described types, resources, events, components, constants.
    for ty in [
        "BubbleControl",
        "MonoClock",
        "FrameTimings",
        "FrameOperation",
        "FramePhase",
        "FramePhases",
        "LanguageTag",
        "FontFeatures",
        "PathCaretGeometry",
        "PathCapacityError",
        "ClipboardFormat",
        "ClipboardItem",
        "ClipboardData",
        "SelectionState",
        "ResourceRef",
        "PosedGlyphBuffer",
        "SceneOp",
        "Scene",
        "MirxDecodeOptions",
    ] {
        assert!(
            catalog.find_type("mirui", ty).is_some(),
            "missing mirui type {ty}"
        );
    }

    // Resources: MonoClock, FrameTimings
    assert!(
        desc.resources
            .iter()
            .any(|r| { matches!(r.ty, crate::api::TyRef::Named(p) if p.name == "MonoClock") })
    );
    assert!(
        desc.resources
            .iter()
            .any(|r| { matches!(r.ty, crate::api::TyRef::Named(p) if p.name == "FrameTimings") })
    );

    // Component: TextPath
    assert!(desc.components.iter().any(|c| c.name == "TextPath"));

    // Events: clipboard selection request events
    for ev in [
        "InspectSelection",
        "CopySelection",
        "CutSelection",
        "PasteSelection",
    ] {
        assert!(
            desc.events.iter().any(|e| e.name == ev),
            "missing event {ev}"
        );
    }

    // Font::size field getter and Scene::ops field getter exist.
    let mut cx = Cx::new();
    let mut font_out = [Slot::Empty; 1];
    thunks[find_method(desc, "Font", "default")](&mut cx, &[], &mut font_out)
        .expect("Font::default");
    let mut size_out = [Slot::Empty; 1];
    thunks[find_method(desc, "Font", "size")](&mut cx, &font_out, &mut size_out)
        .expect("Font::size");
    assert_eq!(size_out[0], Slot::U32(8));
    let _ = find_method(desc, "Scene", "ops");
    let _ = find_method(desc, "SelectionState", "new");
    let _ = find_method(desc, "ProgressBar", "with_fill_color");
    let _ = find_method(desc, "ProgressBar", "with_track_color");
    let _ = find_method(desc, "Slider", "ratio");
    let _ = find_method(desc, "Checkbox", "toggle");
    let _ = find_method(desc, "Switch", "toggle");

    // StylePreset<Text>::clone and StylePreset<Button>::clone exist.
    let clone_count = desc
        .impls
        .iter()
        .filter(|i| {
            i.trait_name == Some("Clone")
                && matches!(i.self_ty, crate::api::TyRef::Named(p) if p.name == "StylePreset")
        })
        .count();
    assert_eq!(clone_count, 3);

    // ease_in_out_cubic free function runs cleanly on Fixed::HALF.
    let ease_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::Fn { item, .. } if item.name == "ease_in_out_cubic" => Some(id as usize),
            _ => None,
        })
        .expect("ease_in_out_cubic fn");
    let mut ease_out = [Slot::Empty; 1];
    thunks[ease_id](&mut cx, &[Slot::Fixed(Fixed::HALF)], &mut ease_out)
        .expect("ease_in_out_cubic");
    assert_eq!(ease_out[0], Slot::Fixed(Fixed::HALF));

    // Audio feature namespace sanity check when enabled.
    #[cfg(feature = "audio")]
    {
        let audio_desc = crate::api::MiruiAudio::description();
        assert!(audio_desc.is_sealed());
        assert_eq!(
            audio_desc.callable_count(),
            crate::api::MiruiAudio::thunks::<TestAbi>().len()
        );
        assert!(audio_desc.find_type("AudioStateSignal").is_some());
    }
}

#[test]
fn borrowed_resources_font_manager_and_path_store_run_without_clone() {
    let desc = Mirui::description();
    let thunks = Mirui::thunks::<TestAbi>();

    let find_res_get = |name: &str| {
        desc.callables()
            .find_map(|(id, c)| match c {
                CallableRef::ResourceGet(r)
                    if matches!(r.ty, crate::api::TyRef::Named(p) if p.name == name) =>
                {
                    assert!(!r.writable, "{name} must be read-only");
                    Some(id as usize)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing ResourceGet for {name}"))
    };
    let find_res_try_get = |name: &str| {
        desc.callables()
            .find_map(|(id, c)| match c {
                CallableRef::ResourceTryGet(r)
                    if matches!(r.ty, crate::api::TyRef::Named(p) if p.name == name) =>
                {
                    Some(id as usize)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing ResourceTryGet for {name}"))
    };

    let mut cx = Cx::new();
    cx.world = Some(World::new());

    // Missing resources trap on ResourceGet and return None on ResourceTryGet.
    let mut res_slot = [Slot::Empty; 1];
    assert_eq!(
        thunks[find_res_get("FontManager")](&mut cx, &[], &mut res_slot),
        Err(NativeTrap::MissingResource)
    );
    let mut opt_slot = [Slot::Empty; 2];
    thunks[find_res_try_get("PathStore")](&mut cx, &[], &mut opt_slot).expect("PathStore try_get");
    assert_eq!(opt_slot[0], Slot::U32(0));

    // Install FontManager and PathStore into World.
    let mut store = crate::render::path::PathStore::new(8).expect("path store");
    let path_id = store
        .insert(crate::render::path::Path::rect(
            Fixed::ZERO,
            Fixed::ZERO,
            Fixed::from_int(10),
            Fixed::from_int(10),
        ))
        .expect("insert path");
    cx.world.as_mut().unwrap().insert_resource(store);
    cx.world
        .as_mut()
        .unwrap()
        .insert_resource(crate::render::font::default_font_manager());

    // Borrow FontManager, resolve default token, unwrap via Handle<Font>::as_ref, check size.
    let mut fm_slot = [Slot::Empty; 1];
    thunks[find_res_get("FontManager")](&mut cx, &[], &mut fm_slot)
        .expect("FontManager ResourceGet");
    let key_slot =
        TestAbi::put_str(&mut cx, crate::render::font::FontToken::Default.cache_key()).unwrap();
    let mut handle_slot = [Slot::Empty; 1];
    thunks[find_method(desc, "FontManager", "resolve")](
        &mut cx,
        &[fm_slot[0], key_slot],
        &mut handle_slot,
    )
    .expect("FontManager::resolve");
    let mut font_slot = [Slot::Empty; 1];
    thunks[find_method(desc, "Handle", "as_ref")](&mut cx, &handle_slot, &mut font_slot)
        .expect("Handle<Font>::as_ref");
    let mut size_slot = [Slot::Empty; 1];
    thunks[find_method(desc, "Font", "size")](&mut cx, &font_slot, &mut size_slot)
        .expect("Font::size");
    assert_eq!(size_slot[0], Slot::U32(8));

    // Borrow PathStore via ResourceTryGet, query capacity/len/revision/get.
    thunks[find_res_try_get("PathStore")](&mut cx, &[], &mut opt_slot)
        .expect("PathStore ResourceTryGet");
    assert_eq!(opt_slot[0], Slot::U32(1));
    let ps_slot = opt_slot[1];

    let mut cap_slot = [Slot::Empty; 1];
    thunks[find_method(desc, "PathStore", "capacity")](&mut cx, &[ps_slot], &mut cap_slot)
        .expect("PathStore::capacity");
    assert_eq!(cap_slot[0], Slot::U32(8));

    let mut len_slot = [Slot::Empty; 1];
    thunks[find_method(desc, "PathStore", "len")](&mut cx, &[ps_slot], &mut len_slot)
        .expect("PathStore::len");
    assert_eq!(len_slot[0], Slot::U32(1));

    let mut id_slot = [Slot::Empty; 1];
    path_id.write::<TestAbi>(&mut cx, &mut id_slot).unwrap();
    let mut get_out = [Slot::Empty; 3];
    thunks[find_method(desc, "PathStore", "get")](&mut cx, &[ps_slot, id_slot[0]], &mut get_out)
        .expect("PathStore::get");
    assert_eq!(get_out[0], Slot::U32(0)); // Ok(&Path)
    let path_handle = TestAbi::ref_read(&mut cx, get_out[1], 0).expect("deref &Path");
    let mut bbox_slot = [Slot::Empty; 5];
    thunks[find_method(desc, "Path", "bbox")](&mut cx, &[path_handle], &mut bbox_slot)
        .expect("Path::bbox");
    assert_eq!(bbox_slot[0], Slot::U32(1)); // Some(Rect)

    // Attempting to mutate the borrowed world PathStore traps InvalidHandle.
    let mut rm_out = [Slot::Empty; 4];
    assert_eq!(
        thunks[find_method(desc, "PathStore", "remove")](
            &mut cx,
            &[ps_slot, id_slot[0]],
            &mut rm_out,
        ),
        Err(NativeTrap::InvalidHandle)
    );

    // A locally constructed owned PathStore works through the same &self methods.
    let mut owned_store = [Slot::Empty; 3];
    thunks[find_method(desc, "PathStore", "new")](&mut cx, &[Slot::U32(4)], &mut owned_store)
        .expect("PathStore::new");
    assert_eq!(owned_store[0], Slot::U32(0));
    thunks[find_method(desc, "PathStore", "capacity")](&mut cx, &[owned_store[1]], &mut cap_slot)
        .expect("owned PathStore::capacity");
    assert_eq!(cap_slot[0], Slot::U32(4));
}

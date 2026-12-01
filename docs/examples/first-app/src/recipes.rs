use super::motion::indicator_transition;
use mirui::anim::{SNAPPY, Transition, TweenConfig, ease};
use mirui::app::plugins::{AudioPlugin, ImageResourcesPlugin};
use mirui::audio::{
    AudioBank, AudioCue, AudioHandle, AudioStateSignal, AudioTone, CueId, NoteEvent, Score,
    Waveform,
};
use mirui::core::cache::MaxSize;
use mirui::core::i18n::{I18n, Locale, Translation};
use mirui::core::model::{ModelHandle, ModelItemId, ModelList};
use mirui::core::persistence::PersistencePlugin;
use mirui::core::reactive::Signal;
use mirui::core::resource::{LoadError, ResourceManager};
use mirui::core::storage::StorageHandle;
use mirui::input::event::scroll::{ScrollConfig, ScrollOffset};
use mirui::input::event::sim::{SimAction, SimTimeline, sim_timeline_system};
use mirui::prelude::draw::*;
use mirui::prelude::*;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::path::{PathCmd, PathStore};
use mirui::render::raster::FillRule;
use mirui::render::scene::{
    GradientStop, GradientUnits, LineCap, LineJoin, LinearGradient, MirxColor, MirxFixed, Paint,
    SpreadMode,
};
use mirui::render::texture::{ColorFormat, Texture};
use mirui::t;
use mirui::text::{PathCaretGeometry, PathDirection, TextGeometry, TextPath};
use mirui::types::{Transform, Transform3D};
use mirui::ui::clipboard::ClipboardFinished;
use mirui::ui::widgets::image::ImageSource;
use mirui::ui::widgets::navigation::{
    self, CreatePage as StackCreatePage, NavigationPath, NavigationStack, PageTransition,
};
use mirui::ui::widgets::page_view::{self, CreatePage as ViewCreatePage, PageView};
use mirui::ui::widgets::{
    BackgroundBlur, Button, Checkbox, DropShadow, FollowBounds, Icon, Image, ParagraphStyle,
    Placeholder, ProgressBar, Slider, Switch, Text, TextAlign, TextDocument, TextEditing,
    TextInput, TextOverflow, TextWrap, WidgetTransform3D,
};
use mirui::ui::{Outputs, WidgetTexture};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Recipe {
    Reactive,
    Layout,
    Spring,
    Vector,
    Curve,
    Scroll,
    MiniWindow,
    MiniState,
    MiniList,
    MiniStyle,
    MiniMotion,
    MiniStorage,
    TypoEllipsis,
    TypoStaticPath,
    TypoMultiline,
    TypoRange,
    TypoSignalPath,
    TypoElastic,
    TypoBend,
    TypoCarets,
    EditorShared,
    NavStack,
    NavPageView,
    ComposeNiche,
    StateAt,
    PortingInspector,
    EventsPlayground,
    ControlsGallery,
    ClipboardLab,
    OffscreenPreview,
    AudioSynth,
    SpriteStackDemo,
    ThemeI18n,
    MirxPreview,
    SurfaceScale,
    TimingProbe,
    TemplatePreview,
    EffectsGlass,
    VectorPaint,
    SimTesting,
    ResourcePool,
    SharedTextureSwap,
}

impl Recipe {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "reactive" => Some(Self::Reactive),
            "layout" => Some(Self::Layout),
            "spring" => Some(Self::Spring),
            "vector" => Some(Self::Vector),
            "curve" => Some(Self::Curve),
            "scroll" => Some(Self::Scroll),
            "mini-window" => Some(Self::MiniWindow),
            "mini-state" => Some(Self::MiniState),
            "mini-list" => Some(Self::MiniList),
            "mini-style" => Some(Self::MiniStyle),
            "mini-motion" => Some(Self::MiniMotion),
            "mini-storage" => Some(Self::MiniStorage),
            "typo-ellipsis" => Some(Self::TypoEllipsis),
            "typo-static" => Some(Self::TypoStaticPath),
            "typo-multiline" => Some(Self::TypoMultiline),
            "typo-range" => Some(Self::TypoRange),
            "typo-signal" => Some(Self::TypoSignalPath),
            "typo-elastic" => Some(Self::TypoElastic),
            "typo-bend" => Some(Self::TypoBend),
            "typo-carets" => Some(Self::TypoCarets),
            "editor-shared" => Some(Self::EditorShared),
            "nav-stack" => Some(Self::NavStack),
            "nav-pageview" => Some(Self::NavPageView),
            "compose-niche" => Some(Self::ComposeNiche),
            "state-at" => Some(Self::StateAt),
            "porting-inspector" => Some(Self::PortingInspector),
            "events-playground" => Some(Self::EventsPlayground),
            "controls-gallery" => Some(Self::ControlsGallery),
            "clipboard-lab" => Some(Self::ClipboardLab),
            "offscreen-preview" => Some(Self::OffscreenPreview),
            "audio-synth" => Some(Self::AudioSynth),
            "sprite-stack-demo" => Some(Self::SpriteStackDemo),
            "theme-i18n" => Some(Self::ThemeI18n),
            "mirx-preview" => Some(Self::MirxPreview),
            "surface-scale" => Some(Self::SurfaceScale),
            "timing-probe" => Some(Self::TimingProbe),
            "template-preview" => Some(Self::TemplatePreview),
            "effects-glass" => Some(Self::EffectsGlass),
            "vector-paint" => Some(Self::VectorPaint),
            "sim-testing" => Some(Self::SimTesting),
            "resource-pool" => Some(Self::ResourcePool),
            "shared-texture-swap" => Some(Self::SharedTextureSwap),
            _ => None,
        }
    }

    pub fn needs_storage(self) -> bool {
        matches!(self, Self::MiniStorage)
    }
}

pub fn install_recipe<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    recipe: Recipe,
    reduced: bool,
    storage: Option<StorageHandle>,
) {
    if recipe.needs_storage()
        && let Some(storage) = storage
    {
        app.add_plugin(PersistencePlugin::new(storage).autosave(200));
    }
    if matches!(recipe, Recipe::MiniStyle) {
        //~focus-start:mini-style
        app.add_plugin(
            StyleSheetPlugin::new()
                .class("pill", style!(height: 36, border_radius: 8))
                .class("pill.on", style!(text_color: ColorToken::Primary))
                .class("pill.off", style!(text_color: ColorToken::OnSurfaceVariant)),
        );
        //~focus-end:mini-style
    }
    let root = app.spawn_root().id();
    match recipe {
        Recipe::Reactive => {
            let gauge = app.add_model(Gauge::default()).finish();
            app.compose(root, reactive_scene(gauge));
        }
        Recipe::Layout => {
            let deck = app.add_model(FlexDeck::default()).finish();
            app.compose(root, layout_scene(deck));
        }
        Recipe::Spring => {
            let tabs = app.add_model(SpringTabs::default()).finish();
            app.compose(root, spring_scene(tabs, reduced));
        }
        Recipe::Vector => {
            app.with_widget(paint_glyph::view());
            app.compose(root, vector_scene());
        }
        Recipe::Curve => {
            let crest = app
                .paths()
                .insert_static(WAVE_CREST.commands())
                .expect("crest path");
            let valley = app
                .paths()
                .insert_static(WAVE_VALLEY.commands())
                .expect("valley path");
            let route = app.add_model(CurveRoute::new(crest, valley)).finish();
            app.compose(root, curve_scene(route));
        }
        Recipe::Scroll => {
            app.compose(root, scroll_scene(reduced));
        }
        Recipe::MiniWindow => {
            app.compose(root, mini_window_scene());
        }
        Recipe::MiniState => {
            let state = app.add_model(MiniSwitch::default()).finish();
            app.compose(root, mini_state_scene(state));
        }
        Recipe::MiniList => {
            let notes = app.add_model(MiniNotes::default()).finish();
            let draft = app.add_model(TextDocument::new()).finish();
            app.compose(root, mini_list_scene(notes, draft));
        }
        Recipe::MiniStyle => {
            let pill = app.add_model(MiniPill::default()).finish();
            app.compose(root, mini_style_scene(pill));
        }
        Recipe::MiniMotion => {
            let tabs = app.add_model(SpringTabs::default()).finish();
            app.compose(root, spring_scene(tabs, reduced));
        }
        Recipe::MiniStorage => {
            let counter = app.add_model(SavedCount::default()).finish();
            app.compose(root, mini_storage_scene(counter));
        }
        Recipe::TypoEllipsis => {
            let mode = app.add_model(OverflowDemo::default()).finish();
            app.compose(root, typo_ellipsis_scene(mode));
        }
        Recipe::TypoStaticPath => {
            let arc = register_arc(app);
            app.compose(root, curved_title(arc));
        }
        Recipe::TypoMultiline => {
            let lines = register_lines(app);
            app.compose(root, multiline_label(lines));
        }
        Recipe::TypoRange => {
            let ring = app
                .paths()
                .insert_static(RING_PATH.commands())
                .expect("ring path");
            let state = app.add_model(RangeControl::new(ring)).finish();
            app.compose(root, typo_range_scene(state));
        }
        Recipe::TypoSignalPath => {
            let first = app
                .paths()
                .insert_static(WAVE_CREST.commands())
                .expect("first path");
            let second = app
                .paths()
                .insert_static(WAVE_VALLEY.commands())
                .expect("second path");
            app.compose(root, selectable_path(first, second));
        }
        Recipe::TypoElastic => {
            let amp = Signal::new(Fixed::from_int(28));
            app.compose(root, elastic_baseline(amp));
        }
        Recipe::TypoBend => {
            let mut geometry = Path::try_with_capacity(2).expect("path storage");
            geometry
                .move_to(Point::new(12, 58))
                .quad_to(Point::new(114, 92), Point::new(216, 58));
            let path = app.paths().insert(geometry).expect("path capacity");
            app.compose(root, bendable_label(path));
        }
        Recipe::TypoCarets => {
            app.with_widget(caret_overlay::view());
            let arc = register_arc(app);
            app.compose(root, typo_carets_scene(arc));
        }
        Recipe::EditorShared => {
            app.with_widget(search_view::view());
            let form = app.add_model(SearchForm::default()).finish();
            let _ = form.query().set_capacity(128);
            let _ = form.query().set_text("Mirui Canvas");
            app.compose(root, editor_shared_scene(form));
        }
        Recipe::NavStack => {
            app.with_widget(navigation::view::<StackRoute>());
            let path = app
                .add_model(NavigationPath::<StackRoute>::with_capacity(6))
                .finish();
            app.compose(root, nav_stack_scene(path, reduced));
        }
        Recipe::NavPageView => {
            app.with_widget(page_view::view::<ViewPage>());
            let session = app.add_model(ViewSession::default()).finish();
            app.compose(root, nav_pageview_scene(session, reduced));
        }
        Recipe::ComposeNiche => {
            app.with_widget(ui!(compose StatusCard));
            let state = app.add_model(NicheState::default()).finish();
            app.compose(root, compose_niche_scene(state));
        }
        Recipe::StateAt => {
            app.compose(root, state_at_scene());
        }
        Recipe::PortingInspector => {
            let probe = app.add_model(SurfaceProbe::default()).finish();
            app.compose(root, porting_inspector_scene(probe));
        }
        Recipe::EventsPlayground => {
            let lab = app.add_model(GestureLab::default()).finish();
            app.compose(root, events_playground_scene(lab));
        }
        Recipe::ControlsGallery => {
            let deck = app.add_model(ControlDeck::default()).finish();
            app.compose(root, controls_gallery_scene(deck));
        }
        Recipe::ClipboardLab => {
            let clip = app.add_model(ClipboardBench::default()).finish();
            let _ = clip.doc().set_capacity(64);
            let _ = clip.doc().set_text("mirui::ui::clipboard");
            app.compose(root, clipboard_lab_scene(clip));
        }
        Recipe::OffscreenPreview => {
            app.with_widget(mirror_preview::view())
                .with_offscreen_pool_budget(128 * 1024);
            let state = app.add_model(MirrorCardState::default()).finish();
            app.compose(root, offscreen_preview_scene(state));
        }
        Recipe::AudioSynth => {
            #[cfg(target_arch = "wasm32")]
            app.add_plugin(AudioPlugin::new(
                mirui::audio::WebAudioSink::new(),
                &AUDIO_DEMO_BANK,
            ));
            #[cfg(not(target_arch = "wasm32"))]
            app.add_plugin(AudioPlugin::new(
                mirui::audio::SilentAudioSink::default(),
                &AUDIO_DEMO_BANK,
            ));
            let state = app.add_model(AudioDeckState::default()).finish();
            app.compose(root, audio_synth_scene(state));
        }
        Recipe::SpriteStackDemo => {
            app.with_widget(
                voxel_stack_view::view()
                    .with_systems([aim_voxel_yaw::system(), AnimateVoxelYaw::system()]),
            );
            let state = app.add_model(VoxelStackState::default()).finish();
            app.compose(root, sprite_stack_scene(state, reduced));
        }
        Recipe::ThemeI18n => {
            let i18n = I18n::new(Locale::EnUs).with_translations(DEMO_TRANSLATIONS);
            let locale = i18n.locale_signal();
            app.add_resource(i18n);
            let initial_palette = if app.theme().id().as_str() == "dark" {
                1
            } else {
                0
            };
            let state = app
                .add_model(ThemeI18nState {
                    palette_idx: initial_palette,
                    locale_idx: 0,
                })
                .finish();
            app.compose(root, theme_i18n_scene(state, locale));
        }
        Recipe::MirxPreview => {
            app.with_widget(mirx_swatch_view::view());
            let state = app.add_model(MirxSwatchState::default()).finish();
            app.compose(root, mirx_preview_scene(state));
        }
        Recipe::SurfaceScale => {
            let state = app.add_model(ScaleDemoState::default()).finish();
            app.compose(root, surface_scale_scene(state));
        }
        Recipe::TimingProbe => {
            let state = app.add_model(TimingProbeState::default()).finish();
            app.compose(root, timing_probe_scene(state));
        }
        Recipe::TemplatePreview => {
            app.compose(root, template_preview_scene());
        }
        Recipe::EffectsGlass => {
            app.with_offscreen_pool_budget(1024 * 1024);
            let state = app.add_model(EffectsGlassState::default()).finish();
            app.compose(root, effects_glass_scene(state));
        }
        Recipe::VectorPaint => {
            app.with_widget(vector_canvas_view::view());
            let state = app.add_model(VectorPaintState::default()).finish();
            app.compose(root, vector_paint_scene(state));
        }
        Recipe::SimTesting => {
            app.add_system(sim_timeline_system::system());
            let state = app.add_model(SimTestState::default()).finish();
            app.compose(root, sim_testing_scene(state));
        }
        Recipe::ResourcePool => {
            let counter = Arc::new(AtomicU32::new(0));
            let loader_counter = Arc::clone(&counter);
            app.add_resource(ResourceLoadCounter(counter));
            app.add_plugin(
                ImageResourcesPlugin::empty()
                    .with_values_budget(MaxSize::Count(2))
                    .with_loader(move |images| {
                        images.add_loader(move |token: &str| {
                            let tex = synthesize_badge_texture(token).ok_or(LoadError::NotMine)?;
                            loader_counter.fetch_add(1, Ordering::Relaxed);
                            Ok(tex)
                        });
                    }),
            );
            let state = app
                .add_model(ResourcePoolState {
                    active: 0,
                    total_loads: 1,
                    status_kind: 0,
                })
                .finish();
            app.compose(root, resource_pool_scene(state));
        }
        Recipe::SharedTextureSwap => {
            let state = app.add_model(SharedTextureState::new()).finish();
            app.compose(root, shared_texture_swap_scene(state));
        }
    }
}

// #region mini-window
//~focus-start:mini-window
#[compose]
fn mini_window_scene() {
    ui! {
        Column (
            padding: 20,
            gap: 12,
            text_color: ColorToken::OnSurface
        ) {
            Column (
                height: 64,
                padding: 14,
                justify: JustifyContent::Center,
                bg_color: ColorToken::Secondary,
                border_radius: 10
            ) {
                Text (
                    "Hello Mirui",
                    font_size: 24,
                    height: 32,
                    text_color: ColorToken::OnSecondary
                )
            }
            Row (height: 44, gap: 10) {
                Column (
                    grow: 1,
                    padding: 12,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 8
                ) {
                    Text ("First row", font_size: 13, height: 20)
                }
                Column (
                    grow: 1,
                    padding: 12,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 8
                ) {
                    Text ("Second row", font_size: 13, height: 20)
                }
            }
        }
    };
}
//~focus-end:mini-window
// #endregion mini-window

// #region mini-state
//~focus-start:mini-state
#[model]
#[derive(Default)]
pub struct MiniSwitch {
    #[observe]
    pub checked: bool,
    #[observe]
    pub taps: u32,
}

#[model]
impl MiniSwitch {
    pub fn flip(&mut self) {
        self.checked = !self.checked;
        self.taps = self.taps.saturating_add(1);
    }
}

#[compose]
fn mini_state_scene(state: model!(MiniSwitch)) {
    ui! {
        Column (
            padding: 20,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                text: ${
                    format_args!(
                        "Status: {} ({} taps)", if state.checked() { "Done" } else { "Open" }, state
                        .taps()
                    )
                },
                capacity: 36,
                height: 26,
                font_size: 16
            )
            Button (
                text: ${
                    if state.checked() {
                        "✓ Completed — tap to undo"
                    } else {
                        "Tap to mark complete"
                    }
                },
                height: 44,
                border_radius: 10,
                normal_color: ${ if state.checked() { ColorToken::Primary } else { ColorToken::SurfaceVariant } },
                pressed_color: ColorToken::Outline,
                text_color: ${ if state.checked() { ColorToken::OnPrimary } else { ColorToken::OnSurface } }
            ) on Tap { state.flip(); }
        }
    };
}
//~focus-end:mini-state
// #endregion mini-state

// #region mini-list
//~focus-start:mini-list
#[model]
#[derive(Default)]
pub struct NoteItem {
    pub label: String,
}

#[model]
impl NoteItem {}

#[model]
pub struct MiniNotes {
    pub items: model!(owned ModelList<NoteItem>),
    seq: u32,
}

impl Default for MiniNotes {
    fn default() -> Self {
        let mut items = ModelList::bounded(6);
        let _ = items.try_push(NoteItem {
            label: "Wire SPI display".into(),
        });
        let _ = items.try_push(NoteItem {
            label: "Mount root view".into(),
        });
        Self {
            items: items.into(),
            seq: 3,
        }
    }
}

#[model]
impl MiniNotes {
    pub fn add(&mut self, text: Option<String>) {
        let label = text.unwrap_or_else(|| format!("Item #{}", self.seq));
        if self.items.try_push(NoteItem { label }).is_ok() {
            self.seq = self.seq.saturating_add(1);
        }
    }

    pub fn remove(&mut self, id: ModelItemId) {
        let _ = self.items.remove(id);
    }
}

#[event]
fn add_note(notes: model!(MiniNotes), draft: model!(TextDocument)) {
    let text = draft.read(|s| {
        let t = s.trim();
        (!t.is_empty()).then(|| t.chars().take(28).collect::<String>())
    });
    notes.add(text);
    let _ = draft.set_text("");
}

#[event]
fn remove_note(id: ModelItemId, notes: model!(MiniNotes)) {
    notes.remove(id);
}

#[compose]
fn note_row(notes: model!(MiniNotes), id: ModelItemId, item: model!(NoteItem)) -> Entity {
    let title = item.read(|n| n.label.clone());
    ui! {
        Row (
            height: 34,
            padding: 6,
            align: AlignItems::Center,
            justify: JustifyContent::SpaceBetween,
            bg_color: ColorToken::SurfaceVariant,
            border_radius: 7
        ) {
            Text (text: title, grow: 1, height: 20, font_size: 13)
            Button (
                "×",
                frame: (28, 26),
                border_radius: 6,
                normal_color: ColorToken::Surface,
                pressed_color: ColorToken::Outline,
                text_color: ColorToken::OnSurfaceVariant
            ) on Tap(remove_note::callback(id, notes))
        }
    }
}

#[compose]
fn mini_list_scene(notes: model!(MiniNotes), draft: model!(TextDocument)) {
    ui! {
        Column (padding: 16, gap: 8, text_color: ColorToken::OnSurface) {
            Row (height: 36, gap: 8) {
                TextInput (
                    grow: 1,
                    height: 36,
                    padding: 8,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 8
                ) [
                    TextEditing::new(draft.clone()),
                    Placeholder::new("Type an item..."),
                ] on TextEditing::Submitted(add_note::callback(notes, draft))
                Button (
                    "+ Add",
                    frame: (64, 36),
                    border_radius: 8,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap(add_note::callback(notes, draft))
            }
            Column (grow: 1, gap: 6, clip_children: true) {
                walk ${ notes.items().entries() } with entry by entry.0 {
                    note_row (notes, entry.0, entry.1)
                }
            }
        }
    };
}
//~focus-end:mini-list
// #endregion mini-list

// #region mini-style
//~focus-start:mini-style
#[model]
#[derive(Default)]
pub struct MiniPill {
    #[observe]
    pub active: bool,
}

#[model]
impl MiniPill {
    pub fn toggle(&mut self) {
        self.active = !self.active;
    }
}

#[compose]
fn status_badge(title: prop!(String), active: prop!(bool), pill: model!(MiniPill)) -> Entity {
    ui! {
        Button (
            text: ${ title },
            grow: 1,
            normal_color: ColorToken::SurfaceVariant,
            pressed_color: ColorToken::Outline,
            class: ${ ("pill", if active.get() { "pill.on" } else { "pill.off" }) }
        ) on Tap { pill.toggle(); }
    }
}

#[compose]
fn mini_style_scene(pill: model!(MiniPill)) {
    ui! {
        Column (
            padding: 20,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                "Both buttons share #[compose] & the 'pill' stylesheet class",
                height: 20,
                font_size: 13,
                text_color: ColorToken::OnSurfaceVariant
            )
            Row (height: 44, gap: 10, align: AlignItems::Center) {
                status_badge (
                    ${
                        if pill.active() {
                            "● Active class (.pill.on)"
                        } else {
                            "○ Muted class (.pill.off)"
                        }
                    },
                    ${ pill.active() },
                    pill
                )
                status_badge ("Mirror badge", ${ !pill.active() }, pill)
            }
        }
    };
}
//~focus-end:mini-style
// #endregion mini-style

// #region mini-storage
//~focus-start:mini-storage
#[model(persistence(key = "mirui_mini_saved_count"))]
pub struct SavedCount {
    #[observe]
    #[persist]
    pub value: i32,
}

impl Default for SavedCount {
    fn default() -> Self {
        Self { value: 1 }
    }
}

#[model]
impl SavedCount {
    pub fn add(&mut self, delta: i32) {
        self.value += delta;
    }

    pub fn reset(&mut self) {
        self.value = 1;
    }
}

#[compose]
fn mini_storage_scene(counter: model!(SavedCount)) {
    ui! {
        Column (
            padding: 20,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 28, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                Text (
                    "#[persist] snapshot",
                    grow: 1,
                    height: 20,
                    font_size: 13,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${ format_args!("Saved: {}", counter.value()) },
                    capacity: 20,
                    grow: 1,
                    font_size: 20,
                    height: 28,
                    paragraph: ParagraphStyle::label_end()
                )
            }
            Row (height: 40, gap: 8) {
                Button (
                    "+ 1 (Autosaves)",
                    grow: 1,
                    height: 40,
                    border_radius: 9,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { counter.add(1); }
                Button (
                    "Reset",
                    frame: (80, 40),
                    border_radius: 9,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { counter.reset(); }
            }
        }
    };
}
//~focus-end:mini-storage
// #endregion mini-storage

// #region recipe-reactive
//~focus-start:reactive
#[model]
pub struct Gauge {
    #[observe]
    pub level: i32,
}

impl Default for Gauge {
    fn default() -> Self {
        Self { level: 42 }
    }
}

#[model]
impl Gauge {
    pub fn step(&mut self, delta: i32) {
        self.level = (self.level + delta).clamp(0, 100);
    }
}

#[compose]
fn reactive_scene(gauge: model!(Gauge)) {
    ui! {
        Column (
            padding: 20,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 28, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                Text (
                    "Signal binding",
                    grow: 1,
                    height: 20,
                    font_size: 14,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_start()
                )
                Text (
                    text: ${ format_args!("{} %", gauge.level()) },
                    capacity: 12,
                    grow: 1,
                    font_size: 22,
                    height: 28,
                    paragraph: ParagraphStyle::label_end()
                )
            }
            View (
                height: 14,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 7,
                clip_children: true
            ) {
                View (
                    width: ${ Dimension::percent(gauge.level()) },
                    height: Dimension::FULL,
                    bg_color: ${ if gauge.level() >= 80 { ColorToken::Primary } else { ColorToken::Secondary } },
                    border_radius: 7
                )
            }
            Row (height: 40, gap: 8) {
                Button (
                    "- 10",
                    grow: 1,
                    height: 40,
                    border_radius: 9,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { gauge.step(-10); }
                Button (
                    "42",
                    frame: (64, 40),
                    border_radius: 9,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurfaceVariant
                ) on Tap { gauge.step(42 - gauge.level()); }
                Button (
                    "+ 10",
                    grow: 1,
                    height: 40,
                    border_radius: 9,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { gauge.step(10); }
            }
        }
    };
}
//~focus-end:reactive
// #endregion recipe-reactive

// #region recipe-layout
//~focus-start:layout
#[model]
#[derive(Default)]
pub struct FlexDeck {
    #[observe]
    pub compact: bool,
}

#[model]
impl FlexDeck {
    pub fn toggle(&mut self) {
        self.compact = !self.compact;
    }
}

#[compose]
fn layout_scene(deck: model!(FlexDeck)) {
    ui! {
        Column (
            padding: 18,
            gap: 12,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 34, gap: 8, align: AlignItems::Center) {
                Text (
                    text: ${ if deck.compact() { "Compact · 96 px card" } else { "Expanded · 156 px card" } },
                    capacity: 28,
                    grow: 1,
                    min_width: 0,
                    height: 22,
                    font_size: 13,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_start()
                )
                Button (
                    "Toggle width",
                    frame: (112, 32),
                    font_size: 12,
                    border_radius: 8,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { deck.toggle(); }
            }
            Row (
                grow: 1,
                padding: 14,
                gap: 10,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12
            ) {
                Column (
                    width: ${ Dimension::px(if deck.compact() { 96 } else { 156 }) },
                    height: 76,
                    padding: 10,
                    justify: JustifyContent::SpaceBetween,
                    bg_color: ColorToken::Surface,
                    border_radius: 9
                ) {
                    View (frame: (24, 6), bg_color: ColorToken::Primary, border_radius: 3)
                    Text ("Primary", font_size: 12, height: 18)
                }
                Column (
                    grow: 1,
                    height: 76,
                    padding: 10,
                    justify: JustifyContent::SpaceBetween,
                    bg_color: ColorToken::Surface,
                    border_radius: 9
                ) {
                    View (frame: (36, 6), bg_color: ColorToken::Secondary, border_radius: 3)
                    Text (
                        "Flex grow: 1",
                        font_size: 12,
                        height: 18,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
            }
        }
    };
}
//~focus-end:layout
// #endregion recipe-layout

// #region recipe-spring
//~focus-start:spring,mini-motion
#[model]
#[derive(Default)]
pub struct SpringTabs {
    #[observe]
    pub active: u8,
}

#[event]
fn pick_tab(
    index: u8,
    tabs: model!(SpringTabs),
    target: entity!(),
    followers: query!(mut FollowBounds),
) {
    tabs.set_active(index);
    for follower in followers {
        follower.target = target;
    }
}

#[model]
impl SpringTabs {
    pub fn set_active(&mut self, index: u8) {
        self.active = index;
    }
}

#[compose]
fn spring_scene(tabs: model!(SpringTabs), reduced: bool) {
    ui! {
        Column (
            padding: 20,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                "Tap any pill — FollowBounds retargets mid-flight",
                height: 22,
                font_size: 13,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label_start()
            )
            Row (
                height: 52,
                padding: 5,
                gap: 6,
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12
            ) {
                Button (
                    "MCU",
                    id: "spring_first",
                    grow: 1,
                    height: 38,
                    border_radius: 8,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::SurfaceVariant,
                    text_color: ColorToken::OnSurface
                ) on Tap(pick_tab::callback(0, tabs))
                Button (
                    "Desktop",
                    grow: 1.4,
                    height: 38,
                    border_radius: 8,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::SurfaceVariant,
                    text_color: ColorToken::OnSurface
                ) on Tap(pick_tab::callback(1, tabs))
                Button (
                    "Web",
                    grow: 1,
                    height: 38,
                    border_radius: 8,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::SurfaceVariant,
                    text_color: ColorToken::OnSurface
                ) on Tap(pick_tab::callback(2, tabs))
                View (
                    id: "spring_ring",
                    border: (ColorToken::Primary, 2),
                    border_radius: 9
                ) [
                    FollowBounds::new(id("spring_first")).with_transition(indicator_transition(reduced)),
                ]
            }
            Text (
                text: ${
                    match tabs.active() {
                        0 => "Target 01 · SPI framebuffer with dirty-rect clips",
                        1 => "Target 02 · Batched GPU draws with retained textures",
                        _ => "Target 03 · Browser canvas driven by requestAnimationFrame",
                    }
                },
                height: 20,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label_start()
            )
        }
    };
}
//~focus-end:spring,mini-motion
// #endregion recipe-spring

// #region recipe-vector
//~focus-start:vector
static APERTURE_BLADE: Path = path!(M 50 6 L 94 50 L 50 94 L 6 50 Z);
static INNER_RING: Path = path!(M 50 24 L 76 50 L 50 76 L 24 50 Z);

const ACCENTS: [Color; 3] = [
    Color::rgb(52, 82, 255),
    Color::rgb(207, 67, 43),
    Color::rgb(42, 157, 143),
];

#[component]
#[derive(Clone, Copy)]
pub struct VectorGlyph {
    pub accent: i32,
    pub stroke: i32,
}

impl Default for VectorGlyph {
    fn default() -> Self {
        Self {
            accent: 0,
            stroke: 2,
        }
    }
}

impl VectorGlyph {
    fn cycle(self) -> Self {
        Self {
            accent: (self.accent + 1) % 3,
            stroke: if self.stroke >= 4 { 2 } else { self.stroke + 1 },
        }
    }
}

#[view(component = VectorGlyph, name = "VectorGlyph", priority = 60)]
fn paint_glyph(glyph: component!(), paint: paint!()) {
    let rect = paint.rect();
    let transform = paint
        .transform()
        .compose(&Transform::translate(rect.x, rect.y))
        .compose(&Transform::scale(
            rect.w / Fixed::from_int(100),
            rect.h / Fixed::from_int(100),
        ));
    let color = ACCENTS[(glyph.accent.rem_euclid(3)) as usize];
    let stroke_paint = Paint::Color(color.into());
    let dash: [Fixed; 0] = [];
    paint.draw(&DrawCommand::StrokePath {
        path: &APERTURE_BLADE,
        transform,
        paint: &stroke_paint,
        width: Fixed::from_int(glyph.stroke),
        opa: 255,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        miter_limit: Fixed::from_int(4),
        dash: &dash,
    });
    paint.draw(&DrawCommand::StrokePath {
        path: &INNER_RING,
        transform,
        paint: &stroke_paint,
        width: Fixed::from_int(1),
        opa: 180,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        miter_limit: Fixed::from_int(4),
        dash: &dash,
    });
}

#[compose]
fn vector_scene() {
    ui! {
        Column (
            padding: 18,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                "Custom #[view] — tap any tile to cycle stroke & pigment",
                height: 20,
                font_size: 13,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label_start()
            )
            Row (
                grow: 1,
                justify: JustifyContent::SpaceEvenly,
                align: AlignItems::Center,
                gap: 12
            ) {
                VectorGlyph (
                    accent: 0,
                    stroke: 2,
                    width: 72,
                    height: 72,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 16
                ) on Tap(|ev: event!(Tap), q: query!(VectorGlyph), cmd: commands!()| {
                    if let Some(next) = q.get(ev.target).copied().map(VectorGlyph::cycle) {
                        cmd.insert(ev.target, next);
                    }
                })
                VectorGlyph (
                    accent: 1,
                    stroke: 3,
                    width: 72,
                    height: 72,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 16
                ) on Tap(|ev: event!(Tap), q: query!(VectorGlyph), cmd: commands!()| {
                    if let Some(next) = q.get(ev.target).copied().map(VectorGlyph::cycle) {
                        cmd.insert(ev.target, next);
                    }
                })
                VectorGlyph (
                    accent: 2,
                    stroke: 4,
                    width: 72,
                    height: 72,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 16
                ) on Tap(|ev: event!(Tap), q: query!(VectorGlyph), cmd: commands!()| {
                    if let Some(next) = q.get(ev.target).copied().map(VectorGlyph::cycle) {
                        cmd.insert(ev.target, next);
                    }
                })
            }
        }
    };
}
//~focus-end:vector
// #endregion recipe-vector

// #region recipe-curve
//~focus-start:curve
static WAVE_CREST: Path = path!(M 8 64 Q 60 18 112 64 Q 164 110 216 64);
static WAVE_VALLEY: Path = path!(M 8 50 Q 60 96 112 50 Q 164 4 216 50);

#[model]
pub struct CurveRoute {
    crest: PathId,
    valley: PathId,
    #[observe]
    pub inverted: bool,
    #[observe]
    pub offset: i32,
}

impl CurveRoute {
    pub fn new(crest: PathId, valley: PathId) -> Self {
        Self {
            crest,
            valley,
            inverted: false,
            offset: 4,
        }
    }
}

#[model]
impl CurveRoute {
    #[observe]
    pub fn placement(&self) -> TextPath {
        let path = if self.inverted {
            self.valley
        } else {
            self.crest
        };
        TextPath::new(path).with_offset(Fixed::from_int(self.offset))
    }

    pub fn flip(&mut self) {
        self.inverted = !self.inverted;
    }

    pub fn advance(&mut self) {
        self.offset = (self.offset + 14) % 42;
    }
}

#[compose]
fn curve_scene(route: model!(CurveRoute)) {
    ui! {
        Column (
            padding: 16,
            gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, gap: 6, align: AlignItems::Center) {
                Text (
                    text: ${ format_args!("+{} px", route.offset()) },
                    capacity: 16,
                    grow: 1,
                    min_width: 0,
                    height: 22,
                    font_size: 13,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_start()
                )
                Button (
                    "Slide +14",
                    frame: (72, 28),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { route.advance(); }
                Button (
                    "Flip wave",
                    frame: (74, 28),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { route.flip(); }
            }
            View (
                grow: 1,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12,
                clip_children: true
            ) {
                Text (
                    "mirui rides the wave",
                    path: ${ route.placement() },
                    left: 6,
                    top: 8,
                    frame: (Dimension::percent(96), Dimension::percent(88)),
                    font_size: 14,
                    text_color: ColorToken::Primary
                )
            }
        }
    };
}
//~focus-end:curve
// #endregion recipe-curve

// #region recipe-scroll
//~focus-start:scroll
#[compose]
fn scroll_item(title: &'static str) -> Entity {
    ui! {
        Row (
            height: 38,
            shrink: 0,
            padding: 10,
            align: AlignItems::Center,
            bg_color: ColorToken::Surface,
            border_radius: 8
        ) {
            Text (title, height: 18, font_size: 13)
        }
    }
}

#[compose]
fn scroll_button(label: &'static str, list: Entity, y: i32, primary: bool) -> Entity {
    ui! {
        Button (
            label,
            grow: 1,
            height: 30,
            font_size: 12,
            border_radius: 7,
            normal_color: if primary { ColorToken::Primary } else { ColorToken::SurfaceVariant },
            pressed_color: if primary { ColorToken::Secondary } else { ColorToken::Outline },
            text_color: if primary { ColorToken::OnPrimary } else { ColorToken::OnSurface }
        ) on Tap {
            commands!()
                .scroll_to(
                    list,
                    ScrollOffset {
                        x: Fixed::ZERO,
                        y: Fixed::from_int(y),
                    },
                );
        }
    }
}

#[compose]
fn scroll_scene(reduced: bool) {
    ui! {
        Column (
            padding: 16,
            gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 32, gap: 6, align: AlignItems::Center) {
                scroll_button ("Top (#1)", id("scroll_list"), 0, false)
                scroll_button ("Middle (#4)", id("scroll_list"), 132, false)
                scroll_button ("Bottom (#7)", id("scroll_list"), 264, true)
            }
            Column (
                id: "scroll_list",
                grow: 1,
                min_height: 0,
                padding: 8,
                gap: 6,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 10,
                clip_children: true
            ) [
                ScrollOffset::default(),
                ScrollConfig::default().with_transition(indicator_transition(reduced)),
            ] {
                scroll_item ("01 · FramebufSurface (MCU SPI)")
                scroll_item ("02 · SdlSurface (Desktop CPU)")
                scroll_item ("03 · SdlGpuSurface (OpenGL / Metal)")
                scroll_item ("04 · WgpuSurface (Vulkan / DX12)")
                scroll_item ("05 · WebCanvasSurface (Browser)")
                scroll_item ("06 · LinuxDrmSurface (KMS / GBM)")
                scroll_item ("07 · NuttxSurface (Embedded RTOS)")
            }
        }
    };
}
//~focus-end:scroll
// #endregion recipe-scroll

//~focus-start:typo-ellipsis
#[model]
#[derive(Default)]
pub struct OverflowDemo {
    #[observe]
    pub wrap: bool,
}

#[model]
impl OverflowDemo {
    pub fn toggle(&mut self) {
        self.wrap = !self.wrap;
    }
}

#[compose]
fn typo_ellipsis_scene(mode: model!(OverflowDemo)) {
    ui! {
        Column (
            padding: 18,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 32, align: AlignItems::Center) {
                Text (
                    text: ${ if mode.wrap() { "Wrap · max_lines: 2" } else { "NoWrap · Ellipsis (1 line)" } },
                    grow: 1,
                    height: 20,
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Button (
                    "Toggle wrap",
                    frame: (96, 30),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { mode.toggle(); }
            }
            View (
                height: 68,
                padding: 14,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 10
            ) {
                Text (
                    "A long status label that clips with an ellipsis or wraps across two lines when toggled.",
                    frame: (Dimension::FULL, 40),
                    font_size: 14,
                    paragraph: ${
                        ParagraphStyle {
                            wrap: if mode.wrap() { TextWrap::Word } else { TextWrap::NoWrap },
                            max_lines: Some(if mode.wrap() { 2 } else { 1 }),
                            overflow: TextOverflow::Ellipsis,
                            ..ParagraphStyle::default()
                        }
                    }
                )
            }
        }
    };
}
//~focus-end:typo-ellipsis

//~focus-start:typo-static
static ARC: Path = path!(M 12 72 Q 114 10 216 72);

fn register_arc<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) -> PathId {
    app.paths()
        .insert_static(ARC.commands())
        .expect("path capacity")
}

#[compose]
fn curved_title(arc: PathId) {
    ui! {
        Column (
            padding: 16,
            justify: JustifyContent::Center
        ) {
            View (
                height: 104,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12,
                clip_children: true
            ) {
                Text (
                    "Status · Ready on arc",
                    path: arc,
                    left: 8,
                    top: 10,
                    frame: (Dimension::percent(94), 86),
                    font_size: 14,
                    text_color: ColorToken::Primary
                )
            }
        }
    };
}
//~focus-end:typo-static

//~focus-start:typo-multiline
static LINES: Path = path!(
    M 12 30 L 216 30
    M 14 66 Q 114 100 214 66
);

fn register_lines<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) -> PathId {
    app.paths()
        .insert_static(LINES.commands())
        .expect("path capacity")
}

#[compose]
fn multiline_label(lines: PathId) {
    ui! {
        Column (
            padding: 16,
            justify: JustifyContent::Center
        ) {
            View (
                height: 112,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12,
                clip_children: true
            ) {
                Text (
                    "First line stays straight\nand line two curves.",
                    path: lines,
                    left: 8,
                    top: 8,
                    frame: (Dimension::percent(94), 96),
                    font_size: 13,
                    text_color: ColorToken::OnSurface,
                    paragraph: ParagraphStyle {
                        wrap: TextWrap::Word,
                        max_lines: Some(2),
                        ..ParagraphStyle::default()
                    }
                )
            }
        }
    };
}
//~focus-end:typo-multiline

//~focus-start:typo-range
static RING_PATH: Path = path!(
    M 12 24 L 216 24
    M 14 66 Q 114 20 214 66
);

#[model]
pub struct RangeControl {
    path: PathId,
    #[observe]
    pub reversed: bool,
    #[observe]
    pub offset: i32,
}

#[model]
impl RangeControl {
    pub fn new(path: PathId) -> Self {
        Self {
            path,
            reversed: false,
            offset: 6,
        }
    }

    #[observe]
    pub fn placement(&self) -> TextPath {
        let dir = if self.reversed {
            PathDirection::Reverse
        } else {
            PathDirection::Forward
        };
        TextPath::new(self.path)
            .with_subpath(1)
            .with_range(Fixed::from_int(8)..Fixed::from_int(202))
            .with_offset(Fixed::from_int(self.offset))
            .with_direction(dir)
    }

    pub fn flip_dir(&mut self) {
        self.reversed = !self.reversed;
    }

    pub fn step_offset(&mut self) {
        self.offset = (self.offset + 12) % 36;
    }
}

#[compose]
fn typo_range_scene(state: model!(RangeControl)) {
    ui! {
        Column (
            padding: 16,
            gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, gap: 6, align: AlignItems::Center) {
                Text (
                    text: ${
                        format_args!(
                            "{} · +{} px", if state.reversed() { "Reverse" } else { "Forward" }, state
                            .offset()
                        )
                    },
                    capacity: 28,
                    grow: 1,
                    height: 20,
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_start()
                )
                Button (
                    "Offset +12",
                    frame: (78, 28),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { state.step_offset(); }
                Button (
                    "Reverse",
                    frame: (68, 28),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { state.flip_dir(); }
            }
            View (
                grow: 1,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12,
                clip_children: true
            ) {
                Text (
                    "Range on subpath 1",
                    path: ${ state.placement() },
                    left: 6,
                    top: 8,
                    frame: (Dimension::percent(95), Dimension::percent(86)),
                    font_size: 14,
                    text_color: ColorToken::Primary
                )
            }
        }
    };
}
//~focus-end:typo-range

//~focus-start:typo-signal
#[compose]
fn selectable_path(first: PathId, second: PathId) {
    let selected = Signal::new(first);
    let selection = selected.clone();

    ui! {
        Column (
            padding: 16,
            gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, align: AlignItems::Center) {
                Text (
                    "Signal<PathId> binding",
                    grow: 1,
                    height: 20,
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Button (
                    "Switch path",
                    frame: (90, 28),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap {
                    selected
                        .update(|path| {
                            *path = if *path == first { second } else { first };
                        });
                }
            }
            View (
                grow: 1,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12,
                clip_children: true
            ) {
                Text (
                    "Live route swaps PathId",
                    path: $selection,
                    left: 6,
                    top: 10,
                    frame: (Dimension::percent(95), Dimension::percent(85)),
                    font_size: 14,
                    text_color: ColorToken::Primary
                )
            }
        }
    };
}
//~focus-end:typo-signal

//~focus-start:typo-elastic
#[compose]
fn elastic_baseline(amplitude: Signal<Fixed>) {
    let mut geometry = Path::try_with_capacity(2).expect("path storage");
    geometry
        .move_to(Point::new(12, 52))
        .quad_to(Point::new(114, 52), Point::new(216, 52));
    let path = cx.paths().insert(geometry).expect("path capacity");
    let live_amplitude = amplitude.clone();
    let toggle_amp = amplitude.clone();

    cx.bind_path(path, move |geometry| {
        let y = Fixed::from_int(52) - live_amplitude.get();
        geometry
            .set_command(
                1,
                PathCmd::QuadTo {
                    ctrl: Point::new(Fixed::from_int(114), y),
                    end: Point::new(216, 52),
                },
            )
            .expect("stable command shape");
    })
    .expect("mutable path");

    ui! {
        Column (
            padding: 16,
            gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, align: AlignItems::Center) {
                Text (
                    "cx.bind_path(path, ...)",
                    grow: 1,
                    height: 20,
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Button (
                    "Invert curve",
                    frame: (96, 28),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { toggle_amp.update(|a| *a = -*a); }
            }
            View (
                grow: 1,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12,
                clip_children: true
            ) {
                Text (
                    "Signal-driven curve",
                    path: path,
                    left: 8,
                    top: 8,
                    frame: (Dimension::percent(94), Dimension::percent(86)),
                    font_size: 14,
                    text_color: ColorToken::Primary
                )
            }
        }
    };
}
//~focus-end:typo-elastic

//~focus-start:typo-bend
#[compose]
fn bendable_label(path: PathId) {
    ui! {
        Column (
            padding: 16,
            justify: JustifyContent::Center
        ) {
            View (
                height: 108,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12,
                clip_children: true
            ) {
                Text (
                    "Tap text to bend curve",
                    path: path,
                    left: 8,
                    top: 10,
                    frame: (Dimension::percent(94), 88),
                    font_size: 14,
                    text_color: ColorToken::Primary
                ) on Tap(|paths: res!(mut PathStore)| {
                    paths
                        .edit(
                            path,
                            |geometry| {
                                let next_y = match geometry.commands().get(1) {
                                    Some(PathCmd::QuadTo { ctrl, .. }) if ctrl.y < 40 => 92,
                                    _ => 12,
                                };
                                geometry
                                    .set_command(
                                        1,
                                        PathCmd::QuadTo {
                                            ctrl: Point::new(114, next_y),
                                            end: Point::new(216, 58),
                                        },
                                    )
                                    .expect("stable command shape");
                            },
                        )
                        .expect("mutable path");
                })
            }
        }
    };
}
//~focus-end:typo-bend

//~focus-start:typo-carets
#[component]
#[depends_on(TextGeometry)]
struct CaretOverlay;

#[view(component = CaretOverlay)]
fn caret_overlay(entity: entity!(), geometries: res!(Outputs<TextGeometry>), paint: paint!()) {
    let Some(geometry) = geometries.get(entity) else {
        return;
    };
    let mut storage = [PathCaretGeometry::default(); 64];
    let Ok(carets) = geometry.carets_into(&mut storage) else {
        return;
    };
    let rect = paint.rect();
    for caret in carets {
        let [start, end] = caret.segment();
        paint.draw(&DrawCommand::Line {
            p1: Point::new(rect.x + start.x, rect.y + start.y),
            p2: Point::new(rect.x + end.x, rect.y + end.y),
            transform: paint.transform(),
            color: Color::rgb(70, 160, 255),
            width: Fixed::ONE,
            opa: 255,
        });
    }
}

#[compose]
fn typo_carets_scene(arc: PathId) {
    ui! {
        Column (
            padding: 16,
            justify: JustifyContent::Center
        ) {
            View (
                height: 108,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12,
                clip_children: true
            ) {
                Text (
                    "Carets along arc",
                    path: arc,
                    left: 8,
                    top: 14,
                    frame: (Dimension::percent(94), 84),
                    font_size: 15,
                    text_color: ColorToken::OnSurface
                ) [
                    CaretOverlay,
                ]
            }
        }
    };
}
//~focus-end:typo-carets

//~focus-start:editor-shared
#[model]
pub struct SearchForm {
    query: model!(owned TextDocument),
    #[observe]
    pub submissions: u32,
}

impl Default for SearchForm {
    fn default() -> Self {
        Self {
            query: TextDocument::new().into(),
            submissions: 0,
        }
    }
}

#[model]
impl SearchForm {
    pub fn submit(&mut self) {
        self.submissions += 1;
    }

    pub fn preset(&mut self, value: &str) {
        let _ = self.query.set_text(value);
    }
}

#[component]
#[derive(Default)]
struct SearchEditor {
    document: model!(optional TextDocument),
}

#[event]
fn attach_search(
    node: entity!(),
    search: query!(SearchEditor),
    editing: query!(TextEditing),
    appearance: query!(TextInput),
    commands: commands!(),
) {
    let Some(search) = search.get(node) else {
        return;
    };
    if editing.get(node).is_none() {
        let editor = search
            .document
            .clone()
            .map(TextEditing::new)
            .unwrap_or_default();
        commands.insert(node, editor);
    }
    if appearance.get(node).is_none() {
        commands.insert(node, TextInput::new());
    }
}

#[view(component = SearchEditor, attach = attach_search::callback())]
fn search_view() {}

#[compose]
fn editor_shared_scene(form: model!(SearchForm)) {
    ui! {
        Column (
            padding: 16,
            gap: 10,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface,
            align: AlignItems::Stretch
        ) {
            Row (height: 30, gap: 6, align: AlignItems::Center) {
                Text (
                    text: ${ format_args!("Submits: {}", form.submissions()) },
                    capacity: 24,
                    grow: 1,
                    height: 20,
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label_start()
                )
                Button (
                    "Set 'SPI'",
                    frame: (68, 28),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { form.preset("SPI 128x160"); }
                Button (
                    "Submit",
                    frame: (64, 28),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { form.submit(); }
            }
            SearchEditor (
                document: Some(form.query()),
                height: 38,
                padding: 9,
                font_size: 14,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 8,
                border: (ColorToken::Outline, 1)
            ) [
                Placeholder::new("Primary SearchEditor"),
            ] on TextEditing::Submitted { form.submit(); }
            TextInput (
                frame: (Dimension::FULL, 38),
                padding: 9,
                font_size: 14,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 8,
                border: (ColorToken::Outline, 1)
            ) [
                TextEditing::new(form.query()),
                Placeholder::new("Mirror TextInput (independent caret)"),
            ]
        }
    };
}
//~focus-end:editor-shared

//~focus-start:nav-stack
#[derive(Clone, Copy)]
enum StackRoute {
    Devices,
    Detail(u32),
}

#[compose]
fn stack_devices_page(path: model!(NavigationPath<StackRoute>)) -> Entity {
    ui! {
        Column (
            padding: 14,
            gap: 8,
            bg_color: ColorToken::SurfaceVariant,
            border_radius: 10
        ) {
            Text ("Pushed · Devices", height: 22, font_size: 15, text_color: ColorToken::Primary)
            Row (height: 34, gap: 8) {
                Button (
                    "Inspect #7 →",
                    grow: 1,
                    height: 32,
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { let _ = path.push(StackRoute::Detail(7)); }
                Button (
                    "← Back",
                    frame: (76, 32),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { let _ = path.pop(); }
            }
        }
    }
}

#[compose]
fn stack_detail_page(path: model!(NavigationPath<StackRoute>), id: u32) -> Entity {
    ui! {
        Column (
            padding: 14,
            gap: 8,
            bg_color: ColorToken::Secondary,
            border_radius: 10
        ) {
            Text (
                text: ${ format_args!("Device #{id} · ESP32-C3") },
                capacity: 28,
                height: 22,
                font_size: 15,
                text_color: ColorToken::OnSecondary
            )
            Row (height: 34, gap: 8) {
                Button (
                    "← Pop one",
                    grow: 1,
                    height: 32,
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { let _ = path.pop(); }
                Button (
                    "Clear root",
                    frame: (88, 32),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnPrimary
                ) on Tap { let _ = path.clear(); }
            }
        }
    }
}

#[event]
fn build_stack_page(
    event: event!(StackCreatePage<StackRoute>),
    path: model!(NavigationPath<StackRoute>),
) -> Entity {
    match *event.route() {
        StackRoute::Devices => ui! {
            stack_devices_page (path)
        },
        StackRoute::Detail(id) => ui! {
            stack_detail_page (path, id)
        },
    }
}

#[compose]
fn nav_stack_scene(path: model!(NavigationPath<StackRoute>), reduced: bool) {
    ui! {
        Column (
            padding: 18,
            gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                text: ${ format_args!("Stack depth: {}", path.len()) },
                capacity: 24,
                height: 20,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label_start()
            )
            NavigationStack (
                path: path.clone(),
                transition: if reduced {
                    PageTransition::None
                } else {
                    PageTransition::slide(mirui::anim::SMOOTH)
                }
            ) {
                Column (
                    padding: 14,
                    justify: JustifyContent::SpaceBetween,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 10
                ) {
                    Text ("Root · Home page", height: 22, font_size: 15)
                    Button (
                        "Push Devices →",
                        frame: (Dimension::FULL, 34),
                        font_size: 13,
                        border_radius: 8,
                        normal_color: ColorToken::Primary,
                        pressed_color: ColorToken::Secondary,
                        text_color: ColorToken::OnPrimary
                    ) on Tap { let _ = path.push(StackRoute::Devices); }
                }
            } on CreatePage(build_stack_page::callback(path))
        }
    };
}
//~focus-end:nav-stack

//~focus-start:nav-pageview
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewPage {
    #[default]
    Overview,
    Metrics,
    Logs,
}

#[model]
#[derive(Default)]
pub struct ViewSession {
    #[observe]
    pub page: ViewPage,
}

#[model]
impl ViewSession {
    pub fn select(&mut self, page: ViewPage) {
        self.page = page;
    }
}

#[event]
fn create_view_page(event: event!(ViewCreatePage<ViewPage>)) -> Entity {
    match event.route() {
        ViewPage::Overview => ui! {
            Column (
                padding: 16,
                justify: JustifyContent::Center,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 10
            ) {
                Text (
                    "Overview · 160 MHz RISC-V",
                    height: 24,
                    font_size: 15,
                    text_color: ColorToken::Primary
                )
            }
        },
        ViewPage::Metrics => ui! {
            Column (
                padding: 16,
                justify: JustifyContent::Center,
                bg_color: ColorToken::Secondary,
                border_radius: 10
            ) {
                Text (
                    "Metrics · Dirty flush 0.4 ms",
                    height: 24,
                    font_size: 15,
                    text_color: ColorToken::OnSecondary
                )
            }
        },
        ViewPage::Logs => ui! {
            Column (
                padding: 16,
                justify: JustifyContent::Center,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 10
            ) {
                Text (
                    "Logs · 0 allocations in frame",
                    height: 24,
                    font_size: 15,
                    text_color: ColorToken::OnSurface
                )
            }
        },
    }
}

#[compose]
fn nav_pageview_scene(session: model!(ViewSession), reduced: bool) {
    ui! {
        Column (
            padding: 18,
            gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 32, gap: 6) {
                Button (
                    "Overview",
                    grow: 1,
                    height: 30,
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { session.select(ViewPage::Overview); }
                Button (
                    "Metrics",
                    grow: 1,
                    height: 30,
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { session.select(ViewPage::Metrics); }
                Button (
                    "Logs",
                    grow: 1,
                    height: 30,
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { session.select(ViewPage::Logs); }
            }
            PageView (
                page: ${ session.page() },
                transition: if reduced {
                    PageTransition::None
                } else {
                    PageTransition::slide(mirui::anim::SNAPPY)
                }
            ) on CreatePage(create_view_page::callback())
        }
    };
}
//~focus-end:nav-pageview

//~focus-start:compose-niche
ui!(compose StatusCard(title: prop!(String)) {
    Column (
        height: 92,
        padding: Padding::all(14),
        justify: JustifyContent::SpaceBetween,
        bg_color: ColorToken::SurfaceVariant,
        border_radius: 10
    ) {
        Text (text: ${ title }, height: 22, font_size: 15, text_color: ColorToken::Primary)
        @@body
    }
});

#[model]
#[derive(Default)]
pub struct NicheState {
    #[observe]
    pub online: bool,
}

#[model]
impl NicheState {
    pub fn toggle(&mut self) {
        self.online = !self.online;
    }
}

#[compose]
fn compose_niche_scene(state: model!(NicheState)) {
    ui! {
        Column (
            padding: 16,
            justify: JustifyContent::Center,
            text_color: ColorToken::OnSurface
        ) {
            StatusCard (
                title: ${ if state.online() { "StatusCard · Online" } else { "StatusCard · Standby" } }
            ) {
                @body {
                    Row (height: 32, align: AlignItems::Center) {
                        Text (
                            "Slot @body injected",
                            grow: 1,
                            height: 20,
                            font_size: 12,
                            text_color: ColorToken::OnSurfaceVariant
                        )
                        Button (
                            "Toggle",
                            frame: (72, 28),
                            font_size: 12,
                            border_radius: 7,
                            normal_color: ColorToken::Primary,
                            pressed_color: ColorToken::Secondary,
                            text_color: ColorToken::OnPrimary
                        ) on Tap { state.toggle(); }
                    }
                }
            }
        }
    };
}
//~focus-end:compose-niche

//~focus-start:state-at
#[compose]
fn state_at_scene() {
    ui! {
        Column (
            container: true,
            padding: 18,
            gap: 10,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                "Drag the bottom-right grip to cross 320 px",
                font_size: @width {
                    if width < 320 { 13_u16 } else { 18_u16 }
                },
                text_color: ColorToken::Primary
            )
            View (
                id: "stage",
                frame: (Dimension::FULL, 44),
                padding: Padding::hv(12, 0),
                align: AlignItems::Center,
                bg_color: ColorToken::Secondary,
                border_radius: 8
            ) {
                Text (
                    "#stage (100% width)",
                    font_size: 13,
                    text_color: ColorToken::OnSecondary,
                    paragraph: ParagraphStyle::label_start().with_overflow(TextOverflow::Ellipsis)
                )
            }
            View (
                width: @id(stage).width { stage.width / 2 },
                height: 36,
                padding: Padding::hv(8, 0),
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 8
            ) {
                Text (
                    "@id(stage).width / 2",
                    font_size: 12,
                    paragraph: ParagraphStyle::label_start().with_overflow(TextOverflow::Ellipsis)
                )
            }
        }
    };
}
//~focus-end:state-at

//~focus-start:porting-inspector
#[model]
pub struct SurfaceProbe {
    #[observe]
    pub rgb565: bool,
    #[observe]
    pub zone: u8,
    #[observe]
    pub rotary: i16,
}

impl Default for SurfaceProbe {
    fn default() -> Self {
        Self {
            rgb565: true,
            zone: 0,
            rotary: 0,
        }
    }
}

#[model]
impl SurfaceProbe {
    pub fn tap_touch(&mut self) {
        self.zone = (self.zone + 1) % 3;
    }

    pub fn turn_rotary(&mut self) {
        self.rotary = self.rotary.wrapping_add(1);
        self.zone = (self.zone + 1) % 3;
    }

    pub fn toggle_format(&mut self) {
        self.rgb565 = !self.rgb565;
    }

    #[observe]
    pub fn rect(&self) -> (u16, u16, u16, u16) {
        match self.zone {
            0 => (16, 14, 108, 34),
            1 => (88, 30, 124, 38),
            _ => (12, 10, 216, 58),
        }
    }

    #[observe]
    pub fn transfer_bytes(&self) -> u32 {
        let (_, _, w, h) = self.rect();
        let bpp = if self.rgb565 { 2_u32 } else { 4_u32 };
        u32::from(w) * u32::from(h) * bpp
    }
}

#[compose]
fn porting_inspector_scene(probe: model!(SurfaceProbe)) {
    ui! {
        Column (
            padding: 16,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, gap: 6, align: AlignItems::Center) {
                Button (
                    "Touch Tap",
                    grow: 1,
                    height: 28,
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { probe.tap_touch(); }
                Button (
                    "Rotary +1",
                    grow: 1,
                    height: 28,
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { probe.turn_rotary(); }
                Button (
                    text: ${ if probe.rgb565() { "RGB565 (2B)" } else { "RGBA8 (4B)" } },
                    grow: 1,
                    height: 28,
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { probe.toggle_format(); }
            }
            View (
                height: 82,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 10,
                clip_children: true
            ) {
                View (
                    left: ${ i32::from(probe.rect().0) },
                    top: ${ i32::from(probe.rect().1) },
                    width: ${ Dimension::px(i32::from(probe.rect().2)) },
                    height: ${ Dimension::px(i32::from(probe.rect().3)) },
                    padding: 6,
                    bg_color: ColorToken::Secondary,
                    border: (ColorToken::Primary, 2),
                    border_radius: 6
                ) {
                    Text (
                        text: ${
                            let (x, y, w, h) = probe.rect();
                            format_args!("flush({x},{y} {w}x{h})")
                        },
                        capacity: 32,
                        height: 18,
                        font_size: 12,
                        text_color: ColorToken::OnSecondary
                    )
                }
            }
            Text (
                text: ${
                    let (x, y, w, h) = probe.rect();
                    format_args!(
                        "CASET {x}..{} · RASET {y}..{} · {} B · rotary #{}", x + w - 1, y + h - 1,
                        probe.transfer_bytes(), probe.rotary()
                    )
                },
                capacity: 64,
                height: 18,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label_start()
            )
        }
    };
}
//~focus-end:porting-inspector

//~focus-start:events-playground
#[model]
#[derive(Default)]
pub struct GestureLab {
    #[observe]
    pub single_taps: u32,
    #[observe]
    pub double_taps: u32,
    #[observe]
    pub drag_dx: i32,
    #[observe]
    pub bubble_hits: u32,
    #[observe]
    pub allow_bubble: bool,
}

#[model]
impl GestureLab {
    pub fn on_single(&mut self) {
        self.single_taps += 1;
    }

    pub fn on_double(&mut self) {
        self.double_taps += 1;
    }

    pub fn on_drag(&mut self, dx: i32) {
        self.drag_dx = (self.drag_dx + dx).clamp(-40, 40);
    }

    pub fn on_parent_bubble(&mut self) {
        self.bubble_hits += 1;
    }

    pub fn toggle_bubble(&mut self) {
        self.allow_bubble = !self.allow_bubble;
    }
}

#[event]
fn drag_puck(event: event!(DragMove), lab: model!(GestureLab)) {
    lab.on_drag(event.dx.to_int());
}

#[compose]
fn events_playground_scene(lab: model!(GestureLab)) {
    ui! {
        Column (
            padding: 16,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, gap: 8, align: AlignItems::Center) {
                Button (
                    text: ${ if lab.allow_bubble() { "Bubble: Allow" } else { "Bubble: Stop" } },
                    frame: (118, 28),
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { lab.toggle_bubble(); }
                Text (
                    text: ${ format_args!("Row hits: {}", lab.bubble_hits()) },
                    capacity: 24,
                    grow: 1,
                    height: 20,
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
            Row (
                height: 76,
                padding: 10,
                gap: 8,
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 10
            ) {
                Button (
                    "Tap / 2×Tap",
                    frame: (104, 52),
                    font_size: 12,
                    border_radius: 8,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap {
                    lab.on_single();
                    !lab.allow_bubble()
                } on Tap(2) { lab.on_double(); }
                View (
                    grow: 1,
                    height: 52,
                    padding: 10,
                    bg_color: ColorToken::Secondary,
                    border_radius: 8,
                    clip_children: true
                ) {
                    View (
                        left: ${ 12 + lab.drag_dx() },
                        top: 16,
                        frame: (96, 20)
                    ) {
                        Text (
                            "Drag ↔",
                            height: 20,
                            font_size: 12,
                            text_color: ColorToken::OnSecondary
                        )
                    }
                } on DragMove(drag_puck::callback(lab))
            } on Tap { lab.on_parent_bubble(); }
            Text (
                text: ${
                    format_args!(
                        "Tap(1): {} · Tap(2): {} · dx: {}px", lab.single_taps(), lab.double_taps(), lab
                        .drag_dx()
                    )
                },
                capacity: 56,
                height: 18,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant
            )
        }
    };
}
//~focus-end:events-playground

//~focus-start:controls-gallery
#[model]
pub struct ControlDeck {
    #[observe]
    pub gain: i32,
    #[observe]
    pub armed: bool,
    #[observe]
    pub limiter: bool,
}

impl Default for ControlDeck {
    fn default() -> Self {
        Self {
            gain: 64,
            armed: true,
            limiter: true,
        }
    }
}

#[model]
impl ControlDeck {
    pub fn set_gain(&mut self, value: i32) {
        self.gain = value.clamp(0, 100);
    }

    pub fn set_armed(&mut self, on: bool) {
        self.armed = on;
    }

    pub fn set_limiter(&mut self, checked: bool) {
        self.limiter = checked;
    }

    pub fn reset(&mut self) {
        self.gain = 64;
        self.armed = true;
        self.limiter = true;
    }
}

#[compose]
fn controls_gallery_scene(deck: model!(ControlDeck)) {
    ui! {
        Column (
            padding: 16,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, gap: 10, align: AlignItems::Center) {
                Switch (frame: (44, 24), on: ${ deck.armed() }) on Toggled { deck.set_armed(event.now); }
                Checkbox (frame: 22, checked: ${ deck.limiter() }) on Toggled { deck.set_limiter(event.now); }
                Text (
                    text: ${ format_args!("Limiter · Gain: {}%", deck.gain()) },
                    capacity: 28,
                    grow: 1,
                    height: 20,
                    font_size: 13
                )
            }
            Slider (
                min: 0,
                max: 100,
                value: ${ Fixed::from_int(deck.gain()) },
                height: 28,
                fill_color: ColorToken::Primary
            ) on ValueChanged { deck.set_gain(event.new.round().to_int()); }
            ProgressBar (
                value: ${ if deck.armed() { deck.gain() as f32 / 100.0 } else { 0.0 } },
                height: 12,
                fill_color: ColorToken::Primary
            )
            Row (height: 30, gap: 8, align: AlignItems::Center) {
                Text (
                    text: ${
                        format_args!(
                            "Bus: {} · Peak guard: {}", if deck.armed() { "ARMED" } else { "MUTED" }, if
                            deck.limiter() { "ON" } else { "BYPASS" }
                        )
                    },
                    capacity: 48,
                    grow: 1,
                    height: 18,
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Button (
                    "Reset",
                    width: 68,
                    height: 28,
                    border_radius: 7,
                    font_size: 12,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { deck.reset(); }
            }
        }
    };
}
//~focus-end:controls-gallery

//~focus-start:clipboard-lab
#[model]
pub struct ClipboardBench {
    doc: model!(owned TextDocument),
    #[observe]
    pub last_status: &'static str,
}

impl Default for ClipboardBench {
    fn default() -> Self {
        Self {
            doc: TextDocument::new().into(),
            last_status: "Ready (tap Select All -> Copy / Cut / Paste)",
        }
    }
}

#[model]
impl ClipboardBench {
    pub fn record(
        &mut self,
        result: Result<
            mirui::ui::clipboard::ClipboardOutcome,
            mirui::ui::clipboard::ClipboardError,
        >,
    ) {
        use mirui::ui::clipboard::ClipboardOutcome;
        self.last_status = match result {
            Ok(ClipboardOutcome::Copied) => "ClipboardFinished: Ok(Copied)",
            Ok(ClipboardOutcome::Cut) => "ClipboardFinished: Ok(Cut)",
            Ok(ClipboardOutcome::Pasted) => "ClipboardFinished: Ok(Pasted)",
            Ok(ClipboardOutcome::CopiedWithoutCut) => "ClipboardFinished: Ok(CopiedWithoutCut)",
            Ok(ClipboardOutcome::EmptySelection) => "ClipboardFinished: Ok(EmptySelection)",
            Err(_) => "ClipboardFinished: Err(ClipboardError)",
        };
    }
}

#[event]
fn on_clip_done(ev: event!(ClipboardFinished), bench: model!(ClipboardBench)) {
    bench.record(ev.result);
}

#[compose]
fn clipboard_toolbar(editor: Entity) -> Entity {
    ui! {
        Row (height: 30, gap: 6, align: AlignItems::Center) {
            Button (
                "Select All",
                grow: 1,
                height: 28,
                font_size: 12,
                border_radius: 7,
                normal_color: ColorToken::SurfaceVariant,
                pressed_color: ColorToken::Outline,
                text_color: ColorToken::OnSurface
            ) [
                PointerFocus::Preserve,
            ] on Tap { commands!().selection().select_all(editor); }
            Button (
                "Copy",
                grow: 1,
                height: 28,
                font_size: 12,
                border_radius: 7,
                normal_color: ColorToken::Primary,
                pressed_color: ColorToken::Secondary,
                text_color: ColorToken::OnPrimary
            ) [
                PointerFocus::Preserve,
            ] on Tap { commands!().clipboard().copy(editor); }
            Button (
                "Cut",
                grow: 1,
                height: 28,
                font_size: 12,
                border_radius: 7,
                normal_color: ColorToken::SurfaceVariant,
                pressed_color: ColorToken::Outline,
                text_color: ColorToken::OnSurface
            ) [
                PointerFocus::Preserve,
            ] on Tap { commands!().clipboard().cut(editor); }
            Button (
                "Paste",
                grow: 1,
                height: 28,
                font_size: 12,
                border_radius: 7,
                normal_color: ColorToken::SurfaceVariant,
                pressed_color: ColorToken::Outline,
                text_color: ColorToken::OnSurface
            ) [
                PointerFocus::Preserve,
            ] on Tap { commands!().clipboard().paste(editor); }
        }
    }
}

#[compose]
fn clipboard_lab_scene(bench: model!(ClipboardBench)) {
    ui! {
        Column (
            padding: 16,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            TextInput (
                id: "clip_editor",
                height: 36,
                padding: 9,
                font_size: 13
            ) [
                TextEditing::new(bench.doc()),
                Placeholder::new("Type or select text..."),
            ] on ClipboardFinished(on_clip_done::callback(bench))
            clipboard_toolbar (id("clip_editor"))
            Text (
                text: ${ bench.last_status() },
                capacity: 56,
                height: 18,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant
            )
        }
    };
}
//~focus-end:clipboard-lab

//~focus-start:offscreen-preview
#[model]
#[derive(Default)]
pub struct MirrorCardState {
    #[observe]
    pub pulse: u32,
}

#[model]
impl MirrorCardState {
    pub fn step(&mut self) {
        self.pulse = self.pulse.wrapping_add(1);
    }
}

#[component]
pub struct MirrorPreview {
    #[depends_on(WidgetTexture)]
    pub source: Entity,
}

#[view(component = MirrorPreview)]
fn mirror_preview(item: component!(), outputs: res!(Outputs<WidgetTexture>), paint: paint!()) {
    let rect = paint.rect();
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: Color::rgb(24, 30, 44),
        radius: Fixed::from_int(10),
        opa: 255,
    });
    let Some(source) = outputs.get(item.source) else {
        return;
    };
    paint.draw(&DrawCommand::Blit {
        pos: Point::new(rect.x + Fixed::from_int(8), rect.y + Fixed::from_int(8)),
        size: Point::new(
            (rect.w - Fixed::from_int(16)).max(Fixed::ONE),
            (rect.h - Fixed::from_int(16)).max(Fixed::ONE),
        ),
        transform: paint.transform(),
        quad: paint.quad(),
        texture: source.texture(),
        opa: 230,
        radius: Fixed::from_int(6),
        composite: CompositeMode::SourceOver,
    });
}

#[compose]
fn offscreen_preview_scene(state: model!(MirrorCardState)) {
    ui! {
        Row (
            padding: 16,
            gap: 12,
            align: AlignItems::Center,
            text_color: ColorToken::OnSurface
        ) {
            Column (
                id: "source_card",
                grow: 1,
                height: 112,
                padding: 12,
                justify: JustifyContent::SpaceBetween,
                bg_color: ColorToken::Primary,
                border_radius: 10
            ) {
                Text (
                    text: ${ format_args!("Source #{}", state.pulse()) },
                    capacity: 24,
                    height: 20,
                    font_size: 14,
                    text_color: ColorToken::OnPrimary
                )
                Button (
                    "Mutate Source",
                    height: 30,
                    font_size: 12,
                    border_radius: 7,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::SurfaceVariant,
                    text_color: ColorToken::OnSurface
                ) on Tap { state.step(); }
            }
            View (
                grow: 1,
                height: 112
            ) [
                MirrorPreview {
                    source: id("source_card"),
                },
            ]
        }
    };
}
//~focus-end:offscreen-preview

// ── Audio Synth (docs/audio.md) ──────────────────────────────────────────────
//~focus-start:audio-synth
const CUE_CHIME: CueId = CueId::new(1);
const CUE_PULSE: CueId = CueId::new(2);
const CUE_CADENCE: CueId = CueId::new(3);

static AUDIO_DEMO_CUES: &[AudioCue] = &[
    AudioCue::new(
        CUE_CHIME,
        Score::new(
            1000,
            260,
            false,
            &[
                NoteEvent::new(0, 90, 64, 180, Waveform::Triangle),
                NoteEvent::new(80, 140, 71, 200, Waveform::Triangle),
            ],
        ),
    ),
    AudioCue::new(
        CUE_PULSE,
        Score::new(
            1000,
            220,
            false,
            &[
                NoteEvent::new(0, 70, 57, 150, Waveform::Square),
                NoteEvent::new(75, 110, 62, 165, Waveform::Square),
            ],
        ),
    ),
    AudioCue::new(
        CUE_CADENCE,
        Score::new(
            1000,
            340,
            false,
            &[
                NoteEvent::new(0, 80, 60, 170, Waveform::Triangle),
                NoteEvent::new(90, 80, 64, 175, Waveform::Triangle),
                NoteEvent::new(180, 140, 67, 195, Waveform::Triangle),
            ],
        ),
    ),
];

static AUDIO_DEMO_BANK: AudioBank = AudioBank::new(AUDIO_DEMO_CUES);

#[derive(Default)]
#[model]
struct AudioDeckState {
    #[observe]
    last_label: u8,
    #[observe]
    muted: bool,
    #[observe]
    gain_step: u8,
}

#[model]
impl AudioDeckState {
    fn trigger(&mut self, id: u8) {
        self.last_label = id;
    }

    fn toggle_mute(&mut self) {
        self.muted = !self.muted;
    }

    fn cycle_gain(&mut self) {
        self.gain_step = (self.gain_step + 1) % 3;
    }
}

fn audio_gain_u8(step: u8) -> u8 {
    match step {
        0 => 220,
        1 => 140,
        _ => 80,
    }
}

fn audio_gain_pct(step: u8) -> u8 {
    match step {
        0 => 100,
        1 => 65,
        _ => 35,
    }
}

fn audio_status_label(muted: bool, id: u8) -> &'static str {
    if muted {
        return "Muted";
    }
    match id {
        1 => "Playing: Chime (Triangle)",
        2 => "Playing: Pulse (Square)",
        3 => "Playing: Cadence (3-note)",
        4 => "Playing: Tone 523 Hz",
        _ => "Tap a pad to play PCM audio",
    }
}

const AUDIO_PAD: StylePreset<Button> = style!(
    grow: 1,
    height: 34,
    border_radius: 8,
    font_size: 12,
    normal_color: ColorToken::Primary,
    pressed_color: ColorToken::Secondary,
    text_color: ColorToken::OnPrimary
);

const AUDIO_CTRL: StylePreset<Button> = style!(
    grow: 1,
    height: 34,
    border_radius: 8,
    font_size: 12,
    normal_color: ColorToken::SurfaceVariant,
    pressed_color: ColorToken::Outline,
    text_color: ColorToken::OnSurface
);

#[compose]
fn audio_synth_scene(state: model!(AudioDeckState)) {
    let audio_status = res!(optional AudioStateSignal).with(|s| s.map(|r| (*r).clone()));
    ui! {
        Column (
            padding: 16,
            gap: 10,
            justify: JustifyContent::Center,
            text_color: ColorToken::OnSurface
        ) {
            Row (align: AlignItems::Center, justify: JustifyContent::SpaceBetween, gap: 8) {
                Text (
                    text: ${ format_args!("{}", audio_status_label(state.muted(), state.last_label())) },
                    capacity: 36,
                    font_size: 13,
                    overflow: TextOverflow::Ellipsis,
                    max_lines: 1
                )
                Text (
                    text: ${
                        let muted = audio_status.as_ref().map_or(state.muted(), |s| s.get().muted);
                        format_args!(
                            "{} · {}%", if muted { "OFF" } else { "LIVE" }, audio_gain_pct(state
                            .gain_step())
                        )
                    },
                    capacity: 16,
                    font_size: 11,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
            Row (gap: 8) {
                Button ("Chime", style: AUDIO_PAD) on Tap(|audio: res!(optional AudioHandle)| {
                    if let Some(a) = audio {
                        a.play(CUE_CHIME);
                    }
                    state.trigger(1);
                })
                Button ("Pulse", style: AUDIO_PAD) on Tap(|audio: res!(optional AudioHandle)| {
                    if let Some(a) = audio {
                        a.play(CUE_PULSE);
                    }
                    state.trigger(2);
                })
                Button ("Cadence", style: AUDIO_PAD) on Tap(|audio: res!(optional AudioHandle)| {
                    if let Some(a) = audio {
                        a.play(CUE_CADENCE);
                    }
                    state.trigger(3);
                })
            }
            Row (gap: 8) {
                Button ("Tone", style: AUDIO_CTRL) on Tap(|audio: res!(optional AudioHandle)| {
                    if let Some(a) = audio {
                        a.tone(AudioTone::new(72, Waveform::Triangle, 140, 190));
                    }
                    state.trigger(4);
                })
                Button (
                    text: ${ if state.muted() { "Unmute" } else { "Mute" } },
                    capacity: 8,
                    style: AUDIO_CTRL
                ) on Tap(|audio: res!(optional AudioHandle)| {
                    state.toggle_mute();
                    if let Some(a) = audio {
                        a.set_muted(state.muted());
                    }
                })
                Button (
                    text: ${ format_args!("Gain {}%", audio_gain_pct(state.gain_step())) },
                    capacity: 12,
                    style: AUDIO_CTRL
                ) on Tap(|audio: res!(optional AudioHandle)| {
                    state.cycle_gain();
                    if let Some(a) = audio {
                        a.set_master_gain(audio_gain_u8(state.gain_step()));
                    }
                })
            }
        }
    };
}
//~focus-end:audio-synth

// ── 2.5D Sprite Stack (docs/sprite-stack.md) ─────────────────────────────────
//~focus-start:sprite-stack-demo
#[model]
struct VoxelStackState {
    #[observe]
    yaw_deg: i32,
    #[observe]
    post_style: u8,
}

impl Default for VoxelStackState {
    fn default() -> Self {
        Self {
            yaw_deg: 35,
            post_style: 0,
        }
    }
}

#[model]
impl VoxelStackState {
    fn rotate(&mut self, delta: i32) {
        self.yaw_deg += delta;
    }

    fn cycle_style(&mut self) {
        self.post_style = (self.post_style + 1) % 3;
    }
}

fn voxel_style_name(post_style: u8) -> &'static str {
    match post_style {
        0 => "Normal",
        1 => "Ink Outline",
        _ => "Woodblock",
    }
}

/// Procedural 12-layer 2.5D voxel starfighter (local coords x in -8..=8, y in -9..=9).
/// +y points toward the nose so yaw rotation clearly turns the craft in 360°.
fn voxel_craft_color(x: i32, y: i32, z: i32) -> Option<[u8; 3]> {
    let ax = x.abs();
    // Main delta wings (layers 2..=4)
    if (2..=4).contains(&z) {
        let wing_span = if (-6..=3).contains(&y) {
            (4 - y).clamp(2, 8)
        } else {
            0
        };
        if ax <= wing_span && (-6..=3).contains(&y) {
            if ax >= wing_span - 1 && y <= -2 {
                return Some([207, 67, 43]); // Vermilion wingtips
            }
            let shade = if z == 4 { 18 } else { 0 };
            return Some([
                (52 + shade) as u8,
                (82 + shade) as u8,
                (235 + shade).min(255) as u8,
            ]);
        }
    }
    // Engine nozzles at rear (layers 1..=5, y == -7)
    if (1..=5).contains(&z) && y == -7 && (ax == 2 || ax == 3) {
        return Some(if z == 3 {
            [255, 210, 96]
        } else {
            [240, 120, 48]
        });
    }
    // Central fuselage body (layers 1..=6)
    if (1..=6).contains(&z) && (-6..=8).contains(&y) {
        let half_w = if y >= 6 {
            1
        } else if y >= 3 {
            2
        } else {
            3
        };
        if ax <= half_w {
            if y >= 5 && z >= 4 {
                return Some([207, 67, 43]); // Nose accent
            }
            let lift = (z * 8) as u8;
            return Some([
                64u8.saturating_add(lift),
                94u8.saturating_add(lift),
                215u8.saturating_add(lift / 2),
            ]);
        }
    }
    // Cockpit canopy (layers 7..=9, front-center)
    if (7..=9).contains(&z) && (-1..=4).contains(&y) && ax <= 2 - (z - 7).min(1) {
        return Some(if z == 9 {
            [236, 246, 255]
        } else {
            [120, 198, 255]
        });
    }
    // Dorsal tail fin (layers 6..=11, rear centerline)
    if (6..=11).contains(&z) && ax == 0 && (-6..=-2).contains(&y) && y < -(z - 6) {
        return Some([207, 67, 43]);
    }
    None
}

#[component]
struct VoxelStackCanvas {
    state: model!(VoxelStackState),
    yaw: Fixed,
    target_yaw: i32,
    transition: Transition,
}

#[system(order = Animation)]
fn aim_voxel_yaw(
    canvases: query!(Entity, mut VoxelStackCanvas),
    motions: query!(mut AnimateVoxelYaw),
    commands: commands!(),
) {
    for (entity, canvas) in canvases {
        let target = canvas.state.yaw_deg();
        if canvas.target_yaw != target {
            canvas.target_yaw = target;
            let goal = Fixed::from_int(target);
            if let Some(motion) = motions.get(entity) {
                canvas.transition.retarget(&mut motion.0, goal);
            } else {
                commands.insert(
                    entity,
                    AnimateVoxelYaw(canvas.transition.motion(canvas.yaw, goal)),
                );
            }
        }
    }
}

#[animate(component = AnimateVoxelYaw)]
fn apply_voxel_yaw(value: motion!(), canvas: component!(mut VoxelStackCanvas)) {
    canvas.yaw = value;
}

#[view(component = VoxelStackCanvas, invalidation = Visual)]
fn voxel_stack_view(
    canvas: component!(),
    state: model!(component.state, watch(post_style)),
    paint: paint!(),
) {
    let rect = paint.rect();
    let yaw_deg = canvas.yaw.to_f32();
    let style_mode = state.post_style;

    // Integer low-res sprite-stack viewport (96×54) upscaled crisply via Blit.
    const W: usize = 96;
    const H: usize = 54;
    let bg_rgb: [u8; 3] = match style_mode {
        0 => [18, 22, 32],
        1 => [244, 241, 234],
        _ => [240, 229, 206],
    };
    let mut rgb = vec![[0u8; 3]; W * H];
    let mut mask = vec![0u8; W * H]; // 0 = bg, 1 = shadow, 2 = solid voxel
    for y in 0..H {
        for x in 0..W {
            let grid = style_mode == 0 && (x % 8 == 0 || y % 8 == 0);
            rgb[y * W + x] = if grid { [26, 32, 46] } else { bg_rgb };
        }
    }

    let rad = yaw_deg.to_radians();
    let (sin_a, cos_a) = (rad.sin(), rad.cos());
    let cx = (W as f32) * 0.5;
    let cy = (H as f32) * 0.64;

    // Pass 1: ground contact shadow + bottom-to-top 12-layer rotated slice stacking.
    for z in 0..12_i32 {
        for vy in -9..=9_i32 {
            for vx in -8..=8_i32 {
                let Some(base_col) = voxel_craft_color(vx, vy, z) else {
                    continue;
                };
                let fx = vx as f32;
                let fy = vy as f32;
                // Rotate (fx, fy) in ground plane, then project with isometric pitch 0.58.
                let rx = fx * cos_a - fy * sin_a;
                let ry = (fx * sin_a + fy * cos_a) * 0.58;

                // Cast soft ground shadow from lower slices onto z=0 plane
                if z <= 4 {
                    let sx = (cx + rx * 1.65) as i32;
                    let sy = (cy + ry * 1.65 + 4.0) as i32;
                    for oy in 0..2 {
                        for ox in 0..2 {
                            let px = sx + ox;
                            let py = sy + oy;
                            if px >= 0 && px < W as i32 && py >= 0 && py < H as i32 {
                                let i = py as usize * W + px as usize;
                                if mask[i] == 0 {
                                    mask[i] = 1;
                                    rgb[i] = [
                                        bg_rgb[0].saturating_sub(14),
                                        bg_rgb[1].saturating_sub(14),
                                        bg_rgb[2].saturating_sub(14),
                                    ];
                                }
                            }
                        }
                    }
                }

                // Draw rotated slice voxel lifted by -z * 1.75 px
                let sx = (cx + rx * 1.65) as i32;
                let sy = (cy + ry * 1.65 - (z as f32) * 1.75) as i32;
                for oy in 0..2 {
                    for ox in 0..2 {
                        let px = sx + ox;
                        let py = sy + oy;
                        if px >= 0 && px < W as i32 && py >= 0 && py < H as i32 {
                            let i = py as usize * W + px as usize;
                            mask[i] = 2;
                            rgb[i] = base_col;
                        }
                    }
                }
            }
        }
    }

    // Pass 2: real screen-space post-pass (mirrors SceneLayers::post_tile).
    let mut pixels = vec![0u8; W * H * 4];
    for y in 0..H {
        for x in 0..W {
            let i = y * W + x;
            let mut c = rgb[i];
            if style_mode == 1 {
                // Ink Outline: 4-neighbor silhouette detection around solid voxels
                let has_solid_neighbor = mask[i] != 2
                    && ((x > 0 && mask[i - 1] == 2)
                        || (x + 1 < W && mask[i + 1] == 2)
                        || (y > 0 && mask[i - W] == 2)
                        || (y + 1 < H && mask[i + W] == 2));
                if has_solid_neighbor {
                    c = [22, 24, 30];
                }
            } else if style_mode == 2 {
                // Woodblock: 3-tone luma quantization + ink contour
                let has_solid_neighbor = mask[i] != 2
                    && ((x > 0 && mask[i - 1] == 2)
                        || (x + 1 < W && mask[i + 1] == 2)
                        || (y > 0 && mask[i - W] == 2)
                        || (y + 1 < H && mask[i + W] == 2));
                if has_solid_neighbor {
                    c = [36, 30, 26];
                } else if mask[i] == 2 {
                    let luma =
                        (u16::from(c[0]) * 3 + u16::from(c[1]) * 5 + u16::from(c[2]) * 2) / 10;
                    c = if luma > 165 {
                        [244, 232, 206]
                    } else if luma > 105 {
                        [196, 76, 48]
                    } else {
                        [46, 62, 84]
                    };
                }
            }
            let off = i * 4;
            pixels[off] = c[0];
            pixels[off + 1] = c[1];
            pixels[off + 2] = c[2];
            pixels[off + 3] = 255;
        }
    }

    let Ok(tex) = Texture::from_vec(pixels, W as u16, H as u16, ColorFormat::RGBA8888) else {
        return;
    };
    paint.draw(&DrawCommand::Blit {
        pos: Point::new(rect.x, rect.y),
        size: Point::new(rect.w, rect.h),
        transform: paint.transform(),
        quad: paint.quad(),
        texture: &tex,
        opa: 255,
        radius: Fixed::from_int(10),
        composite: CompositeMode::SourceOver,
    });
}

#[compose]
fn sprite_stack_scene(state: model!(VoxelStackState), reduced: bool) {
    let view_state = state.clone();
    let transition: Transition = if reduced {
        TweenConfig::new(0, &ease::LINEAR).into()
    } else {
        SNAPPY.into()
    };
    ui! {
        Column (padding: 14, gap: 10, text_color: ColorToken::OnSurface) {
            View (grow: 1, width: Dimension::FULL) [
                VoxelStackCanvas {
                    state: view_state,
                    yaw: Fixed::from_int(35),
                    target_yaw: 35,
                    transition,
                },
            ]
            Row (gap: 6, align: AlignItems::Center) {
                Button ("-45°", style: AUDIO_CTRL) on Tap { state.rotate(-45); }
                Button ("+45°", style: AUDIO_CTRL) on Tap { state.rotate(45); }
                Button (
                    text: ${
                        format_args!(
                            "{}° · {}", state.yaw_deg().rem_euclid(360), voxel_style_name(state
                            .post_style())
                        )
                    },
                    capacity: 24,
                    grow: 2,
                    height: 34,
                    border_radius: 8,
                    font_size: 12,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary
                ) on Tap { state.cycle_style(); }
            }
        }
    };
}
//~focus-end:sprite-stack-demo

// ── Theming & i18n (docs/theming-i18n.md) ────────────────────────────────────
//~focus-start:theme-i18n
const LOCALE_FR: Locale = Locale::Custom("fr-FR");
const LOCALE_DE: Locale = Locale::Custom("de-DE");

const DEMO_TRANSLATIONS: &[Translation] = &[
    (Locale::EnUs, "ti.title", "Semantic tokens & locales"),
    (
        Locale::EnUs,
        "ti.body",
        "Theme and text update in place without rebuilding the tree.",
    ),
    (Locale::EnUs, "ti.cta", "Next locale"),
    (LOCALE_FR, "ti.title", "Jetons semantiques et langues"),
    (
        LOCALE_FR,
        "ti.body",
        "Le theme et le texte changent sur place sans reconstruire.",
    ),
    (LOCALE_FR, "ti.cta", "Langue suivante"),
    (LOCALE_DE, "ti.title", "Semantische Tokens & Sprache"),
    (
        LOCALE_DE,
        "ti.body",
        "Theme und Text aktualisieren ohne Baum-Neuaufbau.",
    ),
    (LOCALE_DE, "ti.cta", "Naechste Sprache"),
];

#[derive(Default)]
#[model]
struct ThemeI18nState {
    #[observe]
    palette_idx: u8,
    #[observe]
    locale_idx: u8,
}

#[model]
impl ThemeI18nState {
    fn next_palette(&mut self) {
        self.palette_idx = (self.palette_idx + 1) % 3;
    }

    fn next_locale(&mut self) {
        self.locale_idx = (self.locale_idx + 1) % 3;
    }
}

fn theme_locale_value(idx: u8) -> Locale {
    match idx {
        0 => Locale::EnUs,
        1 => LOCALE_FR,
        _ => LOCALE_DE,
    }
}

fn theme_palette_label(idx: u8) -> &'static str {
    match idx {
        0 => "Light",
        1 => "Dark",
        _ => "Warm",
    }
}

fn theme_locale_code(idx: u8) -> &'static str {
    match idx {
        0 => "en-US",
        1 => "fr-FR",
        _ => "de-DE",
    }
}

fn demo_theme(idx: u8) -> Theme {
    match idx {
        0 => super::palette::book(false),
        1 => super::palette::book(true),
        _ => Theme::light().with_many([
            (ColorToken::Surface, Color::rgb(250, 244, 234)),
            (ColorToken::SurfaceVariant, Color::rgb(239, 229, 212)),
            (ColorToken::Primary, Color::rgb(207, 67, 43)),
            (ColorToken::Secondary, Color::rgb(174, 52, 32)),
            (ColorToken::OnSurface, Color::rgb(36, 28, 22)),
            (ColorToken::OnSurfaceVariant, Color::rgb(112, 96, 82)),
            (ColorToken::OnPrimary, Color::rgb(255, 250, 245)),
            (ColorToken::OnSecondary, Color::rgb(255, 250, 245)),
            (ColorToken::Outline, Color::rgb(212, 198, 178)),
        ]),
    }
}

#[compose]
fn theme_i18n_scene(state: model!(ThemeI18nState), locale: Signal<Locale>) {
    ui! {
        Column (
            padding: 16,
            gap: 10,
            justify: JustifyContent::Center,
            bg_color: ColorToken::Surface,
            text_color: ColorToken::OnSurface
        ) {
            Column (
                padding: 12,
                gap: 6,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                border_radius: 10
            ) {
                Row (align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                    Text (t!("ti.title"), font_size: 14)
                    Text (
                        text: ${
                            format_args!(
                                "{} · {}", theme_palette_label(state.palette_idx()), theme_locale_code(state
                                .locale_idx())
                            )
                        },
                        capacity: 18,
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
                Text (
                    t!("ti.body"),
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
            Row (gap: 8) {
                Button ("Switch theme", style: AUDIO_CTRL) on Tap(|commands: commands!()| {
                    state.next_palette();
                    commands.set_theme(demo_theme(state.palette_idx()));
                })
                Button (style: AUDIO_PAD) [
                    Text::label(t!("ti.cta")),
                ] on Tap {
                    state.next_locale();
                    locale.set(theme_locale_value(state.locale_idx()));
                }
            }
        }
    };
}
//~focus-end:theme-i18n

// ── MIRX Indexed Media Preview (docs/mirx-media.md) ──────────────────────────
//~focus-start:mirx-preview
#[derive(Default)]
#[model]
struct MirxSwatchState {
    #[observe]
    palette: u8,
    #[observe]
    cropped: bool,
}

#[model]
impl MirxSwatchState {
    fn next_palette(&mut self) {
        self.palette = (self.palette + 1) % 3;
    }

    fn toggle_crop(&mut self) {
        self.cropped = !self.cropped;
    }
}

fn mirx_palette_name(palette: u8) -> &'static str {
    match palette {
        0 => "Cobalt I8",
        1 => "Vermilion I8",
        _ => "Graphite I8",
    }
}

#[component]
struct MirxSwatchCanvas {
    state: model!(MirxSwatchState),
}

#[view(component = MirxSwatchCanvas)]
fn mirx_swatch_view(state: model!(component.state, watch(palette, cropped)), paint: paint!()) {
    let rect = paint.rect();
    let palette_idx = state.palette;
    let cropped = state.cropped;
    let palette: [[u8; 4]; 4] = match palette_idx {
        0 => [
            [18, 22, 34, 255],
            [52, 82, 255, 255],
            [132, 156, 255, 255],
            [236, 240, 250, 255],
        ],
        1 => [
            [28, 18, 18, 255],
            [207, 67, 43, 255],
            [244, 148, 114, 255],
            [255, 241, 232, 255],
        ],
        _ => [
            [18, 20, 24, 255],
            [72, 78, 90, 255],
            [156, 162, 174, 255],
            [238, 240, 244, 255],
        ],
    };

    let dim: u16 = if cropped { 8 } else { 16 };
    let origin: u16 = if cropped { 4 } else { 0 };
    let mut pixels = vec![0u8; usize::from(dim) * usize::from(dim) * 4];
    for y in 0..dim {
        for x in 0..dim {
            let sx = x + origin;
            let sy = y + origin;
            let ring = (i32::from(sx) - 8).abs().max((i32::from(sy) - 8).abs());
            let idx = if ring <= 2 {
                3
            } else if ring <= 4 {
                2
            } else if (sx + sy).is_multiple_of(2) {
                1
            } else {
                0
            };
            let off = (usize::from(y) * usize::from(dim) + usize::from(x)) * 4;
            pixels[off..off + 4].copy_from_slice(&palette[idx]);
        }
    }
    let Ok(tex) = Texture::from_vec(pixels, dim, dim, ColorFormat::RGBA8888) else {
        return;
    };
    paint.draw(&DrawCommand::Blit {
        pos: Point::new(rect.x, rect.y),
        size: Point::new(rect.w, rect.h),
        transform: paint.transform(),
        quad: paint.quad(),
        texture: &tex,
        opa: 255,
        radius: Fixed::from_int(10),
        composite: CompositeMode::SourceOver,
    });
}

#[compose]
fn mirx_preview_scene(state: model!(MirxSwatchState)) {
    let view_state = state.clone();
    ui! {
        Row (padding: 16, gap: 14, align: AlignItems::Center, text_color: ColorToken::OnSurface) {
            View (frame: 96) [
                MirxSwatchCanvas {
                    state: view_state,
                },
            ]
            Column (grow: 1, gap: 8) {
                Text (
                    text: ${ format_args!("Palette: {}", mirx_palette_name(state.palette())) },
                    capacity: 24,
                    font_size: 13
                )
                Text (
                    text: ${
                        if state.cropped() {
                            "Region: 8×8 center crop"
                        } else {
                            "Region: 16×16 full frame"
                        }
                    },
                    capacity: 28,
                    font_size: 11,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Row (gap: 6) {
                    Button ("Swap Palette", style: AUDIO_PAD) on Tap { state.next_palette(); }
                    Button (
                        text: ${ if state.cropped() { "Full" } else { "Crop" } },
                        capacity: 8,
                        style: AUDIO_CTRL
                    ) on Tap { state.toggle_crop(); }
                }
            }
        }
    };
}
//~focus-end:mirx-preview

// ── Surface Sizing & Safe Area (docs/surface-sizing.md) ──────────────────────
//~focus-start:surface-scale
#[derive(Default)]
#[model]
struct ScaleDemoState {
    #[observe]
    scale_idx: u8,
    #[observe]
    safe_area: bool,
}

#[model]
impl ScaleDemoState {
    fn next_scale(&mut self) {
        self.scale_idx = (self.scale_idx + 1) % 3;
    }

    fn toggle_safe(&mut self) {
        self.safe_area = !self.safe_area;
    }
}

#[compose]
fn surface_scale_scene(state: model!(ScaleDemoState)) {
    ui! {
        Column (padding: 14, gap: 10, text_color: ColorToken::OnSurface) {
            Stack (
                grow: 1,
                width: Dimension::FULL,
                align: AlignItems::Center,
                justify: JustifyContent::Center,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                border_radius: 10
            ) {
                Column (
                    width: ${ if state.safe_area() { Dimension::percent(82) } else { Dimension::FULL } },
                    height: ${ if state.safe_area() { Dimension::percent(76) } else { Dimension::FULL } },
                    padding: 10,
                    gap: 4,
                    justify: JustifyContent::Center,
                    bg_color: ColorToken::Surface,
                    border: (ColorToken::Primary, 1),
                    border_radius: 7
                ) {
                    Text (
                        text: ${
                            let s = u16::from(state.scale_idx()) + 1;
                            format_args!("Logical 360×240 @ {}× -> {}×{} px", s, 360 * s, 240 * s)
                        },
                        capacity: 40,
                        font_size: 12,
                        text_align: TextAlign::Center
                    )
                    Text (
                        text: ${
                            if state.safe_area() {
                                "SafeArea insets active (82% × 76%)"
                            } else {
                                "SafeArea insets: 0 (edge-to-edge)"
                            }
                        },
                        capacity: 40,
                        font_size: 11,
                        text_align: TextAlign::Center,
                        text_color: ColorToken::OnSurfaceVariant
                    )
                }
            }
            Row (gap: 8) {
                Button (
                    text: ${ format_args!("Scale {}×", u16::from(state.scale_idx()) + 1) },
                    capacity: 12,
                    style: AUDIO_PAD
                ) on Tap { state.next_scale(); }
                Button (
                    text: ${ if state.safe_area() { "Disable SafeArea" } else { "Enable SafeArea" } },
                    capacity: 18,
                    style: AUDIO_CTRL
                ) on Tap { state.toggle_safe(); }
            }
        }
    };
}
//~focus-end:surface-scale

// ── Timing & Frame Budget Probe (docs/timing-diagnostics.md) ─────────────────
//~focus-start:timing-probe
#[derive(Default)]
#[model]
struct TimingProbeState {
    #[observe]
    mode: u8,
    #[observe]
    frame_no: u32,
}

#[model]
impl TimingProbeState {
    fn select(&mut self, mode: u8) {
        self.mode = mode;
        self.frame_no += 1;
    }
}

fn timing_dirty_pct(mode: u8) -> u8 {
    match mode {
        0 => 0,
        1 => 18,
        _ => 62,
    }
}

fn timing_wall_us(mode: u8) -> u16 {
    match mode {
        0 => 0,
        1 => 420,
        _ => 1380,
    }
}

fn timing_probe_label(mode: u8) -> &'static str {
    match mode {
        0 => "Idle -> AutoSuspend eligible",
        1 => "Partial redraw (1 dirty tile)",
        _ => "Coalesced 3× burst (single flush)",
    }
}

#[compose]
fn timing_probe_scene(state: model!(TimingProbeState)) {
    ui! {
        Column (
            padding: 14,
            gap: 10,
            justify: JustifyContent::Center,
            text_color: ColorToken::OnSurface
        ) {
            Row (justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                Text (
                    text: ${ format_args!("{}", timing_probe_label(state.mode())) },
                    capacity: 36,
                    font_size: 12
                )
                Text (
                    text: ${
                        let m = state.mode();
                        format_args!("{} us · {}%", timing_wall_us(m), timing_dirty_pct(m))
                    },
                    capacity: 20,
                    font_size: 11,
                    text_color: ColorToken::OnSurfaceVariant
                )
            }
            ProgressBar (
                frame: (Dimension::FULL, 10),
                border_radius: 5,
                fill_color: ColorToken::Primary,
                value: ${ f32::from(timing_dirty_pct(state.mode())) / 100.0 }
            )
            Row (gap: 6) {
                Button ("Idle (0%)", style: AUDIO_CTRL) on Tap { state.select(0); }
                Button ("Partial", style: AUDIO_PAD) on Tap { state.select(1); }
                Button ("Burst 3×", style: AUDIO_CTRL) on Tap { state.select(2); }
            }
        }
    };
}
//~focus-end:timing-probe

// ── Template Responsive Card (docs/quickstart.md) ────────────────────────────
//~focus-start:template-preview
#[compose]
fn template_preview_scene() {
    let flowing = Signal::new(true);
    let energized = Signal::new(true);
    let (mode_dot, mode_text, mode_write, energy_read, energy_slider, energy_pulse) = (
        flowing.clone(),
        flowing.clone(),
        flowing.clone(),
        energized.clone(),
        energized.clone(),
        energized.clone(),
    );

    ui! {
        Column (
            padding: 14,
            justify: JustifyContent::Center,
            align: AlignItems::Center,
            text_color: ColorToken::OnSurface
        ) {
            Column (
                width: Dimension::FULL,
                max_width: 360,
                padding: 12,
                gap: 8,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                border_radius: 12
            ) {
                Row (align: AlignItems::Center, gap: 8) {
                    View (
                        frame: 8,
                        border_radius: 4,
                        bg_color: ${ if mode_dot.get() { ColorToken::Primary } else { ColorToken::Success } }
                    )
                    Text (
                        text: ${ if mode_text.get() { "MODE: FLOW" } else { "MODE: FOCUS" } },
                        capacity: 14,
                        grow: 1,
                        font_size: 12
                    )
                    Text (
                        text: ${ if energy_read.get() { "READY" } else { "IDLE" } },
                        capacity: 8,
                        font_size: 11,
                        text_color: ColorToken::Primary
                    )
                }
                Slider (
                    frame: (Dimension::FULL, 22),
                    min: Fixed::ZERO,
                    max: Fixed::from_int(100),
                    value: Fixed::from_int(68),
                    track_color: ColorToken::Surface,
                    fill_color: ColorToken::Primary,
                    thumb_color: ColorToken::OnPrimary
                ) on ValueChanged { energy_slider.set(event.new >= Fixed::from_int(35)); }
                Row (gap: 6) {
                    Button ("SWITCH MODE", style: AUDIO_PAD) on Tap { mode_write.update(|v| *v = !*v); }
                    Button (
                        "PULSE",
                        grow: 1,
                        height: 34,
                        border_radius: 8,
                        font_size: 12,
                        normal_color: ColorToken::Surface,
                        pressed_color: ColorToken::Outline,
                        text_color: ColorToken::OnSurface,
                        border: (ColorToken::Outline, 1)
                    ) on Tap { energy_pulse.update(|v| *v = !*v); }
                }
            }
        }
    };
}
//~focus-end:template-preview

// ── Effects, Blur & 3D Transform (docs/effects-3d.md) ────────────────────────
//~focus-start:effects-glass
#[derive(Default)]
#[model]
struct EffectsGlassState {
    #[observe]
    preset: u8,
}

#[model]
impl EffectsGlassState {
    fn cycle(&mut self) {
        self.preset = (self.preset + 1) % 3;
    }
}

fn effects_preset_label(preset: u8) -> &'static str {
    match preset {
        0 => "Blur 6px · Tilt +20°",
        1 => "Blur 12px · Flat 0°",
        _ => "Blur 3px · Tilt -20°",
    }
}

#[compose]
fn effects_glass_scene(state: model!(EffectsGlassState)) {
    ui! {
        Column (padding: 14, gap: 10, text_color: ColorToken::OnSurface) {
            Row (grow: 1, gap: 10, width: Dimension::FULL) {
                Stack (
                    grow: 1,
                    height: Dimension::FULL,
                    align: AlignItems::Center,
                    justify: JustifyContent::Center,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 10,
                    clip_children: true
                ) {
                    Column (width: Dimension::FULL, height: Dimension::FULL) {
                        Row (grow: 1) {
                            View (grow: 1, bg_color: Color::rgb(52, 82, 255))
                            View (grow: 1, bg_color: Color::rgb(207, 67, 43))
                            View (grow: 1, bg_color: Color::rgb(34, 42, 62))
                        }
                        Row (grow: 1) {
                            View (grow: 1, bg_color: Color::rgb(236, 168, 52))
                            View (grow: 1, bg_color: Color::rgb(52, 82, 255))
                            View (grow: 1, bg_color: Color::rgb(207, 67, 43))
                        }
                    }
                    match ${ state.preset() } {
                        0 => {
                            View (
                                frame: (Dimension::percent(76), 54),
                                align: AlignItems::Center,
                                justify: JustifyContent::Center,
                                bg_color: Color::rgba(255, 255, 255, 52),
                                border: (Color::rgba(255, 255, 255, 140), 1),
                                border_radius: 10
                            ) [
                                BackgroundBlur::new(6),
                            ] {
                                Text (
                                    "Blur 6px",
                                    font_size: 12,
                                    text_color: Color::rgb(255, 255, 255)
                                )
                            }
                        }
                        1 => {
                            View (
                                frame: (Dimension::percent(76), 54),
                                align: AlignItems::Center,
                                justify: JustifyContent::Center,
                                bg_color: Color::rgba(255, 255, 255, 62),
                                border: (Color::rgba(255, 255, 255, 140), 1),
                                border_radius: 10
                            ) [
                                BackgroundBlur::new(12),
                            ] {
                                Text (
                                    "Blur 12px",
                                    font_size: 12,
                                    text_color: Color::rgb(255, 255, 255)
                                )
                            }
                        }
                        _ => {
                            View (
                                frame: (Dimension::percent(76), 54),
                                align: AlignItems::Center,
                                justify: JustifyContent::Center,
                                bg_color: Color::rgba(255, 255, 255, 42),
                                border: (Color::rgba(255, 255, 255, 140), 1),
                                border_radius: 10
                            ) [
                                BackgroundBlur::new(3),
                            ] {
                                Text (
                                    "Blur 3px",
                                    font_size: 12,
                                    text_color: Color::rgb(255, 255, 255)
                                )
                            }
                        }
                    }
                }
                Stack (
                    grow: 1,
                    height: Dimension::FULL,
                    align: AlignItems::Center,
                    justify: JustifyContent::Center,
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 10,
                    clip_children: true
                ) {
                    match ${ state.preset() } {
                        0 => {
                            Stack (align: AlignItems::Center, justify: JustifyContent::Center) {
                                View (frame: (118, 58)) [
                                    DropShadow::new(id("tilt_p0"))
                                        .with_blur_radius(10)
                                        .with_offset(0, 8)
                                        .with_color(ColorToken::Shadow)
                                        .with_opacity(95),
                                    WidgetTransform3D(
                                        Transform3D::rotate_y_perspective(Fixed::from_int(20), Fixed::from_int(260)),
                                    ),
                                ]
                                View (
                                    id: "tilt_p0",
                                    frame: (118, 58),
                                    align: AlignItems::Center,
                                    justify: JustifyContent::Center,
                                    bg_color: ColorToken::Primary,
                                    border_radius: 10
                                ) [
                                    WidgetTransform3D(
                                        Transform3D::rotate_y_perspective(Fixed::from_int(20), Fixed::from_int(260)),
                                    ),
                                ] {
                                    Text (
                                        "3D +20°",
                                        font_size: 12,
                                        text_color: ColorToken::OnPrimary
                                    )
                                }
                            }
                        }
                        1 => {
                            Stack (align: AlignItems::Center, justify: JustifyContent::Center) {
                                View (frame: (118, 58)) [
                                    DropShadow::new(id("tilt_p1"))
                                        .with_blur_radius(12)
                                        .with_offset(0, 9)
                                        .with_color(ColorToken::Shadow)
                                        .with_opacity(110),
                                ]
                                View (
                                    id: "tilt_p1",
                                    frame: (118, 58),
                                    align: AlignItems::Center,
                                    justify: JustifyContent::Center,
                                    bg_color: ColorToken::Primary,
                                    border_radius: 10
                                ) {
                                    Text (
                                        "3D Flat 0°",
                                        font_size: 12,
                                        text_color: ColorToken::OnPrimary
                                    )
                                }
                            }
                        }
                        _ => {
                            Stack (align: AlignItems::Center, justify: JustifyContent::Center) {
                                View (frame: (118, 58)) [
                                    DropShadow::new(id("tilt_p2"))
                                        .with_blur_radius(10)
                                        .with_offset(0, 8)
                                        .with_color(ColorToken::Shadow)
                                        .with_opacity(95),
                                    WidgetTransform3D(
                                        Transform3D::rotate_y_perspective(Fixed::from_int(-20), Fixed::from_int(260)),
                                    ),
                                ]
                                View (
                                    id: "tilt_p2",
                                    frame: (118, 58),
                                    align: AlignItems::Center,
                                    justify: JustifyContent::Center,
                                    bg_color: Color::rgb(207, 67, 43),
                                    border_radius: 10
                                ) [
                                    WidgetTransform3D(
                                        Transform3D::rotate_y_perspective(Fixed::from_int(-20), Fixed::from_int(260)),
                                    ),
                                ] {
                                    Text (
                                        "3D -20°",
                                        font_size: 12,
                                        text_color: Color::rgb(255, 255, 255)
                                    )
                                }
                            }
                        }
                    }
                }
            }
            Row (gap: 8, align: AlignItems::Center) {
                Text (
                    text: ${ format_args!("{}", effects_preset_label(state.preset())) },
                    capacity: 24,
                    grow: 1,
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Button ("Next Preset", style: AUDIO_PAD) on Tap { state.cycle(); }
            }
        }
    };
}
//~focus-end:effects-glass

// ── Vector Drawing & Paint Primitives (docs/vector-drawing.md) ───────────────
//~focus-start:vector-paint
static STAR_PATH: Path = path!("M 44 6 L 68 78 L 8 32 L 80 32 L 20 78 Z");
static BOLT_ICON: Path = path!("M 13 2 L 4 14 H 11 L 10 22 L 20 10 H 13 Z");

static GRADIENT_STOPS: &[GradientStop] = &[
    GradientStop {
        offset: MirxFixed::ZERO,
        color: MirxColor::rgb(52, 82, 255),
    },
    GradientStop {
        offset: MirxFixed::ONE,
        color: MirxColor::rgb(207, 67, 43),
    },
];

#[derive(Default)]
#[model]
struct VectorPaintState {
    #[observe]
    even_odd: bool,
    #[observe]
    gradient: bool,
}

#[model]
impl VectorPaintState {
    fn toggle_rule(&mut self) {
        self.even_odd = !self.even_odd;
    }

    fn toggle_paint(&mut self) {
        self.gradient = !self.gradient;
    }
}

#[component]
struct VectorCanvas {
    state: model!(VectorPaintState),
}

#[view(component = VectorCanvas)]
fn vector_canvas_view(state: model!(component.state, watch(even_odd, gradient)), paint: paint!()) {
    let rect = paint.rect();
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: Color::rgb(20, 23, 30),
        radius: Fixed::from_int(10),
        opa: 255,
    });
    let tx = rect.x + (rect.w - Fixed::from_int(88)) / 2;
    let ty = rect.y + (rect.h - Fixed::from_int(84)) / 2;
    let xform = paint.transform().compose(&Transform::translate(tx, ty));
    let fill_paint = if state.gradient {
        Paint::LinearGradient(LinearGradient {
            start: Point::new(0, 0).into(),
            end: Point::new(88, 84).into(),
            stops: std::borrow::Cow::Borrowed(GRADIENT_STOPS),
            spread: SpreadMode::Pad,
            units: GradientUnits::UserSpaceOnUse,
            transform: Transform::IDENTITY.into(),
        })
    } else {
        Paint::Color(MirxColor::rgb(82, 112, 255))
    };
    let rule = if state.even_odd {
        FillRule::EvenOdd
    } else {
        FillRule::NonZero
    };
    paint.draw(&DrawCommand::FillPath {
        path: &STAR_PATH,
        transform: xform,
        paint: &fill_paint,
        opa: 255,
        fill_rule: rule,
    });
    let stroke = Paint::Color(MirxColor::rgb(240, 244, 252));
    paint.draw(&DrawCommand::StrokePath {
        path: &STAR_PATH,
        transform: xform,
        paint: &stroke,
        width: Fixed::from_int(2),
        opa: 220,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        miter_limit: Fixed::from_int(4),
        dash: &[],
    });
}

#[compose]
fn vector_paint_scene(state: model!(VectorPaintState)) {
    let view_state = state.clone();
    ui! {
        Row (padding: 14, gap: 12, align: AlignItems::Center, text_color: ColorToken::OnSurface) {
            View (frame: (116, 108)) [
                VectorCanvas { state: view_state },
            ]
            Column (grow: 1, gap: 8) {
                Row (gap: 6, align: AlignItems::Center) {
                    Icon (path: BOLT_ICON.clone(), frame: 18, color: ColorToken::Primary)
                    Text (
                        text: ${ if state.even_odd() { "FillRule::EvenOdd" } else { "FillRule::NonZero" } },
                        capacity: 22,
                        font_size: 12
                    )
                }
                Text (
                    text: ${ if state.gradient() { "Paint::LinearGradient" } else { "Paint::Color" } },
                    capacity: 24,
                    font_size: 11,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Row (gap: 6) {
                    Button ("FillRule", style: AUDIO_CTRL) on Tap { state.toggle_rule(); }
                    Button ("Gradient", style: AUDIO_PAD) on Tap { state.toggle_paint(); }
                }
            }
        }
    };
}
//~focus-end:vector-paint

// ── Headless Testing & Input Simulation (docs/testing.md) ────────────────────
//~focus-start:sim-testing
#[derive(Default)]
#[model]
struct SimTestState {
    #[observe]
    hits: u32,
    #[observe]
    scripts_run: u32,
}

#[model]
impl SimTestState {
    fn hit(&mut self) {
        self.hits += 1;
    }

    fn record_script(&mut self) {
        self.scripts_run += 1;
    }

    fn reset(&mut self) {
        self.hits = 0;
        self.scripts_run = 0;
    }
}

#[component]
struct SimTarget;

#[event]
fn replay_sim_timeline(
    state: model!(SimTestState),
    targets: query!(Entity; with SimTarget;),
    commands: commands!(),
) {
    let Some(btn) = targets.into_iter().next() else {
        return;
    };
    state.record_script();
    let center = (Dimension::percent(50), Dimension::percent(50));
    commands.insert_resource(SimTimeline::new(vec![
        SimAction::tap(center).on(btn),
        SimAction::wait(220),
        SimAction::tap(center).on(btn),
        SimAction::wait(220),
        SimAction::tap(center).on(btn),
    ]));
}

#[compose]
fn sim_testing_scene(state: model!(SimTestState)) {
    let replay_state = state.clone();
    ui! {
        Column (
            padding: 14,
            gap: 10,
            justify: JustifyContent::Center,
            text_color: ColorToken::OnSurface
        ) {
            Row (
                padding: Padding::hv(12, 10),
                gap: 10,
                align: AlignItems::Center,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                border_radius: 10
            ) {
                Text (
                    text: ${ format_args!("Simulated Hits: {}", state.hits()) },
                    capacity: 28,
                    grow: 1,
                    font_size: 13
                )
                Text (
                    text: ${ format_args!("Scripts: {}", state.scripts_run()) },
                    capacity: 18,
                    font_size: 12,
                    text_color: ColorToken::Primary
                )
            }
            Row (gap: 8) {
                Button ("+1 Target", style: AUDIO_CTRL) [
                    SimTarget,
                ] on Tap { state.hit(); }
                Button ("Replay 3× Tap", style: AUDIO_PAD) on Tap(replay_sim_timeline::callback(replay_state))
                Button ("Reset", style: AUDIO_CTRL) on Tap { state.reset(); }
            }
        }
    };
}
//~focus-end:sim-testing

// ── Resource Pool Cache Hit & Eviction (docs/resources.md) ───────────────────
//~focus-start:resource-pool
struct ResourceLoadCounter(Arc<AtomicU32>);

fn badge_token(idx: u8) -> &'static str {
    match idx {
        0 => "badge/cobalt",
        1 => "badge/amber",
        _ => "badge/emerald",
    }
}

fn badge_status_label(kind: u8) -> &'static str {
    match kind {
        0 => "Cold boot · 2-slot LRU budget",
        1 => "CACHE HIT · zero decode",
        _ => "CACHE MISS · loader ran (LRU)",
    }
}

fn synthesize_badge_texture(token: &str) -> Option<Texture<'static>> {
    let (primary, accent) = match token {
        "badge/cobalt" => ([52u8, 82, 255], [164u8, 196, 255]),
        "badge/amber" => ([224u8, 146, 36], [255u8, 228, 160]),
        "badge/emerald" => ([28u8, 168, 114], [168u8, 244, 210]),
        _ => return None,
    };
    let size = 32usize;
    let mut pixels = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let i = (y * size + x) * 4;
            let dx = x as i32 - 15;
            let dy = y as i32 - 15;
            let r2 = dx * dx + dy * dy;
            let rgb = if r2 <= 42 {
                accent
            } else if r2 <= 160 {
                primary
            } else if ((x / 4) ^ (y / 4)) & 1 == 0 {
                [24, 28, 38]
            } else {
                [34, 40, 54]
            };
            pixels[i] = rgb[0];
            pixels[i + 1] = rgb[1];
            pixels[i + 2] = rgb[2];
            pixels[i + 3] = 255;
        }
    }
    Texture::from_vec(pixels, size as u16, size as u16, ColorFormat::RGBA8888).ok()
}

#[model]
struct ResourcePoolState {
    #[observe]
    active: u8,
    #[observe]
    total_loads: u32,
    #[observe]
    status_kind: u8,
}

#[model]
impl ResourcePoolState {
    fn select(&mut self, idx: u8, total_loads: u32, hit: bool) {
        self.active = idx;
        self.total_loads = total_loads;
        self.status_kind = if hit { 1 } else { 2 };
    }
}

#[event]
fn select_badge_token(
    idx: u8,
    state: model!(ResourcePoolState),
    images: res!(ResourceManager<Texture<'static>>),
    counter: res!(ResourceLoadCounter),
) {
    let before = counter.0.load(Ordering::Relaxed);
    let _ = images.resolve(badge_token(idx));
    let after = counter.0.load(Ordering::Relaxed);
    state.select(idx, after, after == before);
}

#[compose]
fn resource_pool_scene(state: model!(ResourcePoolState)) {
    let s0 = state.clone();
    let s1 = state.clone();
    let s2 = state.clone();
    ui! {
        Row (
            padding: 14,
            gap: 12,
            align: AlignItems::Center,
            text_color: ColorToken::OnSurface
        ) {
            Image (
                src: ${ badge_token(state.active()) },
                frame: 76,
                border_radius: 10
            )
            Column (grow: 1, gap: 6) {
                Text (
                    text: ${ format_args!("{} · decodes: {}", badge_token(state.active()), state.total_loads()) },
                    capacity: 36,
                    font_size: 13
                )
                Text (
                    text: ${ format_args!("{}", badge_status_label(state.status_kind())) },
                    capacity: 34,
                    font_size: 11,
                    text_color: ColorToken::Primary
                )
                Row (gap: 6) {
                    Button ("Cobalt", style: AUDIO_CTRL) on Tap(select_badge_token::callback(0, s0))
                    Button ("Amber", style: AUDIO_CTRL) on Tap(select_badge_token::callback(1, s1))
                    Button ("Emerald", style: AUDIO_PAD) on Tap(select_badge_token::callback(2, s2))
                }
            }
        }
    };
}
//~focus-end:resource-pool

// ── Shared Texture Handle Hot-Swap (docs/shared-textures.md) ─────────────────
//~focus-start:shared-texture-swap
fn build_shared_texture(phase: u32, grid_mode: bool) -> ImageSource {
    let size = 32usize;
    let mut pixels = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let i = (y * size + x) * 4;
            let shift = (phase as usize * 5) & 31;
            let rgb = if grid_mode {
                let gx = (x + shift).is_multiple_of(8);
                let gy = (y + shift).is_multiple_of(8);
                if gx || gy {
                    [78u8, 214, 186]
                } else {
                    [20u8, 28, 36]
                }
            } else {
                let r = (((x + shift) * 8) & 255) as u8;
                let g = (((y + shift) * 6) & 255) as u8;
                let b = (210u8).saturating_sub(((x ^ y) * 4) as u8);
                [r, g, b]
            };
            pixels[i] = rgb[0];
            pixels[i + 1] = rgb[1];
            pixels[i + 2] = rgb[2];
            pixels[i + 3] = 255;
        }
    }
    let texture = Texture::from_vec(pixels, size as u16, size as u16, ColorFormat::RGBA8888)
        .expect("RGBA8888 buffer matches dimensions");
    ImageSource::from(texture)
}

#[model]
struct SharedTextureState {
    #[observe]
    source: ImageSource,
    #[observe]
    grid_mode: bool,
    #[observe]
    generation: u32,
    retained_plasma: ImageSource,
    retained_grid: ImageSource,
}

impl SharedTextureState {
    fn new() -> Self {
        let retained_plasma = build_shared_texture(0, false);
        let retained_grid = build_shared_texture(0, true);
        Self {
            source: retained_plasma.clone(),
            grid_mode: false,
            generation: 1,
            retained_plasma,
            retained_grid,
        }
    }
}

#[model]
impl SharedTextureState {
    fn swap_retained(&mut self) {
        self.grid_mode = !self.grid_mode;
        self.source = if self.grid_mode {
            self.retained_grid.clone()
        } else {
            self.retained_plasma.clone()
        };
    }

    fn publish_fresh(&mut self) {
        self.generation += 1;
        let fresh = build_shared_texture(self.generation, self.grid_mode);
        if self.grid_mode {
            self.retained_grid = fresh.clone();
        } else {
            self.retained_plasma = fresh.clone();
        }
        self.source = fresh;
    }
}

#[compose]
fn shared_texture_swap_scene(state: model!(SharedTextureState)) {
    ui! {
        Row (
            padding: 14,
            gap: 12,
            align: AlignItems::Center,
            text_color: ColorToken::OnSurface
        ) {
            Row (gap: 8, align: AlignItems::FlexEnd) {
                Image (src: ${ state.source() }, frame: 74, border_radius: 10)
                Image (src: ${ state.source() }, frame: 36, border_radius: 6)
            }
            Column (grow: 1, gap: 6) {
                Text (
                    text: ${
                        format_args!(
                            "{} · gen #{}", if state.grid_mode() { "Grid Handle" } else { "Plasma Handle" },
                            state.generation()
                        )
                    },
                    capacity: 30,
                    font_size: 13
                )
                Text (
                    "Two Image views clone one Handle<Texture>",
                    font_size: 11,
                    text_color: ColorToken::OnSurfaceVariant
                )
                Row (gap: 6) {
                    Button ("Swap Handle", style: AUDIO_CTRL) on Tap { state.swap_retained(); }
                    Button ("Publish Fresh", style: AUDIO_PAD) on Tap { state.publish_fresh(); }
                }
            }
        }
    };
}
//~focus-end:shared-texture-swap

use super::motion::indicator_transition;
use mirui::core::model::{ModelHandle, ModelItemId, ModelList};
use mirui::core::persistence::PersistencePlugin;
use mirui::core::reactive::Signal;
use mirui::core::storage::StorageHandle;
use mirui::input::event::scroll::{ScrollConfig, ScrollOffset};
use mirui::prelude::draw::*;
use mirui::prelude::*;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::path::{PathCmd, PathStore};
use mirui::render::scene::{LineCap, LineJoin, Paint};
use mirui::text::{PathCaretGeometry, PathDirection, TextGeometry, TextPath};
use mirui::types::Transform;
use mirui::ui::clipboard::ClipboardFinished;
use mirui::ui::widgets::navigation::{
    self, CreatePage as StackCreatePage, NavigationPath, NavigationStack, PageTransition,
};
use mirui::ui::widgets::page_view::{self, CreatePage as ViewCreatePage, PageView};
use mirui::ui::widgets::{
    Button, Checkbox, FollowBounds, ParagraphStyle, Placeholder, ProgressBar, Slider, Switch, Text,
    TextAlign, TextDocument, TextEditing, TextInput, TextOverflow, TextWrap,
};
use mirui::ui::{Outputs, WidgetTexture};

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
    }
}

// #region mini-window
//~focus-start:mini-window
#[compose]
fn mini_window_scene() {
    ui! {
        Column (
            grow: 1,
            padding: Padding::all(20),
            row_gap: 12,
            text_color: ColorToken::OnSurface
        ) {
            Column (
                height: 64,
                padding: Padding::all(14),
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
            Row (height: 44, column_gap: 10) {
                Column (
                    grow: 1,
                    padding: Padding::all(12),
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 8
                ) {
                    Text ("First row", font_size: 13, height: 20)
                }
                Column (
                    grow: 1,
                    padding: Padding::all(12),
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
            grow: 1,
            padding: Padding::all(20),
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
            padding: Padding::all(6),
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
        Column (grow: 1, padding: Padding::all(16), row_gap: 8, text_color: ColorToken::OnSurface) {
            Row (height: 36, column_gap: 8) {
                TextInput (
                    grow: 1,
                    height: 36,
                    padding: Padding::all(8),
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 8
                ) [
                    TextEditing::new(draft.clone()),
                    Placeholder("Type an item..."),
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
            Column (grow: 1, row_gap: 6, clip_children: true) {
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
            grow: 1,
            padding: Padding::all(20),
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                "Both buttons share #[compose] & the 'pill' stylesheet class",
                height: 20,
                font_size: 13,
                text_color: ColorToken::OnSurfaceVariant
            )
            Row (height: 44, column_gap: 10, align: AlignItems::Center) {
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
            grow: 1,
            padding: Padding::all(20),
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
                    paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
                )
                Text (
                    text: ${ format_args!("Saved: {}", counter.value()) },
                    capacity: 20,
                    grow: 1,
                    font_size: 20,
                    height: 28,
                    paragraph: ParagraphStyle::label().with_align(TextAlign::End)
                )
            }
            Row (height: 40, column_gap: 8) {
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
            grow: 1,
            padding: Padding::all(20),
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
                    paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
                )
                Text (
                    text: ${ format_args!("{} %", gauge.level()) },
                    capacity: 12,
                    grow: 1,
                    font_size: 22,
                    height: 28,
                    paragraph: ParagraphStyle::label().with_align(TextAlign::End)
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
            Row (height: 40, column_gap: 8) {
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
            grow: 1,
            padding: Padding::all(18),
            row_gap: 12,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 34, column_gap: 8, align: AlignItems::Center) {
                Text (
                    text: ${ if deck.compact() { "Compact · 96 px card" } else { "Expanded · 156 px card" } },
                    capacity: 28,
                    grow: 1,
                    min_width: 0,
                    height: 22,
                    font_size: 13,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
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
                padding: Padding::all(14),
                column_gap: 10,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 12
            ) {
                Column (
                    width: ${ Dimension::px(if deck.compact() { 96 } else { 156 }) },
                    height: 76,
                    padding: Padding::all(10),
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
                    padding: Padding::all(10),
                    justify: JustifyContent::SpaceBetween,
                    bg_color: ColorToken::Surface,
                    border_radius: 9
                ) {
                    View (frame: (36, 6), bg_color: ColorToken::Secondary, border_radius: 3)
                    Text (
                        "Flex grow: 1.0",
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
            grow: 1,
            padding: Padding::all(20),
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                "Tap any pill — FollowBounds retargets mid-flight",
                height: 22,
                font_size: 13,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
            )
            Row (
                height: 52,
                padding: Padding::all(5),
                column_gap: 6,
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
                    border_width: 2,
                    border_color: ColorToken::Primary,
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
                paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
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
            grow: 1,
            padding: Padding::all(18),
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                "Custom #[view] — tap any tile to cycle stroke & pigment",
                height: 20,
                font_size: 13,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
            )
            Row (
                grow: 1,
                justify: JustifyContent::SpaceEvenly,
                align: AlignItems::Center,
                column_gap: 12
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
            grow: 1,
            padding: Padding::all(16),
            row_gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, column_gap: 6, align: AlignItems::Center) {
                Text (
                    text: ${ format_args!("+{} px", route.offset()) },
                    capacity: 16,
                    grow: 1,
                    min_width: 0,
                    height: 22,
                    font_size: 13,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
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
                    position: Position::Absolute,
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
            padding: Padding::all(10),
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
            grow: 1,
            padding: Padding::all(16),
            row_gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 32, column_gap: 6, align: AlignItems::Center) {
                scroll_button ("Top (#1)", id("scroll_list"), 0, false)
                scroll_button ("Middle (#4)", id("scroll_list"), 132, false)
                scroll_button ("Bottom (#7)", id("scroll_list"), 264, true)
            }
            Column (
                id: "scroll_list",
                grow: 1,
                min_height: 0,
                padding: Padding::all(8),
                row_gap: 6,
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
            grow: 1,
            padding: Padding::all(18),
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
                padding: Padding::all(14),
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
            grow: 1,
            padding: Padding::all(16),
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
                    position: Position::Absolute,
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
            grow: 1,
            padding: Padding::all(16),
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
                    position: Position::Absolute,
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
            grow: 1,
            padding: Padding::all(16),
            row_gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, column_gap: 6, align: AlignItems::Center) {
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
                    paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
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
                    position: Position::Absolute,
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
            grow: 1,
            padding: Padding::all(16),
            row_gap: 10,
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
                    position: Position::Absolute,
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
            grow: 1,
            padding: Padding::all(16),
            row_gap: 10,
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
                    position: Position::Absolute,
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
            grow: 1,
            padding: Padding::all(16),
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
                    position: Position::Absolute,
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
                                    Some(
                                        PathCmd::QuadTo { ctrl, .. },
                                    ) if ctrl.y < Fixed::from_int(40) => 92,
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
            grow: 1,
            padding: Padding::all(16),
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
                    position: Position::Absolute,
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
            grow: 1,
            padding: Padding::all(16),
            row_gap: 10,
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, column_gap: 6, align: AlignItems::Center) {
                Text (
                    text: ${ format_args!("Submits: {}", form.submissions()) },
                    capacity: 24,
                    grow: 1,
                    height: 20,
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant,
                    paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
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
                width: Dimension::FULL,
                height: 38,
                padding: Padding::all(9),
                font_size: 14,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 8,
                border_width: 1,
                border_color: ColorToken::Outline
            ) [
                Placeholder("Primary SearchEditor"),
            ] on TextEditing::Submitted { form.submit(); }
            TextInput (
                frame: (Dimension::FULL, 38),
                padding: Padding::all(9),
                font_size: 14,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 8,
                border_width: 1,
                border_color: ColorToken::Outline
            ) [
                TextEditing::new(form.query()),
                Placeholder("Mirror TextInput (independent caret)"),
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
            grow: 1,
            padding: Padding::all(14),
            row_gap: 8,
            bg_color: ColorToken::SurfaceVariant,
            border_radius: 10
        ) {
            Text ("Pushed · Devices", height: 22, font_size: 15, text_color: ColorToken::Primary)
            Row (height: 34, column_gap: 8) {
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
            grow: 1,
            padding: Padding::all(14),
            row_gap: 8,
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
            Row (height: 34, column_gap: 8) {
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
            grow: 1,
            padding: Padding::all(18),
            row_gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                text: ${ format_args!("Stack depth: {}", path.len()) },
                capacity: 24,
                height: 20,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
            )
            NavigationStack (
                path: path.clone(),
                grow: 1,
                transition: if reduced {
                    PageTransition::None
                } else {
                    PageTransition::slide(mirui::anim::SMOOTH)
                }
            ) {
                Column (
                    grow: 1,
                    padding: Padding::all(14),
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
                grow: 1,
                padding: Padding::all(16),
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
                grow: 1,
                padding: Padding::all(16),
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
                grow: 1,
                padding: Padding::all(16),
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
            grow: 1,
            padding: Padding::all(18),
            row_gap: 10,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 32, column_gap: 6) {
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
                grow: 1,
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
            grow: 1,
            padding: Padding::all(16),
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
    grow: 1,
    padding: Padding::all(18),
    justify: JustifyContent::SpaceBetween,
    text_color: ColorToken::OnSurface
    ) {
                Text (
                    "Drag the bottom-right grip to cross 320 px",
                    height: 28,
                    font_size: @width {
                        if width < Fixed::from_int(320) { 13_u16 } else { 18_u16 }
                    },
                    text_color: ColorToken::Primary
                )
                View (
    id: "stage",
    frame: (Dimension::FULL, 44),
    padding: Padding::all(12),
    bg_color: ColorToken::Secondary,
    border_radius: 8
    ) {
                    Text ("#stage (100% width)", height: 20, font_size: 13, text_color: ColorToken::OnSecondary)
                }
                View (
                    width: @id(stage).width { stage.width / 2 },
                    height: 36,
                    padding: Padding::all(8),
                    bg_color: ColorToken::SurfaceVariant,
                    border_radius: 8
                ) {
                    Text ("@id(stage).width / 2", height: 20, font_size: 12)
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
            grow: 1,
            padding: Padding::all(16),
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, column_gap: 6, align: AlignItems::Center) {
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
                    position: Position::Absolute,
                    left: ${ i32::from(probe.rect().0) },
                    top: ${ i32::from(probe.rect().1) },
                    width: ${ Dimension::px(i32::from(probe.rect().2)) },
                    height: ${ Dimension::px(i32::from(probe.rect().3)) },
                    padding: Padding::all(6),
                    bg_color: ColorToken::Secondary,
                    border_width: 2,
                    border_color: ColorToken::Primary,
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
                paragraph: ParagraphStyle::label().with_align(TextAlign::Start)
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
            grow: 1,
            padding: Padding::all(16),
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, column_gap: 8, align: AlignItems::Center) {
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
                padding: Padding::all(10),
                column_gap: 8,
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
                    padding: Padding::all(10),
                    bg_color: ColorToken::Secondary,
                    border_radius: 8,
                    clip_children: true
                ) {
                    View (
                        position: Position::Absolute,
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
}

#[compose]
fn controls_gallery_scene(deck: model!(ControlDeck)) {
    ui! {
        Column (
            grow: 1,
            padding: Padding::all(16),
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            Row (height: 30, column_gap: 10, align: AlignItems::Center) {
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
            Text (
                text: ${
                    format_args!(
                        "Bus: {} · Peak guard: {}", if deck.armed() { "ARMED" } else { "MUTED" }, if
                        deck.limiter() { "ON" } else { "BYPASS" }
                    )
                },
                capacity: 48,
                height: 18,
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant
            )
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
        Row (height: 30, column_gap: 6, align: AlignItems::Center) {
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
            grow: 1,
            padding: Padding::all(16),
            justify: JustifyContent::SpaceBetween,
            text_color: ColorToken::OnSurface
        ) {
            TextInput (
                id: "clip_editor",
                height: 36,
                padding: Padding::all(9),
                font_size: 13
            ) [
                TextEditing::new(bench.doc()),
                Placeholder("Type or select text..."),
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
            grow: 1,
            padding: Padding::all(16),
            column_gap: 12,
            align: AlignItems::Center,
            text_color: ColorToken::OnSurface
        ) {
            Column (
                id: "source_card",
                grow: 1,
                height: 112,
                padding: Padding::all(12),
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

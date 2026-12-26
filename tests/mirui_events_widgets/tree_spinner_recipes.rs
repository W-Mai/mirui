#[cfg(feature = "tui")]
use mirui::core::model::SharedValue;
#[cfg(feature = "tui")]
use mirui::input::event::focus::focus_entity;
#[cfg(feature = "tui")]
use mirui::input::event::input::{InputEvent, KeyModifiers, PhysicalKey};
use mirui::prelude::*;
use mirui::surface::FramebufferAccess;
#[cfg(feature = "tui")]
use mirui::surface::MemoryTuiSurface;
use mirui::ui::ComputedRect;
#[cfg(feature = "tui")]
use mirui::ui::widgets::ListItem;
#[cfg(feature = "tui")]
use mirui::ui::widgets::lazy_list::CreateCell;
use mirui::ui::widgets::{TextDocument, TextEditing, TreeNavAction};

#[cfg(feature = "tui")]
fn press_key<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, physical: PhysicalKey) {
    app.send_input(InputEvent::Key {
        code: 0,
        physical: Some(physical),
        pressed: true,
        repeat: Some(false),
        modifiers: Some(KeyModifiers::default()),
    });
    app.send_input(InputEvent::Key {
        code: 0,
        physical: Some(physical),
        pressed: false,
        repeat: Some(false),
        modifiers: Some(KeyModifiers::default()),
    });
}

struct SampleTree {
    expanded: [bool; 5],
}

impl TreeSource for SampleTree {
    fn root_count(&self) -> usize {
        2
    }
    fn root_at(&self, index: usize) -> TreeNodeId {
        match index {
            0 => TreeNodeId(0),
            _ => TreeNodeId(4),
        }
    }
    fn child_count(&self, id: TreeNodeId) -> usize {
        match id.0 {
            0 => 2, // children: 1 (folder), 3 (file)
            1 => 1, // child: 2 (nested file)
            _ => 0,
        }
    }
    fn child_at(&self, id: TreeNodeId, index: usize) -> TreeNodeId {
        match (id.0, index) {
            (0, 0) => TreeNodeId(1),
            (0, 1) => TreeNodeId(3),
            (1, 0) => TreeNodeId(2),
            _ => TreeNodeId(0),
        }
    }
    fn is_expanded(&self, id: TreeNodeId) -> bool {
        self.expanded[id.0 as usize]
    }
}

#[test]
fn tree_projection_guides_mask_and_left_right_navigation() {
    let mut tree = SampleTree {
        expanded: [true, true, false, false, false],
    };
    let mut proj = TreeProjection::with_capacity(8);
    proj.rebuild(&tree);
    assert_eq!(proj.len(), 5);
    assert_eq!(
        proj.rows()
            .iter()
            .map(|r| (r.id.0, r.depth))
            .collect::<Vec<_>>(),
        vec![(0, 0), (1, 1), (2, 2), (3, 1), (4, 0)]
    );

    // Node 2 (depth 2, is_last=true, under non-last parent 1 at depth 1) must have ancestor guide at level 0!
    let mut buf = [0u8; 64];
    let prefix_2 = proj.get(2).unwrap().format_tui_prefix(&mut buf).to_string();
    assert_eq!(prefix_2, "│ └─• ");

    // Node 1 (depth 1, has children, expanded, not last) => "├─▾ "
    let prefix_1 = proj.get(1).unwrap().format_tui_prefix(&mut buf).to_string();
    assert_eq!(prefix_1, "├─▾ ");

    // Navigation: Right on expanded node 1 focuses its first child (row 2).
    assert_eq!(proj.nav_right(1), TreeNavAction::FocusRow(2));
    // Left on leaf node 2 jumps to parent (row 1).
    assert_eq!(proj.nav_left(2), TreeNavAction::FocusRow(1));
    // Left on expanded node 1 requests Collapse(1).
    assert_eq!(proj.nav_left(1), TreeNavAction::Collapse(TreeNodeId(1)));

    // Collapse node 1 and rebuild -> node 2 hides, Right on node 1 requests Expand(1)!
    tree.expanded[1] = false;
    proj.rebuild(&tree);
    assert_eq!(proj.len(), 4);
    assert_eq!(proj.nav_right(1), TreeNavAction::Expand(TreeNodeId(1)));
}

#[cfg(feature = "tui")]
#[model]
struct TreeNavLog {
    #[observe]
    expands: u32,
    #[observe]
    collapses: u32,
    #[observe]
    last_idx: i32,
}

#[cfg(feature = "tui")]
#[model]
impl TreeNavLog {
    fn on_expand(&mut self, idx: u32) {
        self.expands += 1;
        self.last_idx = idx as i32;
    }
    fn on_collapse(&mut self, idx: u32) {
        self.collapses += 1;
        self.last_idx = idx as i32;
    }
}

#[cfg(feature = "tui")]
#[compose]
fn tree_list_row(item: model!(ListItem)) -> Entity {
    ui! {
        Row (height: 1) {
            TreeGuides (
                depth: if item.index() == 0 { 0 } else { 1 },
                has_children: item.index() == 0,
                expanded: true,
                is_last: item.index() == 2,
                guides_mask: 0u64
            )
            Text (${ format!("Node {}", item.index()) })
        }
    }
}

#[cfg(feature = "tui")]
#[event]
fn make_tree_row(event: event!(CreateCell)) -> Entity {
    ui! {
        tree_list_row (event.item.clone())
    }
}

#[cfg(feature = "tui")]
#[test]
fn tree_guides_and_navigation_render_in_tui_and_emit_expand_collapse() {
    let mut app = App::new(MemoryTuiSurface::new(24, 5));
    let log = app
        .add_model(TreeNavLog {
            expands: 0,
            collapses: 0,
            last_idx: -1,
        })
        .finish();
    let log_exp = log.share();
    let log_col = log.share();

    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            LazyList (
                id: "tree",
                width: 24,
                height: 5,
                items: 3u32,
                item_extent: Fixed::ONE
            ) [
                Focusable,
                ListSelection::single().with_active(Some(ListKey::Index(0))),
                TreeNavigation::new(),
            ]
                on CreateCell(make_tree_row::callback())
                on TreeExpandRequested { log_exp.on_expand(event.index); }
                on TreeCollapseRequested { log_col.on_collapse(event.index); }
        }
    });
    app.render().unwrap();
    app.render().unwrap();

    // Row 0 = "▾ Node 0", Row 1 = "├─• Node 1", Row 2 = "└─• Node 2".
    let row0: String = (0..12)
        .map(|c| {
            app.backend
                .grid()
                .get(c, 0)
                .map_or(" ", |cell| cell.symbol())
        })
        .collect();
    let row2: String = (0..12)
        .map(|c| {
            app.backend
                .grid()
                .get(c, 2)
                .map_or(" ", |cell| cell.symbol())
        })
        .collect();
    assert!(
        row0.contains('▾'),
        "Expected expanded chevron in row 0, got: {row0:?}"
    );
    assert!(
        row2.contains('└') && row2.contains('─'),
        "Expected box guide in row 2, got: {row2:?}"
    );

    let tree_entity = app.world.find_by_id("tree").unwrap();
    assert!(focus_entity(&mut app.world, tree_entity));
    press_key(&mut app, PhysicalKey::ArrowRight);
    assert_eq!(log.expands(), 1);
    assert_eq!(log.last_idx(), 0);
    press_key(&mut app, PhysicalKey::ArrowLeft);
    assert_eq!(log.collapses(), 1);
}

#[test]
fn spinner_advances_braille_in_tui_and_draws_arc_in_gui() {
    // 1. TUI Braille spinner advances cleanly on manual MonoClock.
    #[cfg(feature = "tui")]
    {
        let mut tui_app = App::new(MemoryTuiSurface::new(10, 3));
        tui_app.world.insert_resource(MonoClock::manual(0));
        let root = tui_app.spawn_root().id();
        tui_app.compose(root, |cx| {
            ui! {
                Row () {
                    Spinner (id: "sp", period_ms: 1000u32)
                }
            }
        });
        tui_app.render().unwrap();
        let sp = tui_app.world.find_by_id("sp").unwrap();
        let sp_rect = tui_app.world.get::<ComputedRect>(sp).unwrap().0;
        assert_eq!(sp_rect.w, Fixed::ONE);
        assert_eq!(sp_rect.h, Fixed::ONE);
        let sym0 = tui_app
            .backend
            .grid()
            .get(0, 0)
            .unwrap()
            .symbol()
            .to_string();
        assert_eq!(sym0, "⠋");

        // Advance 300ms -> frame index 3 ('⠸')!
        tui_app
            .world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(300);
        tui_app.update_tick();
        tui_app.render().unwrap();
        let sym3 = tui_app
            .backend
            .grid()
            .get(0, 0)
            .unwrap()
            .symbol()
            .to_string();
        assert_eq!(sym3, "⠸");
    }

    // 2. GUI arc spinner renders visible pixels and sizes to lh x lh.
    let mut gui_app = App::headless(64, 64);
    gui_app
        .world
        .insert_resource(MonoClock::manual(100_000_000));
    let gui_root = gui_app.spawn_root().id();
    gui_app.compose(gui_root, |cx| {
        ui! {
            Row () {
                Spinner (id: "gsp")
            }
        }
    });
    gui_app.render().unwrap();
    let gsp = gui_app.world.find_by_id("gsp").unwrap();
    let g_rect = gui_app.world.get::<ComputedRect>(gsp).unwrap().0;
    assert!(
        g_rect.w >= Fixed::from_int(8) && g_rect.w == g_rect.h,
        "GUI Spinner must size to square >= 8px, got {g_rect:?}"
    );
    let tex = gui_app.backend.framebuffer();
    let pixel_view = tex.read_pixels().unwrap();
    let pixels = pixel_view.bytes();
    let bg = &pixels[pixels.len() - 4..];
    let non_bg = pixels.chunks_exact(4).filter(|px| *px != bg).count();
    assert!(
        non_bg > 8,
        "GUI Spinner must draw visible arc pixels, got {non_bg}"
    );
}

#[cfg(feature = "tui")]
#[test]
fn text_input_auto_grow_expands_from_min_to_max_lines_then_scrolls() {
    let mut app = App::new(MemoryTuiSurface::new(20, 10));
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (width: 20, height: 10) {
                TextInput (id: "prompt", width: 10, lines: 1, max_rows: 4)
            }
        }
    });
    let prompt = app.world.find_by_id("prompt").unwrap();

    // Empty / 1-line text -> height == 1 row (min_lines).
    app.render().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(prompt).unwrap().0.h,
        Fixed::from_int(1)
    );

    // 3 explicit lines -> grows cleanly to 3 rows!
    app.world
        .get_mut::<TextEditing>(prompt)
        .unwrap()
        .set_text("line1\nline2\nline3")
        .unwrap();
    app.world.mark_subtree_dirty(prompt);
    app.render().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(prompt).unwrap().0.h,
        Fixed::from_int(3)
    );
    assert!(
        app.backend.row_text(0).contains("line1")
            && app.backend.row_text(1).contains("line2")
            && app.backend.row_text(2).contains("line3"),
        "Auto-grown 3-row TextInput must paint all 3 lines (not clip to initial lines=1), got:\n{}",
        app.backend.to_plain_text()
    );

    // 6 lines -> clamps cleanly at max_lines = 4 rows (internal vertical scroll)!
    app.world
        .get_mut::<TextEditing>(prompt)
        .unwrap()
        .set_text("1\n2\n3\n4\n5\n6")
        .unwrap();
    app.world.mark_subtree_dirty(prompt);
    app.render().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(prompt).unwrap().0.h,
        Fixed::from_int(4)
    );

    // Shrink back to 1 short line -> collapses cleanly back to 1 row!
    app.world
        .get_mut::<TextEditing>(prompt)
        .unwrap()
        .set_text("hi")
        .unwrap();
    app.world.mark_subtree_dirty(prompt);
    app.render().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(prompt).unwrap().0.h,
        Fixed::from_int(1)
    );
}

#[test]
fn picker_and_toast_recipes_work_deterministically() {
    // Fuzzy PickerFilter ranks prefix / word-boundary / camelCase matches highest.
    let files = [
        "src/ui/widgets/button.rs",
        "src/ui/widgets/split_pane.rs",
        "src/ui/widgets/scrollbar.rs",
        "src/ui/widgets/spinner.rs",
    ];
    let mut filter = PickerFilter::with_capacity(8);
    filter.filter("sp", files);
    assert_eq!(filter.len(), 2);
    // "split_pane" has 's' and 'p' at word boundary AND consecutive -> ranks alongside "spinner".
    let matched: Vec<&str> = (0..filter.len())
        .map(|i| files[filter.source_index(i).unwrap()])
        .collect();
    assert!(matched.contains(&"src/ui/widgets/split_pane.rs"));
    assert!(matched.contains(&"src/ui/widgets/spinner.rs"));

    // ToastTone::Success uses ColorToken::Success.
    assert_eq!(
        ToastTone::Success.accent_color(),
        ThemedColor::Token(ColorToken::Success)
    );

    // ToastQueue caps max_visible and expires across u32::MAX wraparound cleanly.
    let mut toasts = ToastQueue::new(2);
    let id1 = toasts.push(ToastTone::Info, "Booted", 100, 500);
    let _id2 = toasts.push(ToastTone::Success, "Saved", 200, 1000);
    assert_eq!(toasts.entries().len(), 2);
    assert!(!toasts.expire(500));
    assert!(toasts.expire(600)); // id1 expired at exact boundary 600
    assert_eq!(toasts.entries().len(), 1);
    assert!(!toasts.dismiss(id1));

    // Verify wrap-safe expiry across u32::MAX -> 0 boundary.
    let mut wrap_toasts = ToastQueue::new(2);
    wrap_toasts.push(ToastTone::Warning, "Wrap", u32::MAX - 50, 100);
    assert!(!wrap_toasts.expire(u32::MAX - 10));
    assert!(!wrap_toasts.expire(10));
    assert!(wrap_toasts.expire(49));
    assert!(wrap_toasts.is_empty());
}

#[test]
fn tree_guides_renders_indent_lines_and_chevron_in_gui() {
    let mut app = App::headless(120, 32);
    let bg = Color::rgb(12, 14, 18);
    let guide_color = Color::rgb(250, 200, 60);
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Row (width: 120, height: 32, bg_color: bg) {
                TreeGuides (
                    id: "gguides",
                    depth: 2,
                    has_children: true,
                    expanded: true,
                    is_last: false,
                    guides_mask: 0b11u64,
                    color: guide_color
                )
            }
        }
    });
    app.render().unwrap();

    let guides = app.world.find_by_id("gguides").unwrap();
    let rect = app.world.get::<ComputedRect>(guides).unwrap().0;
    assert!(rect.w > Fixed::ZERO && rect.h >= Fixed::from_int(8));

    let fb = app.backend.framebuffer();
    let px = fb.read_pixels().unwrap();
    let non_bg = px
        .bytes()
        .chunks_exact(4)
        .filter(|c| c[0] != bg.r || c[1] != bg.g || c[2] != bg.b)
        .count();
    assert!(
        non_bg > 8,
        "GUI TreeGuides must paint visible indent lines and chevron pixels, got {non_bg}"
    );
}

#[test]
fn text_input_auto_grow_expands_and_scrolls_in_gui() {
    let mut app = App::headless(160, 120);
    let doc = app.add_model(TextDocument::new()).finish();
    let editing = TextEditing::new(doc.clone()).with_capacity(128).unwrap();
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Column (width: 160, height: 120) {
                TextInput (id: "gprompt", width: 80, lines: 1, max_rows: 3) [
                    editing,
                ]
            }
        }
    });
    app.render().unwrap();

    let prompt = app.world.find_by_id("gprompt").unwrap();
    let h1 = app.world.get::<ComputedRect>(prompt).unwrap().0.h;

    app.world
        .get_mut::<TextEditing>(prompt)
        .unwrap()
        .set_text("line 1\nline 2")
        .unwrap();
    app.render().unwrap();
    let h2 = app.world.get::<ComputedRect>(prompt).unwrap().0.h;
    assert!(h2 > h1, "2-line GUI TextInput must grow: h1={h1}, h2={h2}");

    app.world
        .get_mut::<TextEditing>(prompt)
        .unwrap()
        .set_text("line 1\nline 2\nline 3")
        .unwrap();
    app.render().unwrap();
    let h3 = app.world.get::<ComputedRect>(prompt).unwrap().0.h;
    assert!(h3 > h2, "3-line GUI TextInput must grow: h2={h2}, h3={h3}");

    app.world
        .get_mut::<TextEditing>(prompt)
        .unwrap()
        .set_text("line 1\nline 2\nline 3\nline 4\nline 5")
        .unwrap();
    app.render().unwrap();
    let rect5 = app.world.get::<ComputedRect>(prompt).unwrap().0;
    assert_eq!(rect5.h, h3, "GUI TextInput must clamp height at max_rows=3");
    // Caret on line 5 stays scrolled inside the 3-line viewport box!
    let caret =
        TextEditing::caret_rect(&app.world, prompt).expect("caret_rect must exist after layout");
    assert!(
        caret.y >= rect5.y && caret.y < rect5.y + rect5.h,
        "Scrolled 5-line GUI TextInput caret must remain inside clamped rect: caret={caret:?}, rect={rect5:?}"
    );
    // Shrink back to 1 line -> height collapses cleanly back to h1!
    app.world
        .get_mut::<TextEditing>(prompt)
        .unwrap()
        .set_text("short")
        .unwrap();
    app.render().unwrap();
    assert_eq!(app.world.get::<ComputedRect>(prompt).unwrap().0.h, h1);
}

#[cfg(feature = "tui")]
const PICKER_ITEMS: [&str; 4] = [
    "src/button.rs",
    "src/split_pane.rs",
    "src/scrollbar.rs",
    "src/spinner.rs",
];

#[cfg(feature = "tui")]
#[model]
struct RecipeAppState {
    #[observe]
    match_count: u32,
    #[observe]
    activated: String,
    #[observe]
    dialog_open: bool,
    #[observe]
    confirmed: bool,
    #[observe]
    toast_count: usize,
    filter: PickerFilter,
    toasts: ToastQueue,
}

#[cfg(feature = "tui")]
#[model]
impl RecipeAppState {
    fn set_query(&mut self, query: &str) {
        self.filter.filter(query, PICKER_ITEMS);
        self.match_count = self.filter.len() as u32;
    }

    fn label_for(&self, visible_row: u32) -> String {
        self.filter
            .source_index(visible_row as usize)
            .and_then(|idx| PICKER_ITEMS.get(idx))
            .copied()
            .unwrap_or("")
            .to_string()
    }

    fn activate_row(&mut self, visible_row: u32, now_ms: u32) {
        let name = self.label_for(visible_row);
        self.activated = name.clone();
        self.toasts.push(ToastTone::Success, name, now_ms, 500);
        self.toast_count = self.toasts.entries().len();
    }

    fn expire_toasts(&mut self, now_ms: u32) {
        if self.toasts.expire(now_ms) {
            self.toast_count = self.toasts.entries().len();
        }
    }

    fn open_dialog(&mut self) {
        self.dialog_open = true;
    }

    fn confirm_dialog(&mut self) {
        self.confirmed = true;
        self.dialog_open = false;
    }
}

#[cfg(feature = "tui")]
#[compose]
fn picker_cell(item: model!(ListItem), state: model!(RecipeAppState)) -> Entity {
    ui! {
        Row (height: 1) {
            Text (${ state.label_for(item.index()) })
        }
    }
}

#[cfg(feature = "tui")]
#[event]
fn make_picker_cell(state: model!(RecipeAppState), event: event!(CreateCell)) -> Entity {
    ui! {
        picker_cell (event.item.clone(), state.clone())
    }
}

#[cfg(feature = "tui")]
#[test]
fn picker_toast_and_dialog_recipes_run_interactively_in_real_app() {
    let mut app = App::new(MemoryTuiSurface::new(40, 12));
    app.world.insert_resource(MonoClock::manual(100_000_000)); // 100ms

    let mut initial_filter = PickerFilter::with_capacity(8);
    initial_filter.filter("", PICKER_ITEMS);
    let state = app
        .add_model(RecipeAppState {
            match_count: initial_filter.len() as u32,
            activated: String::new(),
            dialog_open: false,
            confirmed: false,
            toast_count: 0,
            filter: initial_filter,
            toasts: ToastQueue::new(3),
        })
        .finish();
    let main_root = app.spawn_root().id();
    let s_list = state.share();
    let s_toast = state.share();
    let s_cb = state.share();
    let s_act = state.share();
    app.compose(main_root, move |cx| {
        ui! {
            Column (width: 40, height: 12) {
                LazyList (
                    id: "picker_list",
                    width: 40,
                    height: 6,
                    items: ${ s_list.match_count() },
                    item_extent: 1
                ) [
                    Focusable,
                    ListSelection::single().with_active(Some(ListKey::Index(0))),
                ]
                    on CreateCell(make_picker_cell::callback(s_cb.clone()))
                    on ListActivated { s_act.activate_row(event.index, 100); }
                Text (${ format!("toasts:{}", s_toast.toast_count()) })
            }
        }
    });

    let top_root = app.spawn_layer(AppLayer::Top).id();
    let s_dlg = state.share();
    let s_confirm = state.share();
    app.compose(top_root, move |cx| {
        ui! {
            if ${ s_dlg.dialog_open() } {
                Column (width: 30, height: 6, border: (ColorToken::Error, 1)) [
                    FocusScope::modal(),
                ] {
                    Text ("Confirm Action")
                    Button (id: "dlg_confirm", text: "Proceed") [
                        Focusable,
                    ] on Tap { s_confirm.confirm_dialog(); }
                }
            }
        }
    });
    app.render().unwrap();

    // Filter down to "sp" (split_pane.rs + spinner.rs) and press Enter on focused list!
    state.set_query("sp");
    app.render().unwrap();
    assert_eq!(state.match_count(), 2);

    let list = app.world.find_by_id("picker_list").unwrap();
    assert!(focus_entity(&mut app.world, list));
    press_key(&mut app, PhysicalKey::Enter);
    app.render().unwrap();
    assert!(!state.activated().is_empty());
    assert_eq!(state.toast_count(), 1);
    assert!(app.backend.to_plain_text().contains("toasts:1"));

    // Expire toast past TTL (100 + 500 = 600ms).
    state.expire_toasts(700);
    app.render().unwrap();
    assert_eq!(state.toast_count(), 0);
    assert!(app.backend.to_plain_text().contains("toasts:0"));

    // Open modal DialogSpec overlay on AppLayer::Top and click confirm button!
    state.open_dialog();
    app.render().unwrap();
    let confirm_btn = app.world.find_by_id("dlg_confirm").unwrap();
    let r = app.world.get::<ComputedRect>(confirm_btn).unwrap().0;
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: r.x + Fixed::ONE,
        y: r.y,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: r.x + Fixed::ONE,
        y: r.y,
    });
    app.render().unwrap();
    assert!(state.confirmed());
    assert!(!state.dialog_open());
}

#[cfg(feature = "tui")]
#[test]
fn tree_navigation_supports_model_list_items_and_spinner_skips_hidden_and_sub_interval() {
    use mirui::core::model::ModelList;
    use mirui::ecs::time::MonoClock;
    use mirui::ui::Hidden;
    use mirui::ui::widgets::ListItems;

    #[model]
    #[derive(Default)]
    struct TreeItemRow {
        #[observe]
        label: String,
    }
    #[model]
    impl TreeItemRow {}

    #[model]
    struct TreeNavLog {
        #[observe]
        expanded: u32,
        #[observe]
        collapsed: u32,
    }
    #[model]
    impl TreeNavLog {
        fn on_expand(&mut self, idx: u32) {
            self.expanded = idx + 1;
        }
        fn on_collapse(&mut self, idx: u32) {
            self.collapsed = idx + 1;
        }
    }

    let mut list = ModelList::bounded(8);
    let _ = list.try_push(TreeItemRow {
        label: String::from("root"),
    });
    let _ = list.try_push(TreeItemRow {
        label: String::from("child"),
    });

    let mut app = App::new(MemoryTuiSurface::new(30, 8));
    app.world.insert_resource(MonoClock::manual(0));
    let rows = app.add_model(list).finish();
    let st = app
        .add_model(TreeNavLog {
            expanded: 0,
            collapsed: 0,
        })
        .finish();
    let list_items: ListItems = rows.clone().into();
    let first_id = rows.entries().next().unwrap().0;
    let s2 = st.share();
    let s3 = st.share();
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Column (width: 30, height: 8) {
                LazyList (
                    id: "model_tree",
                    width: 24,
                    height: 4,
                    items: list_items.clone(),
                    item_extent: 1
                ) [
                    Focusable,
                    ListSelection::single().with_active(Some(ListKey::Item(first_id))),
                    TreeNavigation,
                ]
                    on CreateCell {
                        ui! {
                            Text ("row", height: 1)
                        }
                    }
                    on TreeExpandRequested { s2.on_expand(event.index); }
                    on TreeCollapseRequested { s3.on_collapse(event.index); }
                Spinner (id: "tui_spin", active: true)
            }
        }
    });
    app.render().unwrap();

    // 1. TreeNavigation on ModelList (`ListKey::Item`) resolves active index 0!
    let tree = app.world.find_by_id("model_tree").unwrap();
    assert!(focus_entity(&mut app.world, tree));
    press_key(&mut app, PhysicalKey::ArrowRight);
    press_key(&mut app, PhysicalKey::ArrowLeft);
    app.render().unwrap();
    assert_eq!(
        st.expanded(),
        1,
        "TreeNavigation must emit expand for index 0"
    );
    assert_eq!(
        st.collapsed(),
        1,
        "TreeNavigation must emit collapse for index 0"
    );

    // 2. Sub-interval 10ms tick (< 80ms frame period) must NOT invalidate or flush TUI cell Spinner!
    app.tick(); // sync SpinnerClock at t=0
    app.backend.clear_ansi_output();
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(10);
    app.tick();
    assert!(
        app.backend.ansi_output().is_empty(),
        "TUI cell Spinner must not redraw on sub-interval 10ms tick"
    );

    // Advance 100ms (> 80ms interval): visible TUI spinner invalidates and flushes new Braille glyph!
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(100);
    app.tick();
    assert!(
        !app.backend.ansi_output().is_empty(),
        "Visible TUI Spinner must redraw once frame_char advances"
    );

    // 3. Hidden Spinner must never trigger dirty repaints even past interval!
    let mut hidden_app = App::new(MemoryTuiSurface::new(10, 4));
    hidden_app.world.insert_resource(MonoClock::manual(0));
    let hroot = hidden_app.spawn_root().id();
    hidden_app.compose(hroot, |cx| {
        ui! {
            Spinner (active: true) [
                Hidden,
            ]
        }
    });
    hidden_app.tick();
    hidden_app.backend.clear_ansi_output();
    hidden_app
        .world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(160);
    hidden_app.tick();
    assert!(
        hidden_app.backend.ansi_output().is_empty(),
        "Hidden Spinner must not trigger dirty repaints"
    );
}

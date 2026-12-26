use mirui::app::plugins::{ArrowFocus, KeyboardFocusPlugin};
use mirui::core::model::{ModelList, SharedValue};
use mirui::input::event::focus::focus_entity;
use mirui::input::event::input::{InputEvent, KeyModifiers, PhysicalKey};
use mirui::input::event::scroll::ScrollOffset;
use mirui::prelude::*;
use mirui::ui::widgets::lazy_list::CreateCell;
use mirui::ui::widgets::table::resolve_columns;
use mirui::ui::widgets::{ListItem, ListItems};

fn press_key<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    physical: PhysicalKey,
    modifiers: KeyModifiers,
) {
    app.send_input(InputEvent::Key {
        code: 0,
        physical: Some(physical),
        pressed: true,
        repeat: Some(false),
        modifiers: Some(modifiers),
    });
    app.send_input(InputEvent::Key {
        code: 0,
        physical: Some(physical),
        pressed: false,
        repeat: Some(false),
        modifiers: Some(modifiers),
    });
}

#[model]
struct SelectionLog {
    #[observe]
    active_events: u32,
    #[observe]
    last_active_idx: i32,
    #[observe]
    sel_events: u32,
    #[observe]
    last_sel_count: u32,
    #[observe]
    activated_idx: i32,
    #[observe]
    cell_creations: u32,
    #[observe]
    cell_rebinds: u32,
}

#[model]
impl SelectionLog {
    fn on_active(&mut self, idx: Option<u32>) {
        self.active_events += 1;
        self.last_active_idx = idx.map_or(-1, |i| i as i32);
    }
    fn on_sel(&mut self, count: usize) {
        self.sel_events += 1;
        self.last_sel_count = count as u32;
    }
    fn on_activate(&mut self, idx: u32) {
        self.activated_idx = idx as i32;
    }
    fn note_create(&mut self) {
        self.cell_creations += 1;
    }
    fn note_rebind(&mut self) {
        self.cell_rebinds += 1;
    }
}

#[compose]
fn selectable_row(item: model!(ListItem), log: model!(SelectionLog)) -> Entity {
    ui! {
        Row (
            bg_color: ${
                {
                    log.note_rebind();
                    if item.is_active() {
                        ColorToken::Primary
                    } else if item.is_selected() {
                        ColorToken::Secondary
                    } else {
                        ColorToken::Surface
                    }
                }
            }
        ) {
            Text (${ format!("Row #{}", item.index()) })
        }
    }
}

#[event]
fn make_row(log: model!(SelectionLog), event: event!(CreateCell)) -> Entity {
    log.note_create();
    ui! {
        selectable_row (event.item.clone(), log.clone())
    }
}

#[test]
fn list_selection_keyboard_nav_scrolls_into_view_and_updates_only_two_slots() {
    let mut app = App::headless(200, 80);
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));
    let log = app
        .add_model(SelectionLog {
            active_events: 0,
            last_active_idx: -1,
            sel_events: 0,
            last_sel_count: 0,
            activated_idx: -1,
            cell_creations: 0,
            cell_rebinds: 0,
        })
        .finish();
    let log_ui = log.share();
    let log_active = log.share();
    let log_sel = log.share();
    let log_act = log.share();

    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Row (width: 200, height: 80) {
                LazyList (
                    id: "list",
                    width: 140,
                    height: 80,
                    items: 50u32,
                    item_extent: Fixed::from_int(20)
                ) [
                    Focusable,
                    InitialFocus,
                    ListSelection::single(),
                    Scrollbar::vertical(),
                ]
                    on CreateCell(make_row::callback(log_ui.clone()))
                    on ListActiveChanged { log_active.on_active(event.index); }
                    on ListSelectionChanged { log_sel.on_sel(event.count); }
                    on ListActivated { log_act.on_activate(event.index); }
                Button ("Side", id: "side", width: 60, height: 80) [
                    Focusable,
                ]
            }
        }
    });
    app.render().unwrap();
    app.render().unwrap();

    let list = app.world.find_by_id("list").unwrap();
    let side = app.world.find_by_id("side").unwrap();
    assert!(focus_entity(&mut app.world, list));
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(list)
    );

    // Down selects index 0, then index 1.
    press_key(&mut app, PhysicalKey::ArrowDown, KeyModifiers::default());
    app.render().unwrap();
    assert_eq!(log.last_active_idx(), 0);
    let creates_before = log.cell_creations();
    let rebinds_before = log.cell_rebinds();

    press_key(&mut app, PhysicalKey::ArrowDown, KeyModifiers::default());
    app.render().unwrap();
    assert_eq!(log.last_active_idx(), 1);
    assert_eq!(
        log.cell_creations(),
        creates_before,
        "Moving active row must not recreate cells"
    );
    assert_eq!(
        log.cell_rebinds() - rebinds_before,
        2,
        "O(1) slot invalidation must re-evaluate ONLY the 2 rows whose active state flipped (old=0, new=1)"
    );

    // Enter emits Activated for row 1.
    press_key(&mut app, PhysicalKey::Enter, KeyModifiers::default());
    assert_eq!(log.activated_idx(), 1);

    // End jumps to row 49 and scrolls it into view.
    press_key(&mut app, PhysicalKey::End, KeyModifiers::default());
    app.render().unwrap();
    assert_eq!(log.last_active_idx(), 49);
    let offset = app.world.get::<ScrollOffset>(list).unwrap();
    assert!(
        offset.y > Fixed::from_int(800),
        "Pressing End must scroll row 49 into view, got offset {:?}",
        offset
    );

    // Pressing Down at boundary (wrap=false) consumes key and keeps focus in list.
    press_key(&mut app, PhysicalKey::ArrowDown, KeyModifiers::default());
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(list)
    );
    assert_eq!(log.last_active_idx(), 49);

    // Perpendicular ArrowRight bubbles out to KeyboardFocusPlugin and focuses sibling pane!
    press_key(&mut app, PhysicalKey::ArrowRight, KeyModifiers::default());
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(side),
        "Perpendicular arrow key must bubble to spatial KeyboardFocusPlugin"
    );
}

#[model]
#[derive(Debug)]
struct RowData {
    #[observe]
    name: String,
}

#[model]
impl RowData {}

#[compose]
fn keyed_row(item: model!(ListItem)) -> Entity {
    ui! {
        Text (${ format!("id={:?} active={}", item.id(), item.is_active()) })
    }
}

#[event]
fn make_keyed_row(event: event!(CreateCell)) -> Entity {
    ui! {
        keyed_row (event.item.clone())
    }
}

#[test]
fn list_selection_model_item_id_stays_stable_across_insertions_above_cursor() {
    let mut app = App::headless(160, 80);
    let mut initial = ModelList::<RowData>::with_capacity(8);
    for name in ["Alpha", "Beta", "Gamma"] {
        initial
            .try_push(RowData {
                name: String::from(name),
            })
            .unwrap();
    }
    let rows = app.add_model(initial).finish();
    let items: ListItems = rows.clone().into();
    let beta_id = rows.entries().nth(1).unwrap().0;

    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            LazyList (
                id: "list",
                width: 160,
                height: 80,
                items: items.clone(),
                item_extent: Fixed::from_int(20)
            ) [
                Focusable,
                InitialFocus,
                ListSelection::multi().with_active(Some(ListKey::Item(beta_id))),
            ] on CreateCell(make_keyed_row::callback())
        }
    });
    app.render().unwrap();

    let list = app.world.find_by_id("list").unwrap();
    assert!(focus_entity(&mut app.world, list));
    // Toggle Space to multi-select Beta.
    press_key(&mut app, PhysicalKey::Space, KeyModifiers::default());
    app.render().unwrap();
    assert!(
        app.world
            .get::<ListSelection>(list)
            .unwrap()
            .is_selected(ListKey::Item(beta_id))
    );

    // Prepend a new item above Beta: Beta moves from index 1 to index 2, but selection follows Beta!
    rows.try_insert(
        0,
        RowData {
            name: String::from("Zero"),
        },
    )
    .unwrap();
    app.render().unwrap();
    assert_eq!(rows.entries().position(|(id, _)| id == beta_id), Some(2));
    assert_eq!(
        app.world.get::<ListSelection>(list).unwrap().active(),
        Some(ListKey::Item(beta_id))
    );
    assert!(
        app.world
            .get::<ListSelection>(list)
            .unwrap()
            .is_selected(ListKey::Item(beta_id))
    );
}

#[test]
fn table_resolve_columns_water_fills_and_triggers_horizontal_scroll() {
    let cols = [
        TableColumn::px("ID", 20),
        TableColumn::percent("CPU", 25).with_min_width(30),
        TableColumn::fill("Name", 1).with_min_width(40),
        TableColumn::fill("Path", 2).with_min_width(50),
    ];
    let mut out = Vec::new();
    // Wide viewport (200px, gap 2 -> 6px gaps):
    // ID=20, CPU=50 (25% of 200), rem = 200 - 6 - 70 = 124 -> Fill(1)=41.33, Fill(2)=82.67.
    let total = resolve_columns(&cols, Fixed::from_int(200), Fixed::from_int(2), &mut out);
    assert_eq!(out[0], Fixed::from_int(20));
    assert_eq!(out[1], Fixed::from_int(50));
    assert!(out[2] >= Fixed::from_int(40) && out[3] > out[2]);
    assert!((total - Fixed::from_int(200)).abs() <= Fixed::ONE);

    // Narrow 80-col viewport: min_widths sum to 20+30+40+50 = 140 + 6 gaps = 146 > 80 -> H-scroll!
    let narrow_total = resolve_columns(&cols, Fixed::from_int(80), Fixed::from_int(2), &mut out);
    assert_eq!(
        out,
        vec![
            Fixed::from_int(20),
            Fixed::from_int(30),
            Fixed::from_int(40),
            Fixed::from_int(50),
        ]
    );
    assert_eq!(narrow_total, Fixed::from_int(146));
}

#[test]
fn list_selection_pointer_click_and_multi_space_selection() {
    let mut app = App::headless(120, 120);
    let log = app
        .add_model(SelectionLog {
            active_events: 0,
            last_active_idx: -1,
            sel_events: 0,
            last_sel_count: 0,
            activated_idx: -1,
            cell_creations: 0,
            cell_rebinds: 0,
        })
        .finish();
    let log_cb = log.share();
    let log_sel = log.share();
    let log_act = log.share();
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            LazyList (
                id: "multi_list",
                width: 120,
                height: 120,
                items: 6u32,
                item_extent: 20
            ) [
                Focusable,
                ListSelection::multi(),
            ]
                on CreateCell(make_row::callback(log_cb.clone()))
                on ListActiveChanged { log_act.on_active(event.index); }
                on ListSelectionChanged { log_sel.on_sel(event.count); }
        }
    });
    app.render().unwrap();

    let list = app.world.find_by_id("multi_list").unwrap();
    // Pointer click on row 2 (y = 50 -> 50 / 20 == index 2) activates it!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(30),
        y: Fixed::from_int(50),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(30),
        y: Fixed::from_int(50),
    });
    app.render().unwrap();
    assert_eq!(
        app.world.get::<ListSelection>(list).unwrap().active(),
        Some(ListKey::Index(2))
    );
    assert_eq!(log.last_sel_count(), 1);
    assert!(
        app.world
            .get::<ListSelection>(list)
            .unwrap()
            .is_selected(ListKey::Index(2))
    );

    // Move down to row 3 and press Space to add a second selected item -> count 2!
    assert!(focus_entity(&mut app.world, list));
    press_key(&mut app, PhysicalKey::ArrowDown, KeyModifiers::default());
    press_key(&mut app, PhysicalKey::Space, KeyModifiers::default());
    app.render().unwrap();
    assert_eq!(log.last_sel_count(), 2);
    let sel = app.world.get::<ListSelection>(list).unwrap();
    assert!(sel.is_selected(ListKey::Index(2)));
    assert!(sel.is_selected(ListKey::Index(3)));

    // Pressing Space again toggles row 3 back off -> count 1.
    press_key(&mut app, PhysicalKey::Space, KeyModifiers::default());
    app.render().unwrap();
    assert_eq!(log.last_sel_count(), 1);
    let sel = app.world.get::<ListSelection>(list).unwrap();
    assert!(sel.is_selected(ListKey::Index(2)));
    assert!(!sel.is_selected(ListKey::Index(3)));
}

#[test]
fn table_idle_frame_does_not_dirty_and_water_filling_handles_multiple_clamps() {
    // 1. Multiple constrained Fill columns in water-filling must converge cleanly and sum accurately.
    let cols = [
        TableColumn::fill("A", 1).with_min_width(40),
        TableColumn::fill("B", 1).with_min_width(35),
        TableColumn::fill("C", 1),
    ];
    let mut out = Vec::new();
    let total = resolve_columns(&cols, Fixed::from_int(100), Fixed::ZERO, &mut out);
    assert_eq!(out.len(), 3);
    assert_eq!(out[0], Fixed::from_int(40));
    assert_eq!(out[1], Fixed::from_int(35));
    assert_eq!(out[2], Fixed::from_int(25));
    assert_eq!(total, Fixed::from_int(100));

    // 2. Idle frames on GUI Table must never mark `Table` dirty or trigger perpetual relayout.
    let mut app = App::headless(200, 120);
    let root = app.spawn_root().id();
    let table_cols: std::borrow::Cow<'static, [TableColumn]> = std::borrow::Cow::Owned(vec![
        TableColumn::fill("Name", 1).sortable(),
        TableColumn::px("Val", 48).sortable(),
    ]);
    app.compose(root, move |cx| {
        ui! {
            Table (
                id: "idle_tbl",
                width: 180,
                height: 100,
                columns: table_cols.clone(),
                items: 12u32,
                row_height: 20,
                header_height: 24
            ) on CreateRow {
                ui! {
                    Row (height: 20) {
                        Text ("row")
                        Text ("42")
                    }
                }
            }
        }
    });
    app.render().unwrap();
    let dirty_next = app.dirty_region().unwrap();
    assert!(
        dirty_next.is_none(),
        "Idle Table frame must not mutate Table component or trigger dirty repaints, got {dirty_next:?}"
    );
}

#[test]
fn table_scrolled_pinned_header_beats_rows_on_hit_test() {
    use mirui::input::event::input::{PointerButton, PointerKind};

    #[model]
    struct HeaderTapState {
        #[observe]
        sort_clicks: u32,
        #[observe]
        row_clicks: u32,
    }

    #[model]
    impl HeaderTapState {
        fn on_sort(&mut self) {
            self.sort_clicks += 1;
        }
        fn on_row(&mut self) {
            self.row_clicks += 1;
        }
    }

    let mut app = App::headless(160, 100);
    let st = app
        .add_model(HeaderTapState {
            sort_clicks: 0,
            row_clicks: 0,
        })
        .finish();
    let s_sort = st.share();
    let s_row = st.share();
    let cols: std::borrow::Cow<'static, [TableColumn]> = std::borrow::Cow::Owned(vec![
        TableColumn::px("Name", 80).sortable(),
        TableColumn::px("CPU", 60).sortable(),
    ]);
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            Table (
                id: "sticky_tbl",
                width: 150,
                height: 80,
                columns: cols.clone(),
                items: 20u32,
                row_height: 20,
                header_height: 24
            ) [
                Scrollbar::vertical(),
            ]
                on CreateRow {
                    let r = s_row.clone();
                    ui! {
                        Row (height: 20) {
                            Text ("svc")
                            Text ("50%")
                        } on Tap { r.on_row(); }
                    }
                }
                on SortChanged { s_sort.on_sort(); }
        }
    });
    app.render().unwrap();

    // Scroll down so recycled rows overlap behind the pinned header region!
    let tbl = app.world.find_by_id("sticky_tbl").unwrap();
    app.world.get_mut::<ScrollOffset>(tbl).unwrap().y = Fixed::from_int(60);
    app.world.mark_subtree_dirty(tbl);
    app.render().unwrap();

    // Click inside pinned header (x=20, y=10): MUST hit Table header and emit SortChanged,
    // NOT fall through to a scrolled row!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(20),
        y: Fixed::from_int(10),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(20),
        y: Fixed::from_int(10),
    });
    app.render().unwrap();
    assert_eq!(
        st.sort_clicks(),
        1,
        "Pinned Table header must beat scrolled child rows on hit-test"
    );
    assert_eq!(st.row_clicks(), 0);
}

#[test]
fn list_selection_single_selected_keys_select_range_and_double_tap_activated() {
    use mirui::ecs::time::MonoClock;
    use mirui::input::event::input::{PointerButton, PointerKind};

    // 1. Single-mode selected_keys() returns active key; select_range returns false when unchanged.
    let mut single = ListSelection::single().with_active(Some(ListKey::Index(2)));
    assert_eq!(single.selected_keys(), &[ListKey::Index(2)]);
    single.set_active(None);
    assert!(single.selected_keys().is_empty());

    let mut multi = ListSelection::multi();
    let keys = [ListKey::Index(0), ListKey::Index(1), ListKey::Index(2)];
    assert!(multi.select_range(keys.iter().copied()));
    assert!(
        !multi.select_range(keys.iter().copied()),
        "select_range with identical resulting set must return false"
    );

    // 2. Double-tap within window emits ListActivated { key, index }.
    #[model]
    struct DoubleTapState {
        #[observe]
        activated: u32,
        #[observe]
        last_index: u32,
    }
    #[model]
    impl DoubleTapState {
        fn record(&mut self, index: u32) {
            self.activated += 1;
            self.last_index = index;
        }
    }

    let mut app = App::headless(120, 80);
    app.world.insert_resource(MonoClock::manual(100_000_000));
    let st = app
        .add_model(DoubleTapState {
            activated: 0,
            last_index: u32::MAX,
        })
        .finish();
    let s_act = st.share();
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            LazyList (id: "dbl_list", width: 100, height: 60, items: 5u32, item_extent: 20) [
                ListSelection::single(),
            ]
                on CreateCell {
                    ui! {
                        Text ("row", height: 20)
                    }
                }
                on ListActivated { s_act.record(event.index); }
        }
    });
    app.render().unwrap();

    // First tap on row 1 (y = 25): selects row 1, does not activate yet.
    for _ in 0..2 {
        app.send_input(InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 1,
            button: PointerButton::Primary,
            x: Fixed::from_int(20),
            y: Fixed::from_int(25),
        });
        app.send_input(InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 1,
            button: PointerButton::Primary,
            x: Fixed::from_int(20),
            y: Fixed::from_int(25),
        });
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(80);
    }
    app.render().unwrap();
    assert_eq!(st.activated(), 1);
    assert_eq!(st.last_index(), 1);
}

#[test]
fn idle_table_and_lazy_list_systems_do_not_dirty_style_on_quiet_ticks() {
    use std::borrow::Cow;

    static COLS: &[TableColumn] = &[
        TableColumn::const_fill("NAME", Fixed::ONE).with_min_width_fixed(Fixed::from_int(20)),
        TableColumn::const_px("STAT", Fixed::from_int(24)),
    ];

    let mut app = App::headless(160, 120);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (grow: Fixed::ONE) {
                Table (
                    id: "idle_tbl",
                    height: 60,
                    columns: Cow::Borrowed(COLS),
                    items: 4u32,
                    row_height: 16,
                    header_height: 16
                ) on CreateRow {
                    ui! {
                        Row (height: 16) {
                            Text ("svc")
                            Text ("RUN")
                        }
                    }
                }
                LazyList (
                    id: "idle_ll",
                    height: 48,
                    items: 4u32,
                    item_extent: 16
                ) on CreateCell {
                    ui! {
                        Text ("item", height: 16)
                    }
                }
            }
        }
    });

    // Settle initial mount + render.
    app.tick();
    app.render().unwrap();
    assert!(
        app.dirty_regions().unwrap().is_empty(),
        "Settled Table + LazyList must start with empty dirty_regions"
    );

    // Subsequent quiet ticks running `table_system` & `lazy_list_system` must NOT
    // call `world.get_mut::<Style>` on unchanged cells and spuriously trigger Dirty!
    for _ in 0..5 {
        app.systems.run_all(&mut app.world).unwrap();
        assert!(
            app.dirty_regions().unwrap().is_empty(),
            "Quiet tick of Table + LazyList systems must produce ZERO dirty regions"
        );
    }
}

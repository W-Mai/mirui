use super::*;
use crate::app::App;
use crate::ecs::MonoClock;
use crate::gallery::demos::assert_text_layouts_fit;
use crate::input::event::focus::focus_entity;
use crate::input::event::input::{
    InputEvent, KeyModifiers, PhysicalKey, PointerButton, PointerKind,
};
use crate::types::Fixed;
use crate::ui::Theme;
use crate::ui::widgets::LazyList;

fn is_visible<B: Surface, F: RendererFactory<B>>(app: &App<B, F>, id: &str) -> bool {
    app.find_by_id(id)
        .is_some_and(|e| !crate::ui::branch::is_hidden_in_tree(&app.world, e))
}

fn press_key<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    physical: PhysicalKey,
    modifiers: KeyModifiers,
) {
    let code = match physical {
        PhysicalKey::Escape => crate::input::event::input::KEY_ESCAPE,
        PhysicalKey::Enter => crate::input::event::input::KEY_RETURN,
        PhysicalKey::Space => u32::from(b' '),
        PhysicalKey::ArrowLeft => crate::input::event::input::KEY_LEFT,
        PhysicalKey::ArrowRight => crate::input::event::input::KEY_RIGHT,
        _ => 0,
    };
    app.send_input(InputEvent::Key {
        code,
        physical: Some(physical),
        pressed: true,
        repeat: Some(false),
        modifiers: Some(modifiers),
    });
    app.send_input(InputEvent::Key {
        code,
        physical: Some(physical),
        pressed: false,
        repeat: Some(false),
        modifiers: Some(modifiers),
    });
}

fn click_point<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, x: Fixed, y: Fixed) {
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x,
        y,
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x,
        y,
    });
}

fn click_entity<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, id: &str) {
    let entity = app
        .find_by_id(id)
        .unwrap_or_else(|| panic!("expected widget id `{id}`"));
    let rect = app
        .rect_of(entity)
        .unwrap_or_else(|| panic!("expected layout rect for `{id}`"));
    let cx = rect.x + rect.w / Fixed::from_int(2);
    let cy = rect.y + rect.h / Fixed::from_int(2);
    click_point(app, cx, cy);
}

fn mount_workbench(
    w: u16,
    h: u16,
) -> App<
    crate::surface::framebuf::FramebufSurface<crate::app::HeadlessFlush>,
    crate::render::SwRendererFactory,
> {
    let mut app = App::headless(w, h);
    app.add_resource(MonoClock::manual(100_000_000)); // 100ms
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.set_root(root);
    app.prepare_text_layout().unwrap();
    app.try_step().unwrap();
    app
}

#[test]
fn workbench_layouts_fit_across_all_viewports_and_themes() {
    for (w, h) in [(320, 568), (480, 320), (680, 440), (1024, 640)] {
        for theme in [Theme::light(), Theme::dark()] {
            let mut app = mount_workbench(w, h);
            app.set_theme(theme).unwrap();
            app.try_step().unwrap();
            assert_text_layouts_fit(&app.world);

            // Verify overlay states (filter popover & command palette) also fit cleanly.
            click_entity(&mut app, "wb_filter_btn");
            app.try_step().unwrap();
            assert!(is_visible(&app, "wb_filter_popover"));
            assert_text_layouts_fit(&app.world);

            // Close filter popover before opening palette (outside click consumes first click).
            press_key(&mut app, PhysicalKey::Escape, KeyModifiers::default());
            app.try_step().unwrap();
            assert!(!is_visible(&app, "wb_filter_popover"));

            click_entity(&mut app, "wb_palette_btn");
            app.try_step().unwrap();
            assert!(is_visible(&app, "wb_palette_modal"));
            assert_text_layouts_fit(&app.world);
        }
    }
}

#[test]
fn tree_navigation_and_pointer_click_expand_collapse_branches() {
    let mut app = mount_workbench(680, 440);
    let tree = app.find_by_id("wb_tree").expect("tree");

    // Initial expanded set: prod-mesh(0) + us-east(1) + 4 + eu-west(6) + 4 + ap-south(11) + observability(14) = 13 rows.
    assert_eq!(
        app.world
            .get::<LazyList>(tree)
            .expect("lazy list")
            .items
            .len(),
        13
    );

    // Focus tree and press ArrowLeft on expanded root (row 0) -> collapses to 1 row!
    assert!(focus_entity(&mut app.world, tree));
    press_key(&mut app, PhysicalKey::ArrowLeft, KeyModifiers::default());
    app.try_step().unwrap();
    assert_eq!(
        app.world
            .get::<LazyList>(tree)
            .expect("lazy list")
            .items
            .len(),
        1
    );

    // Press ArrowRight -> expands root back to 13 rows!
    press_key(&mut app, PhysicalKey::ArrowRight, KeyModifiers::default());
    app.try_step().unwrap();
    assert_eq!(
        app.world
            .get::<LazyList>(tree)
            .expect("lazy list")
            .items
            .len(),
        13
    );

    // Press ArrowRight again on expanded root -> nav_right returns FocusRow(1) ("us-east/").
    press_key(&mut app, PhysicalKey::ArrowRight, KeyModifiers::default());
    app.try_step().unwrap();
    assert_eq!(
        app.world
            .get::<ListSelection>(tree)
            .expect("selection")
            .active(),
        Some(ListKey::Index(1))
    );

    // Click row 1 ("us-east/") directly with mouse -> toggles collapse from 13 rows down to 9 rows!
    let rect = app.rect_of(tree).unwrap();
    click_point(
        &mut app,
        rect.x + Fixed::from_int(30),
        rect.y + Fixed::from_int(22 + 10),
    );
    app.try_step().unwrap();
    assert_eq!(
        app.world
            .get::<LazyList>(tree)
            .expect("lazy list")
            .items
            .len(),
        9
    );

    // ArrowLeft from root collapses again; Enter (`ListActivated`) expands it back cleanly!
    press_key(&mut app, PhysicalKey::ArrowUp, KeyModifiers::default());
    press_key(&mut app, PhysicalKey::ArrowLeft, KeyModifiers::default());
    app.try_step().unwrap();
    assert_eq!(
        app.world
            .get::<LazyList>(tree)
            .expect("lazy list")
            .items
            .len(),
        1
    );
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(500);
    press_key(&mut app, PhysicalKey::Enter, KeyModifiers::default());
    app.try_step().unwrap();
    assert_eq!(
        app.world
            .get::<LazyList>(tree)
            .expect("lazy list")
            .items
            .len(),
        9
    );
}

#[test]
fn table_multi_select_batch_actions_and_context_menu_popover_work() {
    let mut app = mount_workbench(680, 440);
    let table = app.find_by_id("wb_table").expect("table");
    assert_eq!(
        app.world.get::<Table>(table).expect("table").items.len(),
        SERVICE_COUNT
    );
    let table_rect_before = app.rect_of(table).expect("table rect");

    // Clicking row 0 directly must toggle selection on row 0 without shifting the table vertically
    // AND must update row 0's checkbox fill to Primary!
    click_point(
        &mut app,
        table_rect_before.x + Fixed::from_int(24),
        table_rect_before.y + Fixed::from_int(28 + 15),
    );
    app.try_step().unwrap();
    assert_eq!(
        app.rect_of(table),
        Some(table_rect_before),
        "Selecting rows must swap the Services header in place with 0px table layout shift"
    );
    assert!(
        app.world
            .get::<ListSelection>(table)
            .expect("selection")
            .is_selected(ListKey::Index(0)),
        "Clicking row 0 must select row 0"
    );
    let row0_entity = app
        .world
        .get::<crate::ui::Children>(table)
        .expect("table rows")
        .0[0];
    let row0_col0 = app
        .world
        .get::<crate::ui::Children>(row0_entity)
        .expect("row0 cols")
        .0[0];
    let row0_checkbox = app
        .world
        .get::<crate::ui::Children>(row0_col0)
        .expect("col0 children")
        .0[0];
    assert_eq!(
        app.world
            .get::<crate::ui::Style>(row0_checkbox)
            .expect("checkbox style")
            .bg_color,
        Some(crate::ui::theme::ThemedColor::Token(
            crate::ui::theme::ColorToken::Primary
        )),
        "Selected row 0 checkbox must immediately switch to Primary fill"
    );

    // Move to row 1 and press Space -> 2 selected, still 0px table shift.
    assert!(focus_entity(&mut app.world, table));
    press_key(&mut app, PhysicalKey::ArrowDown, KeyModifiers::default());
    press_key(&mut app, PhysicalKey::Space, KeyModifiers::default());
    app.try_step().unwrap();
    assert_eq!(
        app.rect_of(table),
        Some(table_rect_before),
        "Multi-selection must keep 0px table layout shift"
    );

    assert_eq!(
        app.world
            .get::<ListSelection>(table)
            .expect("selection")
            .selected_count(),
        2
    );
    assert!(
        is_visible(&app, "wb_batch_strip"),
        "batch strip must appear when rows are selected"
    );

    // Click Restart, Mute, then Clear.
    click_entity(&mut app, "wb_batch_restart");
    app.try_step().unwrap();
    click_entity(&mut app, "wb_batch_mute");
    app.try_step().unwrap();
    click_entity(&mut app, "wb_batch_clear");
    app.try_step().unwrap();
    assert_eq!(
        app.world
            .get::<ListSelection>(table)
            .expect("selection")
            .selected_count(),
        0
    );
    assert!(!is_visible(&app, "wb_batch_strip"));

    // Open Popover::at_point row context menu via inspector Menu trigger and restart service.
    click_entity(&mut app, "wb_inspector_actions");
    app.try_step().unwrap();
    assert!(is_visible(&app, "wb_ctx_menu"));
    let ctx = app.find_by_id("wb_ctx_menu").expect("ctx menu popover");
    assert!(matches!(
        app.world.get::<Popover>(ctx).expect("popover").anchor,
        AnchorTarget::Point(_)
    ));
    click_entity(&mut app, "wb_ctx_restart");
    app.try_step().unwrap();
    assert!(
        !is_visible(&app, "wb_ctx_menu"),
        "ctx menu must hide after clicking Restart"
    );
}

#[test]
fn nested_split_panes_update_ratio_readouts_on_keyboard_resize() {
    let mut app = mount_workbench(680, 440);
    let outer = app.find_by_id("wb_outer_split").expect("outer split");
    let inner = app.find_by_id("wb_inner_split").expect("inner split");

    let initial_outer = app
        .text_of(app.find_by_id("wb_outer_ratio_readout").unwrap())
        .unwrap()
        .into_owned();
    assert_eq!(initial_outer, "30%");

    assert!(focus_entity(&mut app.world, outer));
    press_key(&mut app, PhysicalKey::ArrowRight, KeyModifiers::default());
    app.try_step().unwrap();
    let updated_outer = app
        .text_of(app.find_by_id("wb_outer_ratio_readout").unwrap())
        .unwrap()
        .into_owned();
    assert_ne!(updated_outer, initial_outer);

    let initial_inner = app
        .text_of(app.find_by_id("wb_inner_ratio_readout").unwrap())
        .unwrap()
        .into_owned();
    assert_eq!(initial_inner, "62/38");

    assert!(focus_entity(&mut app.world, inner));
    press_key(&mut app, PhysicalKey::ArrowDown, KeyModifiers::default());
    app.try_step().unwrap();
    let updated_inner = app
        .text_of(app.find_by_id("wb_inner_ratio_readout").unwrap())
        .unwrap()
        .into_owned();
    assert_ne!(updated_inner, initial_inner);
}

#[test]
fn scoped_keymaps_command_palette_and_toast_expiry_work_end_to_end() {
    let mut app = mount_workbench(680, 440);
    assert_eq!(
        app.world.resource::<KeymapState>().unwrap().active_scope(),
        "workbench"
    );

    // Chord `g s` toggles streaming off.
    press_key(&mut app, PhysicalKey::KeyG, KeyModifiers::default());
    press_key(&mut app, PhysicalKey::KeyS, KeyModifiers::default());
    app.try_step().unwrap();
    let spinner = app.find_by_id("wb_spinner").unwrap();
    assert!(!app.world.get::<Spinner>(spinner).unwrap().active);

    // `Ctrl+K` opens modal Command Palette and switches scope to `"palette"`.
    press_key(
        &mut app,
        PhysicalKey::KeyK,
        KeyModifiers {
            control: true,
            ..Default::default()
        },
    );
    app.try_step().unwrap();
    assert!(is_visible(&app, "wb_palette_modal"));
    assert_eq!(
        app.world.resource::<KeymapState>().unwrap().active_scope(),
        "palette"
    );

    // `Escape` closes Command Palette via `"palette"` scope and restores `"workbench"` scope.
    press_key(&mut app, PhysicalKey::Escape, KeyModifiers::default());
    app.try_step().unwrap();
    assert!(!is_visible(&app, "wb_palette_modal"));
    assert_eq!(
        app.world.resource::<KeymapState>().unwrap().active_scope(),
        "workbench"
    );

    // `g p` opens Command Palette again; Enter runs highlighted command ("Toggle Telemetry Stream") -> active again!
    press_key(&mut app, PhysicalKey::KeyG, KeyModifiers::default());
    press_key(&mut app, PhysicalKey::KeyP, KeyModifiers::default());
    app.try_step().unwrap();
    assert!(is_visible(&app, "wb_palette_modal"));
    press_key(&mut app, PhysicalKey::Enter, KeyModifiers::default());
    app.try_step().unwrap();
    assert!(!is_visible(&app, "wb_palette_modal"));
    assert_eq!(
        app.world.resource::<KeymapState>().unwrap().active_scope(),
        "workbench"
    );
    assert!(app.world.get::<Spinner>(spinner).unwrap().active);

    // Advance MonoClock past toast TTL (6500ms) -> ToastQueue expires all toasts cleanly!
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(6_500);
    app.try_step().unwrap();
    let stack = app.find_by_id("wb_toast_stack").unwrap();
    let visible_toasts = app.world.get::<crate::ui::Children>(stack).map_or(0, |c| {
        c.0.iter()
            .filter(|&&e| !crate::ui::branch::is_hidden_in_tree(&app.world, e))
            .count()
    });
    assert_eq!(visible_toasts, 0, "expired toasts should be pruned");
}

#[test]
fn palette_fuzzy_picker_table_sort_and_note_composer_work() {
    let mut app = mount_workbench(680, 440);

    // 1. Click sortable Table header ("Service") to flip sort direction to descending.
    let table = app.find_by_id("wb_table").unwrap();
    let trect = app.rect_of(table).unwrap();
    assert_eq!(
        app.world.get::<Table>(table).unwrap().sort,
        Some(TableSort {
            column: 0,
            descending: false,
        })
    );
    click_point(
        &mut app,
        trect.x + Fixed::from_int(24),
        trect.y + Fixed::from_int(10),
    );
    app.try_step().unwrap();
    assert_eq!(
        app.world.get::<Table>(table).unwrap().sort,
        Some(TableSort {
            column: 0,
            descending: true,
        })
    );

    // 2. Open Command Palette and type fuzzy query "cpu" -> PickerFilter narrows to CPU sort command.
    click_entity(&mut app, "wb_palette_btn");
    app.try_step().unwrap();
    let palette_input = app.find_by_id("wb_palette_input").unwrap();
    assert!(focus_entity(&mut app.world, palette_input));
    app.send_input(InputEvent::TextCommitted(
        crate::input::event::input::TextCommitted::new("cpu"),
    ));
    app.try_step().unwrap();
    let palette_list = app.find_by_id("wb_palette_list").unwrap();
    assert_eq!(
        app.world.get::<LazyList>(palette_list).unwrap().items.len(),
        1
    );
    press_key(&mut app, PhysicalKey::Enter, KeyModifiers::default());
    app.try_step().unwrap();
    assert!(!is_visible(&app, "wb_palette_modal"));
    assert_eq!(
        app.world.get::<Table>(table).unwrap().sort,
        Some(TableSort {
            column: 3,
            descending: true,
        })
    );

    // 3. Log an ops note via the auto-growing note composer (`max_rows: 3`).
    let note_input = app.find_by_id("wb_note_input").unwrap();
    assert!(focus_entity(&mut app.world, note_input));
    app.send_input(InputEvent::TextCommitted(
        crate::input::event::input::TextCommitted::new("Checked canary latency"),
    ));
    app.try_step().unwrap();
    click_entity(&mut app, "wb_note_log_btn");
    app.try_step().unwrap();
    assert!(
        app.world.get::<TextEditing>(note_input).unwrap().is_empty(),
        "note composer should clear after logging"
    );
}

#[cfg(feature = "tui")]
#[test]
fn workbench_renders_cleanly_on_tui_cell_native_surface() {
    use crate::surface::MemoryTuiSurface;
    use crate::ui::ComputedRect;

    let mut app = App::new(MemoryTuiSurface::new(100, 30));
    app.add_resource(MonoClock::manual(100_000_000));
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.set_root(root);
    app.try_step().unwrap();

    let plain = app.backend.to_plain_text();
    assert!(
        plain.contains("Workbench"),
        "missing header title:\n{plain}"
    );
    assert!(
        plain.contains("Explorer"),
        "missing Explorer pane:\n{plain}"
    );
    assert!(
        plain.contains("Inspector"),
        "missing Inspector divider:\n{plain}"
    );
    assert!(
        plain.contains("api-gateway"),
        "missing virtualized service rows:\n{plain}"
    );
    let tree = app.find_by_id("wb_tree").unwrap();
    assert!(
        app.world.get::<ComputedRect>(tree).unwrap().0.w > Fixed::ZERO,
        "tree must have non-zero TUI width"
    );
}

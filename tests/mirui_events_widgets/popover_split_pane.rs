use mirui::core::model::SharedValue;
use mirui::input::event::focus::focus_entity;
use mirui::input::event::input::{InputEvent, KEY_ESCAPE, KeyModifiers, PhysicalKey};
use mirui::input::event::scroll::ScrollOffset;
use mirui::prelude::*;
#[cfg(feature = "tui")]
use mirui::surface::MemoryTuiSurface;
use mirui::ui::ComputedRect;
#[cfg(feature = "tui")]
use mirui::ui::Hidden;
use mirui::ui::widgets::TextEditing;
use mirui::ui::widgets::popover::compute_placement;
use mirui::ui::widgets::split_pane::resolve_split;

fn press_key<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    code: u32,
    physical: Option<PhysicalKey>,
) {
    app.send_input(InputEvent::Key {
        code,
        physical,
        pressed: true,
        repeat: Some(false),
        modifiers: Some(KeyModifiers::default()),
    });
    app.send_input(InputEvent::Key {
        code,
        physical,
        pressed: false,
        repeat: Some(false),
        modifiers: Some(KeyModifiers::default()),
    });
}

fn click<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>, x: i32, y: i32) {
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(x),
        y: Fixed::from_int(y),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(x),
        y: Fixed::from_int(y),
    });
}

#[test]
fn popover_placement_flips_and_clamps_near_all_four_edges() {
    let vp = Rect::new(0, 0, 200, 100);
    let pw = Fixed::from_int(60);
    let ph = Fixed::from_int(30);

    // Near bottom-right corner: BottomStart overflows bottom (90+30 > 100) -> flips to TopStart,
    // and x=170+60=230 > 200 -> clamps x to 140.
    let anchor_br = Rect::new(170, 80, 20, 10);
    let (pos, chosen) = compute_placement(
        anchor_br,
        pw,
        ph,
        vp,
        Placement::BottomStart,
        Fixed::from_int(4),
        true,
        true,
    );
    assert_eq!(chosen, Placement::TopStart);
    assert_eq!(pos.x, Fixed::from_int(140));
    assert_eq!(pos.y, Fixed::from_int(46)); // 80 - 4 - 30

    // Near top edge: TopCenter overflows top -> flips to BottomCenter.
    let anchor_top = Rect::new(90, 5, 20, 10);
    let (pos_t, chosen_t) = compute_placement(
        anchor_top,
        pw,
        ph,
        vp,
        Placement::TopCenter,
        Fixed::from_int(2),
        true,
        true,
    );
    assert_eq!(chosen_t, Placement::BottomCenter);
    assert_eq!(pos_t.y, Fixed::from_int(17)); // 15 + 2
    assert_eq!(pos_t.x, Fixed::from_int(70)); // 90 + (20-60)/2

    // Near left edge: LeftStart overflows left -> flips to RightStart.
    let anchor_left = Rect::new(10, 40, 20, 10);
    let (pos_l, chosen_l) = compute_placement(
        anchor_left,
        pw,
        ph,
        vp,
        Placement::LeftStart,
        Fixed::from_int(5),
        true,
        true,
    );
    assert_eq!(chosen_l, Placement::RightStart);
    assert_eq!(pos_l.x, Fixed::from_int(35)); // 30 + 5
    assert_eq!(pos_l.y, Fixed::from_int(40));
}

#[test]
fn popover_cross_layer_anchors_flips_tracks_scroll_and_hides_when_clipped() {
    let mut app = App::headless(200, 120);
    let main_root = app.spawn_root().id();
    app.compose(main_root, |cx| {
        ui! {
            Scroll (id: "scroller", width: 200, height: 100) {
                Column (width: 200, height: 300) {
                    View (width: 200, height: 20)
                    Button ("Trigger", id: "trigger", width: 60, height: 20)
                }
            }
        }
    });
    let trigger = app.world.find_by_id("trigger").unwrap();
    let scroller = app.world.find_by_id("scroller").unwrap();

    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, move |cx| {
        ui! {
            Column (
                id: "pop",
                padding: 4,
                bg_color: ColorToken::SurfaceVariant
            ) [
                Popover::at_entity(trigger)
                    .with_placement(Placement::BottomStart)
                    .with_offset(2)
                    .with_hide_when_anchor_clipped(true),
            ] {
                Text ("Item A")
                Text ("Item B")
            }
        }
    });

    // Frame 1: trigger is at (0, 20, 60, 20), so BottomStart + offset 2 => pop.y == 42!
    app.render().unwrap();
    let pop = app.world.find_by_id("pop").unwrap();
    let pop_rect = app.world.get::<ComputedRect>(pop).unwrap().0;
    assert_eq!(pop_rect.x, Fixed::ZERO);
    assert_eq!(pop_rect.y, Fixed::from_int(42));
    assert!(pop_rect.w > Fixed::ZERO && pop_rect.h > Fixed::ZERO);
    assert!(!mirui::ui::branch::is_effectively_hidden(&app.world, pop));

    // Scroll main list down by 10px: trigger moves to y=10, popover tracks to y=32 on dirty render!
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(10);
    app.render().unwrap();
    let pop_scrolled = app.world.get::<ComputedRect>(pop).unwrap().0;
    assert_eq!(pop_scrolled.y, Fixed::from_int(32));
    assert!(!mirui::ui::branch::is_effectively_hidden(&app.world, pop));

    // Scroll trigger completely off-screen (scroll_y = 60 -> trigger y = -40..-20): popover hides!
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(60);
    app.render().unwrap();
    assert!(
        mirui::ui::branch::is_effectively_hidden(&app.world, pop),
        "Popover must auto-hide when anchor scrolls completely outside its clip"
    );
}

#[test]
fn popover_caret_anchor_tracks_text_input_caret() {
    let mut app = App::headless(240, 120);
    let main_root = app.spawn_root().id();
    app.compose(main_root, |cx| {
        ui! {
            Column (padding: 10) {
                TextInput (id: "editor", width: 200, height: 28)
            }
        }
    });
    let editor = app.world.find_by_id("editor").unwrap();
    assert!(focus_entity(&mut app.world, editor));
    app.world
        .get_mut::<TextEditing>(editor)
        .unwrap()
        .set_text("hello")
        .unwrap();

    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, move |cx| {
        ui! {
            View (id: "ac", width: 80, height: 24) [
                Popover::at_caret(editor).with_placement(Placement::BottomStart).with_offset(2),
            ]
        }
    });
    app.render().unwrap();
    let ac = app.world.find_by_id("ac").unwrap();
    let caret1 = TextEditing::caret_rect(&app.world, editor).expect("caret rect available");
    let rect1 = app.world.get::<ComputedRect>(ac).unwrap().0;
    assert_eq!(rect1.x, caret1.x);
    assert_eq!(rect1.y, caret1.y + caret1.h + Fixed::from_int(2));

    // Extending text moves caret right -> popover tracks right.
    app.world
        .get_mut::<TextEditing>(editor)
        .unwrap()
        .set_text("hello world!!!")
        .unwrap();
    app.render().unwrap();
    let caret2 = TextEditing::caret_rect(&app.world, editor).expect("caret rect updated");
    let rect2 = app.world.get::<ComputedRect>(ac).unwrap().0;
    assert!(caret2.x > caret1.x);
    assert_eq!(rect2.x, caret2.x);
}

#[model]
struct DismissLog {
    #[observe]
    dismisses: u32,
    #[observe]
    last_escape: bool,
    #[observe]
    underneath_taps: u32,
}

#[model]
impl DismissLog {
    fn on_dismiss(&mut self, reason: DismissReason) {
        self.dismisses += 1;
        self.last_escape = reason == DismissReason::Escape;
    }
    fn on_underneath(&mut self) {
        self.underneath_taps += 1;
    }
}

#[test]
fn popover_dismiss_policies_consume_passthrough_manual_and_escape() {
    let mut app = App::headless(200, 120);
    let log = app
        .add_model(DismissLog {
            dismisses: 0,
            last_escape: false,
            underneath_taps: 0,
        })
        .finish();
    let log_btn = log.share();
    let log_pop = log.share();

    let main_root = app.spawn_root().id();
    app.compose(main_root, move |cx| {
        ui! {
            View (width: 200, height: 120) {
                Button ("Under", id: "under", width: 80, height: 40) on Tap { log_btn.on_underneath(); }
            }
        }
    });
    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, move |cx| {
        ui! {
            View (id: "pop", width: 60, height: 30) [
                Popover::at_point(Point::new(100, 40))
                    .with_dismiss(DismissPolicy::ConsumeOutsideClick),
            ] on PopoverDismissed { log_pop.on_dismiss(event.reason); }
        }
    });
    app.render().unwrap();
    let pop = app.world.find_by_id("pop").unwrap();

    // 1. Clicking INSIDE popover (120, 50) does not dismiss.
    click(&mut app, 120, 50);
    assert_eq!(log.dismisses(), 0);
    assert_eq!(log.underneath_taps(), 0);

    // 2. ConsumeOutsideClick: click over "Under" button (20, 20) dismisses popover & blocks button!
    click(&mut app, 20, 20);
    assert_eq!(log.dismisses(), 1);
    assert!(!log.last_escape());
    assert_eq!(
        log.underneath_taps(),
        0,
        "ConsumeOutsideClick must prevent underlying button from receiving the click"
    );

    // 3. PassThrough: click over "Under" button dismisses popover AND button fires!
    app.world.get_mut::<Popover>(pop).unwrap().dismiss = DismissPolicy::PassThrough;
    click(&mut app, 20, 20);
    assert_eq!(log.dismisses(), 2);
    assert_eq!(
        log.underneath_taps(),
        1,
        "PassThrough must allow underlying button to receive the click"
    );

    // 4. Escape emits Dismissed(Escape).
    press_key(&mut app, KEY_ESCAPE, Some(PhysicalKey::Escape));
    assert_eq!(log.dismisses(), 3);
    assert!(log.last_escape());

    // 5. Manual never auto-dismisses on outside click or Escape.
    app.world.get_mut::<Popover>(pop).unwrap().dismiss = DismissPolicy::Manual;
    click(&mut app, 20, 20);
    press_key(&mut app, KEY_ESCAPE, Some(PhysicalKey::Escape));
    assert_eq!(log.dismisses(), 3);
    assert_eq!(log.underneath_taps(), 2);
}

#[test]
fn split_pane_resolve_is_overflow_proof_even_when_minima_exceed_viewport() {
    let area = Rect::new(0, 0, 50, 20);
    // min_first=30 + handle=4 + min_second=30 = 64 > 50 -> proportional, zero overflow, zero panic!
    let g = resolve_split(
        area,
        SplitDirection::Horizontal,
        Fixed::from_f32(0.1),
        Fixed::from_int(30),
        Fixed::from_int(30),
        Fixed::from_int(4),
        true,
        true,
        false,
    );
    assert!(!g.collapsed);
    assert_eq!(g.first.w + g.handle.w + g.second.w, Fixed::from_int(50));
    assert_eq!(g.first.w, Fixed::from_int(23));
    assert_eq!(g.second.w, Fixed::from_int(23));

    // Normal clamp: ratio=0.1 on avail=96 -> 9.6 < min_first=30 => clamps first=30, second=66.
    let g2 = resolve_split(
        Rect::new(0, 0, 100, 20),
        SplitDirection::Horizontal,
        Fixed::from_f32(0.1),
        Fixed::from_int(30),
        Fixed::from_int(20),
        Fixed::from_int(4),
        true,
        true,
        false,
    );
    assert_eq!(g2.first.w, Fixed::from_int(30));
    assert_eq!(g2.handle.w, Fixed::from_int(4));
    assert_eq!(g2.second.w, Fixed::from_int(66));

    // Collapsed when one child hidden: handle=0, lone pane fills 100%.
    let g3 = resolve_split(
        area,
        SplitDirection::Horizontal,
        Fixed::from_f32(0.5),
        Fixed::from_int(10),
        Fixed::from_int(10),
        Fixed::from_int(4),
        true,
        false,
        false,
    );
    assert!(g3.collapsed);
    assert_eq!(g3.handle.w, Fixed::ZERO);
    assert_eq!(g3.first, area);
}

#[cfg(feature = "tui")]
#[model]
struct RatioLog {
    #[observe]
    changes: u32,
    #[observe]
    last_ratio_pct: i32,
}

#[cfg(feature = "tui")]
#[model]
impl RatioLog {
    fn record(&mut self, new_ratio: Fixed) {
        self.changes += 1;
        self.last_ratio_pct = (new_ratio * Fixed::from_int(100)).round().to_int();
    }
}

#[cfg(feature = "tui")]
#[test]
fn split_pane_drag_double_tap_keyboard_collapse_and_tui_handle() {
    let mut app = App::new(MemoryTuiSurface::new(41, 10));
    let log = app
        .add_model(RatioLog {
            changes: 0,
            last_ratio_pct: 50,
        })
        .finish();
    let log_ui = log.share();

    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            SplitPane (
                id: "split",
                width: 41,
                height: 10,
                ratio: Fixed::from_f32(0.5),
                default_ratio: Fixed::from_f32(0.5),
                min_first: Fixed::from_int(5),
                min_second: Fixed::from_int(5),
                step: Fixed::from_f32(0.1)
            ) [
                Focusable,
            ] {
                View (id: "left") {
                    Text ("Left")
                }
                View (id: "right") {
                    Text ("Right")
                }
            } on RatioChanged { log_ui.record(event.new); }
        }
    });
    app.render().unwrap();

    let split = app.world.find_by_id("split").unwrap();
    let left = app.world.find_by_id("left").unwrap();
    let right = app.world.find_by_id("right").unwrap();

    // 41 cols = 20 left + 1 handle (col 20) + 20 right.
    assert_eq!(
        app.world.get::<ComputedRect>(left).unwrap().0.w,
        Fixed::from_int(20)
    );
    assert_eq!(
        app.world.get::<ComputedRect>(right).unwrap().0.x,
        Fixed::from_int(21)
    );
    assert_eq!(
        app.world.get::<ComputedRect>(right).unwrap().0.w,
        Fixed::from_int(20)
    );

    // Verify TUI renders crisp '│' handle in col 20!
    let col20: String = (0..10)
        .map(|row| app.backend.grid().get(20, row).map_or(" ", |c| c.symbol()))
        .collect();
    assert!(
        col20.chars().all(|c| c == '│'),
        "TUI SplitPane handle must render '│' across col 20, got: {col20:?}"
    );

    // Drag handle from col 20 to col 10 -> left shrinks to 10, right grows to 30!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(20),
        y: Fixed::from_int(5),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 0,
        x: Fixed::from_int(10),
        y: Fixed::from_int(5),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 0,
        button: PointerButton::Primary,
        x: Fixed::from_int(10),
        y: Fixed::from_int(5),
    });
    app.render().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(left).unwrap().0.w,
        Fixed::from_int(10)
    );
    assert_eq!(
        app.world.get::<ComputedRect>(right).unwrap().0.w,
        Fixed::from_int(30)
    );
    assert_eq!(log.last_ratio_pct(), 25);

    // Keyboard ArrowRight on focused SplitPane steps by +0.1 (0.25 -> 0.35 -> 14 cols)!
    assert!(focus_entity(&mut app.world, split));
    press_key(&mut app, 0, Some(PhysicalKey::ArrowRight));
    app.render().unwrap();
    assert_eq!(log.last_ratio_pct(), 35);
    assert_eq!(
        app.world.get::<ComputedRect>(left).unwrap().0.w,
        Fixed::from_int(14)
    );

    // Double-tap handle at col 14 resets ratio to default_ratio (0.5 -> 20 cols)!
    click(&mut app, 14, 5);
    click(&mut app, 14, 5);
    app.render().unwrap();
    assert_eq!(log.last_ratio_pct(), 50);
    assert_eq!(
        app.world.get::<ComputedRect>(left).unwrap().0.w,
        Fixed::from_int(20)
    );

    // Auto-collapse when second pane is authored Hidden: handle disappears, left fills all 41 cols!
    app.world.insert(right, Hidden);
    app.world.mark_subtree_dirty(split);
    app.render().unwrap();
    assert_eq!(
        app.world.get::<ComputedRect>(left).unwrap().0.w,
        Fixed::from_int(41)
    );
}

#[cfg(feature = "tui")]
#[test]
fn popover_renders_and_flips_cleanly_in_tui_native() {
    let mut app = App::new(MemoryTuiSurface::new(30, 10));
    let main_root = app.spawn_root().id();
    app.compose(main_root, |cx| {
        ui! {
            Column (width: 30, height: 10) {
                View (height: 8)
                Button (id: "bottom_btn", text: "Open", width: 8, height: 1)
            }
        }
    });
    let trigger = app.world.find_by_id("bottom_btn").unwrap();
    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, move |cx| {
        ui! {
            Column (
                id: "tui_pop",
                width: 12,
                height: 3,
                border: (ColorToken::Primary, 1),
                bg_color: ColorToken::Surface
            ) [
                Popover::at_entity(trigger).with_placement(Placement::BottomStart),
            ] {
                Text ("Menu")
            }
        }
    });
    app.render().unwrap();

    let pop = app.world.find_by_id("tui_pop").unwrap();
    let pop_rect = app.world.get::<ComputedRect>(pop).unwrap().0;
    // Trigger sits at y = 8; 3-row popover cannot fit below (8 + 1 + 3 > 10) -> flips above (y = 5)!
    assert_eq!(pop_rect.y, Fixed::from_int(5));
    let plain = app.backend.to_plain_text();
    assert!(
        plain.contains("Menu") && plain.contains('┌'),
        "TUI Popover must render bordered menu text cleanly, got:\n{plain}"
    );
}

#[test]
fn split_pane_vertical_orientation_and_gui_pixel_rendering() {
    use mirui::surface::FramebufferAccess;

    let mut app = App::headless(80, 81);
    let handle_col = Color::rgb(220, 80, 40);
    let root = app.spawn_root().id();
    app.compose(root, move |cx| {
        ui! {
            SplitPane (
                id: "vsplit",
                orientation: SplitDirection::Vertical,
                width: 80,
                height: 81,
                ratio: Fixed::HALF,
                min_first: 10,
                min_second: 10,
                handle_size: 5,
                handle_color: handle_col
            ) {
                View (id: "top_pane", bg_color: Color::rgb(20, 20, 30))
                View (id: "bot_pane", bg_color: Color::rgb(30, 20, 20))
            }
        }
    });
    app.render().unwrap();

    let top = app.world.find_by_id("top_pane").unwrap();
    let bot = app.world.find_by_id("bot_pane").unwrap();
    let top_rect = app.world.get::<ComputedRect>(top).unwrap().0;
    let bot_rect = app.world.get::<ComputedRect>(bot).unwrap().0;
    // 81 - 5 handle = 76 -> 38 top, 5 handle (y = 38..43), 38 bottom (y = 43..81).
    assert_eq!(top_rect, Rect::new(0, 0, 80, 38));
    assert_eq!(bot_rect, Rect::new(0, 43, 80, 38));

    // Verify GUI framebuffer drew a visible warm handle stripe at (40, 40) (blended over dark bg).
    let fb = app.backend.framebuffer();
    let px = fb.read_pixels().unwrap();
    let off = (40 * 80 + 40) * 4;
    let r = px.bytes()[off];
    let g = px.bytes()[off + 1];
    let b = px.bytes()[off + 2];
    assert!(
        r > 120 && r > g && r > b,
        "Expected warm SplitPane handle pixel at (40,40), got ({r},{g},{b})"
    );
    drop(px);
    drop(fb);

    // Drag vertical handle upward from y = 40 to y = 20 -> top pane shrinks!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(40),
        y: Fixed::from_int(40),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: Fixed::from_int(40),
        y: Fixed::from_int(20),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(40),
        y: Fixed::from_int(20),
    });
    app.render().unwrap();
    assert!(
        app.world.get::<ComputedRect>(top).unwrap().0.h < Fixed::from_int(30),
        "Dragging vertical SplitPane handle upward must shrink top pane"
    );
}

#[test]
fn split_pane_scrolled_drag_and_hover_clear_work_in_local_coords() {
    let mut app = App::headless(120, 100);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Scroll (id: "outer_scroll", width: 120, height: 80) {
                Column (width: 120, height: 200) {
                    View (width: 120, height: 60)
                    SplitPane (
                        id: "nested_split",
                        orientation: SplitDirection::Horizontal,
                        width: 100,
                        height: 40,
                        ratio: Fixed::HALF,
                        min_first: 10,
                        min_second: 10,
                        handle_size: 4
                    ) {
                        View (id: "ns_left")
                        View (id: "ns_right")
                    }
                }
            }
        }
    });
    app.render().unwrap();

    // Scroll outer container down by 40px -> nested SplitPane is now visually at y = 20..60!
    let scroller = app.world.find_by_id("outer_scroll").unwrap();
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(40);
    app.world.mark_subtree_dirty(scroller);
    app.render().unwrap();

    // Handle is at local x = 48..52, screen y = 20..60. Drag from (50, 35) to (30, 35)!
    app.send_input(InputEvent::PointerDown {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(50),
        y: Fixed::from_int(35),
    });
    app.send_input(InputEvent::PointerMove {
        kind: PointerKind::Mouse,
        id: 1,
        x: Fixed::from_int(30),
        y: Fixed::from_int(35),
    });
    app.send_input(InputEvent::PointerUp {
        kind: PointerKind::Mouse,
        id: 1,
        button: PointerButton::Primary,
        x: Fixed::from_int(30),
        y: Fixed::from_int(35),
    });
    app.render().unwrap();

    let left = app.world.find_by_id("ns_left").unwrap();
    assert!(
        app.world.get::<ComputedRect>(left).unwrap().0.w < Fixed::from_int(36),
        "Dragging SplitPane handle inside scrolled ancestor must shrink left pane, got {:?}",
        app.world.get::<ComputedRect>(left).unwrap().0
    );
}

#[test]
fn popover_auto_width_stability_and_escape_precedence() {
    use mirui::app::plugins::{ArrowFocus, KeyboardFocusPlugin};
    use mirui::input::event::focus::FocusState;

    #[model]
    struct EscState {
        #[observe]
        pop1_open: bool,
        #[observe]
        pop2_open: bool,
    }
    #[model]
    impl EscState {
        fn close_1(&mut self) {
            self.pop1_open = false;
        }
        fn close_2(&mut self) {
            self.pop2_open = false;
        }
    }

    let mut app = App::headless(200, 120);
    app.add_plugin(
        KeyboardFocusPlugin::new()
            .with_arrows(ArrowFocus::Off)
            .with_escape_blur(true),
    );
    let st = app
        .add_model(EscState {
            pop1_open: true,
            pop2_open: true,
        })
        .finish();
    let s1 = st.share();
    let s1_close = st.share();
    let s2 = st.share();
    let s2_close = st.share();

    let main_root = app.spawn_root().id();
    app.compose(main_root, |cx| {
        ui! {
            Row (width: 200, height: 120) {
                Spacer ()
                Button (id: "edge_anchor", text: "Go", width: 32, height: 20) [
                    Focusable,
                ]
            }
        }
    });
    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, move |cx| {
        ui! {
            Stack (grow: Fixed::ONE) {
                if ${ s1.pop1_open() } {
                    Column (id: "auto_pop_1", padding: 4) [
                        Popover::at_entity(id("edge_anchor"))
                            .with_placement(Placement::BottomStart)
                            .with_offset(2),
                    ] {
                        Text ("Auto-sized popover label")
                    } on PopoverDismissed { s1_close.close_1(); }
                }
                if ${ s2.pop2_open() } {
                    Column (id: "auto_pop_2", padding: 4) [
                        Popover::at_entity(id("edge_anchor"))
                            .with_placement(Placement::BottomEnd)
                            .with_offset(2),
                    ] {
                        Text ("Topmost")
                    } on PopoverDismissed { s2_close.close_2(); }
                }
            }
        }
    });

    app.render().unwrap();
    let p1 = app.world.find_by_id("auto_pop_1").unwrap();
    let w1 = app.world.get::<ComputedRect>(p1).unwrap().0.w;
    app.render().unwrap();
    let w2 = app.world.get::<ComputedRect>(p1).unwrap().0.w;
    app.render().unwrap();
    let w3 = app.world.get::<ComputedRect>(p1).unwrap().0.w;
    assert_eq!(
        w1, w2,
        "Absolute Auto popover width must not shrink on frame 2"
    );
    assert_eq!(
        w2, w3,
        "Absolute Auto popover width must not shrink on frame 3"
    );

    // Focus the anchor button, then press Escape three times:
    // 1st Esc -> closes ONLY topmost popover (pop2), keeping pop1 and focus intact!
    // 2nd Esc -> closes pop1, keeping focus intact!
    // 3rd Esc -> blurs keyboard focus!
    let anchor = app.world.find_by_id("edge_anchor").unwrap();
    assert!(focus_entity(&mut app.world, anchor));

    press_key(&mut app, KEY_ESCAPE, Some(PhysicalKey::Escape));
    app.render().unwrap();
    assert!(!st.pop2_open(), "1st Escape must dismiss topmost popover");
    assert!(st.pop1_open(), "1st Escape must NOT dismiss lower popover");
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(anchor),
        "1st Escape must dismiss popover before blurring focus"
    );

    press_key(&mut app, KEY_ESCAPE, Some(PhysicalKey::Escape));
    app.render().unwrap();
    assert!(!st.pop1_open(), "2nd Escape must dismiss remaining popover");
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(anchor)
    );

    press_key(&mut app, KEY_ESCAPE, Some(PhysicalKey::Escape));
    app.render().unwrap();
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        None,
        "3rd Escape with no open popovers must blur focus"
    );
}

#[test]
fn split_pane_settles_cleanly_without_layout_ping_pong_and_wraps_text_to_split_width() {
    use mirui::ui::widgets::{SplitDirection, TableColumn};
    use std::borrow::Cow;

    static COLS: &[TableColumn] = &[
        TableColumn::const_fill("NAME", Fixed::ONE).with_min_width_fixed(Fixed::from_int(8)),
        TableColumn::const_px("VAL", Fixed::from_int(6)),
    ];

    let mut app = App::headless(200, 120);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Column (grow: Fixed::ONE) {
                SplitPane (
                    id: "settled_split",
                    grow: Fixed::ONE,
                    orientation: SplitDirection::Horizontal,
                    ratio: Fixed::from_f32(0.25),
                    min_first: Fixed::from_int(20),
                    min_second: Fixed::from_int(20),
                    handle_size: Fixed::from_int(4)
                ) {
                    Column (id: "pane_a", grow: Fixed::ONE, min_width: 0) {
                        Table (
                            height: 60,
                            columns: Cow::Borrowed(COLS),
                            items: 4,
                            row_height: 16,
                            header_height: 16
                        )
                    }
                    Column (id: "pane_b", grow: Fixed::ONE, min_width: 0) {
                        Text (
                            id: "wrapped_text",
                            text: "Alpha beta gamma delta epsilon zeta eta theta iota kappa lambda"
                        )
                    }
                }
            }
        }
    });

    // First render must settle SplitPane + Table without hitting MAX_LAYOUT_BINDING_UPDATES!
    app.render().unwrap();
    let pane_a = app.world.find_by_id("pane_a").unwrap();
    let pane_b = app.world.find_by_id("pane_b").unwrap();
    let rect_a = app.world.get::<ComputedRect>(pane_a).unwrap().0;
    let rect_b = app.world.get::<ComputedRect>(pane_b).unwrap().0;
    // 200 - 4 handle = 196 avail -> 25% = 49, 75% = 147.
    assert_eq!(rect_a.w, Fixed::from_int(49));
    assert_eq!(rect_b.x, Fixed::from_int(53));
    assert_eq!(rect_b.w, Fixed::from_int(147));

    // Critically: subsequent idle frames must report ZERO dirty regions (no `bindings_pending` loop!).
    assert!(
        app.dirty_regions().unwrap().is_empty(),
        "Idle SplitPane + Table frame must settle cleanly with empty dirty_regions (no 33-pass ping-pong)"
    );
    assert!(
        !app.render_dirty().is_err(),
        "Idle render_dirty after SplitPane must succeed"
    );
    assert!(app.dirty_regions().unwrap().is_empty());

    // Shrinking the viewport must shrink both panes cleanly and settle again with empty dirty_regions!
    app.backend.resize(100, 120);
    app.render().unwrap();
    let rect_a2 = app.world.get::<ComputedRect>(pane_a).unwrap().0;
    let rect_b2 = app.world.get::<ComputedRect>(pane_b).unwrap().0;
    // 100 - 4 handle = 96 avail -> 25% = 24, 75% = 72.
    assert_eq!(rect_a2.w, Fixed::from_int(24));
    assert_eq!(rect_b2.x, Fixed::from_int(28));
    assert_eq!(rect_b2.w, Fixed::from_int(72));
    assert!(
        app.dirty_regions().unwrap().is_empty(),
        "Resized SplitPane must also settle cleanly with empty dirty_regions"
    );
}

#[test]
fn split_pane_nested_auto_sized_and_direct_leaf_style_mutation_settle_cleanly() {
    // 1. Nested SplitPane (Outer -> Inner) must settle on ratio change & viewport shrink
    //    without stale child widths or `bindings_pending` warnings.
    {
        let mut app = App::headless(200, 100);
        let root = app.spawn_root().id();
        app.compose(root, |cx| {
            ui! {
                SplitPane (
                    id: "outer",
                    grow: Fixed::ONE,
                    orientation: SplitDirection::Horizontal,
                    ratio: Fixed::HALF,
                    min_first: Fixed::from_int(20),
                    min_second: Fixed::from_int(20),
                    handle_size: Fixed::from_int(4)
                ) {
                    SplitPane (
                        id: "inner",
                        orientation: SplitDirection::Horizontal,
                        ratio: Fixed::HALF,
                        min_first: Fixed::from_int(10),
                        min_second: Fixed::from_int(10),
                        handle_size: Fixed::from_int(4)
                    ) {
                        View (id: "in_a")
                        View (id: "in_b")
                    }
                    View (id: "outer_b")
                }
            }
        });
        app.render().unwrap();
        let inner = app.world.find_by_id("inner").unwrap();
        let in_a = app.world.find_by_id("in_a").unwrap();
        let in_b = app.world.find_by_id("in_b").unwrap();
        // Outer: 200 - 4 = 196 -> 98/98; Inner: 98 - 4 = 94 -> 47/47.
        assert_eq!(
            app.world.get::<ComputedRect>(inner).unwrap().0.w,
            Fixed::from_int(98)
        );
        assert_eq!(
            app.world.get::<ComputedRect>(in_a).unwrap().0.w,
            Fixed::from_int(47)
        );
        assert_eq!(
            app.world.get::<ComputedRect>(in_b).unwrap().0.w,
            Fixed::from_int(47)
        );
        assert!(app.dirty_regions().unwrap().is_empty());

        // Shrink viewport to 100: Outer 100 - 4 = 96 -> 48/48; Inner 48 - 4 = 44 -> 22/22.
        app.backend.resize(100, 100);
        app.render().unwrap();
        assert_eq!(
            app.world.get::<ComputedRect>(inner).unwrap().0.w,
            Fixed::from_int(48)
        );
        assert_eq!(
            app.world.get::<ComputedRect>(in_a).unwrap().0.w,
            Fixed::from_int(22)
        );
        assert_eq!(
            app.world.get::<ComputedRect>(in_b).unwrap().0.w,
            Fixed::from_int(22)
        );
        assert!(
            app.dirty_regions().unwrap().is_empty(),
            "Nested SplitPane resize must settle cleanly in a single frame"
        );
    }

    // 2. Auto-sized SplitPane inside a Row must grow/shrink with viewport instead of latching
    //    to its first-frame pixel width.
    {
        let mut app = App::headless(200, 60);
        let root = app.spawn_root().id();
        app.compose(root, |cx| {
            ui! {
                Row (grow: Fixed::ONE) {
                    SplitPane (
                        id: "auto_split",
                        orientation: SplitDirection::Horizontal,
                        ratio: Fixed::HALF,
                        min_first: Fixed::from_int(10),
                        min_second: Fixed::from_int(10),
                        handle_size: Fixed::from_int(4)
                    ) {
                        Column (id: "auto_a", grow: Fixed::ONE)
                        Column (id: "auto_b", grow: Fixed::ONE)
                    }
                }
            }
        });
        app.render().unwrap();
        let split = app.world.find_by_id("auto_split").unwrap();
        assert_eq!(
            app.world.get::<ComputedRect>(split).unwrap().0.w,
            Fixed::from_int(200)
        );

        app.backend.resize(300, 60);
        app.render().unwrap();
        assert_eq!(
            app.world.get::<ComputedRect>(split).unwrap().0.w,
            Fixed::from_int(300),
            "Auto-sized SplitPane must expand when viewport grows"
        );

        app.backend.resize(120, 60);
        app.render().unwrap();
        assert_eq!(
            app.world.get::<ComputedRect>(split).unwrap().0.w,
            Fixed::from_int(120),
            "Auto-sized SplitPane must shrink when viewport narrows"
        );
    }

    // 3. Mutating Style on a direct empty leaf child of a fixed SplitPane must never collapse
    //    its width to 0 via `try_update_local_leaf_geometry`.
    {
        let mut app = App::headless(400, 200);
        let root = app.spawn_root().id();
        app.compose(root, |cx| {
            ui! {
                SplitPane (
                    id: "fixed_split",
                    width: 400,
                    height: 200,
                    orientation: SplitDirection::Horizontal,
                    ratio: Fixed::HALF,
                    min_first: Fixed::from_int(20),
                    min_second: Fixed::from_int(20),
                    handle_size: Fixed::from_int(4)
                ) {
                    View (id: "leaf_a")
                    View (id: "leaf_b")
                }
            }
        });
        app.render().unwrap();
        let leaf_b = app.world.find_by_id("leaf_b").unwrap();
        assert_eq!(
            app.world.get::<ComputedRect>(leaf_b).unwrap().0.w,
            Fixed::from_int(198)
        );

        // Mutate leaf_b's Style directly (triggering Dirty on a single leaf under fixed SplitPane).
        app.world
            .get_mut::<mirui::ui::Style>(leaf_b)
            .unwrap()
            .layout
            .padding
            .left = mirui::types::Dimension::px(2);
        app.world.invalidate(leaf_b);
        app.render().unwrap();
        assert_eq!(
            app.world.get::<ComputedRect>(leaf_b).unwrap().0.w,
            Fixed::from_int(198),
            "Direct leaf child of SplitPane must retain split width after Style mutation"
        );
    }

    // 4. Direct SplitPane orientation flip (`Vertical -> Horizontal`, `ratio = 1.0`) must update
    //    default `Auto`-min child cross-axis height AND settle with zero leaked `Dirty` on `Text`.
    {
        let mut app = App::headless(102, 100);
        let root = app.spawn_root().id();
        app.compose(root, |cx| {
            ui! {
                SplitPane (
                    id: "flip_split",
                    width: 102,
                    height: 100,
                    orientation: SplitDirection::Vertical,
                    ratio: Fixed::HALF,
                    handle_size: Fixed::from_int(4)
                ) {
                    Column (id: "flip_a") {
                        Text ("Wrap text inside pane A for layout handle check", id: "flip_txt")
                    }
                    View (id: "flip_b")
                }
            }
        });
        app.render().unwrap();
        let split = app.world.find_by_id("flip_split").unwrap();
        let flip_a = app.world.find_by_id("flip_a").unwrap();
        let flip_txt = app.world.find_by_id("flip_txt").unwrap();
        assert_eq!(
            app.world.get::<ComputedRect>(flip_a).unwrap().0,
            Rect::new(0, 0, 102, 48)
        );

        // Mutate orientation & ratio directly -> target for flip_a becomes (0, 0, 98, 100).
        {
            let s = app.world.get_mut::<SplitPane>(split).unwrap();
            s.orientation = SplitDirection::Horizontal;
            s.ratio = Fixed::ONE;
        }
        app.world.invalidate_visual(split);
        app.render().unwrap();
        assert_eq!(
            app.world.get::<ComputedRect>(flip_a).unwrap().0,
            Rect::new(0, 0, 98, 100),
            "Direct orientation flip must expand Auto-min child cross-axis height from 48 to 100"
        );
        assert!(
            !app.world.has::<mirui::ui::dirty::Dirty>(flip_txt),
            "TextLayoutHandle update inside SplitPane must not leak Dirty onto Text after layout"
        );
        assert!(app.dirty_regions().unwrap().is_empty());
    }

    // 5. A SizeObserver mutating a non-Style layout component (`Text`) between Pass 0 and Pass 1
    //    must invalidate Pass 1 reuse so the new text height is laid out immediately.
    {
        let mut app = App::headless(200, 200);
        let root = app.spawn_root().id();
        app.compose(root, |cx| {
            ui! {
                Column (id: "obs_box", width: 200, height: 200) {
                    Text ("Hi", id: "obs_label") on SizeChanged(grow_label_on_size::callback())
                }
            }
        });
        app.render().unwrap();
        let label = app.world.find_by_id("obs_label").unwrap();
        let single_line_h = Fixed::from_int(20);
        let rect = app.world.get::<ComputedRect>(label).unwrap().0;
        assert!(
            rect.h > single_line_h,
            "SizeObserver non-Style Text mutation must trigger Pass 1 relayout (expected multi-line height > 20, got {:?})",
            rect
        );
    }
}

#[mirui::event]
fn grow_label_on_size(
    node: entity!(),
    _ev: event!(mirui::input::event::layout::SizeChanged),
    texts: query!(mut mirui::ui::widgets::Text),
) {
    if let Some(mut t) = texts.get(node)
        && t.resolve(None).as_ref() == "Hi"
    {
        t.set_content("Line one\nLine two\nLine three");
    }
}

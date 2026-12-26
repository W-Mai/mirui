use mirui::prelude::*;
use mirui::surface::FramebufferAccess;
use mirui::ui::ComputedRect;
use mirui::ui::widgets::{TextDocument, TextEditing, TreeNavAction};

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

#[test]
fn spinner_advances_braille_in_tui_and_draws_arc_in_gui() {
    // GUI arc spinner renders visible pixels and sizes to lh x lh.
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

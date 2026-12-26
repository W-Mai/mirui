//! Cross-backend workbench demo exercising `Spinner`, `Divider`, `SplitPane`,
//! `TreeProjection` + `TreeGuides` + `TreeNavigation`, virtualized `Table` + `ListSelection`,
//! `Scrollbar`, `TextInput` auto-grow, `Popover` (on `AppLayer::Top`), `KeymapPlugin` + `HelpBar`,
//! and `PickerFilter`.

#[cfg(feature = "std")]
extern crate alloc;

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_least(320, 320);

#[cfg(feature = "std")]
mod imp {
    use alloc::borrow::Cow;
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;

    use crate::app::plugins::{
        ArrowFocus, KeyBinding, KeyChord, KeyStroke, KeyboardFocusPlugin, KeymapPlugin,
        KeymapTriggered,
    };
    use crate::app::{App, AppLayer, RendererFactory};
    use crate::ecs::Entity;
    use crate::input::event::contract::Event;
    use crate::input::event::focus::Focusable;
    use crate::input::event::input::PhysicalKey;
    use crate::prelude::*;
    use crate::surface::Surface;
    use crate::ui::theme::ColorToken;
    use crate::ui::widgets::lazy_list::CreateCell;
    use crate::ui::widgets::{
        ListItem, ParagraphStyle, Placeholder, TextAlign, TextDocument, TextEditing,
    };

    const SERVICE_ROWS: [(&str, &str, u8); 8] = [
        ("api-gateway", "RUN", 42),
        ("auth-worker", "RUN", 19),
        ("cache-redis", "RUN", 63),
        ("db-primary", "RUN", 78),
        ("ingest-bus", "WARN", 89),
        ("metrics-agg", "RUN", 24),
        ("search-idx", "IDLE", 8),
        ("trace-sink", "RUN", 35),
    ];

    const SERVICE_COLUMNS: &[TableColumn] = &[
        TableColumn::const_fill("Service", Fixed::ONE)
            .with_min_width_fixed(Fixed::from_int(84))
            .sortable(),
        TableColumn::const_px("State", Fixed::from_int(52)).sortable(),
        TableColumn::const_px("CPU", Fixed::from_int(44))
            .with_align(TextAlign::End)
            .sortable(),
    ];

    const TREE_LABELS: [&str; 8] = [
        "mirui/",
        "widgets/",
        "scrollbar.rs",
        "table.rs",
        "popover.rs",
        "split_pane.rs",
        "docs/",
        "tui-backend.md",
    ];

    #[crate::component]
    struct FilterInput;

    struct StaticTree {
        expanded: [bool; 8],
    }

    impl TreeSource for StaticTree {
        fn root_count(&self) -> usize {
            1
        }

        fn root_at(&self, _index: usize) -> TreeNodeId {
            TreeNodeId(0)
        }

        fn child_count(&self, id: TreeNodeId) -> usize {
            match id.0 {
                0 => 2, // widgets/, docs/
                1 => 4, // scrollbar.rs, table.rs, popover.rs, split_pane.rs
                6 => 1, // tui-backend.md
                _ => 0,
            }
        }

        fn child_at(&self, id: TreeNodeId, index: usize) -> TreeNodeId {
            match (id.0, index) {
                (0, 0) => TreeNodeId(1),
                (0, 1) => TreeNodeId(6),
                (1, 0) => TreeNodeId(2),
                (1, 1) => TreeNodeId(3),
                (1, 2) => TreeNodeId(4),
                (1, 3) => TreeNodeId(5),
                (6, 0) => TreeNodeId(7),
                _ => TreeNodeId(0),
            }
        }

        fn is_expanded(&self, id: TreeNodeId) -> bool {
            self.expanded.get(id.0 as usize).copied().unwrap_or(false)
        }
    }

    #[crate::model]
    struct WorkbenchDemoState {
        #[observe]
        streaming: bool,
        #[observe]
        popover_open: bool,
        #[observe]
        tree_count: u32,
        #[observe]
        tree_rev: u32,
        #[observe]
        service_count: u32,
        #[observe]
        service_rev: u32,
        #[observe]
        sort_col: usize,
        #[observe]
        sort_desc: bool,
        #[observe]
        status: String,
        active_query: String,
        tree_expanded: [bool; 8],
        projection: TreeProjection,
        filter: PickerFilter,
        service_order: Vec<usize>,
    }

    impl WorkbenchDemoState {
        fn new() -> Self {
            let mut expanded = [false; 8];
            expanded[0] = true;
            expanded[1] = true;
            expanded[6] = true;
            let mut projection = TreeProjection::with_capacity(8);
            projection.rebuild(&StaticTree { expanded });
            let mut filter = PickerFilter::with_capacity(8);
            filter.filter("", SERVICE_ROWS.iter().map(|r| r.0));
            let service_order: Vec<usize> = (0..SERVICE_ROWS.len()).collect();
            Self {
                streaming: true,
                popover_open: false,
                tree_count: projection.len() as u32,
                tree_rev: 1,
                service_count: service_order.len() as u32,
                service_rev: 1,
                sort_col: 0,
                sort_desc: false,
                status: String::from("Ready · 8 services"),
                active_query: String::new(),
                tree_expanded: expanded,
                projection,
                filter,
                service_order,
            }
        }

        fn rebuild_tree(&mut self) {
            let tree = StaticTree {
                expanded: self.tree_expanded,
            };
            self.projection.rebuild(&tree);
            self.tree_count = self.projection.len() as u32;
            self.tree_rev = self.tree_rev.wrapping_add(1);
        }

        fn rebuild_services(&mut self) {
            self.filter
                .filter(&self.active_query, SERVICE_ROWS.iter().map(|r| r.0));
            self.service_order.clear();
            for i in 0..self.filter.len() {
                if let Some(idx) = self.filter.source_index(i) {
                    self.service_order.push(idx);
                }
            }
            let col = self.sort_col;
            let desc = self.sort_desc;
            self.service_order.sort_by(|&a, &b| {
                let ord = match col {
                    1 => SERVICE_ROWS[a].1.cmp(SERVICE_ROWS[b].1),
                    2 => SERVICE_ROWS[a].2.cmp(&SERVICE_ROWS[b].2),
                    _ => SERVICE_ROWS[a].0.cmp(SERVICE_ROWS[b].0),
                };
                if desc { ord.reverse() } else { ord }
            });
            self.service_count = self.service_order.len() as u32;
            self.service_rev = self.service_rev.wrapping_add(1);
        }
    }

    #[crate::model]
    impl WorkbenchDemoState {
        fn toggle_streaming(&mut self) {
            self.streaming = !self.streaming;
            self.status = if self.streaming {
                String::from("Telemetry live")
            } else {
                String::from("Telemetry paused")
            };
        }

        fn toggle_popover(&mut self) {
            self.popover_open = !self.popover_open;
        }

        fn close_popover(&mut self) {
            self.popover_open = false;
        }

        fn set_sort(&mut self, col: usize, desc: bool) {
            self.sort_col = col;
            self.sort_desc = desc;
            self.rebuild_services();
            let name = match col {
                1 => "State",
                2 => "CPU",
                _ => "Service",
            };
            self.status = format!("Sorted by {name} ({})", if desc { "desc" } else { "asc" });
        }

        fn apply_filter(&mut self, query: &str) {
            self.active_query.clear();
            self.active_query.push_str(query);
            self.rebuild_services();
            self.status = if query.is_empty() {
                format!("{} services", self.service_count)
            } else {
                format!("Filter \"{query}\" -> {} match(es)", self.service_count)
            };
        }

        fn expand_tree_row(&mut self, visible_idx: u32) {
            let Some(&row) = self.projection.rows().get(visible_idx as usize) else {
                return;
            };
            if !row.has_children {
                return;
            }
            let id = row.id.0 as usize;
            if !self.tree_expanded[id] {
                self.tree_expanded[id] = true;
                self.rebuild_tree();
                self.status = format!("Expanded {}", TREE_LABELS[id]);
            }
        }

        fn collapse_tree_row(&mut self, visible_idx: u32) {
            if let Some(&row) = self.projection.rows().get(visible_idx as usize) {
                let id = row.id.0 as usize;
                if row.has_children && self.tree_expanded[id] {
                    self.tree_expanded[id] = false;
                    self.rebuild_tree();
                    self.status = format!("Collapsed {}", TREE_LABELS[id]);
                }
            }
        }

        fn tree_row_data(&self, visible_idx: u32) -> (TreeRow, Cow<'static, str>) {
            let row = self
                .projection
                .rows()
                .get(visible_idx as usize)
                .copied()
                .unwrap_or(TreeRow {
                    id: TreeNodeId(0),
                    depth: 0,
                    has_children: false,
                    expanded: false,
                    is_last: true,
                    guides_mask: 0,
                    parent: None,
                });
            let label = TREE_LABELS
                .get(row.id.0 as usize)
                .copied()
                .unwrap_or("item");
            (row, Cow::Borrowed(label))
        }

        fn service_row_data(&self, visible_idx: u32) -> (Cow<'static, str>, Cow<'static, str>, u8) {
            let (name, st, cpu) = self
                .service_order
                .get(visible_idx as usize)
                .and_then(|&idx| SERVICE_ROWS.get(idx))
                .copied()
                .unwrap_or(("", "", 0));
            (Cow::Borrowed(name), Cow::Borrowed(st), cpu)
        }

        fn note_service_active(&mut self, idx: Option<u32>) {
            if let Some(i) = idx {
                let (name, st, cpu) = self.service_row_data(i);
                if !name.is_empty() {
                    self.status = format!("{name} [{st}] {cpu}%");
                }
            }
        }
    }

    #[crate::compose]
    fn tree_row_cell(item: model!(ListItem), state: model!(WorkbenchDemoState)) -> Entity {
        crate::ui! {
            Row (
                height: 24,
                padding: Padding::horizontal(6),
                gap: 4,
                align: AlignItems::Center,
                bg_color: ${ if item.is_active() { ColorToken::SurfaceVariant } else { ColorToken::Surface } }
            ) {
                TreeGuides (
                    depth: ${
                        {
                            let _ = state.tree_rev();
                            state.tree_row_data(item.index()).0.depth
                        }
                    },
                    has_children: ${
                        {
                            let _ = state.tree_rev();
                            state.tree_row_data(item.index()).0.has_children
                        }
                    },
                    expanded: ${
                        {
                            let _ = state.tree_rev();
                            state.tree_row_data(item.index()).0.expanded
                        }
                    },
                    is_last: ${
                        {
                            let _ = state.tree_rev();
                            state.tree_row_data(item.index()).0.is_last
                        }
                    },
                    guides_mask: ${
                        {
                            let _ = state.tree_rev();
                            state.tree_row_data(item.index()).0.guides_mask
                        }
                    }
                )
                Text (
                    ${
                        let _ = state.tree_rev();
                        state.tree_row_data(item.index()).1
                    },
                    grow: Fixed::ONE,
                    text_color: ${ if item.is_active() { ColorToken::Primary } else { ColorToken::OnSurface } }
                )
            }
        }
    }

    #[crate::event]
    fn make_tree_row(state: model!(WorkbenchDemoState), event: event!(CreateCell)) -> Entity {
        crate::ui! {
            tree_row_cell (event.item.clone(), state.clone())
        }
    }

    #[crate::compose]
    fn service_table_row(item: model!(ListItem), state: model!(WorkbenchDemoState)) -> Entity {
        crate::ui! {
            Row (
                height: 24,
                align: AlignItems::Center,
                bg_color: ${ if item.is_active() { ColorToken::SurfaceVariant } else { ColorToken::Surface } }
            ) {
                Text (
                    ${
                        {
                            let _ = state.service_rev();
                            state.service_row_data(item.index()).0
                        }
                    },
                    text_color: ${ if item.is_active() { ColorToken::Primary } else { ColorToken::OnSurface } }
                )
                Text (
                    ${
                        {
                            let _ = state.service_rev();
                            state.service_row_data(item.index()).1
                        }
                    },
                    text_color: ${
                        let _ = state.service_rev();
                        match state.service_row_data(item.index()).1.as_ref() {
                            "WARN" => ColorToken::Error,
                            "IDLE" => ColorToken::OnSurfaceVariant,
                            _ => ColorToken::Success,
                        }
                    }
                )
                Text (
                    ${
                        {
                            let _ = state.service_rev();
                            format!("{}%", state.service_row_data(item.index()).2)
                        }
                    },
                    paragraph: ParagraphStyle::label().with_align(TextAlign::End),
                    text_color: ColorToken::OnSurface
                )
            }
        }
    }

    #[crate::event]
    fn make_service_row(state: model!(WorkbenchDemoState), event: event!(CreateRow)) -> Entity {
        crate::ui! {
            service_table_row (event.item.clone(), state.clone())
        }
    }

    #[crate::event]
    fn on_filter_changed(state: model!(WorkbenchDemoState), doc: model!(TextDocument)) {
        let query = doc.read(|s| s.chars().collect::<String>());
        state.apply_filter(query.trim());
    }

    #[crate::event]
    fn reset_filter(
        state: model!(WorkbenchDemoState),
        editors: query!(mut TextEditing; with FilterInput;),
    ) {
        for mut editing in editors {
            let _ = editing.set_text("");
        }
        state.apply_filter("");
        state.close_popover();
    }

    #[crate::event]
    fn on_workbench_keymap(ev: event!(KeymapTriggered), state: model!(WorkbenchDemoState)) {
        match ev.action {
            "workbench.stream" => state.toggle_streaming(),
            "workbench.popover" => state.toggle_popover(),
            _ => {}
        }
    }

    #[crate::compose]
    fn workbench_view(state: model!(WorkbenchDemoState), filter_doc: model!(TextDocument)) {
        let editing = TextEditing::new(filter_doc.clone());
        //~focus-start
        crate::ui! {
            Column (
                grow: Fixed::ONE,
                padding: 10,
                gap: 8,
                bg_color: ColorToken::Surface
            ) {
                Row (gap: 8, align: AlignItems::Center) {
                    Spinner (active: ${ state.streaming() }, color: ColorToken::Primary)
                    Text ("Cross-Backend Workbench", text_color: ColorToken::OnSurface)
                    Spacer ()
                    Button (id: "wb_actions", text: "Actions") [
                        Focusable,
                    ] on Tap { state.toggle_popover(); }
                }
                Divider (label: "Explorer | Services")
                SplitPane (
                    grow: Fixed::ONE,
                    orientation: SplitDirection::Horizontal,
                    ratio: Fixed::from_f32(0.40),
                    min_first: 110,
                    min_second: 140
                ) {
                    Column (
                        grow: Fixed::ONE,
                        border: (ColorToken::Outline, 1),
                        border_radius: 6,
                        clip_children: true
                    ) {
                        LazyList (
                            id: "wb_tree",
                            grow: Fixed::ONE,
                            items: ${ state.tree_count() },
                            item_extent: 24
                        ) [
                            Focusable,
                            ListSelection::single().with_active(Some(ListKey::Index(0))),
                            TreeNavigation,
                            Scrollbar::vertical(),
                        ]
                            on CreateCell(make_tree_row::callback(state.clone()))
                            on TreeExpandRequested { state.expand_tree_row(event.index); }
                            on TreeCollapseRequested { state.collapse_tree_row(event.index); }
                    }
                    Column (
                        grow: Fixed::ONE,
                        border: (ColorToken::Outline, 1),
                        border_radius: 6,
                        clip_children: true
                    ) {
                        Table (
                            id: "wb_table",
                            grow: Fixed::ONE,
                            columns: Cow::Borrowed(SERVICE_COLUMNS),
                            items: ${ state.service_count() },
                            row_height: 24,
                            header_height: 26
                        ) [
                            Focusable,
                            ListSelection::single().with_active(Some(ListKey::Index(0))),
                            Scrollbar::vertical(),
                        ]
                            on CreateRow(make_service_row::callback(state.clone()))
                            on SortChanged { state.set_sort(event.column, event.descending); }
                            on ListActiveChanged { state.note_service_active(event.index); }
                    }
                }
                Row (gap: 8, align: AlignItems::Center) {
                    TextInput (
                        grow: Fixed::ONE,
                        lines: 1,
                        max_rows: 3,
                        padding: Padding::hv_px(8, 4),
                        bg_color: ColorToken::SurfaceVariant,
                        border: (ColorToken::Outline, 1),
                        border_radius: 6
                    ) [
                        FilterInput,
                        editing,
                        TextInputCaret::new(),
                        Placeholder::new("Filter services (auto-grows 1..3 rows)..."),
                    ] on TextEditing::Changed(on_filter_changed::callback(state.clone(), filter_doc))
                    Text (${ state.status() }, text_color: ColorToken::OnSurfaceVariant)
                }
                HelpBar (max_items: 4)
            }
        };
        //~focus-end
    }

    #[crate::compose]
    fn popover_layer(state: model!(WorkbenchDemoState)) {
        crate::ui! {
            if ${ state.popover_open() } {
                Column (
                    width: 170,
                    padding: 8,
                    gap: 6,
                    bg_color: ColorToken::Surface,
                    border: (ColorToken::Primary, 1),
                    border_radius: 8
                ) [
                    Popover::at_entity(id("wb_actions"))
                        .with_placement(Placement::BottomEnd)
                        .with_offset(4),
                ] {
                    Text ("Quick Actions", text_color: ColorToken::Primary)
                    Divider ()
                    Button ("Pause / Resume") [
                        Focusable,
                    ] on Tap {
                        state.toggle_streaming();
                        state.close_popover();
                    }
                    Button ("Reset Filter") [
                        Focusable,
                    ] on Tap(reset_filter::callback(state.clone()))
                } on PopoverDismissed { state.close_popover(); }
            }
        };
    }

    pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
    where
        B: Surface,
        F: RendererFactory<B>,
    {
        crate::gallery::showcase_theme::install_sample(app);
        let state = app.add_model(WorkbenchDemoState::new()).finish();
        let filter_doc = app.add_model(TextDocument::new()).finish();

        app.add_plugin(
            KeymapPlugin::new()
                .bind(KeyBinding::global(
                    KeyChord::pair(
                        KeyStroke::key(PhysicalKey::KeyG),
                        KeyStroke::key(PhysicalKey::KeyS),
                    ),
                    "workbench.stream",
                    "Stream",
                ))
                .bind(KeyBinding::global(
                    KeyChord::pair(
                        KeyStroke::key(PhysicalKey::KeyG),
                        KeyStroke::key(PhysicalKey::KeyA),
                    ),
                    "workbench.popover",
                    "Actions",
                )),
        );
        app.on_event(
            KeymapTriggered::EVENT,
            on_workbench_keymap::callback(state.clone()),
        );
        app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));

        app.compose(parent, workbench_view(state.clone(), filter_doc));

        let top_root = app.spawn_layer(AppLayer::Top).id();
        app.compose(top_root, popover_layer(state));
    }
}

#[cfg(feature = "std")]
pub use imp::setup_app;

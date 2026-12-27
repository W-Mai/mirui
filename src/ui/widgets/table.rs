use alloc::borrow::Cow;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;

use textflow::bidi::Direction;
use textflow::shaping::{ShapeRequest, ShapedGlyph, TextRange};
use textflow::unicode::Script;

use crate::ecs::{Entity, World};
use crate::input::event::contract::{Event, EventKey, WidgetConstruction, WidgetSource};
use crate::input::event::gesture::Tap;
use crate::input::event::runtime::ConstructionProvider;
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use crate::render::command::DrawCommand;
use crate::render::font::{Font, FontManager};
use crate::render::text_style::GlyphStyle;
use crate::text::{FlowPoint, GlyphId, PositionedGlyph};
use crate::types::{
    Dimension, Fixed, Point, Rect,
    fixed::{from_textflow, to_textflow},
};
use crate::ui::dirty::Dirty;
use crate::ui::layout::{FlexDirection, Position};
use crate::ui::theme::{ColorToken, ThemedColor};
use crate::ui::widgets::lazy_list::geometry::ItemGeometry;
use crate::ui::widgets::lazy_list::{CellItem, CellPool, ItemHandle, ListItems, Slot};
use crate::ui::widgets::text::TextAlign;
use crate::ui::{Children, ComputedRect, Hidden, Parent, Style};

/// Width specification for a [`TableColumn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnWidth {
    /// Fixed logical width (`px` in GUI, cells in TUI).
    Px(Fixed),
    /// Percentage (`0..=100`) of the table body viewport width.
    Percent(Fixed),
    /// Proportional share of remaining space after `Px` / `Percent` columns and gaps.
    Fill(Fixed),
}

impl Default for ColumnWidth {
    fn default() -> Self {
        Self::Fill(Fixed::ONE)
    }
}

/// Column specification for [`Table`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableColumn {
    pub title: Cow<'static, str>,
    pub width: ColumnWidth,
    pub min_width: Fixed,
    pub align: TextAlign,
    pub sortable: bool,
}

impl TableColumn {
    /// Compile-time fixed-width column constructor for zero-alloc `const` column tables.
    pub const fn const_px(title: &'static str, width: Fixed) -> Self {
        Self {
            title: Cow::Borrowed(title),
            width: ColumnWidth::Px(width),
            min_width: Fixed::ZERO,
            align: TextAlign::Start,
            sortable: false,
        }
    }

    /// Compile-time percentage-width column constructor for zero-alloc `const` column tables.
    pub const fn const_percent(title: &'static str, pct: Fixed) -> Self {
        Self {
            title: Cow::Borrowed(title),
            width: ColumnWidth::Percent(pct),
            min_width: Fixed::ZERO,
            align: TextAlign::Start,
            sortable: false,
        }
    }

    /// Compile-time proportional fill column constructor for zero-alloc `const` column tables.
    pub const fn const_fill(title: &'static str, weight: Fixed) -> Self {
        Self {
            title: Cow::Borrowed(title),
            width: ColumnWidth::Fill(weight),
            min_width: Fixed::ZERO,
            align: TextAlign::Start,
            sortable: false,
        }
    }

    /// Compile-time minimum width setter for `const` column tables.
    pub const fn with_min_width_fixed(mut self, min_width: Fixed) -> Self {
        self.min_width = min_width;
        self
    }

    pub fn px(title: impl Into<Cow<'static, str>>, width: impl Into<Fixed>) -> Self {
        Self {
            title: title.into(),
            width: ColumnWidth::Px(width.into()),
            min_width: Fixed::ZERO,
            align: TextAlign::Start,
            sortable: false,
        }
    }

    pub fn percent(title: impl Into<Cow<'static, str>>, pct: impl Into<Fixed>) -> Self {
        Self {
            title: title.into(),
            width: ColumnWidth::Percent(pct.into()),
            min_width: Fixed::ZERO,
            align: TextAlign::Start,
            sortable: false,
        }
    }

    pub fn fill(title: impl Into<Cow<'static, str>>, weight: impl Into<Fixed>) -> Self {
        Self {
            title: title.into(),
            width: ColumnWidth::Fill(weight.into()),
            min_width: Fixed::ZERO,
            align: TextAlign::Start,
            sortable: false,
        }
    }

    pub fn with_min_width(mut self, min_width: impl Into<Fixed>) -> Self {
        self.min_width = min_width.into();
        self
    }

    pub const fn with_align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }

    pub const fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }
}

/// Active sort column and direction displayed on a [`Table`] header.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableSort {
    pub column: usize,
    pub descending: bool,
}

/// Resolved logical column widths shared between the pinned header and every virtualized row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedColumns {
    pub widths: Vec<Fixed>,
    pub total_width: Fixed,
}

impl crate::ecs::Component for ResolvedColumns {}

/// Deterministically resolve column widths into `out` (reusing its buffer) and return `total_width`.
///
/// Guarantees every column meets `min_width`; if `sum(min_widths) + gaps > avail_width`,
/// `total_width` exceeds `avail_width` so the table enables lockstep horizontal scrolling.
pub fn resolve_columns(
    columns: &[TableColumn],
    avail_width: Fixed,
    column_gap: Fixed,
    out: &mut Vec<Fixed>,
) -> Fixed {
    out.clear();
    if columns.is_empty() {
        return Fixed::ZERO;
    }
    let gap = column_gap.max(Fixed::ZERO);
    let gap_total = if columns.len() > 1 {
        gap * Fixed::from_int((columns.len() - 1) as i32)
    } else {
        Fixed::ZERO
    };
    let avail = avail_width.max(Fixed::ZERO);
    out.resize(columns.len(), Fixed::ZERO);

    let mut fixed_sum = Fixed::ZERO;
    let mut fill_weight = Fixed::ZERO;
    for (i, col) in columns.iter().enumerate() {
        let min_w = col.min_width.max(Fixed::ZERO);
        match col.width {
            ColumnWidth::Px(w) => {
                let resolved = w.max(min_w);
                out[i] = resolved;
                fixed_sum += resolved;
            }
            ColumnWidth::Percent(pct) => {
                let p = pct.clamp(Fixed::ZERO, Fixed::from_int(100));
                let resolved = (avail * p / Fixed::from_int(100)).max(min_w);
                out[i] = resolved;
                fixed_sum += resolved;
            }
            ColumnWidth::Fill(w) => {
                fill_weight += w.max(Fixed::ZERO);
            }
        }
    }

    let rem = (avail - gap_total - fixed_sum).max(Fixed::ZERO);
    if fill_weight > Fixed::ZERO {
        // Two-pass water-filling freeze so min_width clamps on one Fill column
        // redistribute accurately among remaining Fill columns without overflow.
        let mut frozen_sum = Fixed::ZERO;
        let mut remaining_weight = fill_weight;
        let mut any_clamped = true;
        while any_clamped && remaining_weight > Fixed::ZERO {
            any_clamped = false;
            let free = (rem - frozen_sum).max(Fixed::ZERO);
            let pass_weight = remaining_weight;
            for (i, col) in columns.iter().enumerate() {
                if out[i] > Fixed::ZERO {
                    continue;
                }
                if let ColumnWidth::Fill(w) = col.width {
                    let w = w.max(Fixed::ZERO);
                    let share = if pass_weight > Fixed::ZERO {
                        free * w / pass_weight
                    } else {
                        Fixed::ZERO
                    };
                    let min_w = col.min_width.max(Fixed::ZERO);
                    if share < min_w {
                        out[i] = min_w;
                        frozen_sum += min_w;
                        remaining_weight -= w;
                        any_clamped = true;
                    }
                }
            }
        }
        let free = (rem - frozen_sum).max(Fixed::ZERO);
        for (i, col) in columns.iter().enumerate() {
            if out[i] > Fixed::ZERO {
                continue;
            }
            if let ColumnWidth::Fill(w) = col.width {
                let w = w.max(Fixed::ZERO);
                let share = if remaining_weight > Fixed::ZERO {
                    free * w / remaining_weight
                } else {
                    Fixed::ZERO
                };
                out[i] = share.max(col.min_width.max(Fixed::ZERO));
            }
        }
    } else {
        for (i, col) in columns.iter().enumerate() {
            if let ColumnWidth::Fill(_) = col.width {
                out[i] = col.min_width.max(Fixed::ZERO);
            }
        }
    }

    let mut sum = gap_total;
    for &w in out.iter() {
        sum += w;
    }
    sum
}

/// Construct one retained table row and return its root entity (`Row { cell0; cell1; ... }`).
///
/// Direct children `0..N` of the returned row entity are automatically sized to
/// match the table's [`ResolvedColumns`] so authors never write manual column width math.
#[mirui::native(event(no_emit))]
#[derive(Clone)]
pub struct CreateRow {
    pub item: ItemHandle,
}

impl Event for CreateRow {
    type Route = WidgetConstruction;
    type Source = WidgetSource<Table>;
    type Options = ();
}

crate::input::event::contract::widget_events! {
    Table;
    SortChanged as "TableSortChanged" { column: usize, descending: bool },
}

/// Virtualized multi-column data table with pinned sortable header, lockstep horizontal
/// scrolling, and shared column alignment across header and recycled rows.
///
/// Composes directly with `[Focusable, ListSelection::single(), Scrollbar::both()]`.
#[mirui::native(opaque(fields, owned), component)]
#[crate::component(requires(ScrollConfig, CellPool))]
#[derive(Clone)]
pub struct Table {
    #[property(layout)]
    #[native(skip)]
    pub columns: Cow<'static, [TableColumn]>,
    #[property(layout)]
    pub items: ListItems,
    /// Row height (`0` = auto from inherited `line_height`: TUI 1 row, GUI ~1.5× `line_height`).
    #[property(layout)]
    pub row_height: Fixed,
    /// Header height (`0` = auto from inherited `line_height`: TUI 1 row, GUI ~1.5× `line_height`).
    #[property(layout)]
    pub header_height: Fixed,
    #[property]
    pub sort: Option<TableSort>,
    pub header_bg: ThemedColor,
    pub header_text_color: ThemedColor,
    pub header_border_color: ThemedColor,
    /// First visible row index.
    pub visible_start: u32,
}

#[mirui::native]
impl Default for Table {
    fn default() -> Self {
        Self {
            columns: Cow::Borrowed(&[]),
            items: ListItems::default(),
            row_height: Fixed::ZERO,
            header_height: Fixed::ZERO,
            sort: None,
            header_bg: ThemedColor::Token(ColorToken::SurfaceVariant),
            header_text_color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
            header_border_color: ThemedColor::Token(ColorToken::Outline),
            visible_start: 0,
        }
    }
}

impl Table {
    #[allow(non_upper_case_globals)]
    pub const CreateRow: EventKey<CreateRow> = CreateRow::EVENT;

    pub fn new(
        columns: impl Into<Cow<'static, [TableColumn]>>,
        items: impl Into<ListItems>,
    ) -> Self {
        Self {
            columns: columns.into(),
            items: items.into(),
            ..Self::default()
        }
    }

    pub fn with_row_height(mut self, height: impl Into<Fixed>) -> Self {
        self.row_height = height.into();
        self
    }

    pub fn with_header_height(mut self, height: impl Into<Fixed>) -> Self {
        self.header_height = height.into();
        self
    }

    pub const fn with_sort(mut self, sort: Option<TableSort>) -> Self {
        self.sort = sort;
        self
    }

    pub fn with_header_bg(mut self, color: impl Into<ThemedColor>) -> Self {
        self.header_bg = color.into();
        self
    }

    pub fn with_header_text_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.header_text_color = color.into();
        self
    }

    pub fn with_header_border_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.header_border_color = color.into();
        self
    }

    pub fn build(
        columns: impl Into<Cow<'static, [TableColumn]>>,
        items: impl Into<ListItems>,
    ) -> TableBuilder {
        TableBuilder {
            table: Table::new(columns, items),
            style: (),
            properties: (),
            bindings: (),
        }
    }

    pub fn resolved_row_height(&self, line_height: Fixed) -> Fixed {
        if self.row_height > Fixed::ZERO {
            return self.row_height;
        }
        let lh = line_height.max(Fixed::ONE);
        if lh <= Fixed::ONE {
            Fixed::ONE
        } else {
            (lh + Fixed::from_int(14)).round().max(Fixed::from_int(28))
        }
    }

    pub fn resolved_header_height(&self, line_height: Fixed) -> Fixed {
        if self.header_height > Fixed::ZERO {
            return self.header_height;
        }
        let lh = line_height.max(Fixed::ONE);
        if lh <= Fixed::ONE {
            Fixed::ONE
        } else {
            (lh + Fixed::from_int(12)).round().max(Fixed::from_int(26))
        }
    }
}

pub struct TableBuilder<P = (), B = (), S = ()> {
    table: Table,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> TableBuilder<P, B, S> {
    pub fn row_height(mut self, height: impl Into<Fixed>) -> Self {
        self.table.row_height = height.into();
        self
    }

    pub fn header_height(mut self, height: impl Into<Fixed>) -> Self {
        self.table.header_height = height.into();
        self
    }

    pub fn sort(mut self, sort: Option<TableSort>) -> Self {
        self.table.sort = sort;
        self
    }

    pub fn header_bg(mut self, color: impl Into<ThemedColor>) -> Self {
        self.table.header_bg = color.into();
        self
    }

    pub fn header_text_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.table.header_text_color = color.into();
        self
    }

    pub fn header_border_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.table.header_border_color = color.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(TableBuilder, Table, data(table));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for TableBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.table);
        ((self.style, self.properties), self.bindings)
    }
}

struct TableBinding {
    items: ListItems,
    provider: Option<ConstructionProvider<CreateRow>>,
    _subscription: Option<crate::core::model::ModelSubscription>,
}

impl crate::ecs::Component for TableBinding {}

pub(crate) fn same_row_provider(
    left: Option<&ConstructionProvider<CreateRow>>,
    right: Option<&ConstructionProvider<CreateRow>>,
) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left.same_instance(right),
        (None, None) => true,
        _ => false,
    }
}

impl TableBinding {
    fn matches(&self, world: &World, entity: Entity, items: &ListItems) -> bool {
        self.items.same_source(items)
            && same_row_provider(
                self.provider.as_ref(),
                world.get::<ConstructionProvider<CreateRow>>(entity),
            )
    }
}

type TableScrollMetricsFn = fn(&World, Entity, Rect) -> Option<(Fixed, Fixed, Fixed)>;

pub(crate) struct TableDriver {
    pub(crate) header_hit_rect: fn(&World, Entity, Rect, Option<&Style>) -> Option<Rect>,
    pub(crate) scroll_metrics: TableScrollMetricsFn,
}

/// Demand-installed runtime handle keeping [`Table`] hit-testing and scroll metrics
/// dead-code eliminated in binaries that never construct a [`Table`].
pub(crate) struct TableRuntime(pub(crate) &'static TableDriver);

static TABLE_DRIVER: TableDriver = TableDriver {
    header_hit_rect: header_hit_rect_impl,
    scroll_metrics: scroll_metrics_impl,
};

pub(crate) fn install_runtime(world: &mut World) {
    if world.resource::<TableRuntime>().is_none() {
        world.insert_resource(TableRuntime(&TABLE_DRIVER));
    }
}

/// Compute `(body_viewport_height, content_width, content_height)` for `ScrollBounds`.
#[inline]
pub(crate) fn scroll_metrics(
    world: &World,
    entity: Entity,
    viewport: Rect,
) -> Option<(Fixed, Fixed, Fixed)> {
    world
        .resource::<TableRuntime>()
        .and_then(|rt| (rt.0.scroll_metrics)(world, entity, viewport))
}

fn scroll_metrics_impl(
    world: &World,
    entity: Entity,
    viewport: Rect,
) -> Option<(Fixed, Fixed, Fixed)> {
    let table = world.get::<Table>(entity)?;
    let style = world.get::<Style>(entity);
    let lh = style.map_or(Fixed::from_int(16), |s| {
        crate::ui::render_system::resolve_inherited_line_height(world, entity, s)
    });
    let header_h = table.resolved_header_height(lh).min(viewport.h);
    let row_h = table.resolved_row_height(lh);
    let body_h = (viewport.h - header_h).max(Fixed::ZERO);
    let count = table.items.count(world).unwrap_or(0);
    let content_h =
        ItemGeometry::new(count, row_h).map_or(Fixed::ZERO, |geometry| geometry.position(count));
    let content_w = world
        .get::<ResolvedColumns>(entity)
        .map_or(viewport.w, |cols| cols.total_width.max(viewport.w));
    Some((body_h, content_w, content_h))
}

#[derive(Clone, Copy)]
struct PlannedSlot {
    slot: Slot,
    next: Option<u32>,
    alive: bool,
}

#[derive(Default)]
struct TableScratch {
    tables: Vec<Entity>,
    slots: Vec<PlannedSlot>,
    targets: Vec<usize>,
    widths: Vec<Fixed>,
}

#[derive(Clone, Default)]
struct TableScratchState(Rc<RefCell<TableScratch>>);

fn row_is_valid(world: &World, cell: Entity) -> bool {
    world.get::<CellItem>(cell).is_some_and(|item| {
        world.get::<Table>(item.list).is_some_and(|table| {
            let lh = world
                .get::<Style>(item.list)
                .map_or(Fixed::from_int(16), |s| {
                    crate::ui::render_system::resolve_inherited_line_height(world, item.list, s)
                });
            let row_h = table.resolved_row_height(lh);
            table.items.count(world).is_ok_and(|count| {
                item.handle.index() < count
                    && table.items.id(item.handle.index()) == item.handle.id()
                    && ItemGeometry::new(count, row_h).is_some()
                    && world
                        .get::<TableBinding>(item.list)
                        .is_some_and(|binding| binding.matches(world, item.list, &table.items))
            })
        })
    })
}

fn dispose_rows(world: &mut World, entity: Entity) {
    while let Some(slot) = world
        .get_mut::<CellPool>(entity)
        .and_then(|pool| pool.slots.pop())
    {
        crate::input::event::retire_subtree_interaction(world, slot.entity);
        crate::ui::despawn_subtree(world, slot.entity);
    }
    world.remove::<TableBinding>(entity);
}

fn resolved_column_gap(style: Option<&Style>, line_height: Fixed) -> Fixed {
    match style.map(|s| s.layout.column_gap) {
        Some(Dimension::Px(v)) => v.max(Fixed::ZERO),
        Some(Dimension::Em(em)) => (em * line_height.max(Fixed::ONE)).max(Fixed::ZERO),
        _ => Fixed::ZERO,
    }
}

fn resolved_horizontal_inset(style: Option<&Style>, line_height: Fixed) -> (Fixed, Fixed) {
    let default_pad = if line_height <= Fixed::ONE {
        Fixed::ZERO
    } else {
        Fixed::from_int(12)
    };
    let resolve_edge = |dim: Dimension| -> Fixed {
        match dim {
            Dimension::Auto => default_pad,
            Dimension::Px(v) => v.max(Fixed::ZERO),
            Dimension::Em(em) => (em * line_height.max(Fixed::ONE)).max(Fixed::ZERO),
            _ => default_pad,
        }
    };
    match style {
        Some(s) => (
            resolve_edge(s.layout.padding.left),
            resolve_edge(s.layout.padding.right),
        ),
        None => (default_pad, default_pad),
    }
}

fn apply_row_column_widths(
    world: &mut World,
    row_entity: Entity,
    widths: &[Fixed],
    column_gap: Fixed,
    pad_l: Fixed,
    pad_r: Fixed,
) -> bool {
    let mut changed = false;
    let gap_dim = Dimension::Px(column_gap.max(Fixed::ZERO));
    let target_pad = crate::ui::layout::Padding {
        top: Dimension::ZERO,
        right: Dimension::Px(pad_r),
        bottom: Dimension::ZERO,
        left: Dimension::Px(pad_l),
    };
    if world.get::<Style>(row_entity).is_some_and(|s| {
        s.layout.direction != FlexDirection::Row
            || s.layout.column_gap != gap_dim
            || s.layout.padding != target_pad
    }) && let Some(style) = world.get_mut::<Style>(row_entity)
    {
        style.layout.direction = FlexDirection::Row;
        style.layout.column_gap = gap_dim;
        style.layout.padding = target_pad;
        changed = true;
    }
    let child_count = world
        .get::<Children>(row_entity)
        .map_or(0, |c| c.0.len())
        .min(widths.len());
    for (i, &w) in widths.iter().enumerate().take(child_count) {
        let child = world.get::<Children>(row_entity).unwrap().0[i];
        let target_w = Dimension::Px(w);
        if world.get::<Style>(child).is_some_and(|style| {
            style.layout.width != target_w
                || style.layout.min_width != Dimension::ZERO
                || style.layout.grow != Fixed::ZERO
                || style.layout.shrink != Fixed::ZERO
        }) && let Some(style) = world.get_mut::<Style>(child)
        {
            style.layout.width = target_w;
            style.layout.min_width = Dimension::ZERO;
            style.layout.grow = Fixed::ZERO;
            style.layout.shrink = Fixed::ZERO;
            world.insert(child, Dirty);
            changed = true;
        }
    }
    if changed {
        world.insert(row_entity, Dirty);
    }
    changed
}

/// Post-children pinned header hit rect so clicking a table header beats scrolled child rows.
#[inline]
pub(crate) fn header_hit_rect(
    world: &World,
    entity: Entity,
    rect: Rect,
    style: Option<&Style>,
) -> Option<Rect> {
    world
        .resource::<TableRuntime>()
        .and_then(|rt| (rt.0.header_hit_rect)(world, entity, rect, style))
}

fn header_hit_rect_impl(
    world: &World,
    entity: Entity,
    rect: Rect,
    style: Option<&Style>,
) -> Option<Rect> {
    let table = world.get::<Table>(entity)?;
    if table.columns.is_empty() {
        return None;
    }
    let bw = style.map_or(Fixed::ZERO, Style::border_inset);
    let pad = rect.inset_uniform(bw);
    if pad.w <= Fixed::ZERO || pad.h <= Fixed::ZERO {
        return None;
    }
    let lh = style.map_or(Fixed::from_int(16), |s| {
        crate::ui::render_system::resolve_inherited_line_height(world, entity, s)
    });
    let header_h = table.resolved_header_height(lh).min(pad.h);
    if header_h <= Fixed::ZERO {
        return None;
    }
    let gutter_r = world
        .get::<super::Scrollbar>(entity)
        .map_or(Fixed::ZERO, |bar| bar.gutter_insets(lh).0);
    let header_w = (pad.w - gutter_r).max(Fixed::ZERO);
    if header_w <= Fixed::ZERO {
        return None;
    }
    Some(Rect {
        x: pad.x,
        y: pad.y,
        w: header_w,
        h: header_h,
    })
}

fn update_table(
    world: &mut World,
    entity: Entity,
    slots: &mut Vec<PlannedSlot>,
    targets: &mut Vec<usize>,
    widths_scratch: &mut Vec<Fixed>,
) -> bool {
    let (items, row_h, header_h, column_gap, pad_l, pad_r, viewport_rect, total_width) = {
        let Some(table) = world.get::<Table>(entity) else {
            return false;
        };
        let style = world.get::<Style>(entity);
        let lh = style.map_or(Fixed::from_int(16), |s| {
            crate::ui::render_system::resolve_inherited_line_height(world, entity, s)
        });
        let header_h = table.resolved_header_height(lh);
        let row_h = table.resolved_row_height(lh);
        let column_gap = resolved_column_gap(style, lh);
        let (pad_l, pad_r) = resolved_horizontal_inset(style, lh);
        let viewport_rect = world
            .get::<ComputedRect>(entity)
            .map_or(Rect::ZERO, |rect| {
                crate::ui::widgets::scrollbar::scroll_viewport_rect(world, entity, rect.0, style)
            });
        let cols_avail_w = (viewport_rect.w - pad_l - pad_r).max(Fixed::ZERO);
        let cols_width = resolve_columns(
            table.columns.as_ref(),
            cols_avail_w,
            column_gap,
            widths_scratch,
        );
        let total_width = cols_width + pad_l + pad_r;
        (
            table.items.clone(),
            row_h,
            header_h,
            column_gap,
            pad_l,
            pad_r,
            viewport_rect,
            total_width,
        )
    };
    let count = match items.count(world) {
        Ok(c) => c,
        Err(error) => {
            crate::warn!("table source rejected: {}", error);
            let changed = world
                .get::<CellPool>(entity)
                .is_some_and(|pool| !pool.slots.is_empty());
            dispose_rows(world, entity);
            return changed;
        }
    };
    let provider = world
        .get::<ConstructionProvider<CreateRow>>(entity)
        .cloned();
    let binding_matches = world
        .get::<TableBinding>(entity)
        .is_some_and(|b| b.matches(world, entity, &items));
    let mut changed = false;
    if !binding_matches {
        changed |= world
            .get::<CellPool>(entity)
            .is_some_and(|pool| !pool.slots.is_empty());
        dispose_rows(world, entity);
        let binding = TableBinding {
            _subscription: items.subscribe(world, entity),
            items: items.clone(),
            provider: provider.clone(),
        };
        world.insert(entity, binding);
    }

    let cols_changed = world.get::<ResolvedColumns>(entity).is_none_or(|prev| {
        prev.total_width != total_width || prev.widths.as_slice() != widths_scratch.as_slice()
    });
    if cols_changed {
        if let Some(resolved) = world.get_mut::<ResolvedColumns>(entity) {
            resolved.widths.clear();
            resolved.widths.extend_from_slice(widths_scratch);
            resolved.total_width = total_width;
        } else {
            world.insert(
                entity,
                ResolvedColumns {
                    widths: widths_scratch.clone(),
                    total_width,
                },
            );
        }
        changed = true;
    }

    let body_viewport_h = (viewport_rect.h - header_h).max(Fixed::ZERO);
    let geometry = ItemGeometry::new(count, row_h)
        .unwrap_or_else(|| ItemGeometry::new(0, Fixed::ONE).expect("empty geometry"));
    let offset_y = world
        .get::<ScrollOffset>(entity)
        .map_or(Fixed::ZERO, |offset| offset.y);
    let visible = geometry.visible(offset_y, body_viewport_h);
    let first = visible.start;
    let capacity = geometry.capacity(body_viewport_h);
    let retained = geometry.retained(visible, capacity);
    let Some(pool) = world.get::<CellPool>(entity) else {
        return changed;
    };
    slots.clear();
    slots.extend(pool.slots.iter().map(|&slot| PlannedSlot {
        slot,
        next: None,
        alive: world.is_alive(slot.entity),
    }));
    targets.clear();
    targets.resize((retained.end - retained.start) as usize, usize::MAX);
    for (i, slot) in slots.iter_mut().enumerate() {
        if slot.alive {
            if let Some(index) = slot.slot.index.filter(|index| retained.contains(index)) {
                let target = &mut targets[(index - retained.start) as usize];
                if *target == usize::MAX {
                    *target = i;
                    slot.next = Some(index);
                }
            }
        }
    }

    let mut free = 0;
    for (offset, target) in targets.iter_mut().enumerate() {
        if *target != usize::MAX {
            continue;
        }
        let index = retained.start + offset as u32;
        while free < slots.len() && (!slots[free].alive || slots[free].next.is_some()) {
            free += 1;
        }
        if free < slots.len() {
            slots[free].next = Some(index);
            *target = free;
            free += 1;
            continue;
        }
        let Some(provider) = &provider else {
            break;
        };
        let id = items.id(index);
        let (active, selected) = super::list_selection::slot_flags(world, entity, index, id);
        let item = CellItem::new(world, entity, index, id, active, selected);
        let request = CreateRow {
            item: item.handle.clone(),
        };
        let cell = provider.invoke(world, &request, entity);
        let Some(cell) = cell else {
            break;
        };
        if !world.is_alive(entity) || !world.is_alive(cell) {
            return true;
        }
        world.insert(cell, item);
        world.reserve_component_storage::<Hidden>(
            cell.id,
            world.component_count(core::any::TypeId::of::<CellItem>()),
        );
        let gate = crate::ui::retained::RetainedEffects::new(world, row_is_valid);
        world.insert(cell, gate);
        let slot = Slot {
            entity: cell,
            index: Some(index),
        };
        let plan = PlannedSlot {
            slot,
            next: Some(index),
            alive: true,
        };
        let Some(pool) = world.get_mut::<CellPool>(entity) else {
            return true;
        };
        if let Some(dead) = slots.iter().position(|slot| !slot.alive) {
            if dead < pool.slots.len() {
                pool.slots[dead] = slot;
            } else {
                pool.slots.push(slot);
            }
            slots[dead] = plan;
            *target = dead;
        } else {
            pool.slots.push(slot);
            *target = slots.len();
            slots.push(plan);
        }
        free = slots.len();
        changed = true;
    }

    let row_width = total_width.max(viewport_rect.w);
    for (i, planned) in slots.iter().enumerate() {
        let cell = planned.slot.entity;
        if !planned.alive || !world.is_alive(cell) {
            continue;
        }
        let id = planned.next.and_then(|index| items.id(index));
        let rebound = planned.slot.index != planned.next
            || (planned.next.is_some()
                && world
                    .get::<CellItem>(cell)
                    .is_some_and(|item| item.handle.id() != id));
        if rebound {
            crate::input::event::retire_subtree_interaction(world, cell);
            if !world.is_alive(entity) || !world.is_alive(cell) {
                return true;
            }
            let Some(pool) = world.get_mut::<CellPool>(entity) else {
                return true;
            };
            if i >= pool.slots.len() {
                return true;
            }
            pool.slots[i].index = planned.next;
            changed = true;
        }
        let Some(index) = planned.next else {
            if world
                .get::<crate::ui::retained::RetainedEffects>(cell)
                .is_some_and(|gate| gate.active)
                && let Some(gate) = world.get_mut::<crate::ui::retained::RetainedEffects>(cell)
            {
                gate.active = false;
            }
            if !world.has::<Hidden>(cell) {
                world.insert(cell, Hidden);
                changed = true;
            }
            continue;
        };
        if world.has::<Hidden>(cell) {
            world.remove::<Hidden>(cell);
            changed = true;
        }
        if world
            .get::<crate::ui::retained::RetainedEffects>(cell)
            .is_some_and(|gate| !gate.active)
            && let Some(gate) = world.get_mut::<crate::ui::retained::RetainedEffects>(cell)
        {
            gate.active = true;
            crate::ui::retained::wake(world, cell);
        }
        if let Some(item) = world.get::<CellItem>(cell).map(|item| item.handle.clone()) {
            let (active, selected) = super::list_selection::slot_flags(world, entity, index, id);
            if rebound {
                item.rebind(index, id);
            }
            if item.is_active() != active || item.is_selected() != selected {
                item.set_selection(active, selected);
            }
        }

        let row_y = header_h + geometry.position(index);
        if world.get::<Style>(cell).is_some_and(|style| {
            let layout = &style.layout;
            layout.position != Position::Absolute
                || layout.left != Dimension::ZERO
                || layout.top != Dimension::Px(row_y)
                || layout.width != Dimension::Px(row_width)
                || layout.height != Dimension::Px(row_h)
        }) && let Some(style) = world.get_mut::<Style>(cell)
        {
            let layout = &mut style.layout;
            layout.position = Position::Absolute;
            layout.left = Dimension::ZERO;
            layout.top = Dimension::Px(row_y);
            layout.width = Dimension::Px(row_width);
            layout.height = Dimension::Px(row_h);
            world.insert(cell, Dirty);
            changed = true;
        }
        changed |= apply_row_column_widths(world, cell, widths_scratch, column_gap, pad_l, pad_r);
    }

    if world
        .get::<Table>(entity)
        .is_some_and(|table| table.visible_start != first)
    {
        if let Some(table_mut) = world.get_mut::<Table>(entity) {
            table_mut.visible_start = first;
        }
    }
    changed
}

pub(crate) fn reconcile(world: &mut World) -> bool {
    let runtime = match world.resource::<TableScratchState>() {
        Some(runtime) => runtime.clone(),
        None => {
            if world.query::<Table>().iter().next().is_none() {
                return false;
            }
            let runtime = TableScratchState::default();
            world.insert_resource(runtime.clone());
            runtime
        }
    };
    let Ok(mut scratch) = runtime.0.try_borrow_mut() else {
        return false;
    };
    let TableScratch {
        tables,
        slots,
        targets,
        widths,
    } = &mut *scratch;
    world.query::<Table>().collect_into(tables);
    let mut changed = false;
    for &entity in tables.iter() {
        if !crate::ui::retained::enabled(world, entity)
            || crate::ui::branch::is_hidden_in_tree(world, entity)
        {
            continue;
        }
        if update_table(world, entity, slots, targets, widths) {
            if world.is_alive(entity) {
                world.insert(entity, Dirty);
            }
            changed = true;
        }
    }
    changed
}

const HEADER_LABEL_CAP: usize = 64;

struct HeaderRun {
    glyphs: [PositionedGlyph; HEADER_LABEL_CAP],
    len: usize,
    width: Fixed,
}

fn shape_header_text(font: &Font, title: &str, suffix: &str, max_width: Fixed) -> HeaderRun {
    let blank = PositionedGlyph::new(GlyphId::new(0), FlowPoint { x: 0, y: 0 });
    let mut out = HeaderRun {
        glyphs: [blank; HEADER_LABEL_CAP],
        len: 0,
        width: Fixed::ZERO,
    };
    if max_width <= Fixed::ZERO {
        return out;
    }
    let mut shaped = [ShapedGlyph::new(GlyphId::new(0), TextRange::new(0, 0)); HEADER_LABEL_CAP];
    let mut pen_x = Fixed::ZERO;
    for part in [title, suffix] {
        if part.is_empty() {
            continue;
        }
        let req = ShapeRequest::new(part, 0..part.len(), Direction::LeftToRight, Script::Common);
        if let Ok(count) = font.shape_into(font.size, &req, &mut shaped) {
            for glyph in &shaped[..count] {
                let adv = from_textflow(glyph.advance.x);
                if out.len == HEADER_LABEL_CAP || pen_x + adv > max_width {
                    break;
                }
                out.glyphs[out.len] = PositionedGlyph::new(
                    glyph.glyph_id(),
                    FlowPoint {
                        x: to_textflow(pen_x),
                        y: 0,
                    },
                )
                .with_offset(glyph.offset)
                .with_advance(glyph.advance);
                out.len += 1;
                pen_x += adv;
            }
        } else {
            for ch in part.chars() {
                let Some(id) = font.map_char(ch) else {
                    continue;
                };
                let adv = font.glyph_advance(id, font.size).unwrap_or(Fixed::ZERO);
                if out.len == HEADER_LABEL_CAP || pen_x + adv > max_width {
                    break;
                }
                out.glyphs[out.len] = PositionedGlyph::new(
                    id,
                    FlowPoint {
                        x: to_textflow(pen_x),
                        y: 0,
                    },
                );
                out.len += 1;
                pen_x += adv;
            }
        }
    }
    out.width = pen_x;
    out
}

#[crate::event]
fn table_attach(node: entity!(), configs: query!(mut ScrollConfig)) {
    if let Some(mut config) = configs.get(node) {
        if config.direction == ScrollAxis::Vertical {
            config.direction = ScrollAxis::Both;
        }
    }
}

#[crate::view(
    component = Table,
    name = "Table",
    priority = 55,
    phase = AfterChildren,
    attach = table_attach::callback(),
    input = table_header_tap::callback(),
    systems = [table_system::system()]
)]
fn table_header_render(
    table: component!(),
    node: entity!(),
    data: query!(
        ScrollConfig,
        optional ResolvedColumns,
        optional ScrollOffset,
        optional super::Scrollbar
    ),
    theme: res!(crate::ui::Theme),
    fonts: res!(optional FontManager),
    paint: paint!(),
) {
    if table.columns.is_empty() {
        return;
    }
    let pad = paint.padding_rect();
    if pad.w <= Fixed::ZERO || pad.h <= Fixed::ZERO {
        return;
    }
    super::cell_helpers::with_paint_font(fonts.as_deref(), paint, |paint, font, lh| {
        let header_h = table.resolved_header_height(lh).min(pad.h);
        if header_h <= Fixed::ZERO {
            return;
        }

        let (resolved, scroll_x, gutter_r) = match data.get(node) {
            Some((_, resolved, offset, bar)) => (
                resolved,
                offset.map_or(Fixed::ZERO, |o| o.x),
                bar.map_or(Fixed::ZERO, |b| b.gutter_insets(lh).0),
            ),
            None => (None, Fixed::ZERO, Fixed::ZERO),
        };
        let header_w = (pad.w - gutter_r).max(Fixed::ZERO);
        if header_w <= Fixed::ZERO {
            return;
        }
        let header_rect = Rect {
            x: pad.x,
            y: pad.y,
            w: header_w,
            h: header_h,
        };
        let Some(header_clip) = paint.clip().intersect(&header_rect) else {
            return;
        };
        let state = paint.state();
        let bg = table.header_bg.resolve_in(&theme, state);
        let fg = table.header_text_color.resolve_in(&theme, state);
        let border_col = table.header_border_color.resolve_in(&theme, state);

        paint.draw_clipped(
            &DrawCommand::Fill {
                area: header_rect,
                transform: paint.transform(),
                quad: paint.quad_for(header_rect),
                color: bg,
                radius: Fixed::ZERO,
                opa: 255,
            },
            header_clip,
        );

        let is_tui_cell = lh <= Fixed::ONE;
        if !is_tui_cell && header_h >= Fixed::from_int(2) {
            let rule = Rect {
                x: header_rect.x,
                y: header_rect.y + header_rect.h - Fixed::ONE,
                w: header_rect.w,
                h: Fixed::ONE,
            };
            paint.draw_clipped(
                &DrawCommand::Fill {
                    area: rule,
                    transform: paint.transform(),
                    quad: paint.quad_for(rule),
                    color: border_col,
                    radius: Fixed::ZERO,
                    opa: 255,
                },
                header_clip,
            );
        }

        let Some(font) = font else {
            return;
        };
        let gap = resolved_column_gap(Some(paint.style()), lh);
        let (pad_l, _pad_r) = resolved_horizontal_inset(Some(paint.style()), lh);
        let active_fg = theme.resolve(ColorToken::OnSurface);
        let sort_accent = theme.resolve(ColorToken::Primary);
        let mut col_x = pad.x + pad_l - scroll_x;
        let text_y = if is_tui_cell {
            pad.y + ((header_h - Fixed::ONE).max(Fixed::ZERO) / Fixed::from_int(2)).round()
        } else {
            pad.y + ((header_h - lh) / Fixed::from_int(2)).max(Fixed::ZERO)
        };
        for (i, col) in table.columns.iter().enumerate() {
            let col_w = resolved
                .and_then(|r| r.widths.get(i).copied())
                .unwrap_or(Fixed::ZERO);
            if col_w > Fixed::ZERO {
                let col_rect = Rect {
                    x: col_x,
                    y: pad.y,
                    w: col_w,
                    h: header_h,
                };
                if let Some(col_clip) = header_clip.intersect(&col_rect) {
                    let active_sort = table.sort.filter(|sort| sort.column == i);
                    let (suffix, gui_sort_dir) = if is_tui_cell {
                        let s = match active_sort {
                            Some(sort) if sort.descending => " ▼",
                            Some(_) => " ▲",
                            None => "",
                        };
                        (s, None)
                    } else {
                        ("", active_sort.map(|s| s.descending))
                    };
                    let chevron_w = Fixed::from_int(7);
                    let chevron_gap = Fixed::from_int(5);
                    let indicator_reserve = if gui_sort_dir.is_some() {
                        chevron_gap + chevron_w
                    } else {
                        Fixed::ZERO
                    };
                    let max_text_w = (col_w - indicator_reserve).max(Fixed::ZERO);
                    let run = shape_header_text(font, col.title.as_ref(), suffix, max_text_w);
                    if run.len > 0 {
                        let total_w = run.width + indicator_reserve;
                        let tx = match col.align {
                            TextAlign::Start | TextAlign::Justify => col_x,
                            TextAlign::Center => {
                                col_x + ((col_w - total_w) / Fixed::from_int(2)).max(Fixed::ZERO)
                            }
                            TextAlign::End => col_x + (col_w - total_w).max(Fixed::ZERO),
                        };
                        let tx = if is_tui_cell { tx.round() } else { tx };
                        let title_color = if !is_tui_cell && active_sort.is_some() {
                            active_fg
                        } else {
                            fg
                        };
                        paint.draw_clipped(
                            &DrawCommand::GlyphRun {
                                pos: Point::new(tx, text_y),
                                transform: paint.transform(),
                                glyphs: &run.glyphs[..run.len],
                                font,
                                color: title_color,
                                style: GlyphStyle::PLAIN,
                                opa: 255,
                            },
                            col_clip,
                        );
                        if let Some(descending) = gui_sort_dir {
                            use crate::render::paint::Paint;
                            use crate::render::path::{Path, PathCmd};
                            use crate::render::raster::FillRule;
                            use crate::types::Transform;

                            // Sleek 7x5 open-angle vector sort chevrons (zero heap alloc).
                            const ASC_CMDS: [PathCmd; 7] = [
                                PathCmd::MoveTo(Point {
                                    x: Fixed::from_bits(128),
                                    y: Fixed::from_bits(3 * 256 + 192),
                                }),
                                PathCmd::LineTo(Point {
                                    x: Fixed::from_bits(3 * 256 + 128),
                                    y: Fixed::from_bits(128),
                                }),
                                PathCmd::LineTo(Point {
                                    x: Fixed::from_bits(6 * 256 + 128),
                                    y: Fixed::from_bits(3 * 256 + 192),
                                }),
                                PathCmd::LineTo(Point {
                                    x: Fixed::from_bits(5 * 256 + 192),
                                    y: Fixed::from_bits(4 * 256 + 128),
                                }),
                                PathCmd::LineTo(Point {
                                    x: Fixed::from_bits(3 * 256 + 128),
                                    y: Fixed::from_bits(2 * 256),
                                }),
                                PathCmd::LineTo(Point {
                                    x: Fixed::from_bits(256 + 64),
                                    y: Fixed::from_bits(4 * 256 + 128),
                                }),
                                PathCmd::Close,
                            ];
                            const DESC_CMDS: [PathCmd; 7] = [
                                PathCmd::MoveTo(Point {
                                    x: Fixed::from_bits(128),
                                    y: Fixed::from_bits(256 + 64),
                                }),
                                PathCmd::LineTo(Point {
                                    x: Fixed::from_bits(256 + 64),
                                    y: Fixed::from_bits(128),
                                }),
                                PathCmd::LineTo(Point {
                                    x: Fixed::from_bits(3 * 256 + 128),
                                    y: Fixed::from_bits(3 * 256),
                                }),
                                PathCmd::LineTo(Point {
                                    x: Fixed::from_bits(5 * 256 + 192),
                                    y: Fixed::from_bits(128),
                                }),
                                PathCmd::LineTo(Point {
                                    x: Fixed::from_bits(6 * 256 + 128),
                                    y: Fixed::from_bits(256 + 64),
                                }),
                                PathCmd::LineTo(Point {
                                    x: Fixed::from_bits(3 * 256 + 128),
                                    y: Fixed::from_bits(4 * 256 + 128),
                                }),
                                PathCmd::Close,
                            ];
                            static ASC_PATH: Path = Path::from_static(&ASC_CMDS);
                            static DESC_PATH: Path = Path::from_static(&DESC_CMDS);

                            let cx = tx + run.width + chevron_gap;
                            let cy = pad.y
                                + ((header_h - Fixed::from_int(5)) / Fixed::from_int(2)).floor();
                            let sort_path = if descending { &DESC_PATH } else { &ASC_PATH };
                            let fill_paint = Paint::Color(sort_accent);
                            paint.draw_clipped(
                                &DrawCommand::FillPath {
                                    path: sort_path,
                                    transform: paint
                                        .transform()
                                        .compose(&Transform::translate(cx, cy)),
                                    paint: &fill_paint,
                                    opa: 235,
                                    fill_rule: FillRule::NonZero,
                                },
                                col_clip,
                            );
                        }
                    }
                }
            }
            col_x += col_w + gap;
        }
    });
}

#[crate::event]
fn table_header_tap(
    node: entity!(),
    input: event!(Tap),
    tables: query!(
        mut Table,
        optional ResolvedColumns,
        optional ComputedRect,
        optional super::Scrollbar
    ),
    parents: query!(Parent),
    styles: query!(Style),
    scrolls: query!(ScrollOffset),
    fonts: res!(optional FontManager),
    commands: commands!(),
) -> bool {
    let Some((mut table, resolved, rect, scrollbar)) = tables.get(node) else {
        return false;
    };
    let Some(rect) = rect else {
        return false;
    };
    let parent_of = |e| parents.get(e).map(|p| p.0);
    let style_of = |e| styles.get(e);
    let scroll_of = |e| scrolls.get(e).copied();
    let style = style_of(node);
    let bw = style.map_or(Fixed::ZERO, Style::border_inset);
    let lh = super::cell_helpers::resolve_inherited_event_line_height(
        node,
        &parent_of,
        &style_of,
        fonts.as_deref(),
    );
    let pad_w = (rect.0.w - bw * Fixed::from_int(2)).max(Fixed::ZERO);
    let gutter_r = scrollbar.map_or(Fixed::ZERO, |bar| bar.gutter_insets(lh).0);
    let header_w = (pad_w - gutter_r).max(Fixed::ZERO);
    let header_h = table.resolved_header_height(lh);
    let (raw_local_x, raw_local_y) = super::cell_helpers::tap_local_point(
        node, rect.0, input.x, input.y, &parent_of, &scroll_of,
    );
    let local_x = raw_local_x - bw;
    let local_y = raw_local_y - bw;
    if local_x < Fixed::ZERO || local_x >= header_w || local_y < Fixed::ZERO || local_y >= header_h
    {
        return false;
    }
    let scroll_x = scroll_of(node).map_or(Fixed::ZERO, |o| o.x);
    let content_x = local_x + scroll_x;
    let gap = resolved_column_gap(style, lh);
    let (pad_l, _pad_r) = resolved_horizontal_inset(style, lh);
    let mut col_x = pad_l;
    if let Some(resolved) = resolved {
        for (i, &w) in resolved.widths.iter().enumerate() {
            let hit_start = if i == 0 { Fixed::ZERO } else { col_x };
            if content_x >= hit_start && content_x < col_x + w {
                if table.columns.get(i).is_some_and(|c| c.sortable) {
                    let descending = match table.sort {
                        Some(prev) if prev.column == i => !prev.descending,
                        _ => false,
                    };
                    table.sort = Some(TableSort {
                        column: i,
                        descending,
                    });
                    commands.emit(
                        node,
                        SortChanged {
                            column: i,
                            descending,
                        },
                    );
                }
                return true;
            }
            col_x += w + gap;
        }
    }
    // Always consume clicks inside the pinned header so scrolled rows underneath are never selected.
    true
}

pub(crate) fn table_system(world: &mut World) -> Result<(), crate::ecs::CommandError> {
    reconcile(world);
    Ok(())
}

crate::ecs::system::framework_system!(pub table_system, LazyList, expect = [Table]);

pub(crate) use table_header_render::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    table_header_render::view()
        .with_setup(install_runtime)
        .with_layout_update::<Table>(reconcile)
        .with_font_metric_layout()
}

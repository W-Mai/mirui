//! Flat visible-row tree projection adapter, indent guide connector widget,
//! and keyboard expand/collapse navigation composing with [`LazyList`](super::LazyList)
//! and [`ListSelection`].

use alloc::vec::Vec;

use crate::ecs::{Entity, World};
use crate::input::event::contract::{EntityNotification, EntitySource, Event, EventKey};
use crate::input::event::input::{KEY_LEFT, KEY_RIGHT, Key, PhysicalKey};
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::render::text_style::GlyphStyle;
use crate::text::{FlowPoint, GlyphId, PositionedGlyph};
use crate::types::{Fixed, Point, Rect, fixed::to_textflow};
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::widgets::list_selection::{ListKey, ListSelection};

/// Stable identifier for a node in a [`TreeSource`].
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TreeNodeId(pub u32);

/// One flattened visible row produced by [`TreeProjection`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeRow {
    pub id: TreeNodeId,
    pub parent: Option<TreeNodeId>,
    pub depth: u8,
    pub has_children: bool,
    pub expanded: bool,
    pub is_last: bool,
    /// Bit `d` (`0 <= d < depth`, up to 64 levels) is `1` when the ancestor at
    /// depth `d` has a following sibling and needs a continuing vertical guide bar.
    pub guides_mask: u64,
}

impl TreeRow {
    /// Format a crisp TUI prefix (`"│ ├─ ▾ "`, `"  └─ ▸ "`, `"  └─ • "`) into `out`
    /// without heap allocation. Returns the written UTF-8 prefix slice.
    pub fn format_tui_prefix<'a>(&self, out: &'a mut [u8]) -> &'a str {
        self.format_tui_prefix_with_indent(out, 2)
    }

    /// Format a crisp TUI prefix honoring a custom per-level cell indent (`>= 1`) into `out`.
    pub fn format_tui_prefix_with_indent<'a>(
        &self,
        out: &'a mut [u8],
        indent_cells: usize,
    ) -> &'a str {
        let step = indent_cells.max(1);
        let mut len = 0usize;
        let mut push = |s: &str| {
            let bytes = s.as_bytes();
            if len + bytes.len() <= out.len() {
                out[len..len + bytes.len()].copy_from_slice(bytes);
                len += bytes.len();
            }
        };

        let d = usize::from(self.depth);
        if d > 0 {
            for level in 0..(d - 1) {
                if level < 64 && ((self.guides_mask >> level) & 1) != 0 {
                    push("│");
                } else {
                    push(" ");
                }
                for _ in 1..step {
                    push(" ");
                }
            }
            if self.is_last {
                push("└");
            } else {
                push("├");
            }
            for _ in 1..step {
                push("─");
            }
        }
        if self.has_children {
            if self.expanded {
                push("▾ ");
            } else {
                push("▸ ");
            }
        } else {
            push("• ");
        }

        core::str::from_utf8(&out[..len]).unwrap_or("")
    }
}

/// Abstract hierarchy data source flattened by [`TreeProjection`].
pub trait TreeSource {
    fn root_count(&self) -> usize;
    fn root_at(&self, index: usize) -> TreeNodeId;
    fn child_count(&self, id: TreeNodeId) -> usize;
    fn child_at(&self, id: TreeNodeId, index: usize) -> TreeNodeId;
    fn is_expanded(&self, id: TreeNodeId) -> bool;
}

/// Navigation action suggested by [`TreeProjection::nav_left`] / [`TreeProjection::nav_right`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeNavAction {
    /// Expand the branch node at this id.
    Expand(TreeNodeId),
    /// Collapse the branch node at this id.
    Collapse(TreeNodeId),
    /// Move active selection to another visible flat row index (parent or first child).
    FocusRow(u32),
    /// No tree action applicable.
    None,
}

#[derive(Clone, Debug)]
struct WalkFrame {
    id: TreeNodeId,
    parent: Option<TreeNodeId>,
    depth: u8,
    is_last: bool,
    guides_mask: u64,
}

/// Reusable flat visible-row projection over any [`TreeSource`].
///
/// Retains internal `Vec` capacities across [`Self::rebuild`] calls so expanding
/// or collapsing branches performs zero steady-state allocations.
#[derive(Default, Clone, Debug)]
pub struct TreeProjection {
    rows: Vec<TreeRow>,
    stack: Vec<WalkFrame>,
}

impl TreeProjection {
    pub const fn new() -> Self {
        Self {
            rows: Vec::new(),
            stack: Vec::new(),
        }
    }

    pub fn with_capacity(rows: usize) -> Self {
        Self {
            rows: Vec::with_capacity(rows),
            stack: Vec::with_capacity(32),
        }
    }

    /// Rebuild the flat visible rows from `source` reusing allocated storage.
    pub fn rebuild<S: TreeSource>(&mut self, source: &S) {
        self.rows.clear();
        self.stack.clear();

        let root_count = source.root_count();
        for idx in (0..root_count).rev() {
            let id = source.root_at(idx);
            self.stack.push(WalkFrame {
                id,
                parent: None,
                depth: 0,
                is_last: idx + 1 == root_count,
                guides_mask: 0,
            });
        }

        while let Some(frame) = self.stack.pop() {
            let child_count = source.child_count(frame.id);
            let has_children = child_count > 0;
            let expanded = has_children && source.is_expanded(frame.id);

            self.rows.push(TreeRow {
                id: frame.id,
                parent: frame.parent,
                depth: frame.depth,
                has_children,
                expanded,
                is_last: frame.is_last,
                guides_mask: frame.guides_mask,
            });

            if expanded {
                let mut child_mask = frame.guides_mask;
                if frame.depth > 0 && !frame.is_last && frame.depth <= 64 {
                    child_mask |= 1u64 << (frame.depth - 1);
                }
                let next_depth = frame.depth.saturating_add(1);
                for idx in (0..child_count).rev() {
                    let child_id = source.child_at(frame.id, idx);
                    self.stack.push(WalkFrame {
                        id: child_id,
                        parent: Some(frame.id),
                        depth: next_depth,
                        is_last: idx + 1 == child_count,
                        guides_mask: child_mask,
                    });
                }
            }
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[inline]
    pub fn rows(&self) -> &[TreeRow] {
        &self.rows
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<TreeRow> {
        self.rows.get(index).copied()
    }

    pub fn index_of(&self, id: TreeNodeId) -> Option<usize> {
        self.rows.iter().position(|row| row.id == id)
    }

    pub fn parent_index(&self, index: usize) -> Option<usize> {
        let parent = self.rows.get(index)?.parent?;
        // Parent always precedes child in pre-order traversal.
        self.rows[..index].iter().rposition(|row| row.id == parent)
    }

    /// Standard IDE / file-manager `ArrowRight` behavior:
    /// - Collapsed branch -> `Expand(id)`
    /// - Expanded branch with visible child -> `FocusRow(index + 1)`
    /// - Leaf -> `None`
    pub fn nav_right(&self, index: usize) -> TreeNavAction {
        let Some(row) = self.get(index) else {
            return TreeNavAction::None;
        };
        if !row.has_children {
            return TreeNavAction::None;
        }
        if !row.expanded {
            return TreeNavAction::Expand(row.id);
        }
        if let Some(next) = self.get(index + 1) {
            if next.parent == Some(row.id) {
                return TreeNavAction::FocusRow((index + 1) as u32);
            }
        }
        TreeNavAction::None
    }

    /// Standard IDE / file-manager `ArrowLeft` behavior:
    /// - Expanded branch -> `Collapse(id)`
    /// - Collapsed branch or leaf with parent -> `FocusRow(parent_index)`
    /// - Root leaf / collapsed root -> `None`
    pub fn nav_left(&self, index: usize) -> TreeNavAction {
        let Some(row) = self.get(index) else {
            return TreeNavAction::None;
        };
        if row.has_children && row.expanded {
            return TreeNavAction::Collapse(row.id);
        }
        if let Some(parent_idx) = self.parent_index(index) {
            return TreeNavAction::FocusRow(parent_idx as u32);
        }
        TreeNavAction::None
    }
}

/// Emitted by [`TreeNavigation`] when `ArrowRight` is pressed on the active row.
#[mirui::native(event, name = "TreeExpandRequested")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeExpandRequested {
    pub index: u32,
}

impl Event for TreeExpandRequested {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Emitted by [`TreeNavigation`] when `ArrowLeft` is pressed on the active row.
#[mirui::native(event, name = "TreeCollapseRequested")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeCollapseRequested {
    pub index: u32,
}

impl Event for TreeCollapseRequested {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

impl crate::api::ApiEventHost for TreeNavigation {
    const NAME: &'static str = "TreeNavigation";
}

impl TreeNavigation {
    #[allow(non_upper_case_globals)]
    pub const ExpandRequested: EventKey<TreeExpandRequested> = TreeExpandRequested::EVENT;
    #[allow(non_upper_case_globals)]
    pub const CollapseRequested: EventKey<TreeCollapseRequested> = TreeCollapseRequested::EVENT;
}

/// Selector trait enabling `on TreeExpandRequested` / `on TreeCollapseRequested`
/// directly on a `LazyList` carrying `[ListSelection::single(), TreeNavigation::new()]`.
#[allow(non_upper_case_globals)]
pub trait TreeNavigationSelectors: crate::ecs::Component {
    const TreeExpandRequested: EventKey<TreeExpandRequested> = TreeExpandRequested::EVENT;
    const TreeCollapseRequested: EventKey<TreeCollapseRequested> = TreeCollapseRequested::EVENT;
}

impl<T: crate::ecs::Component> TreeNavigationSelectors for T {}

/// Attached keyboard handler for `LazyList` + [`ListSelection`] trees.
///
/// Consumes `ArrowLeft` / `ArrowRight` when a row is active and emits
/// [`TreeCollapseRequested`] / [`TreeExpandRequested`] with the active index.
#[mirui::native(component)]
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeNavigation;

impl TreeNavigation {
    pub const fn new() -> Self {
        Self
    }
}

#[crate::event]
fn tree_nav_key(
    node: entity!(),
    input: event!(Key),
    rows: query!(
        TreeNavigation,
        ListSelection,
        optional super::LazyList,
        optional super::Table
    ),
    commands: commands!(),
) -> bool {
    if !input.pressed {
        return false;
    }
    let mods = input.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }
    let Some((_, selection, list, table)) = rows.get(node) else {
        return false;
    };
    let Some(active) = selection.active() else {
        return false;
    };
    let index = match active {
        ListKey::Index(idx) => idx,
        ListKey::Item(_) => {
            let items = list.map(|l| &l.items).or_else(|| table.map(|t| &t.items));
            let Some(items) = items else {
                return false;
            };
            let count = u32::try_from(items.len()).unwrap_or(u32::MAX);
            let Some(idx) = super::list_selection::resolve_key_index(items, count, active) else {
                return false;
            };
            idx
        }
    };
    if matches!(input.physical, Some(PhysicalKey::ArrowRight)) || input.code == KEY_RIGHT {
        commands.emit(node, TreeExpandRequested { index });
        return true;
    }
    if matches!(input.physical, Some(PhysicalKey::ArrowLeft)) || input.code == KEY_LEFT {
        commands.emit(node, TreeCollapseRequested { index });
        return true;
    }
    false
}

#[crate::view(
    component = TreeNavigation,
    name = "TreeNavigation",
    invalidation = Visual,
    input = (tree_nav_key::callback(),)
)]
fn tree_navigation_view() {}

pub(crate) use tree_navigation_view::declaration as nav_view_declaration;
pub use tree_navigation_view::view as nav_view;

/// Visual tree indent & connector widget rendered at the start of each tree row.
///
/// Renders crisp box-drawing guides (`│ ├─ ▾ `) in TUI via stack-buffered `GlyphRun`,
/// and clean indent guide lines + disclosure indicator in GUI.
#[mirui::native(opaque(fields, owned), component)]
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeGuides {
    #[property(layout)]
    pub depth: u8,
    #[property]
    pub has_children: bool,
    #[property]
    pub expanded: bool,
    #[property]
    pub is_last: bool,
    #[property]
    pub guides_mask: u64,
    #[property]
    pub color: ThemedColor,
    /// Per-level indent width (`0` = auto: TUI 2 cells, GUI `line_height`).
    #[property(layout)]
    pub indent: Fixed,
}

#[mirui::native]
impl Default for TreeGuides {
    fn default() -> Self {
        Self {
            depth: 0,
            has_children: false,
            expanded: false,
            is_last: false,
            guides_mask: 0,
            color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
            indent: Fixed::ZERO,
        }
    }
}

impl TreeGuides {
    pub fn from_row(row: TreeRow) -> Self {
        Self {
            depth: row.depth,
            has_children: row.has_children,
            expanded: row.expanded,
            is_last: row.is_last,
            guides_mask: row.guides_mask,
            ..Self::default()
        }
    }

    pub fn build() -> TreeGuidesBuilder {
        TreeGuidesBuilder {
            guides: TreeGuides::default(),
            style: (),
            properties: (),
            bindings: (),
        }
    }

    pub fn resolved_indent(&self, line_height: Fixed) -> Fixed {
        if self.indent > Fixed::ZERO {
            return self.indent;
        }
        if line_height <= Fixed::ONE {
            Fixed::from_int(2)
        } else {
            line_height.max(Fixed::from_int(12))
        }
    }

    /// Total logical width required for `depth` indent levels plus the disclosure slot.
    pub fn intrinsic_size(&self, line_height: Fixed) -> (Fixed, Fixed) {
        let step = self.resolved_indent(line_height);
        let disclosure = if line_height <= Fixed::ONE {
            Fixed::from_int(2)
        } else {
            step
        };
        let w = step * i32::from(self.depth) + disclosure;
        (w, line_height.max(Fixed::ONE))
    }
}

pub struct TreeGuidesBuilder<P = (), B = (), S = ()> {
    guides: TreeGuides,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> TreeGuidesBuilder<P, B, S> {
    pub fn row(mut self, row: TreeRow) -> Self {
        self.guides.depth = row.depth;
        self.guides.has_children = row.has_children;
        self.guides.expanded = row.expanded;
        self.guides.is_last = row.is_last;
        self.guides.guides_mask = row.guides_mask;
        self
    }

    pub fn depth(mut self, depth: u8) -> Self {
        self.guides.depth = depth;
        self
    }

    pub fn has_children(mut self, has_children: bool) -> Self {
        self.guides.has_children = has_children;
        self
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.guides.expanded = expanded;
        self
    }

    pub fn is_last(mut self, is_last: bool) -> Self {
        self.guides.is_last = is_last;
        self
    }

    pub fn guides_mask(mut self, guides_mask: u64) -> Self {
        self.guides.guides_mask = guides_mask;
        self
    }

    pub fn color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.guides.color = color.into();
        self
    }

    pub fn indent(mut self, indent: impl Into<Fixed>) -> Self {
        self.guides.indent = indent.into().max(Fixed::ZERO);
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(TreeGuidesBuilder, TreeGuides, data(guides));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for TreeGuidesBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.guides);
        ((self.style, self.properties), self.bindings)
    }
}

fn apply_guides_layout_style(
    world: &World,
    entity: Entity,
    layout: &mut crate::ui::layout::LayoutStyle,
) {
    if !world.has::<TreeGuides>(entity) {
        return;
    }
    // Stretch vertically across the full row height so continuous vertical indent guides
    // never crack inside vertically centered Rows, while keeping intrinsic height floor for
    // Auto-sized Rows.
    if layout.height == crate::types::Dimension::Auto {
        layout.height = crate::types::Dimension::FULL;
        if layout.min_height == crate::types::Dimension::Auto {
            layout.min_height = crate::types::Dimension::Content;
        }
    }
}

fn apply_guides_intrinsic(
    world: &World,
    entity: Entity,
    style: &crate::ui::Style,
    _layout: &crate::ui::layout::LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    let Some(guides) = world.get::<TreeGuides>(entity) else {
        return;
    };
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
    let (iw, ih) = guides.intrinsic_size(lh);
    let bw2 = style.border_inset() * Fixed::from_int(2);
    node.set_intrinsic_size(iw + bw2, ih + bw2);
}

const MAX_GUIDE_GLYPHS: usize = 160;

#[crate::view(
    component = TreeGuides,
    name = "TreeGuides",
    invalidation = Layout,
    priority = 60
)]
fn tree_guides_render(
    node: entity!(),
    guides: query!(TreeGuides),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some(g) = guides.get(node) else {
        return;
    };
    let rect = paint.padding_rect();
    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    let color = g.color.resolve_in(&theme, paint.state());
    super::cell_helpers::with_paint_font(fonts.as_deref(), paint, |paint, font, lh| {
        let is_tui_cell = lh <= Fixed::ONE;
        if is_tui_cell {
            if let Some(font) = font {
                let row = TreeRow {
                    id: TreeNodeId(0),
                    parent: None,
                    depth: g.depth,
                    has_children: g.has_children,
                    expanded: g.expanded,
                    is_last: g.is_last,
                    guides_mask: g.guides_mask,
                };
                let indent_cells = g.resolved_indent(lh).round().to_int().max(1) as usize;
                let mut buf = [0u8; 256];
                let prefix = row.format_tui_prefix_with_indent(&mut buf, indent_cells);
                let blank = PositionedGlyph::new(GlyphId::new(0), FlowPoint { x: 0, y: 0 });
                let mut glyphs = [blank; MAX_GUIDE_GLYPHS];
                let mut len = 0usize;
                let mut pen_x = Fixed::ZERO;
                for ch in prefix.chars() {
                    if len >= MAX_GUIDE_GLYPHS {
                        break;
                    }
                    if let Some(id) = font.map_char(ch) {
                        glyphs[len] = PositionedGlyph::new(
                            id,
                            FlowPoint {
                                x: to_textflow(pen_x),
                                y: 0,
                            },
                        );
                        len += 1;
                    }
                    pen_x += Fixed::ONE;
                }
                if len > 0 {
                    paint.draw_clipped(
                        &DrawCommand::GlyphRun {
                            pos: Point::new(rect.x.round(), rect.y.round()),
                            transform: paint.transform(),
                            glyphs: &glyphs[..len],
                            font,
                            color,
                            style: GlyphStyle::PLAIN,
                            opa: 255,
                        },
                        clip,
                    );
                    return;
                }
            }
        }

        // GUI rendering: continuous full-height 1px vertical indent guides aligned directly
        // beneath each ancestor's disclosure chevron + sleek geometric disclosure chevron.
        let step = g.resolved_indent(lh);
        let mid_y = rect.y + (rect.h / Fixed::from_int(2)).floor();
        let d = usize::from(g.depth);
        if d > 0 {
            let (rail_color, rail_opa) = match g.color {
                ThemedColor::Token(_) => (theme.resolve(ColorToken::Outline), 185),
                _ => (color, 130),
            };
            for level in 0..d {
                let draw_rail =
                    level == d - 1 || (level < 64 && ((g.guides_mask >> level) & 1) != 0);
                if draw_rail {
                    let gx = rect.x + step * level as i32 + (step / Fixed::from_int(2)).floor();
                    let bar = Rect::new(gx, rect.y, Fixed::ONE, rect.h);
                    paint.draw_clipped(
                        &DrawCommand::Fill {
                            area: bar,
                            transform: paint.transform(),
                            quad: paint.quad_for(bar),
                            color: rail_color,
                            radius: Fixed::ZERO,
                            opa: rail_opa,
                        },
                        clip,
                    );
                }
            }
        }

        // Crisp zero-alloc open-angle vector disclosure chevron (⌄ expanded / › collapsed).
        if g.has_children {
            use crate::render::paint::Paint;
            use crate::render::path::{Path, PathCmd};
            use crate::render::raster::FillRule;
            use crate::types::Transform;

            // 9x9 sleek geometric chevrons (open V stroke silhouette, zero heap alloc).
            const EXPANDED_CMDS: [PathCmd; 7] = [
                PathCmd::MoveTo(Point {
                    x: Fixed::from_bits(256 + 64),
                    y: Fixed::from_bits(2 * 256 + 192),
                }),
                PathCmd::LineTo(Point {
                    x: Fixed::from_bits(2 * 256),
                    y: Fixed::from_bits(2 * 256),
                }),
                PathCmd::LineTo(Point {
                    x: Fixed::from_bits(4 * 256 + 128),
                    y: Fixed::from_bits(4 * 256 + 192),
                }),
                PathCmd::LineTo(Point {
                    x: Fixed::from_bits(7 * 256),
                    y: Fixed::from_bits(2 * 256),
                }),
                PathCmd::LineTo(Point {
                    x: Fixed::from_bits(7 * 256 + 192),
                    y: Fixed::from_bits(2 * 256 + 192),
                }),
                PathCmd::LineTo(Point {
                    x: Fixed::from_bits(4 * 256 + 128),
                    y: Fixed::from_bits(6 * 256 + 64),
                }),
                PathCmd::Close,
            ];
            const COLLAPSED_CMDS: [PathCmd; 7] = [
                PathCmd::MoveTo(Point {
                    x: Fixed::from_bits(2 * 256 + 192),
                    y: Fixed::from_bits(256 + 64),
                }),
                PathCmd::LineTo(Point {
                    x: Fixed::from_bits(6 * 256 + 64),
                    y: Fixed::from_bits(4 * 256 + 128),
                }),
                PathCmd::LineTo(Point {
                    x: Fixed::from_bits(2 * 256 + 192),
                    y: Fixed::from_bits(7 * 256 + 192),
                }),
                PathCmd::LineTo(Point {
                    x: Fixed::from_bits(2 * 256),
                    y: Fixed::from_bits(7 * 256),
                }),
                PathCmd::LineTo(Point {
                    x: Fixed::from_bits(4 * 256 + 192),
                    y: Fixed::from_bits(4 * 256 + 128),
                }),
                PathCmd::LineTo(Point {
                    x: Fixed::from_bits(2 * 256),
                    y: Fixed::from_bits(2 * 256),
                }),
                PathCmd::Close,
            ];
            const EXPANDED_PATH: Path = Path::from_static(&EXPANDED_CMDS);
            const COLLAPSED_PATH: Path = Path::from_static(&COLLAPSED_CMDS);

            let dx = rect.x
                + step * d as i32
                + ((step - Fixed::from_int(9)) / Fixed::from_int(2))
                    .max(Fixed::ZERO)
                    .floor();
            let dy = mid_y - Fixed::from_bits(4 * 256 + 128);
            let chevron_path = if g.expanded {
                &EXPANDED_PATH
            } else {
                &COLLAPSED_PATH
            };
            let fill_paint = Paint::Color(color);
            paint.draw_clipped(
                &DrawCommand::FillPath {
                    path: chevron_path,
                    transform: paint.transform().compose(&Transform::translate(dx, dy)),
                    paint: &fill_paint,
                    opa: 230,
                    fill_rule: FillRule::NonZero,
                },
                clip,
            );
        }
    });
}

pub(crate) use tree_guides_render::declaration as guides_view_declaration;
pub fn view() -> crate::ui::View {
    tree_guides_render::view()
        .with_layout_style(apply_guides_layout_style)
        .with_leaf_intrinsic(apply_guides_intrinsic, true)
}

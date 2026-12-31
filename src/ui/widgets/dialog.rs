//! Modal [`Dialog`] overlay (with [`FocusScope::modal()`], optional scrim backdrop,
//! `Escape` dismissal, and title/body/actions structure) and non-modal draggable
//! [`FloatingPanel`] (with header dragging clamped to viewport bounds).

use alloc::borrow::Cow;
use alloc::vec::Vec;

use crate::ecs::{Entity, World};
use crate::input::event::focus::{FocusScope, Focusable};
use crate::input::event::input::{
    KEY_ESCAPE, Key, PhysicalKey, PointerButton, PointerCancel, PointerDown, PointerMove, PointerUp,
};
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::types::{Dimension, Fixed, Point, Rect, Transform};
use crate::ui::icons::{ICON_CROSS, IconAsset};
use crate::ui::layout::{
    FlexDirection, LayoutStyle, LayoutStyleReader, Position, SnapshotTree,
    compute_snapshot_subtree, hash_layout_style_with_insets,
};
use crate::ui::prepared_layout::{LayoutParticipant, PreparedLayout};
use crate::ui::property::PropertyChange;
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::{ComputedRect, Hidden, HitTarget, Parent, Style};

// ===========================================================================
// 1. Modal Dialog
// ===========================================================================

/// Why a [`Dialog`] was dismissed.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogDismissReason {
    Escape,
    ScrimClick,
    CloseButton,
}

crate::input::event::contract::widget_events! {
    Dialog;
    Dismissed as "DialogDismissed" { reason: DialogDismissReason },
}

/// Reactive property adapter for [`Dialog::open`], using [`BindingRole::Maintenance`]
/// so `open: ${ ... }` can re-open a closed dialog while [`Hidden`] suspends its subtree.
#[doc(hidden)]
pub struct DialogOpen;

impl crate::ui::property::Property for DialogOpen {
    type Value = bool;
    const EFFECT_ROLE: crate::core::reactive::BindingRole =
        crate::core::reactive::BindingRole::Maintenance;

    fn apply(world: &mut World, entity: Entity, value: bool) -> PropertyChange {
        let Some(dialog) = world.get_mut::<Dialog>(entity) else {
            return PropertyChange::Unchanged;
        };
        if dialog.open == value {
            return PropertyChange::Unchanged;
        }
        dialog.open = value;
        PropertyChange::Layout
    }
}

/// Modal overlay container intended for [`AppLayer::Top`](crate::ui::AppLayer::Top).
///
/// Automatically attaches [`FocusScope::modal()`], renders an optional viewport-filling
/// scrim backdrop that blocks pointer clicks to lower layers, centers its framed card
/// containing a title bar and child body/action slots, and supports `Escape` / scrim /
/// close-button dismissal.
#[crate::component]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dialog {
    #[property(layout)]
    pub title: Cow<'static, str>,
    #[property(DialogOpen)]
    pub open: bool,
    #[property]
    pub scrim: bool,
    #[property]
    pub dismiss_on_escape: bool,
    #[property]
    pub dismiss_on_scrim_click: bool,
    #[property]
    pub show_close_button: bool,
    #[property(layout)]
    pub header_height: Fixed,
    #[property(layout)]
    pub card_width: Fixed,
    #[property(layout)]
    pub card_padding: Fixed,
    pub bg_color: ThemedColor,
    pub border_color: ThemedColor,
    #[property]
    pub title_color: ThemedColor,
    #[property]
    pub scrim_color: ThemedColor,
}

impl Default for Dialog {
    fn default() -> Self {
        Self::const_new("")
    }
}

impl Dialog {
    /// Compile-time constructor for static zero-allocation dialog titles.
    pub const fn const_new(title: &'static str) -> Self {
        Self {
            title: Cow::Borrowed(title),
            open: true,
            scrim: true,
            dismiss_on_escape: true,
            dismiss_on_scrim_click: true,
            show_close_button: true,
            header_height: Fixed::from_int(36),
            card_width: Fixed::from_int(340),
            card_padding: Fixed::from_int(14),
            bg_color: ThemedColor::Token(ColorToken::Surface),
            border_color: ThemedColor::Token(ColorToken::Outline),
            title_color: ThemedColor::Token(ColorToken::OnSurface),
            scrim_color: ThemedColor::Token(ColorToken::Shadow),
        }
    }

    pub fn new(title: impl Into<Cow<'static, str>>) -> Self {
        Self {
            title: title.into(),
            ..Self::const_new("")
        }
    }

    pub const fn with_open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub const fn with_scrim(mut self, scrim: bool) -> Self {
        self.scrim = scrim;
        self
    }

    pub const fn with_dismiss_on_escape(mut self, dismiss: bool) -> Self {
        self.dismiss_on_escape = dismiss;
        self
    }

    pub const fn with_dismiss_on_scrim_click(mut self, dismiss: bool) -> Self {
        self.dismiss_on_scrim_click = dismiss;
        self
    }

    pub const fn with_close_button(mut self, show: bool) -> Self {
        self.show_close_button = show;
        self
    }

    pub fn with_card_width(mut self, width: impl Into<Fixed>) -> Self {
        self.card_width = width.into().max(Fixed::from_int(120));
        self
    }

    pub fn with_header_height(mut self, height: impl Into<Fixed>) -> Self {
        self.header_height = height.into().max(Fixed::ONE);
        self
    }

    pub fn build(title: impl Into<Cow<'static, str>>) -> DialogBuilder {
        DialogBuilder {
            dialog: Dialog::new(title),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct DialogBuilder<P = (), B = (), S = ()> {
    dialog: Dialog,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> DialogBuilder<P, B, S> {
    pub fn open(mut self, open: bool) -> Self {
        self.dialog.open = open;
        self
    }

    pub fn scrim(mut self, scrim: bool) -> Self {
        self.dialog.scrim = scrim;
        self
    }

    pub fn dismiss_on_escape(mut self, dismiss: bool) -> Self {
        self.dialog.dismiss_on_escape = dismiss;
        self
    }

    pub fn dismiss_on_scrim_click(mut self, dismiss: bool) -> Self {
        self.dialog.dismiss_on_scrim_click = dismiss;
        self
    }

    pub fn show_close_button(mut self, show: bool) -> Self {
        self.dialog.show_close_button = show;
        self
    }

    pub fn card_width(mut self, width: impl Into<Fixed>) -> Self {
        self.dialog = self.dialog.with_card_width(width);
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(DialogBuilder, Dialog, data(dialog));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for DialogBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.dialog);
        ((self.style, self.properties), self.bindings)
    }
}

pub(crate) fn dismiss_dialog(
    world: &mut World,
    entity: Entity,
    reason: DialogDismissReason,
) -> bool {
    let Some(dlg) = world.get_mut::<Dialog>(entity) else {
        return false;
    };
    if !dlg.open {
        return false;
    }
    dlg.open = false;
    super::cell_helpers::set_entity_hidden(world, entity, true);
    let _ = crate::input::event::emission::submit(world, entity, Dismissed { reason });
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DialogState {
    pub(crate) card_rect: Rect,
    pub(crate) close_rect: Rect,
}

impl Default for DialogState {
    fn default() -> Self {
        Self {
            card_rect: Rect::ZERO,
            close_rect: Rect::ZERO,
        }
    }
}

impl crate::ecs::Component for DialogState {}

#[derive(Default)]
pub(crate) struct DialogPlan {
    entities: Vec<Entity>,
    dialog_rev: u64,
    parent_rev: u64,
    valid: bool,
}

impl LayoutParticipant for DialogPlan {
    fn active(world: &World) -> bool {
        world.storage::<Dialog>().is_some_and(|s| !s.is_empty())
    }

    fn needed(world: &World) -> bool {
        let Some(storage) = world.storage::<Dialog>() else {
            return false;
        };
        storage.entities().iter().any(|&entity| {
            world.get::<Dialog>(entity).is_some_and(|d| d.open)
                && !crate::ui::branch::is_authored_hidden_in_tree(world, entity)
        })
    }

    fn prepare(&mut self, world: &World, entities: &[Entity]) -> bool {
        let dialog_rev = world.component_revision::<Dialog>();
        let parent_rev = world.component_revision::<Parent>();
        if self.valid && self.dialog_rev == dialog_rev && self.parent_rev == parent_rev {
            return false;
        }
        self.dialog_rev = dialog_rev;
        self.parent_rev = parent_rev;
        self.valid = true;
        self.entities.clear();
        self.entities
            .extend(entities.iter().copied().filter(|&e| world.has::<Dialog>(e)));
        true
    }

    fn has_geometry(&self) -> bool {
        !self.entities.is_empty()
    }

    fn needs_geometry(&self, entity: Entity) -> bool {
        self.entities.contains(&entity)
    }

    fn invalidate(&mut self) {
        self.valid = false;
    }

    fn reconcile(
        &mut self,
        world: &mut World,
        layout: &mut PreparedLayout<'_>,
    ) -> Result<PropertyChange, crate::ui::render_system::TextLayoutFailure> {
        Ok(reconcile_dialogs(
            world,
            layout.tree,
            layout.paths,
            self,
            layout.viewport,
        ))
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

#[derive(Clone, Copy)]
struct DialogCardSpec {
    card_width: Fixed,
    card_padding: Fixed,
    header_height: Fixed,
    show_close_button: bool,
}

impl Dialog {
    #[inline]
    const fn card_spec(&self) -> DialogCardSpec {
        DialogCardSpec {
            card_width: self.card_width,
            card_padding: self.card_padding,
            header_height: self.header_height,
            show_close_button: self.show_close_button,
        }
    }
}

fn compute_dialog_card(spec: DialogCardSpec, viewport: Rect, content_h: Fixed) -> (Rect, Rect) {
    let margin = Fixed::from_int(16);
    let max_w = (viewport.w - margin * Fixed::from_int(2)).max(Fixed::from_int(80));
    let card_w = spec.card_width.min(max_w);
    let min_h = spec.header_height + spec.card_padding * Fixed::from_int(2) + Fixed::from_int(32);
    let max_h = (viewport.h - margin * Fixed::from_int(2)).max(min_h);
    let card_h = (spec.header_height + spec.card_padding * Fixed::from_int(2) + content_h)
        .clamp(min_h, max_h);
    let cx = viewport.x + ((viewport.w - card_w) / Fixed::from_int(2)).max(Fixed::ZERO);
    let cy = viewport.y + ((viewport.h - card_h) / Fixed::from_int(2)).max(Fixed::ZERO);
    let card = Rect::new(cx, cy, card_w, card_h);
    let btn_size =
        (spec.header_height - Fixed::from_int(10)).clamp(Fixed::from_int(14), Fixed::from_int(24));
    let close = if spec.show_close_button {
        Rect::new(
            card.x + card.w - btn_size - Fixed::from_int(8),
            card.y + (spec.header_height - btn_size) / Fixed::from_int(2),
            btn_size,
            btn_size,
        )
    } else {
        Rect::ZERO
    };
    (card, close)
}

fn reconcile_dialogs(
    world: &mut World,
    tree: &mut SnapshotTree,
    paths: &crate::ui::layout::paths::LayoutPaths,
    plan: &DialogPlan,
    viewport: Rect,
) -> PropertyChange {
    if plan.entities.is_empty() {
        return PropertyChange::Unchanged;
    }
    let mut changed = PropertyChange::Unchanged;
    for &entity in &plan.entities {
        let Some((open, spec)) = world.get::<Dialog>(entity).map(|d| (d.open, d.card_spec()))
        else {
            continue;
        };
        if !open {
            continue;
        }
        let Some(node_idx) = paths.node_index(tree, entity) else {
            continue;
        };
        let inner_w = (spec
            .card_width
            .min((viewport.w - Fixed::from_int(32)).max(Fixed::from_int(80)))
            - spec.card_padding * Fixed::from_int(2))
        .max(Fixed::from_int(40));
        let gap = Fixed::from_int(8);
        let child_count = tree.node(node_idx).child_count();
        let first_child = tree.node(node_idx).first_child;
        let mut total_child_h = Fixed::ZERO;
        for i in 0..child_count {
            let c_idx = first_child + i as u32;
            let ch = tree.node(c_idx).rect.h.max(Fixed::from_int(20));
            if i > 0 {
                total_child_h += gap;
            }
            total_child_h += ch;
        }

        let (card, close) = compute_dialog_card(spec, viewport, total_child_h);
        {
            let styles = LayoutStyleReader::new(world);
            let env = styles.env(viewport);
            let node_style = styles.style(entity);
            let hash = hash_layout_style_with_insets(&node_style, styles.insets(entity));
            let node = tree.node_mut(node_idx);
            node.set_style_with_hash(&node_style, hash);
            node.rect = viewport;

            let mut cur_y = card.y + spec.header_height + spec.card_padding;
            let body_x = card.x + spec.card_padding;
            let body_w = (card.w - spec.card_padding * Fixed::from_int(2)).max(inner_w.min(card.w));
            for i in 0..child_count {
                let c_idx = first_child + i as u32;
                let ch = tree.node(c_idx).rect.h.max(Fixed::from_int(20));
                compute_snapshot_subtree(tree, c_idx, &styles, env, body_x, cur_y, body_w, ch);
                cur_y += ch + gap;
            }
        }
        crate::ui::render_system::write_computed_rects_subtree(tree, node_idx, world);
        crate::ui::layout_geometry::publish_subtree(world, tree, entity, paths, viewport);

        let next_state = DialogState {
            card_rect: card,
            close_rect: close,
        };
        if world.get::<DialogState>(entity).copied() != Some(next_state) {
            world.insert(entity, next_state);
            world.invalidate_visual(entity);
            changed = changed.merge(PropertyChange::Transform);
        }
    }
    changed
}

fn dialog_layout_style(world: &World, entity: Entity, layout: &mut LayoutStyle) {
    if !world.has::<Dialog>(entity) {
        return;
    }
    layout.position = Position::Absolute;
    layout.left = Dimension::Px(Fixed::ZERO);
    layout.top = Dimension::Px(Fixed::ZERO);
    layout.width = Dimension::FULL;
    layout.height = Dimension::FULL;
    layout.direction = FlexDirection::Column;
}

#[crate::event]
fn dialog_attach(entity: entity!(), dialogs: query!(Dialog), commands: commands!()) {
    let Some(dlg) = dialogs.get(entity) else {
        return;
    };
    let open = dlg.open;
    commands.apply(entity, open, |world, entity, open| {
        world.insert(entity, HitTarget);
        world.insert(entity, Focusable);
        world.insert(entity, FocusScope::modal());
        world.watch_component_revision::<Dialog>();
        world.watch_component_revision::<Parent>();
        if !open {
            super::cell_helpers::set_entity_hidden(world, entity, true);
        }
        Ok(())
    });
}

#[inline]
fn rect_contains(r: Rect, x: Fixed, y: Fixed) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

#[crate::event]
fn dialog_pointer_down(
    node: entity!(),
    input: event!(PointerDown),
    rows: query!(Dialog, optional DialogState),
    commands: commands!(),
) -> bool {
    let Some((dlg, state)) = rows.get(node) else {
        return false;
    };
    if !dlg.open {
        return false;
    }
    let Some(state) = state.copied() else {
        return true;
    };
    if dlg.show_close_button
        && state.close_rect.w > Fixed::ZERO
        && rect_contains(state.close_rect, input.x, input.y)
    {
        commands.apply(node, (), |world, entity, ()| {
            dismiss_dialog(world, entity, DialogDismissReason::CloseButton);
            Ok(())
        });
        return true;
    }
    if !rect_contains(state.card_rect, input.x, input.y) {
        if dlg.dismiss_on_scrim_click {
            commands.apply(node, (), |world, entity, ()| {
                dismiss_dialog(world, entity, DialogDismissReason::ScrimClick);
                Ok(())
            });
        }
        return true;
    }
    false
}

#[crate::event]
fn dialog_key(
    node: entity!(),
    event: event!(Key),
    dialogs: query!(Dialog),
    commands: commands!(),
) -> bool {
    let Some(dlg) = dialogs.get(node) else {
        return false;
    };
    if !dlg.open || !dlg.dismiss_on_escape {
        return false;
    }
    let is_escape = event.code == KEY_ESCAPE || matches!(event.physical, Some(PhysicalKey::Escape));
    if !is_escape {
        return false;
    }
    if event.pressed {
        commands.apply(node, (), |world, entity, ()| {
            dismiss_dialog(world, entity, DialogDismissReason::Escape);
            Ok(())
        });
    }
    true
}

#[crate::view(
    component = Dialog,
    name = "Dialog",
    priority = 70,
    attach = dialog_attach::callback(),
    input = (dialog_pointer_down::callback(), dialog_key::callback())
)]
fn dialog_render(
    node: entity!(),
    rows: query!(Dialog, optional DialogState),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some((dlg, state)) = rows.get(node) else {
        return;
    };
    if !dlg.open {
        return;
    }
    let rect = paint.rect();
    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    let wstate = paint.state();

    if dlg.scrim {
        paint.draw_clipped(
            &DrawCommand::Fill {
                area: rect,
                transform: paint.transform(),
                quad: paint.quad(),
                color: dlg.scrim_color.resolve_in(&theme, wstate),
                radius: Fixed::ZERO,
                opa: 120,
            },
            clip,
        );
    }

    let (card, close_rect) = match state {
        Some(s) if s.card_rect.w > Fixed::ZERO => (s.card_rect, s.close_rect),
        _ => compute_dialog_card(dlg.card_spec(), rect, Fixed::from_int(60)),
    };

    let radius = Fixed::from_int(8);
    paint.draw_clipped(
        &DrawCommand::Fill {
            area: card,
            transform: paint.transform(),
            quad: paint.quad_for(card),
            color: dlg.bg_color.resolve_in(&theme, wstate),
            radius,
            opa: 255,
        },
        clip,
    );
    paint.draw_clipped(
        &DrawCommand::Border {
            area: card,
            transform: paint.transform(),
            quad: paint.quad_for(card),
            color: dlg.border_color.resolve_in(&theme, wstate),
            width: Fixed::ONE,
            radius,
            opa: 255,
        },
        clip,
    );

    let sep = Rect::new(
        card.x + Fixed::ONE,
        card.y + dlg.header_height,
        (card.w - Fixed::from_int(2)).max(Fixed::ZERO),
        Fixed::ONE,
    );
    paint.draw_clipped(
        &DrawCommand::Fill {
            area: sep,
            transform: paint.transform(),
            quad: paint.quad_for(sep),
            color: dlg.border_color.resolve_in(&theme, wstate),
            radius: Fixed::ZERO,
            opa: 140,
        },
        clip,
    );

    let title_fg = dlg.title_color.resolve_in(&theme, wstate);
    let title_clip = Rect::new(
        card.x + dlg.card_padding,
        card.y,
        (card.w - dlg.card_padding * Fixed::from_int(2) - close_rect.w).max(Fixed::ZERO),
        dlg.header_height,
    );
    if let Some(tc) = clip.intersect(&title_clip) {
        let lh = super::cell_helpers::paint_line_height(fonts.as_deref(), paint);
        let ty = card.y + ((dlg.header_height - lh) / Fixed::from_int(2)).max(Fixed::ZERO);
        super::cell_helpers::draw_inline_text(
            paint,
            fonts.as_deref(),
            dlg.title.as_ref(),
            Point::new(card.x + dlg.card_padding, ty),
            title_fg,
            tc,
            lh <= Fixed::ONE,
        );
    }

    if dlg.show_close_button && close_rect.w > Fixed::ZERO {
        let icon_size = Fixed::from_int(12).min(close_rect.w).max(Fixed::ONE);
        let scale = icon_size / Fixed::from_int(IconAsset::VIEWBOX);
        let cx = close_rect.x + close_rect.w / Fixed::from_int(2);
        let cy = close_rect.y + close_rect.h / Fixed::from_int(2);
        let half_vb = Fixed::from_int(IconAsset::VIEWBOX / 2);
        let tf = paint
            .transform()
            .compose(&Transform::translate(cx, cy))
            .compose(&Transform::scale(scale, scale))
            .compose(&Transform::translate(-half_vb, -half_vb));
        super::image::draw_vector_transformed(
            paint,
            ICON_CROSS.path(),
            theme.resolve_in(ColorToken::OnSurfaceVariant, wstate),
            tf,
        );
    }
    paint.set_background_handled(true);
}

fn reconcile_dialog(world: &mut World, entity: Entity) -> bool {
    let Some(open) = world.get::<Dialog>(entity).map(|d| d.open) else {
        return false;
    };
    let hidden = world.has::<Hidden>(entity);
    if open && hidden {
        super::cell_helpers::set_entity_hidden(world, entity, false);
        if !world.has::<FocusScope>(entity) {
            world.insert(entity, FocusScope::modal());
        }
        return true;
    } else if !open && !hidden {
        super::cell_helpers::set_entity_hidden(world, entity, true);
        return true;
    }
    false
}

fn resolve_dialog_cursor(
    world: &World,
    entity: Entity,
    is_start: bool,
    enabled: bool,
    pointer_pos: Option<(Fixed, Fixed)>,
) -> Option<crate::surface::CursorIcon> {
    if !enabled || !is_start {
        return None;
    }
    let dlg = world.get::<Dialog>(entity)?;
    if !dlg.open || !dlg.show_close_button {
        return None;
    }
    let state = world.get::<DialogState>(entity)?;
    let (px, py) = pointer_pos?;
    (state.close_rect.w > Fixed::ZERO && rect_contains(state.close_rect, px, py))
        .then_some(crate::surface::CursorIcon::Pointer)
}

pub(crate) use dialog_render::declaration as view_declaration;

pub fn view() -> crate::ui::View {
    dialog_render::view()
        .with_layout_style(dialog_layout_style)
        .with_prepared_layout::<DialogPlan>()
        .with_cursor(resolve_dialog_cursor)
        .with_reconcile(reconcile_dialog)
}

// ===========================================================================
// 2. Non-Modal Draggable FloatingPanel
// ===========================================================================

crate::input::event::contract::widget_events! {
    FloatingPanel;
    Moved as "FloatingPanelMoved" { x: Fixed, y: Fixed },
    Closed as "FloatingPanelClosed",
}

/// Pure helper clamping a [`FloatingPanel`]'s top-left origin so the panel remains
/// fully inside `viewport` (or anchored at `viewport.x`/`viewport.y` if larger than viewport).
pub fn clamp_panel_position(
    x: Fixed,
    y: Fixed,
    panel_w: Fixed,
    panel_h: Fixed,
    viewport: Rect,
) -> Point {
    let max_x = (viewport.x + viewport.w - panel_w).max(viewport.x);
    let max_y = (viewport.y + viewport.h - panel_h).max(viewport.y);
    Point::new(x.clamp(viewport.x, max_x), y.clamp(viewport.y, max_y))
}

/// Reactive property adapter for [`FloatingPanel::open`], using [`BindingRole::Maintenance`]
/// so `open: ${ ... }` can re-open a closed panel while [`Hidden`] suspends its subtree.
#[doc(hidden)]
pub struct FloatingPanelOpen;

impl crate::ui::property::Property for FloatingPanelOpen {
    type Value = bool;
    const EFFECT_ROLE: crate::core::reactive::BindingRole =
        crate::core::reactive::BindingRole::Maintenance;

    fn apply(world: &mut World, entity: Entity, value: bool) -> PropertyChange {
        let Some(panel) = world.get_mut::<FloatingPanel>(entity) else {
            return PropertyChange::Unchanged;
        };
        if panel.open == value {
            return PropertyChange::Unchanged;
        }
        panel.open = value;
        PropertyChange::Layout
    }
}

/// Non-modal draggable floating overlay panel (`Position::Absolute` + header drag clamped
/// to viewport bounds), suited for floating editor toolbars and inspector palettes.
#[crate::component]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloatingPanel {
    #[property(layout)]
    pub title: Cow<'static, str>,
    #[property(layout)]
    pub x: Fixed,
    #[property(layout)]
    pub y: Fixed,
    #[property(FloatingPanelOpen)]
    pub open: bool,
    #[property(layout)]
    pub header_height: Fixed,
    #[property]
    pub closable: bool,
    #[property]
    pub clamp_to_viewport: bool,
    pub bg_color: ThemedColor,
    #[property]
    pub header_bg: ThemedColor,
    pub border_color: ThemedColor,
    #[property]
    pub title_color: ThemedColor,
}

impl Default for FloatingPanel {
    fn default() -> Self {
        Self::const_new("")
    }
}

impl FloatingPanel {
    /// Compile-time constructor for static zero-allocation panel titles.
    pub const fn const_new(title: &'static str) -> Self {
        Self {
            title: Cow::Borrowed(title),
            x: Fixed::from_int(24),
            y: Fixed::from_int(24),
            open: true,
            header_height: Fixed::from_int(28),
            closable: true,
            clamp_to_viewport: true,
            bg_color: ThemedColor::Token(ColorToken::Surface),
            header_bg: ThemedColor::Token(ColorToken::SurfaceVariant),
            border_color: ThemedColor::Token(ColorToken::Outline),
            title_color: ThemedColor::Token(ColorToken::OnSurface),
        }
    }

    pub fn new(title: impl Into<Cow<'static, str>>) -> Self {
        Self {
            title: title.into(),
            ..Self::const_new("")
        }
    }

    pub fn with_position(mut self, x: impl Into<Fixed>, y: impl Into<Fixed>) -> Self {
        self.x = x.into();
        self.y = y.into();
        self
    }

    pub const fn with_open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn with_header_height(mut self, height: impl Into<Fixed>) -> Self {
        self.header_height = height.into().max(Fixed::ONE);
        self
    }

    pub const fn with_closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    pub const fn with_clamp_to_viewport(mut self, clamp: bool) -> Self {
        self.clamp_to_viewport = clamp;
        self
    }

    pub fn build(title: impl Into<Cow<'static, str>>) -> FloatingPanelBuilder {
        FloatingPanelBuilder {
            panel: FloatingPanel::new(title),
            style: (),
            properties: (),
            bindings: (),
        }
    }

    /// Move the panel to `(x, y)`, optionally clamping inside `viewport` when
    /// `self.clamp_to_viewport` is enabled. Returns `Some(Moved)` if the position changed.
    pub fn set_position_clamped(
        &mut self,
        x: Fixed,
        y: Fixed,
        panel_w: Fixed,
        panel_h: Fixed,
        viewport: Rect,
    ) -> Option<Moved> {
        let pos = if self.clamp_to_viewport {
            clamp_panel_position(x, y, panel_w, panel_h, viewport)
        } else {
            Point::new(x, y)
        };
        if pos.x == self.x && pos.y == self.y {
            return None;
        }
        self.x = pos.x;
        self.y = pos.y;
        Some(Moved { x: pos.x, y: pos.y })
    }
}

pub struct FloatingPanelBuilder<P = (), B = (), S = ()> {
    panel: FloatingPanel,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> FloatingPanelBuilder<P, B, S> {
    pub fn position(mut self, x: impl Into<Fixed>, y: impl Into<Fixed>) -> Self {
        self.panel = self.panel.with_position(x, y);
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.panel.open = open;
        self
    }

    pub fn header_height(mut self, height: impl Into<Fixed>) -> Self {
        self.panel = self.panel.with_header_height(height);
        self
    }

    pub fn closable(mut self, closable: bool) -> Self {
        self.panel.closable = closable;
        self
    }

    pub fn clamp_to_viewport(mut self, clamp: bool) -> Self {
        self.panel.clamp_to_viewport = clamp;
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(FloatingPanelBuilder, FloatingPanel, data(panel));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for FloatingPanelBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.panel);
        ((self.style, self.properties), self.bindings)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FloatingPanelDrag {
    pub(crate) dragging: bool,
    start_panel_x: Fixed,
    start_panel_y: Fixed,
    start_ptr_x: Fixed,
    start_ptr_y: Fixed,
}

impl crate::ecs::Component for FloatingPanelDrag {}

pub(crate) fn floating_panel_close_rect(panel: &FloatingPanel, rect: Rect) -> Rect {
    if !panel.closable {
        return Rect::ZERO;
    }
    let btn =
        (panel.header_height - Fixed::from_int(8)).clamp(Fixed::from_int(12), Fixed::from_int(20));
    Rect::new(
        rect.x + rect.w - btn - Fixed::from_int(6),
        rect.y + (panel.header_height - btn) / Fixed::from_int(2),
        btn,
        btn,
    )
}

fn floating_layout_style(world: &World, entity: Entity, layout: &mut LayoutStyle) {
    let Some(panel) = world.get::<FloatingPanel>(entity) else {
        return;
    };
    layout.position = Position::Absolute;
    layout.left = Dimension::Px(panel.x);
    layout.top = Dimension::Px(panel.y);
    layout.direction = FlexDirection::Column;
    match layout.padding.top {
        Dimension::Px(px) if px >= panel.header_height => {}
        _ => layout.padding.top = Dimension::Px(panel.header_height),
    }
}

#[crate::event]
fn floating_attach(entity: entity!(), panels: query!(FloatingPanel), commands: commands!()) {
    let Some(panel) = panels.get(entity) else {
        return;
    };
    let open = panel.open;
    commands.apply(entity, open, |world, entity, open| {
        world.insert(entity, HitTarget);
        world.insert(entity, FloatingPanelDrag::default());
        if !open {
            super::cell_helpers::set_entity_hidden(world, entity, true);
        }
        Ok(())
    });
}

#[crate::event]
fn floating_pointer_down(
    node: entity!(),
    input: event!(PointerDown),
    rows: query!(FloatingPanel, ComputedRect),
    commands: commands!(),
) -> bool {
    if input.button != PointerButton::Primary {
        return false;
    }
    let Some((panel, rect)) = rows.get(node) else {
        return false;
    };
    if !panel.open {
        return false;
    }
    if input.local_y < Fixed::ZERO || input.local_y > panel.header_height {
        return false;
    }
    let close_rect = floating_panel_close_rect(panel, rect.0);
    if panel.closable && rect_contains(close_rect, input.x, input.y) {
        commands.apply(node, (), |world, entity, ()| {
            if let Some(p) = world.get_mut::<FloatingPanel>(entity) {
                p.open = false;
            }
            super::cell_helpers::set_entity_hidden(world, entity, true);
            let _ = crate::input::event::emission::submit(world, entity, Closed);
            Ok(())
        });
        return true;
    }

    let start = (panel.x, panel.y, input.x, input.y);
    commands.apply(node, start, |world, entity, (px, py, sx, sy)| {
        world.insert(
            entity,
            FloatingPanelDrag {
                dragging: true,
                start_panel_x: px,
                start_panel_y: py,
                start_ptr_x: sx,
                start_ptr_y: sy,
            },
        );
        Ok(())
    });
    true
}

#[crate::event]
fn floating_pointer_move(
    node: entity!(),
    input: event!(PointerMove),
    rows: query!(FloatingPanel, optional FloatingPanelDrag),
    commands: commands!(),
) -> bool {
    let Some((_, drag)) = rows.get(node) else {
        return false;
    };
    if !drag.is_some_and(|d| d.dragging) {
        return false;
    }
    commands.apply(node, (input.x, input.y), |world, entity, (px, py)| {
        let Some(drag) = world.get::<FloatingPanelDrag>(entity).copied() else {
            return Ok(());
        };
        if !drag.dragging {
            return Ok(());
        }
        let rect = world
            .get::<ComputedRect>(entity)
            .map_or(Rect::ZERO, |r| r.0);
        let viewport = super::cell_helpers::viewport_rect(world);
        let nx = drag.start_panel_x + (px - drag.start_ptr_x);
        let ny = drag.start_panel_y + (py - drag.start_ptr_y);
        let moved = world
            .get_mut::<FloatingPanel>(entity)
            .and_then(|p| p.set_position_clamped(nx, ny, rect.w, rect.h, viewport));
        if let Some(ev) = moved {
            if let Some(style) = world.get_mut::<Style>(entity) {
                style.layout.left = Dimension::Px(ev.x);
                style.layout.top = Dimension::Px(ev.y);
            }
            world.invalidate(entity);
            let _ = crate::input::event::emission::submit(world, entity, ev);
        }
        Ok(())
    });
    true
}

#[crate::event]
fn floating_pointer_up(node: entity!(), _input: event!(PointerUp), commands: commands!()) -> bool {
    commands.apply(node, (), |world, entity, ()| {
        if let Some(d) = world.get_mut::<FloatingPanelDrag>(entity) {
            d.dragging = false;
        }
        Ok(())
    });
    false
}

#[crate::event]
fn floating_pointer_cancel(
    node: entity!(),
    _input: event!(PointerCancel),
    commands: commands!(),
) -> bool {
    commands.apply(node, (), |world, entity, ()| {
        if let Some(d) = world.get_mut::<FloatingPanelDrag>(entity) {
            d.dragging = false;
        }
        Ok(())
    });
    false
}

#[crate::view(
    component = FloatingPanel,
    name = "FloatingPanel",
    priority = 65,
    attach = floating_attach::callback(),
    input = (
        floating_pointer_down::callback(),
        floating_pointer_move::callback(),
        floating_pointer_up::callback(),
        floating_pointer_cancel::callback(),
    )
)]
fn floating_panel_render(
    node: entity!(),
    panels: query!(FloatingPanel),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some(panel) = panels.get(node) else {
        return;
    };
    if !panel.open {
        return;
    }
    let rect = paint.rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    let wstate = paint.state();
    let radius = Fixed::from_int(6);

    paint.draw_clipped(
        &DrawCommand::Fill {
            area: rect,
            transform: paint.transform(),
            quad: paint.quad(),
            color: panel.bg_color.resolve_in(&theme, wstate),
            radius,
            opa: 255,
        },
        clip,
    );

    let header_h = panel.header_height.min(rect.h);
    let header_rect = Rect::new(rect.x, rect.y, rect.w, header_h);
    paint.draw_clipped(
        &DrawCommand::Fill {
            area: header_rect,
            transform: paint.transform(),
            quad: paint.quad_for(header_rect),
            color: panel.header_bg.resolve_in(&theme, wstate),
            radius,
            opa: 255,
        },
        clip,
    );
    paint.draw_clipped(
        &DrawCommand::Border {
            area: rect,
            transform: paint.transform(),
            quad: paint.quad(),
            color: panel.border_color.resolve_in(&theme, wstate),
            width: Fixed::ONE,
            radius,
            opa: 255,
        },
        clip,
    );

    let close_rect = floating_panel_close_rect(panel, rect);
    let pad_x = Fixed::from_int(8);
    let title_clip = Rect::new(
        header_rect.x + pad_x,
        header_rect.y,
        (header_rect.w - pad_x * Fixed::from_int(2) - close_rect.w).max(Fixed::ZERO),
        header_h,
    );
    let fg = panel.title_color.resolve_in(&theme, wstate);
    if let Some(tc) = clip.intersect(&title_clip) {
        let lh = super::cell_helpers::paint_line_height(fonts.as_deref(), paint);
        let ty = header_rect.y + ((header_h - lh) / Fixed::from_int(2)).max(Fixed::ZERO);
        super::cell_helpers::draw_inline_text(
            paint,
            fonts.as_deref(),
            panel.title.as_ref(),
            Point::new(header_rect.x + pad_x, ty),
            fg,
            tc,
            lh <= Fixed::ONE,
        );
    }

    if panel.closable && close_rect.w > Fixed::ZERO {
        let icon_size = Fixed::from_int(10).min(close_rect.w).max(Fixed::ONE);
        let scale = icon_size / Fixed::from_int(IconAsset::VIEWBOX);
        let cx = close_rect.x + close_rect.w / Fixed::from_int(2);
        let cy = close_rect.y + close_rect.h / Fixed::from_int(2);
        let half_vb = Fixed::from_int(IconAsset::VIEWBOX / 2);
        let tf = paint
            .transform()
            .compose(&Transform::translate(cx, cy))
            .compose(&Transform::scale(scale, scale))
            .compose(&Transform::translate(-half_vb, -half_vb));
        super::image::draw_vector_transformed(
            paint,
            ICON_CROSS.path(),
            theme.resolve_in(ColorToken::OnSurfaceVariant, wstate),
            tf,
        );
    }
    paint.set_background_handled(true);
}

fn reconcile_floating_panel(world: &mut World, entity: Entity) -> bool {
    let Some(open) = world.get::<FloatingPanel>(entity).map(|p| p.open) else {
        return false;
    };
    let hidden = world.has::<Hidden>(entity);
    if open && hidden {
        super::cell_helpers::set_entity_hidden(world, entity, false);
        return true;
    } else if !open && !hidden {
        super::cell_helpers::set_entity_hidden(world, entity, true);
        return true;
    }
    false
}

pub(crate) use floating_panel_render::declaration as floating_view_declaration;

fn resolve_floating_panel_cursor(
    world: &World,
    entity: Entity,
    is_start: bool,
    enabled: bool,
    pointer_pos: Option<(Fixed, Fixed)>,
) -> Option<crate::surface::CursorIcon> {
    if !enabled || !is_start {
        return None;
    }
    let panel = world.get::<FloatingPanel>(entity)?;
    if world
        .get::<FloatingPanelDrag>(entity)
        .is_some_and(|drag| drag.dragging)
    {
        return Some(crate::surface::CursorIcon::Grabbing);
    }
    let (px, py) = pointer_pos?;
    let rect = world.get::<crate::ui::ComputedRect>(entity)?;
    let (local_x, local_y) = super::cell_helpers::tap_local_point(
        entity,
        rect.0,
        px,
        py,
        &|e| world.get::<crate::ui::Parent>(e).map(|parent| parent.0),
        &|e| {
            world
                .get::<crate::input::event::scroll::ScrollOffset>(e)
                .copied()
        },
    );
    if local_y < Fixed::ZERO || local_y > panel.header_height {
        return None;
    }
    let close = floating_panel_close_rect(panel, rect.0);
    let in_close = panel.closable && close.w > Fixed::ZERO && close.h > Fixed::ZERO && {
        let rx = rect.0.x + local_x;
        let ry = rect.0.y + local_y;
        rx >= close.x && rx <= close.x + close.w && ry >= close.y && ry <= close.y + close.h
    };
    Some(if in_close {
        crate::surface::CursorIcon::Pointer
    } else {
        crate::surface::CursorIcon::Grab
    })
}

fn resolve_floating_panel_active_cursor(world: &World) -> Option<crate::surface::CursorIcon> {
    let storage = world.storage::<FloatingPanelDrag>()?;
    storage
        .iter()
        .any(|(entity, drag)| drag.dragging && world.is_alive(entity))
        .then_some(crate::surface::CursorIcon::Grabbing)
}

pub fn floating_view() -> crate::ui::View {
    floating_panel_render::view()
        .with_layout_style(floating_layout_style)
        .with_cursor(resolve_floating_panel_cursor)
        .with_active_cursor(resolve_floating_panel_active_cursor)
        .with_reconcile(reconcile_floating_panel)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/dialog.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/ui/widgets/dialog.rs"]
mod kani_proofs;

//! Right-click / programmatic context menu hosted on [`AppLayer::Top`](crate::ui::AppLayer::Top)
//! via [`Popover`](super::Popover) (`AnchorTarget::Point`, `DismissPolicy::ConsumeOutsideClick`)
//! with keyboard navigation, shortcut hints, disabled items, and dividers.

use alloc::borrow::Cow;

use crate::ecs::{DeferredCommands, Entity, World};
use crate::input::event::contract::{EntityNotification, EntitySource, Event, EventKey};
use crate::input::event::focus::{FocusState, Focusable};
use crate::input::event::gesture::Tap;
use crate::input::event::input::{
    KEY_END, KEY_ESCAPE, KEY_HOME, KEY_RETURN, Key, PhysicalKey, PointerButton, PointerDown,
    PointerMove,
};
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::types::{Dimension, Fixed, Point, Rect};
use crate::ui::layout::{LayoutStyle, Position};
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::widgets::popover::{
    DismissPolicy, Dismissed as PopoverDismissed, Placement, Popover,
};
use crate::ui::{Children, ComputedRect, HitTarget, Parent, Style};

/// Emitted on the [`ContextMenu`] owner entity when an enabled action item is activated.
#[mirui::native(event, name = "ContextMenuSelected")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemSelected {
    pub id: u32,
    pub index: u32,
}

impl Event for ItemSelected {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Emitted on the [`ContextMenu`] owner entity when the menu opens at `point`.
#[mirui::native(event, name = "ContextMenuOpened")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opened {
    pub point: Point,
}

impl Event for Opened {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Emitted on the [`ContextMenu`] owner entity when the menu closes.
#[mirui::native(event, name = "ContextMenuClosed")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closed;

impl Event for Closed {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

impl crate::api::ApiEventHost for ContextMenu {
    const NAME: &'static str = "ContextMenu";
}

impl ContextMenu {
    #[allow(non_upper_case_globals)]
    pub const ItemSelected: EventKey<ItemSelected> = ItemSelected::EVENT;
    #[allow(non_upper_case_globals)]
    pub const Opened: EventKey<Opened> = Opened::EVENT;
    #[allow(non_upper_case_globals)]
    pub const Closed: EventKey<Closed> = Closed::EVENT;
}

/// Selector trait enabling `on ContextMenuSelected` / `on ItemSelected` directly on any
/// container carrying an attached [`ContextMenu`].
#[allow(non_upper_case_globals)]
pub trait ContextMenuSelectors: crate::ecs::Component {
    const ContextMenuSelected: EventKey<ItemSelected> = ItemSelected::EVENT;
    const ItemSelected: EventKey<ItemSelected> = ItemSelected::EVENT;
    const ContextMenuOpened: EventKey<Opened> = Opened::EVENT;
    const ContextMenuClosed: EventKey<Closed> = Closed::EVENT;
}

impl<T: crate::ecs::Component> ContextMenuSelectors for T {}

/// One entry in a [`ContextMenu`].
///
/// Uses [`Cow<'static, str>`] so static menu definitions perform zero heap allocations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextMenuItem {
    Action {
        id: u32,
        label: Cow<'static, str>,
        shortcut: Option<Cow<'static, str>>,
        disabled: bool,
    },
    Divider,
}

impl ContextMenuItem {
    /// Compile-time action item constructor for zero-alloc `const` menu slices.
    pub const fn action(id: u32, label: &'static str) -> Self {
        Self::Action {
            id,
            label: Cow::Borrowed(label),
            shortcut: None,
            disabled: false,
        }
    }

    /// Construct an action item from any static or owned label.
    pub fn item(id: u32, label: impl Into<Cow<'static, str>>) -> Self {
        Self::Action {
            id,
            label: label.into(),
            shortcut: None,
            disabled: false,
        }
    }

    /// Compile-time divider separator.
    pub const fn divider() -> Self {
        Self::Divider
    }

    /// Compile-time action item constructor with a static shortcut hint.
    pub const fn action_with_shortcut(
        id: u32,
        label: &'static str,
        shortcut: &'static str,
    ) -> Self {
        Self::Action {
            id,
            label: Cow::Borrowed(label),
            shortcut: Some(Cow::Borrowed(shortcut)),
            disabled: false,
        }
    }

    /// Attach a static shortcut hint (e.g. `"Ctrl+C"` or `"⌘D"`).
    pub fn with_shortcut_static(mut self, shortcut: &'static str) -> Self {
        if let Self::Action {
            shortcut: ref mut slot,
            ..
        } = self
        {
            *slot = Some(Cow::Borrowed(shortcut));
        }
        self
    }

    /// Attach a static or owned shortcut hint.
    pub fn with_shortcut(mut self, shortcut: impl Into<Cow<'static, str>>) -> Self {
        if let Self::Action {
            shortcut: ref mut slot,
            ..
        } = self
        {
            *slot = Some(shortcut.into());
        }
        self
    }

    /// Mark an action item disabled.
    pub const fn disabled(mut self) -> Self {
        if let Self::Action {
            disabled: ref mut flag,
            ..
        } = self
        {
            *flag = true;
        }
        self
    }

    /// Returns `true` if this entry is an enabled selectable action.
    #[inline]
    pub const fn is_selectable(&self) -> bool {
        matches!(
            self,
            Self::Action {
                disabled: false,
                ..
            }
        )
    }

    /// Return the action id if this entry is an enabled action.
    #[inline]
    pub const fn selectable_id(&self) -> Option<u32> {
        match *self {
            Self::Action {
                id,
                disabled: false,
                ..
            } => Some(id),
            _ => None,
        }
    }
}

/// Attached context menu triggered by secondary pointer button (`PointerButton::Secondary`)
/// or via [`DeferredCommands::open_context_menu`].
#[crate::component]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextMenu {
    #[property(layout)]
    pub items: Cow<'static, [ContextMenuItem]>,
    #[property(layout)]
    pub open: bool,
    #[property(layout)]
    pub anchor_point: Point,
    #[property]
    pub highlighted: Option<usize>,
    #[property]
    pub placement: Placement,
    #[property(layout)]
    pub item_height: Fixed,
    #[property(layout)]
    pub divider_height: Fixed,
    pub min_width: Fixed,
    pub bg_color: ThemedColor,
    pub border_color: ThemedColor,
    pub text_color: ThemedColor,
    #[property]
    pub shortcut_color: ThemedColor,
    #[property]
    pub disabled_color: ThemedColor,
    #[property]
    pub active_color: ThemedColor,
    #[property]
    pub active_text_color: ThemedColor,
    #[property]
    pub divider_color: ThemedColor,
}

impl Default for ContextMenu {
    fn default() -> Self {
        Self::new(&[] as &[ContextMenuItem])
    }
}

impl ContextMenu {
    pub fn new(items: impl Into<Cow<'static, [ContextMenuItem]>>) -> Self {
        Self {
            items: items.into(),
            open: false,
            anchor_point: Point::ZERO,
            highlighted: None,
            placement: Placement::BottomStart,
            item_height: Fixed::from_int(26),
            divider_height: Fixed::from_int(9),
            min_width: Fixed::from_int(164),
            bg_color: ThemedColor::Token(ColorToken::Surface),
            border_color: ThemedColor::Token(ColorToken::Outline),
            text_color: ThemedColor::Token(ColorToken::OnSurface),
            shortcut_color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
            disabled_color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
            active_color: ThemedColor::Token(ColorToken::Primary),
            active_text_color: ThemedColor::Token(ColorToken::OnPrimary),
            divider_color: ThemedColor::Token(ColorToken::Outline),
        }
    }

    pub const fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    pub fn with_min_width(mut self, width: impl Into<Fixed>) -> Self {
        self.min_width = width.into().max(Fixed::from_int(60));
        self
    }

    pub fn with_item_height(mut self, height: impl Into<Fixed>) -> Self {
        self.item_height = height.into().max(Fixed::ONE);
        self
    }

    pub fn build(items: impl Into<Cow<'static, [ContextMenuItem]>>) -> ContextMenuBuilder {
        ContextMenuBuilder {
            menu: ContextMenu::new(items),
            style: (),
            properties: (),
            bindings: (),
        }
    }

    /// First selectable (enabled action) item index.
    pub fn first_selectable(&self) -> Option<usize> {
        self.items.iter().position(ContextMenuItem::is_selectable)
    }

    /// Last selectable (enabled action) item index.
    pub fn last_selectable(&self) -> Option<usize> {
        self.items.iter().rposition(ContextMenuItem::is_selectable)
    }

    /// Open the menu anchored at logical viewport point `point`.
    pub fn open_at(&mut self, point: Point) -> bool {
        let was_open = self.open && self.anchor_point == point;
        self.open = true;
        self.anchor_point = point;
        self.highlighted = self.first_selectable();
        !was_open
    }

    /// Close the menu.
    pub fn close(&mut self) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        self.highlighted = None;
        true
    }

    /// Move keyboard highlight forward (`delta > 0`) or backward (`delta < 0`),
    /// skipping dividers and disabled items.
    pub fn move_highlight(&mut self, delta: i32) -> Option<usize> {
        let len = self.items.len();
        if len == 0 || delta == 0 {
            return self.highlighted;
        }
        let step: isize = if delta > 0 { 1 } else { -1 };
        let start = match self.highlighted {
            Some(idx) if idx < len => idx as isize,
            _ => {
                let target = if delta > 0 {
                    self.first_selectable()
                } else {
                    self.last_selectable()
                };
                self.highlighted = target;
                return target;
            }
        };
        for offset in 1..=len {
            let candidate = (start + step * offset as isize).rem_euclid(len as isize) as usize;
            if self.items[candidate].is_selectable() {
                self.highlighted = Some(candidate);
                return Some(candidate);
            }
        }
        None
    }

    /// Activate item at `index` if it is selectable, closing the menu and returning [`ItemSelected`].
    pub fn activate_index(&mut self, index: usize) -> Option<ItemSelected> {
        let id = self.items.get(index)?.selectable_id()?;
        self.close();
        Some(ItemSelected {
            id,
            index: index as u32,
        })
    }

    /// Activate the currently highlighted item.
    pub fn activate_highlighted(&mut self) -> Option<ItemSelected> {
        let idx = self.highlighted?;
        self.activate_index(idx)
    }

    /// Compute `(width, height)` of the popup menu.
    pub fn popup_size(&self, line_height: Fixed) -> (Fixed, Fixed) {
        let is_tui = line_height <= Fixed::ONE;
        let row_h = if is_tui {
            Fixed::ONE
        } else {
            self.item_height.max(line_height + Fixed::from_int(6))
        };
        let div_h = if is_tui {
            Fixed::ONE
        } else {
            self.divider_height
        };
        let pad_v = if is_tui {
            Fixed::from_int(2)
        } else {
            Fixed::from_int(8)
        };
        let mut h = pad_v;
        for item in self.items.iter() {
            h += match item {
                ContextMenuItem::Action { .. } => row_h,
                ContextMenuItem::Divider => div_h,
            };
        }
        let w = if is_tui {
            Fixed::from_int(24)
        } else {
            self.min_width
        };
        (w, h.max(row_h))
    }

    /// Hit-test a local Y coordinate inside the menu popup to an item index.
    pub fn item_at_local_y(&self, local_y: Fixed, line_height: Fixed) -> Option<usize> {
        let is_tui = line_height <= Fixed::ONE;
        let mut y = if is_tui {
            Fixed::ONE
        } else {
            Fixed::from_int(4)
        };
        let row_h = if is_tui {
            Fixed::ONE
        } else {
            self.item_height.max(line_height + Fixed::from_int(6))
        };
        let div_h = if is_tui {
            Fixed::ONE
        } else {
            self.divider_height
        };
        if local_y < y {
            return None;
        }
        for (idx, item) in self.items.iter().enumerate() {
            let h = match item {
                ContextMenuItem::Action { .. } => row_h,
                ContextMenuItem::Divider => div_h,
            };
            if local_y >= y && local_y < y + h {
                return Some(idx);
            }
            y += h;
        }
        None
    }
}

pub struct ContextMenuBuilder<P = (), B = (), S = ()> {
    menu: ContextMenu,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> ContextMenuBuilder<P, B, S> {
    pub fn placement(mut self, placement: Placement) -> Self {
        self.menu.placement = placement;
        self
    }

    pub fn min_width(mut self, width: impl Into<Fixed>) -> Self {
        self.menu = self.menu.with_min_width(width);
        self
    }

    pub fn item_height(mut self, height: impl Into<Fixed>) -> Self {
        self.menu = self.menu.with_item_height(height);
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(ContextMenuBuilder, ContextMenu, data(menu));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for ContextMenuBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.menu);
        ((self.style, self.properties), self.bindings)
    }
}

impl DeferredCommands<'_> {
    /// Programmatically open `owner`'s [`ContextMenu`] anchored at viewport point `point`.
    pub fn open_context_menu(&mut self, owner: Entity, point: Point) {
        self.apply(owner, point, |world, target, pt| {
            open_context_menu(world, target, pt);
            Ok(())
        });
    }

    /// Programmatically close `owner`'s [`ContextMenu`].
    pub fn close_context_menu(&mut self, owner: Entity) {
        self.apply(owner, (), |world, target, ()| {
            close_context_menu(world, target);
            Ok(())
        });
    }
}

#[derive(Default)]
struct ContextMenuPopupLink {
    popup: Option<Entity>,
    synced_rev: u64,
}

impl crate::ecs::Component for ContextMenuPopupLink {}

/// Internal overlay entity component spawned once per [`ContextMenu`] on `AppLayer::Top`.
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContextMenuPopup {
    owner: Entity,
}

pub(crate) fn open_context_menu(world: &mut World, owner: Entity, point: Point) -> bool {
    let Some(menu) = world.get_mut::<ContextMenu>(owner) else {
        return false;
    };
    let changed = menu.open_at(point);
    ensure_menu_popup_synced(world, owner);
    if world.is_alive(owner)
        && world.has::<Focusable>(owner)
        && let Some(focus) = world.resource_mut::<FocusState>()
    {
        focus.focused = Some(owner);
    }
    if changed {
        let _ = crate::input::event::emission::submit(world, owner, Opened { point });
    }
    changed
}

pub(crate) fn close_context_menu(world: &mut World, owner: Entity) -> bool {
    let Some(menu) = world.get_mut::<ContextMenu>(owner) else {
        return false;
    };
    if !menu.close() {
        return false;
    }
    ensure_menu_popup_synced(world, owner);
    let _ = crate::input::event::emission::submit(world, owner, Closed);
    true
}

fn ensure_menu_popup_synced(world: &mut World, owner: Entity) {
    let Some(open) = world.get::<ContextMenu>(owner).map(|m| m.open) else {
        return;
    };
    let existing = world
        .get::<ContextMenuPopupLink>(owner)
        .and_then(|link| link.popup)
        .filter(|&e| world.is_alive(e));

    if !open {
        if let Some(popup) = existing {
            super::cell_helpers::set_entity_hidden(world, popup, true);
        }
        return;
    }

    let default_style = Style::default();
    let owner_style = world.get::<Style>(owner).unwrap_or(&default_style);
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, owner, owner_style);
    let is_tui = lh <= Fixed::ONE;
    let owner_stack = super::cell_helpers::resolve_inherited_font_stack(world, owner);
    let owner_font_size = match super::cell_helpers::resolve_inherited_font_size(world, owner) {
        crate::ui::FontSize::Pixels(px) => Some(px.max(1)),
        crate::ui::FontSize::Inherit | crate::ui::FontSize::Native => None,
    };
    let fonts = world.resource::<FontManager>();
    let vp_max_w = (super::cell_helpers::viewport_rect(world).w - Fixed::from_int(16))
        .max(Fixed::from_int(64));
    let (pw, ph, bg_color, border_color, anchor_point, placement) = {
        let Some(menu) = world.get::<ContextMenu>(owner) else {
            return;
        };
        let (base_w, ph) = menu.popup_size(lh);
        let pad_x = if is_tui {
            Fixed::ONE
        } else {
            Fixed::from_int(12)
        };
        let sc_gap = if is_tui {
            Fixed::from_int(2)
        } else {
            Fixed::from_int(16)
        };
        let mut needed_w = base_w;
        for item in menu.items.iter() {
            if let ContextMenuItem::Action {
                label, shortcut, ..
            } = item
            {
                let lw = super::cell_helpers::measure_inline_text(
                    fonts,
                    owner_stack,
                    owner_font_size,
                    label.as_ref(),
                    is_tui,
                );
                let sw = shortcut.as_ref().map_or(Fixed::ZERO, |sc| {
                    sc_gap
                        + super::cell_helpers::measure_inline_text(
                            fonts,
                            owner_stack,
                            owner_font_size,
                            sc.as_ref(),
                            is_tui,
                        )
                });
                let row_w = lw + sw + pad_x * Fixed::from_int(2) + Fixed::from_int(10);
                if row_w > needed_w {
                    needed_w = row_w;
                }
            }
        }
        let pw = needed_w.min(vp_max_w.max(base_w));
        (
            pw,
            ph,
            menu.bg_color,
            menu.border_color,
            menu.anchor_point,
            menu.placement,
        )
    };

    let (popup, created) = match existing {
        Some(popup) => (popup, false),
        None => {
            let popup = crate::ui::builder::WidgetBuilder::new(world)
                .layout(LayoutStyle {
                    position: Position::Absolute,
                    width: Dimension::Px(pw),
                    height: Dimension::Px(ph),
                    ..Default::default()
                })
                .bg_color(bg_color)
                .border_color(border_color)
                .border_width(Fixed::ONE)
                .border_radius(Fixed::from_int(6))
                .id();
            crate::ui::view::insert_component(world, popup, ContextMenuPopup { owner });
            crate::ui::view::insert_component(
                world,
                popup,
                Popover::at_point(anchor_point)
                    .with_placement(placement)
                    .with_offset(Fixed::ZERO)
                    .with_flip(true)
                    .with_clamp(true)
                    .with_dismiss(DismissPolicy::ConsumeOutsideClick),
            );
            world.insert(popup, HitTarget);
            world.insert(popup, Focusable);
            let _ = crate::input::event::runtime::install_listener(
                world,
                popup,
                crate::input::event::listeners::ListenerSelector::new(
                    Popover::Dismissed,
                    |_, _| true,
                ),
                context_menu_popup_dismissed::callback::<crate::input::event::callback::NodeContext>(
                ),
            );
            if let Some(top) = super::cell_helpers::ensure_top_layer(world) {
                world.insert(popup, Parent(top));
                if let Some(children) = world.get_mut::<Children>(top) {
                    children.0.push(popup);
                } else {
                    world.insert(top, Children(alloc::vec![popup]));
                }
                world.invalidate(top);
            }
            if let Some(snapshot) = world.resource_mut::<crate::ui::render_system::LayoutSnapshot>()
            {
                snapshot.invalidate();
            }
            crate::ui::attach_handlers_for(world, popup);
            world.insert(
                owner,
                ContextMenuPopupLink {
                    popup: Some(popup),
                    synced_rev: 0,
                },
            );
            (popup, true)
        }
    };

    let mut changed = created;
    let style_differs = world.get::<Style>(popup).is_some_and(|style| {
        style.layout.width != Dimension::Px(pw)
            || style.layout.height != Dimension::Px(ph)
            || style.bg_color != Some(bg_color)
            || style.border_color != Some(border_color)
    });
    if style_differs && let Some(style) = world.get_mut::<Style>(popup) {
        style.layout.width = Dimension::Px(pw);
        style.layout.height = Dimension::Px(ph);
        style.bg_color = Some(bg_color);
        style.border_color = Some(border_color);
        changed = true;
    }
    let desired_anchor = super::popover::AnchorTarget::Point(anchor_point);
    let popover_differs = world.get::<Popover>(popup).is_some_and(|pop| {
        pop.anchor != desired_anchor
            || pop.placement != placement
            || pop.dismiss != DismissPolicy::ConsumeOutsideClick
    });
    if popover_differs && let Some(pop) = world.get_mut::<Popover>(popup) {
        pop.anchor = desired_anchor;
        pop.placement = placement;
        pop.dismiss = DismissPolicy::ConsumeOutsideClick;
        changed = true;
    }
    if super::cell_helpers::sync_overlay_typography(world, owner, popup) {
        changed = true;
    }
    if world.has::<crate::ui::Hidden>(popup) {
        super::cell_helpers::set_entity_hidden(world, popup, false);
        changed = true;
    }
    let menu_rev = world.component_revision::<ContextMenu>();
    let rev_changed = world
        .get::<ContextMenuPopupLink>(owner)
        .is_some_and(|link| link.synced_rev != menu_rev);
    if (changed || rev_changed)
        && let Some(link) = world.get_mut::<ContextMenuPopupLink>(owner)
    {
        link.synced_rev = menu_rev;
    }
    if changed {
        world.invalidate(popup);
    } else if rev_changed {
        world.invalidate_visual(popup);
    }
}

fn retire_context_menu(world: &mut World, entity: Entity) {
    if !world.has::<ContextMenu>(entity)
        && let Some(popup) = world
            .remove::<ContextMenuPopupLink>(entity)
            .and_then(|link| link.popup)
            .filter(|&e| world.is_alive(e))
    {
        crate::ui::despawn_subtree(world, popup);
    }
}

#[crate::event]
fn context_menu_popup_dismissed(
    node: entity!(),
    _event: event!(PopoverDismissed),
    popups: query!(ContextMenuPopup),
    commands: commands!(),
) {
    let Some(popup) = popups.get(node).copied() else {
        return;
    };
    commands.apply(popup.owner, (), |world, owner, ()| {
        close_context_menu(world, owner);
        Ok(())
    });
}

#[crate::event]
fn context_menu_attach(entity: entity!(), menus: query!(ContextMenu), commands: commands!()) {
    if menus.get(entity).is_none() {
        return;
    }
    commands.apply(entity, (), |world, owner, ()| {
        world.insert(owner, HitTarget);
        world.insert(owner, Focusable);
        ensure_menu_popup_synced(world, owner);
        Ok(())
    });
}

#[crate::event]
fn context_menu_pointer_down(
    node: entity!(),
    input: event!(PointerDown),
    menus: query!(ContextMenu),
    commands: commands!(),
) -> bool {
    if input.button != PointerButton::Secondary || menus.get(node).is_none() {
        return false;
    }
    let pt = Point::new(input.x, input.y);
    commands.apply(node, pt, |world, owner, point| {
        open_context_menu(world, owner, point);
        Ok(())
    });
    true
}

#[crate::event]
fn context_menu_popup_move(
    node: entity!(),
    input: event!(PointerMove),
    popups: query!(ContextMenuPopup),
    menus: query!(ContextMenu),
    parents: query!(Parent),
    styles: query!(Style),
    fonts: res!(optional FontManager),
    commands: commands!(),
) -> bool {
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    let Some(menu) = menus.get(popup.owner) else {
        return false;
    };
    let lh = super::cell_helpers::resolve_inherited_event_line_height(
        node,
        &|e| parents.get(e).map(|p| p.0),
        &|e| styles.get(e),
        fonts.as_deref(),
    );
    let next_hl = menu
        .item_at_local_y(input.local_y, lh)
        .filter(|&idx| menu.items[idx].is_selectable());
    if next_hl != menu.highlighted {
        commands.apply(popup.owner, (node, next_hl), |world, owner, (pop, hl)| {
            if let Some(m) = world.get_mut::<ContextMenu>(owner) {
                m.highlighted = hl;
            }
            world.invalidate_visual(pop);
            Ok(())
        });
    }
    false
}

#[crate::event]
fn context_menu_popup_tap(
    node: entity!(),
    input: event!(Tap),
    popups: query!(ContextMenuPopup, ComputedRect),
    menus: query!(ContextMenu),
    parents: query!(Parent),
    scrolls: query!(crate::input::event::scroll::ScrollOffset),
    styles: query!(Style),
    fonts: res!(optional FontManager),
    commands: commands!(),
) -> bool {
    let Some((popup, rect)) = popups.get(node) else {
        return false;
    };
    let owner = popup.owner;
    let Some(menu) = menus.get(owner) else {
        return false;
    };
    let (_, local_y) = super::cell_helpers::tap_local_point(
        node,
        rect.0,
        input.x,
        input.y,
        &|e| parents.get(e).map(|p| p.0),
        &|e| scrolls.get(e).copied(),
    );
    let lh = super::cell_helpers::resolve_inherited_event_line_height(
        node,
        &|e| parents.get(e).map(|p| p.0),
        &|e| styles.get(e),
        fonts.as_deref(),
    );
    let Some(idx) = menu.item_at_local_y(local_y, lh) else {
        return true;
    };
    if !menu.items[idx].is_selectable() {
        return true;
    }
    commands.apply(owner, idx, |world, owner, idx| {
        if let Some(selected) = world
            .get_mut::<ContextMenu>(owner)
            .and_then(|m| m.activate_index(idx))
        {
            ensure_menu_popup_synced(world, owner);
            let _ = crate::input::event::emission::submit(world, owner, selected);
            let _ = crate::input::event::emission::submit(world, owner, Closed);
        }
        Ok(())
    });
    true
}

fn handle_context_menu_key(world: &mut World, owner: Entity, pop: Option<Entity>, key: Key) {
    let is_escape = key.code == KEY_ESCAPE || matches!(key.physical, Some(PhysicalKey::Escape));
    let is_enter = key.code == KEY_RETURN
        || key.code == u32::from(b' ')
        || matches!(
            key.physical,
            Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter | PhysicalKey::Space)
        );
    if is_escape {
        close_context_menu(world, owner);
    } else if is_enter {
        if let Some(selected) = world
            .get_mut::<ContextMenu>(owner)
            .and_then(ContextMenu::activate_highlighted)
        {
            ensure_menu_popup_synced(world, owner);
            let _ = crate::input::event::emission::submit(world, owner, selected);
            let _ = crate::input::event::emission::submit(world, owner, Closed);
        }
    } else if let Some(menu) = world.get_mut::<ContextMenu>(owner) {
        match (key.physical, key.code) {
            (Some(PhysicalKey::ArrowDown), _) => {
                menu.move_highlight(1);
            }
            (Some(PhysicalKey::ArrowUp), _) => {
                menu.move_highlight(-1);
            }
            (Some(PhysicalKey::Home), _) | (_, KEY_HOME) => {
                menu.highlighted = menu.first_selectable();
            }
            (Some(PhysicalKey::End), _) | (_, KEY_END) => {
                menu.highlighted = menu.last_selectable();
            }
            _ => {}
        }
        if let Some(pop) = pop {
            world.invalidate_visual(pop);
        }
    }
}

fn is_context_menu_key(event: &Key) -> bool {
    let mods = event.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }
    matches!(
        (event.physical, event.code),
        (
            Some(
                PhysicalKey::ArrowUp
                    | PhysicalKey::ArrowDown
                    | PhysicalKey::Home
                    | PhysicalKey::End
                    | PhysicalKey::Enter
                    | PhysicalKey::NumpadEnter
                    | PhysicalKey::Space
                    | PhysicalKey::Escape
            ),
            _
        ) | (_, KEY_HOME | KEY_END | KEY_RETURN | KEY_ESCAPE)
    ) || event.code == u32::from(b' ')
}

#[crate::event]
fn context_menu_popup_key(
    node: entity!(),
    event: event!(Key),
    popups: query!(ContextMenuPopup),
    commands: commands!(),
) -> bool {
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    if !is_context_menu_key(event) {
        return false;
    }
    if !event.pressed {
        return true;
    }
    commands.apply(popup.owner, (node, *event), |world, owner, (pop, key)| {
        handle_context_menu_key(world, owner, Some(pop), key);
        Ok(())
    });
    true
}

#[crate::event]
fn context_menu_host_key(
    node: entity!(),
    event: event!(Key),
    menus: query!(ContextMenu),
    commands: commands!(),
) -> bool {
    let Some(menu) = menus.get(node) else {
        return false;
    };
    if !menu.open || !is_context_menu_key(event) {
        return false;
    }
    if !event.pressed {
        return true;
    }
    commands.apply(node, *event, |world, owner, key| {
        let pop = world
            .get::<ContextMenuPopupLink>(owner)
            .and_then(|l| l.popup);
        handle_context_menu_key(world, owner, pop, key);
        Ok(())
    });
    true
}

#[crate::view(
    component = ContextMenu,
    name = "ContextMenu",
    invalidation = Visual,
    attach = context_menu_attach::callback(),
    input = (context_menu_pointer_down::callback(), context_menu_host_key::callback())
)]
fn context_menu_host_view() {}

#[crate::view(
    component = ContextMenuPopup,
    name = "ContextMenuPopup",
    priority = 65,
    input = (
        context_menu_popup_move::callback(),
        context_menu_popup_tap::callback(),
        context_menu_popup_key::callback(),
    )
)]
fn context_menu_popup_render(
    node: entity!(),
    popups: query!(ContextMenuPopup),
    menus: query!(ContextMenu),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some(popup) = popups.get(node) else {
        return;
    };
    let Some(menu) = menus.get(popup.owner) else {
        return;
    };
    let rect = paint.rect();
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
            color: menu.bg_color.resolve_in(&theme, wstate),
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
            color: menu.border_color.resolve_in(&theme, wstate),
            width: Fixed::ONE,
            radius,
            opa: 255,
        },
        clip,
    );
    paint.set_background_handled(true);

    let fonts_opt = fonts.as_deref();
    let lh = super::cell_helpers::paint_line_height(fonts_opt, paint);
    let is_tui = lh <= Fixed::ONE;
    let row_h = if is_tui {
        Fixed::ONE
    } else {
        menu.item_height.max(lh + Fixed::from_int(6))
    };
    let div_h = if is_tui {
        Fixed::ONE
    } else {
        menu.divider_height
    };
    let pad_x = if is_tui {
        Fixed::ONE
    } else {
        Fixed::from_int(10)
    };
    let mut cur_y = rect.y
        + if is_tui {
            Fixed::ONE
        } else {
            Fixed::from_int(4)
        };

    let text_fg = menu.text_color.resolve_in(&theme, wstate);
    let shortcut_fg = menu.shortcut_color.resolve_in(&theme, wstate);
    let disabled_fg = menu.disabled_color.resolve_in(&theme, wstate);
    let active_bg = menu.active_color.resolve_in(&theme, wstate);
    let active_fg = menu.active_text_color.resolve_in(&theme, wstate);
    let divider_col = menu.divider_color.resolve_in(&theme, wstate);

    for (idx, item) in menu.items.iter().enumerate() {
        match item {
            ContextMenuItem::Divider => {
                let line_y = cur_y + div_h / Fixed::from_int(2);
                let div_rect = Rect::new(
                    rect.x + pad_x,
                    line_y,
                    (rect.w - pad_x * Fixed::from_int(2)).max(Fixed::ZERO),
                    Fixed::ONE,
                );
                paint.draw_clipped(
                    &DrawCommand::Fill {
                        area: div_rect,
                        transform: paint.transform(),
                        quad: paint.quad_for(div_rect),
                        color: divider_col,
                        radius: Fixed::ZERO,
                        opa: 140,
                    },
                    clip,
                );
                cur_y += div_h;
            }
            ContextMenuItem::Action {
                label,
                shortcut,
                disabled,
                ..
            } => {
                let row_rect = Rect::new(
                    rect.x + Fixed::from_int(4),
                    cur_y,
                    (rect.w - Fixed::from_int(8)).max(Fixed::ZERO),
                    row_h,
                );
                let is_hl = !disabled && menu.highlighted == Some(idx);
                if is_hl {
                    paint.draw_clipped(
                        &DrawCommand::Fill {
                            area: row_rect,
                            transform: paint.transform(),
                            quad: paint.quad_for(row_rect),
                            color: active_bg,
                            radius: Fixed::from_int(4),
                            opa: 255,
                        },
                        clip,
                    );
                }
                if let Some(rc) = clip.intersect(&row_rect) {
                    let fg = if *disabled {
                        disabled_fg
                    } else if is_hl {
                        active_fg
                    } else {
                        text_fg
                    };
                    let ty = cur_y + ((row_h - lh) / Fixed::from_int(2)).max(Fixed::ZERO);
                    let shortcut_layout = shortcut.as_ref().map(|sc| {
                        let sw = {
                            let typo = paint.typography();
                            super::cell_helpers::measure_inline_text(
                                fonts_opt,
                                Some(typo.font_stack),
                                typo.font_size,
                                sc.as_ref(),
                                is_tui,
                            )
                        };
                        let sx = (row_rect.x + row_rect.w - pad_x - sw).max(row_rect.x + pad_x);
                        (sc, sx)
                    });
                    let label_clip = if let Some((_, sx)) = shortcut_layout {
                        let sc_gap = if is_tui {
                            Fixed::ONE
                        } else {
                            Fixed::from_int(8)
                        };
                        let max_x = (sx - sc_gap).max(row_rect.x + pad_x);
                        rc.intersect(&Rect::new(
                            row_rect.x,
                            row_rect.y,
                            (max_x - row_rect.x).max(Fixed::ZERO),
                            row_rect.h,
                        ))
                    } else {
                        Some(rc)
                    };
                    if let Some(lc) = label_clip {
                        super::cell_helpers::draw_inline_text(
                            paint,
                            fonts_opt,
                            label.as_ref(),
                            Point::new(row_rect.x + pad_x, ty),
                            fg,
                            lc,
                            is_tui,
                        );
                    }
                    if let Some((sc, sx)) = shortcut_layout {
                        let sc_col = if is_hl { active_fg } else { shortcut_fg };
                        super::cell_helpers::draw_inline_text(
                            paint,
                            fonts_opt,
                            sc.as_ref(),
                            Point::new(sx, ty),
                            sc_col,
                            rc,
                            is_tui,
                        );
                    }
                }
                cur_y += row_h;
            }
        }
    }
}

fn resolve_context_menu_popup_cursor(
    world: &World,
    entity: Entity,
    _is_start: bool,
    enabled: bool,
    pointer_pos: Option<(Fixed, Fixed)>,
) -> Option<crate::surface::CursorIcon> {
    if !enabled {
        return None;
    }
    let Some((px, py)) = pointer_pos else {
        return Some(crate::surface::CursorIcon::Pointer);
    };
    let popup = world.get::<ContextMenuPopup>(entity)?;
    let menu = world.get::<ContextMenu>(popup.owner)?;
    let rect = world.get::<ComputedRect>(entity)?;
    let (_, local_y) = super::cell_helpers::tap_local_point(
        entity,
        rect.0,
        px,
        py,
        &|e| world.get::<Parent>(e).map(|p| p.0),
        &|e| {
            world
                .get::<crate::input::event::scroll::ScrollOffset>(e)
                .copied()
        },
    );
    let default_style = Style::default();
    let style = world.get::<Style>(entity).unwrap_or(&default_style);
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
    let idx = menu.item_at_local_y(local_y, lh)?;
    menu.items[idx]
        .is_selectable()
        .then_some(crate::surface::CursorIcon::Pointer)
}

pub(crate) use context_menu_host_view::declaration as view_declaration;
pub(crate) use context_menu_popup_render::declaration as popup_view_declaration;

pub fn view() -> crate::ui::View {
    context_menu_host_view::view()
        .with_reconcile(|world, entity| {
            ensure_menu_popup_synced(world, entity);
            false
        })
        .with_retire(retire_context_menu)
}

pub(crate) fn popup_view() -> crate::ui::View {
    context_menu_popup_render::view().with_cursor(resolve_context_menu_popup_cursor)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/context_menu.rs"]
mod tests;

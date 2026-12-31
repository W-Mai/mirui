//! Dropdown selection control built atop button-style trigger chrome,
//! [`Popover`](super::Popover) (`AnchorTarget::Entity`) viewport-aware placement,
//! and a zero-allocation scrollable option list with keyboard navigation.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use crate::ecs::{Entity, World};
use crate::input::event::focus::Focusable;
use crate::input::event::gesture::Tap;
use crate::input::event::input::{
    KEY_END, KEY_ESCAPE, KEY_HOME, KEY_RETURN, Key, PhysicalKey, PointerMove, Wheel,
};
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::types::{Dimension, Fixed, Point, Rect, Transform};
use crate::ui::icons::{ICON_CHEVRON_DOWN, ICON_CHEVRON_UP, IconAsset};
use crate::ui::layout::{LayoutStyle, Position};
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::widgets::popover::{
    DismissPolicy, Dismissed as PopoverDismissed, Placement, Popover,
};
use crate::ui::{Children, ComputedRect, HitTarget, InteractionFeedback, Parent, Style};

crate::input::event::contract::widget_events! {
    Select;
    Changed as "SelectChanged" { index: u32, previous: Option<u32> },
    Opened as "SelectOpened",
    Closed as "SelectClosed",
}

/// One selectable entry inside a [`Select`] dropdown.
///
/// Uses [`Cow<'static, str>`] so static option tables perform zero heap allocations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub label: Cow<'static, str>,
    pub disabled: bool,
}

impl SelectOption {
    /// Compile-time constructor for static zero-allocation option slices.
    pub const fn new(label: &'static str) -> Self {
        Self {
            label: Cow::Borrowed(label),
            disabled: false,
        }
    }

    /// Construct from any static or owned label.
    pub fn from_label(label: impl Into<Cow<'static, str>>) -> Self {
        Self {
            label: label.into(),
            disabled: false,
        }
    }

    /// Mark this option disabled (non-selectable and skipped during keyboard navigation).
    pub const fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }

    /// Toggle disabled state.
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl From<&'static str> for SelectOption {
    fn from(label: &'static str) -> Self {
        Self::new(label)
    }
}

impl From<String> for SelectOption {
    fn from(label: String) -> Self {
        Self::from_label(label)
    }
}

impl From<Cow<'static, str>> for SelectOption {
    fn from(label: Cow<'static, str>) -> Self {
        Self::from_label(label)
    }
}

/// Dropdown selector pairing a trigger button with an anchored [`Popover`] option list.
///
/// Supports static zero-allocation option slices (`&[SelectOption]`) or dynamic `Vec<SelectOption>`,
/// full keyboard navigation (`Up`/`Down`/`Home`/`End`/`Enter`/`Space`/`Escape`), viewport-aware
/// placement flipping via [`Popover`], and pure semantic [`ColorToken`] styling.
#[crate::component]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Select {
    #[property(layout)]
    pub options: Cow<'static, [SelectOption]>,
    #[property]
    pub selected: Option<usize>,
    #[property(layout)]
    pub open: bool,
    #[property]
    pub highlighted: Option<usize>,
    #[property]
    pub scroll_offset: usize,
    #[property]
    pub placeholder: Cow<'static, str>,
    #[property]
    pub placement: Placement,
    #[property(layout)]
    pub max_visible_items: u8,
    #[property(layout)]
    pub item_height: Fixed,
    pub bg_color: ThemedColor,
    pub border_color: ThemedColor,
    pub text_color: ThemedColor,
    #[property]
    pub placeholder_color: ThemedColor,
    #[property]
    pub popup_bg_color: ThemedColor,
    #[property]
    pub active_color: ThemedColor,
    #[property]
    pub active_text_color: ThemedColor,
    #[property]
    pub chevron_color: ThemedColor,
}

impl Default for Select {
    fn default() -> Self {
        Self::new(&[] as &[SelectOption])
    }
}

impl Select {
    /// Construct a `Select` from a static slice or owned `Vec` of [`SelectOption`]s.
    pub fn new(options: impl Into<Cow<'static, [SelectOption]>>) -> Self {
        Self {
            options: options.into(),
            selected: None,
            open: false,
            highlighted: None,
            scroll_offset: 0,
            placeholder: Cow::Borrowed("Select..."),
            placement: Placement::BottomStart,
            max_visible_items: 8,
            item_height: Fixed::from_int(26),
            bg_color: ThemedColor::Token(ColorToken::SurfaceVariant),
            border_color: ThemedColor::Token(ColorToken::Outline),
            text_color: ThemedColor::Token(ColorToken::OnSurface),
            placeholder_color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
            popup_bg_color: ThemedColor::Token(ColorToken::Surface),
            active_color: ThemedColor::Token(ColorToken::Primary),
            active_text_color: ThemedColor::Token(ColorToken::OnPrimary),
            chevron_color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
        }
    }

    /// Construct a `Select` from an iterator of string labels.
    pub fn from_labels(labels: impl IntoIterator<Item = impl Into<Cow<'static, str>>>) -> Self {
        let opts: Vec<SelectOption> = labels.into_iter().map(SelectOption::from_label).collect();
        Self::new(opts)
    }

    pub fn with_selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected.filter(|&idx| idx < self.options.len());
        self
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<Cow<'static, str>>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub const fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    pub const fn with_max_visible_items(mut self, count: u8) -> Self {
        self.max_visible_items = if count == 0 { 1 } else { count };
        self
    }

    pub fn with_item_height(mut self, height: impl Into<Fixed>) -> Self {
        self.item_height = height.into().max(Fixed::ONE);
        self
    }

    pub fn with_bg_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.bg_color = color.into();
        self
    }

    pub fn with_border_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.border_color = color.into();
        self
    }

    pub fn with_active_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.active_color = color.into();
        self
    }

    pub fn build(options: impl Into<Cow<'static, [SelectOption]>>) -> SelectBuilder {
        SelectBuilder {
            select: Select::new(options),
            style: (),
            properties: (),
            bindings: (),
        }
    }

    /// Label of the currently selected option, if any.
    #[inline]
    pub fn selected_label(&self) -> Option<&str> {
        self.selected
            .and_then(|idx| self.options.get(idx))
            .map(|opt| opt.label.as_ref())
    }

    /// Number of visible rows in the popup menu.
    #[inline]
    pub fn visible_count(&self) -> usize {
        self.options
            .len()
            .min(usize::from(self.max_visible_items.max(1)))
    }

    /// Find the first enabled option index.
    pub fn first_enabled(&self) -> Option<usize> {
        self.options.iter().position(|opt| !opt.disabled)
    }

    /// Find the last enabled option index.
    pub fn last_enabled(&self) -> Option<usize> {
        self.options.iter().rposition(|opt| !opt.disabled)
    }

    /// Open the dropdown and seed `highlighted` from `selected` or the first enabled option.
    pub fn open_menu(&mut self) -> bool {
        if self.open {
            return false;
        }
        self.open = true;
        self.highlighted = self
            .selected
            .filter(|&idx| self.options.get(idx).is_some_and(|o| !o.disabled))
            .or_else(|| self.first_enabled());
        self.ensure_highlighted_visible();
        true
    }

    /// Close the dropdown.
    pub fn close_menu(&mut self) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        true
    }

    /// Move `highlighted` forward (`delta > 0`) or backward (`delta < 0`), skipping disabled options.
    pub fn move_highlight(&mut self, delta: i32) -> Option<usize> {
        let len = self.options.len();
        if len == 0 || delta == 0 {
            return self.highlighted;
        }
        let step: isize = if delta > 0 { 1 } else { -1 };
        let start = match self.highlighted {
            Some(idx) if idx < len => idx as isize,
            _ => {
                let target = if delta > 0 {
                    self.first_enabled()
                } else {
                    self.last_enabled()
                };
                self.highlighted = target;
                self.ensure_highlighted_visible();
                return target;
            }
        };
        for offset in 1..=len {
            let candidate = (start + step * offset as isize).rem_euclid(len as isize) as usize;
            if !self.options[candidate].disabled {
                self.highlighted = Some(candidate);
                self.ensure_highlighted_visible();
                return Some(candidate);
            }
        }
        None
    }

    /// Keep `highlighted` within `[scroll_offset, scroll_offset + visible_count)`.
    pub fn ensure_highlighted_visible(&mut self) {
        let visible = self.visible_count();
        if visible == 0 {
            self.scroll_offset = 0;
            return;
        }
        let max_scroll = self.options.len().saturating_sub(visible);
        self.scroll_offset = self.scroll_offset.min(max_scroll);
        if let Some(hl) = self.highlighted {
            if hl < self.scroll_offset {
                self.scroll_offset = hl;
            } else if hl >= self.scroll_offset + visible {
                self.scroll_offset = (hl + 1).saturating_sub(visible).min(max_scroll);
            }
        }
    }

    /// Scroll visible window by `delta_rows` (positive scrolls down).
    pub fn scroll_by(&mut self, delta_rows: i32) -> bool {
        let visible = self.visible_count();
        let max_scroll = self.options.len().saturating_sub(visible);
        let next = if delta_rows >= 0 {
            self.scroll_offset
                .saturating_add(delta_rows as usize)
                .min(max_scroll)
        } else {
            self.scroll_offset
                .saturating_sub(delta_rows.unsigned_abs() as usize)
        };
        if next == self.scroll_offset {
            return false;
        }
        self.scroll_offset = next;
        true
    }

    /// Commit `index` as the active selection if it is in bounds and enabled.
    /// Returns `Some(Changed)` when the selected index actually changed.
    pub fn select_index(&mut self, index: usize) -> Option<Changed> {
        let opt = self.options.get(index)?;
        if opt.disabled {
            return None;
        }
        let prev = self.selected;
        self.selected = Some(index);
        self.highlighted = Some(index);
        if prev != Some(index) {
            Some(Changed {
                index: index as u32,
                previous: prev.map(|i| i as u32),
            })
        } else {
            None
        }
    }

    /// Commit the currently highlighted option and close the dropdown.
    pub fn confirm_highlighted(&mut self) -> (Option<Changed>, bool) {
        let changed = self.highlighted.and_then(|idx| self.select_index(idx));
        let closed = self.close_menu();
        (changed, closed)
    }

    /// Popup dimensions `(width, height)` derived from the trigger width and visible items.
    pub fn popup_size(&self, trigger_width: Fixed, line_height: Fixed) -> (Fixed, Fixed) {
        let row_h = if line_height <= Fixed::ONE {
            Fixed::ONE
        } else {
            self.item_height.max(line_height + Fixed::from_int(6))
        };
        let rows = self.visible_count().max(1) as i32;
        let pad = if line_height <= Fixed::ONE {
            Fixed::from_int(2)
        } else {
            Fixed::from_int(4)
        };
        let w = trigger_width.max(Fixed::from_int(100));
        let h = row_h * Fixed::from_int(rows) + pad;
        (w, h)
    }
}

pub struct SelectBuilder<P = (), B = (), S = ()> {
    select: Select,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> SelectBuilder<P, B, S> {
    pub fn selected(mut self, index: Option<usize>) -> Self {
        self.select = self.select.with_selected(index);
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<Cow<'static, str>>) -> Self {
        self.select.placeholder = placeholder.into();
        self
    }

    pub fn placement(mut self, placement: Placement) -> Self {
        self.select.placement = placement;
        self
    }

    pub fn max_visible_items(mut self, count: u8) -> Self {
        self.select = self.select.with_max_visible_items(count);
        self
    }

    pub fn item_height(mut self, height: impl Into<Fixed>) -> Self {
        self.select = self.select.with_item_height(height);
        self
    }

    pub fn bg_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.select.bg_color = color.into();
        self
    }

    pub fn active_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.select.active_color = color.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(SelectBuilder, Select, data(select));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for SelectBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.select);
        ((self.style, self.properties), self.bindings)
    }
}

#[derive(Default)]
struct SelectPopupLink {
    popup: Option<Entity>,
    synced_rev: u64,
}

impl crate::ecs::Component for SelectPopupLink {}

/// Internal overlay entity component spawned once per [`Select`] on `AppLayer::Top`.
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectPopup {
    owner: Entity,
}

fn ensure_popup_synced(world: &mut World, owner: Entity) {
    let Some(open) = world.get::<Select>(owner).map(|s| s.open) else {
        return;
    };
    let existing = world
        .get::<SelectPopupLink>(owner)
        .and_then(|link| link.popup)
        .filter(|&e| world.is_alive(e));

    if !open {
        if let Some(popup) = existing {
            super::cell_helpers::set_entity_hidden(world, popup, true);
        }
        return;
    }

    let trigger_w = world
        .get::<ComputedRect>(owner)
        .map_or(Fixed::from_int(140), |r| r.0.w);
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
    let (pw, ph, popup_bg_color, border_color, placement) = {
        let Some(select) = world.get::<Select>(owner) else {
            return;
        };
        let (base_w, ph) = select.popup_size(trigger_w, lh);
        let pad_x = if is_tui {
            Fixed::ONE
        } else {
            Fixed::from_int(10)
        };
        let check_pad = if is_tui {
            Fixed::from_int(2)
        } else {
            Fixed::from_int(16)
        };
        let mut needed_w = base_w;
        for opt in select.options.iter() {
            let lw = super::cell_helpers::measure_inline_text(
                fonts,
                owner_stack,
                owner_font_size,
                opt.label.as_ref(),
                is_tui,
            );
            let row_w = lw + pad_x * Fixed::from_int(2) + check_pad + Fixed::from_int(8);
            if row_w > needed_w {
                needed_w = row_w;
            }
        }
        let pw = needed_w.min(vp_max_w.max(base_w));
        (
            pw,
            ph,
            select.popup_bg_color,
            select.border_color,
            select.placement,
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
                .bg_color(popup_bg_color)
                .border_color(border_color)
                .border_width(Fixed::ONE)
                .border_radius(Fixed::from_int(4))
                .id();
            crate::ui::view::insert_component(world, popup, SelectPopup { owner });
            crate::ui::view::insert_component(
                world,
                popup,
                Popover::at_entity(owner)
                    .with_placement(placement)
                    .with_offset(Fixed::from_int(2))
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
                select_popup_dismissed::callback::<crate::input::event::callback::NodeContext>(),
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
                SelectPopupLink {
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
            || style.bg_color != Some(popup_bg_color)
            || style.border_color != Some(border_color)
    });
    if style_differs && let Some(style) = world.get_mut::<Style>(popup) {
        style.layout.width = Dimension::Px(pw);
        style.layout.height = Dimension::Px(ph);
        style.bg_color = Some(popup_bg_color);
        style.border_color = Some(border_color);
        changed = true;
    }
    let popover_differs = world
        .get::<Popover>(popup)
        .is_some_and(|pop| pop.placement != placement);
    if popover_differs && let Some(pop) = world.get_mut::<Popover>(popup) {
        pop.placement = placement;
        changed = true;
    }
    if super::cell_helpers::sync_overlay_typography(world, owner, popup) {
        changed = true;
    }
    if world.has::<crate::ui::Hidden>(popup) {
        super::cell_helpers::set_entity_hidden(world, popup, false);
        changed = true;
    }
    let select_rev = world.component_revision::<Select>();
    let rev_changed = world
        .get::<SelectPopupLink>(owner)
        .is_some_and(|link| link.synced_rev != select_rev);
    if (changed || rev_changed)
        && let Some(link) = world.get_mut::<SelectPopupLink>(owner)
    {
        link.synced_rev = select_rev;
    }
    if changed {
        world.invalidate(popup);
        world.invalidate_visual(owner);
    } else if rev_changed {
        world.invalidate_visual(popup);
    }
}

fn retire_select(world: &mut World, entity: Entity) {
    if !world.has::<Select>(entity)
        && let Some(popup) = world
            .remove::<SelectPopupLink>(entity)
            .and_then(|link| link.popup)
            .filter(|&e| world.is_alive(e))
    {
        crate::ui::despawn_subtree(world, popup);
    }
}

#[crate::event]
fn select_popup_dismissed(
    node: entity!(),
    _event: event!(PopoverDismissed),
    popups: query!(SelectPopup),
    commands: commands!(),
) {
    let Some(popup) = popups.get(node).copied() else {
        return;
    };
    commands.apply(popup.owner, (), |world, owner, ()| {
        if let Some(sel) = world.get_mut::<Select>(owner)
            && sel.close_menu()
        {
            ensure_popup_synced(world, owner);
            let _ = crate::input::event::emission::submit(world, owner, Closed);
        }
        Ok(())
    });
}

#[crate::event]
fn select_attach(entity: entity!(), selects: query!(Select), commands: commands!()) {
    if selects.get(entity).is_none() {
        return;
    }
    commands.apply(entity, (), |world, owner, ()| {
        world.insert(owner, HitTarget);
        world.insert(owner, InteractionFeedback);
        world.insert(owner, Focusable);
        ensure_popup_synced(world, owner);
        Ok(())
    });
}

#[crate::event]
fn select_tap(
    node: entity!(),
    _tap: event!(Tap),
    selects: query!(Select),
    commands: commands!(),
) -> bool {
    if selects.get(node).is_none() {
        return false;
    }
    commands.apply(node, (), |world, owner, ()| {
        let Some(sel) = world.get_mut::<Select>(owner) else {
            return Ok(());
        };
        let opening = !sel.open;
        if opening {
            sel.open_menu();
        } else {
            sel.close_menu();
        }
        ensure_popup_synced(world, owner);
        world.invalidate_visual(owner);
        if opening {
            let _ = crate::input::event::emission::submit(world, owner, Opened);
        } else {
            let _ = crate::input::event::emission::submit(world, owner, Closed);
        }
        Ok(())
    });
    true
}

fn handle_select_key_on_owner(world: &mut World, owner: Entity, key: Key) -> bool {
    let mods = key.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }
    let Some(is_open) = world.get::<Select>(owner).map(|s| s.open) else {
        return false;
    };

    let is_up = matches!(key.physical, Some(PhysicalKey::ArrowUp));
    let is_down = matches!(key.physical, Some(PhysicalKey::ArrowDown));
    let is_home = matches!(key.physical, Some(PhysicalKey::Home)) || key.code == KEY_HOME;
    let is_end = matches!(key.physical, Some(PhysicalKey::End)) || key.code == KEY_END;
    let is_enter = key.code == KEY_RETURN
        || matches!(
            key.physical,
            Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter)
        );
    let is_space = key.code == u32::from(b' ') || matches!(key.physical, Some(PhysicalKey::Space));
    let is_escape = key.code == KEY_ESCAPE || matches!(key.physical, Some(PhysicalKey::Escape));

    if !is_open {
        if !(is_enter || is_space || is_down || is_up) {
            return false;
        }
        if key.pressed
            && let Some(sel) = world.get_mut::<Select>(owner)
            && sel.open_menu()
        {
            ensure_popup_synced(world, owner);
            let _ = crate::input::event::emission::submit(world, owner, Opened);
        }
        return true;
    }

    if !(is_up || is_down || is_home || is_end || is_enter || is_space || is_escape) {
        return false;
    }
    if !key.pressed {
        return true;
    }

    if is_escape {
        if let Some(sel) = world.get_mut::<Select>(owner)
            && sel.close_menu()
        {
            ensure_popup_synced(world, owner);
            let _ = crate::input::event::emission::submit(world, owner, Closed);
        }
        return true;
    }

    if is_enter || is_space {
        let result = world
            .get_mut::<Select>(owner)
            .map(Select::confirm_highlighted);
        if let Some((changed, closed)) = result {
            ensure_popup_synced(world, owner);
            if let Some(ev) = changed {
                let _ = crate::input::event::emission::submit(world, owner, ev);
            }
            if closed {
                let _ = crate::input::event::emission::submit(world, owner, Closed);
            }
        }
        return true;
    }

    if let Some(sel) = world.get_mut::<Select>(owner) {
        if is_down {
            sel.move_highlight(1);
        } else if is_up {
            sel.move_highlight(-1);
        } else if is_home {
            sel.highlighted = sel.first_enabled();
            sel.ensure_highlighted_visible();
        } else if is_end {
            sel.highlighted = sel.last_enabled();
            sel.ensure_highlighted_visible();
        }
        if let Some(popup) = world
            .get::<SelectPopupLink>(owner)
            .and_then(|l| l.popup)
            .filter(|&e| world.is_alive(e))
        {
            world.invalidate_visual(popup);
        }
    }
    true
}

#[crate::event]
fn select_key(
    node: entity!(),
    event: event!(Key),
    selects: query!(Select),
    commands: commands!(),
) -> bool {
    let Some(sel) = selects.get(node) else {
        return false;
    };
    let mods = event.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }
    let relevant = match (event.physical, event.code) {
        (
            Some(
                PhysicalKey::ArrowUp
                | PhysicalKey::ArrowDown
                | PhysicalKey::Enter
                | PhysicalKey::NumpadEnter
                | PhysicalKey::Space,
            ),
            _,
        ) => true,
        (_, KEY_RETURN) => true,
        (_, c) if c == u32::from(b' ') => true,
        (Some(PhysicalKey::Escape | PhysicalKey::Home | PhysicalKey::End), _)
        | (_, KEY_ESCAPE | KEY_HOME | KEY_END) => sel.open,
        _ => false,
    };
    if !relevant {
        return false;
    }
    commands.apply(node, *event, |world, owner, key| {
        handle_select_key_on_owner(world, owner, key);
        Ok(())
    });
    true
}

fn row_index_at_local_y(select: &Select, local_y: Fixed, line_height: Fixed) -> Option<usize> {
    let pad_top = if line_height <= Fixed::ONE {
        Fixed::ONE
    } else {
        Fixed::from_int(2)
    };
    let row_h = if line_height <= Fixed::ONE {
        Fixed::ONE
    } else {
        select.item_height.max(line_height + Fixed::from_int(6))
    };
    let rel_y = local_y - pad_top;
    if rel_y < Fixed::ZERO || row_h <= Fixed::ZERO {
        return None;
    }
    let row = (rel_y / row_h).to_int();
    if row < 0 {
        return None;
    }
    let idx = select.scroll_offset + row as usize;
    (idx < select.options.len()).then_some(idx)
}

#[crate::event]
fn select_popup_pointer_move(
    node: entity!(),
    input: event!(PointerMove),
    popups: query!(SelectPopup),
    selects: query!(Select),
    parents: query!(Parent),
    styles: query!(Style),
    fonts: res!(optional FontManager),
    commands: commands!(),
) -> bool {
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    let Some(sel) = selects.get(popup.owner) else {
        return false;
    };
    let lh = super::cell_helpers::resolve_inherited_event_line_height(
        node,
        &|e| parents.get(e).map(|p| p.0),
        &|e| styles.get(e),
        fonts.as_deref(),
    );
    if let Some(idx) = row_index_at_local_y(sel, input.local_y, lh)
        && !sel.options[idx].disabled
        && sel.highlighted != Some(idx)
    {
        commands.apply(popup.owner, (node, idx), |world, owner, (pop, idx)| {
            if let Some(sel) = world.get_mut::<Select>(owner) {
                sel.highlighted = Some(idx);
            }
            world.invalidate_visual(pop);
            Ok(())
        });
    }
    false
}

#[crate::event]
fn select_popup_tap(
    node: entity!(),
    input: event!(Tap),
    popups: query!(SelectPopup, ComputedRect),
    selects: query!(Select),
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
    let Some(sel) = selects.get(owner) else {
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
    let Some(idx) = row_index_at_local_y(sel, local_y, lh) else {
        return true;
    };
    if sel.options[idx].disabled {
        return true;
    }
    commands.apply(owner, idx, |world, owner, idx| {
        let Some(sel) = world.get_mut::<Select>(owner) else {
            return Ok(());
        };
        let changed = sel.select_index(idx);
        let closed = sel.close_menu();
        ensure_popup_synced(world, owner);
        if let Some(ev) = changed {
            let _ = crate::input::event::emission::submit(world, owner, ev);
        }
        if closed {
            let _ = crate::input::event::emission::submit(world, owner, Closed);
        }
        Ok(())
    });
    true
}

#[crate::event]
fn select_popup_wheel(
    node: entity!(),
    input: event!(Wheel),
    popups: query!(SelectPopup),
    commands: commands!(),
) -> bool {
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    let delta = if input.dy < Fixed::ZERO {
        1
    } else if input.dy > Fixed::ZERO {
        -1
    } else {
        0
    };
    if delta == 0 {
        return false;
    }
    commands.apply(popup.owner, (node, delta), |world, owner, (pop, delta)| {
        if let Some(sel) = world.get_mut::<Select>(owner)
            && sel.scroll_by(delta)
        {
            world.invalidate_visual(pop);
        }
        Ok(())
    });
    true
}

#[crate::event]
fn select_popup_key(
    node: entity!(),
    event: event!(Key),
    popups: query!(SelectPopup),
    commands: commands!(),
) -> bool {
    let Some(popup) = popups.get(node).copied() else {
        return false;
    };
    commands.apply(popup.owner, *event, |world, owner, key| {
        handle_select_key_on_owner(world, owner, key);
        Ok(())
    });
    true
}

#[crate::view(
    component = Select,
    name = "Select",
    priority = 60,
    attach = select_attach::callback(),
    input = (select_tap::callback(), select_key::callback())
)]
fn select_render(
    node: entity!(),
    selects: query!(Select),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some(select) = selects.get(node) else {
        return;
    };
    let rect = paint.rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let state = paint.state();
    let radius = if paint.style().border_radius > Fixed::ZERO {
        paint.style().border_radius
    } else {
        Fixed::from_int(4)
    };
    let bg = select.bg_color.resolve_in(&theme, state);
    let border = if select.open {
        theme.resolve_in(ColorToken::Primary, state)
    } else {
        select.border_color.resolve_in(&theme, state)
    };
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: bg,
        radius,
        opa: 255,
    });
    paint.draw(&DrawCommand::Border {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: border,
        width: Fixed::ONE,
        radius,
        opa: 255,
    });
    paint.set_background_handled(true);

    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    let pad_x = Fixed::from_int(8);
    let chevron_w = Fixed::from_int(14);
    let label_clip = Rect::new(
        rect.x + pad_x,
        rect.y,
        (rect.w - pad_x * Fixed::from_int(2) - chevron_w).max(Fixed::ZERO),
        rect.h,
    );

    let (text, text_color) = match select.selected_label() {
        Some(lbl) => (lbl, select.text_color.resolve_in(&theme, state)),
        None => (
            select.placeholder.as_ref(),
            select.placeholder_color.resolve_in(&theme, state),
        ),
    };

    if let Some(lc) = clip.intersect(&label_clip) {
        let lh = super::cell_helpers::paint_line_height(fonts.as_deref(), paint);
        let ty = rect.y + ((rect.h - lh) / Fixed::from_int(2)).max(Fixed::ZERO);
        super::cell_helpers::draw_inline_text(
            paint,
            fonts.as_deref(),
            text,
            Point::new(rect.x + pad_x, ty),
            text_color,
            lc,
            lh <= Fixed::ONE,
        );
    }

    // Draw chevron vector icon (zero alloc static path).
    let icon = if select.open {
        ICON_CHEVRON_UP
    } else {
        ICON_CHEVRON_DOWN
    };
    let chev_color = select.chevron_color.resolve_in(&theme, state);
    let icon_size = Fixed::from_int(12)
        .min(rect.h - Fixed::from_int(4))
        .max(Fixed::ONE);
    let scale = icon_size / Fixed::from_int(IconAsset::VIEWBOX);
    let cx = rect.x + rect.w - pad_x - icon_size / Fixed::from_int(2);
    let cy = rect.y + rect.h / Fixed::from_int(2);
    let half_vb = Fixed::from_int(IconAsset::VIEWBOX / 2);
    let tf = paint
        .transform()
        .compose(&Transform::translate(cx, cy))
        .compose(&Transform::scale(scale, scale))
        .compose(&Transform::translate(-half_vb, -half_vb));
    super::image::draw_vector_transformed(paint, icon.path(), chev_color, tf);
}

#[crate::view(
    component = SelectPopup,
    name = "SelectPopup",
    priority = 65,
    input = (
        select_popup_pointer_move::callback(),
        select_popup_tap::callback(),
        select_popup_wheel::callback(),
        select_popup_key::callback(),
    )
)]
fn select_popup_render(
    node: entity!(),
    popups: query!(SelectPopup),
    selects: query!(Select),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some(popup) = popups.get(node) else {
        return;
    };
    let Some(select) = selects.get(popup.owner) else {
        return;
    };
    let rect = paint.rect();
    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    let state = paint.state();
    let radius = Fixed::from_int(4);
    paint.draw_clipped(
        &DrawCommand::Fill {
            area: rect,
            transform: paint.transform(),
            quad: paint.quad(),
            color: select.popup_bg_color.resolve_in(&theme, state),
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
            color: select.border_color.resolve_in(&theme, state),
            width: Fixed::ONE,
            radius,
            opa: 255,
        },
        clip,
    );
    paint.set_background_handled(true);

    let lh = super::cell_helpers::paint_line_height(fonts.as_deref(), paint);
    let is_tui = lh <= Fixed::ONE;
    let pad_y = if is_tui {
        Fixed::ONE
    } else {
        Fixed::from_int(2)
    };
    let pad_x = if is_tui {
        Fixed::ONE
    } else {
        Fixed::from_int(8)
    };
    let row_h = if is_tui {
        Fixed::ONE
    } else {
        select.item_height.max(lh + Fixed::from_int(6))
    };
    let visible = select.visible_count();
    let start = select.scroll_offset.min(select.options.len());
    let end = (start + visible).min(select.options.len());

    let active_bg = select.active_color.resolve_in(&theme, state);
    let active_fg = select.active_text_color.resolve_in(&theme, state);
    let normal_fg = select.text_color.resolve_in(&theme, state);
    let disabled_fg = select.placeholder_color.resolve_in(&theme, state);
    let selected_tint = theme.resolve_in(ColorToken::SurfaceVariant, state);

    for (vis_idx, opt_idx) in (start..end).enumerate() {
        let opt = &select.options[opt_idx];
        let row_y = rect.y + pad_y + row_h * Fixed::from_int(vis_idx as i32);
        let row_rect = Rect::new(
            rect.x + Fixed::from_int(2),
            row_y,
            (rect.w - Fixed::from_int(4)).max(Fixed::ZERO),
            row_h,
        );
        let is_hl = select.highlighted == Some(opt_idx);
        let is_sel = select.selected == Some(opt_idx);

        if is_hl && !opt.disabled {
            paint.draw_clipped(
                &DrawCommand::Fill {
                    area: row_rect,
                    transform: paint.transform(),
                    quad: paint.quad_for(row_rect),
                    color: active_bg,
                    radius: Fixed::from_int(3),
                    opa: 255,
                },
                clip,
            );
        } else if is_sel {
            paint.draw_clipped(
                &DrawCommand::Fill {
                    area: row_rect,
                    transform: paint.transform(),
                    quad: paint.quad_for(row_rect),
                    color: selected_tint,
                    radius: Fixed::from_int(3),
                    opa: 255,
                },
                clip,
            );
        }

        if let Some(rc) = clip.intersect(&row_rect) {
            let fg = if opt.disabled {
                disabled_fg
            } else if is_hl {
                active_fg
            } else {
                normal_fg
            };
            let ty = row_y + ((row_h - lh) / Fixed::from_int(2)).max(Fixed::ZERO);
            super::cell_helpers::draw_inline_text(
                paint,
                fonts.as_deref(),
                opt.label.as_ref(),
                Point::new(row_rect.x + pad_x, ty),
                fg,
                rc,
                is_tui,
            );
        }
    }
}

fn apply_select_intrinsic(
    world: &World,
    entity: Entity,
    style: &Style,
    _layout: &LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    if node.intrinsic_width().is_some()
        || node.intrinsic_height().is_some()
        || !world.has::<Select>(entity)
    {
        return;
    }
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
    let bw2 = style.border_inset() * Fixed::from_int(2);
    let ih = if lh <= Fixed::ONE {
        Fixed::ONE
    } else {
        (lh + Fixed::from_int(10)).max(Fixed::from_int(28))
    };
    let iw = if lh <= Fixed::ONE {
        Fixed::from_int(16)
    } else {
        Fixed::from_int(140)
    };
    node.set_intrinsic_size(iw + bw2, ih + bw2);
}

fn resolve_select_popup_cursor(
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
    let popup = world.get::<SelectPopup>(entity)?;
    let select = world.get::<Select>(popup.owner)?;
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
    let idx = row_index_at_local_y(select, local_y, lh)?;
    (!select.options[idx].disabled).then_some(crate::surface::CursorIcon::Pointer)
}

pub(crate) use select_popup_render::declaration as popup_view_declaration;
pub(crate) use select_render::declaration as view_declaration;

pub fn view() -> crate::ui::View {
    select_render::view()
        .with_leaf_intrinsic(apply_select_intrinsic, true)
        .with_cursor(|_, _, _, enabled, _| enabled.then_some(crate::surface::CursorIcon::Pointer))
        .with_reconcile(|world, entity| {
            ensure_popup_synced(world, entity);
            false
        })
        .with_retire(retire_select)
}

pub(crate) fn popup_view() -> crate::ui::View {
    select_popup_render::view().with_cursor(resolve_select_popup_cursor)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/select.rs"]
mod tests;

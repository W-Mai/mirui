//! Static mount metadata and construction rules. Component insertion by
//! itself never selects or changes a node's initial style.
use super::{
    Style, Widget, construction::ComponentRequirements, outputs::OutputDependency,
    style::StyleField,
};
use crate::ecs::{Component, Entity, World, bundle::ComponentDeclaration};
use core::any::Any;
use mirui_schema::widget::BUILTIN_WIDGETS;
pub use mirui_schema::widget::{DefaultStyle, WidgetId};

type Require = fn(&mut ComponentRequirements<'_>);
#[derive(Clone, Copy)]
pub struct Mount {
    pub require: Option<Require>,
    pub outputs: &'static [OutputDependency],
}

pub const fn declare(meta: &'static Mount, initial: &'static DefaultStyle) -> ComponentDeclaration {
    // Kept by value inside the macro's promoted static, with no node storage.
    ComponentDeclaration {
        shared: if meta.require.is_none() && meta.outputs.is_empty() {
            None
        } else {
            Some(meta)
        },
        create: if matches!(initial, DefaultStyle::Plain) {
            None
        } else {
            Some(initial)
        },
    }
}
fn mount<C: Component>() -> Option<&'static Mount> {
    C::DECLARATION
        .shared
        .and_then(|v| (v as &dyn Any).downcast_ref())
}
pub fn outputs<C: Component>() -> &'static [OutputDependency] {
    mount::<C>().map_or(&[], |m| m.outputs)
}
pub fn requirements<C: Component>() -> Option<Require> {
    mount::<C>().and_then(|m| m.require)
}
pub(crate) fn initial<C: Component>() -> DefaultStyle {
    C::DECLARATION
        .create
        .and_then(|v| (v as &dyn Any).downcast_ref().copied())
        .unwrap_or(DefaultStyle::Plain)
}

/// Inherent constants win over the blanket fallback at the type definition,
/// including generic route types. Unrelated types can have the same name.
pub struct Selector<C>(core::marker::PhantomData<fn() -> C>);
pub trait Unlisted {
    const BUILTIN: Option<WidgetId> = None;
}
impl<C> Unlisted for Selector<C> {}
// Route widgets also retain the caller's generic parameter.
impl<R: Clone + PartialEq + 'static> Selector<super::widgets::PageView<R>> {
    pub const BUILTIN: Option<WidgetId> = Some(WidgetId::PageView);
}
impl<R: Clone + 'static> Selector<super::widgets::NavigationStack<R>> {
    pub const BUILTIN: Option<WidgetId> = Some(WidgetId::NavigationStack);
}

pub const fn select(id: Option<WidgetId>, custom: Option<DefaultStyle>) -> DefaultStyle {
    match (id, custom) {
        (Some(_), Some(_)) => panic!("a built-in widget already declares its default style"),
        (Some(id), None) => BUILTIN_WIDGETS[id as usize].default_style,
        (None, Some(style)) => style,
        (None, None) => DefaultStyle::Plain,
    }
}

const COUNT: usize = StyleField::aspect_ratio as usize + 1;
const _: () = assert!(COUNT < 64);
const BORDER: u64 = 1 << COUNT;
const BYTES: usize = (COUNT + 1).div_ceil(8);
const _: () = assert!(BYTES == 6);
const _: () = assert!(core::mem::size_of::<Widget>() == 13);
#[derive(Default, Clone, Copy)]
pub(super) struct Fields([u8; BYTES]);
impl Fields {
    pub(super) fn new(bits: u64) -> Self {
        let mut raw = [0; BYTES];
        raw.copy_from_slice(&bits.to_le_bytes()[..BYTES]);
        Self(raw)
    }
    pub(super) fn bits(self) -> u64 {
        let mut raw = [0; 8];
        raw[..BYTES].copy_from_slice(&self.0);
        u64::from_le_bytes(raw)
    }
}

impl Default for Widget {
    fn default() -> Self {
        Self {
            rule: DefaultStyle::Plain,
            direct: Fields::default(),
            inline: Fields::default(),
        }
    }
}
impl Widget {
    pub(crate) fn direct(&self) -> u64 {
        self.direct.bits() & !BORDER
    }
    pub(crate) fn inline(&self) -> u64 {
        self.inline.bits()
    }
    pub(crate) fn claim(&mut self, bits: u64) {
        self.direct = Fields::new(self.direct.bits() | bits);
        self.inline = Fields::new(self.inline() & !bits);
    }
    pub(crate) fn set_inline(&mut self, bits: u64) {
        self.inline = Fields::new(bits & !self.direct());
    }
    pub(crate) fn restore(&self, style: &mut Style, protected: u64) {
        use super::layout::FlexDirection;
        use DefaultStyle::*;
        let mut rule = self.rule;
        if matches!(rule, Column | Stack | Scroll) && protected & StyleField::direction.bit() == 0 {
            style.layout.direction = if rule == Stack {
                FlexDirection::Stack
            } else {
                FlexDirection::Column
            };
        }
        if rule == Scroll {
            if protected & StyleField::clip_children.bit() == 0 {
                style.clip_children = true;
            }
            rule = Expand;
        }
        if rule == Grid && protected & StyleField::align.bit() == 0 {
            style.layout.align = super::layout::AlignItems::Stretch;
        }
        super::style::restore_preset(rule, style, protected);
        if self.direct.bits() & BORDER != 0 && protected & StyleField::border_width.bit() == 0 {
            style.border_width = crate::types::Fixed::ONE;
        }
    }
}

pub fn component_rule<C: Component>(_: core::marker::PhantomData<fn() -> C>) -> DefaultStyle {
    initial::<C>()
}

#[inline]
pub fn initialize(
    world: &mut World,
    entity: Entity,
    rule: DefaultStyle,
    direct: u64,
    inline: u64,
    border: bool,
) {
    let Some(widget) = world.get_mut::<Widget>(entity) else {
        return;
    };
    widget.rule = rule;
    if border {
        widget.direct = Fields::new(widget.direct.bits() | BORDER);
    }
    widget.claim(direct);
    widget.set_inline(widget.inline() | inline);
    let owner = *widget;
    let protected = owner.inline() | owner.direct();
    if rule == DefaultStyle::Button {
        if let Some(size) = world.get::<super::widgets::Button>(entity).map(|b| b.size) {
            let line_height = button_line_height(world, entity);
            if let Some(style) = world.get_mut::<Style>(entity) {
                size.apply_layout_defaults(&mut style.layout, protected, line_height);
            }
        }
    } else if rule != DefaultStyle::Plain
        && let Some(style) = world.get_mut::<Style>(entity)
    {
        owner.restore(style, protected);
    }
}

pub(crate) fn button_line_height(world: &World, entity: Entity) -> crate::types::Fixed {
    let default_style = Style::default();
    let style = world.get::<Style>(entity).unwrap_or(&default_style);
    let typography = crate::ui::Typography::inherited(world, entity, style);
    let Some(font) =
        crate::render::font::resolve_or_default(world, typography.font_stack.primary())
    else {
        return crate::types::Fixed::from_int(16);
    };
    let ppem = font.ppem_for(typography.font_size);
    font.metrics(ppem).line_height
}

pub fn claim_fields(world: &mut World, entity: Entity, bits: u64) {
    if bits != 0
        && let Some(node) = world.get_mut::<Widget>(entity)
    {
        node.claim(bits);
    }
}

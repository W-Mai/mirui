//! Reusable, typed declarations for widget styles.

use crate::ecs::world::ComponentChangeKind;
use crate::ecs::{Entity, World};
use crate::render::font::FontStack;
use crate::types::{Dimension, Fixed};
use crate::ui::Style;

pub(crate) mod typography;
use crate::ui::layout::{AlignItems, FlexDirection, FlexWrap, JustifyContent, Padding, Position};
use crate::ui::theme::ThemedColor;
use crate::ui::widgets::{Button, ParagraphStyle, Text};
pub(crate) use typography::{
    FONT_SIZE, FONT_STACK, TEXT_COLOR, TypographyDeclarations, metrics_changed,
};
pub use typography::{FontSize, Typography};

use crate::anim::{
    AnimSlot, AnimValue, EntityPresence, Presence, PresencePhase, PropertyAnimationPool, Transition,
};
use crate::ui::property::{Property, prop};
use crate::ui::widgets::TransformOrigin;
use alloc::borrow::Cow;

pub(crate) mod transitions;
pub(crate) use transitions::field_transition;
#[doc(hidden)]
pub use transitions::{
    PresenceList, TransitionList, install_field_transition, install_ui_presence,
    install_ui_transitions,
};
use transitions::{
    Presences, Transitions, install_inline_presence, install_inline_transitions, merge_presence,
    merge_transitions,
};

macro_rules! transform_style_fields {
    ($($key:ident: $ty:ty => $prop:ident = $default:expr),+ $(,)?) => {
        /// Optional transform, origin, and offscreen opacity declarations.
        #[mirui::native(opaque(fields))]
        #[doc(hidden)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct TransformStyleFields {
            $(pub $key: Option<$ty>,)+
        }

        #[mirui::native]
        impl TransformStyleFields {
            pub const EMPTY: Self = Self { $($key: None,)+ };
            const MASK: u64 = 0 $(| StyleField::$key.bit())+;

            fn declared(self) -> u64 {
                0 $(| if self.$key.is_some() { StyleField::$key.bit() } else { 0 })+
            }

            fn merge(self, other: Self) -> Self {
                Self { $($key: other.$key.or(self.$key),)+ }
            }

            fn fill_from(&mut self, rule: Self) {
                *self = rule.merge(*self);
            }

            fn reconcile(self, world: &mut World, entity: Entity, explicit: u64, removed: u64, initial: bool) {
                $(if explicit & StyleField::$key.bit() == 0 {
                    let value = if removed & StyleField::$key.bit() != 0 {
                        Some($default)
                    } else {
                        self.$key
                    };
                    if let Some(value) = value {
                        prop::$prop::apply_binding(world, entity, value, initial);
                    }
                })+
            }

            fn property<P: 'static>() -> u64 {
                let property = core::any::TypeId::of::<P>();
                $(if property == core::any::TypeId::of::<prop::$prop>() {
                    return StyleField::$key.bit();
                })+
                0
            }
        }
    };
}

transform_style_fields! {
    translate_x: Fixed => TranslateX = Fixed::ZERO,
    translate_y: Fixed => TranslateY = Fixed::ZERO,
    scale_x: Fixed => ScaleX = Fixed::ONE,
    scale_y: Fixed => ScaleY = Fixed::ONE,
    rotate_deg: Fixed => RotateDeg = Fixed::ZERO,
    origin: TransformOrigin => Origin = TransformOrigin::CENTRE,
    opacity: u8 => Opacity = u8::MAX,
}

pub(crate) mod binding;
pub(crate) use binding::StyleBinding;
pub use binding::{StyleDefaults, apply_style_binding, prepare_style_binding};

pub(crate) mod classes;
pub(crate) use classes::{ClassBinding, StaticClasses, reconcile_classes, set_or_replace_classes};
pub use classes::{
    ClassList, ClassRule, ClassValue, StyleSheet, StyleSheetPlugin, install_classes,
    prepare_class_binding, replace_class_str, replace_classes,
};
pub(crate) use classes::{
    has_class_membership, remove_class_membership, resume_class_reconciliation,
};
pub use mirui_schema::style::StyleFieldMask;

macro_rules! declare_styles {
    (
        common { $( $key:ident: $ty:ty => $($target:ident).+ [$change:expr],)* }
        text { $($text:ident: $text_ty:ty,)* }
        button { $($button:ident: $button_ty:ty,)* }
        properties { $($property:ident => $field:ident,)* }
    ) => {
        /// Common field identifiers shared by style declaration and construction.
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        #[repr(u8)]
        #[derive(Clone, Copy)]
        pub enum StyleField {
            $($key,)+
            $($text,)*
            $($button,)*
            translate_x, translate_y, scale_x, scale_y, rotate_deg, origin, opacity,
        }

        impl StyleField {
            pub(crate) const PLAIN: u64 = 0 $(| Self::$key.bit())+;
            pub(crate) const COMMON: u64 = Self::PLAIN | TransformStyleFields::MASK;

            pub(crate) fn property<P: 'static>() -> u64 {
                let property = core::any::TypeId::of::<P>();
                $(if property == core::any::TypeId::of::<crate::ui::property::prop::$property>() {
                    return Self::$field.bit();
                })*
                TransformStyleFields::property::<P>()
            }
        }

        #[mirui::native(opaque(fields))]
        #[doc(hidden)]
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct StyleFields {
            $(pub $key: Option<$ty>,)+
            pub transform: TransformStyleFields,
        }

        #[mirui::native]
        impl StyleFields {
            pub const EMPTY: Self = Self { $($key: None,)+ transform: TransformStyleFields::EMPTY };

            fn from_style(style: Style) -> Self {
                Self { $($key: Some(style.$($target).+),)+ transform: TransformStyleFields::EMPTY }
            }

            fn merge(mut self, other: Self) -> Self {
                self.transform = self.transform.merge(other.transform);
                $(if other.$key.is_some() {
                    self.$key = other.$key;
                })+
                self
            }

            fn apply(self, style: &mut Style, explicit: u64) -> u64 {
                let mut applied = 0;
                $(if explicit & StyleField::$key.bit() == 0 && let Some(value) = self.$key {
                    style.$($target).+ = value;
                    applied |= StyleField::$key.bit();
                })+
                applied
            }

            fn declared(&self) -> u64 {
                self.transform.declared() $(| if self.$key.is_some() { StyleField::$key.bit() } else { 0 })+
            }

            fn fill_changes_from(&mut self, rule: &Self, current: &Style, claimed: &mut u64, active: bool) {
                self.transform.fill_from(rule.transform);
                *claimed |= rule.transform.declared();
                $(if *claimed & StyleField::$key.bit() == 0 && let Some(value) = &rule.$key {
                    *claimed |= StyleField::$key.bit();
                    if (active && StyleField::ANIMATABLE & StyleField::$key.bit() != 0) || value != &current.$($target).+ {
                        self.$key = Some(value.clone());
                    }
                })+
            }

            fn restore(&mut self, fields: u64, defaults: Style) {
                $(if fields & StyleField::$key.bit() != 0 {
                    self.$key = Some(defaults.$($target).+);
                })+
            }

            fn change(&self, style: &Style, explicit: u64) -> Option<ComponentChangeKind> {
                let mut change = None;
                $(if explicit & StyleField::$key.bit() == 0
                    && self.$key.as_ref().is_some_and(|value| value != &style.$($target).+)
                {
                    change = Some(change.map_or($change, |current: ComponentChangeKind| current.merge($change)));
                })+
                change
            }
        }

        #[mirui::native(opaque(fields))]
        #[doc(hidden)]
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct ButtonStyleFields {
            $(pub $button: Option<$button_ty>,)*
        }

        #[mirui::native]
        impl ButtonStyleFields {
            pub const EMPTY: Self = Self { $($button: None,)* };

            fn apply(self, button: &mut Button, explicit: u64) {
                $(if explicit & StyleField::$button.bit() == 0 && let Some(value) = self.$button {
                    button.$button = value;
                })*
            }

            fn declared(&self) -> u64 {
                0 $(| if self.$button.is_some() { StyleField::$button.bit() } else { 0 })*
            }

            fn fill_from(&mut self, rule: &Self) {
                $(if self.$button.is_none() { self.$button = rule.$button; })*
            }

            fn merge(mut self, other: Self) -> Self {
                $(if other.$button.is_some() {
                    self.$button = other.$button;
                })*
                self
            }

            fn update(mut self, world: &mut World, entity: Entity, explicit: u64, previous: u64, initial: bool) -> u64 {
                let declared = self.declared() & !explicit;
                let removed = previous & !declared & !explicit;
                let defaults = Button::default();
                $(if removed & StyleField::$button.bit() != 0 { self.$button = Some(defaults.$button); })*
                if explicit & StyleField::normal_color.bit() == 0 && let Some(color) = self.normal_color.take() {
                    PropertyAnimationPool::reconcile_slot(
                        world, entity, AnimSlot::ButtonNormalColor, AnimValue::Color(Some(color)), initial,
                    );
                }
                let changed = world.get::<Button>(entity).is_some_and(|button| {
                    false $(|| (explicit & StyleField::$button.bit() == 0
                        && self.$button.as_ref().is_some_and(|value| value != &button.$button)))*
                });
                if changed && let Some(button) = world.get_mut::<Button>(entity) {
                    self.apply(button, explicit);
                    world.invalidate_visual(entity);
                }
                declared
            }
        }
    };
}

mirui_macros::__style_fields!();

macro_rules! animatable_style_fields {
    ($($field:ident => $slot:ident: $value:ident),+ $(,)?) => {
        impl StyleField {
            const ANIMATABLE: u64 = 0 $(| Self::$field.bit())+;
        }

        impl StyleFields {
            fn reconcile_animated(&mut self, world: &mut World, entity: Entity, explicit: u64, initial: bool) {
                $(if explicit & StyleField::$field.bit() == 0 && let Some(value) = self.$field.take() {
                    PropertyAnimationPool::reconcile_slot(
                        world, entity, AnimSlot::$slot, AnimValue::$value(value), initial,
                    );
                })+
            }
        }
    };
}

animatable_style_fields! {
    bg_color => BgColor: Color,
    border_color => BorderColor: Color,
    border_width => BorderWidth: Fixed,
    border_radius => BorderRadius: Fixed,
    text_color => TextColor: Color,
    font_size => FontSize: FontSize,
    width => Width: Dimension,
    height => Height: Dimension,
    min_width => MinWidth: Dimension,
    max_width => MaxWidth: Dimension,
    min_height => MinHeight: Dimension,
    max_height => MaxHeight: Dimension,
    left => Left: Dimension,
    top => Top: Dimension,
    row_gap => RowGap: Dimension,
    column_gap => ColumnGap: Dimension,
}

impl StyleField {
    pub const fn bit(self) -> u64 {
        1 << self as u8
    }
}

#[derive(Clone, Copy)]
pub(super) struct ExplicitButtonLayout(pub(super) u64);

impl crate::ecs::Component for ExplicitButtonLayout {}

#[doc(hidden)]
#[mirui::native(path = "ui::style", no_panic = "World::insert skips a dead entity")]
pub fn mark_button_layout(world: &mut World, entity: Entity, fields: u64) {
    let layout = fields
        & (StyleField::padding.bit()
            | StyleField::min_height.bit()
            | StyleField::justify.bit()
            | StyleField::align.bit());
    if layout != 0 {
        world.insert(entity, ExplicitButtonLayout(layout));
    }
}

/// An independently reusable set of declared style fields.
///
/// Use [`crate::style!`] to construct a preset. The default type parameter
/// allows the preset to be used on any widget.
#[mirui::native(opaque)]
pub struct StylePreset<W: StyleTarget = ()> {
    common: StyleFields,
    specific: W::Fields,
    transitions: Transitions,
    presence: Presences,
}

#[mirui::native(name = "Clone_for_StylePreset")]
impl<W: StyleTarget> Clone for StylePreset<W> {
    fn clone(&self) -> Self {
        Self {
            common: self.common.clone(),
            specific: self.specific.clone(),
            transitions: self.transitions.clone(),
            presence: self.presence.clone(),
        }
    }
}

/// Equal when every declared field, transition and presence pose is equal.
#[mirui::native(name = "PartialEq_for_StylePreset")]
impl<W: StyleTarget<Fields: PartialEq>> PartialEq for StylePreset<W> {
    fn eq(&self, other: &Self) -> bool {
        self.common == other.common
            && self.specific == other.specific
            && self.transitions == other.transitions
            && self.presence == other.presence
    }
}

impl<W: StyleTarget<Fields: core::fmt::Debug>> core::fmt::Debug for StylePreset<W> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("StylePreset")
            .field("common", &self.common)
            .field("specific", &self.specific)
            .field("transitions", &self.transitions)
            .field("presence", &self.presence)
            .finish()
    }
}

#[mirui::native(name = "Default_for_StylePreset")]
impl<W: StyleTarget<Fields: Default>> Default for StylePreset<W> {
    fn default() -> Self {
        Self {
            common: StyleFields::EMPTY,
            specific: W::Fields::default(),
            transitions: Cow::Borrowed(&[]),
            presence: Cow::Borrowed(&[]),
        }
    }
}

#[doc(hidden)]
pub trait StyleTarget {
    type Fields: Clone;
}

impl StyleTarget for () {
    type Fields = ();
}

impl StyleTarget for Text {
    type Fields = Option<ParagraphStyle>;
}

impl StyleTarget for Button {
    type Fields = ButtonStyleFields;
}

#[mirui::native]
impl StylePreset {
    /// Fill both width and height (`width: Dimension::FULL, height: Dimension::FULL`).
    pub const FILL: Self = Self::from_common(StyleFields {
        width: Some(Dimension::FULL),
        height: Some(Dimension::FULL),
        ..StyleFields::EMPTY
    });

    /// Fill parent width (`width: Dimension::FULL`).
    pub const FILL_W: Self = Self::from_common(StyleFields {
        width: Some(Dimension::FULL),
        ..StyleFields::EMPTY
    });

    /// Fill parent height (`height: Dimension::FULL`).
    pub const FILL_H: Self = Self::from_common(StyleFields {
        height: Some(Dimension::FULL),
        ..StyleFields::EMPTY
    });

    /// Grow into remaining main-axis space while allowing shrinking to zero (`grow: 1, min_width: 0, min_height: 0`).
    pub const EXPAND: Self = Self::from_common(StyleFields {
        grow: Some(Fixed::ONE),
        min_width: Some(Dimension::ZERO),
        min_height: Some(Dimension::ZERO),
        ..StyleFields::EMPTY
    });

    /// Absolute full-bleed overlay (`position: Absolute, left: 0, top: 0, width: FULL, height: FULL`).
    pub const OVERLAY: Self = Self::from_common(StyleFields {
        position: Some(Position::Absolute),
        left: Some(Dimension::ZERO),
        top: Some(Dimension::ZERO),
        width: Some(Dimension::FULL),
        height: Some(Dimension::FULL),
        ..StyleFields::EMPTY
    });

    /// Center children along both axes (`align: Center, justify: Center`).
    pub const CENTER: Self = Self::from_common(StyleFields {
        align: Some(AlignItems::Center),
        justify: Some(JustifyContent::Center),
        ..StyleFields::EMPTY
    });

    /// Prevent shrinking along the flex main axis (`shrink: 0`).
    pub const FIXED: Self = Self::from_common(StyleFields {
        shrink: Some(Fixed::ZERO),
        ..StyleFields::EMPTY
    });

    #[doc(hidden)]
    pub const fn from_common(common: StyleFields) -> Self {
        Self::from_common_parts(common, &[], &[])
    }

    #[doc(hidden)]
    #[native(skip)]
    pub const fn from_common_parts(
        common: StyleFields,
        transitions: &'static [(AnimSlot, Transition)],
        presence: &'static [(PresencePhase, Presence)],
    ) -> Self {
        Self {
            common,
            specific: (),
            transitions: Cow::Borrowed(transitions),
            presence: Cow::Borrowed(presence),
        }
    }
}

/// Combines two compatible [`StylePreset`] values. Fields on `Rhs` override `Self`.
pub trait StyleMerge<Rhs> {
    type Output;

    fn merge_preset(self, other: Rhs) -> Self::Output;
}

#[mirui::native(name = "StyleMerge_any_for_StylePreset")]
impl<W: StyleTarget> StyleMerge<StylePreset<W>> for StylePreset {
    type Output = StylePreset<W>;

    fn merge_preset(self, other: StylePreset<W>) -> StylePreset<W> {
        StylePreset {
            common: self.common.merge(other.common),
            transitions: merge_transitions(self.transitions, other.transitions),
            presence: merge_presence(self.presence, other.presence),
            specific: other.specific,
        }
    }
}

#[mirui::native(name = "StyleMerge_common_for_TextStylePreset")]
impl StyleMerge<StylePreset> for StylePreset<Text> {
    type Output = StylePreset<Text>;

    fn merge_preset(self, other: StylePreset) -> StylePreset<Text> {
        StylePreset {
            common: self.common.merge(other.common),
            transitions: merge_transitions(self.transitions, other.transitions),
            presence: merge_presence(self.presence, other.presence),
            specific: self.specific,
        }
    }
}

#[mirui::native(name = "StyleMerge_text_for_TextStylePreset")]
impl StyleMerge<StylePreset<Text>> for StylePreset<Text> {
    type Output = StylePreset<Text>;

    fn merge_preset(self, other: StylePreset<Text>) -> StylePreset<Text> {
        StylePreset {
            common: self.common.merge(other.common),
            transitions: merge_transitions(self.transitions, other.transitions),
            presence: merge_presence(self.presence, other.presence),
            specific: other.specific.or(self.specific),
        }
    }
}

#[mirui::native(name = "StyleMerge_common_for_ButtonStylePreset")]
impl StyleMerge<StylePreset> for StylePreset<Button> {
    type Output = StylePreset<Button>;

    fn merge_preset(self, other: StylePreset) -> StylePreset<Button> {
        StylePreset {
            common: self.common.merge(other.common),
            transitions: merge_transitions(self.transitions, other.transitions),
            presence: merge_presence(self.presence, other.presence),
            specific: self.specific,
        }
    }
}

#[mirui::native(name = "StyleMerge_button_for_ButtonStylePreset")]
impl StyleMerge<StylePreset<Button>> for StylePreset<Button> {
    type Output = StylePreset<Button>;

    fn merge_preset(self, other: StylePreset<Button>) -> StylePreset<Button> {
        StylePreset {
            common: self.common.merge(other.common),
            transitions: merge_transitions(self.transitions, other.transitions),
            presence: merge_presence(self.presence, other.presence),
            specific: self.specific.merge(other.specific),
        }
    }
}

#[mirui::native(name = "StylePreset_presence")]
impl<W: StyleTarget> StylePreset<W> {
    /// Set the pose used when a widget enters.
    pub fn with_enter(mut self, presence: Presence) -> Self {
        EntityPresence::upsert(&mut self.presence, PresencePhase::Enter, presence);
        self
    }

    /// Set the pose used when a widget exits.
    pub fn with_exit(mut self, presence: Presence) -> Self {
        EntityPresence::upsert(&mut self.presence, PresencePhase::Exit, presence);
        self
    }

    /// Set one transition on a reusable preset.
    #[native(
        no_panic = "binary_search_by_key returns an index within the list (Ok) or at most its length (Err)"
    )]
    pub fn with_transition(mut self, slot: AnimSlot, transition: Transition) -> Self {
        let transitions = self.transitions.to_mut();
        match transitions.binary_search_by_key(&slot, |&(id, _)| id) {
            Ok(index) => transitions[index].1 = transition,
            Err(index) => transitions.insert(index, (slot, transition)),
        }
        self
    }

    /// Overlay `other` on top of `self`. Fields set on `other` win; unset fields are preserved from `self`.
    #[native(skip)]
    pub fn with<R>(self, other: R) -> <Self as StyleMerge<R>>::Output
    where
        Self: StyleMerge<R>,
    {
        self.merge_preset(other)
    }
}

#[mirui::native(name = "StylePreset_text")]
impl StylePreset<Text> {
    #[doc(hidden)]
    pub const fn from_text(common: StyleFields, paragraph: ParagraphStyle) -> Self {
        Self::from_text_parts(common, paragraph, &[], &[])
    }

    #[doc(hidden)]
    #[native(skip)]
    pub const fn from_text_parts(
        common: StyleFields,
        paragraph: ParagraphStyle,
        transitions: &'static [(AnimSlot, Transition)],
        presence: &'static [(PresencePhase, Presence)],
    ) -> Self {
        Self {
            common,
            specific: Some(paragraph),
            transitions: Cow::Borrowed(transitions),
            presence: Cow::Borrowed(presence),
        }
    }
}

#[mirui::native(name = "StylePreset_button")]
impl StylePreset<Button> {
    #[doc(hidden)]
    pub const fn from_button(common: StyleFields, button: ButtonStyleFields) -> Self {
        Self::from_button_parts(common, button, &[], &[])
    }

    #[doc(hidden)]
    #[native(skip)]
    pub const fn from_button_parts(
        common: StyleFields,
        button: ButtonStyleFields,
        transitions: &'static [(AnimSlot, Transition)],
        presence: &'static [(PresencePhase, Presence)],
    ) -> Self {
        Self {
            common,
            specific: button,
            transitions: Cow::Borrowed(transitions),
            presence: Cow::Borrowed(presence),
        }
    }
}

/// A style accepted by a widget's builder.
#[doc(hidden)]
pub trait StyleInput<W> {
    const HAS_WIDGET_FIELDS: bool = false;
    const COMPLETE: bool = false;

    fn apply_widget(&mut self, _widget: &mut W, _explicit: u64) -> u64 {
        0
    }
    fn apply_style(self, style: &mut Style, explicit: u64) -> u64;
    fn declared(&self) -> u64;
    fn fields(self) -> StyleFields;
    fn collect_transitions(&self, _transitions: &mut TransitionList) {}

    fn collect_presence(&self, _presence: &mut PresenceList) {}
    fn transform_fields(&self) -> TransformStyleFields {
        TransformStyleFields::EMPTY
    }
    fn update_widget(
        &mut self,
        _world: &mut World,
        _entity: Entity,
        _explicit: u64,
        _previous: u64,
        _initial: bool,
    ) -> u64 {
        0
    }
}

impl<W> StyleInput<W> for StylePreset {
    fn apply_style(self, style: &mut Style, explicit: u64) -> u64 {
        self.common.apply(style, explicit)
    }

    fn fields(self) -> StyleFields {
        self.common
    }

    fn collect_transitions(&self, transitions: &mut TransitionList) {
        transitions.add(&self.transitions);
    }

    fn collect_presence(&self, presence: &mut PresenceList) {
        presence.add(&self.presence);
    }

    fn transform_fields(&self) -> TransformStyleFields {
        self.common.transform
    }

    fn declared(&self) -> u64 {
        self.common.declared()
    }
}

impl<W> StyleInput<W> for Style {
    const COMPLETE: bool = true;

    fn apply_style(self, style: &mut Style, explicit: u64) -> u64 {
        if explicit == 0 {
            *style = self;
            0
        } else {
            StyleFields::from_style(self).apply(style, explicit)
        }
    }

    fn fields(self) -> StyleFields {
        StyleFields::from_style(self)
    }

    fn declared(&self) -> u64 {
        StyleField::PLAIN
    }
}

impl StyleInput<Text> for StylePreset<Text> {
    const HAS_WIDGET_FIELDS: bool = true;

    fn apply_widget(&mut self, text: &mut Text, explicit: u64) -> u64 {
        if explicit & StyleField::paragraph.bit() == 0
            && let Some(paragraph) = self.specific.take()
        {
            text.set_paragraph(paragraph);
            return StyleField::paragraph.bit();
        }
        0
    }

    fn apply_style(self, style: &mut Style, explicit: u64) -> u64 {
        self.common.apply(style, explicit)
    }

    fn fields(self) -> StyleFields {
        self.common
    }

    fn collect_transitions(&self, transitions: &mut TransitionList) {
        transitions.add(&self.transitions);
    }

    fn collect_presence(&self, presence: &mut PresenceList) {
        presence.add(&self.presence);
    }

    fn transform_fields(&self) -> TransformStyleFields {
        self.common.transform
    }

    fn declared(&self) -> u64 {
        self.common.declared()
            | self
                .specific
                .as_ref()
                .map_or(0, |_| StyleField::paragraph.bit())
    }

    fn update_widget(
        &mut self,
        world: &mut World,
        entity: Entity,
        explicit: u64,
        previous: u64,
        _initial: bool,
    ) -> u64 {
        update_paragraph(self.specific.take(), world, entity, explicit, previous)
    }
}

impl StyleInput<Button> for StylePreset<Button> {
    const HAS_WIDGET_FIELDS: bool = true;

    fn apply_widget(&mut self, button: &mut Button, explicit: u64) -> u64 {
        let declared = self.specific.declared() & !explicit;
        self.specific.apply(button, explicit);
        declared
    }

    fn apply_style(self, style: &mut Style, explicit: u64) -> u64 {
        self.common.apply(style, explicit)
    }

    fn fields(self) -> StyleFields {
        self.common
    }

    fn collect_transitions(&self, transitions: &mut TransitionList) {
        transitions.add(&self.transitions);
    }

    fn collect_presence(&self, presence: &mut PresenceList) {
        presence.add(&self.presence);
    }

    fn transform_fields(&self) -> TransformStyleFields {
        self.common.transform
    }

    fn declared(&self) -> u64 {
        self.common.declared() | self.specific.declared()
    }

    fn update_widget(
        &mut self,
        world: &mut World,
        entity: Entity,
        explicit: u64,
        previous: u64,
        initial: bool,
    ) -> u64 {
        self.specific
            .update(world, entity, explicit, previous, initial)
    }
}

impl<W, A: StyleInput<W>, B: StyleInput<W>> StyleInput<W> for (A, B) {
    const HAS_WIDGET_FIELDS: bool = A::HAS_WIDGET_FIELDS || B::HAS_WIDGET_FIELDS;
    const COMPLETE: bool = A::COMPLETE || B::COMPLETE;

    fn apply_widget(&mut self, widget: &mut W, explicit: u64) -> u64 {
        let second_declared = self.1.declared();
        let second = self.1.apply_widget(widget, explicit);
        let first = self.0.apply_widget(widget, explicit | second_declared);
        first | second
    }

    fn apply_style(self, style: &mut Style, explicit: u64) -> u64 {
        let second_declared = self.1.declared();
        let second = self.1.apply_style(style, explicit);
        let first = self.0.apply_style(style, explicit | second_declared);
        first | second
    }

    fn declared(&self) -> u64 {
        self.0.declared() | self.1.declared()
    }

    fn collect_transitions(&self, transitions: &mut TransitionList) {
        self.1.collect_transitions(transitions);
        self.0.collect_transitions(transitions);
    }

    fn collect_presence(&self, presence: &mut PresenceList) {
        self.1.collect_presence(presence);
        self.0.collect_presence(presence);
    }

    fn transform_fields(&self) -> TransformStyleFields {
        self.0.transform_fields().merge(self.1.transform_fields())
    }

    fn fields(self) -> StyleFields {
        self.0.fields().merge(self.1.fields())
    }

    fn update_widget(
        &mut self,
        world: &mut World,
        entity: Entity,
        explicit: u64,
        previous: u64,
        initial: bool,
    ) -> u64 {
        let first_declared = self.0.declared();
        let second_declared = self.1.declared();
        let second =
            self.1
                .update_widget(world, entity, explicit, previous & !first_declared, initial);
        let first = self.0.update_widget(
            world,
            entity,
            explicit | second_declared,
            previous & !second_declared,
            initial,
        );
        first | second
    }
}

impl<W, A: StyleInput<W>, B: StyleInput<W>, C: StyleInput<W>> StyleInput<W> for (A, B, C) {
    const HAS_WIDGET_FIELDS: bool =
        A::HAS_WIDGET_FIELDS || B::HAS_WIDGET_FIELDS || C::HAS_WIDGET_FIELDS;
    const COMPLETE: bool = A::COMPLETE || B::COMPLETE || C::COMPLETE;

    fn apply_widget(&mut self, widget: &mut W, explicit: u64) -> u64 {
        let d2 = self.2.declared();
        let d1 = self.1.declared();
        let r2 = self.2.apply_widget(widget, explicit);
        let r1 = self.1.apply_widget(widget, explicit | d2);
        let r0 = self.0.apply_widget(widget, explicit | d2 | d1);
        r0 | r1 | r2
    }

    fn apply_style(self, style: &mut Style, explicit: u64) -> u64 {
        let d2 = self.2.declared();
        let d1 = self.1.declared();
        let r2 = self.2.apply_style(style, explicit);
        let r1 = self.1.apply_style(style, explicit | d2);
        let r0 = self.0.apply_style(style, explicit | d2 | d1);
        r0 | r1 | r2
    }

    fn declared(&self) -> u64 {
        self.0.declared() | self.1.declared() | self.2.declared()
    }

    fn collect_transitions(&self, transitions: &mut TransitionList) {
        self.2.collect_transitions(transitions);
        self.1.collect_transitions(transitions);
        self.0.collect_transitions(transitions);
    }

    fn collect_presence(&self, presence: &mut PresenceList) {
        self.2.collect_presence(presence);
        self.1.collect_presence(presence);
        self.0.collect_presence(presence);
    }

    fn transform_fields(&self) -> TransformStyleFields {
        self.0
            .transform_fields()
            .merge(self.1.transform_fields())
            .merge(self.2.transform_fields())
    }

    fn fields(self) -> StyleFields {
        self.0
            .fields()
            .merge(self.1.fields())
            .merge(self.2.fields())
    }

    fn update_widget(
        &mut self,
        world: &mut World,
        entity: Entity,
        explicit: u64,
        previous: u64,
        initial: bool,
    ) -> u64 {
        let d0 = self.0.declared();
        let d1 = self.1.declared();
        let d2 = self.2.declared();
        let r2 = self
            .2
            .update_widget(world, entity, explicit, previous & !(d0 | d1), initial);
        let r1 = self
            .1
            .update_widget(world, entity, explicit | d2, previous & !(d0 | d2), initial);
        let r0 = self.0.update_widget(
            world,
            entity,
            explicit | d2 | d1,
            previous & !(d1 | d2),
            initial,
        );
        r0 | r1 | r2
    }
}

impl<W, A: StyleInput<W>, B: StyleInput<W>, C: StyleInput<W>, D: StyleInput<W>> StyleInput<W>
    for (A, B, C, D)
{
    const HAS_WIDGET_FIELDS: bool = A::HAS_WIDGET_FIELDS
        || B::HAS_WIDGET_FIELDS
        || C::HAS_WIDGET_FIELDS
        || D::HAS_WIDGET_FIELDS;
    const COMPLETE: bool = A::COMPLETE || B::COMPLETE || C::COMPLETE || D::COMPLETE;

    fn apply_widget(&mut self, widget: &mut W, explicit: u64) -> u64 {
        let d3 = self.3.declared();
        let d2 = self.2.declared();
        let d1 = self.1.declared();
        let r3 = self.3.apply_widget(widget, explicit);
        let r2 = self.2.apply_widget(widget, explicit | d3);
        let r1 = self.1.apply_widget(widget, explicit | d3 | d2);
        let r0 = self.0.apply_widget(widget, explicit | d3 | d2 | d1);
        r0 | r1 | r2 | r3
    }

    fn apply_style(self, style: &mut Style, explicit: u64) -> u64 {
        let d3 = self.3.declared();
        let d2 = self.2.declared();
        let d1 = self.1.declared();
        let r3 = self.3.apply_style(style, explicit);
        let r2 = self.2.apply_style(style, explicit | d3);
        let r1 = self.1.apply_style(style, explicit | d3 | d2);
        let r0 = self.0.apply_style(style, explicit | d3 | d2 | d1);
        r0 | r1 | r2 | r3
    }

    fn declared(&self) -> u64 {
        self.0.declared() | self.1.declared() | self.2.declared() | self.3.declared()
    }

    fn collect_transitions(&self, transitions: &mut TransitionList) {
        self.3.collect_transitions(transitions);
        self.2.collect_transitions(transitions);
        self.1.collect_transitions(transitions);
        self.0.collect_transitions(transitions);
    }

    fn collect_presence(&self, presence: &mut PresenceList) {
        self.3.collect_presence(presence);
        self.2.collect_presence(presence);
        self.1.collect_presence(presence);
        self.0.collect_presence(presence);
    }

    fn transform_fields(&self) -> TransformStyleFields {
        self.0
            .transform_fields()
            .merge(self.1.transform_fields())
            .merge(self.2.transform_fields())
            .merge(self.3.transform_fields())
    }

    fn fields(self) -> StyleFields {
        self.0
            .fields()
            .merge(self.1.fields())
            .merge(self.2.fields())
            .merge(self.3.fields())
    }

    fn update_widget(
        &mut self,
        world: &mut World,
        entity: Entity,
        explicit: u64,
        previous: u64,
        initial: bool,
    ) -> u64 {
        let d0 = self.0.declared();
        let d1 = self.1.declared();
        let d2 = self.2.declared();
        let d3 = self.3.declared();
        let r3 = self
            .3
            .update_widget(world, entity, explicit, previous & !(d0 | d1 | d2), initial);
        let r2 = self.2.update_widget(
            world,
            entity,
            explicit | d3,
            previous & !(d0 | d1 | d3),
            initial,
        );
        let r1 = self.1.update_widget(
            world,
            entity,
            explicit | d3 | d2,
            previous & !(d0 | d2 | d3),
            initial,
        );
        let r0 = self.0.update_widget(
            world,
            entity,
            explicit | d3 | d2 | d1,
            previous & !(d1 | d2 | d3),
            initial,
        );
        r0 | r1 | r2 | r3
    }
}

impl<W, S: StyleInput<W>, const N: usize> StyleInput<W> for [S; N] {
    const HAS_WIDGET_FIELDS: bool = S::HAS_WIDGET_FIELDS;
    const COMPLETE: bool = S::COMPLETE;

    fn apply_widget(&mut self, widget: &mut W, explicit: u64) -> u64 {
        let mut claimed = explicit;
        let mut applied = 0;
        for item in self.iter_mut().rev() {
            let declared = item.declared();
            applied |= item.apply_widget(widget, claimed);
            claimed |= declared;
        }
        applied
    }

    fn apply_style(self, style: &mut Style, explicit: u64) -> u64 {
        let mut claimed = explicit;
        let mut applied = 0;
        for item in self.into_iter().rev() {
            let declared = item.declared();
            applied |= item.apply_style(style, claimed);
            claimed |= declared;
        }
        applied
    }

    fn declared(&self) -> u64 {
        let mut mask = 0;
        for item in self {
            mask |= item.declared();
        }
        mask
    }

    fn collect_transitions(&self, transitions: &mut TransitionList) {
        for item in self.iter().rev() {
            item.collect_transitions(transitions);
        }
    }

    fn collect_presence(&self, presence: &mut PresenceList) {
        for item in self.iter().rev() {
            item.collect_presence(presence);
        }
    }

    fn transform_fields(&self) -> TransformStyleFields {
        self.iter()
            .fold(TransformStyleFields::EMPTY, |fields, item| {
                fields.merge(item.transform_fields())
            })
    }

    fn fields(self) -> StyleFields {
        let mut merged = StyleFields::EMPTY;
        for item in self {
            merged = merged.merge(item.fields());
        }
        merged
    }

    fn update_widget(
        &mut self,
        world: &mut World,
        entity: Entity,
        explicit: u64,
        previous: u64,
        initial: bool,
    ) -> u64 {
        let total_declared = self.declared();
        let mut claimed = explicit;
        let mut applied = 0;
        let mut handled_removals = 0;
        for item in self.iter_mut().rev() {
            let declared = item.declared();
            let removed_for_item = previous & !total_declared & !handled_removals;
            applied |=
                item.update_widget(world, entity, claimed, removed_for_item | declared, initial);
            handled_removals |= removed_for_item;
            claimed |= declared;
        }
        applied
    }
}

fn update_paragraph(
    value: Option<ParagraphStyle>,
    world: &mut World,
    entity: Entity,
    explicit: u64,
    previous: u64,
) -> u64 {
    let bit = StyleField::paragraph.bit();
    if explicit & bit != 0 {
        return 0;
    }
    let declared = value.as_ref().map_or(0, |_| bit);
    let value = value.or_else(|| {
        (previous & bit != 0).then(|| {
            if world.has::<Button>(entity) {
                ParagraphStyle::label()
            } else {
                ParagraphStyle::default()
            }
        })
    });
    if let Some(value) = value
        && world
            .get::<Text>(entity)
            .is_some_and(|text| text.paragraph() != &value)
    {
        crate::ui::property::apply_to_world::<crate::ui::property::prop::Paragraph>(
            world, entity, value,
        );
    }
    declared
}

/// The layout defaults of a greedy-viewport component (what
/// [`apply_component_layout_defaults`] applies when
/// `C::DEFAULT_GREEDY_VIEWPORT` holds) for the fields not in `explicit`.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn apply_greedy_viewport_defaults(world: &mut World, entity: Entity, explicit: u64) {
    let explicit = StyleFieldMask::from_raw(explicit);
    let Some(style) = world.get_mut::<Style>(entity) else {
        return;
    };
    if !explicit.intersects(StyleFieldMask::from_raw(StyleField::grow.bit())) {
        style.layout.grow = Fixed::ONE;
    }
    if !explicit.intersects(StyleFieldMask::from_raw(StyleField::min_width.bit())) {
        style.layout.min_width = Dimension::ZERO;
    }
    if !explicit.intersects(StyleFieldMask::from_raw(StyleField::min_height.bit())) {
        style.layout.min_height = Dimension::ZERO;
    }
}

#[doc(hidden)]
#[inline(always)]
pub fn apply_component_layout_defaults<C: crate::ecs::Component>(
    _kind: core::marker::PhantomData<fn() -> C>,
    world: &mut World,
    entity: Entity,
    explicit: u64,
) {
    if C::DEFAULT_GREEDY_VIEWPORT {
        apply_greedy_viewport_defaults(world, entity, explicit);
    }
}

/// [`apply_preset`] with a common preset; the widget type does not matter,
/// as a common preset has no widget fields.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn apply_preset_common(
    world: &mut World,
    entity: Entity,
    preset: StylePreset,
    explicit: u64,
) -> u64 {
    apply_preset::<(), _>(world, entity, preset, explicit)
}

/// [`apply_preset`] with a text preset on a `Text` widget.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn apply_preset_text(
    world: &mut World,
    entity: Entity,
    preset: StylePreset<Text>,
    explicit: u64,
) -> u64 {
    apply_preset::<Text, _>(world, entity, preset, explicit)
}

/// [`apply_preset`] with a button preset on a `Button` widget.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn apply_preset_button(
    world: &mut World,
    entity: Entity,
    preset: StylePreset<Button>,
    explicit: u64,
) -> u64 {
    apply_preset::<Button, _>(world, entity, preset, explicit)
}

/// [`apply_style_binding`] with a common preset, for a reactive `style:`
/// binding of typed code.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn apply_style_binding_common(
    world: &mut World,
    entity: Entity,
    preset: StylePreset,
    explicit: u64,
    defaults: StyleDefaults,
    applied: u64,
    initial: bool,
) -> u64 {
    apply_style_binding::<(), _>(world, entity, preset, explicit, defaults, applied, initial)
}

/// [`apply_style_binding`] with a text preset on a `Text` widget.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn apply_style_binding_text(
    world: &mut World,
    entity: Entity,
    preset: StylePreset<Text>,
    explicit: u64,
    defaults: StyleDefaults,
    applied: u64,
    initial: bool,
) -> u64 {
    apply_style_binding::<Text, _>(world, entity, preset, explicit, defaults, applied, initial)
}

/// [`apply_style_binding`] with a button preset on a `Button` widget.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn apply_style_binding_button(
    world: &mut World,
    entity: Entity,
    preset: StylePreset<Button>,
    explicit: u64,
    defaults: StyleDefaults,
    applied: u64,
    initial: bool,
) -> u64 {
    apply_style_binding::<Button, _>(world, entity, preset, explicit, defaults, applied, initial)
}

#[doc(hidden)]
pub fn apply_preset<W: 'static, S: StyleInput<W>>(
    world: &mut World,
    entity: Entity,
    mut preset: S,
    explicit: u64,
) -> u64 {
    let mut authored = explicit;
    if S::COMPLETE {
        authored |= StyleField::PLAIN;
    }
    if S::HAS_WIDGET_FIELDS
        && let Some(widget) = world.get_mut::<W>(entity)
    {
        authored |= preset.apply_widget(widget, explicit);
    }
    let transform = preset.transform_fields();
    let mut transitions = TransitionList::default();
    preset.collect_transitions(&mut transitions);
    install_inline_transitions(world, entity, transitions);
    let mut presence = PresenceList::default();
    preset.collect_presence(&mut presence);
    install_inline_presence(world, entity, presence);
    transform.reconcile(world, entity, explicit, 0, true);
    authored |= transform.declared() & !explicit;
    let Some(style) = world.get_mut::<Style>(entity) else {
        return authored;
    };
    authored | preset.apply_style(style, explicit)
}

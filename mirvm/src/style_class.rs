use alloc::{borrow::Cow, vec::Vec};

use mirui::anim::{AnimSlot, PresencePhase};
use mirui::ecs::{Entity, World};
use mirui::types::{Dimension, Fixed};
use mirui::ui::FontSize;
use mirui::ui::Style;
use mirui::ui::layout::{AlignItems, FlexDirection, FlexWrap, JustifyContent, Padding, Position};
use mirui::ui::property::schema_dispatch::{decode_font_family, decode_paragraph_style};
use mirui::ui::style::{ButtonStyleFields, ClassRule, StyleFields};
use mirui::ui::widgets::Button;
use mirui_schema::anim::AnimTransitionSpec;
use mirui_schema::prop::PropId;
use mirui_schema::style::StyleFieldId;

use crate::format::{BlueprintOp, ModuleView};
use crate::val::ValTag;
use crate::{Val, VmError};

pub(crate) fn decode(view: ModuleView<'_>, index: u16) -> Result<(&str, ClassRule), VmError> {
    let mut ops = view.blueprint_stream(index).ok_or(VmError::TypeMismatch)?;
    let Some(Ok(BlueprintOp::StyleClass { name_idx })) = ops.next() else {
        return Err(VmError::TypeMismatch);
    };
    let name = view.get_str(name_idx).ok_or(VmError::TypeMismatch)?;
    let constant = |index| view.get_const(index).ok_or(VmError::TypeMismatch);
    let mut common = StyleFields::EMPTY;
    let mut button = ButtonStyleFields::EMPTY;
    let mut paragraph = None;
    let mut transitions = Vec::new();
    let mut presence = Vec::new();

    for op in ops {
        match op.map_err(|_| VmError::TypeMismatch)? {
            BlueprintOp::End => {
                let button = (button != ButtonStyleFields::EMPTY).then_some(button);
                let rule = ClassRule::from_compiled_style(
                    common,
                    button,
                    paragraph,
                    Cow::Owned(transitions),
                    Cow::Owned(presence),
                );
                return Ok((name, rule));
            }
            BlueprintOp::SetConstProp { prop_id, const_idx } => {
                let prop = PropId::from_u16(prop_id).ok_or(VmError::TypeMismatch)?;
                let val = constant(const_idx)?;
                let color = || val.as_themed_color_with(|idx| view.get_str(idx));
                let string = || {
                    if val.tag_enum() != Some(ValTag::ConstStr) {
                        return Err(VmError::TypeMismatch);
                    }
                    view.get_str(val.flags).ok_or(VmError::TypeMismatch)
                };
                match prop {
                    PropId::BackgroundColor => common.bg_color = Some(optional(val, color)?),
                    PropId::BorderColor => common.border_color = Some(optional(val, color)?),
                    PropId::TextColor => common.text_color = Some(optional(val, color)?),
                    PropId::BorderWidth => common.border_width = Some(val.as_fixed()?),
                    PropId::BorderRadius => common.border_radius = Some(val.as_fixed()?),
                    PropId::FontSize => {
                        common.font_size = Some(FontSize::pixels(
                            val.as_u32()?.min(u32::from(u16::MAX)) as u16,
                        ));
                    }
                    PropId::FontFamily => {
                        common.font_stack = Some(Some(decode_font_family(string()?)));
                    }
                    PropId::Paragraph => {
                        paragraph = Some(
                            decode_paragraph_style(string()?).map_err(|_| VmError::TypeMismatch)?,
                        );
                    }
                    PropId::Direction => {
                        common.direction = Some(variant(
                            val,
                            &[
                                FlexDirection::Row,
                                FlexDirection::Column,
                                FlexDirection::Stack,
                            ],
                        )?)
                    }
                    PropId::AlignItems => {
                        common.align = Some(variant(
                            val,
                            &[
                                AlignItems::FlexStart,
                                AlignItems::FlexEnd,
                                AlignItems::Center,
                                AlignItems::Stretch,
                            ],
                        )?)
                    }
                    PropId::JustifyContent => {
                        common.justify = Some(variant(
                            val,
                            &[
                                JustifyContent::FlexStart,
                                JustifyContent::FlexEnd,
                                JustifyContent::Center,
                                JustifyContent::SpaceBetween,
                                JustifyContent::SpaceAround,
                                JustifyContent::SpaceEvenly,
                            ],
                        )?)
                    }
                    PropId::Width => common.width = Some(val.as_dimension()?),
                    PropId::MinWidth => common.min_width = Some(val.as_dimension()?),
                    PropId::MaxWidth => common.max_width = Some(val.as_dimension()?),
                    PropId::Height => common.height = Some(val.as_dimension()?),
                    PropId::MinHeight => common.min_height = Some(val.as_dimension()?),
                    PropId::MaxHeight => common.max_height = Some(val.as_dimension()?),
                    PropId::Left => common.left = Some(val.as_dimension()?),
                    PropId::Top => common.top = Some(val.as_dimension()?),
                    PropId::RowGap => common.row_gap = Some(val.as_dimension()?),
                    PropId::ColumnGap => common.column_gap = Some(val.as_dimension()?),
                    PropId::ButtonNormalColor => button.normal_color = Some(color()?),
                    PropId::ButtonPressedColor => button.pressed_color = Some(color()?),
                    PropId::TranslateX => common.transform.translate_x = Some(val.as_fixed()?),
                    PropId::TranslateY => common.transform.translate_y = Some(val.as_fixed()?),
                    PropId::ScaleX => common.transform.scale_x = Some(val.as_fixed()?),
                    PropId::ScaleY => common.transform.scale_y = Some(val.as_fixed()?),
                    PropId::RotateDeg => common.transform.rotate_deg = Some(val.as_fixed()?),
                    PropId::Opacity => {
                        common.transform.opacity = Some(val.as_u32()?.min(255) as u8)
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            BlueprintOp::SetClassField { field, const_idx } => {
                let val = constant(const_idx)?;
                match field {
                    StyleFieldId::PressedTextColor => {
                        button.pressed_text_color = Some(optional(val, || {
                            val.as_themed_color_with(|idx| view.get_str(idx))
                        })?);
                    }
                    StyleFieldId::ClipChildren => common.clip_children = Some(val.as_bool()?),
                    StyleFieldId::Wrap => {
                        common.wrap = Some(variant(val, &[FlexWrap::NoWrap, FlexWrap::Wrap])?)
                    }
                    StyleFieldId::Position => {
                        common.position = Some(variant(val, &[Position::Flex, Position::Absolute])?)
                    }
                    StyleFieldId::Shrink => common.shrink = Some(val.as_fixed()?),
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            BlueprintOp::SetPaddingPx { all_px } => {
                common.padding = Some(Padding::px(i32::from(all_px)))
            }
            BlueprintOp::SetPaddingHvPx { h_px, v_px } => {
                common.padding = Some(Padding::hv_px(i32::from(h_px), i32::from(v_px)));
            }
            BlueprintOp::SetGapPx { gap_px } => {
                let gap = Dimension::px(i32::from(gap_px));
                common.row_gap = Some(gap);
                common.column_gap = Some(gap);
            }
            BlueprintOp::SetGrow { fixed_raw } => common.grow = Some(Fixed::from_bits(fixed_raw)),
            BlueprintOp::SetAnimSlot {
                slot,
                kind_or_ease,
                duration_ms,
                param_raw,
            } => {
                let slot = AnimSlot::from_u8(slot).ok_or(VmError::TypeMismatch)?;
                let spec = AnimTransitionSpec {
                    kind_or_ease,
                    duration_ms,
                    param_raw,
                    pad: 0,
                };
                transitions.push((slot, spec.try_into().map_err(|_| VmError::TypeMismatch)?));
            }
            BlueprintOp::SetPresence {
                spec,
                is_exit,
                is_ui_layer: false,
            } => {
                let phase = if is_exit {
                    PresencePhase::Exit
                } else {
                    PresencePhase::Enter
                };
                presence.push((phase, spec.try_into().map_err(|_| VmError::TypeMismatch)?));
            }
            _ => return Err(VmError::TypeMismatch),
        }
    }
    Err(VmError::TypeMismatch)
}

/// Set a field that has no property opcode on a mounted widget.
pub(crate) fn apply_widget_field(
    world: &mut World,
    entity: Entity,
    field: StyleFieldId,
    val: Val,
    view: ModuleView<'_>,
) -> Result<(), VmError> {
    if field == StyleFieldId::PressedTextColor {
        let color = optional(val, || val.as_themed_color_with(|idx| view.get_str(idx)))?;
        world
            .get_mut::<Button>(entity)
            .ok_or(VmError::TypeMismatch)?
            .pressed_text_color = color;
        return Ok(());
    }
    let style = world
        .get_mut::<Style>(entity)
        .ok_or(VmError::InvalidEntity)?;
    match field {
        StyleFieldId::ClipChildren => style.clip_children = val.as_bool()?,
        StyleFieldId::Wrap => {
            style.layout.wrap = variant(val, &[FlexWrap::NoWrap, FlexWrap::Wrap])?
        }
        StyleFieldId::Position => {
            style.layout.position = variant(val, &[Position::Flex, Position::Absolute])?
        }
        StyleFieldId::Shrink => style.layout.shrink = val.as_fixed()?,
        _ => return Err(VmError::TypeMismatch),
    }
    Ok(())
}

fn optional<T>(
    val: Val,
    decode: impl FnOnce() -> Result<T, VmError>,
) -> Result<Option<T>, VmError> {
    (!val.is_none()).then(decode).transpose()
}

fn variant<T: Copy>(val: Val, variants: &[T]) -> Result<T, VmError> {
    variants
        .get(val.as_u32()? as usize)
        .copied()
        .ok_or(VmError::TypeMismatch)
}

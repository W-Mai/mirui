use super::*;

#[test]
fn ecs_abi_changes_with_field_order_and_resource_additions() {
    const BASE: ecs::BuiltinCompDesc =
        ecs::BUILTIN_ECS_COMPS[ecs::BuiltinCompId::TransformOrigin as usize];
    const REORDERED: ecs::BuiltinCompDesc = ecs::BuiltinCompDesc {
        fields: &[BASE.fields[1], BASE.fields[0]],
        ..BASE
    };
    let resources = ecs::BUILTIN_ECS_RESOURCES;
    let hash = hash_ecs(FNV_OFFSET_BASIS, &[BASE], resources);
    assert_ne!(hash, hash_ecs(FNV_OFFSET_BASIS, &[REORDERED], resources));
    assert_ne!(
        hash_ecs(FNV_OFFSET_BASIS, &[BASE], &resources[..resources.len() - 1]),
        hash
    );
}

#[test]
fn fingerprint_is_nonzero_and_deterministic() {
    let first = schema_abi_fingerprint();
    let second = schema_abi_fingerprint();
    assert_ne!(first, 0);
    assert_eq!(first, second);
}

#[test]
fn enchant_abi_changes_with_wire_layout_and_scheduling() {
    let base = enchant::BUILTIN_ENCHANTS[enchant::EnchantId::OffscreenRender as usize];
    let fingerprint = hash_enchants(FNV_OFFSET_BASIS, &[base]);
    for modified in [
        enchant::EnchantDesc {
            id: base.id + 1,
            ..base
        },
        enchant::EnchantDesc {
            name: "Other",
            ..base
        },
        enchant::EnchantDesc {
            run_before_props: false,
            ..base
        },
        enchant::EnchantDesc {
            supports_id_ref: true,
            ..base
        },
        enchant::EnchantDesc { args: &[], ..base },
    ] {
        assert_ne!(fingerprint, hash_enchants(FNV_OFFSET_BASIS, &[modified]));
    }
    assert_ne!(
        hash_enchants(
            FNV_OFFSET_BASIS,
            &[enchant::EnchantDesc {
                args: &[
                    enchant::EnchantArgDesc {
                        name: "scale",
                        kind: prop::PropValueKind::Transform3D,
                        optional: false
                    },
                    enchant::EnchantArgDesc {
                        name: "opacity",
                        kind: prop::PropValueKind::U8,
                        optional: false
                    }
                ],
                ..base
            }]
        ),
        fingerprint
    );
}

#[test]
fn component_style_fields_have_a_widget_property() {
    for widget in widget::BUILTIN_WIDGETS {
        for field in widget.component_style_fields {
            assert!(
                prop::widget_prop(widget.name, field).is_some(),
                "`{}` declares the style field `{field}` without a property",
                widget.name
            );
        }
    }
}

#[test]
fn style_field_ids_fit_in_mask_and_are_unique() {
    let mut seen = style::StyleFieldMask::EMPTY;
    for field in style::STYLE_FIELDS {
        assert!((field.id as u8) < 64);
        let bit = field.id.bit();
        assert!(
            !seen.intersects(bit),
            "duplicate StyleFieldId for {}",
            field.key
        );
        seen = seen.union(bit);
    }
    assert_eq!(style::STYLE_FIELDS.len(), style::StyleFieldId::COUNT);
}

#[test]
fn widget_prop_event_tables_have_unique_ids() {
    assert_eq!(widget::BUILTIN_WIDGETS.len(), widget::WidgetId::COUNT);
    assert_eq!(event::BUILTIN_EVENTS.len(), event::EventId::COUNT);
    assert_eq!(anim::ANIM_SLOTS.len(), anim::AnimSlot::COUNT);
    for (idx, &(slot, _, _)) in anim::ANIM_SLOTS.iter().enumerate() {
        assert_eq!(slot as usize, idx);
    }
    for (idx, widget) in widget::BUILTIN_WIDGETS.iter().enumerate() {
        assert_eq!(widget.id as usize, idx);
        assert_eq!(widget::widget_by_name(widget.name).unwrap().id, widget.id);
        assert_eq!(widget::widget_by_id(widget.id).unwrap().name, widget.name);
        for other in &widget::BUILTIN_WIDGETS[idx + 1..] {
            assert_ne!(widget.id, other.id);
            assert_ne!(widget.name, other.name);
        }
    }
    assert_eq!(prop::BUILTIN_PROPS.len(), prop::PropId::COUNT);
    for (idx, prop) in prop::BUILTIN_PROPS.iter().enumerate() {
        assert_eq!(
            prop.id as usize, idx,
            "PropId::{} must stay dense in 0..PropId::COUNT for direct dispatch indexing",
            prop.rust_name
        );
        assert_eq!(prop::prop_by_id(prop.id).unwrap().rust_name, prop.rust_name);
        for other in &prop::BUILTIN_PROPS[idx + 1..] {
            assert_ne!(prop.id, other.id);
            assert_ne!(prop.rust_name, other.rust_name);
        }
    }
    for (idx, event) in event::BUILTIN_EVENTS.iter().enumerate() {
        assert_eq!(event.id as usize, idx);
        assert_eq!(event::event_by_id(event.id).unwrap().name, event.name);
        for other in &event::BUILTIN_EVENTS[idx + 1..] {
            assert_ne!(event.id, other.id);
            assert_ne!(event.name, other.name);
        }
    }
}

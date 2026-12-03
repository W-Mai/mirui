//! Composable default widget and event registrations for mirui's built-in catalog.
//!
//! Registered through the same [`ModuleRegistry::register_widget`] and
//! [`ModuleRegistry::register_event_binder`] APIs used by external plugins, keeping
//! [`crate::runtime::VmRuntime`] free of hardcoded widget or event match tables.
//! Embedded builds with tight flash budgets can start from [`crate::runtime::VmRuntime::empty`]
//! and register only the subset of widgets and events they actually use.

use alloc::string::String;

use mirui::__macro_support::{
    AppContext, NodeContext, install_app_event_tracked, install_entity_event,
};
use mirui::anim::Transition;
use mirui::ecs::{Entity, World};
use mirui::input::event::InputBlocked;
use mirui::input::event::contract::Event;
use mirui::input::event::focus::{FocusChanged, Focusable, PointerFocus};
use mirui::input::event::gesture::{
    DragCancel, DragEnd, DragMove, DragStart, LongPress, Pinch, Rotate, Tap,
};
use mirui::input::event::hover::HoverChanged;
use mirui::input::event::lifecycle::{Quit, Resumed, Started, Suspended};
use mirui::input::event::press::{PressCancelled, Pressed, Released};
use mirui::input::event::scroll::{
    ScrollAxis, ScrollChanged, ScrollConfig, ScrollEndReason, ScrollEnded, ScrollOffset,
    ScrollStarted, TouchAction,
};
use mirui::types::{Fixed, Point};
use mirui::ui::property::{Property, prop::Visible};
use mirui::ui::widgets::background_blur::BackgroundBlur;
use mirui::ui::widgets::drop_shadow::{DropGlow, DropShadow};
use mirui::ui::widgets::follow_bounds::FollowBounds;
use mirui::ui::widgets::mirror::MirrorOf;
use mirui::ui::widgets::navigation::NavigationStack;
use mirui::ui::widgets::page_view::PageView;
use mirui::ui::widgets::temporal_mix::TemporalMix;
use mirui::ui::widgets::text_editing::TextEditing;
use mirui::ui::widgets::{
    Button, Checkbox, Icon, Image, LazyList, ParagraphStyle, Placeholder, ProgressBar, Slider,
    Switch, TabContent, Text, TextInput, TransformOrigin, WidgetTransform, WidgetTransform3D,
};
use mirui::ui::{
    HitTarget, IgnoreHitTest, InteractionFeedback, LayoutContainer, OffscreenRender,
    RespectSafeArea, UserState,
};

use mirui_schema::enchant::EnchantId;
use mirui_schema::event::EventId;
use mirui_schema::widget::{WidgetId, widget_by_id};

use crate::error::VmError;
use crate::exec::ExecContext;
use crate::format::ModuleView;
use crate::linker::{EventBindTarget, ModuleRegistry, spawn_widget_entity};
use crate::runtime::{VmRuntime, install_pending_effects, record_app_listener};
use crate::val::{ScratchBuf, Val};

/// Register mirui’s built-in widgets, events, and enchants.
pub fn register_defaults(registry: &mut ModuleRegistry) {
    register_default_widgets(registry);
    register_default_events(registry);
    register_default_enchants(registry);
}

/// Register component appliers for mirui's built-in enchant schema.
pub fn register_default_enchants(registry: &mut ModuleRegistry) {
    registry.register_enchant(
        EnchantId::IgnoreHitTest as u16,
        |world, entity, _, _, _, _| {
            world.insert(entity, IgnoreHitTest);
            Ok(())
        },
    );
    registry.register_enchant(EnchantId::HitTarget as u16, |world, entity, _, _, _, _| {
        world.insert(entity, HitTarget);
        Ok(())
    });
    registry.register_enchant(
        EnchantId::RespectSafeArea as u16,
        |world, entity, _, _, _, _| {
            world.insert(entity, RespectSafeArea);
            Ok(())
        },
    );
    registry.register_enchant(EnchantId::Focusable as u16, |world, entity, _, _, _, _| {
        world.insert(entity, Focusable);
        Ok(())
    });
    registry.register_enchant(
        EnchantId::PointerFocus as u16,
        |world, entity, args, _, _, _| {
            world.insert(
                entity,
                decode_variant(args[0], &[PointerFocus::Automatic, PointerFocus::Preserve])?,
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::UserState as u16,
        |world, entity, args, _, _, _| {
            world.insert(
                entity,
                decode_variant(args[0], &[UserState::Disabled, UserState::Errored])?,
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::TouchAction as u16,
        |world, entity, args, _, _, _| {
            world.insert(
                entity,
                decode_variant(
                    args[0],
                    &[
                        TouchAction::Auto,
                        TouchAction::None,
                        TouchAction::PanX,
                        TouchAction::PanY,
                    ],
                )?,
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::OffscreenRender as u16,
        |world, entity, args, _, _, _| {
            let scale = args[0].as_fixed()?;
            if scale <= Fixed::ZERO {
                return Err(VmError::TypeMismatch);
            }
            world.insert(
                entity,
                OffscreenRender::with_scale(scale).with_opacity(byte(args[1])?),
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::TransformOrigin as u16,
        |world, entity, args, _, _, _| {
            world.insert(
                entity,
                TransformOrigin::new(args[0].as_fixed()?, args[1].as_fixed()?),
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::Text as u16,
        |world, entity, args, view, _, scratch| {
            let text = String::from(args[0].as_transient_str(view, scratch)?);
            world.insert(
                entity,
                if args[1].as_bool()? {
                    Text::label(text)
                } else {
                    Text::new(text)
                },
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::Placeholder as u16,
        |world, entity, args, view, _, scratch| {
            world.insert(
                entity,
                Placeholder::new(String::from(args[0].as_transient_str(view, scratch)?)),
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::DropShadow as u16,
        |world, entity, args, view, _, scratch| {
            let Some(source) = enchant_entity(world, args[0], view, scratch)? else {
                return Ok(());
            };
            world.insert(
                entity,
                DropShadow {
                    source,
                    blur_radius: args[1].as_fixed()?,
                    offset: (args[2].as_fixed()?, args[3].as_fixed()?),
                    color: args[4].as_themed_color_with(|idx| view.get_str(idx))?,
                    opacity: byte(args[5])?,
                },
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::BackgroundBlur as u16,
        |world, entity, args, _, _, _| {
            world.insert(
                entity,
                BackgroundBlur {
                    radius: args[0].as_fixed()?,
                    spread: args[1].as_fixed()?,
                },
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::FollowBounds as u16,
        |world, entity, args, view, _, scratch| {
            let Some(target) = enchant_entity(world, args[0], view, scratch)? else {
                return Ok(());
            };
            world.insert(
                entity,
                FollowBounds {
                    target,
                    content: args[1].as_bool()?,
                    outset: args[2].as_fixed()?,
                    offset: Point::new(args[3].as_fixed()?, args[4].as_fixed()?),
                    transition: transition(args[5])?,
                },
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::MirrorOf as u16,
        |world, entity, args, view, _, scratch| {
            let Some(source) = enchant_entity(world, args[0], view, scratch)? else {
                return Ok(());
            };
            world.insert(entity, MirrorOf::new(source).with_fade(byte(args[1])?));
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::TemporalMix as u16,
        |world, entity, args, view, _, scratch| {
            let Some(source) = enchant_entity(world, args[0], view, scratch)? else {
                return Ok(());
            };
            world.insert(entity, TemporalMix::new(source).with_mix(byte(args[1])?));
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::LayoutContainer as u16,
        |world, entity, _, _, _, _| {
            world.insert(entity, LayoutContainer);
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::DropGlow as u16,
        |world, entity, args, view, _, scratch| {
            let Some(source) = enchant_entity(world, args[0], view, scratch)? else {
                return Ok(());
            };
            world.insert(
                entity,
                DropGlow {
                    source,
                    blur_radius: args[1].as_fixed()?,
                    color: args[2].as_themed_color_with(|idx| view.get_str(idx))?,
                    opacity: byte(args[3])?,
                },
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::InteractionFeedback as u16,
        |world, entity, _, _, _, _| {
            world.insert(entity, InteractionFeedback);
            Ok(())
        },
    );
    registry.register_enchant(EnchantId::Hidden as u16, |world, entity, _, _, _, _| {
        Visible::apply(world, entity, false);
        Ok(())
    });
    registry.register_enchant(
        EnchantId::InputBlocked as u16,
        |world, entity, _, _, _, _| {
            world.insert(entity, InputBlocked);
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::TabContent as u16,
        |world, entity, args, view, _, scratch| {
            let Some(tab_bar) = enchant_entity(world, args[0], view, scratch)? else {
                return Ok(());
            };
            world.insert(
                entity,
                TabContent {
                    tab_bar,
                    index: byte(args[1])?,
                },
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::ScrollConfig as u16,
        |world, entity, args, _, _, _| {
            world.insert(
                entity,
                ScrollConfig {
                    direction: decode_variant(
                        args[0],
                        &[
                            ScrollAxis::Vertical,
                            ScrollAxis::Horizontal,
                            ScrollAxis::Both,
                        ],
                    )?,
                    elastic: args[1].as_bool()?,
                    content_height: args[2].as_fixed()?,
                    content_width: args[3].as_fixed()?,
                    transition: transition(args[4])?,
                },
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::ScrollOffset as u16,
        |world, entity, args, _, _, _| {
            world.insert(
                entity,
                ScrollOffset {
                    x: args[0].as_fixed()?,
                    y: args[1].as_fixed()?,
                },
            );
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::WidgetTransform as u16,
        |world, entity, args, view, arena, _| {
            world.insert(entity, WidgetTransform(args[0].as_transform(view, arena)?));
            Ok(())
        },
    );
    registry.register_enchant(
        EnchantId::WidgetTransform3D as u16,
        |world, entity, args, view, arena, _| {
            world.insert(
                entity,
                WidgetTransform3D(args[0].as_transform_3d(view, arena)?),
            );
            Ok(())
        },
    );
}

fn byte(val: Val) -> Result<u8, VmError> {
    u8::try_from(val.as_u32()?).map_err(|_| VmError::TypeMismatch)
}

fn decode_variant<T: Copy>(val: Val, variants: &[T]) -> Result<T, VmError> {
    let index = val.enum_discriminant().or_else(|_| val.as_u32())?;
    variants
        .get(index as usize)
        .copied()
        .ok_or(VmError::TypeMismatch)
}

fn transition(val: Val) -> Result<Option<Transition>, VmError> {
    if val.is_none() {
        Ok(None)
    } else {
        val.as_transition().map(Some)
    }
}

fn enchant_entity(
    world: &World,
    val: Val,
    view: ModuleView<'_>,
    scratch: &ScratchBuf,
) -> Result<Option<Entity>, VmError> {
    if let Some(entity) = val.as_entity() {
        return Ok(Some(entity));
    }
    let id = val.as_transient_str(view, scratch)?;
    let target = world
        .find_by_id(id)
        .filter(|&entity| world.is_alive(entity));
    if target.is_none() {
        mirui::warn!("unresolved enchant entity ID {}", id);
    }
    Ok(target)
}

/// Register mirui's standard widget spawners via [`ModuleRegistry::register_widget`].
pub fn register_default_widgets(registry: &mut ModuleRegistry) {
    registry.register_widget(WidgetId::View as u16, spawn_view);
    registry.register_widget(WidgetId::Row as u16, spawn_row);
    registry.register_widget(WidgetId::Column as u16, spawn_column);
    registry.register_widget(WidgetId::Stack as u16, spawn_stack);
    registry.register_widget(WidgetId::Scroll as u16, spawn_scroll);
    registry.register_widget(WidgetId::Spacer as u16, spawn_spacer);
    registry.register_widget(WidgetId::Text as u16, spawn_text);
    registry.register_widget(WidgetId::Button as u16, spawn_button);
    registry.register_widget(WidgetId::Switch as u16, spawn_switch);
    registry.register_widget(WidgetId::Checkbox as u16, spawn_checkbox);
    registry.register_widget(WidgetId::Slider as u16, spawn_slider);
    registry.register_widget(WidgetId::ProgressBar as u16, spawn_progress_bar);
    registry.register_widget(WidgetId::TextInput as u16, spawn_text_input);
    registry.register_widget(WidgetId::LazyList as u16, spawn_lazy_list);
    registry.register_widget(WidgetId::Image as u16, spawn_image);
    registry.register_widget(WidgetId::Icon as u16, spawn_icon);
    registry.register_widget(WidgetId::PageView as u16, spawn_page_view);
    registry.register_widget(WidgetId::NavigationStack as u16, spawn_navigation_stack);
    registry.register_widget(WidgetId::MirrorOf as u16, spawn_mirror_of);
}

/// Register mirui's standard event binders via [`ModuleRegistry::register_event_binder`].
pub fn register_default_events(registry: &mut ModuleRegistry) {
    registry.register_event_binder(EventId::Tap as u16, bind_tap);
    registry.register_event_binder(EventId::DoubleTap as u16, bind_double_tap);
    registry.register_event_binder(EventId::LongPress as u16, bind_long_press);
    registry.register_event_binder(EventId::Pinch as u16, bind_pinch);
    registry.register_event_binder(EventId::Rotate as u16, bind_rotate);
    registry.register_event_binder(EventId::DragStart as u16, bind_drag_start);
    registry.register_event_binder(EventId::DragMove as u16, bind_drag_move);
    registry.register_event_binder(EventId::DragEnd as u16, bind_drag_end);
    registry.register_event_binder(EventId::DragCancel as u16, bind_drag_cancel);
    registry.register_event_binder(EventId::Pressed as u16, bind_pressed);
    registry.register_event_binder(EventId::Released as u16, bind_released);
    registry.register_event_binder(EventId::PressCancelled as u16, bind_press_cancelled);
    registry.register_event_binder(EventId::HoverChanged as u16, bind_hover_changed);
    registry.register_event_binder(EventId::FocusChanged as u16, bind_focus_changed);
    registry.register_event_binder(EventId::ValueChanged as u16, bind_value_changed);
    registry.register_event_binder(EventId::Toggled as u16, bind_toggled);
    registry.register_event_binder(EventId::Submitted as u16, bind_submitted);
    registry.register_event_binder(EventId::TextChanged as u16, bind_text_changed);
    registry.register_event_binder(EventId::CreateCell as u16, bind_create_cell);
    registry.register_event_binder(EventId::CreatePage as u16, bind_create_page);
    registry.register_event_binder(EventId::ScrollStarted as u16, bind_scroll_started);
    registry.register_event_binder(EventId::ScrollChanged as u16, bind_scroll_changed);
    registry.register_event_binder(EventId::ScrollEnded as u16, bind_scroll_ended);
    registry.register_event_binder(EventId::Started as u16, bind_app_started);
    registry.register_event_binder(EventId::Resumed as u16, bind_app_resumed);
    registry.register_event_binder(EventId::Suspended as u16, bind_app_suspended);
    registry.register_event_binder(EventId::Quitting as u16, bind_app_quitting);
}

fn spawn_with_schema(
    world: &mut World,
    parent: Entity,
    wid: WidgetId,
    init: impl FnOnce(&mut World, Entity),
) -> Result<Entity, VmError> {
    let desc = widget_by_id(wid).ok_or(VmError::UnsupportedWidget {
        widget_id: wid as u16,
    })?;
    Ok(spawn_widget_entity(
        world,
        parent,
        desc.default_direction,
        desc.greedy_viewport,
        desc.clips_children,
        init,
    ))
}

fn spawn_view(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::View, |_, _| {})
}

fn spawn_row(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Row, |_, _| {})
}

fn spawn_column(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Column, |_, _| {})
}

fn spawn_stack(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Stack, |_, _| {})
}

fn spawn_scroll(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Scroll, |world, e| {
        world.insert(e, ScrollConfig::default());
        world.insert(e, ScrollOffset::default());
    })
}

fn spawn_spacer(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Spacer, |world, e| {
        world.insert(e, IgnoreHitTest);
    })
}

fn spawn_text(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Text, |world, e| {
        world.insert(e, Text::new(""));
    })
}

fn spawn_button(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Button, |world, e| {
        world.insert(e, HitTarget);
        world.insert(e, Button::default());
        // Pre-seed label paragraph style so text binding stays widget-agnostic.
        world.insert(e, Text::new("").with_paragraph(ParagraphStyle::label()));
    })
}

fn spawn_switch(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Switch, |world, e| {
        world.insert(e, HitTarget);
        world.insert(e, Switch::default());
    })
}

fn spawn_checkbox(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Checkbox, |world, e| {
        world.insert(e, HitTarget);
        world.insert(e, Checkbox::default());
    })
}

fn spawn_slider(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Slider, |world, e| {
        world.insert(e, HitTarget);
        world.insert(e, Slider::default());
    })
}

fn spawn_progress_bar(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::ProgressBar, |world, e| {
        world.insert(e, ProgressBar::default());
    })
}

fn spawn_text_input(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::TextInput, |world, e| {
        world.insert(e, HitTarget);
        world.insert(e, TextInput::new());
        world.insert(e, TextEditing::default());
    })
}

fn spawn_lazy_list(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::LazyList, |world, e| {
        world.insert(e, ScrollConfig::default());
        world.insert(e, ScrollOffset::default());
        world.insert(e, LazyList::default());
    })
}

fn spawn_image(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Image, |world, e| {
        world.insert(e, Image::default());
    })
}

fn spawn_icon(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Icon, |world, e| {
        world.insert(e, Icon::default());
    })
}

fn spawn_page_view(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::PageView, |world, e| {
        world.insert(e, PageView::<u32>::default());
    })
}

fn spawn_navigation_stack(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::NavigationStack, |world, e| {
        world.insert(e, NavigationStack::<u32>::default());
    })
}

fn spawn_mirror_of(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::MirrorOf, |world, e| {
        world.insert(
            e,
            MirrorOf::new(Entity {
                id: 0,
                generation: 0,
            }),
        );
    })
}

fn mark_interactive(world: &mut World, entity: Entity) {
    world.remove::<IgnoreHitTest>(entity);
    world.insert(entity, HitTarget);
}

fn invoke_event_fn(
    world: &mut World,
    target_entity: Entity,
    bind: EventBindTarget,
    event_fields: [Val; 4],
) {
    let _ = world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
        let ctx = ExecContext {
            layout_values: [Fixed::ZERO; 4],
            event_fields,
            compose_args: bind.compose_args,
            self_entity: Some(target_entity),
            default_model_slot: bind.default_model_slot,
        };
        let _ = rt.call_inner(world, bind.module_id, bind.fn_id, &[], ctx);
    });
    install_pending_effects(world);
}

fn bind_tap(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb =
        Tap::EVENT.__bind_world::<NodeContext, _>("mirvm::Tap", move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::UNIT,
                    Val::UNIT,
                ],
            );
        });
    install_entity_event(world, entity, Tap::EVENT, cb);
    Ok(())
}

fn bind_long_press(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = LongPress::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::LongPress",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::UNIT,
                    Val::UNIT,
                ],
            );
        },
    );
    install_entity_event(world, entity, LongPress::EVENT, cb);
    Ok(())
}

fn bind_pressed(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = Pressed::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::Pressed",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::UNIT,
                    Val::UNIT,
                ],
            );
        },
    );
    install_entity_event(world, entity, Pressed::EVENT, cb);
    Ok(())
}

fn bind_released(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = Released::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::Released",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::UNIT,
                    Val::UNIT,
                ],
            );
        },
    );
    install_entity_event(world, entity, Released::EVENT, cb);
    Ok(())
}

fn bind_press_cancelled(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = PressCancelled::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::PressCancelled",
        move |world, _event, target| {
            invoke_event_fn(world, target, bind, [Val::UNIT; 4]);
        },
    );
    install_entity_event(world, entity, PressCancelled::EVENT, cb);
    Ok(())
}

fn bind_hover_changed(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = HoverChanged::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::HoverChanged",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [Val::bool(event.hovered), Val::UNIT, Val::UNIT, Val::UNIT],
            );
        },
    );
    install_entity_event(world, entity, HoverChanged::EVENT, cb);
    Ok(())
}

fn bind_focus_changed(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = FocusChanged::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::FocusChanged",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [Val::bool(event.focused), Val::UNIT, Val::UNIT, Val::UNIT],
            );
        },
    );
    install_entity_event(world, entity, FocusChanged::EVENT, cb);
    Ok(())
}

fn bind_value_changed(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    mark_interactive(world, entity);
    if !world.has::<Slider>(entity) {
        return Err(VmError::TypeMismatch);
    }
    let cb = Slider::ValueChanged.__bind_world::<NodeContext, _>(
        "mirvm::Slider::ValueChanged",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.new),
                    Val::fixed(event.old),
                    Val::UNIT,
                    Val::UNIT,
                ],
            );
        },
    );
    install_entity_event(world, entity, Slider::ValueChanged, cb);
    Ok(())
}

fn bind_toggled(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    if world.has::<Switch>(entity) {
        let cb = Switch::Toggled.__bind_world::<NodeContext, _>(
            "mirvm::Switch::Toggled",
            move |world, event, target| {
                invoke_event_fn(
                    world,
                    target,
                    bind,
                    [Val::bool(event.now), Val::UNIT, Val::UNIT, Val::UNIT],
                );
            },
        );
        install_entity_event(world, entity, Switch::Toggled, cb);
        return Ok(());
    }
    if world.has::<Checkbox>(entity) {
        let cb = Checkbox::Toggled.__bind_world::<NodeContext, _>(
            "mirvm::Checkbox::Toggled",
            move |world, event, target| {
                invoke_event_fn(
                    world,
                    target,
                    bind,
                    [Val::bool(event.now), Val::UNIT, Val::UNIT, Val::UNIT],
                );
            },
        );
        install_entity_event(world, entity, Checkbox::Toggled, cb);
        return Ok(());
    }
    Err(VmError::TypeMismatch)
}

fn bind_create_cell(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    let cb = LazyList::CreateCell.__bind_world_decision::<NodeContext>(
        "mirvm::CreateCell",
        move |world, event, target| {
            let idx_val = Val::u32(event.item.index());
            let cell = world
                .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                    let ctx = ExecContext {
                        layout_values: [Fixed::ZERO; 4],
                        event_fields: [idx_val, Val::UNIT, Val::UNIT, Val::UNIT],
                        compose_args: bind.compose_args,
                        self_entity: Some(target),
                        default_model_slot: bind.default_model_slot,
                    };
                    let parent_val = Val::from_entity(target);
                    rt.call_inner(world, bind.module_id, bind.fn_id, &[parent_val], ctx)
                        .ok()
                        .and_then(Val::as_entity)
                })
                .flatten();
            install_pending_effects(world);
            cell
        },
    );
    install_entity_event(world, entity, LazyList::CreateCell, cb);
    Ok(())
}

fn bind_create_page(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    let run_create = move |world: &mut World, route: u32, target: Entity| -> Option<Entity> {
        let route_val = Val::u32(route);
        let page = world
            .with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
                let ctx = ExecContext {
                    layout_values: [Fixed::ZERO; 4],
                    event_fields: [route_val, Val::UNIT, Val::UNIT, Val::UNIT],
                    compose_args: bind.compose_args,
                    self_entity: Some(target),
                    default_model_slot: bind.default_model_slot,
                };
                let parent_val = Val::from_entity(target);
                rt.call_inner(world, bind.module_id, bind.fn_id, &[parent_val], ctx)
                    .ok()
                    .and_then(Val::as_entity)
            })
            .flatten();
        install_pending_effects(world);
        page
    };
    if world.has::<PageView<u32>>(entity) {
        let cb = PageView::<u32>::CreatePage.__bind_world_decision::<NodeContext>(
            "mirvm::PageView::CreatePage",
            move |world, event, target| run_create(world, *event.route(), target),
        );
        install_entity_event(world, entity, PageView::<u32>::CreatePage, cb);
        return Ok(());
    }
    if world.has::<NavigationStack<u32>>(entity) {
        let cb = NavigationStack::<u32>::CreatePage.__bind_world_decision::<NodeContext>(
            "mirvm::NavigationStack::CreatePage",
            move |world, event, target| run_create(world, *event.route(), target),
        );
        install_entity_event(world, entity, NavigationStack::<u32>::CreatePage, cb);
        return Ok(());
    }
    Err(VmError::TypeMismatch)
}

fn bind_double_tap(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let key = Tap::EVENT
        .configure((2,))
        .map_err(|_| VmError::TypeMismatch)?;
    let cb = key.__bind_world::<NodeContext, _>("mirvm::DoubleTap", move |world, event, target| {
        invoke_event_fn(
            world,
            target,
            bind,
            [
                Val::fixed(event.x),
                Val::fixed(event.y),
                Val::UNIT,
                Val::UNIT,
            ],
        );
    });
    install_entity_event(world, entity, key, cb);
    Ok(())
}

fn bind_pinch(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb =
        Pinch::EVENT.__bind_world::<NodeContext, _>("mirvm::Pinch", move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::fixed(event.scale_delta.to_fixed()),
                    Val::UNIT,
                ],
            );
        });
    install_entity_event(world, entity, Pinch::EVENT, cb);
    Ok(())
}

fn bind_rotate(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = Rotate::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::Rotate",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::fixed(event.angle),
                    Val::UNIT,
                ],
            );
        },
    );
    install_entity_event(world, entity, Rotate::EVENT, cb);
    Ok(())
}

fn bind_drag_start(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = DragStart::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::DragStart",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::UNIT,
                    Val::UNIT,
                ],
            );
        },
    );
    install_entity_event(world, entity, DragStart::EVENT, cb);
    Ok(())
}

fn bind_drag_move(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = DragMove::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::DragMove",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::fixed(event.dx),
                    Val::fixed(event.dy),
                ],
            );
        },
    );
    install_entity_event(world, entity, DragMove::EVENT, cb);
    Ok(())
}

fn bind_drag_end(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = DragEnd::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::DragEnd",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::fixed(event.vx),
                    Val::fixed(event.vy),
                ],
            );
        },
    );
    install_entity_event(world, entity, DragEnd::EVENT, cb);
    Ok(())
}

fn bind_drag_cancel(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = DragCancel::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::DragCancel",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::UNIT,
                    Val::UNIT,
                ],
            );
        },
    );
    install_entity_event(world, entity, DragCancel::EVENT, cb);
    Ok(())
}

fn invoke_text_event_fn(
    world: &mut World,
    target_entity: Entity,
    bind: EventBindTarget,
    len_override: Option<u32>,
) {
    let _ = world.with_resource_box(|rt: &mut VmRuntime, world: &mut World| {
        rt.scratch.clear();
        rt.arena.reset();
        let mut text_val = Val::UNIT;
        let mut text_len = len_override.unwrap_or(0);
        if let Some(editing) = world.get::<TextEditing>(target_entity) {
            editing.read(|s| {
                text_len = len_override.unwrap_or(s.len() as u32);
                let start = rt.scratch.len();
                if rt.scratch.push_str_bounded(s).is_ok() {
                    let len = rt.scratch.len() - start;
                    text_val = Val::scratch_str(start as u16, len as u16);
                }
            });
        }
        let ctx = ExecContext {
            layout_values: [Fixed::ZERO; 4],
            event_fields: [text_val, Val::u32(text_len), Val::UNIT, Val::UNIT],
            compose_args: bind.compose_args,
            self_entity: Some(target_entity),
            default_model_slot: bind.default_model_slot,
        };
        let mut fuel = rt.fuel_budget;
        let _ = crate::exec::exec_function(
            rt,
            world,
            bind.module_id,
            bind.fn_id.0,
            &[],
            ctx,
            &mut fuel,
            0,
        );
    });
    install_pending_effects(world);
}

fn bind_submitted(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    if !world.has::<TextEditing>(entity) {
        return Err(VmError::TypeMismatch);
    }
    let cb = TextEditing::Submitted.__bind_world::<NodeContext, _>(
        "mirvm::Submitted",
        move |world, _event, target| {
            invoke_text_event_fn(world, target, bind, None);
        },
    );
    install_entity_event(world, entity, TextEditing::Submitted, cb);
    Ok(())
}

fn bind_text_changed(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    if !world.has::<TextEditing>(entity) {
        return Err(VmError::TypeMismatch);
    }
    let cb = TextEditing::Changed.__bind_world::<NodeContext, _>(
        "mirvm::TextChanged",
        move |world, event, target| {
            invoke_text_event_fn(world, target, bind, Some(event.len));
        },
    );
    install_entity_event(world, entity, TextEditing::Changed, cb);
    Ok(())
}

fn ensure_scroll_offset(world: &mut World, entity: Entity) {
    if !world.has::<ScrollOffset>(entity) {
        world.insert(entity, ScrollOffset::default());
    }
}

fn bind_scroll_started(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    ensure_scroll_offset(world, entity);
    let cb = ScrollStarted::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::ScrollStarted",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.offset.x),
                    Val::fixed(event.offset.y),
                    Val::UNIT,
                    Val::UNIT,
                ],
            );
        },
    );
    install_entity_event(world, entity, ScrollStarted::EVENT, cb);
    Ok(())
}

fn bind_scroll_changed(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    ensure_scroll_offset(world, entity);
    let cb = ScrollChanged::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::ScrollChanged",
        move |world, event, target| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.new.x),
                    Val::fixed(event.new.y),
                    Val::fixed(event.old.x),
                    Val::fixed(event.old.y),
                ],
            );
        },
    );
    install_entity_event(world, entity, ScrollChanged::EVENT, cb);
    Ok(())
}

fn bind_scroll_ended(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    ensure_scroll_offset(world, entity);
    let cb = ScrollEnded::EVENT.__bind_world::<NodeContext, _>(
        "mirvm::ScrollEnded",
        move |world, event, target| {
            let reason = match event.reason {
                ScrollEndReason::Settled => 0,
                ScrollEndReason::Cancelled => 1,
            };
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.offset.x),
                    Val::fixed(event.offset.y),
                    Val::enum_val(0, reason),
                    Val::UNIT,
                ],
            );
        },
    );
    install_entity_event(world, entity, ScrollEnded::EVENT, cb);
    Ok(())
}

fn bind_app_started(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    let cb = Started::EVENT.__bind_world::<AppContext, _>(
        "mirvm::Started",
        move |world, _event, _target| {
            if world.is_alive(entity) {
                invoke_event_fn(world, entity, bind, [Val::UNIT; 4]);
            }
        },
    );
    if let Some(id) = install_app_event_tracked(world, Started::EVENT, cb) {
        record_app_listener(world, bind.module_id, entity, id);
    }
    Ok(())
}

fn bind_app_resumed(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    let cb = Resumed::EVENT.__bind_world::<AppContext, _>(
        "mirvm::Resumed",
        move |world, _event, _target| {
            if world.is_alive(entity) {
                invoke_event_fn(world, entity, bind, [Val::UNIT; 4]);
            }
        },
    );
    if let Some(id) = install_app_event_tracked(world, Resumed::EVENT, cb) {
        record_app_listener(world, bind.module_id, entity, id);
    }
    Ok(())
}

fn bind_app_suspended(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    let cb = Suspended::EVENT.__bind_world::<AppContext, _>(
        "mirvm::Suspended",
        move |world, _event, _target| {
            if world.is_alive(entity) {
                invoke_event_fn(world, entity, bind, [Val::UNIT; 4]);
            }
        },
    );
    if let Some(id) = install_app_event_tracked(world, Suspended::EVENT, cb) {
        record_app_listener(world, bind.module_id, entity, id);
    }
    Ok(())
}

fn bind_app_quitting(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    let cb =
        Quit::EVENT.__bind_world::<AppContext, _>("mirvm::Quit", move |world, _event, _target| {
            if world.is_alive(entity) {
                invoke_event_fn(world, entity, bind, [Val::UNIT; 4]);
            }
        });
    if let Some(id) = install_app_event_tracked(world, Quit::EVENT, cb) {
        record_app_listener(world, bind.module_id, entity, id);
    }
    Ok(())
}

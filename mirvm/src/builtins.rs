//! Composable default widget and event registrations for mirui's built-in catalog.
//!
//! Registered through the same [`ModuleRegistry::register_widget`] and
//! [`ModuleRegistry::register_event_binder`] APIs used by external plugins, keeping
//! [`crate::runtime::VmRuntime`] free of hardcoded widget or event match tables.
//! Embedded builds with tight flash budgets can start from [`crate::runtime::VmRuntime::empty`]
//! and register only the subset of widgets and events they actually use.

use alloc::string::String;

use mirui::__macro_support::{
    AppContext, DeferredCommands, NodeContext, install_app_event_tracked, install_entity_event,
};
use mirui::ecs::{CommandCapacity, CommandCommitError, DeferredOperation, Entity, World};
use mirui::input::event::InputBlocked;
use mirui::input::event::contract::Event;
use mirui::input::event::focus::{FocusChanged, Focusable, PointerFocus};
use mirui::input::event::gesture::{
    DragCancel, DragEnd, DragMove, DragStart, LongPress, Pinch, Rotate, Tap,
};
use mirui::input::event::hover::HoverChanged;
use mirui::input::event::input::Key;
use mirui::input::event::lifecycle::{Quit, Resumed, Started, Suspended};
use mirui::input::event::press::{PressCancelled, Pressed, Released};
use mirui::input::event::scroll::{
    ScrollChanged, ScrollConfig, ScrollEnded, ScrollOffset, ScrollStarted, TouchAction,
};
use mirui::types::{Fixed, Point};
use mirui::ui::dirty::Dirty;
use mirui::ui::property::{Property, prop::Visible};
use mirui::ui::widgets::background_blur::BackgroundBlur;
use mirui::ui::widgets::drop_shadow::{DropGlow, DropShadow};
use mirui::ui::widgets::follow_bounds::FollowBounds;
use mirui::ui::widgets::mirror::MirrorOf;
use mirui::ui::widgets::navigation::NavigationStack;
use mirui::ui::widgets::page_view::PageView;

/// The route of a module's page widget, held erased.
type Route = mirui::api::DynValue<0>;
use mirui::ui::widgets::temporal_mix::TemporalMix;
use mirui::ui::widgets::text_editing::TextEditing;
use mirui::ui::widgets::{
    Button, Canvas, Checkbox, Icon, Image, LazyList, ParagraphStyle, Placeholder, ProgressBar,
    Slider, Switch, TabBar, TabContent, Text, TextInput, TransformOrigin, WidgetTransform,
    WidgetTransform3D,
};
use mirui::ui::{
    HitTarget, IgnoreHitTest, InteractionFeedback, LayoutContainer, OffscreenRender,
    RespectSafeArea, UserState,
};

use mirui_schema::enchant::EnchantId;
use mirui_schema::event::EventId;
use mirui_schema::input as wire;
use mirui_schema::state as wire_state;
use mirui_schema::widget::{WidgetId, widget_by_id};

use crate::error::VmError;
use crate::exec::ExecContext;
use crate::format::ModuleView;
use crate::linker::{EventBindTarget, ModuleRegistry, spawn_widget_entity};
use crate::runtime::{CaptureRecord, VmRuntime, install_pending_effects, record_app_listener};
use crate::val::{ScratchBuf, Val, ValTag, decode_wire};

fn byte(val: Val) -> Result<u8, VmError> {
    u8::try_from(val.as_u32()?).map_err(|_| VmError::TypeMismatch)
}

fn transition(val: Val) -> Result<Option<mirui::anim::Transition>, VmError> {
    if val.is_none() {
        Ok(None)
    } else {
        val.as_transition().map(Some)
    }
}

/// Register mirui’s built-in widgets, events, and enchants.
pub fn register_defaults(registry: &mut ModuleRegistry) {
    register_default_widgets(registry);
    register_default_events(registry);
    register_default_enchants(registry);
}

/// Register component appliers for mirui's built-in enchant schema.
pub fn register_default_enchants(registry: &mut ModuleRegistry) {
    for desc in mirui_schema::enchant::BUILTIN_ENCHANTS {
        let handler: crate::linker::EnchantApplierFn = match EnchantId::from_u16(desc.id)
            .expect("valid built-in enchant ID")
        {
            EnchantId::IgnoreHitTest => |world, entity, _, _, _, _| {
                world.insert(entity, IgnoreHitTest);
                Ok(())
            },
            EnchantId::HitTarget => |world, entity, _, _, _, _| {
                world.insert(entity, HitTarget);
                Ok(())
            },
            EnchantId::RespectSafeArea => |world, entity, _, _, _, _| {
                world.insert(entity, RespectSafeArea);
                Ok(())
            },
            EnchantId::Focusable => |world, entity, _, _, _, _| {
                world.insert(entity, Focusable);
                Ok(())
            },
            EnchantId::PointerFocus => |world, entity, args, _, _, _| {
                world.insert(
                    entity,
                    decode_wire::<_, PointerFocus>(
                        enum_code(args[0])?,
                        wire::PointerFocus::from_u8,
                    )?,
                );
                Ok(())
            },
            EnchantId::UserState => |world, entity, args, _, _, _| {
                world.insert(
                    entity,
                    decode_wire::<_, UserState>(
                        enum_code(args[0])?,
                        wire_state::UserState::from_u8,
                    )?,
                );
                Ok(())
            },
            EnchantId::TouchAction => |world, entity, args, _, _, _| {
                world.insert(
                    entity,
                    decode_wire::<_, TouchAction>(enum_code(args[0])?, wire::TouchAction::from_u8)?,
                );
                Ok(())
            },
            EnchantId::OffscreenRender => |world, entity, args, _, _, _| {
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
            EnchantId::TransformOrigin => |world, entity, args, _, _, _| {
                world.insert(
                    entity,
                    TransformOrigin::new(args[0].as_fixed()?, args[1].as_fixed()?),
                );
                Ok(())
            },
            EnchantId::Text => |world, entity, args, view, _, scratch| {
                let value = args[0].as_transient_str(view, scratch)?;
                let paragraph = if args[1].as_bool()? {
                    ParagraphStyle::label()
                } else {
                    ParagraphStyle::default()
                };
                if let Some(text) = world.get_mut::<Text>(entity)
                    && text.capacity().is_none()
                {
                    text.try_set_str(value).map_err(|_| VmError::TypeMismatch)?;
                    text.set_paragraph(paragraph);
                } else {
                    world.insert(
                        entity,
                        Text::new(String::from(value)).with_paragraph(paragraph),
                    );
                }
                Ok(())
            },
            EnchantId::Placeholder => |world, entity, args, view, _, scratch| {
                world.insert(
                    entity,
                    Placeholder::new(String::from(args[0].as_transient_str(view, scratch)?)),
                );
                Ok(())
            },
            EnchantId::DropShadow => |world, entity, args, view, _, scratch| {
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
            EnchantId::BackgroundBlur => |world, entity, args, _, _, _| {
                world.insert(
                    entity,
                    BackgroundBlur {
                        radius: args[0].as_fixed()?,
                        spread: args[1].as_fixed()?,
                    },
                );
                Ok(())
            },
            EnchantId::FollowBounds => |world, entity, args, view, _, scratch| {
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
            EnchantId::MirrorOf => |world, entity, args, view, _, scratch| {
                let Some(source) = enchant_entity(world, args[0], view, scratch)? else {
                    return Ok(());
                };
                world.insert(entity, MirrorOf::new(source).with_fade(byte(args[1])?));
                Ok(())
            },
            EnchantId::TemporalMix => |world, entity, args, view, _, scratch| {
                let Some(source) = enchant_entity(world, args[0], view, scratch)? else {
                    return Ok(());
                };
                world.insert(entity, TemporalMix::new(source).with_mix(byte(args[1])?));
                Ok(())
            },
            EnchantId::LayoutContainer => |world, entity, _, _, _, _| {
                world.insert(entity, LayoutContainer);
                Ok(())
            },
            EnchantId::DropGlow => |world, entity, args, view, _, scratch| {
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
            EnchantId::InteractionFeedback => |world, entity, _, _, _, _| {
                world.insert(entity, InteractionFeedback);
                Ok(())
            },
            EnchantId::Hidden => |world, entity, _, _, _, _| {
                Visible::apply(world, entity, false);
                Ok(())
            },
            EnchantId::InputBlocked => |world, entity, _, _, _, _| {
                world.insert(entity, InputBlocked);
                Ok(())
            },
            EnchantId::TabContent => |world, entity, args, view, _, scratch| {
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
            EnchantId::ScrollConfig => |world, entity, args, _, _, _| {
                world.insert(
                    entity,
                    ScrollConfig {
                        direction: decode_wire(enum_code(args[0])?, wire::ScrollAxis::from_u8)?,
                        elastic: args[1].as_bool()?,
                        content_height: args[2].as_fixed()?,
                        content_width: args[3].as_fixed()?,
                        transition: transition(args[4])?,
                    },
                );
                Ok(())
            },
            EnchantId::ScrollOffset => |world, entity, args, _, _, _| {
                world.insert(
                    entity,
                    ScrollOffset {
                        x: args[0].as_fixed()?,
                        y: args[1].as_fixed()?,
                    },
                );
                Ok(())
            },
            EnchantId::WidgetTransform => |world, entity, args, view, arena, _| {
                world.insert(entity, WidgetTransform(args[0].as_transform(view, arena)?));
                Ok(())
            },
            EnchantId::WidgetTransform3D => |world, entity, args, view, arena, _| {
                world.insert(
                    entity,
                    WidgetTransform3D(args[0].as_transform_3d(view, arena)?),
                );
                Ok(())
            },
            EnchantId::Dirty => |world, entity, _, _, _, _| {
                world.insert(entity, Dirty);
                Ok(())
            },
        };
        registry.register_enchant(desc.id, handler);
    }
}

fn enum_code(val: Val) -> Result<u32, VmError> {
    val.enum_discriminant().or_else(|_| val.as_u32())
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
    for desc in mirui_schema::widget::BUILTIN_WIDGETS {
        let handler: crate::linker::WidgetSpawnerFn = match desc.id {
            WidgetId::View => spawn_view,
            WidgetId::Row => spawn_row,
            WidgetId::Column => spawn_column,
            WidgetId::Stack => spawn_stack,
            WidgetId::Scroll => spawn_scroll,
            WidgetId::Spacer => spawn_spacer,
            WidgetId::Text => spawn_text,
            WidgetId::Button => spawn_button,
            WidgetId::Switch => spawn_switch,
            WidgetId::Checkbox => spawn_checkbox,
            WidgetId::Slider => spawn_slider,
            WidgetId::ProgressBar => spawn_progress_bar,
            WidgetId::TextInput => spawn_text_input,
            WidgetId::LazyList => spawn_lazy_list,
            WidgetId::Image => spawn_image,
            WidgetId::Icon => spawn_icon,
            WidgetId::PageView => spawn_page_view,
            WidgetId::NavigationStack => spawn_navigation_stack,
            WidgetId::MirrorOf => spawn_mirror_of,
            WidgetId::TabBar => spawn_tab_bar,
            WidgetId::Canvas => spawn_canvas,
        };
        registry.register_widget(desc.id as u16, handler);
    }
}

/// Register mirui's standard event binders via [`ModuleRegistry::register_event_binder`].
pub fn register_default_events(registry: &mut ModuleRegistry) {
    for desc in mirui_schema::event::BUILTIN_EVENTS {
        let handler: crate::linker::EventBinderFn = match desc.id {
            EventId::Tap => bind_tap,
            EventId::SingleTap => bind_single_tap,
            EventId::DoubleTap => bind_double_tap,
            EventId::LongPress => bind_long_press,
            EventId::Pinch => bind_pinch,
            EventId::Rotate => bind_rotate,
            EventId::DragStart => bind_drag_start,
            EventId::DragMove => bind_drag_move,
            EventId::DragEnd => bind_drag_end,
            EventId::DragCancel => bind_drag_cancel,
            EventId::Pressed => bind_pressed,
            EventId::Released => bind_released,
            EventId::PressCancelled => bind_press_cancelled,
            EventId::HoverChanged => bind_hover_changed,
            EventId::FocusChanged => bind_focus_changed,
            EventId::ValueChanged => bind_value_changed,
            EventId::Toggled => bind_toggled,
            EventId::Submitted => bind_submitted,
            EventId::TextChanged => bind_text_changed,
            EventId::CreateCell => bind_create_cell,
            EventId::CreatePage => bind_create_page,
            EventId::ScrollStarted => bind_scroll_started,
            EventId::ScrollChanged => bind_scroll_changed,
            EventId::ScrollEnded => bind_scroll_ended,
            EventId::Started => bind_app_started,
            EventId::Resumed => bind_app_resumed,
            EventId::Suspended => bind_app_suspended,
            EventId::Quitting => bind_app_quitting,
            EventId::SelectionChanged => bind_selection_changed,
            EventId::DragStarted => bind_drag_started,
            EventId::DragEnded => bind_drag_ended,
            EventId::Key => bind_key,
            // Reserved wire IDs have no core event source.
        };
        registry.register_event_binder(desc.id as u16, handler);
    }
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
        |world, e| {
            if desc.scroll_container {
                mirui::__macro_support::init_scroll_container(world, e);
            }
            init(world, e);
        },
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
    spawn_with_schema(world, parent, WidgetId::Scroll, |_, _| {})
}

fn spawn_spacer(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Spacer, |_, _| {})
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
        mirui::ui::widgets::insert_page_view::<Route>(world, e);
    })
}

fn spawn_navigation_stack(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::NavigationStack, |world, e| {
        mirui::ui::widgets::insert_navigation_stack::<Route>(world, e);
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

fn spawn_tab_bar(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::TabBar, |world, e| {
        world.insert(e, TabBar::default());
    })
}

fn spawn_canvas(world: &mut World, parent: Entity) -> Result<Entity, VmError> {
    spawn_with_schema(world, parent, WidgetId::Canvas, |world, e| {
        world.insert(e, Canvas::new());
    })
}

fn mark_interactive(world: &mut World, entity: Entity) {
    world.insert(entity, HitTarget);
}

fn invoke_event_fn(
    world: &mut World,
    target_entity: Entity,
    bind: EventBindTarget,
    event_fields: [Val; 4],
    event_origin: Option<Entity>,
    commands: Option<DeferredCommands<'_>>,
    event: &dyn core::any::Any,
) -> bool {
    invoke_event_fn_with(
        world,
        target_entity,
        bind,
        event_fields,
        event_origin,
        commands,
        event,
        None,
    )
}

/// [`invoke_event_fn`] whose handler takes the binding's capture record as
/// its arguments.
#[allow(clippy::too_many_arguments)]
fn invoke_event_fn_with(
    world: &mut World,
    target_entity: Entity,
    bind: EventBindTarget,
    event_fields: [Val; 4],
    event_origin: Option<Entity>,
    commands: Option<DeferredCommands<'_>>,
    event: &dyn core::any::Any,
    record: Option<&CaptureRecord>,
) -> bool {
    let ctx = ExecContext {
        event_fields,
        event_origin,
        compose_args: bind.compose_args,
        self_entity: Some(target_entity),
        default_model_slot: bind.default_model_slot,
        ..ExecContext::default()
    };
    run_event(world, bind, commands, event, |rt, world| match record {
        Some(record) => record.with_args(rt, bind.module_id, ctx, |rt, args, ctx| {
            rt.run_staged(world, bind.module_id, bind.fn_id, args, ctx)
        }),
        None => rt.run_staged(world, bind.module_id, bind.fn_id, &[], ctx),
    })
}

/// Run an event callback and return whether it consumed the event, as a
/// native callback's result decides it (`EventResult`): `()` and `true`
/// consume, `false` lets the event bubble on. A callback that faults
/// consumes it: native code has no faulting callback to compare with.
fn run_event(
    world: &mut World,
    bind: EventBindTarget,
    commands: Option<DeferredCommands<'_>>,
    event: &dyn core::any::Any,
    run: impl FnOnce(&mut VmRuntime, &mut World) -> Result<Val, VmError>,
) -> bool {
    let mut consumed = true;
    let result = VmRuntime::with_runtime_checked(world, false, |rt, world| {
        // Native calls in the handler read the event; it outlives the run.
        rt.current_event = Some(event as *const dyn core::any::Any);
        let result = run(rt, world);
        rt.current_event = None;
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                rt.discard_staged_commands();
                return Err(error);
            }
        };
        consumed = value.tag != ValTag::Bool as u8 || value.as_bool().unwrap_or(true);
        if commands.is_none() {
            rt.flush_staged_commands_direct(world)?;
            return Ok(false);
        }
        Ok(rt.has_staged_commands())
    });
    if let (Ok(true), Some(mut commands)) = (result.as_ref(), commands) {
        commands.enqueue(CommitEventCommands);
        return consumed;
    }
    if let Err(error) = result {
        mirui::warn!(target: "mirvm::event", "module {} callback {} faulted: {}", bind.module_id.0, bind.fn_id.0, error);
    }
    flush_event_effects(world);
    consumed
}

/// Install the effects a callback created. Signals it changed are left
/// dirty: the dispatcher flushes them after dispatch, as for a native
/// callback, so an effect they rerun (a rebuilt `$ match` arm binding its
/// own handlers) never runs while the listener table is borrowed.
fn flush_event_effects(world: &mut World) {
    install_pending_effects(world);
}

struct CommitEventCommands;

fn event_command_capacity(bind: EventBindTarget) -> Option<CommandCapacity> {
    bind.deferred
        .then(|| CommandCapacity::new().enqueue::<CommitEventCommands>(1))
}

impl DeferredOperation for CommitEventCommands {
    fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
        if let Err(error) = VmRuntime::with_runtime_checked(world, false, |rt, world| {
            rt.flush_staged_commands_direct(world)
        }) {
            mirui::warn!(target: "mirvm::event", "could not commit callback commands: {}", error);
        }
        flush_event_effects(world);
        Ok(())
    }
}

/// Bind `bind` to the module event with runtime `key` on `entity`: a
/// listener for the shared carrier that runs only for that key.
pub(crate) fn bind_module_event(
    world: &mut World,
    entity: Entity,
    key: u32,
    bind: EventBindTarget,
    record: Option<alloc::rc::Rc<CaptureRecord>>,
) -> Result<(), VmError> {
    let cb = crate::ModuleNotification::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::ModuleEvent",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            if event.key() == key {
                invoke_event_fn_with(
                    world,
                    target,
                    bind,
                    [Val::UNIT; 4],
                    None,
                    commands,
                    event,
                    record.as_deref(),
                );
            }
        },
    );
    install_entity_event(world, entity, crate::ModuleNotification::EVENT, cb);
    Ok(())
}

/// Run a `WidgetConstruction` event handler (such as `LazyList::CreateCell`),
/// exposing the event for `CallableRef::EventPayload` and returning the newly
/// constructed child entity.
fn invoke_construction_fn(
    world: &mut World,
    target: Entity,
    bind: EventBindTarget,
    event: &dyn core::any::Any,
    record: Option<&CaptureRecord>,
) -> Option<Entity> {
    let ctx = ExecContext {
        compose_args: bind.compose_args,
        self_entity: Some(target),
        default_model_slot: bind.default_model_slot,
        ..ExecContext::default()
    };
    let parent = Val::from_entity(target);
    let cell = VmRuntime::with_runtime_checked(world, false, |rt, world| {
        rt.current_event = Some(event as *const dyn core::any::Any);
        let result = match record {
            Some(record) => record.with_args(rt, bind.module_id, ctx, |rt, captured, ctx| {
                rt.call_inner(world, bind.module_id, bind.fn_id, captured, ctx)
            }),
            None => {
                let param_slots = rt
                    .get_module(bind.module_id)
                    .and_then(|loaded| loaded.module.view())
                    .and_then(|view| view.get_function(bind.fn_id.0))
                    .map_or(1, |f| f.param_slots);
                let args: &[Val] = if param_slots == 0 { &[] } else { &[parent] };
                rt.call_inner(world, bind.module_id, bind.fn_id, args, ctx)
            }
        };
        rt.current_event = None;
        match result {
            Ok(val) => Ok(val.as_entity().filter(|&cell| {
                cell != target
                    && world.is_alive(cell)
                    && crate::runtime::is_entity_owned_by_module(world, cell, bind.module_id)
            })),
            Err(error) => {
                rt.discard_staged_commands();
                mirui::warn!(
                    target: "mirvm::event",
                    "module {} construction callback {} faulted: {}",
                    bind.module_id.0,
                    bind.fn_id.0,
                    error
                );
                Ok(None)
            }
        }
    })
    .ok()
    .flatten();
    install_pending_effects(world);
    cell
}

/// The handler a described event's binding callable installs: it runs
/// `bind` like any other event callback, with the capture `record` as its
/// arguments; the payload is read through the event's payload callable.
pub(crate) fn event_handler(
    bind: EventBindTarget,
    record: Option<alloc::rc::Rc<CaptureRecord>>,
) -> mirui::api::EventHandler {
    let construct_record = record.clone();
    mirui::api::EventHandler {
        name: "mirvm::DescribedEvent",
        capacity: event_command_capacity(bind),
        run: alloc::rc::Rc::new(move |world, target, event, commands| {
            invoke_event_fn_with(
                world,
                target,
                bind,
                [Val::UNIT; 4],
                None,
                commands,
                event,
                record.as_deref(),
            )
        }),
        construct: Some(alloc::rc::Rc::new(move |world, target, event| {
            invoke_construction_fn(world, target, bind, event, construct_record.as_deref())
        })),
    }
}

fn bind_tap(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = Tap::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::Tap",
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                Some(event.target),
                commands,
                event,
            );
        },
    );
    install_entity_event(world, entity, Tap::EVENT, cb);
    Ok(())
}

fn bind_long_press(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = LongPress::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::LongPress",
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                Some(event.target),
                commands,
                event,
            );
        },
    );
    install_entity_event(world, entity, LongPress::EVENT, cb);
    Ok(())
}

fn bind_pressed(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = Pressed::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::Pressed",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::u32(u32::from(event.pointer_id)),
                    Val::UNIT,
                ],
                None,
                commands,
                event,
            );
        },
    );
    install_entity_event(world, entity, Pressed::EVENT, cb);
    Ok(())
}

fn bind_released(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = Released::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::Released",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::u32(u32::from(event.pointer_id)),
                    Val::UNIT,
                ],
                None,
                commands,
                event,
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
    let cb = PressCancelled::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::PressCancelled",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::u32(u32::from(event.pointer_id)),
                    Val::enum_val(0, event.reason as u32),
                ],
                None,
                commands,
                event,
            );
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
    let cb = HoverChanged::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::HoverChanged",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::bool(event.hovered),
                    Val::fixed(event.x),
                    Val::fixed(event.y),
                    Val::UNIT,
                ],
                None,
                commands,
                event,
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
    let cb = FocusChanged::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::FocusChanged",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::bool(event.focused),
                    event.related.map_or(Val::NONE, Val::from_entity),
                    Val::UNIT,
                    Val::UNIT,
                ],
                None,
                commands,
                event,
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
    macro_rules! bind_source {
        ($widget:ident, $name:literal) => {{
            let cb = $widget::ValueChanged.__bind_world_commands::<NodeContext, _>(
                $name,
                event_command_capacity(bind),
                move |world, event, target, commands| {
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
                        None,
                        commands,
                        event,
                    );
                },
            );
            install_entity_event(world, entity, $widget::ValueChanged, cb);
            Ok(())
        }};
    }
    if world.has::<Slider>(entity) {
        bind_source!(Slider, "mirvm::Slider::ValueChanged")
    } else if world.has::<ProgressBar>(entity) {
        bind_source!(ProgressBar, "mirvm::ProgressBar::ValueChanged")
    } else {
        Err(VmError::TypeMismatch)
    }
}

fn bind_toggled(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    if world.has::<Switch>(entity) {
        let cb = Switch::Toggled.__bind_world_commands::<NodeContext, _>(
            "mirvm::Switch::Toggled",
            event_command_capacity(bind),
            move |world, event, target, commands| {
                invoke_event_fn(
                    world,
                    target,
                    bind,
                    [Val::bool(event.now), Val::UNIT, Val::UNIT, Val::UNIT],
                    None,
                    commands,
                    event,
                );
            },
        );
        install_entity_event(world, entity, Switch::Toggled, cb);
        return Ok(());
    }
    if world.has::<Checkbox>(entity) {
        let cb = Checkbox::Toggled.__bind_world_commands::<NodeContext, _>(
            "mirvm::Checkbox::Toggled",
            event_command_capacity(bind),
            move |world, event, target, commands| {
                invoke_event_fn(
                    world,
                    target,
                    bind,
                    [Val::bool(event.now), Val::UNIT, Val::UNIT, Val::UNIT],
                    None,
                    commands,
                    event,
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
            let cell = VmRuntime::with_runtime_checked(world, false, |rt, world| {
                let ctx = ExecContext {
                    layout_values: [Fixed::ZERO; 4],
                    event_fields: [idx_val, Val::UNIT, Val::UNIT, Val::UNIT],
                    event_payload: [Val::UNIT; 8],
                    event_origin: None,
                    compose_args: bind.compose_args,
                    self_entity: Some(target),
                    default_model_slot: bind.default_model_slot,
                };
                let parent_val = Val::from_entity(target);
                rt.current_event = Some(event as *const dyn core::any::Any);
                let result = rt.call_inner(world, bind.module_id, bind.fn_id, &[parent_val], ctx);
                rt.current_event = None;
                Ok(result.ok().and_then(Val::as_entity).filter(|&cell| {
                    cell != target
                        && world.is_alive(cell)
                        && crate::runtime::is_entity_owned_by_module(world, cell, bind.module_id)
                }))
            })
            .ok()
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
    let run_create = move |world: &mut World, route: Route, target: Entity| -> Option<Entity> {
        // The route's slots are the event payload; field 0 repeats the
        // first for a handler that reads a one-slot route as a field.
        let payload = route.raw().map(Val::from_bits);
        let page = VmRuntime::with_runtime_checked(world, false, |rt, world| {
            let ctx = ExecContext {
                layout_values: [Fixed::ZERO; 4],
                event_fields: [payload[0], Val::UNIT, Val::UNIT, Val::UNIT],
                event_payload: payload,
                event_origin: None,
                compose_args: bind.compose_args,
                self_entity: Some(target),
                default_model_slot: bind.default_model_slot,
            };
            let parent_val = Val::from_entity(target);
            Ok(rt
                .call_inner(world, bind.module_id, bind.fn_id, &[parent_val], ctx)
                .ok()
                .and_then(Val::as_entity)
                .filter(|&page| {
                    page != target
                        && world.is_alive(page)
                        && crate::runtime::is_entity_owned_by_module(world, page, bind.module_id)
                }))
        })
        .ok()
        .flatten();
        install_pending_effects(world);
        page
    };
    if world.has::<PageView<Route>>(entity) {
        let cb = PageView::<Route>::CreatePage.__bind_world_decision::<NodeContext>(
            "mirvm::PageView::CreatePage",
            move |world, event, target| run_create(world, *event.route(), target),
        );
        install_entity_event(world, entity, PageView::<Route>::CreatePage, cb);
        return Ok(());
    }
    if world.has::<NavigationStack<Route>>(entity) {
        let cb = NavigationStack::<Route>::CreatePage.__bind_world_decision::<NodeContext>(
            "mirvm::NavigationStack::CreatePage",
            move |world, event, target| run_create(world, *event.route(), target),
        );
        install_entity_event(world, entity, NavigationStack::<Route>::CreatePage, cb);
        return Ok(());
    }
    Err(VmError::TypeMismatch)
}

fn bind_single_tap(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    bind_counted_tap(world, entity, bind, 1, "mirvm::SingleTap")
}

fn bind_double_tap(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    bind_counted_tap(world, entity, bind, 2, "mirvm::DoubleTap")
}

/// `on Tap(count)`: fires only for the tap that completes exactly `count` taps.
fn bind_counted_tap(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
    count: u32,
    name: &'static str,
) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let key = Tap::EVENT
        .configure((count,))
        .map_err(|_| VmError::TypeMismatch)?;
    let cb = key.__bind_world_commands::<NodeContext, _>(
        name,
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                Some(event.target),
                commands,
                event,
            );
        },
    );
    install_entity_event(world, entity, key, cb);
    Ok(())
}

fn bind_pinch(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = Pinch::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::Pinch",
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                Some(event.target),
                commands,
                event,
            );
        },
    );
    install_entity_event(world, entity, Pinch::EVENT, cb);
    Ok(())
}

fn bind_rotate(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = Rotate::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::Rotate",
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                Some(event.target),
                commands,
                event,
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
    let cb = DragStart::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::DragStart",
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                Some(event.target),
                commands,
                event,
            );
        },
    );
    install_entity_event(world, entity, DragStart::EVENT, cb);
    Ok(())
}

fn bind_drag_move(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = DragMove::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::DragMove",
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                Some(event.target),
                commands,
                event,
            );
        },
    );
    install_entity_event(world, entity, DragMove::EVENT, cb);
    Ok(())
}

fn bind_drag_end(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    mark_interactive(world, entity);
    let cb = DragEnd::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::DragEnd",
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                Some(event.target),
                commands,
                event,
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
    let cb = DragCancel::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::DragCancel",
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                Some(event.target),
                commands,
                event,
            );
        },
    );
    install_entity_event(world, entity, DragCancel::EVENT, cb);
    Ok(())
}

/// Run a text-editing handler. `len` is the only payload field (`ev.len`).
fn invoke_text_event_fn(
    world: &mut World,
    target_entity: Entity,
    bind: EventBindTarget,
    len: u32,
    commands: Option<DeferredCommands<'_>>,
    event: &dyn core::any::Any,
) {
    let _ = run_event(world, bind, commands, event, |rt, world| {
        rt.scratch.clear();
        rt.arena.reset();
        let ctx = ExecContext {
            layout_values: [Fixed::ZERO; 4],
            event_fields: [Val::u32(len), Val::UNIT, Val::UNIT, Val::UNIT],
            event_payload: [Val::UNIT; 8],
            event_origin: None,
            compose_args: bind.compose_args,
            self_entity: Some(target_entity),
            default_model_slot: bind.default_model_slot,
        };
        rt.run_staged_prepared(world, bind.module_id, bind.fn_id, &[], ctx)
    });
}

fn bind_submitted(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    if !world.has::<TextEditing>(entity) {
        return Err(VmError::TypeMismatch);
    }
    let cb = TextEditing::Submitted.__bind_world_commands::<NodeContext, _>(
        "mirvm::Submitted",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            invoke_text_event_fn(world, target, bind, 0, commands, event);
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
    let cb = TextEditing::Changed.__bind_world_commands::<NodeContext, _>(
        "mirvm::TextChanged",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            invoke_text_event_fn(world, target, bind, event.len, commands, event);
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
    let cb = ScrollStarted::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::ScrollStarted",
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                None,
                commands,
                event,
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
    let cb = ScrollChanged::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::ScrollChanged",
        event_command_capacity(bind),
        move |world, event, target, commands| {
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
                None,
                commands,
                event,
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
    let cb = ScrollEnded::EVENT.__bind_world_commands::<NodeContext, _>(
        "mirvm::ScrollEnded",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            let reason = mirui_schema::state::ScrollEndReason::from(event.reason) as u32;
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
                None,
                commands,
                event,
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
    let cb = Started::EVENT.__bind_world_commands::<AppContext, _>(
        "mirvm::Started",
        event_command_capacity(bind),
        move |world, event, _target, commands| {
            if world.is_alive(entity) {
                invoke_event_fn(world, entity, bind, [Val::UNIT; 4], None, commands, event);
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
    let cb = Resumed::EVENT.__bind_world_commands::<AppContext, _>(
        "mirvm::Resumed",
        event_command_capacity(bind),
        move |world, event, _target, commands| {
            if world.is_alive(entity) {
                invoke_event_fn(world, entity, bind, [Val::UNIT; 4], None, commands, event);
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
    let cb = Suspended::EVENT.__bind_world_commands::<AppContext, _>(
        "mirvm::Suspended",
        event_command_capacity(bind),
        move |world, event, _target, commands| {
            if world.is_alive(entity) {
                invoke_event_fn(world, entity, bind, [Val::UNIT; 4], None, commands, event);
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
    let cb = Quit::EVENT.__bind_world_commands::<AppContext, _>(
        "mirvm::Quit",
        event_command_capacity(bind),
        move |world, event, _target, commands| {
            if world.is_alive(entity) {
                invoke_event_fn(world, entity, bind, [Val::UNIT; 4], None, commands, event);
            }
        },
    );
    if let Some(id) = install_app_event_tracked(world, Quit::EVENT, cb) {
        record_app_listener(world, bind.module_id, entity, id);
    }
    Ok(())
}

fn bind_selection_changed(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    if !world.has::<TabBar>(entity) {
        return Err(VmError::TypeMismatch);
    }
    let cb = TabBar::SelectionChanged.__bind_world_commands::<NodeContext, _>(
        "mirvm::TabBar::SelectionChanged",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            invoke_event_fn(
                world,
                target,
                bind,
                [
                    Val::u32(u32::from(event.new)),
                    Val::u32(u32::from(event.old)),
                    Val::UNIT,
                    Val::UNIT,
                ],
                None,
                commands,
                event,
            );
        },
    );
    install_entity_event(world, entity, TabBar::SelectionChanged, cb);
    Ok(())
}

fn bind_drag_started(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    if !world.has::<Slider>(entity) {
        return Err(VmError::TypeMismatch);
    }
    let cb = Slider::DragStarted.__bind_world_commands::<NodeContext, _>(
        "mirvm::Slider::DragStarted",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            invoke_event_fn(world, target, bind, [Val::UNIT; 4], None, commands, event);
        },
    );
    install_entity_event(world, entity, Slider::DragStarted, cb);
    Ok(())
}

fn bind_drag_ended(
    world: &mut World,
    entity: Entity,
    bind: EventBindTarget,
) -> Result<(), VmError> {
    if !world.has::<Slider>(entity) {
        return Err(VmError::TypeMismatch);
    }
    let cb = Slider::DragEnded.__bind_world_commands::<NodeContext, _>(
        "mirvm::Slider::DragEnded",
        event_command_capacity(bind),
        move |world, event, target, commands| {
            invoke_event_fn(world, target, bind, [Val::UNIT; 4], None, commands, event);
        },
    );
    install_entity_event(world, entity, Slider::DragEnded, cb);
    Ok(())
}

fn bind_key(world: &mut World, entity: Entity, bind: EventBindTarget) -> Result<(), VmError> {
    let key_fields = |event: &Key| -> [Val; 4] {
        [
            Val::u32(event.code),
            Val::bool(event.pressed),
            event
                .physical
                .map_or(Val::NONE, |k| Val::enum_val(0, k as u32)),
            event.repeat.map_or(Val::NONE, Val::bool),
        ]
    };
    if world.has::<Focusable>(entity) {
        let cb = Key::EVENT.__bind_world_commands::<NodeContext, _>(
            "mirvm::Key",
            event_command_capacity(bind),
            move |world, event, target, commands| {
                invoke_event_fn(
                    world,
                    target,
                    bind,
                    key_fields(event),
                    None,
                    commands,
                    event,
                );
            },
        );
        install_entity_event(world, entity, Key::EVENT, cb);
        return Ok(());
    }
    let cb = Key::EVENT.__bind_world_commands::<AppContext, _>(
        "mirvm::Key::app",
        event_command_capacity(bind),
        move |world, event, _target, commands| {
            if world.is_alive(entity) {
                invoke_event_fn(
                    world,
                    entity,
                    bind,
                    key_fields(event),
                    None,
                    commands,
                    event,
                );
            }
        },
    );
    if let Some(id) = install_app_event_tracked(world, Key::EVENT, cb) {
        record_app_listener(world, bind.module_id, entity, id);
    }
    Ok(())
}

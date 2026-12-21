use alloc::rc::Rc;
use core::cell::RefCell;

use crate::ecs::{Entity, World};
use crate::ui::UiScope;

use super::callback::{EventCallback, NodeContext, PreparedEvent};
use super::contract::{EntitySource, Event, Initialization};
use super::runtime::{RuntimeInstallError, prepare_shared_callback};

#[doc(hidden)]
pub struct Initialize;

impl Event for Initialize {
    type Route = Initialization;
    type Source = EntitySource;
    type Options = ();
}

#[doc(hidden)]
pub type PreparedAttach = PreparedEvent<Initialize, NodeContext>;

#[doc(hidden)]
pub enum AttachDefinition {
    Callback(fn(&mut World) -> Result<PreparedAttach, RuntimeInstallError>),
    Composition(fn(&mut UiScope<'_>)),
}

enum AttachState {
    Pending(fn(&mut World) -> Result<PreparedAttach, RuntimeInstallError>),
    Ready(PreparedAttach),
    Failed,
}

#[derive(Clone)]
pub(crate) struct ViewAttach(Rc<RefCell<AttachState>>);

#[derive(Clone)]
pub(crate) enum Attachment {
    Callback(ViewAttach),
    Composition(fn(&mut UiScope<'_>)),
}

impl From<AttachDefinition> for Attachment {
    fn from(definition: AttachDefinition) -> Self {
        match definition {
            AttachDefinition::Callback(factory) => Self::Callback(ViewAttach(Rc::new(
                RefCell::new(AttachState::Pending(factory)),
            ))),
            AttachDefinition::Composition(compose) => Self::Composition(compose),
        }
    }
}

impl Attachment {
    pub(crate) fn invoke(&self, world: &mut World, entity: Entity) -> bool {
        if !world.is_alive(entity) {
            return false;
        }
        match self {
            Self::Composition(compose) => {
                let _ = crate::ui::id::with_widget_batch(world, entity, |world| {
                    compose(&mut UiScope::new(world, entity));
                    Ok::<(), ::core::convert::Infallible>(())
                });
                super::runtime::observe_focus(world);
                world.is_alive(entity)
            }
            Self::Callback(callback) => callback.invoke(world, entity),
        }
    }
}

impl ViewAttach {
    fn invoke(&self, world: &mut World, entity: Entity) -> bool {
        let factory = match &*self.0.borrow() {
            AttachState::Pending(factory) => Some(*factory),
            _ => None,
        };
        if let Some(factory) = factory {
            *self.0.borrow_mut() = AttachState::Failed;
            match factory(world) {
                Ok(prepared) => *self.0.borrow_mut() = AttachState::Ready(prepared),
                Err(error) => {
                    crate::warn!(target: "mirui::event::install", "View attachment skipped: {:?}", error);
                }
            }
        }
        let prepared = match &*self.0.borrow() {
            AttachState::Ready(prepared) => prepared.clone(),
            _ => return false,
        };
        match prepared.invoke(world, &Initialize, entity) {
            Ok(Some(())) => true,
            Ok(None) => false,
            Err(error) => {
                crate::warn!(target: "mirui::event::attach", "View attachment skipped: {:?}", error);
                false
            }
        }
    }
}

#[doc(hidden)]
pub fn prepare_attach(
    world: &mut World,
    callback: EventCallback<Initialize, NodeContext>,
) -> Result<PreparedAttach, RuntimeInstallError> {
    prepare_shared_callback(world, callback)
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/view_attach.rs"]
mod tests;

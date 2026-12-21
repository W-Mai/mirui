use crate::ecs::payload::PayloadRequirements;
use crate::ecs::{CommandCapacity, CommandError};

use super::contract::{Event, EventRoute};
use super::notification::{NotificationCapacity, NotificationError};

/// Application-wide storage requirements for event callbacks and notifications.
///
/// Notification counts describe combined storage requirements, not individual runtime quotas. A nonzero notification requirement needs an explicit flush limit.
/// [`Default`] supplies the bounded UI preset used by [`crate::app::App`]; [`Self::new`] starts an explicit declaration without that preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventCapacity {
    notifications: Option<NotificationRequirements>,
    commands: Option<CommandCapacity>,
    flush_limit: Option<usize>,
    error: Option<EventCapacityError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NotificationRequirements {
    records: usize,
    payload: PayloadRequirements,
}

impl EventCapacity {
    /// Declare no business notification or callback command requirements.
    pub const fn new() -> Self {
        Self {
            notifications: None,
            commands: None,
            flush_limit: None,
            error: None,
        }
    }

    /// Add pending notifications of one payload type to the storage requirements.
    pub const fn notifications<E>(mut self, count: usize) -> Self
    where
        E: Event,
        E::Route: EventRoute<Decision = ()>,
    {
        if self.error.is_some() {
            return self;
        }
        let requirements = match self.notifications {
            Some(requirements) => requirements,
            None => NotificationRequirements {
                records: 0,
                payload: PayloadRequirements::new(),
            },
        };
        let Some(records) = requirements.records.checked_add(count) else {
            self.error = Some(EventCapacityError::SizeOverflow);
            return self;
        };
        let Some(payload) = requirements.payload.include::<E>(count) else {
            self.error = Some(EventCapacityError::SizeOverflow);
            return self;
        };
        if payload.limits().is_none() {
            self.error = Some(EventCapacityError::SizeOverflow);
            return self;
        }
        self.notifications = Some(NotificationRequirements { records, payload });
        self
    }

    /// Set the command requirements used by event callbacks.
    pub const fn commands(mut self, capacity: CommandCapacity) -> Self {
        if self.error.is_none() {
            match capacity.validate() {
                Ok(()) => self.commands = Some(capacity),
                Err(error) => self.error = Some(EventCapacityError::Command(error)),
            }
        }
        self
    }

    /// Set the maximum number of business notifications delivered by one outer flush.
    pub const fn flush_limit(mut self, limit: usize) -> Self {
        if self.error.is_none() {
            self.flush_limit = Some(limit);
        }
        self
    }

    pub(crate) const fn resolve(self) -> Result<EventLimits, EventCapacityError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let notifications = match self.notifications {
            Some(requirements) => {
                if requirements.records > 0 && self.flush_limit.is_none() {
                    return Err(EventCapacityError::MissingFlushLimit);
                }
                let Some((payload_bytes, payload_alignment)) = requirements.payload.limits() else {
                    return Err(EventCapacityError::SizeOverflow);
                };
                Some(NotificationCapacity {
                    records: requirements.records,
                    payload_bytes,
                    payload_alignment,
                })
            }
            None => None,
        };
        Ok(EventLimits {
            notifications,
            commands: self.commands,
            flush_limit: self.flush_limit,
        })
    }
}

impl Default for EventCapacity {
    /// 8 notification records per buffer, 5 commands per callback, and 16 deliveries per flush. Payload storage includes clipboard completion, focus changes, theme and transform updates, editor insertions, and a text-input request.
    fn default() -> Self {
        Self::new()
            .notifications::<crate::ui::clipboard::ClipboardFinished>(8)
            .commands(
                CommandCapacity::new()
                    .set_theme(1)
                    .set::<crate::ui::property::prop::Transform>(1)
                    .insert::<crate::ui::widgets::TextEditing>(1)
                    .insert::<crate::ui::widgets::TextInput>(1)
                    .text_input(1),
            )
            .flush_limit(16)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EventLimits {
    pub(crate) notifications: Option<NotificationCapacity>,
    pub(crate) commands: Option<CommandCapacity>,
    pub(crate) flush_limit: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Rejected event requirements or a failure to reserve notification storage.
pub enum EventCapacityError {
    SizeOverflow,
    MissingFlushLimit,
    Command(CommandError),
    Storage(NotificationError),
    FrozenConfiguration,
    ForeignOwner,
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/capacity.rs"]
mod tests;

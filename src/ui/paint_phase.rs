//! Hooks that run around the paint phase of a frame.
//!
//! The paint walk borrows the [`World`] immutably, so state a paint callback
//! must change (an interpreter's runtime, a cache) cannot be reached through
//! it. A [`PaintPhaseHost`] moves such state where `&World` can reach it
//! before the walk, for instance into a `RefCell` resource, and moves it back
//! after. Any extension may install one; mirui itself names none.

use alloc::vec::Vec;
use core::any::TypeId;

use crate::ecs::World;

/// Code that runs around the paint phase of every frame.
///
/// [`before_paint`](Self::before_paint) runs with the World once a frame is
/// about to paint, after layout; [`after_paint`](Self::after_paint) runs once
/// the walk has ended, whether it painted or failed. Hosts run in install
/// order before the walk and in reverse order after it. A frame that does
/// not reach the paint walk calls neither.
///
/// Neither hook may allocate per frame, and neither may change what the
/// frame paints: dirty state, layout and the widget tree are settled by then.
pub trait PaintPhaseHost: 'static {
    /// Prepare for the paint walk.
    fn before_paint(world: &mut World);
    /// Undo what [`before_paint`](Self::before_paint) did.
    fn after_paint(world: &mut World);
}

#[derive(Clone, Copy)]
struct Hook {
    host: TypeId,
    before: fn(&mut World),
    after: fn(&mut World),
}

/// The installed [`PaintPhaseHost`]s, a World resource.
#[derive(Default)]
pub struct PaintPhaseHosts {
    hooks: Vec<Hook>,
}

impl PaintPhaseHosts {
    /// Install `H`; installing it again changes nothing.
    pub fn install<H: PaintPhaseHost>(world: &mut World) {
        let hook = Hook {
            host: TypeId::of::<H>(),
            before: H::before_paint,
            after: H::after_paint,
        };
        if world.resource::<Self>().is_none() {
            world.insert_resource(Self::default());
        }
        let hosts = world.resource_mut::<Self>().expect("inserted above");
        if !hosts.hooks.iter().any(|h| h.host == hook.host) {
            hosts.hooks.push(hook);
        }
    }

    /// Remove `H`; returns whether it was installed.
    pub fn uninstall<H: PaintPhaseHost>(world: &mut World) -> bool {
        let Some(hosts) = world.resource_mut::<Self>() else {
            return false;
        };
        let before = hosts.hooks.len();
        hosts.hooks.retain(|h| h.host != TypeId::of::<H>());
        hosts.hooks.len() != before
    }

    fn hook(world: &World, index: usize) -> Option<Hook> {
        world.resource::<Self>()?.hooks.get(index).copied()
    }

    fn len(world: &World) -> usize {
        world
            .resource::<Self>()
            .map_or(0, |hosts| hosts.hooks.len())
    }

    pub(crate) fn before_paint(world: &mut World) {
        for index in 0..Self::len(world) {
            if let Some(hook) = Self::hook(world, index) {
                (hook.before)(world);
            }
        }
    }

    pub(crate) fn after_paint(world: &mut World) {
        for index in (0..Self::len(world)).rev() {
            if let Some(hook) = Self::hook(world, index) {
                (hook.after)(world);
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/paint_phase.rs"]
mod tests;

/// Marker that hides the entity (and its descendants) from layout,
/// rendering, and hit-test, and defers display-only reactive bindings
/// (`BindingRole::Display`) within the hidden subtree until `Hidden` is
/// removed. Toggle by inserting / removing.
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct Hidden;

impl crate::ecs::Component for Hidden {}

/// Marks a widget as an eligible pointer hit-test target.
///
/// Layout and clipping still traverse widgets without this marker; only the
/// deepest marked widget under the pointer becomes the event target.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HitTarget;
impl crate::ecs::Component for HitTarget {}

/// Opts an input target into hover and press visual state.
///
/// Event delegation and visual feedback are separate: layout containers may
/// receive gestures through [`HitTarget`] without changing their appearance.
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Default)]
pub struct InteractionFeedback;

/// Marker that excludes the entity from hit-test only — layout and
/// rendering still apply. Use for visual overlays (cursor, debug grids,
/// drag ghosts) that must be drawn but should never intercept input.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Default)]
pub struct IgnoreHitTest;

impl crate::ecs::Component for IgnoreHitTest {}

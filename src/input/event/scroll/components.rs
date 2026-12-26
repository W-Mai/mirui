use crate::types::Fixed;

/// Scroll direction
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ScrollAxis {
    #[default]
    Vertical,
    Horizontal,
    Both,
}

/// Controls whether a pointer drag may be claimed by an ancestor scroller.
///
/// The nearest non-`Auto` value between the hit widget and the scroller wins.
/// Wheel and rotary input are unaffected.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TouchAction {
    /// Defer to the nearest ancestor with an explicit policy.
    #[default]
    Auto,
    /// Keep both drag axes available to the widget.
    None,
    /// Allow horizontal scrolling while keeping vertical drags for the widget.
    PanX,
    /// Allow vertical scrolling while keeping horizontal drags for the widget.
    PanY,
}
impl crate::ecs::Component for TouchAction {}

impl TouchAction {
    pub(crate) const fn allows_scroll(self, axis: ScrollAxis) -> bool {
        matches!(
            (self, axis),
            (Self::Auto, _)
                | (Self::PanX, ScrollAxis::Horizontal)
                | (Self::PanY, ScrollAxis::Vertical)
        )
    }
}

/// Scroll offset component — any widget with this becomes scrollable
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollOffset {
    pub x: Fixed,
    pub y: Fixed,
}

impl crate::ecs::Component for ScrollOffset {}

impl ScrollOffset {
    // A position may be removed and remounted without a layout pass or
    // an event observation in between. Raw worlds may not track lifetimes.
    pub(super) fn generation(world: &crate::ecs::World, entity: crate::ecs::Entity) -> u64 {
        world
            .component_generation(entity, core::any::TypeId::of::<Self>())
            .unwrap_or(0)
    }
}

/// Attach to any widget to make it scrollable. A missing [`ScrollOffset`]
/// starts at zero. An explicit position takes precedence in either order.
///
/// Removing the policy leaves the position in effect. Removing the position
/// stops scrolling until an offset or policy is mounted again.
///
/// A zero content dimension derives that extent from the widget's retained
/// descendants. Virtualized content can provide an explicit dimension.
#[mirui::native(component)]
#[crate::component(requires(ScrollOffset))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollConfig {
    pub direction: ScrollAxis,
    /// Allow edge stretch and rebound on axes whose content exceeds the viewport.
    pub elastic: bool,
    /// Allow built-in keyboard scrolling (`Arrow*`, `PageUp`/`PageDown`, `Home`/`End`) when focused.
    /// Widgets that manage their own keyboard navigation (e.g. editors or modal canvases) set this to `false`.
    pub keyboard: bool,
    pub content_height: Fixed,
    pub content_width: Fixed,
    /// Motion for programmatic positioning. Pointer and wheel physics are unaffected.
    pub transition: Option<crate::anim::Transition>,
}

#[mirui::native]
impl Default for ScrollConfig {
    fn default() -> Self {
        Self {
            direction: ScrollAxis::Vertical,
            elastic: true,
            keyboard: true,
            content_height: Fixed::ZERO,
            content_width: Fixed::ZERO,
            transition: None,
        }
    }
}

impl ScrollConfig {
    /// Animate programmatic scroll requests using an existing tween or spring configuration.
    pub fn with_transition(mut self, transition: impl Into<crate::anim::Transition>) -> Self {
        self.transition = Some(transition.into());
        self
    }
}

crate::types::wire_mirror!(
    TouchAction = mirui_schema::input::TouchAction {
        Auto,
        None,
        PanX,
        PanY
    }
);
crate::types::wire_mirror!(
    ScrollAxis = mirui_schema::input::ScrollAxis {
        Vertical,
        Horizontal,
        Both
    }
);

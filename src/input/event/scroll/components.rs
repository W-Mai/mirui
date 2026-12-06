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

/// Scroll configuration.
///
/// A zero content dimension derives that extent from the widget's retained
/// descendants. Virtualized content can provide an explicit dimension.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollConfig {
    pub direction: ScrollAxis,
    pub elastic: bool,
    pub content_height: Fixed,
    pub content_width: Fixed,
    /// Motion for programmatic positioning. Pointer and wheel physics are unaffected.
    pub transition: Option<crate::anim::Transition>,
}

impl crate::ecs::Component for ScrollConfig {}

#[mirui::native]
impl Default for ScrollConfig {
    fn default() -> Self {
        Self {
            direction: ScrollAxis::Vertical,
            elastic: true,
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

//! System-level display orientation, coordinate transforms, and reactive rotation control.
//!
//! All geometry transforms on [`DisplayRotation`] are pure integer / [`Fixed`]
//! `const` or zero-allocation helpers shared across core `App`, software/GPU
//! surfaces, embedded display drivers, touch input un-rotation, and `mirui-live`.

use alloc::rc::Rc;
use core::cell::Cell;

use super::SafeAreaInsets;
use crate::core::reactive::Signal;
use crate::types::{Fixed, PhysicalRect};

/// Clockwise rotation of the logical UI coordinate space relative to the
/// physical display panel.
///
/// - [`DisplayInfo`][super::DisplayInfo] always reports **post-rotation logical
///   dimensions** (width and height swapped on [`Deg90`][Self::Deg90] and
///   [`Deg270`][Self::Deg270]).
/// - [`Surface::physical_size`][super::Surface::physical_size] reports the
///   backing render-target dimensions matching `DisplayInfo`, so renderers
///   always paint axis-aligned upright content.
/// - [`Self::rotate_safe_area`] maps physical panel safe-area insets into the
///   rotated logical frame.
/// - [`Self::unrotate_point`] maps physical touch/pointer coordinates into
///   rotated logical UI space.
/// - [`Self::rotate_physical_rect`] maps upright logical-buffer dirty rects into
///   physical panel coordinates for flush-time hardware or CPU rotation.
#[mirui::native]
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DisplayRotation {
    #[default]
    Deg0 = 0,
    Deg90 = 1,
    Deg180 = 2,
    Deg270 = 3,
}

const fn clip_physical_rect(rect: PhysicalRect, max_w: u16, max_h: u16) -> Option<PhysicalRect> {
    if rect.is_empty() || max_w == 0 || max_h == 0 {
        return None;
    }
    let x0 = rect.x();
    let y0 = rect.y();
    if x0 >= max_w || y0 >= max_h {
        return None;
    }
    let rx1 = rect.x().saturating_add(rect.width());
    let ry1 = rect.y().saturating_add(rect.height());
    let x1 = if rx1 < max_w { rx1 } else { max_w };
    let y1 = if ry1 < max_h { ry1 } else { max_h };
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    PhysicalRect::new(x0, y0, x1 - x0, y1 - y0)
}

impl DisplayRotation {
    /// Convert a wire / serialized byte (`0..=3`) into a [`DisplayRotation`].
    #[inline]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Deg0),
            1 => Some(Self::Deg90),
            2 => Some(Self::Deg180),
            3 => Some(Self::Deg270),
            _ => None,
        }
    }

    /// Map a discrete upright buffer pixel `(lx, ly)` in rotated size
    /// `(rotate_size(panel_w, panel_h))` to its physical panel pixel `(px, py)`
    /// in `(panel_w, panel_h)`.
    ///
    /// Returns `None` if `(panel_w, panel_h)` has a zero dimension or `(lx, ly)`
    /// lies outside the rotated bounds.
    #[inline]
    pub const fn rotate_pixel(
        self,
        lx: u16,
        ly: u16,
        panel_w: u16,
        panel_h: u16,
    ) -> Option<(u16, u16)> {
        if panel_w == 0 || panel_h == 0 {
            return None;
        }
        let (lw, lh) = self.rotate_size(panel_w, panel_h);
        if lx >= lw || ly >= lh {
            return None;
        }
        let out = match self {
            Self::Deg0 => (lx, ly),
            Self::Deg90 => (panel_w - 1 - ly, lx),
            Self::Deg180 => (panel_w - 1 - lx, panel_h - 1 - ly),
            Self::Deg270 => (ly, panel_h - 1 - lx),
        };
        Some(out)
    }

    /// Map a physical panel pixel `(px, py)` in `(panel_w, panel_h)` back into
    /// upright rotated buffer coordinates `(lx, ly)`.
    #[inline]
    pub const fn unrotate_pixel(
        self,
        px: u16,
        py: u16,
        panel_w: u16,
        panel_h: u16,
    ) -> Option<(u16, u16)> {
        if panel_w == 0 || panel_h == 0 || px >= panel_w || py >= panel_h {
            return None;
        }
        let out = match self {
            Self::Deg0 => (px, py),
            Self::Deg90 => (py, panel_w - 1 - px),
            Self::Deg180 => (panel_w - 1 - px, panel_h - 1 - py),
            Self::Deg270 => (panel_h - 1 - py, px),
        };
        Some(out)
    }

    /// Transform a dirty rectangle in upright backing-buffer coordinates (size
    /// `self.rotate_size(panel_w, panel_h)`) into physical panel coordinates
    /// (size `(panel_w, panel_h)`).
    ///
    /// Clips against the upright buffer bounds first and returns `None` when the
    /// clipped region is empty.
    #[inline]
    pub const fn rotate_physical_rect(
        self,
        rect: PhysicalRect,
        panel_w: u16,
        panel_h: u16,
    ) -> Option<PhysicalRect> {
        if panel_w == 0 || panel_h == 0 || rect.is_empty() {
            return None;
        }
        let (lw, lh) = self.rotate_size(panel_w, panel_h);
        let Some(clipped) = clip_physical_rect(rect, lw, lh) else {
            return None;
        };
        let x = clipped.x();
        let y = clipped.y();
        let w = clipped.width();
        let h = clipped.height();
        match self {
            Self::Deg0 => Some(clipped),
            Self::Deg90 => PhysicalRect::new(panel_w - (y + h), x, h, w),
            Self::Deg180 => PhysicalRect::new(panel_w - (x + w), panel_h - (y + h), w, h),
            Self::Deg270 => PhysicalRect::new(y, panel_h - (x + w), h, w),
        }
    }

    /// Inverse of [`Self::rotate_physical_rect`]: transform a physical panel
    /// rectangle (size `(panel_w, panel_h)`) into upright backing-buffer
    /// coordinates (size `self.rotate_size(panel_w, panel_h)`).
    #[inline]
    pub const fn unrotate_physical_rect(
        self,
        rect: PhysicalRect,
        panel_w: u16,
        panel_h: u16,
    ) -> Option<PhysicalRect> {
        if panel_w == 0 || panel_h == 0 || rect.is_empty() {
            return None;
        }
        let Some(clipped) = clip_physical_rect(rect, panel_w, panel_h) else {
            return None;
        };
        let x = clipped.x();
        let y = clipped.y();
        let w = clipped.width();
        let h = clipped.height();
        match self {
            Self::Deg0 => Some(clipped),
            Self::Deg90 => PhysicalRect::new(y, panel_w - (x + w), h, w),
            Self::Deg180 => PhysicalRect::new(panel_w - (x + w), panel_h - (y + h), w, h),
            Self::Deg270 => PhysicalRect::new(panel_h - (y + h), x, h, w),
        }
    }
}

#[mirui::native]
impl DisplayRotation {
    /// Clockwise angle in degrees (`0`, `90`, `180`, or `270`).
    #[inline]
    pub const fn degrees(self) -> u16 {
        match self {
            Self::Deg0 => 0,
            Self::Deg90 => 90,
            Self::Deg180 => 180,
            Self::Deg270 => 270,
        }
    }

    /// Returns `true` when width and height axes are swapped (`90°` or `270°`).
    #[inline]
    pub const fn is_transposed(self) -> bool {
        matches!(self, Self::Deg90 | Self::Deg270)
    }

    /// Rotate an additional 90° clockwise.
    #[inline]
    pub const fn cw(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg90,
            Self::Deg90 => Self::Deg180,
            Self::Deg180 => Self::Deg270,
            Self::Deg270 => Self::Deg0,
        }
    }

    /// Rotate an additional 90° counter-clockwise.
    #[inline]
    pub const fn ccw(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg270,
            Self::Deg90 => Self::Deg0,
            Self::Deg180 => Self::Deg90,
            Self::Deg270 => Self::Deg180,
        }
    }

    /// Rotate by 180°.
    #[inline]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg180,
            Self::Deg90 => Self::Deg270,
            Self::Deg180 => Self::Deg0,
            Self::Deg270 => Self::Deg90,
        }
    }

    /// Post-rotation dimensions for a panel with unrotated size `(width, height)`.
    #[inline]
    pub const fn rotate_size(self, width: u16, height: u16) -> (u16, u16) {
        if self.is_transposed() {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// Permute unrotated physical safe-area insets into the rotated logical frame.
    #[inline]
    pub const fn rotate_safe_area(self, insets: SafeAreaInsets) -> SafeAreaInsets {
        match self {
            Self::Deg0 => insets,
            Self::Deg90 => SafeAreaInsets {
                top: insets.right,
                right: insets.bottom,
                bottom: insets.left,
                left: insets.top,
            },
            Self::Deg180 => SafeAreaInsets {
                top: insets.bottom,
                right: insets.left,
                bottom: insets.top,
                left: insets.right,
            },
            Self::Deg270 => SafeAreaInsets {
                top: insets.left,
                right: insets.top,
                bottom: insets.right,
                left: insets.bottom,
            },
        }
    }

    /// Map a physical touch/pointer point `(phys_x, phys_y)` on an unrotated
    /// panel of size `(panel_w, panel_h)` into upright rotated coordinates.
    #[inline]
    pub fn unrotate_point(
        self,
        phys_x: Fixed,
        phys_y: Fixed,
        panel_w: Fixed,
        panel_h: Fixed,
    ) -> (Fixed, Fixed) {
        match self {
            Self::Deg0 => (phys_x, phys_y),
            Self::Deg90 => (phys_y, panel_w - phys_x),
            Self::Deg180 => (panel_w - phys_x, panel_h - phys_y),
            Self::Deg270 => (panel_h - phys_y, phys_x),
        }
    }
}

/// Reactive display rotation published by [`App`][crate::app::App].
///
/// Updates automatically whenever [`Surface::display_rotation`][super::Surface::display_rotation]
/// changes so `#[compose]` views can subscribe via `res!(DisplayRotationSignal).get()`.
#[mirui::native(opaque, resource)]
#[derive(Clone)]
pub struct DisplayRotationSignal(Signal<DisplayRotation>);

impl Default for DisplayRotationSignal {
    fn default() -> Self {
        Self::new(DisplayRotation::Deg0)
    }
}

#[mirui::native]
impl DisplayRotationSignal {
    pub(crate) fn new(initial: DisplayRotation) -> Self {
        Self(Signal::new(initial))
    }

    /// Read the current display rotation and subscribe the active reactive owner.
    pub fn get(&self) -> DisplayRotation {
        self.0.get()
    }

    /// Read the current display rotation without creating a reactive dependency.
    pub fn get_untracked(&self) -> DisplayRotation {
        self.0.get_untracked()
    }

    pub(crate) fn publish(&self, next: DisplayRotation) -> bool {
        if self.0.get_untracked() == next {
            return false;
        }
        self.0.set(next);
        true
    }
}

/// Error reported when a host display rotation request cannot be applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayRotationError {
    Unavailable,
    UnsupportedAngle,
    Backend,
}

/// Actual display rotation and status of the latest pending request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayRotationState {
    pub actual: DisplayRotation,
    pub requested: Option<DisplayRotation>,
    pub error: Option<DisplayRotationError>,
    pub available: bool,
}

/// Opaque request handed to the owning display host for execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayRotationRequest {
    generation: u64,
    rotation: DisplayRotation,
}

impl DisplayRotationRequest {
    #[inline]
    pub const fn rotation(self) -> DisplayRotation {
        self.rotation
    }
}

struct Shared {
    state: Signal<DisplayRotationState>,
    pending: Cell<Option<DisplayRotationRequest>>,
    generation: Cell<u64>,
    alive: Cell<bool>,
}

impl Shared {
    fn publish(&self, state: DisplayRotationState) {
        if self.state.get_untracked() != state {
            self.state.set(state);
        }
    }
}

/// Cloneable controller for requesting runtime display rotation changes.
#[derive(Clone)]
pub struct DisplayRotationControl(Rc<Shared>);

impl DisplayRotationControl {
    /// Request a new [`DisplayRotation`]. Acceptance does not confirm the
    /// rotation until the owning host completes it.
    pub fn request_rotation(&self, rotation: DisplayRotation) -> Result<(), DisplayRotationError> {
        if !self.0.alive.get() {
            return Err(DisplayRotationError::Unavailable);
        }
        let mut state = self.0.state.get_untracked();
        if state.requested == Some(rotation) {
            return Ok(());
        }
        let generation = self.0.generation.get().wrapping_add(1);
        self.0.generation.set(generation);
        state.error = None;
        if state.actual == rotation && state.requested.is_none() {
            self.0.pending.set(None);
            state.requested = None;
        } else {
            self.0.pending.set(Some(DisplayRotationRequest {
                generation,
                rotation,
            }));
            state.requested = Some(rotation);
        }
        self.0.publish(state);
        Ok(())
    }

    /// Observe actual rotation, pending request, and host rejection reactively.
    pub fn state(&self) -> DisplayRotationState {
        let mut state = self.0.state.get();
        if !self.0.alive.get() {
            state.available = false;
            state.requested = None;
            state.error = Some(DisplayRotationError::Unavailable);
        }
        state
    }

    /// Observe rotation state without subscribing the active reactive owner.
    pub fn state_untracked(&self) -> DisplayRotationState {
        let mut state = self.0.state.get_untracked();
        if !self.0.alive.get() {
            state.available = false;
            state.requested = None;
            state.error = Some(DisplayRotationError::Unavailable);
        }
        state
    }
}

/// Owner-thread endpoint for a rotatable [`Surface`][super::Surface].
pub struct DisplayRotationHost(Rc<Shared>);

impl DisplayRotationHost {
    pub fn new(initial: DisplayRotation) -> Self {
        Self(Rc::new(Shared {
            state: Signal::new(DisplayRotationState {
                actual: initial,
                requested: None,
                error: None,
                available: true,
            }),
            pending: Cell::new(None),
            generation: Cell::new(0),
            alive: Cell::new(true),
        }))
    }

    pub fn control(&self) -> DisplayRotationControl {
        DisplayRotationControl(self.0.clone())
    }

    /// Take the latest pending rotation request once.
    pub fn take_request(&self) -> Option<DisplayRotationRequest> {
        self.0.pending.take()
    }

    /// Publish an externally triggered orientation change (e.g. OS or IMU rotation).
    pub fn observe_rotation(&self, rotation: DisplayRotation) {
        let mut state = self.0.state.get_untracked();
        state.actual = rotation;
        self.0.publish(state);
    }

    /// Complete an executed request; superseded completions are ignored.
    pub fn complete(
        &self,
        request: DisplayRotationRequest,
        result: Result<DisplayRotation, DisplayRotationError>,
    ) {
        if request.generation != self.0.generation.get() {
            return;
        }
        let mut state = self.0.state.get_untracked();
        if state.requested != Some(request.rotation) {
            return;
        }
        self.0.pending.set(None);
        state.requested = None;
        state.error = match result {
            Ok(actual) => {
                state.actual = actual;
                (request.rotation != actual).then_some(DisplayRotationError::UnsupportedAngle)
            }
            Err(error) => Some(error),
        };
        self.0.publish(state);
    }
}

impl Drop for DisplayRotationHost {
    fn drop(&mut self) {
        self.0.alive.set(false);
        self.0.pending.set(None);
    }
}

/// Deferred `World` resource inserted by `commands.set_display_rotation(...)`
/// and committed by [`crate::app::App`] at the next frame boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PendingDisplayRotation(pub(crate) DisplayRotation);

#[mirui::native(name = "rotation")]
impl crate::ecs::commands::DeferredCommands<'_> {
    /// Request a system-level display rotation applied at the next frame boundary.
    pub fn set_display_rotation(&mut self, rotation: DisplayRotation) {
        self.insert_resource(PendingDisplayRotation(rotation));
    }
}

impl crate::ecs::CommandCapacity {
    /// Reserve a deferred display rotation request (`commands.set_display_rotation(...)`).
    pub const fn set_display_rotation(self) -> Self {
        self.insert_resource::<PendingDisplayRotation>(1)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/rotation.rs"]
mod tests;

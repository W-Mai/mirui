use core::ops::Range;

use crate::ecs::World;
use crate::render::path::{Path, PathCmd, PathId, PathRevision, PathStore, PathStoreError};
use crate::types::Fixed;
#[cfg(test)]
use crate::types::fixed::{from_textflow, to_textflow};
#[cfg(test)]
use crate::ui::dirty::Dirty;

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PathDirection {
    #[default]
    Forward,
    Reverse,
}

// Share one discriminant so the layout reference fits the existing 32-bit
// component and placement cache key. All fixed-point values remain valid.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PathLimits {
    Natural,
    End(Fixed),
    Seam(Fixed),
    Both { end: Fixed, seam: Fixed },
}

#[crate::component]
#[mirui::native(opaque, component(builders))]
#[derive(Clone, Copy)]
pub struct TextPath {
    pub(super) layout: &'static super::baseline::PathLayout,
    path: PathId,
    subpath: u16,
    start: Fixed,
    limits: PathLimits,
    offset: Fixed,
    direction: PathDirection,
}

impl core::fmt::Debug for TextPath {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TextPath")
            .field("path", &self.path)
            .field("subpath", &self.subpath)
            .field("start", &self.start)
            .field("end", &self.end())
            .field("offset", &self.offset)
            .field("direction", &self.direction)
            .field("seam", &self.seam())
            .finish()
    }
}

impl PartialEq for TextPath {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.subpath == other.subpath
            && self.start == other.start
            && self.limits == other.limits
            && self.offset == other.offset
            && self.direction == other.direction
    }
}

impl Eq for TextPath {}

#[mirui::native(builders)]
impl TextPath {
    pub const fn new(path: PathId) -> Self {
        Self {
            path,
            layout: &super::baseline::PATH_LAYOUT,
            subpath: 0,
            start: Fixed::ZERO,
            limits: PathLimits::Natural,
            offset: Fixed::ZERO,
            direction: PathDirection::Forward,
        }
    }
}

#[mirui::native]
impl TextPath {
    pub const fn path(&self) -> PathId {
        self.path
    }

    pub const fn subpath(&self) -> u16 {
        self.subpath
    }

    pub const fn start(&self) -> Fixed {
        self.start
    }

    pub const fn end(&self) -> Option<Fixed> {
        match self.limits {
            PathLimits::End(end) | PathLimits::Both { end, .. } => Some(end),
            _ => None,
        }
    }

    pub const fn offset(&self) -> Fixed {
        self.offset
    }

    pub const fn direction(&self) -> PathDirection {
        self.direction
    }

    pub const fn seam(&self) -> Option<Fixed> {
        match self.limits {
            PathLimits::Seam(seam) | PathLimits::Both { seam, .. } => Some(seam),
            _ => None,
        }
    }

    pub const fn with_subpath(mut self, subpath: u16) -> Self {
        self.subpath = subpath;
        self
    }

    pub const fn with_range(mut self, range: Range<Fixed>) -> Self {
        self.start = range.start;
        self.limits = match self.seam() {
            Some(seam) => PathLimits::Both {
                end: range.end,
                seam,
            },
            None => PathLimits::End(range.end),
        };
        self
    }

    pub const fn with_offset(mut self, offset: Fixed) -> Self {
        self.offset = offset;
        self
    }

    /// Selects a fixed-width window whose origin advances along the path.
    pub fn with_window(mut self, offset: Fixed, extent: Fixed) -> Self {
        self.offset = offset;
        self.with_range(Fixed::ZERO..offset + extent)
    }

    pub const fn with_direction(mut self, direction: PathDirection) -> Self {
        self.direction = direction;
        self
    }

    pub const fn with_seam(mut self, seam: Fixed) -> Self {
        self.limits = match self.end() {
            Some(end) => PathLimits::Both { end, seam },
            None => PathLimits::Seam(seam),
        };
        self
    }
}

#[mirui::native]
impl From<PathId> for TextPath {
    fn from(path: PathId) -> Self {
        Self::new(path)
    }
}

#[cfg(test)]
pub(crate) fn layout_width(
    world: &World,
    text_path: TextPath,
) -> Result<Fixed, crate::text::baseline::PathBaselineError> {
    use crate::text::TextGeometry;
    use crate::text::baseline::{DEFAULT_TOLERANCE, PathBaselineError};
    use crate::ui::outputs::Outputs;

    let store = world
        .resource::<PathStore>()
        .ok_or(PathBaselineError::Unavailable)?;
    let outputs = world
        .resource::<Outputs<TextGeometry>>()
        .ok_or(PathBaselineError::Unavailable)?;
    outputs
        .storage_mut()
        .paths
        .with(store, text_path, DEFAULT_TOLERANCE, |baseline| {
            let length = baseline.length();
            let end = text_path.end().unwrap_or(length);
            let start = to_textflow(text_path.start())
                .checked_add(to_textflow(text_path.offset()))
                .map(from_textflow)
                .ok_or(PathBaselineError::InvalidRange)?;
            if text_path.start() < Fixed::ZERO
                || text_path.offset() < Fixed::ZERO
                || end <= start
                || end > length
            {
                Err(PathBaselineError::InvalidRange)
            } else {
                Ok(end - start)
            }
        })?
}

pub(crate) struct TextPathSubscription {
    pub(crate) _inner: crate::render::path::PathSubscription,
}
impl crate::ecs::Component for TextPathSubscription {}

#[crate::event]
pub(crate) fn attach_text_path(
    entity: entity!(),
    paths: query!(TextPath, optional TextPathSubscription),
    store: res!(optional PathStore),
    commands: commands!(),
) {
    let Some((path, None)) = paths.get(entity) else {
        return;
    };
    if let Some(store) = store
        && let Some(inner) = store.subscribe_scoped(path.path(), entity, path.end().is_some())
    {
        commands.insert(entity, TextPathSubscription { _inner: inner });
    }
}

pub(crate) fn subscribe_text_path(world: &mut World, entity: crate::ecs::Entity, path: TextPath) {
    let owner = world.id();
    let subscription = world
        .resource_mut::<PathStore>()
        .and_then(|store| {
            store
                .subscribe(path.path(), owner, entity, path.end().is_some())
                .ok()
                .flatten()
        })
        .map(|inner| TextPathSubscription { _inner: inner });

    if let Some(subscription) = subscription {
        world.insert(entity, subscription);
    } else {
        world.remove::<TextPathSubscription>(entity);
    }
}

impl World {
    pub fn paths(&mut self) -> PathAccess<'_> {
        PathAccess::new(self)
    }
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathAccessError {
    StoreUnavailable,
    Store(PathStoreError),
}

impl From<PathStoreError> for PathAccessError {
    fn from(error: PathStoreError) -> Self {
        Self::Store(error)
    }
}

pub struct PathAccess<'a> {
    world: &'a mut World,
}

impl<'a> PathAccess<'a> {
    pub(crate) const fn new(world: &'a mut World) -> Self {
        Self { world }
    }

    pub fn insert_static(
        &mut self,
        commands: &'static [PathCmd],
    ) -> Result<PathId, PathAccessError> {
        self.store()?.insert_static(commands).map_err(Into::into)
    }

    pub fn insert(&mut self, path: Path) -> Result<PathId, PathAccessError> {
        self.store()?.insert(path).map_err(Into::into)
    }

    pub fn with<R>(
        &self,
        id: PathId,
        inspect: impl FnOnce(&Path) -> R,
    ) -> Result<R, PathAccessError> {
        self.world
            .resource::<PathStore>()
            .ok_or(PathAccessError::StoreUnavailable)?
            .with(id, inspect)
            .map_err(Into::into)
    }

    pub fn edit<R>(
        &mut self,
        id: PathId,
        edit: impl FnOnce(&mut Path) -> R,
    ) -> Result<R, PathAccessError> {
        self.store()?.edit(id, edit).map_err(Into::into)
    }

    pub fn revision(&self, id: PathId) -> Result<Option<PathRevision>, PathAccessError> {
        self.world
            .resource::<PathStore>()
            .ok_or(PathAccessError::StoreUnavailable)?
            .revision(id)
            .map_err(Into::into)
    }

    pub fn remove(&mut self, id: PathId) -> Result<Path, PathAccessError> {
        self.store()?.remove(id).map_err(Into::into)
    }

    fn store(&mut self) -> Result<&mut PathStore, PathAccessError> {
        self.world
            .resource_mut::<PathStore>()
            .ok_or(PathAccessError::StoreUnavailable)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/text/path.rs"]
mod tests;

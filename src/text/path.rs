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
mod tests {
    use super::*;

    #[test]
    fn path_id_short_form_uses_documented_defaults() {
        let mut store = PathStore::new(1).unwrap();
        let id = store.insert(Path::new()).unwrap();
        let path = TextPath::from(id);

        assert_eq!(path.path(), id);
        assert_eq!(path.subpath(), 0);
        assert_eq!(path.start(), Fixed::ZERO);
        assert_eq!(path.end(), None);
        assert_eq!(path.offset(), Fixed::ZERO);
        assert_eq!(path.direction(), PathDirection::Forward);
        assert_eq!(path.seam(), None);
    }

    #[test]
    fn range_and_seam_can_be_set_and_replaced_independently() {
        let mut store = PathStore::new(1).unwrap();
        let id = store.insert(Path::new()).unwrap();
        let path = TextPath::new(id);
        let start = Fixed::from_int(1);
        let end = Fixed::from_int(8);
        let seam = Fixed::ZERO;
        let range_only = path.with_range(start..end);
        let seam_only = path.with_seam(seam);
        assert_eq!((range_only.end(), range_only.seam()), (Some(end), None));
        assert_eq!((seam_only.end(), seam_only.seam()), (None, Some(seam)));
        let both = range_only.with_seam(seam);
        assert_eq!(both, seam_only.with_range(start..end));
        assert_ne!(both, range_only);
        assert_ne!(both, seam_only);
        let changed = both.with_seam(start).with_window(start, end);
        assert_eq!(changed.seam(), Some(start));
        assert_eq!(changed.start(), Fixed::ZERO);
        assert_eq!(changed.offset(), start);
        assert_eq!(changed.end(), Some(start + end));
        assert_eq!(
            changed.with_range(start..Fixed::ZERO).end(),
            Some(Fixed::ZERO)
        );
    }

    #[test]
    fn typed_attachment_scopes_path_subscriptions_to_the_current_app() {
        use crate::app::App;
        use crate::core::reactive::{current_world_id, flush_signal_dirty};
        use crate::ui::dirty::VisualDirty;
        use crate::ui::widgets::{Text, text};

        let mut first = App::headless(32, 32);
        let mut second = App::headless(32, 32);
        let mut nodes = alloc::vec::Vec::new();
        for app in [&mut first, &mut second] {
            let mut store = PathStore::new(1).unwrap();
            let path = store.insert(Path::new()).unwrap();
            app.add_resource(store);
            app.with_widget(text::view());
            let root = app.spawn_root().id();
            let node = app.compose(root, |tree| {
                tree.spawn((
                    Text::label("path"),
                    TextPath::new(path).with_range(Fixed::ZERO..Fixed::ONE),
                ))
            });
            assert!(app.world.has::<TextPathSubscription>(node));
            app.world.remove::<Dirty>(node);
            app.world.remove::<VisualDirty>(node);
            nodes.push((node, path));
        }
        assert_eq!(current_world_id(), None);
        first
            .world
            .resource_mut::<PathStore>()
            .unwrap()
            .edit(nodes[0].1, |_| {})
            .unwrap();
        flush_signal_dirty(&mut second.world);
        assert!(!second.world.has::<VisualDirty>(nodes[1].0));
        flush_signal_dirty(&mut first.world);
        assert!(first.world.has::<VisualDirty>(nodes[0].0));
        assert!(!first.world.has::<Dirty>(nodes[0].0));

        first.world.remove::<TextPathSubscription>(nodes[0].0);
        first.world.remove::<VisualDirty>(nodes[0].0);
        first
            .world
            .resource_mut::<PathStore>()
            .unwrap()
            .edit(nodes[0].1, |_| {})
            .unwrap();
        flush_signal_dirty(&mut first.world);
        assert!(!first.world.has::<VisualDirty>(nodes[0].0));
    }

    #[test]
    fn replacing_text_path_releases_the_old_subscription() {
        let mut world = World::new();
        world.insert_resource(PathStore::new(2).unwrap());
        let widget = world.spawn_empty();
        world.insert(widget, crate::ui::Widget::default());
        let first = world
            .resource_mut::<PathStore>()
            .unwrap()
            .insert(Path::new())
            .unwrap();
        let second = world
            .resource_mut::<PathStore>()
            .unwrap()
            .insert(Path::new())
            .unwrap();

        world.widget_mut(widget).unwrap().text_path(first);
        world.widget_mut(widget).unwrap().text_path(second);
        world.remove::<Dirty>(widget);

        world
            .resource_mut::<PathStore>()
            .unwrap()
            .edit(first, |_| {})
            .unwrap();
        crate::core::reactive::flush_signal_dirty(&mut world);
        assert!(world.get::<Dirty>(widget).is_none());

        world
            .resource_mut::<PathStore>()
            .unwrap()
            .edit(second, |_| {})
            .unwrap();
        crate::core::reactive::flush_signal_dirty(&mut world);
        assert!(world.get::<Dirty>(widget).is_some());
    }

    #[test]
    fn layout_width_uses_the_selected_baseline_range() {
        let mut world = World::new();
        world.insert_resource(PathStore::new(1).unwrap());
        world.insert_resource(
            crate::ui::outputs::Outputs::<crate::text::TextGeometry>::new_text(
                crate::text::TextLayoutLimits::default(),
            ),
        );
        let id = world
            .resource_mut::<PathStore>()
            .unwrap()
            .insert(Path::from_owned(alloc::vec![
                PathCmd::MoveTo(crate::types::Point::new(0, 0)),
                PathCmd::LineTo(crate::types::Point::new(100, 0)),
            ]))
            .unwrap();
        let path = TextPath::new(id)
            .with_range(Fixed::from_int(20)..Fixed::from_int(80))
            .with_offset(Fixed::from_int(12));

        assert_eq!(layout_width(&world, path), Ok(Fixed::from_int(48)));
    }

    #[test]
    fn path_window_keeps_extent_constant_while_offset_advances() {
        let mut store = PathStore::new(1).unwrap();
        let id = store.insert(Path::new()).unwrap();
        let path = TextPath::new(id).with_window(Fixed::from_int(12), Fixed::from_int(80));

        assert_eq!(path.start(), Fixed::ZERO);
        assert_eq!(path.offset(), Fixed::from_int(12));
        assert_eq!(path.end(), Some(Fixed::from_int(92)));
    }

    #[test]
    fn equal_width_offset_changes_preserve_layout() {
        let mut world = World::new();
        world.insert_resource(PathStore::new(1).unwrap());
        let widget = world.spawn_empty();
        world.insert(widget, crate::ui::Widget::default());
        let id = world
            .resource_mut::<PathStore>()
            .unwrap()
            .insert(Path::new())
            .unwrap();
        world
            .widget_mut(widget)
            .unwrap()
            .text_path(TextPath::new(id).with_range(Fixed::ZERO..Fixed::from_int(80)));
        world.remove::<Dirty>(widget);

        world.widget_mut(widget).unwrap().text_path(
            TextPath::new(id)
                .with_range(Fixed::ZERO..Fixed::from_int(92))
                .with_offset(Fixed::from_int(12)),
        );

        assert!(world.get::<Dirty>(widget).is_none());
        assert!(world.get::<crate::ui::dirty::VisualDirty>(widget).is_some());
    }

    #[test]
    fn width_changes_still_invalidate_layout() {
        let mut world = World::new();
        world.insert_resource(PathStore::new(1).unwrap());
        let widget = world.spawn_empty();
        world.insert(widget, crate::ui::Widget::default());
        let id = world
            .resource_mut::<PathStore>()
            .unwrap()
            .insert(Path::new())
            .unwrap();
        world
            .widget_mut(widget)
            .unwrap()
            .text_path(TextPath::new(id).with_range(Fixed::ZERO..Fixed::from_int(80)));
        world.remove::<Dirty>(widget);

        world.widget_mut(widget).unwrap().text_path(
            TextPath::new(id)
                .with_range(Fixed::ZERO..Fixed::from_int(80))
                .with_offset(Fixed::from_int(12)),
        );

        assert!(world.get::<Dirty>(widget).is_some());
        assert!(world.get::<crate::ui::dirty::VisualDirty>(widget).is_none());
    }

    #[test]
    fn fixed_range_path_edits_only_invalidate_visual_geometry() {
        let mut world = World::new();
        world.insert_resource(PathStore::new(1).unwrap());
        let widget = world.spawn_empty();
        world.insert(widget, crate::ui::Widget::default());
        let id = world
            .resource_mut::<PathStore>()
            .unwrap()
            .insert(Path::from_owned(alloc::vec![
                PathCmd::MoveTo(crate::types::Point::new(0, 0)),
                PathCmd::LineTo(crate::types::Point::new(100, 0)),
            ]))
            .unwrap();
        world
            .widget_mut(widget)
            .unwrap()
            .text_path(TextPath::new(id).with_range(Fixed::ZERO..Fixed::from_int(80)));
        world.remove::<Dirty>(widget);

        world
            .resource_mut::<PathStore>()
            .unwrap()
            .edit(id, |_| {})
            .unwrap();
        crate::core::reactive::flush_signal_dirty(&mut world);

        assert!(world.get::<Dirty>(widget).is_none());
        assert!(world.get::<crate::ui::dirty::VisualDirty>(widget).is_some());
    }

    #[test]
    fn layout_width_rejects_ranges_outside_the_path() {
        let mut world = World::new();
        world.insert_resource(PathStore::new(1).unwrap());
        world.insert_resource(
            crate::ui::outputs::Outputs::<crate::text::TextGeometry>::new_text(
                crate::text::TextLayoutLimits::default(),
            ),
        );
        let id = world
            .resource_mut::<PathStore>()
            .unwrap()
            .insert(Path::from_owned(alloc::vec![
                PathCmd::MoveTo(crate::types::Point::new(0, 0)),
                PathCmd::LineTo(crate::types::Point::new(10, 0)),
            ]))
            .unwrap();
        let path = TextPath::new(id).with_range(Fixed::ZERO..Fixed::from_int(11));

        assert_eq!(
            layout_width(&world, path),
            Err(crate::text::baseline::PathBaselineError::InvalidRange)
        );
    }

    #[test]
    fn layout_width_rejects_invalid_offsets() {
        let mut world = World::new();
        world.insert_resource(PathStore::new(1).unwrap());
        world.insert_resource(
            crate::ui::outputs::Outputs::<crate::text::TextGeometry>::new_text(
                crate::text::TextLayoutLimits::default(),
            ),
        );
        let id = world
            .resource_mut::<PathStore>()
            .unwrap()
            .insert(Path::from_owned(alloc::vec![
                PathCmd::MoveTo(crate::types::Point::new(0, 0)),
                PathCmd::LineTo(crate::types::Point::new(10, 0)),
            ]))
            .unwrap();

        for offset in [Fixed::from_int(-1), Fixed::from_int(10)] {
            assert_eq!(
                layout_width(&world, TextPath::new(id).with_offset(offset)),
                Err(crate::text::baseline::PathBaselineError::InvalidRange)
            );
        }
    }
}

use alloc::borrow::Cow;
use core::cell::RefCell;
use core::fmt;

use crate::core::cache::Handle;
use crate::core::resource::{ResourceHandle, ResourceManager};
use crate::ecs::{Entity, World};
use crate::render::command::{CompositeMode, DrawCommand, ImageMode, NineSlice};
use crate::render::path::Path;
use crate::render::texture::Texture;
use crate::types::{Color, Fixed, Point, Rect, Transform};
use crate::ui::theme::{ColorToken, ThemedColor};
use crate::ui::view::PaintCtx;

/// A resource token, vector path or directly retained texture.
///
/// Converting an owned texture allocates one shared handle. Converting an existing handle moves it without allocating or copying pixels. Direct handles retain their original budget and backend lifetime. With `sync`, image sources support `Send + Sync`; otherwise the shared texture representation is local.
#[mirui::native(opaque)]
#[derive(Clone)]
pub enum ImageSource {
    Texture(Cow<'static, str>),
    Vector(Path),
    Handle(Handle<Texture<'static>>),
}

#[mirui::native]
impl PartialEq for ImageSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Texture(left), Self::Texture(right)) => left == right,
            (Self::Vector(left), Self::Vector(right)) => left == right,
            (Self::Handle(left), Self::Handle(right)) => left.ptr_eq(right),
            _ => false,
        }
    }
}

impl Eq for ImageSource {}

impl fmt::Debug for ImageSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Texture(token) => f.debug_tuple("Texture").field(token).finish(),
            Self::Vector(path) => f.debug_tuple("Vector").field(path).finish(),
            Self::Handle(texture) => f
                .debug_struct("Handle")
                .field("width", &texture.width)
                .field("height", &texture.height)
                .field("format", &texture.format)
                .finish(),
        }
    }
}

impl From<Handle<Texture<'static>>> for ImageSource {
    fn from(value: Handle<Texture<'static>>) -> Self {
        Self::Handle(value)
    }
}

impl From<Texture<'static>> for ImageSource {
    fn from(value: Texture<'static>) -> Self {
        Self::Handle(Handle::new(value))
    }
}

#[mirui::native]
impl Default for ImageSource {
    fn default() -> Self {
        Self::Texture(Cow::Borrowed(""))
    }
}

#[mirui::native]
impl From<Cow<'static, str>> for ImageSource {
    fn from(value: Cow<'static, str>) -> Self {
        Self::Texture(value)
    }
}

impl From<&'static str> for ImageSource {
    fn from(value: &'static str) -> Self {
        Self::Texture(Cow::Borrowed(value))
    }
}

#[mirui::native]
impl From<alloc::string::String> for ImageSource {
    fn from(value: alloc::string::String) -> Self {
        Self::Texture(Cow::Owned(value))
    }
}

#[mirui::native]
impl From<Path> for ImageSource {
    fn from(value: Path) -> Self {
        Self::Vector(value)
    }
}

#[mirui::native(name = "From_IconAsset_for_ImageSource")]
impl From<crate::ui::icons::IconAsset> for ImageSource {
    fn from(value: crate::ui::icons::IconAsset) -> Self {
        Self::Vector(value.into())
    }
}

#[mirui::native(opaque(fields, owned), component)]
#[crate::component]
pub struct Image {
    pub src: ImageSource,
    pub composite: CompositeMode,
    pub radius: Fixed,
    pub color: ThemedColor,
    pub viewbox: Fixed,
    pub scale: Fixed,
    src_rect: Option<Rect>,
    mode: ImageMode,
    tile_size: Option<Point>,
    resource: RefCell<Option<ResourceHandle<Texture<'static>>>>,
}

impl Clone for Image {
    fn clone(&self) -> Self {
        Self {
            src: self.src.clone(),
            composite: self.composite,
            radius: self.radius,
            color: self.color,
            viewbox: self.viewbox,
            scale: self.scale,
            src_rect: self.src_rect,
            mode: self.mode,
            tile_size: self.tile_size,
            resource: RefCell::new(None),
        }
    }
}

#[mirui::native]
impl Default for Image {
    fn default() -> Self {
        Self {
            src: ImageSource::default(),
            composite: CompositeMode::SourceOver,
            radius: Fixed::ZERO,
            color: ThemedColor::Token(ColorToken::OnSurface),
            viewbox: Fixed::from_int(24),
            scale: Fixed::ONE,
            src_rect: None,
            mode: ImageMode::Stretch,
            tile_size: None,
            resource: RefCell::new(None),
        }
    }
}

#[mirui::native]
impl Image {
    pub fn new(src: impl Into<ImageSource>) -> Self {
        Self {
            src: src.into(),
            ..Self::default()
        }
    }

    pub fn with_composite(mut self, mode: CompositeMode) -> Self {
        self.composite = mode;
        self
    }

    pub fn with_radius(mut self, radius: impl Into<Fixed>) -> Self {
        self.radius = radius.into();
        self
    }

    pub fn with_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.color = color.into();
        self
    }

    pub fn with_viewbox(mut self, viewbox: impl Into<Fixed>) -> Self {
        self.viewbox = viewbox.into();
        self
    }

    pub fn with_scale(mut self, scale: impl Into<Fixed>) -> Self {
        self.scale = scale.into();
        self
    }

    /// Crop raster rendering to a texel sub-rectangle (e.g. a sprite atlas cell).
    #[native(skip)]
    pub fn with_src_rect(mut self, rect: Rect) -> Self {
        self.src_rect = Some(rect);
        self
    }

    /// Return the configured texel source sub-rectangle, if any.
    #[native(skip)]
    #[inline]
    pub const fn src_rect(&self) -> Option<Rect> {
        self.src_rect
    }

    /// Set how a raster texture fills its bounds (`Stretch`, `Repeat`, or `NineSlice`).
    #[native(skip)]
    pub fn with_mode(mut self, mode: ImageMode) -> Self {
        self.mode = mode;
        self
    }

    /// Return the active raster fill mode.
    #[native(skip)]
    #[inline]
    pub const fn mode(&self) -> ImageMode {
        self.mode
    }

    /// Repeat the source texture (or `src_rect`) across the widget bounds.
    #[native(skip)]
    pub fn with_repeat(mut self) -> Self {
        self.mode = ImageMode::Repeat;
        self
    }

    /// Override logical tile dimensions when [`ImageMode::Repeat`] is active.
    #[native(skip)]
    pub fn with_tile_size(mut self, size: Point) -> Self {
        self.tile_size = Some(size);
        self
    }

    /// Return the configured logical tile size override, if any.
    #[native(skip)]
    #[inline]
    pub const fn tile_size(&self) -> Option<Point> {
        self.tile_size
    }

    /// Render the texture (or `src_rect`) as a 9-slice panel with unstretched borders.
    #[native(skip)]
    pub fn with_nine_slice(mut self, insets: NineSlice) -> Self {
        self.mode = ImageMode::NineSlice(insets);
        self
    }

    #[native(skip)]
    pub fn build(src: impl Into<ImageSource>) -> ImageBuilder {
        ImageBuilder {
            image: Image::new(src),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct ImageBuilder<P = (), B = (), S = ()> {
    image: Image,
    style: S,
    properties: P,
    bindings: B,
}

#[crate::event]
pub(crate) fn attach_image_resource(
    entity: entity!(),
    images: query!(Image),
    manager: res!(optional ResourceManager<Texture<'static>>),
) {
    let Some(image) = images.get(entity) else {
        return;
    };
    synchronize_resource(image, manager.as_deref());
}

pub(crate) fn set_source(
    world: &mut World,
    entity: Entity,
    source: ImageSource,
) -> crate::ui::property::PropertyChange {
    use crate::ui::property::PropertyChange;

    if world
        .get::<Image>(entity)
        .is_none_or(|image| image.src == source)
    {
        return PropertyChange::Unchanged;
    }
    let image = world
        .get_mut_with_change::<Image>(entity, crate::ecs::world::ComponentChangeKind::Visual)
        .expect("image was checked above");
    image.src = source;
    synchronize_resource(
        world.get::<Image>(entity).expect("image remains attached"),
        world.resource::<ResourceManager<Texture<'static>>>(),
    );
    PropertyChange::Visual
}

fn synchronize_resource(image: &Image, manager: Option<&ResourceManager<Texture<'static>>>) {
    let mut handle = image.resource.borrow_mut();
    match &image.src {
        ImageSource::Texture(token)
            if handle
                .as_ref()
                .is_none_or(|current| current.token() != token.as_ref()) =>
        {
            *handle = manager.map(|manager| manager.load(token.clone()));
        }
        ImageSource::Vector(_) | ImageSource::Handle(_) => {
            *handle = None;
        }
        _ => {}
    }
}

fn resolve_image(
    image: &Image,
    manager: Option<&ResourceManager<Texture<'static>>>,
) -> Option<crate::core::cache::Handle<Texture<'static>>> {
    let token = match &image.src {
        ImageSource::Texture(token) => token,
        ImageSource::Handle(texture) => return Some(texture.clone()),
        ImageSource::Vector(_) => return None,
    };
    {
        let mut handle = image.resource.borrow_mut();
        if handle.is_none() {
            return manager.map(|manager| manager.resolve(token));
        }
        if let Some(current) = handle.as_ref()
            && current.token() == token.as_ref()
            && let Some(texture) = current.get_cached()
        {
            return Some(texture);
        }
        let manager = manager?;
        if handle
            .as_ref()
            .is_none_or(|current| current.token() != token.as_ref())
        {
            *handle = Some(manager.load(token.clone()));
        }
        handle.as_ref().map(ResourceHandle::get)
    }
}

pub(crate) fn draw_vector_transformed(
    paint: &mut PaintCtx<'_>,
    path: &Path,
    color: Color,
    transform: Transform,
) {
    let fill = crate::render::paint::Paint::Color(color);
    paint.draw(&DrawCommand::FillPath {
        path,
        transform,
        paint: &fill,
        opa: 255,
        fill_rule: crate::render::raster::FillRule::EvenOdd,
    });
}

pub(crate) fn vector_transform(
    rect: &Rect,
    viewbox: Fixed,
    rendered_size: Fixed,
    parent: Transform,
) -> Option<Transform> {
    if viewbox <= Fixed::ZERO || rendered_size <= Fixed::ZERO {
        return None;
    }
    let x = rect.x + (rect.w - rendered_size) / Fixed::from_int(2);
    let y = rect.y + (rect.h - rendered_size) / Fixed::from_int(2);
    Some(
        parent
            .compose(&Transform::translate(x, y))
            .compose(&Transform::scale(
                rendered_size / viewbox,
                rendered_size / viewbox,
            )),
    )
}

impl<P, B, S> ImageBuilder<P, B, S> {
    pub fn composite(mut self, mode: CompositeMode) -> Self {
        self.image.composite = mode;
        self
    }

    pub fn radius(mut self, radius: impl Into<Fixed>) -> Self {
        self.image.radius = radius.into();
        self
    }

    pub fn color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.image.color = color.into();
        self
    }

    pub fn viewbox(mut self, viewbox: impl Into<Fixed>) -> Self {
        self.image.viewbox = viewbox.into();
        self
    }

    pub fn scale(mut self, scale: impl Into<Fixed>) -> Self {
        self.image.scale = scale.into();
        self
    }

    pub fn src_rect(mut self, rect: Rect) -> Self {
        self.image.src_rect = Some(rect);
        self
    }

    pub fn mode(mut self, mode: ImageMode) -> Self {
        self.image.mode = mode;
        self
    }

    pub fn repeat(mut self) -> Self {
        self.image.mode = ImageMode::Repeat;
        self
    }

    pub fn tile_size(mut self, size: Point) -> Self {
        self.image.tile_size = Some(size);
        self
    }

    pub fn nine_slice(mut self, insets: NineSlice) -> Self {
        self.image.mode = ImageMode::NineSlice(insets);
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(ImageBuilder, Image, data(image));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for ImageBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.image);

        ((self.style, self.properties), self.bindings)
    }
}

#[crate::view(component = Image, name = "Image", priority = 70, attach = attach_image_resource::callback())]
fn image_render(
    img: component!(),
    manager: res!(optional ResourceManager<Texture<'static>>),
    theme: res!(crate::ui::Theme),
    paint: paint!(),
) {
    crate::core::perf::perf_detail_span!("image.render", {
        let rect = paint.rect();
        if let ImageSource::Vector(path) = &img.src {
            let size = rect.w.min(rect.h) * img.scale;
            let Some(transform) = vector_transform(&rect, img.viewbox, size, paint.transform())
            else {
                return;
            };
            draw_vector_transformed(
                paint,
                path,
                img.color.resolve_in(&theme, paint.state()),
                transform,
            );
            return;
        }
        let rc = crate::core::perf::perf_detail_span!("image.resolve", {
            resolve_image(img, manager.as_deref())
        });
        let Some(rc) = rc else { return };
        crate::core::perf::perf_detail_span!("image.blit", {
            match img.mode {
                ImageMode::Stretch => {
                    let command = DrawCommand::Blit {
                        pos: Point {
                            x: rect.x,
                            y: rect.y,
                        },
                        size: Point {
                            x: rect.w,
                            y: rect.h,
                        },
                        transform: paint.transform(),
                        quad: paint.quad(),
                        texture: &rc,
                        src_rect: img.src_rect,
                        opa: 255,
                        radius: img.radius,
                        composite: img.composite,
                    };
                    if paint.poll_draw(&command).is_pending()
                        && matches!(img.src, ImageSource::Texture(_))
                        && let Some(manager) = manager.as_ref()
                    {
                        let fallback = manager.fallback_value();
                        let mut command = command;
                        if let DrawCommand::Blit {
                            texture, src_rect, ..
                        } = &mut command
                        {
                            *texture = &fallback;
                            *src_rect = None;
                        }
                        paint.draw(&command);
                    }
                }
                ImageMode::Repeat => {
                    let default_tile = img.src_rect.map_or_else(
                        || Point::new(rc.width, rc.height),
                        |sr| Point::new(sr.w, sr.h),
                    );
                    let tile_size = img.tile_size.unwrap_or(default_tile);
                    paint.blit_tiled_with(
                        &rc,
                        img.src_rect,
                        rect,
                        tile_size,
                        paint.transform(),
                        255,
                        img.composite,
                    );
                }
                ImageMode::NineSlice(insets) => {
                    paint.blit_nine_slice_with(
                        &rc,
                        img.src_rect,
                        rect,
                        insets,
                        paint.transform(),
                        255,
                        img.composite,
                    );
                }
            }
        });
        crate::core::perf::perf_detail_span!("image.rc_drop", { drop(rc) });
    });
}

pub(crate) use image_render::declaration as view_declaration;
pub fn view() -> crate::ui::view::View {
    image_render::view()
        .with_observation(observe_image, 1)
        .with_measurement(image_measurement)
}

fn observe_image(
    world: &World,
    entity: Entity,
    bindings: &mut crate::ui::view::ViewObservationBindings,
) {
    let signal = world.get::<Image>(entity).and_then(|image| {
        synchronize_resource(image, world.resource::<ResourceManager<Texture<'static>>>());
        image
            .resource
            .borrow()
            .as_ref()
            .and_then(ResourceHandle::signal)
    });
    bindings.watch_signal(signal.as_deref(), world.id(), entity);
}

fn image_measurement(
    world: &World,
    entity: Entity,
    rect: Rect,
    _output_scale: Fixed,
    _source: &dyn Fn(Entity) -> Option<crate::ui::view::SourceGeometry>,
) -> Option<crate::ui::view::PaintMeasurement> {
    let image = world.get::<Image>(entity)?;
    match image.src {
        ImageSource::Texture(_) | ImageSource::Handle(_) => {
            Some(crate::ui::view::PaintMeasurement {
                coverage: crate::ui::dirty::PaintCoverage::solid(rect),
                workspace: None,
            })
        }
        ImageSource::Vector(_) => None,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/image.rs"]
mod tests;

use crate::render::path::Path;
use crate::types::{Dimension, Fixed, Rect, Transform};
use crate::ui::icons::IconAsset;
use crate::ui::layout::{LayoutStyle, SnapshotNode};
use crate::ui::theme::{ColorToken, ThemedColor};

/// `scale` is a unitless multiplier orthogonal to `size`. Animate
/// `scale` (e.g. through `#[mirui::animate]`) so hover bounces
/// don't replace the `Dimension::Percent` / `Auto` variant on `size`.
#[mirui::native(component)]
#[crate::component]
#[derive(Clone, Debug)]
pub struct Icon {
    pub path: Path,
    pub color: ThemedColor,
    pub size: Dimension,
    pub viewbox: Fixed,
    pub scale: Fixed,
}

#[mirui::native]
impl Default for Icon {
    fn default() -> Self {
        Self::new(Path::new())
    }
}

#[mirui::native]
impl Icon {
    pub fn new(path: impl Into<Path>) -> Self {
        Self {
            path: path.into(),
            color: ThemedColor::Token(ColorToken::OnSurface),
            size: Dimension::Auto,
            viewbox: Fixed::from_int(IconAsset::VIEWBOX),
            scale: Fixed::ONE,
        }
    }

    pub fn with_color(mut self, color: ThemedColor) -> Self {
        self.color = color;
        self
    }

    pub fn with_size(mut self, size: Dimension) -> Self {
        self.size = size;
        self
    }

    pub fn with_viewbox(mut self, viewbox: Fixed) -> Self {
        self.viewbox = viewbox;
        self
    }

    pub fn with_scale(mut self, scale: Fixed) -> Self {
        self.scale = scale;
        self
    }
}

/// Establish a natural square before flex layout. Percent sizes and
/// animated scale are paint transforms relative to the final allocation.
pub(crate) fn apply_intrinsic(icon: &Icon, style: &LayoutStyle, node: &mut SnapshotNode) {
    let edge = match (icon.size, style.width, style.height) {
        (Dimension::Px(size), ..) => size,
        (_, Dimension::Px(edge), _) | (_, _, Dimension::Px(edge)) => edge,
        _ => Fixed::from_int(IconAsset::VIEWBOX),
    }
    .max(Fixed::ZERO);
    node.set_intrinsic_size(edge, edge);
}

fn icon_size(icon: &Icon, rect: &Rect) -> Option<Fixed> {
    let available = rect.w.min(rect.h);
    let size_px = icon.size.resolve_or(available, available);
    if icon.viewbox <= Fixed::ZERO || size_px <= Fixed::ZERO || icon.scale <= Fixed::ZERO {
        return None;
    }
    let rendered_size = size_px * icon.scale;
    Some(rendered_size)
}

fn icon_transform(icon: &Icon, rect: &Rect, parent: Transform) -> Option<Transform> {
    super::image::vector_transform(rect, icon.viewbox, icon_size(icon, rect)?, parent)
}

#[crate::view(component = Icon, name = "Icon", priority = 70)]
fn icon_render(icon: component!(), theme: res!(crate::ui::Theme), paint: paint!()) {
    let color = icon.color.resolve_in(&theme, paint.state());
    let rect = paint.rect();

    let Some(transform) = icon_transform(icon, &rect, paint.transform()) else {
        return;
    };
    super::image::draw_vector_transformed(paint, &icon.path, color, transform);
}

pub(crate) use icon_render::declaration as view_declaration;
pub use icon_render::view;

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/icon.rs"]
mod tests;

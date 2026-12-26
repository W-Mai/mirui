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

/// Establish a natural visual square before flex layout (respecting `pixel_aspect`).
/// Percent sizes and animated scale are paint transforms relative to the final allocation.
pub(crate) fn apply_intrinsic(
    icon: &Icon,
    style: &crate::ui::Style,
    layout: &LayoutStyle,
    node: &mut SnapshotNode,
    pixel_aspect: Fixed,
    line_height: Fixed,
) {
    let aspect = if pixel_aspect > Fixed::ZERO {
        pixel_aspect
    } else {
        Fixed::ONE
    };
    let bw2 = style.border_inset() * Fixed::from_int(2);
    let resolved_size = icon.size.resolve_em(line_height);
    let (w, h) = match (resolved_size, layout.width, layout.height) {
        (Dimension::Px(size), ..) => {
            let h = size.max(Fixed::ZERO);
            (h / aspect + bw2, h + bw2)
        }
        (_, Dimension::Px(width), _) => {
            let w = width.max(Fixed::ZERO);
            let inner_w = (w - bw2).max(Fixed::ZERO);
            (w, inner_w * aspect + bw2)
        }
        (_, _, Dimension::Px(height)) => {
            let h = height.max(Fixed::ZERO);
            let inner_h = (h - bw2).max(Fixed::ZERO);
            (inner_h / aspect + bw2, h)
        }
        _ => {
            let edge = Fixed::from_int(IconAsset::VIEWBOX);
            (edge / aspect + bw2, edge + bw2)
        }
    };
    node.set_intrinsic_size(w, h);
}

fn apply_leaf_intrinsic(
    world: &crate::ecs::World,
    entity: crate::ecs::Entity,
    style: &crate::ui::Style,
    layout: &LayoutStyle,
    node: &mut SnapshotNode,
) {
    if node.intrinsic_width().is_some() || node.intrinsic_height().is_some() {
        return;
    }
    if let Some(icon) = world.get::<Icon>(entity) {
        let aspect = crate::ui::render_system::display_pixel_aspect(world);
        let lh = if matches!(icon.size, Dimension::Em(_)) {
            crate::ui::render_system::resolve_inherited_line_height(world, entity, style)
        } else {
            Fixed::ONE
        };
        apply_intrinsic(icon, style, layout, node, aspect, lh);
    }
}

fn icon_visual_size(icon: &Icon, rect: &Rect, aspect: Fixed, line_height: Fixed) -> Option<Fixed> {
    let available = rect.w.min(rect.h / aspect);
    let size_px = match icon.size.resolve_em(line_height) {
        Dimension::Px(px) => px / aspect,
        other => other.resolve_or(available, available),
    };
    if icon.viewbox <= Fixed::ZERO || size_px <= Fixed::ZERO || icon.scale <= Fixed::ZERO {
        return None;
    }
    Some(size_px * icon.scale)
}

fn icon_transform(
    icon: &Icon,
    rect: &Rect,
    aspect: Fixed,
    line_height: Fixed,
    parent: Transform,
) -> Option<Transform> {
    super::image::vector_transform(
        rect,
        icon.viewbox,
        icon_visual_size(icon, rect, aspect, line_height)?,
        aspect,
        parent,
    )
}

#[crate::view(component = Icon, name = "Icon", priority = 70)]
fn icon_render(
    icon: component!(),
    theme: res!(crate::ui::Theme),
    display: res!(optional crate::surface::DisplayInfo),
    fonts: res!(optional crate::render::font::FontManager),
    paint: paint!(),
) {
    let color = icon.color.resolve_in(&theme, paint.state());
    let rect = paint.padding_rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let aspect = display.as_deref().map_or(
        Fixed::ONE,
        crate::surface::DisplayInfo::effective_pixel_aspect,
    );
    let line_height = if matches!(icon.size, Dimension::Em(_)) {
        let typography = paint.typography();
        fonts
            .as_deref()
            .map(|manager| {
                let handle = manager.resolve(typography.font_stack.primary().cache_key());
                let font = handle.as_ref();
                let ppem = font.ppem_for(typography.font_size);
                font.metrics(ppem).line_height
            })
            .unwrap_or_else(|| Fixed::from_int(i32::from(typography.font_size.unwrap_or(16))))
            .max(Fixed::ONE)
    } else {
        Fixed::ONE
    };

    let Some(transform) = icon_transform(icon, &rect, aspect, line_height, paint.transform())
    else {
        return;
    };
    super::image::draw_vector_transformed(paint, &icon.path, color, transform);
}

pub(crate) use icon_render::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    icon_render::view().with_leaf_intrinsic(apply_leaf_intrinsic, true)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/icon.rs"]
mod tests;

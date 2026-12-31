use crate::ecs::{Entity, World};
use crate::types::{Fixed, Transform, Transform3D};
use crate::ui::layout::LayoutStyle;
use crate::ui::widgets::transform::WidgetTransform;
use crate::ui::widgets::transform_3d::{TransformOrigin, WidgetTransform3D};

use super::{Children, Parent, Style};

pub struct WidgetBuilder<'a> {
    world: &'a mut World,
    entity: Entity,
}

impl<'a> WidgetBuilder<'a> {
    pub fn new(world: &'a mut World) -> Self {
        let entity = super::construction::spawn_widget(world);
        Self::from_entity(world, entity)
    }

    pub(crate) fn from_entity(world: &'a mut World, entity: Entity) -> Self {
        Self { world, entity }
    }

    pub fn bg_color(self, color: impl Into<crate::ui::theme::ThemedColor>) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.bg_color = Some(color.into());
        }
        self
    }

    pub fn layout(self, layout: LayoutStyle) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.layout = layout;
        }
        self
    }

    pub fn border(
        self,
        color: impl Into<crate::ui::theme::ThemedColor>,
        width: impl Into<crate::types::Fixed>,
    ) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.border_color = Some(color.into());
            style.border_width = width.into();
        }
        self
    }

    pub fn border_color(self, color: impl Into<crate::ui::theme::ThemedColor>) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.border_color = Some(color.into());
        }
        self
    }

    pub fn border_width(self, width: impl Into<crate::types::Fixed>) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.border_width = width.into();
        }
        self
    }

    pub fn border_radius(self, radius: impl Into<crate::types::Fixed>) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.border_radius = radius.into();
        }
        self
    }

    pub fn outline(
        self,
        color: impl Into<crate::ui::theme::ThemedColor>,
        width: impl Into<crate::types::Fixed>,
    ) -> Self {
        super::outline::set_outline(self.world, self.entity, Some(color.into()), width.into());
        self
    }

    pub fn outline_color(self, color: impl Into<crate::ui::theme::ThemedColor>) -> Self {
        super::outline::set_outline_color(self.world, self.entity, Some(color.into()));
        self
    }

    pub fn outline_width(self, width: impl Into<crate::types::Fixed>) -> Self {
        super::outline::set_outline_width(self.world, self.entity, width.into());
        self
    }

    pub fn aspect_ratio(self, ratio: impl Into<crate::types::Fixed>) -> Self {
        super::layout::set_aspect_ratio(self.world, self.entity, ratio.into());
        self
    }

    pub fn columns(self, columns: impl Into<super::layout::GridColumns>) -> Self {
        super::layout::set_grid_columns(self.world, self.entity, columns.into());
        self
    }

    pub fn row_height(self, height: impl Into<crate::types::Dimension>) -> Self {
        super::layout::set_grid_row_height(self.world, self.entity, height.into());
        self
    }

    pub fn col_span(self, span: u16) -> Self {
        super::layout::set_col_span(self.world, self.entity, span);
        self
    }

    pub fn clip_children(self, clip: bool) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.clip_children = clip;
        }
        self
    }

    pub fn text(self, t: impl Into<crate::ui::widgets::text::Text>) -> Self {
        self.world.insert(self.entity, t.into());
        self
    }

    pub fn paragraph(self, paragraph: crate::ui::widgets::text::ParagraphStyle) -> Self {
        if let Some(text) = self
            .world
            .get_mut::<crate::ui::widgets::text::Text>(self.entity)
        {
            text.set_paragraph(paragraph);
        }
        self
    }

    pub fn text_path(self, path: impl Into<crate::text::TextPath>) -> Self {
        self.world.insert(self.entity, path.into());
        self
    }

    pub fn image(self, img: crate::ui::widgets::image::Image) -> Self {
        self.world.insert(self.entity, img);
        self
    }

    pub fn text_color(self, color: impl Into<crate::ui::theme::ThemedColor>) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.set_text_color(color);
        }
        self
    }

    pub fn font(self, token: impl Into<crate::render::font::FontToken>) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.set_font_token(token);
        }
        self
    }

    pub fn font_stack(self, stack: impl Into<crate::render::font::FontStack>) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.set_font_stack(stack);
        }
        self
    }

    pub fn font_size(self, size: impl Into<super::FontSize>) -> Self {
        if let Some(style) = self.world.get_mut::<Style>(self.entity) {
            style.set_font_size(size);
        }
        self
    }

    pub fn child(self, child: Entity) -> Self {
        self.world.insert(child, Parent(self.entity));
        if let Some(children) = self.world.get_mut::<Children>(self.entity) {
            children.0.push(child);
        }
        self
    }

    /// Replace the entity's transform wholesale.
    pub fn transform(self, t: Transform) -> Self {
        self.world.insert(self.entity, WidgetTransform(t));
        self
    }

    /// Compose an additional transform on top of the existing one.
    /// Right-to-left order: later chain calls apply first.
    pub fn apply_transform(self, t: Transform) -> Self {
        let current = self
            .world
            .get::<WidgetTransform>(self.entity)
            .map(|wt| wt.0)
            .unwrap_or(Transform::IDENTITY);
        self.world
            .insert(self.entity, WidgetTransform(current.compose(&t)));
        self
    }

    pub fn rotate(self, deg: impl Into<Fixed>) -> Self {
        self.apply_transform(Transform::rotate_deg(deg.into()))
    }

    pub fn translate(self, tx: impl Into<Fixed>, ty: impl Into<Fixed>) -> Self {
        self.apply_transform(Transform::translate(tx.into(), ty.into()))
    }

    pub fn scale_xy(self, sx: impl Into<Fixed>, sy: impl Into<Fixed>) -> Self {
        self.apply_transform(Transform::scale(sx.into(), sy.into()))
    }

    pub fn transform_3d(self, t: Transform3D) -> Self {
        self.world.insert(self.entity, WidgetTransform3D(t));
        self
    }

    pub fn transform_origin(self, x: impl Into<Fixed>, y: impl Into<Fixed>) -> Self {
        self.world.insert(self.entity, TransformOrigin::new(x, y));
        self
    }

    pub fn apply_transform_3d(self, t: Transform3D) -> Self {
        let current = self
            .world
            .get::<WidgetTransform3D>(self.entity)
            .map(|wt| wt.0)
            .unwrap_or(Transform3D::IDENTITY);
        self.world
            .insert(self.entity, WidgetTransform3D(current.compose(&t)));
        self
    }

    pub fn rotate_y(self, deg: impl Into<Fixed>) -> Self {
        self.apply_transform_3d(Transform3D::rotate_y_deg(deg.into()))
    }

    pub fn rotate_x(self, deg: impl Into<Fixed>) -> Self {
        self.apply_transform_3d(Transform3D::rotate_x_deg(deg.into()))
    }

    pub fn rotate_y_perspective(self, deg: impl Into<Fixed>, distance: impl Into<Fixed>) -> Self {
        self.apply_transform_3d(Transform3D::rotate_y_perspective(
            deg.into(),
            distance.into(),
        ))
    }

    pub fn rotate_x_perspective(self, deg: impl Into<Fixed>, distance: impl Into<Fixed>) -> Self {
        self.apply_transform_3d(Transform3D::rotate_x_perspective(
            deg.into(),
            distance.into(),
        ))
    }

    pub fn perspective(self, distance: impl Into<Fixed>) -> Self {
        self.apply_transform_3d(Transform3D::perspective(distance.into()))
    }

    pub fn id(self) -> Entity {
        self.entity
    }
}

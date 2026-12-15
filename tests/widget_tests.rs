#[cfg(test)]
mod tests {
    use mirui::render::{DrawCommand, DrawRequest, RenderError, RenderRoute, Renderer};
    use mirui::types::{Color, Dimension, Fixed, Rect, Viewport};
    use mirui::ui::layout::*;
    use mirui::ui::{Children, Parent, Style, render_system};

    struct RecordingRenderer {
        commands: Vec<(Rect, Color)>,
    }

    impl RecordingRenderer {
        fn new() -> Self {
            Self {
                commands: Vec::new(),
            }
        }
    }

    impl Renderer for RecordingRenderer {
        type TargetState = ();

        fn route(&self, _: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
            Ok(RenderRoute::Native)
        }

        fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            let request = &draw.request();
            self.route(request)?;
            if let DrawCommand::Fill { area, color, .. } = request.command {
                self.commands.push((*area, *color));
            }
            Ok(())
        }
        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    #[test]
    fn render_system_produces_draw_commands() {
        let app = mirui::app::App::headless(64, 64);
        let mut world = app.world;

        let child = world.spawn((
            mirui::ui::Widget::default(),
            Style {
                bg_color: Some(Color::rgb(255, 0, 0).into()),
                layout: LayoutStyle {
                    width: Dimension::px(50),
                    height: Dimension::px(50),
                    ..Default::default()
                },
                ..Default::default()
            },
            Children(Vec::new()),
        ));

        let root = world.spawn((
            mirui::ui::Widget::default(),
            Style {
                bg_color: Some(Color::rgb(0, 0, 0).into()),
                layout: LayoutStyle {
                    direction: FlexDirection::Row,
                    width: Dimension::px(200),
                    height: Dimension::px(100),
                    ..Default::default()
                },
                ..Default::default()
            },
            Children(Vec::new()),
        ));
        world.insert(child, Parent(root));
        world.get_mut::<Children>(root).unwrap().0.push(child);

        let mut recorder = RecordingRenderer::new();
        let transform = Viewport::new(200, 100, Fixed::ONE);
        render_system::render(&world, root, &transform, &mut recorder).unwrap();

        // Should have 2 draw commands: root bg + child bg
        assert_eq!(recorder.commands.len(), 2);

        // Root fills entire area
        assert_eq!(
            recorder.commands[0].0,
            Rect {
                x: Fixed::from_int(0),
                y: Fixed::from_int(0),
                w: Fixed::from_int(200),
                h: Fixed::from_int(100)
            }
        );
        assert_eq!(recorder.commands[0].1, Color::rgb(0, 0, 0));

        // Child at (0,0) with 50x50
        assert_eq!(
            recorder.commands[1].0,
            Rect {
                x: Fixed::from_int(0),
                y: Fixed::from_int(0),
                w: Fixed::from_int(50),
                h: Fixed::from_int(50)
            }
        );
        assert_eq!(recorder.commands[1].1, Color::rgb(255, 0, 0));
    }

    #[test]
    fn render_system_respects_layout() {
        let app = mirui::app::App::headless(64, 64);
        let mut world = app.world;

        let c1 = world.spawn((
            mirui::ui::Widget::default(),
            Style {
                bg_color: Some(Color::rgb(255, 0, 0).into()),
                layout: LayoutStyle {
                    grow: Fixed::from_f32(1.0),
                    height: Dimension::px(100),
                    ..Default::default()
                },
                ..Default::default()
            },
            Children(Vec::new()),
        ));

        let c2 = world.spawn((
            mirui::ui::Widget::default(),
            Style {
                bg_color: Some(Color::rgb(0, 255, 0).into()),
                layout: LayoutStyle {
                    grow: Fixed::from_f32(1.0),
                    height: Dimension::px(100),
                    ..Default::default()
                },
                ..Default::default()
            },
            Children(Vec::new()),
        ));

        let root = world.spawn((
            mirui::ui::Widget::default(),
            Style {
                layout: LayoutStyle {
                    direction: FlexDirection::Row,
                    width: Dimension::px(200),
                    height: Dimension::px(100),
                    ..Default::default()
                },
                ..Default::default()
            },
            Children(Vec::new()),
        ));
        world.insert(c1, Parent(root));
        world.get_mut::<Children>(root).unwrap().0.push(c1);
        world.insert(c2, Parent(root));
        world.get_mut::<Children>(root).unwrap().0.push(c2);

        let mut recorder = RecordingRenderer::new();
        let transform = Viewport::new(200, 100, Fixed::ONE);
        render_system::render(&world, root, &transform, &mut recorder).unwrap();

        // Root has no bg_color, so only 2 commands for children
        assert_eq!(recorder.commands.len(), 2);
        // Each child gets half: 100px wide
        assert_eq!(recorder.commands[0].0.w, Fixed::from_int(100));
        assert_eq!(recorder.commands[1].0.w, Fixed::from_int(100));
        assert_eq!(recorder.commands[1].0.x, Fixed::from_int(100));
    }
}

use super::*;

struct NoOpBackend;
impl Surface for NoOpBackend {
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo {
            width: 1,
            height: 1,
            scale: Fixed::ONE,
            format: crate::render::texture::ColorFormat::RGBA8888,
        }
    }
    fn flush(&mut self, _area: PhysicalRect) -> Result<(), crate::render::RenderError> {
        Ok(())
    }
    fn poll_event(&mut self) -> Option<InputEvent> {
        None
    }
}

struct FixedCanvasBackend(CanvasMetrics);

impl Surface for FixedCanvasBackend {
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo {
            width: self.0.logical_width,
            height: self.0.logical_height,
            scale: self.0.scale,
            format: crate::render::texture::ColorFormat::RGBA8888,
        }
    }

    fn physical_size(&self) -> (u32, u32) {
        (self.0.physical_width, self.0.physical_height)
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), crate::render::RenderError> {
        Ok(())
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        None
    }
}

#[test]
fn default_persistence_is_persistent() {
    let b = NoOpBackend;
    assert_eq!(b.persistence(), BackbufferPersistence::Persistent);
}

#[test]
fn logical_dimensions_saturate_instead_of_wrapping() {
    assert_eq!(
        logical_from_physical(u16::MAX, u16::MAX, Fixed::from_ratio(1, 2)),
        (u16::MAX, u16::MAX)
    );
    assert_eq!(saturating_u16(-1), 0);
    assert_eq!(saturating_u16(i32::MAX), u16::MAX);
    assert_eq!(saturating_u16_from_u32(u32::MAX), u16::MAX);
}

#[test]
fn responsive_canvas_uses_its_display_size_as_the_logical_viewport() {
    assert_eq!(
        canvas_metrics(360, 240, Fixed::from_int(2), None),
        CanvasMetrics {
            logical_width: 360,
            logical_height: 240,
            physical_width: 720,
            physical_height: 480,
            scale: Fixed::from_int(2),
        }
    );
}

#[test]
fn fixed_canvas_preserves_logical_size_and_scales_its_backing_store() {
    assert_eq!(
        canvas_metrics(360, 240, Fixed::from_int(2), Some((480, 320)),),
        CanvasMetrics {
            logical_width: 480,
            logical_height: 320,
            physical_width: 720,
            physical_height: 480,
            scale: Fixed::from_ratio(3, 2),
        }
    );
}

#[test]
fn canvas_input_tracks_scaled_and_unscaled_layouts() {
    assert_eq!(
        canvas_axis_coordinate(Fixed::from_int(180), Fixed::from_int(360), 480,),
        Fixed::from_int(240)
    );
    assert_eq!(
        canvas_axis_coordinate(Fixed::from_int(180), Fixed::from_int(360), 360),
        Fixed::from_int(180)
    );
    assert_eq!(
        canvas_axis_coordinate(Fixed::from_int(192), Fixed::from_int(384), 128),
        Fixed::from_int(64)
    );
}

#[test]
fn fixed_canvas_viewport_keeps_logical_hit_test_size() {
    let metrics = canvas_metrics(719, 479, Fixed::from_int(2), Some((480, 320)));
    assert_eq!(
        (metrics.physical_width, metrics.physical_height),
        (1436, 958)
    );
    let backend = FixedCanvasBackend(metrics);
    assert_eq!(backend.display_info().viewport().logical_size(), (480, 320));
    assert_eq!(backend.viewport().logical_size(), (480, 320));
}

use pixlr_engine::Viewport;

#[derive(Clone, Copy)]
pub(super) struct Camera {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) dpr: f64,
    pub(super) zoom: f64,
    pub(super) pan_x: f64,
    pub(super) pan_y: f64,
    pub(super) fit: bool,
}

impl Camera {
    pub(super) fn fit(&mut self, doc_width: u32, doc_height: u32) {
        let margin = if self.width < 540 { 32.0 } else { 80.0 };
        let available_width = (f64::from(self.width) - margin).max(1.0);
        let available_height = (f64::from(self.height) - margin).max(1.0);
        self.zoom = (available_width / f64::from(doc_width))
            .min(available_height / f64::from(doc_height))
            .min(1.0);
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.fit = true;
    }

    pub(super) fn zoom_at(&mut self, requested: f64, x: f64, y: f64) {
        let zoom = requested.clamp(1.0 / 256.0, 32.0);
        let ratio = zoom / self.zoom;
        let dx = x - f64::from(self.width) / 2.0;
        let dy = y - f64::from(self.height) / 2.0;
        self.pan_x = dx - (dx - self.pan_x) * ratio;
        self.pan_y = dy - (dy - self.pan_y) * ratio;
        self.zoom = zoom;
        self.fit = false;
    }

    pub(super) fn centered_zoom(&mut self, zoom: f64) {
        self.zoom_at(
            zoom,
            f64::from(self.width) / 2.0,
            f64::from(self.height) / 2.0,
        );
    }

    pub(super) fn viewport(self) -> Viewport {
        Viewport {
            width: self.width,
            height: self.height,
            dpr: self.dpr,
            zoom: self.zoom,
            pan_x: self.pan_x,
            pan_y: self.pan_y,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Camera;

    #[test]
    fn cursor_zoom_preserves_the_image_point_at_both_pixel_densities() {
        for dpr in [1.0, 2.0] {
            let mut camera = Camera {
                width: 900,
                height: 600,
                dpr,
                zoom: 0.75,
                pan_x: 35.,
                pan_y: -20.,
                fit: false,
            };
            let point_under_cursor = |c: Camera| {
                (
                    (200. - f64::from(c.width) / 2. - c.pan_x) / c.zoom,
                    (150. - f64::from(c.height) / 2. - c.pan_y) / c.zoom,
                )
            };
            let before = point_under_cursor(camera);
            camera.zoom_at(2.0, 200., 150.);
            let after = point_under_cursor(camera);
            assert!((before.0 - after.0).abs() < 1e-10);
            assert!((before.1 - after.1).abs() < 1e-10);
            assert_eq!(camera.viewport().dpr, dpr);
        }
    }
}

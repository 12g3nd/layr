use super::{
    masking::{brush_coverage, valid_points},
    *,
};
use crate::RetouchMode;

impl Document {
    /// Source and destination always read the immutable state at pointer-down. Each
    /// touched tile is materialized once; crossing a tile cannot feed cloned pixels
    /// back into a later part of the same stroke.
    pub(super) fn retouch(
        &mut self,
        id: LayerId,
        mode: RetouchMode,
        source: [f32; 2],
        size: f32,
        opacity: u8,
        points: &[[f32; 2]],
    ) -> Result<bool, String> {
        let index = self.editable_index(id)?;
        let layer = &self.layers[index];
        if layer.state.text.is_some() || layer.state.element.is_some() {
            return Err("Select a raster layer to retouch.".into());
        }
        if !valid_points(&[source]) {
            return Err("Choose a valid source point.".into());
        }
        let forward = layer.local_to_document();
        let inverse = forward.inverse();
        let (w, h) = layer.native_size();
        let source_local = inverse.point(source[0], source[1]);
        let within = |p: [f32; 2]| p[0] >= 0. && p[1] >= 0. && p[0] < w as f32 && p[1] < h as f32;
        if !within(source_local) || layer.mask.sample(w, h, source_local) == 0 {
            return Err("Choose a visible source inside the selected layer.".into());
        }
        let coverage = brush_coverage(layer, self.crop, size, 0., points)?;
        if opacity == 0 || coverage.is_empty() {
            return Ok(false);
        }
        let offset = [source[0] - points[0][0], source[1] - points[0][1]];
        let sample = |local| layer.native_sample_with(local, |q| layer.raw_sample(self, q));
        // Low-frequency color at the donor and target neighborhoods. Alpha-weighted
        // samples exclude transparent and masked neighbors, including across tile edges.
        let radius = (size * 0.22).clamp(1., 18.);
        let neighborhood = |p: [f32; 2]| {
            let mut sum = [0.; 3];
            let mut weight = 0.;
            for iy in -2i32..=2 {
                for ix in -2i32..=2 {
                    if ix * ix + iy * iy > 5 {
                        continue;
                    }
                    let at = inverse.point(
                        p[0] + ix as f32 * radius * 0.5,
                        p[1] + iy as f32 * radius * 0.5,
                    );
                    let rgb = sample(at);
                    let alpha = f32::from(rgb[3]);
                    for c in 0..3 {
                        sum[c] += alpha * f32::from(rgb[c]);
                    }
                    weight += alpha;
                }
            }
            sum.map(|c| c / weight.max(1.))
        };
        let tiles = self.raster_changes(layer, coverage, opacity, |p, original, a| {
            let d = forward.point(p[0], p[1]);
            let src = [d[0] + offset[0], d[1] + offset[1]];
            let donor_point = inverse.point(src[0], src[1]);
            if !within(donor_point) {
                return original;
            }
            let mut donor = sample(donor_point);
            if donor[3] == 0 {
                return original;
            }
            let mut out = original;
            match mode {
                RetouchMode::Clone => composite(&mut out, donor, a, BlendMode::Normal),
                RetouchMode::Heal => {
                    if original[3] == 0 {
                        return original;
                    }
                    let donor_mean = neighborhood(src);
                    let target_mean = neighborhood(d);
                    for c in 0..3 {
                        donor[c] = (f32::from(donor[c]) + target_mean[c] - donor_mean[c])
                            .round()
                            .clamp(0., 255.) as u8;
                        let weight = u32::from(mul8(a, donor[3]));
                        out[c] = ((u32::from(donor[c]) * weight
                            + u32::from(original[c]) * (255 - weight)
                            + 127)
                            / 255) as u8;
                    }
                }
            }
            out
        })?;
        if tiles.is_empty() {
            return Ok(false);
        }
        self.commit(Change::Pixels { id, tiles })
    }
}

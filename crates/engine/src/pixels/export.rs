use super::*;
use crate::{ExportFormat, ExportSettings, TextSpec};
use editing::Affine;

#[derive(Clone)]
pub enum ExportArt {
    Text(TextSpec),
    Svg(Rc<[u8]>),
}

pub struct ExportLayer {
    id: LayerId,
    pub art: Option<ExportArt>,
    pub native: [u32; 2],
    // A positioned vector can be much larger than the document. Only its sampled tiles are rendered.
    pub resolution: [u64; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExportRaster {
    pub x: u64,
    pub y: u64,
    pub width: u32,
    pub height: u32,
}

struct Sample {
    offset: usize,
    point: [f64; 2],
    coverage: u8,
}

pub struct VectorBand(BTreeMap<(u64, u64), Vec<Sample>>);
const ART_TILE: u64 = 1024;

impl VectorBand {
    pub fn rasters(&self, layer: &ExportLayer) -> Vec<ExportRaster> {
        self.0
            .keys()
            .map(|&(tx, ty)| {
                let (x, y) = (
                    (tx * ART_TILE).saturating_sub(1),
                    (ty * ART_TILE).saturating_sub(1),
                );
                let right = ((tx + 1) * ART_TILE + 1).min(layer.resolution[0]);
                let bottom = ((ty + 1) * ART_TILE + 1).min(layer.resolution[1]);
                ExportRaster {
                    x,
                    y,
                    width: (right - x) as u32,
                    height: (bottom - y) as u32,
                }
            })
            .collect()
    }

    pub fn paint(&self, dst: &mut [u8], tile: ExportRaster, rgba: &[u8]) {
        let key = (tile.x.div_ceil(ART_TILE), tile.y.div_ceil(ART_TILE));
        for s in &self.0[&key] {
            let x = (s.point[0] - tile.x as f64).clamp(0., f64::from(tile.width - 1));
            let y = (s.point[1] - tile.y as f64).clamp(0., f64::from(tile.height - 1));
            let (x0, y0) = (x as u32, y as u32);
            let (x1, y1) = ((x0 + 1).min(tile.width - 1), (y0 + 1).min(tile.height - 1));
            let (fx, fy) = (x.fract(), y.fract());
            let mut sum = [0.; 4];
            for (col, row, weight) in [
                (x0, y0, (1. - fx) * (1. - fy)),
                (x1, y0, fx * (1. - fy)),
                (x0, y1, (1. - fx) * fy),
                (x1, y1, fx * fy),
            ] {
                let i = ((row * tile.width + col) * 4) as usize;
                let a = weight * f64::from(rgba[i + 3]);
                for c in 0..3 {
                    sum[c] += a * f64::from(rgba[i + c]);
                }
                sum[3] += a;
            }
            let px = &mut dst[s.offset..s.offset + 4];
            if sum[3] > 0. {
                for i in 0..3 {
                    px[i] = (sum[i] / sum[3]).round() as u8;
                }
                px[3] = mul8(sum[3].round() as u8, s.coverage);
            }
        }
    }
}

impl Document {
    pub fn export_layers(&self, s: ExportSettings) -> Result<Vec<ExportLayer>, String> {
        s.validate()?;
        let (cw, ch) = self.output_size();
        let (mut sx, mut sy) = (
            f64::from(s.width) / f64::from(cw),
            f64::from(s.height) / f64::from(ch),
        );
        if self.crop.turns % 2 == 1 {
            std::mem::swap(&mut sx, &mut sy);
        }
        Ok(self
            .layers
            .iter()
            .filter(|l| l.state.visible && l.state.opacity > 0)
            .map(|l| {
                let t = l.state.transform;
                let (sn, cs) = f64::from(t.rotation).to_radians().sin_cos();
                let resolution = [
                    (f64::from(t.width) * (cs * sx).hypot(sn * sy))
                        .ceil()
                        .max(1.) as u64,
                    (f64::from(t.height) * (sn * sx).hypot(cs * sy))
                        .ceil()
                        .max(1.) as u64,
                ];
                let art = l.state.text.clone().map(ExportArt::Text).or_else(|| {
                    (l.state.element.as_ref()?.mime == "image/svg+xml")
                        .then(|| l.original.clone().map(ExportArt::Svg))
                        .flatten()
                });
                ExportLayer {
                    id: l.state.id,
                    art,
                    native: [l.native.width as u32, l.native.height as u32],
                    resolution,
                }
            })
            .collect())
    }

    /// Fill raster pixels immediately. Return the source regions required for text and SVG pixels.
    pub fn export_band(
        &self,
        plan: &ExportLayer,
        s: ExportSettings,
        rows: std::ops::Range<u32>,
        output: &mut [u8],
    ) -> VectorBand {
        let layer = &self.layers[self.index(plan.id).expect("frozen export layer")];
        let (cw, ch) = self.output_size();
        let inverse = Affine::forward(layer.native, layer.state.transform).inverse();
        let mut tiles = BTreeMap::<_, Vec<_>>::new();
        for y in rows {
            for x in 0..s.width {
                let p = self.crop.to_document(
                    (x as f32 + 0.5) * cw as f32 / s.width as f32,
                    (y as f32 + 0.5) * ch as f32 / s.height as f32,
                );
                let offset = ((y * s.width + x) * 4) as usize;
                if plan.art.is_none() {
                    let pixel = if layer.native == layer.state.transform
                        && (cw, ch) != (s.width, s.height)
                    {
                        let local = [p[0] - layer.native.x, p[1] - layer.native.y];
                        layer.native_sample_with(local, |q| layer.raw_sample(self, q))
                    } else {
                        layer.sample(self, p, inverse)
                    };
                    output[offset..offset + 4].copy_from_slice(&pixel);
                } else {
                    let [u, v] = inverse.point(p[0], p[1]);
                    let mut point = [0.; 2];
                    let coverage =
                        layer.native_sample_with([u - layer.native.x, v - layer.native.y], |q| {
                            for i in 0..2 {
                                point[i] = (f64::from(q[i]) * plan.resolution[i] as f64
                                    / f64::from(plan.native[i])
                                    - 0.5)
                                    .clamp(0., (plan.resolution[i] - 1) as f64);
                            }
                            [0, 0, 0, 255]
                        })[3];
                    if coverage > 0 {
                        tiles
                            .entry((point[0] as u64 / ART_TILE, point[1] as u64 / ART_TILE))
                            .or_default()
                            .push(Sample {
                                offset,
                                point,
                                coverage,
                            });
                    }
                }
            }
        }
        VectorBand(tiles)
    }

    pub fn composite_export_layer(
        &self,
        layer: &ExportLayer,
        s: ExportSettings,
        raw: &mut [u8],
        dst: &mut [u8],
        first: bool,
    ) {
        let state = &self.layers[self.index(layer.id).expect("frozen export layer")].state;
        let (cw, ch) = self.output_size();
        let radius = [
            (f64::from(state.effects.blur) * f64::from(s.width) / f64::from(cw)).round() as usize,
            (f64::from(state.effects.blur) * f64::from(s.height) / f64::from(ch)).round() as usize,
        ];
        effects::apply_scaled(raw, s.width, s.height, state.effects, radius);
        compositor::composite_row(
            dst.as_chunks_mut::<4>().0,
            raw.as_chunks::<4>().0,
            state,
            first,
        );
    }
}

impl ExportSettings {
    /// PNG preserves straight-alpha RGB, including transparent pixels. JPEG uses the requested solid matte.
    pub fn encode_still(self, rgba: &[u8]) -> Result<Vec<u8>, String> {
        self.validate()?;
        if rgba.len() != (self.width * self.height * 4) as usize {
            return Err("Incomplete export raster.".into());
        }
        match self.format {
            ExportFormat::Png => encode_png(self.width, self.height, rgba),
            ExportFormat::Jpeg => {
                let mut rgb = Vec::with_capacity((self.width * self.height * 3) as usize);
                for p in rgba.as_chunks::<4>().0 {
                    let a = u32::from(p[3]);
                    for (&c, b) in p[..3].iter().zip(self.matte) {
                        rgb.push(((u32::from(c) * a + u32::from(b) * (255 - a) + 127) / 255) as u8);
                    }
                }
                let mut bytes = Vec::new();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, self.quality)
                    .encode(
                        &rgb,
                        self.width,
                        self.height,
                        image::ExtendedColorType::Rgb8,
                    )
                    .map_err(|e| e.to_string())?;
                Ok(bytes)
            }
            ExportFormat::Webp => self.encode_webp_fallback(rgba),
        }
    }
}

use super::{masking::valid_points, *};
use crate::{LiquifyMode, LiquifyStroke};

/// One grid per layer, at most 257×257 nodes and ±256 native pixels per vector.
/// Empty bytes represent the identity map. Bytes are also the GPU texture and
/// checkpoint representation: little-endian i16 pairs in units of 1/32 pixel.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Field {
    pub(super) bytes: Rc<[u8]>,
}
pub struct LiquifyPreview {
    pub width: u32,
    pub height: u32,
    pub step: u32,
    pub bytes: Vec<u8>,
}
pub struct LiquifySource {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    pub mask: Vec<u8>,
    pub output_to_local: [[f32; 2]; 3],
}
pub(super) fn grid(w: u32, h: u32) -> (u32, u32, u32) {
    let step = w.max(h).div_ceil(256).max(1);
    (w.div_ceil(step) + 1, h.div_ceil(step) + 1, step)
}
fn unpack(v: &[u8]) -> [f32; 2] {
    [
        i16::from_le_bytes([v[0], v[1]]) as f32 / 32.,
        i16::from_le_bytes([v[2], v[3]]) as f32 / 32.,
    ]
}
fn pack(v: [f32; 2]) -> [u8; 4] {
    let length = v[0].hypot(v[1]);
    let scale = if length > 256. { 256. / length } else { 1. };
    let [x, y] = v.map(|n| ((n * scale * 32.).round() as i16).to_le_bytes());
    [x[0], x[1], y[0], y[1]]
}
impl Field {
    /// A changed node influences only the cells touching it. Limit resampling of
    /// an aligned photograph to this region, and bulk-copy the rest of its raster.
    pub(super) fn bounds(&self, w: u32, h: u32) -> [u32; 4] {
        if self.bytes.is_empty() {
            return [0; 4];
        }
        let (cols, _, step) = grid(w, h);
        let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
        for (i, d) in self.bytes.as_chunks::<4>().0.iter().enumerate() {
            if *d == [0; 4] {
                continue;
            }
            let x = i as u32 % cols * step;
            let y = i as u32 / cols * step;
            left = left.min(x.saturating_sub(step));
            top = top.min(y.saturating_sub(step));
            right = right.max((x + step).min(w));
            bottom = bottom.max((y + step).min(h));
        }
        [left, top, right, bottom]
    }
    pub(super) fn sample(&self, w: u32, h: u32, p: [f32; 2]) -> [f32; 2] {
        if self.bytes.is_empty() {
            return [0., 0.];
        }
        let (cols, rows, step) = grid(w, h);
        let x = (p[0] / step as f32).clamp(0., (cols - 1) as f32);
        let y = (p[1] / step as f32).clamp(0., (rows - 1) as f32);
        let (u, v) = (x.fract(), y.fract());
        let (i, j) = (x as u32, y as u32);
        let mut out = [0.; 2];
        for (dx, dy, weight) in [
            (0, 0, (1. - u) * (1. - v)),
            (1, 0, u * (1. - v)),
            (0, 1, (1. - u) * v),
            (1, 1, u * v),
        ] {
            let offset = (((j + dy).min(rows - 1) * cols + (i + dx).min(cols - 1)) * 4) as usize;
            let d = unpack(&self.bytes[offset..offset + 4]);
            out[0] += weight * d[0];
            out[1] += weight * d[1];
        }
        out
    }
    pub(super) fn valid(bytes: &[u8], w: u32, h: u32) -> bool {
        let (cols, rows, _) = grid(w, h);
        bytes.is_empty()
            || (bytes.len() == (cols * rows * 4) as usize
                && bytes.as_chunks::<4>().0.iter().all(|v| {
                    let [x, y] = unpack(v);
                    x.hypot(y) <= 256.023
                }))
    }
}

impl Layer {
    /// Editing text can change its intrinsic raster dimensions. Reproject native
    /// coverage and offsets with the same normalized coordinates as its transform.
    pub(super) fn inherit_modifiers(&mut self, previous: &Layer) {
        if !previous.has_modifiers() {
            return;
        }
        let (w, h) = self.native_size();
        let (pw, ph) = previous.native_size();
        if (w, h) == (pw, ph) {
            self.mask = previous.mask.clone();
            self.field = previous.field.clone();
            return;
        }
        let (sx, sy) = (pw as f32 / w as f32, ph as f32 / h as f32);
        self.mask.inverted = previous.mask.inverted;
        if !previous.mask.tiles.is_empty() {
            for ty in 0..h.div_ceil(TILE) {
                for tx in 0..w.div_ceil(TILE) {
                    let (tw, th) = (TILE.min(w - tx * TILE), TILE.min(h - ty * TILE));
                    let mut raw = Vec::with_capacity((tw * th) as usize);
                    for j in 0..th {
                        for i in 0..tw {
                            let a = previous.mask.sample(
                                pw,
                                ph,
                                [
                                    ((i + tx * TILE) as f32 + 0.5) * sx,
                                    ((j + ty * TILE) as f32 + 0.5) * sy,
                                ],
                            );
                            raw.push(if self.mask.inverted { 255 - a } else { a });
                        }
                    }
                    if raw.iter().any(|v| *v != 255) {
                        self.mask.tiles.insert((tx, ty), raw.into());
                    }
                }
            }
        }
        if !previous.field.bytes.is_empty() {
            let (cols, rows, step) = grid(w, h);
            let mut raw = Vec::with_capacity((cols * rows * 4) as usize);
            for j in 0..rows {
                for i in 0..cols {
                    let d = previous.field.sample(
                        pw,
                        ph,
                        [(i * step) as f32 * sx, (j * step) as f32 * sy],
                    );
                    raw.extend_from_slice(&pack([d[0] / sx, d[1] / sy]));
                }
            }
            self.field.bytes = raw.into();
        }
    }
    pub(super) fn native_sample_with(
        &self,
        p: [f32; 2],
        fetch: impl FnOnce([f32; 2]) -> [u8; 4],
    ) -> [u8; 4] {
        let (w, h) = self.native_size();
        if p[0] < 0. || p[1] < 0. || p[0] >= w as f32 || p[1] >= h as f32 {
            return [0; 4];
        }
        let coverage = self.mask.sample(w, h, p);
        if coverage == 0 {
            return [0; 4];
        }
        let Some(q) = self.source_position(p) else {
            return [0; 4];
        };
        let mut pixel = fetch(q);
        pixel[3] = mul8(pixel[3], coverage);
        pixel
    }
    pub(super) fn source_position(&self, p: [f32; 2]) -> Option<[f32; 2]> {
        let (w, h) = self.native_size();
        let d = self.field.sample(w, h, p);
        let q = [p[0] + d[0], p[1] + d[1]];
        (q[0] >= 0. && q[1] >= 0. && q[0] < w as f32 && q[1] < h as f32).then_some(q)
    }
}

impl Document {
    pub fn liquify_preview_source(&self, id: LayerId) -> Result<LiquifySource, String> {
        let layer = &self.layers[self.editable_index(id)?];
        let (width, height) = layer.native_size();
        let pixels = layer.native_pixels(self);
        let mask = layer.mask.plane(width, height);
        let inv = layer.local_to_document().inverse();
        let point = |x, y| {
            let [a, b] = self.crop.to_document(x, y);
            inv.point(a, b)
        };
        let origin = point(0., 0.);
        let unit = |p: [f32; 2]| [p[0] - origin[0], p[1] - origin[1]];
        Ok(LiquifySource {
            width,
            height,
            pixels,
            mask,
            output_to_local: [origin, unit(point(1., 0.)), unit(point(0., 1.))],
        })
    }
    pub fn liquify_preview_field(
        &self,
        id: LayerId,
        stroke: &LiquifyStroke,
    ) -> Result<LiquifyPreview, String> {
        let layer = &self.layers[self.editable_index(id)?];
        let (w, h) = layer.native_size();
        let (width, height, step) = grid(w, h);
        let bytes = deform(layer, self.crop, stroke)?;
        Ok(LiquifyPreview {
            width,
            height,
            step,
            bytes,
        })
    }
    pub(super) fn liquify(&mut self, id: LayerId, stroke: &LiquifyStroke) -> Result<bool, String> {
        let index = self.editable_index(id)?;
        let layer = &self.layers[index];
        let bytes = deform(layer, self.crop, stroke)?;
        let after = if bytes.iter().all(|v| *v == 0) {
            Field::default()
        } else {
            Field {
                bytes: bytes.into(),
            }
        };
        if layer.field == after {
            return Ok(false);
        }
        self.check_modifier_budget(layer.field.bytes.len(), after.bytes.len())?;
        self.commit(Change::Liquify {
            index,
            before: layer.field.clone(),
            after,
        })
    }
}

fn deform(layer: &Layer, crop: Crop, stroke: &LiquifyStroke) -> Result<Vec<u8>, String> {
    if !(0.1..=4096.).contains(&stroke.size)
        || !(0.0..=1.).contains(&stroke.strength)
        || !valid_points(&stroke.points)
    {
        return Err("Invalid liquify diameter, strength, or stroke coordinates.".into());
    }
    let (w, h) = layer.native_size();
    let (cols, rows, step) = grid(w, h);
    let mut bytes = if layer.field.bytes.is_empty() {
        vec![0; (cols * rows * 4) as usize]
    } else {
        layer.field.bytes.to_vec()
    };
    let Some(&first) = stroke.points.first() else {
        return Ok(bytes);
    };
    let f = layer.local_to_document();
    let inv = f.inverse();
    let [ox, oy] = inv.point(0., 0.);
    let radius = stroke.size * 0.5;
    let rx = inv.point(radius, 0.);
    let ry = inv.point(0., radius);
    let (ex, ey) = (
        (rx[0] - ox).hypot(ry[0] - ox),
        (rx[1] - oy).hypot(ry[1] - oy),
    );
    let pitch = step as f32;
    let mut dab = |p: [f32; 2], motion: [f32; 2], amplitude: f32| {
        let center = inv.point(p[0], p[1]);
        let delta = inv.point(motion[0], motion[1]);
        let left = (((center[0] - ex) / pitch).floor() as u32).min(cols);
        let top = (((center[1] - ey) / pitch).floor() as u32).min(rows);
        let right = ((((center[0] + ex) / pitch).ceil() as u32).saturating_add(1)).min(cols);
        let bottom = ((((center[1] + ey) / pitch).ceil() as u32).saturating_add(1)).min(rows);
        for j in top..bottom {
            for i in left..right {
                let local = [(i * step) as f32, (j * step) as f32];
                let doc = f.point(local[0], local[1]);
                if doc[0] < crop.x as f32
                    || doc[1] < crop.y as f32
                    || doc[0] > (crop.x + crop.width) as f32
                    || doc[1] > (crop.y + crop.height) as f32
                {
                    continue;
                }
                let d = (doc[0] - p[0]).hypot(doc[1] - p[1]) / radius;
                if d >= 1. {
                    continue;
                }
                let weight = (1. - d * d).powi(2)
                    * stroke.strength
                    * amplitude
                    * f32::from(layer.mask.sample(w, h, local))
                    / 255.;
                let k = ((j * cols + i) * 4) as usize;
                let old = unpack(&bytes[k..k + 4]);
                let radial = if stroke.mode == LiquifyMode::Expand {
                    -0.35
                } else {
                    0.35
                };
                let next = match stroke.mode {
                    LiquifyMode::Push => [
                        old[0] - (delta[0] - ox) * weight,
                        old[1] - (delta[1] - oy) * weight,
                    ],
                    LiquifyMode::Expand | LiquifyMode::Pinch => [
                        old[0] + (local[0] - center[0]) * weight * radial,
                        old[1] + (local[1] - center[1]) * weight * radial,
                    ],
                    LiquifyMode::Restore => [old[0] * (1. - weight), old[1] * (1. - weight)],
                };
                bytes[k..k + 4].copy_from_slice(&pack(next));
            }
        }
    };
    if stroke.mode != LiquifyMode::Push {
        dab(first, [0.; 2], 1.);
    }
    // Uniform arc-length sampling makes a stroke independent of pointer event rate.
    let spacing = (radius * 0.25).max(1.);
    let mut until = spacing;
    let mut previous_dab = first;
    for segment in stroke.points.windows(2) {
        let (a, b) = (segment[0], segment[1]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy);
        if len == 0. {
            continue;
        }
        let mut at = until;
        while at <= len {
            let p = [a[0] + dx * (at / len), a[1] + dy * (at / len)];
            dab(p, [p[0] - previous_dab[0], p[1] - previous_dab[1]], 1.);
            previous_dab = p;
            at += spacing;
        }
        until = at - len;
    }
    let last = *stroke.points.last().unwrap();
    let tail = [last[0] - previous_dab[0], last[1] - previous_dab[1]];
    if until < spacing && tail[0].hypot(tail[1]) > 0.0001 {
        let a = if stroke.mode == LiquifyMode::Push {
            1.
        } else {
            1. - until / spacing
        };
        dab(last, tail, a);
    }
    Ok(bytes)
}

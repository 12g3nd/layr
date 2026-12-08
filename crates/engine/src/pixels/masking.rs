use super::{editing::Affine, *};
use crate::{MaskEdit, MaskShape};

/// Sparse native-local coverage. Inversion toggles both the uniform background and
/// the stored exceptions without allocating new pixel buffers.
#[derive(Clone, Default, PartialEq)]
pub(super) struct CoverageMask {
    pub(super) inverted: bool,
    pub(super) tiles: BTreeMap<TileKey, Rc<[u8]>>,
}
impl CoverageMask {
    pub(super) fn identity(&self) -> bool {
        !self.inverted && self.tiles.is_empty()
    }
    pub(super) fn bytes(&self) -> usize {
        self.tiles.values().map(|t| t.len()).sum()
    }
    pub(super) fn history_bytes(&self, other: &Self) -> usize {
        // Untouched tiles are shared across both states and their previous entries.
        let unique = |a: &Self, b: &Self| {
            a.tiles
                .iter()
                .filter(|(k, v)| !b.tiles.get(k).is_some_and(|old| Rc::ptr_eq(old, v)))
                .map(|(_, v)| v.len())
                .sum::<usize>()
        };
        unique(self, other) + unique(other, self) + (self.tiles.len() + other.tiles.len()) * 64
    }
    pub(super) fn at(&self, width: u32, x: u32, y: u32) -> u8 {
        let tw = TILE.min(width - x / TILE * TILE);
        let raw = self
            .tiles
            .get(&(x / TILE, y / TILE))
            .map_or(255, |t| t[((y % TILE) * tw + x % TILE) as usize]);
        if self.inverted { 255 - raw } else { raw }
    }
    pub(super) fn sample(&self, w: u32, h: u32, [x, y]: [f32; 2]) -> u8 {
        if self.tiles.is_empty() {
            return if self.inverted { 0 } else { 255 };
        }
        let x = (x - 0.5).clamp(0., (w - 1) as f32);
        let y = (y - 0.5).clamp(0., (h - 1) as f32);
        let read = |i: u32, j: u32| self.at(w, i.min(w - 1), j.min(h - 1)) as f32;
        let (i, j) = (x as u32, y as u32);
        let (u, v) = (x.fract(), y.fract());
        if u == 0. && v == 0. {
            return self.at(w, i, j);
        }
        ((1. - v) * (read(i, j) * (1. - u) + read(i + 1, j) * u)
            + v * (read(i, j + 1) * (1. - u) + read(i + 1, j + 1) * u))
            .round() as u8
    }
    pub(super) fn plane(&self, w: u32, h: u32) -> Vec<u8> {
        if self.identity() {
            return Vec::new();
        }
        let mut out = vec![if self.inverted { 0 } else { 255 }; (w * h) as usize];
        for (&(tx, ty), tile) in &self.tiles {
            let tw = TILE.min(w - tx * TILE) as usize;
            for (j, row) in tile.chunks_exact(tw).enumerate() {
                let start = ((ty * TILE + j as u32) * w + tx * TILE) as usize;
                let dst = &mut out[start..start + tw];
                if self.inverted {
                    for (d, s) in dst.iter_mut().zip(row) {
                        *d = 255 - *s;
                    }
                } else {
                    dst.copy_from_slice(row);
                }
            }
        }
        out
    }
    pub(super) fn apply_native(&self, rgba: &mut [u8], w: u32, h: u32) {
        if self.identity() {
            return;
        }
        let pixels = rgba.as_chunks_mut::<4>().0;
        for ty in 0..h.div_ceil(TILE) {
            for tx in 0..w.div_ceil(TILE) {
                let tile = self.tiles.get(&(tx, ty));
                if tile.is_none() && !self.inverted {
                    continue;
                }
                let tw = TILE.min(w - tx * TILE) as usize;
                let th = TILE.min(h - ty * TILE);
                for j in 0..th {
                    let start = ((ty * TILE + j) * w + tx * TILE) as usize;
                    let dst = &mut pixels[start..start + tw];
                    if let Some(tile) = tile {
                        let offset = j as usize * tw;
                        for (pixel, &a) in dst.iter_mut().zip(&tile[offset..offset + tw]) {
                            let coverage = if self.inverted { 255 - a } else { a };
                            if coverage == 0 {
                                *pixel = [0; 4];
                            } else {
                                pixel[3] = mul8(pixel[3], coverage);
                            }
                        }
                    } else {
                        dst.fill([0; 4]);
                    }
                }
            }
        }
    }
}

pub(super) fn valid_points(points: &[[f32; 2]]) -> bool {
    points.len() <= 131072
        && points
            .iter()
            .flatten()
            .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
}

impl Layer {
    pub(super) fn local_to_document(&self) -> Affine {
        Affine::forward(
            Transform {
                x: 0.,
                y: 0.,
                ..self.native
            },
            self.state.transform,
        )
    }
    pub(super) fn native_size(&self) -> (u32, u32) {
        (self.native.width as u32, self.native.height as u32)
    }
}

fn inside(crop: Crop, p: [f32; 2]) -> bool {
    p[0] >= crop.x as f32
        && p[0] < (crop.x + crop.width) as f32
        && p[1] >= crop.y as f32
        && p[1] < (crop.y + crop.height) as f32
}
pub(super) type StrokeCoverage = BTreeMap<TileKey, Vec<u8>>;
/// Accumulate maximum coverage per stroke in native-local tiles. Traversing scanline
/// bands avoids scanning the entire bounding rectangle of a long diagonal segment.
pub(super) fn brush_coverage(
    layer: &Layer,
    crop: Crop,
    size: f32,
    feather: f32,
    points: &[[f32; 2]],
) -> Result<StrokeCoverage, String> {
    if !(0.1..=4096.).contains(&size) || !(0.0..=1024.).contains(&feather) || !valid_points(points)
    {
        return Err("Invalid brush diameter, feather, or stroke coordinates.".into());
    }
    let mut masks = StrokeCoverage::new();
    let Some(&first) = points.first() else {
        return Ok(masks);
    };
    let mut a = first;
    let (w, h) = layer.native_size();
    let f = layer.local_to_document();
    let inv = f.inverse();
    let support = size * 0.5 + 0.5;
    let edge = feather.min(size * 0.5).max(1.);
    let origin = inv.point(0., 0.);
    let ex = inv.point(support, 0.);
    let ey = inv.point(0., support);
    let rx = (ex[0] - origin[0]).hypot(ey[0] - origin[0]);
    let ry = (ex[1] - origin[1]).hypot(ey[1] - origin[1]);
    for &b in points {
        let p = inv.point(a[0], a[1]);
        let q = inv.point(b[0], b[1]);
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let length2 = dx * dx + dy * dy;
        let top = ((p[1].min(q[1]) - ry).floor() as u32).min(h);
        let bottom = ((p[1].max(q[1]) + ry).ceil() as u32).min(h);
        for y in top..bottom {
            let (lo, hi) = if (q[1] - p[1]).abs() > 0.001 {
                let at = |v: f32| p[0] + (q[0] - p[0]) * ((v - p[1]) / (q[1] - p[1])).clamp(0., 1.);
                let (xa, xb) = (at(y as f32 + 0.5 - ry), at(y as f32 + 0.5 + ry));
                (xa.min(xb), xa.max(xb))
            } else {
                (p[0].min(q[0]), p[0].max(q[0]))
            };
            for x in ((lo - rx).floor() as u32).min(w)..((hi + rx).ceil() as u32).min(w) {
                let pos = f.point(x as f32 + 0.5, y as f32 + 0.5);
                if !inside(crop, pos) {
                    continue;
                }
                let t = if length2 > 0. {
                    (((pos[0] - a[0]) * dx + (pos[1] - a[1]) * dy) / length2).clamp(0., 1.)
                } else {
                    0.
                };
                let distance = (pos[0] - a[0] - dx * t).hypot(pos[1] - a[1] - dy * t);
                let alpha = (((support - distance) / edge).clamp(0., 1.) * 255.).round() as u8;
                if alpha > 0 {
                    let key = (x / TILE, y / TILE);
                    let tw = TILE.min(w - key.0 * TILE);
                    let th = TILE.min(h - key.1 * TILE);
                    let tile = masks
                        .entry(key)
                        .or_insert_with(|| vec![0; (tw * th) as usize]);
                    let slot = &mut tile[((y % TILE) * tw + x % TILE) as usize];
                    *slot = (*slot).max(alpha);
                }
            }
        }
        a = b;
    }
    Ok(masks)
}

impl Document {
    pub(super) fn edit_mask(&mut self, id: LayerId, edit: MaskEdit) -> Result<bool, String> {
        let index = self.editable_index(id)?;
        let layer = &self.layers[index];
        let before = &layer.mask;
        let after = match edit {
            MaskEdit::Reset => CoverageMask::default(),
            MaskEdit::Invert => CoverageMask {
                inverted: !before.inverted,
                ..before.clone()
            },
            MaskEdit::Shape {
                shape,
                from,
                to,
                feather,
            } => shape_mask(layer, self.crop, shape, from, to, feather)?,
            MaskEdit::Stroke {
                keep,
                size,
                feather,
                points,
            } => {
                let mut next = before.clone();
                let target = if keep != before.inverted { 255u32 } else { 0 };
                for (key, weights) in brush_coverage(layer, self.crop, size, feather, &points)? {
                    let old = before.tiles.get(&key);
                    let raw = weights
                        .into_iter()
                        .enumerate()
                        .map(|(i, weight)| {
                            let p = u32::from(old.map_or(255, |t| t[i]));
                            let a = u32::from(weight);
                            ((p * (255 - a) + target * a + 127) / 255) as u8
                        })
                        .collect::<Vec<_>>();
                    if raw.iter().all(|v| *v == 255) {
                        next.tiles.remove(&key);
                    } else if old.is_none_or(|v| **v != *raw) {
                        next.tiles.insert(key, raw.into());
                    }
                }
                next
            }
        };
        if *before == after {
            return Ok(false);
        }
        self.check_modifier_budget(before.bytes(), after.bytes())?;
        self.commit(Change::Mask {
            index,
            before: before.clone(),
            after,
        })
    }
    pub(super) fn check_modifier_budget(&self, old: usize, new: usize) -> Result<(), String> {
        if self.layers.iter().map(Layer::bytes).sum::<usize>() - old + new > MAX_BYTES {
            Err("The layer stack exceeds the 256 MiB raster budget.".into())
        } else {
            Ok(())
        }
    }
}

fn shape_mask(
    layer: &Layer,
    crop: Crop,
    shape: MaskShape,
    from: [f32; 2],
    to: [f32; 2],
    feather: f32,
) -> Result<CoverageMask, String> {
    if !valid_points(&[from, to]) || !(0.0..=1024.).contains(&feather) {
        return Err("Invalid mask shape or feather.".into());
    }
    let (cx, cy) = ((from[0] + to[0]) * 0.5, (from[1] + to[1]) * 0.5);
    let (rx, ry) = ((from[0] - to[0]).abs() * 0.5, (from[1] - to[1]).abs() * 0.5);
    if rx < 0.01 || ry < 0.01 {
        return Err("Drag out a mask with a positive width and height.".into());
    }
    let mut mask = CoverageMask {
        inverted: true,
        ..CoverageMask::default()
    };
    let (w, h) = layer.native_size();
    let forward = layer.local_to_document();
    let inverse = forward.inverse();
    let corners = [
        [cx - rx - 1., cy - ry - 1.],
        [cx + rx + 1., cy - ry - 1.],
        [cx - rx - 1., cy + ry + 1.],
        [cx + rx + 1., cy + ry + 1.],
    ]
    .map(|[x, y]| inverse.point(x, y));
    let lo = |axis: usize| {
        corners
            .iter()
            .map(|p| p[axis])
            .fold(f32::INFINITY, f32::min)
            .floor() as u32
    };
    let hi = |axis: usize| {
        corners
            .iter()
            .map(|p| p[axis])
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil() as u32
    };
    let (left, top, right, bottom) = (lo(0).min(w), lo(1).min(h), hi(0).min(w), hi(1).min(h));
    for ty in top / TILE..bottom.div_ceil(TILE) {
        for tx in left / TILE..right.div_ceil(TILE) {
            let (tw, th) = (TILE.min(w - tx * TILE), TILE.min(h - ty * TILE));
            let mut raw = vec![255; (tw * th) as usize];
            for y in top.saturating_sub(ty * TILE)..th.min(bottom - ty * TILE) {
                for x in left.saturating_sub(tx * TILE)..tw.min(right - tx * TILE) {
                    let p =
                        forward.point((x + tx * TILE) as f32 + 0.5, (y + ty * TILE) as f32 + 0.5);
                    let (dx, dy) = ((p[0] - cx).abs(), (p[1] - cy).abs());
                    let distance = match shape {
                        MaskShape::Rectangle => (rx - dx).min(ry - dy),
                        MaskShape::Ellipse => {
                            let k = (dx / rx).hypot(dy / ry);
                            if k < 1e-6 {
                                rx.min(ry)
                            } else {
                                k * (1. - k) / (dx / (rx * rx)).hypot(dy / (ry * ry))
                            }
                        }
                    };
                    let alpha = if inside(crop, p) {
                        (((distance + 0.5) / feather.max(1.)).clamp(0., 1.) * 255.).round() as u8
                    } else {
                        0
                    };
                    raw[(y * tw + x) as usize] = 255 - alpha;
                }
            }
            if raw.iter().any(|v| *v != 255) {
                mask.tiles.insert((tx, ty), raw.into());
            }
        }
    }
    Ok(mask)
}

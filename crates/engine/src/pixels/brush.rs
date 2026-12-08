use super::{
    masking::{StrokeCoverage, brush_coverage},
    *,
};
use crate::Brush;

impl Document {
    pub(super) fn stroke(
        &mut self,
        id: LayerId,
        brush: Brush,
        points: &[[f32; 2]],
    ) -> Result<bool, String> {
        let layer = &self.layers[self.editable_index(id)?];
        if layer.state.text.is_some() || layer.state.element.is_some() {
            return Err("Add an empty paint layer to draw over editable text or elements.".into());
        }
        let feather = (brush.size * 0.5 * brush.softness.clamp(0., 1.)).min(1024.);
        let coverage = brush_coverage(layer, self.crop, brush.size, feather, points)?;
        let tiles =
            self.raster_changes(layer, coverage, brush.opacity, |_, mut original, alpha| {
                if brush.erase {
                    original[3] = mul8(original[3], 255 - alpha);
                } else {
                    composite(&mut original, brush.color, alpha, BlendMode::Normal);
                }
                original
            })?;
        if tiles.is_empty() {
            return Ok(false);
        }
        self.commit(Change::Pixels { id, tiles })
    }

    /// Build one atomic raster change against the pointer-down layer. Both paint and
    /// retouch use the same mask, inverse displacement and source tile boundaries.
    pub(super) fn raster_changes(
        &self,
        layer: &Layer,
        coverage: StrokeCoverage,
        opacity: u8,
        mut paint: impl FnMut([f32; 2], [u8; 4], u8) -> [u8; 4],
    ) -> Result<Vec<TileDelta>, String> {
        if opacity == 0 {
            return Ok(Vec::new());
        }
        let (w, h) = layer.native_size();
        let mut modified: BTreeMap<TileKey, Vec<u8>> = BTreeMap::new();
        let mut active = self.layers.iter().map(Layer::bytes).sum::<usize>();
        for ((tx, ty), mask) in coverage {
            let width = TILE.min(w - tx * TILE);
            for (i, coverage) in mask.into_iter().enumerate().filter(|(_, a)| *a > 0) {
                let p = [
                    (tx * TILE + i as u32 % width) as f32 + 0.5,
                    (ty * TILE + i as u32 / width) as f32 + 0.5,
                ];
                let a = mul8(mul8(coverage, opacity), layer.mask.sample(w, h, p));
                if a == 0 {
                    continue;
                }
                let Some(q) = layer.source_position(p) else {
                    continue;
                };
                let x = layer.native.x as u32 + q[0] as u32;
                let y = layer.native.y as u32 + q[1] as u32;
                let original = layer.pixel(self.base.as_ref(), &self.spec, x, y);
                let out = paint(p, original, a);
                if out == original {
                    continue;
                }
                let key = (x / TILE, y / TILE);
                let (left, top) = (key.0 * TILE, key.1 * TILE);
                let (tw, th) = (
                    TILE.min(self.spec.width - left),
                    TILE.min(self.spec.height - top),
                );
                if let std::collections::btree_map::Entry::Vacant(entry) = modified.entry(key) {
                    if !layer.tiles.contains_key(&key) {
                        active += (tw * th * 4) as usize;
                    }
                    if active > MAX_BYTES {
                        return Err("The layer stack exceeds the 256 MiB raster budget.".into());
                    }
                    let mut tile = Vec::with_capacity((tw * th * 4) as usize);
                    for j in top..top + th {
                        for k in left..left + tw {
                            tile.extend_from_slice(&layer.pixel(
                                self.base.as_ref(),
                                &self.spec,
                                k,
                                j,
                            ));
                        }
                    }
                    entry.insert(tile);
                }
                let start = (((y - top) * tw + x - left) * 4) as usize;
                modified.get_mut(&key).unwrap()[start..start + 4].copy_from_slice(&out);
            }
        }
        Ok(modified
            .into_iter()
            .map(|(key, pixels)| TileDelta {
                key,
                before: layer.tiles.get(&key).cloned(),
                after: Some(pixels.into()),
            })
            .collect())
    }
}

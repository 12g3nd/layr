use super::*;
use crate::{ElementInfo, TextSpec};

/// Affine between the layer's original raster and its positioned rectangle.
#[derive(Clone, Copy)]
pub(super) struct Affine {
    xx: f32,
    xy: f32,
    yx: f32,
    yy: f32,
    dx: f32,
    dy: f32,
}
impl Affine {
    pub(super) fn forward(native: Transform, t: Transform) -> Self {
        let (sn, cs) = t.rotation.rem_euclid(360.).to_radians().sin_cos();
        let (sx, sy) = (t.width / native.width, t.height / native.height);
        let (xx, xy, yx, yy) = (cs * sx, -sn * sy, sn * sx, cs * sy);
        let (cx, cy) = (
            native.x + native.width * 0.5,
            native.y + native.height * 0.5,
        );
        Self {
            xx,
            xy,
            yx,
            yy,
            dx: t.x + t.width * 0.5 - xx * cx - xy * cy,
            dy: t.y + t.height * 0.5 - yx * cx - yy * cy,
        }
    }
    pub(super) fn inverse(self) -> Self {
        let d = self.xx * self.yy - self.xy * self.yx;
        let (xx, xy, yx, yy) = (self.yy / d, -self.xy / d, -self.yx / d, self.xx / d);
        Self {
            xx,
            xy,
            yx,
            yy,
            dx: -(xx * self.dx + xy * self.dy),
            dy: -(yx * self.dx + yy * self.dy),
        }
    }
    pub(super) fn point(self, x: f32, y: f32) -> [f32; 2] {
        [
            self.xx * x + self.xy * y + self.dx,
            self.yx * x + self.yy * y + self.dy,
        ]
    }
}

impl Layer {
    /// Assemble the immutable native raster with row copies from any painted tiles.
    /// A full-size photograph or an embedded text cache requires one bulk copy.
    pub(super) fn native_pixels(&self, doc: &Document) -> Vec<u8> {
        let (w, h) = self.native_size();
        let mut rgba = match &self.source {
            Source::Fill(fill) => fill.repeat((w * h) as usize),
            Source::Image(image) => image.image.as_raw().clone(),
            Source::Base => doc.base.as_ref().map_or_else(
                || doc.spec.background.repeat((w * h) as usize),
                |image| image.as_raw().clone(),
            ),
        };
        let (left, top) = (self.native.x as u32, self.native.y as u32);
        for (&(tx, ty), tile) in &self.tiles {
            let (x, y) = (tx * TILE, ty * TILE);
            let (tw, th) = (TILE.min(doc.spec.width - x), TILE.min(doc.spec.height - y));
            let (x0, x1) = (x.max(left), (x + tw).min(left + w));
            if x0 >= x1 {
                continue;
            }
            for py in y.max(top)..(y + th).min(top + h) {
                let from = (((py - y) * tw + x0 - x) * 4) as usize;
                let to = (((py - top) * w + x0 - left) * 4) as usize;
                let count = ((x1 - x0) * 4) as usize;
                rgba[to..to + count].copy_from_slice(&tile[from..from + count]);
            }
        }
        rgba
    }
    pub(super) fn sample(&self, doc: &Document, p: [f32; 2], inverse: Affine) -> [u8; 4] {
        if self.native == self.state.transform && !self.has_modifiers() {
            let [x, y] = p;
            if x < 0. || y < 0. || x >= doc.spec.width as f32 || y >= doc.spec.height as f32 {
                return [0; 4];
            }
            return self.pixel(doc.base.as_ref(), &doc.spec, x as u32, y as u32);
        }
        let [x, y] = inverse.point(p[0], p[1]);
        let t = self.native;
        self.native_sample_with([x - t.x, y - t.y], |q| self.raw_sample(doc, q))
    }
    pub(super) fn raw_sample(&self, doc: &Document, local: [f32; 2]) -> [u8; 4] {
        let t = self.native;
        let (x, y) = (local[0] + t.x, local[1] + t.y);
        // Bilinear filtering in associated color avoids halos near alpha edges.
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let read = |x: f32, y: f32| {
            self.pixel(
                doc.base.as_ref(),
                &doc.spec,
                x.clamp(t.x, t.x + t.width - 1.) as u32,
                y.clamp(t.y, t.y + t.height - 1.) as u32,
            )
        };
        if fx.abs() < 0.0001 && fy.abs() < 0.0001 {
            return read(x0, y0);
        }
        let mut sum = [0.; 4];
        for (pixel, weight) in [
            (read(x0, y0), (1. - fx) * (1. - fy)),
            (read(x0 + 1., y0), fx * (1. - fy)),
            (read(x0, y0 + 1.), (1. - fx) * fy),
            (read(x0 + 1., y0 + 1.), fx * fy),
        ] {
            let a = pixel[3] as f32 * weight;
            sum[3] += a;
            for c in 0..3 {
                sum[c] += pixel[c] as f32 * a;
            }
        }
        if sum[3] <= 0. {
            return [0; 4];
        }
        [
            (sum[0] / sum[3]).round() as u8,
            (sum[1] / sum[3]).round() as u8,
            (sum[2] / sum[3]).round() as u8,
            sum[3].round() as u8,
        ]
    }

    /// Output-space bounds cut work to the portion covered by a positioned layer.
    fn output_bounds(&self, crop: Crop, halo: u8) -> [u32; 4] {
        let (w, h) = crop.output_size();
        if self.state.transform == self.native && !self.tiles.is_empty() {
            return [0, 0, w, h];
        }
        let n = self.native;
        let f = Affine::forward(n, self.state.transform);
        let corners = [
            [n.x, n.y],
            [n.x + n.width, n.y],
            [n.x, n.y + n.height],
            [n.x + n.width, n.y + n.height],
        ]
        .map(|[x, y]| {
            let [u, v] = f.point(x, y);
            crop.from_document(u, v)
        });
        let mut low = [f32::INFINITY; 2];
        let mut high = [f32::NEG_INFINITY; 2];
        for corner in corners {
            for i in 0..2 {
                low[i] = low[i].min(corner[i]);
                high[i] = high[i].max(corner[i]);
            }
        }
        let pad = f32::from(halo);
        [
            ((low[0] - pad).floor() as u32).min(w),
            ((low[1] - pad).floor() as u32).min(h),
            ((high[0] + pad).ceil() as u32).min(w),
            ((high[1] + pad).ceil() as u32).min(h),
        ]
    }
}

impl Document {
    pub fn output_size(&self) -> (u32, u32) {
        self.crop.output_size()
    }
    pub(super) fn flat(&self) -> bool {
        self.crop == Crop::full(self.spec.width, self.spec.height)
            && self.layers.iter().all(|l| !l.advanced())
    }
    pub fn layer_pixels(&self, id: LayerId, without_effects: bool) -> Result<Vec<u8>, String> {
        let layer = &self.layers[self.index(id)?];
        let (w, h) = self.output_size();
        let aligned = layer.state.transform == layer.native
            && layer.native.x == 0.
            && layer.native.y == 0.
            && layer.native_size() == (w, h)
            && self.crop == Crop::full(w, h);
        let mut raw = if aligned {
            let mut pixels = layer.native_pixels(self);
            let [left, top, right, bottom] = layer.field.bounds(w, h);
            for y in top..bottom {
                for x in left..right {
                    let p = [x as f32 + 0.5, y as f32 + 0.5];
                    let i = ((y * w + x) * 4) as usize;
                    match layer.source_position(p) {
                        None => pixels[i..i + 4].fill(0),
                        Some(q) if q != p => {
                            pixels[i..i + 4].copy_from_slice(&layer.raw_sample(self, q))
                        }
                        Some(_) => {}
                    }
                }
            }
            layer.mask.apply_native(&mut pixels, w, h);
            pixels
        } else if let Some(fill) = layer.state.fill
            && !layer.has_modifiers()
            && layer.tiles.is_empty()
            && layer.native == layer.state.transform
        {
            fill.repeat((w * h) as usize)
        } else {
            let inverse = Affine::forward(layer.native, layer.state.transform).inverse();
            let mut raw = vec![0; (w * h * 4) as usize];
            let [left, top, right, bottom] = layer.output_bounds(self.crop, 0);
            for y in top..bottom {
                for x in left..right {
                    let p = self.crop.to_document(x as f32 + 0.5, y as f32 + 0.5);
                    let i = ((y * w + x) * 4) as usize;
                    raw[i..i + 4].copy_from_slice(&layer.sample(self, p, inverse));
                }
            }
            raw
        };
        if !without_effects {
            effects::apply(&mut raw, w, h, layer.state.effects);
        }
        Ok(raw)
    }
    pub(super) fn composite_range(&self, end: usize) -> Vec<u8> {
        let mut dest: Option<Vec<u8>> = None;
        for l in self.layers[..end]
            .iter()
            .filter(|l| l.state.visible && l.state.opacity > 0)
        {
            let mut raw = self
                .layer_pixels(l.state.id, false)
                .expect("existing layer");
            if let Some(dst) = &mut dest {
                let [left, top, right, bottom] = l.output_bounds(self.crop, l.state.effects.blur);
                let (w, _) = self.output_size();
                let (dst, src) = (dst.as_chunks_mut::<4>().0, raw.as_chunks::<4>().0);
                for y in top..bottom {
                    let span = (y * w + left) as usize..(y * w + right) as usize;
                    for (d, s) in dst[span.clone()].iter_mut().zip(&src[span]) {
                        composite(d, *s, l.state.opacity, l.state.blend);
                    }
                }
            } else {
                if l.state.opacity != 255 {
                    for p in raw.as_chunks_mut::<4>().0 {
                        p[3] = mul8(p[3], l.state.opacity);
                    }
                }
                dest = Some(raw);
            }
        }
        dest.unwrap_or_else(|| {
            let (w, h) = self.output_size();
            vec![0; (w * h * 4) as usize]
        })
    }
    pub fn composite_below(&self, id: LayerId) -> Result<Vec<u8>, String> {
        Ok(self.composite_range(self.index(id)?))
    }
    pub(super) fn pick(&mut self, x: f32, y: f32) -> Result<bool, String> {
        if !x.is_finite() || !y.is_finite() {
            return Err("Invalid canvas point.".into());
        }
        for l in self
            .layers
            .iter()
            .rev()
            .filter(|l| l.state.visible && l.state.opacity > 0)
        {
            let inverse = Affine::forward(l.native, l.state.transform).inverse();
            if l.sample(self, [x, y], inverse)[3] > 0 {
                return self.edit(LayerEdit::Select { id: l.state.id });
            }
        }
        Ok(false)
    }
    fn render_scratch(&mut self, scratch: &mut Vec<u8>) {
        std::mem::swap(&mut self.rgba, scratch);
        self.render();
        std::mem::swap(&mut self.rgba, scratch);
    }
    pub fn preview_transform(
        &mut self,
        id: LayerId,
        transform: Transform,
        scratch: &mut Vec<u8>,
    ) -> Result<(), String> {
        let i = self.editable_index(id)?;
        if !transform.valid() {
            return Err("Invalid layer transform.".into());
        }
        let old = std::mem::replace(&mut self.layers[i].state.transform, transform);
        self.render_scratch(scratch);
        self.layers[i].state.transform = old;
        Ok(())
    }
    pub fn preview_crop(&mut self, crop: Crop, scratch: &mut Vec<u8>) -> Result<(), String> {
        if !crop.valid(self.spec.width, self.spec.height) {
            return Err("The crop must fit inside the original document.".into());
        }
        let old = std::mem::replace(&mut self.crop, crop);
        self.render_scratch(scratch);
        self.crop = old;
        Ok(())
    }

    fn embedded_layer(&self, name: String, center: [f32; 2], png: &[u8]) -> Result<Layer, String> {
        if !center
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
        {
            return Err("Invalid layer position.".into());
        }
        let src = Source::Image(embedded_asset(png)?);
        let mut l = Layer::new(self.next_id, name, src, None, &self.spec);
        l.state.transform.x = center[0] - l.native.width * 0.5;
        l.state.transform.y = center[1] - l.native.height * 0.5;
        Ok(l)
    }
    pub fn set_text(
        &mut self,
        id: Option<LayerId>,
        text: TextSpec,
        center: [f32; 2],
        png: &[u8],
    ) -> Result<bool, String> {
        if !text.valid() {
            return Err("Enter text and a valid font size.".into());
        }
        let name: String = text
            .content
            .trim()
            .lines()
            .next()
            .unwrap()
            .chars()
            .take(64)
            .collect();
        let mut layer = self.embedded_layer(name, center, png)?;
        layer.state.text = Some(text);
        if let Some(id) = id {
            let i = self.editable_index(id)?;
            let before = &self.layers[i];
            if before.state.text.is_none() {
                return Err("Select a text layer to edit.".into());
            }
            if before.state.text == layer.state.text {
                return Ok(false);
            }
            let mut state = before.state.clone();
            state.name = layer.state.name;
            state.text = layer.state.text;
            state.transform.width *= layer.native.width / before.native.width;
            state.transform.height *= layer.native.height / before.native.height;
            if !state.transform.valid() {
                return Err("The new text exceeds the layer size range.".into());
            }
            layer.state = state;
            layer.inherit_modifiers(before);
            let used: usize = self.layers.iter().map(Layer::bytes).sum();
            if used - before.bytes() + layer.bytes() > MAX_BYTES {
                return Err("The layer stack exceeds the 256 MiB raster budget.".into());
            }
            self.commit(Change::Replace {
                index: i,
                before: Box::new(before.clone()),
                after: Box::new(layer),
            })
        } else {
            self.insert_layer(layer)
        }
    }
    pub fn add_element(
        &mut self,
        name: String,
        info: ElementInfo,
        center: [f32; 2],
        png: &[u8],
        original: &[u8],
    ) -> Result<bool, String> {
        if !info.valid() || original.is_empty() || original.len() > MAX_IMPORT {
            return Err("Invalid element source or credits.".into());
        }
        let mut layer = self.embedded_layer(name, center, png)?;
        let (pw, ph) = if info.width > 0 {
            (info.width, info.height)
        } else {
            (layer.native.width as u32, layer.native.height as u32)
        };
        let (w, h) = fit_size(pw, ph, self.spec.width, self.spec.height);
        layer.state.transform.width = w as f32;
        layer.state.transform.height = h as f32;
        layer.state.transform.x = center[0] - w as f32 * 0.5;
        layer.state.transform.y = center[1] - h as f32 * 0.5;
        layer.state.element = Some(info);
        layer.original = Some(Rc::from(original));
        self.insert_layer(layer)
    }
    pub fn element_original(&self, id: LayerId) -> Result<Option<&[u8]>, String> {
        Ok(self.layers[self.index(id)?].original.as_deref())
    }
}

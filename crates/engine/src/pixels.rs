use crate::{
    BlendMode, DocumentSpec, LayerEdit, LayerId, LayerState, LayerView, validate_dimensions,
};
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage, imageops};
use std::{collections::BTreeMap, io::Cursor, rc::Rc};

mod brush;
mod checkpoint;
mod compositor;
mod editing;
mod export;
#[cfg(test)]
mod export_tests;
pub use export::{ExportArt, ExportLayer, ExportRaster};
mod effects;
mod history;
mod liquify;
mod masking;
mod retouch;
mod webp;
use liquify::Field;
pub use liquify::{LiquifyPreview, LiquifySource};
use masking::CoverageMask;
#[cfg(test)]
mod phase4_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tool_tests;

use crate::{Crop, Effects, Transform};
use history::{Change, Journal, Property, TileDelta};

const TILE: u32 = 256;
const MAX_LAYERS: usize = 128;
const MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_IMPORT: usize = 96 * 1024 * 1024;
const MAX_NAME: usize = 1024;
type TileKey = (u32, u32);

struct ImageAsset {
    embedded: bool,
    encoded: Rc<[u8]>,
    image: RgbaImage,
    left: u32,
    top: u32,
}

#[derive(Clone)]
enum Source {
    Base,
    Fill([u8; 4]),
    Image(Rc<ImageAsset>),
}

#[derive(Clone)]
struct Layer {
    state: LayerState,
    source: Source,
    // Native extent of the editable raster in original document coordinates.
    native: Transform,
    // The sanitized SVG or original local asset, independent of its library entry.
    original: Option<Rc<[u8]>>,
    mask: CoverageMask,
    field: Field,
    /// Overrides are materialized on first write; the base and imported images stay immutable.
    tiles: BTreeMap<TileKey, Rc<[u8]>>,
}

impl Layer {
    fn new(
        id: LayerId,
        name: String,
        source: Source,
        fill: Option<[u8; 4]>,
        doc: &DocumentSpec,
    ) -> Self {
        let (x, y, w, h) = match &source {
            Source::Image(a) => (a.left, a.top, a.image.width(), a.image.height()),
            _ => (0, 0, doc.width, doc.height),
        };
        let native = Transform {
            x: x as f32,
            y: y as f32,
            width: w as f32,
            height: h as f32,
            rotation: 0.,
        };
        Self {
            state: LayerState {
                id,
                name,
                visible: true,
                locked: false,
                opacity: 255,
                blend: BlendMode::Normal,
                fill,
                transform: native,
                effects: Effects::default(),
                text: None,
                element: None,
            },
            source,
            native,
            original: None,
            mask: CoverageMask::default(),
            field: Field::default(),
            tiles: BTreeMap::new(),
        }
    }

    fn snapshot(&self) -> LayerState {
        let mut state = self.state.clone();
        if !self.tiles.is_empty() || self.advanced() {
            state.fill = None;
        }
        state
    }

    fn bytes(&self) -> usize {
        let image = match &self.source {
            Source::Image(asset) => asset.encoded.len() + asset.image.as_raw().len(),
            _ => 0,
        };
        image
            + self.original.as_ref().map_or(0, |v| v.len())
            + self
                .state
                .text
                .as_ref()
                .map_or(0, |t| t.content.len() + t.font.len())
            + self.state.element.as_ref().map_or(0, |e| {
                e.source.len()
                    + e.author.len()
                    + e.license.len()
                    + e.license_url.len()
                    + e.notice.len()
                    + e.mime.len()
                    + e.source_url.len()
            })
            + self.tiles.values().map(|tile| tile.len()).sum::<usize>()
            + self.state.name.len()
            + self.mask.bytes()
            + self.field.bytes.len()
    }

    fn advanced(&self) -> bool {
        self.state.transform != self.native
            || self.state.effects != Effects::default()
            || self.has_modifiers()
    }
    fn has_modifiers(&self) -> bool {
        !self.mask.identity() || !self.field.bytes.is_empty()
    }

    fn original_pixel(&self, base: Option<&RgbaImage>, bg: [u8; 4], x: u32, y: u32) -> [u8; 4] {
        match &self.source {
            Source::Base => base.map_or(bg, |image| image.get_pixel(x, y).0),
            Source::Fill(color) => *color,
            Source::Image(asset) => {
                if x >= asset.left
                    && y >= asset.top
                    && x - asset.left < asset.image.width()
                    && y - asset.top < asset.image.height()
                {
                    asset.image.get_pixel(x - asset.left, y - asset.top).0
                } else {
                    [0; 4]
                }
            }
        }
    }

    fn pixel(&self, base: Option<&RgbaImage>, doc: &DocumentSpec, x: u32, y: u32) -> [u8; 4] {
        if x < doc.width
            && y < doc.height
            && !self.tiles.is_empty()
            && let Some(tile) = self.tiles.get(&(x / TILE, y / TILE))
        {
            let stride = TILE.min(doc.width - (x / TILE * TILE));
            let index = ((y % TILE * stride + x % TILE) * 4) as usize;
            return tile[index..index + 4].try_into().unwrap();
        }
        self.original_pixel(base, doc.background, x, y)
    }
}

fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.is_empty() || bytes.len() > MAX_IMPORT {
        return Err("Choose a nonempty image up to 96 MiB.".into());
    }
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| format!("Could not decode the image: {e}"))?;
    let (w, h) = decoder.dimensions();
    validate_dimensions(w, h)?;
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

fn image_asset(doc: &DocumentSpec, encoded: &[u8]) -> Result<Rc<ImageAsset>, String> {
    let mut image = decode(encoded)?;
    if image.width() > doc.width || image.height() > doc.height {
        let (w, h) = fit_size(image.width(), image.height(), doc.width, doc.height);
        image = resize_layer(image, w, h);
    }
    Ok(Rc::new(ImageAsset {
        embedded: false,
        left: (doc.width - image.width()) / 2,
        top: (doc.height - image.height()) / 2,
        image,
        encoded: Rc::from(encoded),
    }))
}

// Editable text and vector sources keep a potentially oversampled raster in source space.
fn embedded_asset(encoded: &[u8]) -> Result<Rc<ImageAsset>, String> {
    Ok(Rc::new(ImageAsset {
        embedded: true,
        encoded: Rc::from(encoded),
        image: decode(encoded)?,
        left: 0,
        top: 0,
    }))
}

fn resize_layer(mut image: RgbaImage, width: u32, height: u32) -> RgbaImage {
    let has_alpha = image.pixels().any(|pixel| pixel[3] < 255);
    if has_alpha {
        // Filter associated color so RGB hidden under transparent edges cannot bleed into the layer.
        for pixel in image.pixels_mut() {
            let alpha = pixel[3];
            for channel in &mut pixel.0[..3] {
                *channel = mul8(*channel, alpha);
            }
        }
    }
    let mut resized = imageops::resize(&image, width, height, imageops::FilterType::Triangle);
    if has_alpha {
        for pixel in resized.pixels_mut() {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel.0[..3] {
                *channel = (u32::from(*channel) * 255 + alpha / 2)
                    .checked_div(alpha)
                    .unwrap_or(0)
                    .min(255) as u8;
            }
        }
    }
    resized
}

fn fit_size(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let scale = (f64::from(max_w) / f64::from(w))
        .min(f64::from(max_h) / f64::from(h))
        .min(1.0);
    (
        (f64::from(w) * scale).round().max(1.0) as u32,
        (f64::from(h) * scale).round().max(1.0) as u32,
    )
}

fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Straight-alpha document pixels and a retained, bottom-to-top layer stack in the worker.
pub struct Document {
    pub spec: DocumentSpec,
    pub rgba: Vec<u8>,
    base: Option<RgbaImage>,
    layers: Vec<Layer>,
    selected: LayerId,
    next_id: LayerId,
    revision: u32,
    journal: Journal,
    crop: Crop,
}

impl Document {
    pub fn open(spec: DocumentSpec, encoded: Option<&[u8]>) -> Result<Self, String> {
        spec.validate()?;
        let base = encoded.map(decode).transpose()?;
        if base
            .as_ref()
            .is_some_and(|image| image.dimensions() != (spec.width, spec.height))
        {
            return Err(
                "Image dimensions differ from the saved project. Open the original image again."
                    .into(),
            );
        }
        let (name, fill, rgba) = match &base {
            Some(image) => ("Image", None, image.as_raw().clone()),
            None => (
                "Background",
                Some(spec.background),
                spec.background.repeat((spec.width * spec.height) as usize),
            ),
        };
        let crop = Crop::full(spec.width, spec.height);
        let layer = Layer::new(1, name.into(), Source::Base, fill, &spec);
        Ok(Self {
            spec,
            base,
            rgba,
            selected: 1,
            next_id: 2,
            revision: 0,
            layers: vec![layer],
            crop,
            journal: Journal::default(),
        })
    }

    pub fn png(&self) -> Result<Vec<u8>, String> {
        let (w, h) = self.output_size();
        encode_png(w, h, &self.rgba)
    }

    pub fn view(&self) -> LayerView {
        LayerView {
            layers: self.layers.iter().map(Layer::snapshot).collect(),
            selected: self.selected,
            revision: self.revision,
            can_undo: !self.journal.undo.is_empty(),
            can_redo: !self.journal.redo.is_empty(),
            crop: self.crop,
        }
    }

    fn index(&self, id: LayerId) -> Result<usize, String> {
        self.layers
            .iter()
            .position(|layer| layer.state.id == id)
            .ok_or_else(|| "This layer no longer exists.".into())
    }

    fn editable_index(&self, id: LayerId) -> Result<usize, String> {
        let index = self.index(id)?;
        if self.layers[index].state.locked {
            return Err("Unlock this layer before editing it.".into());
        }
        Ok(index)
    }

    fn next_revision(&self) -> Result<u32, String> {
        self.revision
            .checked_add(1)
            .ok_or_else(|| "The document revision limit was reached.".into())
    }

    /// Render a drag preview into caller-owned scratch without changing the committed image.
    pub fn preview_opacity(
        &mut self,
        id: LayerId,
        opacity: u8,
        scratch: &mut Vec<u8>,
    ) -> Result<(), String> {
        let i = self.editable_index(id)?;
        let original_opacity = self.layers[i].state.opacity;
        scratch.resize(self.rgba.len(), 0);
        self.layers[i].state.opacity = opacity;
        std::mem::swap(scratch, &mut self.rgba);
        self.render();
        std::mem::swap(scratch, &mut self.rgba);
        self.layers[i].state.opacity = original_opacity;
        Ok(())
    }

    fn insert(
        &mut self,
        name: String,
        source: Source,
        fill: Option<[u8; 4]>,
    ) -> Result<bool, String> {
        let layer = Layer::new(self.next_id, name, source, fill, &self.spec);
        self.insert_layer(layer)
    }

    fn insert_layer(&mut self, layer: Layer) -> Result<bool, String> {
        if self.layers.len() >= MAX_LAYERS {
            return Err(format!("A document can have up to {MAX_LAYERS} layers."));
        }
        if layer.state.name.trim().is_empty() || layer.state.name.len() > MAX_NAME {
            return Err("Choose a layer name between 1 and 1024 bytes.".into());
        }
        let id = self.next_id;
        let next = id.checked_add(1).ok_or("The layer ID limit was reached.")?;
        let index = self.index(self.selected)? + 1;
        if self.layers.iter().map(Layer::bytes).sum::<usize>() + layer.bytes() > MAX_BYTES {
            return Err("The layer stack exceeds the 256 MiB raster budget.".into());
        }
        let changed = self.commit(Change::Insert {
            index,
            layer: Box::new(layer),
            previous: self.selected,
        })?;
        self.next_id = next;
        Ok(changed)
    }

    /// A new image is centered at natural size; larger images fit inside the document.
    pub fn add_image(&mut self, name: String, encoded: &[u8]) -> Result<bool, String> {
        let asset = image_asset(&self.spec, encoded)?;
        self.insert(name, Source::Image(asset), None)
    }

    pub fn edit(&mut self, edit: LayerEdit) -> Result<bool, String> {
        use LayerEdit::*;
        match edit {
            Pick { x, y } => self.pick(x, y),
            SetTransform { id, transform } => {
                if !transform.valid() {
                    return Err(
                        "Choose finite position, rotation and positive layer dimensions.".into(),
                    );
                }
                self.set_property(id, Property::Transform(transform))
            }
            SetCrop { crop } => {
                if !crop.valid(self.spec.width, self.spec.height) {
                    return Err("The crop must fit inside the original document.".into());
                }
                if crop == self.crop {
                    return Ok(false);
                }
                self.commit(Change::Crop {
                    before: self.crop,
                    after: crop,
                })
            }
            SetEffects { id, effects } => {
                if !effects.valid() {
                    return Err("The effect settings are outside the supported range.".into());
                }
                self.set_property(id, Property::Effects(effects))
            }
            Stroke { id, brush, points } => self.stroke(id, brush, &points),
            Mask { id, edit } => self.edit_mask(id, edit),
            Retouch {
                id,
                mode,
                source,
                size,
                opacity,
                points,
            } => self.retouch(id, mode, source, size, opacity, &points),
            Liquify { id, stroke } => self.liquify(id, &stroke),
            Select { id } => {
                self.index(id)?;
                if self.selected == id {
                    return Ok(false);
                }
                self.revision = self.next_revision()?;
                self.selected = id;
                Ok(true)
            }
            Add { name, color } => self.insert(name, Source::Fill(color), Some(color)),
            Move { id, index } => {
                let from = self.editable_index(id)?;
                if index >= self.layers.len() {
                    return Err("Invalid layer position.".into());
                }
                if index == from {
                    return Ok(false);
                }
                self.commit(Change::Move { from, to: index })
            }
            SetLocked { id, locked } => self.set_property(id, Property::Lock(locked)),
            SetVisible { id, visible } => self.set_property(id, Property::Visibility(visible)),
            SetOpacity { id, opacity } => self.set_property(id, Property::Opacity(opacity)),
            SetBlend { id, blend } => self.set_property(id, Property::Blend(blend)),
            Undo => self.travel(false),
            Redo => self.travel(true),
        }
    }

    fn set_property(&mut self, id: LayerId, after: Property) -> Result<bool, String> {
        let index = match after {
            Property::Opacity(_)
            | Property::Blend(_)
            | Property::Transform(_)
            | Property::Effects(_) => self.editable_index(id)?,
            _ => self.index(id)?,
        };
        let before = after.read(&self.layers[index].state);
        if before == after {
            return Ok(false);
        }
        self.commit(Change::Property { id, before, after })
    }

    fn commit(&mut self, change: Change) -> Result<bool, String> {
        let revision = self.next_revision()?;
        if change.bytes() > self.journal.limit {
            return Err("This edit exceeds the undo memory budget.".into());
        }
        self.apply(&change, true);
        self.journal.push(change);
        self.revision = revision;
        Ok(true)
    }

    fn travel(&mut self, forward: bool) -> Result<bool, String> {
        let revision = self.next_revision()?;
        let step = if forward {
            self.journal.redo.pop()
        } else {
            self.journal.undo.pop_back()
        };
        let Some(change) = step else {
            return Ok(false);
        };
        self.apply(&change, forward);
        if forward {
            self.journal.undo.push_back(change);
        } else {
            self.journal.redo.push(change);
        }
        self.revision = revision;
        Ok(true)
    }

    fn apply(&mut self, change: &Change, forward: bool) {
        match change {
            Change::Mask {
                index,
                before,
                after,
            } => {
                self.layers[*index].mask = if forward { after } else { before }.clone();
            }
            Change::Liquify {
                index,
                before,
                after,
            } => {
                self.layers[*index].field = if forward { after } else { before }.clone();
            }
            Change::Crop { before, after } => self.crop = if forward { *after } else { *before },
            Change::Replace {
                index,
                before,
                after,
            } => {
                self.layers[*index] = if forward {
                    after.as_ref()
                } else {
                    before.as_ref()
                }
                .clone()
            }
            Change::Insert {
                index,
                layer,
                previous,
            } => {
                if forward {
                    self.layers.insert(*index, layer.as_ref().clone());
                    self.selected = layer.state.id;
                } else {
                    self.layers.remove(*index);
                    self.selected = *previous;
                }
            }
            Change::Move { from, to } => {
                let (from, to) = if forward { (*from, *to) } else { (*to, *from) };
                let layer = self.layers.remove(from);
                self.layers.insert(to, layer);
            }
            Change::Property { id, before, after } => {
                let index = self.index(*id).expect("journal references existing layer");
                let value = if forward { after } else { before };
                value.write(&mut self.layers[index].state);
                if matches!(value, Property::Lock(_)) {
                    return;
                }
            }
            Change::Pixels { id, tiles } => {
                let index = self.index(*id).expect("journal references existing layer");
                let flat = self.flat();
                for tile in tiles {
                    let pixels = if forward { &tile.after } else { &tile.before };
                    if let Some(pixels) = pixels {
                        self.layers[index].tiles.insert(tile.key, pixels.clone());
                    } else {
                        self.layers[index].tiles.remove(&tile.key);
                    }
                    if flat {
                        self.render_tile(tile.key);
                    }
                }
                if flat {
                    return;
                }
            }
        }
        self.render();
    }

    /// One committed raster transaction can span multiple tiles. The journal retains only changed tiles.
    pub fn replace_region(
        &mut self,
        id: LayerId,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<bool, String> {
        let index = self.editable_index(id)?;
        let right = x.checked_add(width).filter(|v| *v <= self.spec.width);
        let bottom = y.checked_add(height).filter(|v| *v <= self.spec.height);
        let (Some(right), Some(bottom)) = (right, bottom) else {
            return Err("Pixel patch is outside the document.".into());
        };
        if width == 0 || height == 0 || pixels.len() != (width * height * 4) as usize {
            return Err("Invalid pixel patch dimensions.".into());
        }
        let mut tiles = Vec::new();
        let layer = &self.layers[index];
        let mut active_bytes = self.layers.iter().map(Layer::bytes).sum::<usize>();
        for ty in y / TILE..=(bottom - 1) / TILE {
            for tx in x / TILE..=(right - 1) / TILE {
                let left = tx * TILE;
                let top = ty * TILE;
                let tw = (self.spec.width - left).min(TILE);
                let th = (self.spec.height - top).min(TILE);
                let before = layer.tiles.get(&(tx, ty)).cloned();
                let mut after = if let Some(tile) = &before {
                    tile.to_vec()
                } else {
                    let mut raw = Vec::with_capacity((tw * th * 4) as usize);
                    for py in top..top + th {
                        for px in left..left + tw {
                            raw.extend_from_slice(&layer.original_pixel(
                                self.base.as_ref(),
                                self.spec.background,
                                px,
                                py,
                            ));
                        }
                    }
                    raw
                };
                let px = left.max(x);
                let count = ((left + tw).min(right) - px) as usize * 4;
                let mut changed = false;
                for py in top.max(y)..(top + th).min(bottom) {
                    let dst = (((py - top) * tw + px - left) * 4) as usize;
                    let src = (((py - y) * width + px - x) * 4) as usize;
                    let row = &pixels[src..src + count];
                    if &after[dst..dst + count] != row {
                        after[dst..dst + count].copy_from_slice(row);
                        changed = true;
                    }
                }
                if changed {
                    if before.is_none() {
                        active_bytes += after.len();
                    }
                    if active_bytes > MAX_BYTES {
                        return Err("The layer stack exceeds the 256 MiB raster budget.".into());
                    }
                    tiles.push(TileDelta {
                        key: (tx, ty),
                        before,
                        after: Some(after.into()),
                    });
                }
            }
        }
        if tiles.is_empty() {
            return Ok(false);
        }
        self.commit(Change::Pixels { id, tiles })
    }

    pub fn thumbnail_png(&self, max_edge: u32) -> Result<Vec<u8>, String> {
        let (w, h) = self.output_size();
        Self::sample_png(w, h, max_edge, |x, y| {
            let i = ((y * w + x) * 4) as usize;
            self.rgba[i..i + 4].try_into().unwrap()
        })
    }

    pub fn layer_thumbnail_png(&self, id: LayerId, max_edge: u32) -> Result<Vec<u8>, String> {
        let (w, h) = self.output_size();
        let layer = &self.layers[self.index(id)?];
        if self.flat() {
            Self::sample_png(w, h, max_edge, |x, y| {
                layer.pixel(self.base.as_ref(), &self.spec, x, y)
            })
        } else if layer.state.effects.blur == 0 {
            let inverse = editing::Affine::forward(layer.native, layer.state.transform).inverse();
            Self::sample_png(w, h, max_edge, |x, y| {
                let p = self.crop.to_document(x as f32 + 0.5, y as f32 + 0.5);
                let mut pixel = layer.sample(self, p, inverse);
                effects::apply(&mut pixel, 1, 1, layer.state.effects);
                pixel
            })
        } else {
            let pixels = self.layer_pixels(id, false)?;
            Self::sample_png(w, h, max_edge, |x, y| {
                let i = ((y * w + x) * 4) as usize;
                pixels[i..i + 4].try_into().unwrap()
            })
        }
    }

    fn sample_png(
        width: u32,
        height: u32,
        max_edge: u32,
        mut pixel: impl FnMut(u32, u32) -> [u8; 4],
    ) -> Result<Vec<u8>, String> {
        if max_edge == 0 {
            return Err("Thumbnail size must be positive.".into());
        }
        let (w, h) = fit_size(width, height, max_edge, max_edge);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let sx = ((2 * x + 1) * width) / (2 * w);
                let sy = ((2 * y + 1) * height) / (2 * h);
                data.extend_from_slice(&pixel(sx, sy));
            }
        }
        encode_png(w, h, &data)
    }
}

fn mul8(a: u8, b: u8) -> u8 {
    ((u32::from(a) * u32::from(b) + 127) / 255) as u8
}

/// Source-over with separable blending in encoded sRGB, evaluated on unassociated colors.
fn composite(dst: &mut [u8; 4], src: [u8; 4], opacity: u8, mode: BlendMode) {
    let sa = u32::from(mul8(src[3], opacity));
    if sa == 0 {
        return;
    }
    if dst[3] == 0 || (sa == 255 && mode == BlendMode::Normal) {
        *dst = src;
        dst[3] = sa as u8;
        return;
    }
    let da = u32::from(dst[3]);
    let out = sa * 255 + da * (255 - sa);
    for i in 0..3 {
        let b = u32::from(dst[i]);
        let s = u32::from(src[i]);
        let mixed = match mode {
            BlendMode::Normal => s,
            BlendMode::Multiply => (b * s + 127) / 255,
            BlendMode::Screen => 255 - ((255 - b) * (255 - s) + 127) / 255,
            BlendMode::Overlay if b < 128 => (2 * b * s + 127) / 255,
            BlendMode::Overlay => 255 - (2 * (255 - b) * (255 - s) + 127) / 255,
        };
        dst[i] =
            ((b * da * (255 - sa) + s * sa * (255 - da) + mixed * sa * da + out / 2) / out) as u8;
    }
    dst[3] = ((out + 127) / 255) as u8;
}

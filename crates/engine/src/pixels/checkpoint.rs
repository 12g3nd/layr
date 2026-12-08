use super::{
    Document, Journal, Layer, MAX_BYTES, MAX_IMPORT, MAX_LAYERS, MAX_NAME, Source, TILE,
    image_asset,
};
use crate::{BlendMode, Crop, Effects, ElementInfo, TextSpec, Transform};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, mem, rc::Rc};

const MAGIC: &[u8] = b"LAYR\x04";
const V3: &[u8] = b"LAYR\x03";
const V2: &[u8] = b"LAYR\x02";
const CORRUPT: &str = "The saved layer stack is incomplete or invalid.";

#[derive(Serialize, Deserialize)]
struct Extras {
    transform: Transform,
    effects: Effects,
    text: Option<TextSpec>,
    element: Option<ElementInfo>,
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let (data, rest) = self.0.split_at_checked(count).ok_or(CORRUPT)?;
        self.0 = rest;
        Ok(data)
    }
    fn integer(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn blob(&mut self, limit: usize) -> Result<&'a [u8], String> {
        let n = self.integer()? as usize;
        if n > limit {
            return Err(CORRUPT.into());
        }
        self.take(n)
    }
}
fn integer(bytes: &mut Vec<u8>, n: u32) {
    bytes.extend_from_slice(&n.to_le_bytes());
}

struct Writer {
    bytes: Vec<u8>,
    parts: Vec<Rc<[u8]>>,
}
impl Writer {
    fn blob(&mut self, data: &Rc<[u8]>) {
        integer(&mut self.bytes, data.len() as u32);
        self.parts.push(mem::take(&mut self.bytes).into());
        self.parts.push(data.clone());
    }
}

impl Document {
    /// Returns immutable chunks suitable for Blob composition. Only the small descriptor
    /// chunks are allocated again for metadata edits. Image files and edited tiles are shared.
    pub fn checkpoint_parts(&self) -> Result<Vec<Rc<[u8]>>, String> {
        let modifiers = self.layers.iter().any(Layer::has_modifiers);
        let mut w = Writer {
            bytes: if modifiers { MAGIC } else { V3 }.to_vec(),
            parts: Vec::new(),
        };
        for n in [
            self.spec.width,
            self.spec.height,
            self.revision,
            self.next_id,
            self.selected,
            self.layers.len() as u32,
        ] {
            integer(&mut w.bytes, n);
        }
        let crop = self.crop;
        for n in [crop.x, crop.y, crop.width, crop.height] {
            integer(&mut w.bytes, n);
        }
        w.bytes
            .push(crop.turns | (u8::from(crop.flip_x) << 2) | (u8::from(crop.flip_y) << 3));
        for layer in &self.layers {
            let state = &layer.state;
            integer(&mut w.bytes, state.id);
            integer(&mut w.bytes, state.name.len() as u32);
            w.bytes.extend_from_slice(state.name.as_bytes());
            w.bytes.extend_from_slice(&[
                u8::from(state.visible) | (u8::from(state.locked) << 1),
                state.opacity,
                match state.blend {
                    BlendMode::Normal => 0,
                    BlendMode::Multiply => 1,
                    BlendMode::Screen => 2,
                    BlendMode::Overlay => 3,
                },
            ]);
            match &layer.source {
                Source::Base => w.bytes.push(0),
                Source::Fill(color) => {
                    w.bytes.push(1);
                    w.bytes.extend_from_slice(color);
                }
                Source::Image(asset) => {
                    w.bytes.push(if asset.embedded { 3 } else { 2 });
                    w.blob(&asset.encoded);
                }
            }
            integer(&mut w.bytes, layer.tiles.len() as u32);
            for (&(x, y), pixels) in &layer.tiles {
                integer(&mut w.bytes, x);
                integer(&mut w.bytes, y);
                w.blob(pixels);
            }
            let extended = layer.advanced() || state.text.is_some() || state.element.is_some();
            w.bytes.push(u8::from(extended));
            if extended {
                let data = serde_json::to_vec(&Extras {
                    transform: state.transform,
                    effects: state.effects,
                    text: state.text.clone(),
                    element: state.element.clone(),
                })
                .map_err(|e| e.to_string())?;
                integer(&mut w.bytes, data.len() as u32);
                w.bytes.extend_from_slice(&data);
                if let Some(original) = &layer.original {
                    w.blob(original);
                }
            }
            if modifiers {
                w.bytes.push(u8::from(layer.mask.inverted));
                integer(&mut w.bytes, layer.mask.tiles.len() as u32);
                for (&(x, y), coverage) in &layer.mask.tiles {
                    integer(&mut w.bytes, x);
                    integer(&mut w.bytes, y);
                    w.blob(coverage);
                }
                if layer.field.bytes.is_empty() {
                    integer(&mut w.bytes, 0);
                } else {
                    w.blob(&layer.field.bytes);
                }
            }
        }
        if !w.bytes.is_empty() {
            w.parts.push(w.bytes.into());
        }
        Ok(w.parts)
    }

    pub fn checkpoint(&self) -> Result<Vec<u8>, String> {
        let parts = self.checkpoint_parts()?;
        let mut bytes = Vec::with_capacity(parts.iter().map(|p| p.len()).sum());
        for piece in parts {
            bytes.extend_from_slice(&piece);
        }
        Ok(bytes)
    }

    /// Parse and validate into a new stack. A truncated write cannot partially replace the document.
    /// The base layer refers to the same immutable source used by Phase 1 projects.
    pub fn restore_checkpoint(&mut self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > MAX_BYTES + 2 * 1024 * 1024 {
            return Err(CORRUPT.into());
        }
        let mut r = Reader(bytes);
        let magic = r.take(MAGIC.len())?;
        if magic != V2 && magic != V3 && magic != MAGIC {
            return Err("The saved layer format is unsupported.".into());
        }
        if (r.integer()?, r.integer()?) != (self.spec.width, self.spec.height) {
            return Err(CORRUPT.into());
        }
        let revision = r.integer()?;
        let next_id = r.integer()?;
        let selected = r.integer()?;
        let count = r.integer()? as usize;
        if count == 0 || count > MAX_LAYERS {
            return Err(CORRUPT.into());
        }
        let crop = if magic == V2 {
            Crop::full(self.spec.width, self.spec.height)
        } else {
            let (x, y, width, height) = (r.integer()?, r.integer()?, r.integer()?, r.integer()?);
            let flags = r.take(1)?[0];
            let crop = Crop {
                x,
                y,
                width,
                height,
                turns: flags & 3,
                flip_x: flags & 4 != 0,
                flip_y: flags & 8 != 0,
            };
            if flags > 15 || !crop.valid(self.spec.width, self.spec.height) {
                return Err(CORRUPT.into());
            }
            crop
        };
        let mut layers = Vec::with_capacity(count);
        let mut ids = HashSet::with_capacity(count);
        let mut bytes_used = 0;
        let cols = self.spec.width.div_ceil(TILE);
        let rows = self.spec.height.div_ceil(TILE);
        for _ in 0..count {
            let id = r.integer()?;
            if id == 0 || id >= next_id || !ids.insert(id) {
                return Err(CORRUPT.into());
            }
            let name = std::str::from_utf8(r.blob(MAX_NAME)?)
                .map_err(|_| CORRUPT)?
                .to_owned();
            if name.trim().is_empty() {
                return Err(CORRUPT.into());
            }
            let flags = r.take(4)?;
            if flags[0] > 3 {
                return Err(CORRUPT.into());
            }
            let blend = match flags[2] {
                0 => BlendMode::Normal,
                1 => BlendMode::Multiply,
                2 => BlendMode::Screen,
                3 => BlendMode::Overlay,
                _ => return Err(CORRUPT.into()),
            };
            let (source, fill) = match flags[3] {
                0 if id == 1 => (
                    Source::Base,
                    self.base.is_none().then_some(self.spec.background),
                ),
                1 if id != 1 => {
                    let color = r.take(4)?.try_into().unwrap();
                    (Source::Fill(color), Some(color))
                }
                2 if id != 1 => (
                    Source::Image(image_asset(&self.spec, r.blob(MAX_IMPORT)?)?),
                    None,
                ),
                3 if id != 1 && magic != V2 => (
                    Source::Image(super::embedded_asset(r.blob(MAX_IMPORT)?)?),
                    None,
                ),
                _ => return Err(CORRUPT.into()),
            };
            let mut layer = Layer::new(id, name, source, fill, &self.spec);
            layer.state.visible = flags[0] & 1 != 0;
            layer.state.locked = flags[0] & 2 != 0;
            layer.state.opacity = flags[1];
            layer.state.blend = blend;
            let tiles = r.integer()?;
            if tiles > cols * rows {
                return Err(CORRUPT.into());
            }
            bytes_used += layer.bytes();
            if bytes_used > MAX_BYTES {
                return Err(CORRUPT.into());
            }
            for _ in 0..tiles {
                let tx = r.integer()?;
                let ty = r.integer()?;
                if tx >= cols || ty >= rows || layer.tiles.contains_key(&(tx, ty)) {
                    return Err(CORRUPT.into());
                }
                let size = (TILE.min(self.spec.width - tx * TILE)
                    * TILE.min(self.spec.height - ty * TILE)
                    * 4) as usize;
                let pixels = r.blob(size)?;
                if pixels.len() != size {
                    return Err(CORRUPT.into());
                }
                bytes_used += size;
                if bytes_used > MAX_BYTES {
                    return Err(CORRUPT.into());
                }
                layer.tiles.insert((tx, ty), Rc::from(pixels));
            }
            if magic != V2 {
                match r.take(1)?[0] {
                    0 => {}
                    1 => {
                        let data = r.blob(1024 * 1024)?;
                        let ext: Extras = serde_json::from_slice(data).map_err(|_| CORRUPT)?;
                        if !ext.transform.valid()
                            || !ext.effects.valid()
                            || ext.text.as_ref().is_some_and(|v| !v.valid())
                            || ext.element.as_ref().is_some_and(|v| !v.valid())
                            || (ext.text.is_some() && ext.element.is_some())
                            || ((ext.text.is_some() || ext.element.is_some())
                                && !matches!(layer.source, Source::Image(_)))
                        {
                            return Err(CORRUPT.into());
                        }
                        if ext.element.is_some() {
                            let original = r.blob(MAX_IMPORT)?;
                            if original.is_empty() {
                                return Err(CORRUPT.into());
                            }
                            bytes_used += original.len();
                            layer.original = Some(original.into());
                        }
                        let before = layer.bytes();
                        layer.state.transform = ext.transform;
                        layer.state.effects = ext.effects;
                        layer.state.text = ext.text;
                        layer.state.element = ext.element;
                        bytes_used += layer.bytes() - before;
                        if bytes_used > MAX_BYTES {
                            return Err(CORRUPT.into());
                        }
                    }
                    _ => return Err(CORRUPT.into()),
                }
            }
            if magic == MAGIC {
                layer.mask.inverted = match r.take(1)?[0] {
                    0 => false,
                    1 => true,
                    _ => return Err(CORRUPT.into()),
                };
                let (w, h) = layer.native_size();
                let count = r.integer()?;
                if count > w.div_ceil(TILE) * h.div_ceil(TILE) {
                    return Err(CORRUPT.into());
                }
                for _ in 0..count {
                    let (x, y) = (r.integer()?, r.integer()?);
                    if x >= w.div_ceil(TILE)
                        || y >= h.div_ceil(TILE)
                        || layer.mask.tiles.contains_key(&(x, y))
                    {
                        return Err(CORRUPT.into());
                    }
                    let len = (TILE.min(w - x * TILE) * TILE.min(h - y * TILE)) as usize;
                    let tile = r.blob(len)?;
                    bytes_used += len;
                    if len != tile.len() || bytes_used > MAX_BYTES {
                        return Err(CORRUPT.into());
                    }
                    layer.mask.tiles.insert((x, y), tile.into());
                }
                let bytes = r.blob(257 * 257 * 4)?;
                bytes_used += bytes.len();
                if !super::Field::valid(bytes, w, h) || bytes_used > MAX_BYTES {
                    return Err(CORRUPT.into());
                }
                layer.field.bytes = bytes.into();
            }
            layers.push(layer);
        }
        if !ids.contains(&selected) || !ids.contains(&1) || !r.0.is_empty() {
            return Err(CORRUPT.into());
        }
        self.layers = layers;
        self.crop = crop;
        self.selected = selected;
        self.next_id = next_id;
        self.revision = revision;
        self.journal = Journal::default();
        self.render();
        Ok(())
    }
}

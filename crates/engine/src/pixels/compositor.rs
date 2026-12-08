use super::{Document, Layer, Source, TILE, TileKey, composite, mul8};
use crate::{BlendMode, DocumentSpec, LayerState};
use image::RgbaImage;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rect {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

impl Rect {
    fn tile(doc: &DocumentSpec, (x, y): TileKey) -> Self {
        let (left, top) = (x * TILE, y * TILE);
        Self {
            left,
            top,
            width: TILE.min(doc.width - left),
            height: TILE.min(doc.height - top),
        }
    }

    fn intersect(self, other: Self) -> Option<Self> {
        let left = self.left.max(other.left);
        let top = self.top.max(other.top);
        let right = (self.left + self.width).min(other.left + other.width);
        let bottom = (self.top + self.height).min(other.top + other.height);
        (right > left && bottom > top).then(|| Self {
            left,
            top,
            width: right - left,
            height: bottom - top,
        })
    }

    fn rows_mut(self, dest: &mut [u8], stride: u32) -> impl Iterator<Item = &mut [[u8; 4]]> {
        let start = (self.top * stride * 4) as usize;
        dest[start..]
            .chunks_exact_mut((stride * 4) as usize)
            .take(self.height as usize)
            .map(move |row| {
                &mut row.as_chunks_mut::<4>().0
                    [self.left as usize..(self.left + self.width) as usize]
            })
    }

    fn fill(self, dest: &mut [u8], stride: u32, color: [u8; 4]) {
        // The same tiny line is copied to each row using bulk memory operations.
        let line = [color; TILE as usize];
        for row in self.rows_mut(dest, stride) {
            row.copy_from_slice(&line[..row.len()]);
        }
    }
}

enum Plane<'a> {
    Solid([u8; 4]),
    Image { raw: &'a [u8], bounds: Rect },
}

impl Layer {
    fn plane<'a>(
        &'a self,
        base: Option<&'a RgbaImage>,
        doc: &DocumentSpec,
        key: TileKey,
        tile: Rect,
    ) -> Plane<'a> {
        if let Some(raw) = self.tiles.get(&key) {
            return Plane::Image { raw, bounds: tile };
        }
        let (image, left, top) = match &self.source {
            Source::Fill(color) => return Plane::Solid(*color),
            Source::Base => match base {
                None => return Plane::Solid(doc.background),
                Some(image) => (image, 0, 0),
            },
            Source::Image(asset) => (&asset.image, asset.left, asset.top),
        };
        Plane::Image {
            raw: image.as_raw(),
            bounds: Rect {
                left,
                top,
                width: image.width(),
                height: image.height(),
            },
        }
    }
}

enum Backdrop {
    Empty,
    Solid([u8; 4]),
    Pixels,
}

impl Document {
    pub(super) fn render(&mut self) {
        let (w, h) = self.output_size();
        if !self.flat() {
            self.rgba = self.composite_range(self.layers.len());
            return;
        }
        self.rgba.resize((w * h * 4) as usize, 0);
        for y in 0..self.spec.height.div_ceil(TILE) {
            for x in 0..self.spec.width.div_ceil(TILE) {
                self.render_tile((x, y));
            }
        }
    }

    pub(super) fn render_tile(&mut self, key: TileKey) {
        let stride = self.spec.width;
        let tile = Rect::tile(&self.spec, key);
        let mut backdrop = Backdrop::Empty;
        for layer in self
            .layers
            .iter()
            .filter(|l| l.state.visible && l.state.opacity != 0)
        {
            let state = &layer.state;
            match layer.plane(self.base.as_ref(), &self.spec, key, tile) {
                Plane::Solid(mut src) => match &mut backdrop {
                    Backdrop::Empty => {
                        src[3] = mul8(src[3], state.opacity);
                        backdrop = Backdrop::Solid(src);
                    }
                    Backdrop::Solid(color) => composite(color, src, state.opacity, state.blend),
                    Backdrop::Pixels
                        if src[3] == 255
                            && state.opacity == 255
                            && state.blend == BlendMode::Normal =>
                    {
                        backdrop = Backdrop::Solid(src);
                    }
                    Backdrop::Pixels if src[3] != 0 => {
                        for row in tile.rows_mut(&mut self.rgba, stride) {
                            for dst in row {
                                composite(dst, src, state.opacity, state.blend);
                            }
                        }
                    }
                    Backdrop::Pixels => {}
                },
                Plane::Image { raw, bounds } => {
                    let Some(area) = tile.intersect(bounds) else {
                        if matches!(backdrop, Backdrop::Empty) {
                            backdrop = Backdrop::Solid([0; 4]);
                        }
                        continue;
                    };
                    let first = matches!(backdrop, Backdrop::Empty);
                    match backdrop {
                        Backdrop::Solid(color) => tile.fill(&mut self.rgba, stride, color),
                        Backdrop::Empty if area != tile => {
                            tile.fill(&mut self.rgba, stride, [0; 4])
                        }
                        _ => {}
                    }
                    for (dy, dst) in area.rows_mut(&mut self.rgba, stride).enumerate() {
                        let start = ((area.top + dy as u32 - bounds.top) * bounds.width + area.left
                            - bounds.left) as usize;
                        let src = &raw.as_chunks::<4>().0[start..start + dst.len()];
                        composite_row(dst, src, state, first);
                    }
                    backdrop = Backdrop::Pixels;
                }
            }
        }
        match backdrop {
            Backdrop::Empty => tile.fill(&mut self.rgba, stride, [0; 4]),
            Backdrop::Solid(color) => tile.fill(&mut self.rgba, stride, color),
            Backdrop::Pixels => {}
        }
    }
}

pub(super) fn composite_row(dst: &mut [[u8; 4]], src: &[[u8; 4]], layer: &LayerState, first: bool) {
    if first {
        dst.copy_from_slice(src);
        if layer.opacity != 255 {
            for pixel in dst {
                pixel[3] = mul8(pixel[3], layer.opacity);
            }
        }
    } else {
        for (target, source) in dst.iter_mut().zip(src) {
            composite(target, *source, layer.opacity, layer.blend);
        }
    }
}

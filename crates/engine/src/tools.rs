use serde::{Deserialize, Serialize};

/// Position and size before rotation, in coordinates of the uncropped document.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub rotation: f32,
}

impl Transform {
    pub fn valid(self) -> bool {
        [self.x, self.y, self.rotation]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 1_000_000.)
            && [self.width, self.height]
                .iter()
                .all(|v| (0.01..=1_000_000.).contains(v))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub turns: u8,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl Crop {
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
            turns: 0,
            flip_x: false,
            flip_y: false,
        }
    }
    pub fn valid(self, w: u32, h: u32) -> bool {
        self.turns < 4
            && self.width > 0
            && self.height > 0
            && self.x.checked_add(self.width).is_some_and(|v| v <= w)
            && self.y.checked_add(self.height).is_some_and(|v| v <= h)
    }
    pub fn output_size(self) -> (u32, u32) {
        if self.turns % 2 == 1 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
    /// Continuous pixel-edge coordinates. Integer pixel centers lie at n + 0.5.
    pub fn from_document(self, x: f32, y: f32) -> [f32; 2] {
        let (w, h) = (self.width as f32, self.height as f32);
        let (mut x, mut y) = (x - self.x as f32, y - self.y as f32);
        if self.flip_x {
            x = w - x;
        }
        if self.flip_y {
            y = h - y;
        }
        match self.turns {
            1 => [h - y, x],
            2 => [w - x, h - y],
            3 => [y, w - x],
            _ => [x, y],
        }
    }
    pub fn to_document(self, x: f32, y: f32) -> [f32; 2] {
        let (w, h) = (self.width as f32, self.height as f32);
        let [mut x, mut y] = match self.turns {
            1 => [y, h - x],
            2 => [w - x, h - y],
            3 => [w - y, x],
            _ => [x, y],
        };
        if self.flip_x {
            x = w - x;
        }
        if self.flip_y {
            y = h - y;
        }
        [x + self.x as f32, y + self.y as f32]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Effects {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub temperature: f32,
    pub grayscale: bool,
    pub blur: u8,
}
impl Effects {
    pub fn valid(self) -> bool {
        (-3.0..=3.0).contains(&self.exposure)
            && self.blur <= 16
            && [self.contrast, self.saturation, self.temperature]
                .iter()
                .all(|v| (-1.0..=1.0).contains(v))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Brush {
    pub size: f32,
    pub color: [u8; 4],
    pub opacity: u8,
    pub erase: bool,
    #[serde(default)]
    pub softness: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextSpec {
    pub content: String,
    pub font: String,
    pub size: f32,
    pub align: TextAlign,
    pub color: [u8; 4],
}
impl TextSpec {
    pub fn valid(&self) -> bool {
        !self.content.trim().is_empty()
            && self.content.len() <= 32768
            && !self.font.is_empty()
            && self.font.len() <= 128
            && (1.0..=4096.0).contains(&self.size)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElementInfo {
    /// Natural placement size before fitting to the document, independent of raster-cache resolution.
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    pub source: String,
    pub author: String,
    pub license: String,
    pub license_url: String,
    pub notice: String,
    pub mime: String,
    pub source_url: String,
}
impl ElementInfo {
    pub fn valid(&self) -> bool {
        !self.source.is_empty()
            && ((self.width == 0 && self.height == 0)
                || (self.width > 0
                    && self.height > 0
                    && self.width <= 1_000_000
                    && self.height <= 1_000_000))
            && [
                &self.source,
                &self.author,
                &self.license,
                &self.license_url,
                &self.notice,
                &self.mime,
                &self.source_url,
            ]
            .iter()
            .all(|s| s.len() <= 32768)
    }
}
/// Continuous positions refer to the original document. Diameter and feather use
/// document pixels regardless of zoom, crop or layer transform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskShape {
    Rectangle,
    Ellipse,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MaskEdit {
    Stroke {
        keep: bool,
        size: f32,
        feather: f32,
        points: Vec<[f32; 2]>,
    },
    Shape {
        shape: MaskShape,
        from: [f32; 2],
        to: [f32; 2],
        feather: f32,
    },
    Invert,
    Reset,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RetouchMode {
    Clone,
    Heal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LiquifyMode {
    Push,
    Expand,
    Pinch,
    Restore,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiquifyStroke {
    pub mode: LiquifyMode,
    pub size: f32,
    pub strength: f32,
    pub points: Vec<[f32; 2]>,
}

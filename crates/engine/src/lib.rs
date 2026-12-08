use serde::{Deserialize, Serialize};
mod export;
pub mod svg;
mod tools;
pub use export::*;
pub use tools::*;

pub const MAX_EDGE: u32 = 8192;
pub const MAX_PIXELS: u64 = 16_777_216;

pub fn validate_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("Width and height must be at least one pixel.".into());
    }
    if width > MAX_EDGE || height > MAX_EDGE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(format!(
            "Choose an image up to {MAX_EDGE} px per side and 16 megapixels in total."
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentSpec {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub background: [u8; 4],
}

impl DocumentSpec {
    pub fn validate(&self) -> Result<(), String> {
        validate_dimensions(self.width, self.height)
    }
}

/// CSS-pixel view of a centered document. Pan is relative to the centered position.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
    pub dpr: f64,
    pub zoom: f64,
    pub pan_x: f64,
    pub pan_y: f64,
}

pub type LayerId = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerState {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub opacity: u8,
    pub blend: BlendMode,
    /// A uniform layer can be previewed without requesting a thumbnail.
    pub fill: Option<[u8; 4]>,
    pub transform: Transform,
    pub effects: Effects,
    pub text: Option<TextSpec>,
    pub element: Option<ElementInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerView {
    /// Bottom to top, matching paint order.
    pub layers: Vec<LayerState>,
    pub selected: LayerId,
    pub revision: u32,
    pub can_undo: bool,
    pub can_redo: bool,
    pub crop: Crop,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LayerEdit {
    Add {
        name: String,
        color: [u8; 4],
    },
    Select {
        id: LayerId,
    },
    SetLocked {
        id: LayerId,
        locked: bool,
    },
    SetVisible {
        id: LayerId,
        visible: bool,
    },
    SetOpacity {
        id: LayerId,
        opacity: u8,
    },
    SetBlend {
        id: LayerId,
        blend: BlendMode,
    },
    Move {
        id: LayerId,
        index: usize,
    },
    Pick {
        x: f32,
        y: f32,
    },
    SetTransform {
        id: LayerId,
        transform: Transform,
    },
    SetCrop {
        crop: Crop,
    },
    SetEffects {
        id: LayerId,
        effects: Effects,
    },
    Stroke {
        id: LayerId,
        brush: Brush,
        points: Vec<[f32; 2]>,
    },
    Mask {
        id: LayerId,
        edit: MaskEdit,
    },
    Retouch {
        id: LayerId,
        mode: RetouchMode,
        source: [f32; 2],
        size: f32,
        opacity: u8,
        points: Vec<[f32; 2]>,
    },
    Liquify {
        id: LayerId,
        stroke: LiquifyStroke,
    },
    Undo,
    Redo,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Command {
    Open {
        document: DocumentSpec,
        worker_canvas: bool,
    },
    View(Viewport),
    Edit(LayerEdit),
    PreviewLiquify {
        id: LayerId,
        stroke: Option<LiquifyStroke>,
    },
    PreviewEffects {
        id: LayerId,
        effects: Option<Effects>,
    },
    PreviewTransform {
        id: LayerId,
        transform: Option<Transform>,
    },
    PreviewCrop {
        crop: Option<Crop>,
    },
    SetText {
        id: Option<LayerId>,
        text: TextSpec,
        center: [f32; 2],
    },
    AddElement {
        name: String,
        info: ElementInfo,
        center: [f32; 2],
    },
    PreviewOpacity {
        id: LayerId,
        opacity: Option<u8>,
    },
    AddImage {
        name: String,
    },
    DownloadPng,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Reply {
    Boot { worker_gl: bool },
    Ready,
    Upload,
    Refresh,
    Previewed,
    Layers { view: LayerView, changed: bool },
    EditError(String),
    Png,
    Error(String),
}

#[cfg(feature = "pixels")]
mod pixels;
#[cfg(feature = "pixels")]
pub use pixels::Document;
#[cfg(feature = "pixels")]
pub use pixels::{ExportArt, ExportLayer, ExportRaster};
#[cfg(feature = "pixels")]
pub use pixels::{LiquifyPreview, LiquifySource};

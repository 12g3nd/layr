use super::{scope, send};
use base64::{Engine, engine::general_purpose::STANDARD};
use js_sys::{Array, Uint8Array};
use pixlr_engine::{Command, Document, LayerEdit, LayerId, Reply, Viewport};
use pixlr_renderer::{EffectLayer, FrameAction, gpu::Gpu, js_error, packet};
use std::{
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
};
use wasm_bindgen::JsValue;
use web_sys::Blob;

pub struct Workspace {
    pub document: Document,
    gpu: Option<Gpu>,
    viewport: Option<Viewport>,
    preview_pixels: Vec<u8>,
    previewing: bool,
    effect_target: Option<(LayerId, bool)>,
    sent_thumbnails: HashSet<LayerId>,
    asset_blobs: HashMap<*const u8, (Weak<[u8]>, Blob)>,
}

fn png_url(bytes: &[u8]) -> String {
    let mut url = String::from("data:image/png;base64,");
    STANDARD.encode_string(bytes, &mut url);
    url
}

impl Workspace {
    pub fn new(document: Document, gpu: Option<Gpu>) -> Self {
        Self {
            document,
            gpu,
            viewport: None,
            preview_pixels: Vec::new(),
            previewing: false,
            effect_target: None,
            sent_thumbnails: HashSet::new(),
            asset_blobs: HashMap::new(),
        }
    }

    pub fn draw(&mut self, view: Viewport) -> Result<(), String> {
        self.viewport = Some(view);
        if let Some(gpu) = &self.gpu {
            gpu.draw(view)?;
        }
        Ok(())
    }

    pub fn transfer_pixels(reply: Reply, size: (u32, u32), pixels: &[u8]) -> Result<(), String> {
        let data = Uint8Array::from(pixels).buffer();
        let message = packet(&reply)?;
        message.push(&data);
        message.push(&JsValue::from(size.0));
        message.push(&JsValue::from(size.1));
        scope()
            .post_message_with_transfer(&message, &Array::of1(&data))
            .map_err(js_error)
    }

    fn refresh(&self, size: (u32, u32), pixels: &[u8]) -> Result<(), String> {
        if let Some(gpu) = &self.gpu {
            gpu.update_pixels(size, pixels)?;
            if let Some(view) = self.viewport {
                gpu.draw(view)?;
            }
        } else {
            Self::transfer_pixels(Reply::Refresh, size, pixels)?;
        }
        Ok(())
    }

    fn frame(&self, frame: FrameAction, pixels: &[u8]) -> Result<(), String> {
        if let Some(gpu) = self.gpu.as_ref() {
            let redraw = matches!(
                frame,
                FrameAction::Adjust(_) | FrameAction::Warp { .. } | FrameAction::Clear
            );
            gpu.effect_frame(frame, pixels)?;
            if let Some(view) = self.viewport
                && redraw
            {
                gpu.draw(view)?;
            }
        } else {
            let message = packet(&Reply::Refresh)?;
            message.push(&packet(&frame)?.get(0));
            if pixels.is_empty() {
                scope().post_message(&message).map_err(js_error)?;
            } else {
                let buffer = Uint8Array::from(pixels).buffer();
                message.push(&buffer);
                scope()
                    .post_message_with_transfer(&message, &Array::of1(&buffer))
                    .map_err(js_error)?;
            }
        }
        Ok(())
    }

    fn plane(&self, kind: EffectLayer, pixels: &[u8]) -> Result<(), String> {
        let (texels, _) = pixels.as_chunks::<4>();
        let first = texels.first().ok_or("Empty layer plane.")?;
        let data = if texels.iter().all(|p| p == first) {
            &first[..]
        } else {
            pixels
        };
        self.frame(FrameAction::Layer(kind), data)
    }

    fn prepare_planes(&mut self, id: LayerId, warp: bool) -> Result<(), String> {
        if self.effect_target != Some((id, warp)) {
            self.cancel_preview()?;
            let layers = self.document.view().layers;
            let index = layers
                .iter()
                .position(|layer| layer.id == id)
                .ok_or("The selected layer no longer exists.")?;
            if layers[index].locked {
                return Err("Unlock this layer before adjusting it.".into());
            }
            self.effect_target = Some((id, warp));
            self.frame(
                FrameAction::Begin {
                    size: self.document.output_size(),
                },
                &[],
            )?;
            self.plane(EffectLayer::Backdrop, &self.document.composite_below(id)?)?;
            for (offset, layer) in layers[index..].iter().enumerate() {
                let kind = if offset == 0 {
                    EffectLayer::Selected {
                        opacity: if layer.visible { layer.opacity } else { 0 },
                        blend: layer.blend,
                    }
                } else if layer.visible && layer.opacity != 0 {
                    EffectLayer::Above {
                        opacity: layer.opacity,
                        blend: layer.blend,
                    }
                } else {
                    continue;
                };
                if warp && offset == 0 {
                    // The active plane is generated by the warp pass before the usual effects and blend passes.
                    self.frame(FrameAction::Layer(kind), &[0; 4])?;
                    let s = self.document.liquify_preview_source(id)?;
                    let size = (s.width, s.height);
                    self.frame(
                        FrameAction::WarpSource {
                            size,
                            output_to_local: s.output_to_local,
                        },
                        &s.pixels,
                    )?;
                    if s.mask.is_empty() {
                        self.frame(FrameAction::WarpMask { size: (1, 1) }, &[255])?
                    } else {
                        self.frame(FrameAction::WarpMask { size }, &s.mask)?
                    }
                } else {
                    let pixels = self.document.layer_pixels(layer.id, offset == 0)?;
                    self.plane(kind, &pixels)?;
                }
            }
        }
        Ok(())
    }

    fn clear_effects(&mut self) -> Result<(), String> {
        if self.effect_target.take().is_some() {
            self.frame(FrameAction::Clear, &[])?;
        }
        Ok(())
    }

    pub fn preview(&mut self, command: Command) -> Result<(), String> {
        if let Command::PreviewEffects {
            id,
            effects: Some(effects),
        } = command
        {
            if !effects.valid() {
                return Err("The adjustment values are out of range.".into());
            }
            self.prepare_planes(id, false)?;
            return self.frame(FrameAction::Adjust(effects), &[]);
        }
        if let Command::PreviewLiquify {
            id,
            stroke: Some(ref stroke),
        } = command
        {
            self.prepare_planes(id, true)?;
            let f = self.document.liquify_preview_field(id, stroke)?;
            let effects = self
                .document
                .view()
                .layers
                .into_iter()
                .find(|l| l.id == id)
                .ok_or("The liquify layer no longer exists.")?
                .effects;
            return self.frame(
                FrameAction::Warp {
                    size: (f.width, f.height),
                    step: f.step,
                    effects,
                },
                &f.bytes,
            );
        }
        self.clear_effects()?;
        let mut size = self.document.output_size();
        match command {
            Command::PreviewOpacity {
                id,
                opacity: Some(opacity),
            } => self
                .document
                .preview_opacity(id, opacity, &mut self.preview_pixels)?,
            Command::PreviewTransform {
                id,
                transform: Some(transform),
            } => self
                .document
                .preview_transform(id, transform, &mut self.preview_pixels)?,
            Command::PreviewCrop { crop: Some(crop) } => {
                size = crop.output_size();
                self.document.preview_crop(crop, &mut self.preview_pixels)?;
            }
            _ => return self.cancel_preview(),
        };
        self.previewing = true;
        self.refresh(size, &self.preview_pixels)
    }

    pub fn cancel_preview(&mut self) -> Result<(), String> {
        self.clear_effects()?;
        if self.previewing {
            self.previewing = false;
            self.refresh(self.document.output_size(), &self.document.rgba)?;
        }
        Ok(())
    }

    pub fn invalidate_thumbnail(&mut self, id: LayerId) {
        self.sent_thumbnails.remove(&id);
    }

    pub fn invalidate_for_edit(&mut self, edit: &LayerEdit) {
        match edit {
            LayerEdit::Stroke { id, .. }
            | LayerEdit::Mask { id, .. }
            | LayerEdit::Retouch { id, .. }
            | LayerEdit::Liquify { id, .. }
            | LayerEdit::SetTransform { id, .. }
            | LayerEdit::SetEffects { id, .. } => self.invalidate_thumbnail(*id),
            LayerEdit::Undo | LayerEdit::Redo | LayerEdit::SetCrop { .. } => {
                self.sent_thumbnails.clear()
            }
            _ => {}
        }
    }

    fn checkpoint_blob(&mut self) -> Result<Blob, String> {
        // Blob composition shares immutable encoded assets across saves. A lock
        // or opacity change only copies the small revision header out of WASM.
        self.asset_blobs
            .retain(|_, (weak, _)| weak.strong_count() > 0);
        let slices = self.document.checkpoint_parts()?;
        let parts = Array::new();
        for slice in slices {
            let key = slice.as_ptr();
            if let Some((_, blob)) = self.asset_blobs.get(&key) {
                parts.push(blob);
                continue;
            }
            let buffer = Uint8Array::from(&slice[..]);
            if Rc::strong_count(&slice) > 1 {
                let blob =
                    Blob::new_with_u8_array_sequence(&Array::of1(&buffer)).map_err(js_error)?;
                parts.push(&blob);
                self.asset_blobs.insert(key, (Rc::downgrade(&slice), blob));
            } else {
                parts.push(&buffer);
            }
        }
        Blob::new_with_blob_sequence(&parts).map_err(js_error)
    }

    pub fn publish_layers(&mut self, changed: bool, pixels_changed: bool) -> Result<(), String> {
        let view = self.document.view();
        let thumbnails = Array::new();
        let mut raster_ids = HashSet::new();
        for layer in &view.layers {
            if layer.fill.is_some() {
                continue;
            }
            raster_ids.insert(layer.id);
            if !self.sent_thumbnails.contains(&layer.id)
                && let Ok(bytes) = self.document.layer_thumbnail_png(layer.id, 96)
            {
                thumbnails.push(&Array::of2(
                    &JsValue::from(layer.id),
                    &JsValue::from(png_url(&bytes)),
                ));
            }
        }
        let message = packet(&Reply::Layers { view, changed })?;
        let checkpoint = if changed {
            self.checkpoint_blob()?.into()
        } else {
            JsValue::NULL
        };
        message.push(&checkpoint);
        let thumbnail = if pixels_changed {
            self.document
                .thumbnail_png(192)
                .ok()
                .map(|bytes| png_url(&bytes))
        } else {
            None
        };
        message.push(&thumbnail.map(JsValue::from).unwrap_or(JsValue::NULL));
        message.push(&thumbnails);
        scope().post_message(&message).map_err(js_error)?;
        self.sent_thumbnails = raster_ids;
        Ok(())
    }

    pub fn commit(&mut self, changed: bool, affects_pixels: bool) -> Result<(), String> {
        // A preview failure must still deliver the committed document for recovery.
        let pixels_changed = changed && affects_pixels;
        self.clear_effects()?;
        let preview = if pixels_changed || self.previewing {
            self.previewing = false;
            self.refresh(self.document.output_size(), &self.document.rgba)
        } else {
            Ok(())
        };
        self.publish_layers(changed, pixels_changed)?;
        if let Err(error) = preview {
            send(Reply::Error(error))?;
        }
        Ok(())
    }
}

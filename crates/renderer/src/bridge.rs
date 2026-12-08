use super::{
    FrameAction,
    gpu::{Gpu, Surface},
    js_error, packet, unpack,
};
use js_sys::{Array, Uint8Array};
use pixlr_engine::{
    Command, Crop, DocumentSpec, Effects, ElementInfo, LayerEdit, LayerId, LayerView, Reply,
    TextSpec, Transform, Viewport,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{Blob, ErrorEvent, HtmlCanvasElement, MessageEvent, Worker};

pub enum RenderEvent {
    Ready {
        worker: bool,
    },
    Layers {
        view: LayerView,
        checkpoint: Option<Blob>,
        thumbnail: Option<String>,
        layer_thumbnails: Vec<(LayerId, String)>,
    },
    EditError(String),
    PreviewError(String),
    Error(String),
    Png(Blob),
}

fn pixel_size(parts: &Array) -> Result<(u32, u32), String> {
    let dimension = |index| {
        parts
            .get(index)
            .as_f64()
            .filter(|v| *v > 0. && *v <= pixlr_engine::MAX_EDGE as f64)
            .map(|v| v as u32)
            .ok_or("Invalid preview dimensions.".to_owned())
    };
    Ok((dimension(2)?, dimension(3)?))
}

struct Session {
    worker: Worker,
    canvas: HtmlCanvasElement,
    document: DocumentSpec,
    source: RefCell<Option<Blob>>,
    checkpoint: RefCell<Option<Blob>>,
    local_gl: RefCell<Option<Gpu>>,
    ready: Cell<bool>,
    view: Cell<Option<Viewport>>,
    preview_in_flight: Cell<bool>,
    queued_preview: RefCell<Option<Command>>,
    notify: Box<dyn Fn(RenderEvent)>,
}

impl Session {
    fn draw(&self) -> Result<(), String> {
        let Some(view) = self.view.get() else {
            return Ok(());
        };
        if let Some(gl) = self.local_gl.borrow().as_ref() {
            gl.draw(view)
        } else {
            self.worker
                .post_message(packet(&Command::View(view))?.as_ref())
                .map_err(js_error)
        }
    }

    fn ready(&self, worker: bool) -> Result<(), String> {
        self.ready.set(true);
        self.draw()?;
        (self.notify)(RenderEvent::Ready { worker });
        Ok(())
    }

    fn send_preview(&self, command: &Command) -> Result<(), String> {
        let message = packet(command)?;
        self.worker.post_message(&message).map_err(js_error)?;
        self.preview_in_flight.set(true);
        Ok(())
    }

    fn receive(&self, data: JsValue) -> Result<(), String> {
        let (reply, parts) = unpack::<Reply>(data)?;
        match reply {
            Reply::Boot { worker_gl } => {
                let canvas = if worker_gl {
                    self.canvas.transfer_control_to_offscreen().ok()
                } else {
                    None
                };
                let message = packet(&Command::Open {
                    document: self.document.clone(),
                    worker_canvas: canvas.is_some(),
                })?;
                let transfer = Array::new();
                if let Some(canvas) = canvas {
                    transfer.push(&canvas);
                    message.push(&canvas);
                } else {
                    message.push(&JsValue::NULL);
                }
                message.push(
                    &self
                        .source
                        .borrow_mut()
                        .take()
                        .map(JsValue::from)
                        .unwrap_or(JsValue::NULL),
                );
                message.push(
                    &self
                        .checkpoint
                        .take()
                        .map(JsValue::from)
                        .unwrap_or(JsValue::NULL),
                );
                self.worker
                    .post_message_with_transfer(&message, &transfer)
                    .map_err(js_error)
            }
            Reply::Ready => self.ready(true),
            Reply::Upload => {
                let pixels = Uint8Array::new(&parts.get(1)).to_vec();
                let gpu = Gpu::new(
                    Surface::Html(self.canvas.clone()),
                    pixel_size(&parts)?,
                    &pixels,
                )?;
                self.local_gl.replace(Some(gpu));
                self.ready(false)
            }
            Reply::Refresh => {
                let local = self.local_gl.borrow();
                let gpu = local.as_ref().ok_or("The preview is unavailable.")?;
                if let Some(action) = parts.get(1).as_string() {
                    let action: FrameAction =
                        serde_json::from_str(&action).map_err(|e| e.to_string())?;
                    let redraw = matches!(
                        action,
                        FrameAction::Adjust(_) | FrameAction::Warp { .. } | FrameAction::Clear
                    );
                    let data = parts.get(2);
                    let pixels = if data.is_undefined() {
                        Vec::new()
                    } else {
                        Uint8Array::new(&data).to_vec()
                    };
                    if let Err(error) = gpu.effect_frame(action, &pixels) {
                        let _ = gpu.effect_frame(FrameAction::Clear, &[]);
                        (self.notify)(RenderEvent::PreviewError(error));
                    }
                    if redraw && let Some(view) = self.view.get() {
                        gpu.draw(view)?;
                    }
                    return Ok(());
                }
                let pixels = Uint8Array::new(&parts.get(1)).to_vec();
                gpu.update_pixels(pixel_size(&parts)?, &pixels)?;
                if let Some(view) = self.view.get() {
                    gpu.draw(view)?;
                }
                Ok(())
            }
            Reply::Layers { view, changed } => {
                let checkpoint = if changed {
                    Some(
                        parts
                            .get(1)
                            .dyn_into::<Blob>()
                            .map_err(|_| "The worker did not return the project checkpoint.")?,
                    )
                } else {
                    None
                };
                let thumbnails = Array::from(&parts.get(3));
                let mut layer_thumbnails = Vec::with_capacity(thumbnails.length() as usize);
                for pair in thumbnails.iter() {
                    let pair = Array::from(&pair);
                    let id = pair.get(0).as_f64().ok_or("Missing layer ID.")? as LayerId;
                    let url = pair.get(1).as_string().ok_or("Missing layer thumbnail.")?;
                    layer_thumbnails.push((id, url));
                }
                (self.notify)(RenderEvent::Layers {
                    view,
                    checkpoint,
                    thumbnail: parts.get(2).as_string(),
                    layer_thumbnails,
                });
                Ok(())
            }
            Reply::Png => {
                let blob = parts.get(1).dyn_into::<Blob>().map_err(js_error)?;
                (self.notify)(RenderEvent::Png(blob));
                Ok(())
            }
            Reply::Previewed => {
                self.preview_in_flight.set(false);
                if let Some(error) = parts.get(1).as_string() {
                    (self.notify)(RenderEvent::PreviewError(error));
                }
                if let Some(command) = self.queued_preview.take() {
                    self.send_preview(&command)?;
                }
                Ok(())
            }
            Reply::Error(error) => Err(error),
            Reply::EditError(error) => {
                (self.notify)(RenderEvent::EditError(error));
                Ok(())
            }
        }
    }
}

pub struct RendererHandle {
    session: Rc<Session>,
    _message: Closure<dyn FnMut(MessageEvent)>,
    _error: Closure<dyn FnMut(ErrorEvent)>,
}

pub fn attach(
    canvas: HtmlCanvasElement,
    doc: DocumentSpec,
    source: Option<Blob>,
    checkpoint: Option<Blob>,
    on_event: impl Fn(RenderEvent) + 'static,
) -> Result<RendererHandle, String> {
    doc.validate()?;
    let worker =
        Worker::new(concat!("./layr-worker.js?v=", env!("LAYR_WORKER_BUILD"))).map_err(js_error)?;
    let session = Rc::new(Session {
        worker,
        canvas,
        document: doc,
        source: RefCell::new(source),
        checkpoint: RefCell::new(checkpoint),
        local_gl: RefCell::new(None),
        ready: Cell::new(false),
        view: Cell::new(None),
        preview_in_flight: Cell::new(false),
        queued_preview: RefCell::new(None),
        notify: Box::new(on_event),
    });
    let weak = Rc::downgrade(&session);
    let message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        if let Some(session) = weak.upgrade()
            && let Err(e) = session.receive(event.data())
        {
            (session.notify)(RenderEvent::Error(e));
        }
    });
    let weak = Rc::downgrade(&session);
    let error = Closure::<dyn FnMut(ErrorEvent)>::new(move |event: ErrorEvent| {
        if let Some(session) = weak.upgrade() {
            (session.notify)(RenderEvent::Error(format!(
                "The render worker stopped: {}",
                event.message()
            )));
        }
    });
    session
        .worker
        .set_onmessage(Some(message.as_ref().unchecked_ref()));
    session
        .worker
        .set_onerror(Some(error.as_ref().unchecked_ref()));
    Ok(RendererHandle {
        session,
        _message: message,
        _error: error,
    })
}

impl RendererHandle {
    fn send(&self, command: &Command, attachments: &[&Blob]) -> Result<(), String> {
        if !self.session.ready.get() {
            return Err("The image is still loading.".into());
        }
        let message = packet(command)?;
        for blob in attachments {
            message.push(blob);
        }
        self.session
            .worker
            .post_message(&message)
            .map_err(js_error)?;
        // A commit or export supersedes any slider position not yet sent.
        self.session.queued_preview.take();
        Ok(())
    }

    pub fn edit(&self, edit: LayerEdit) -> Result<(), String> {
        self.send(&Command::Edit(edit), &[])
    }

    pub fn preview_opacity(&self, id: LayerId, opacity: Option<u8>) -> Result<(), String> {
        self.preview(Command::PreviewOpacity { id, opacity })
    }

    fn preview(&self, command: Command) -> Result<(), String> {
        if !self.session.ready.get() {
            return Err("The image is still loading.".into());
        }
        if self.session.preview_in_flight.get() {
            self.session.queued_preview.replace(Some(command));
            Ok(())
        } else {
            self.session.send_preview(&command)
        }
    }

    pub fn preview_effects(&self, id: LayerId, effects: Option<Effects>) -> Result<(), String> {
        self.preview(Command::PreviewEffects { id, effects })
    }

    pub fn preview_liquify(
        &self,
        id: LayerId,
        stroke: Option<pixlr_engine::LiquifyStroke>,
    ) -> Result<(), String> {
        self.preview(Command::PreviewLiquify { id, stroke })
    }

    pub fn preview_transform(
        &self,
        id: LayerId,
        transform: Option<Transform>,
    ) -> Result<(), String> {
        self.preview(Command::PreviewTransform { id, transform })
    }

    pub fn preview_crop(&self, crop: Option<Crop>) -> Result<(), String> {
        self.preview(Command::PreviewCrop { crop })
    }

    pub fn set_text(
        &self,
        id: Option<LayerId>,
        text: TextSpec,
        center: [f32; 2],
        png: Blob,
    ) -> Result<(), String> {
        self.send(&Command::SetText { id, text, center }, &[&png])
    }

    pub fn add_element(
        &self,
        name: String,
        info: ElementInfo,
        center: [f32; 2],
        png: Blob,
        original: Blob,
    ) -> Result<(), String> {
        self.send(
            &Command::AddElement { name, info, center },
            &[&png, &original],
        )
    }

    pub fn add_image(&self, name: String, blob: Blob) -> Result<(), String> {
        self.send(&Command::AddImage { name }, &[&blob])
    }

    pub fn set_viewport(&self, view: Viewport) -> Result<(), String> {
        self.session.view.set(Some(view));
        if self.session.ready.get() {
            self.session.draw()?;
        }
        Ok(())
    }

    pub fn download_png(&self) -> Result<(), String> {
        self.send(&Command::DownloadPng, &[])
    }
}

impl Drop for RendererHandle {
    fn drop(&mut self) {
        self.session.worker.set_onmessage(None);
        self.session.worker.set_onerror(None);
        self.session.worker.terminate();
    }
}

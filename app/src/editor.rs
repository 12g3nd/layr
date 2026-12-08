mod camera;
mod elements;
mod export;
mod layers;
mod tools;

use camera::Camera;
use layers::{LayerPanel, LayerStrip};
use leptos::{html, prelude::*};
use pixlr_engine::{LayerEdit, LayerView};
use pixlr_renderer::{RenderEvent, RendererHandle};
use std::{cell::Cell, collections::BTreeMap, rc::Rc};
use tools::{SettingsPanel, Tool, ToolOverlay, Tools};
use wasm_bindgen::{closure::Closure, JsCast};
use web_sys::{
    Blob, File, HtmlAnchorElement, HtmlCanvasElement, KeyboardEvent, PointerEvent, ResizeObserver,
};

use crate::project::Project;

#[derive(Clone, Copy, PartialEq)]
enum CursorTool {
    Hand,
    Zoom,
}

struct LiveCanvas {
    renderer: RendererHandle,
    observer: ResizeObserver,
    resize_callback: Closure<dyn FnMut()>,
    frame: Rc<Cell<Option<i32>>>,
    paint_callback: Closure<dyn FnMut()>,
}

impl LiveCanvas {
    fn schedule_draw(&self) -> Result<(), String> {
        if self.frame.get().is_none() {
            let window = web_sys::window().ok_or("The preview window is unavailable.")?;
            let id = window
                .request_animation_frame(self.paint_callback.as_ref().unchecked_ref())
                .map_err(|_| "The browser could not update the preview.")?;
            self.frame.set(Some(id));
        }
        Ok(())
    }
}

impl Drop for LiveCanvas {
    fn drop(&mut self) {
        self.observer.disconnect();
        if let Some(window) = web_sys::window() {
            if let Some(frame) = self.frame.take() {
                let _ = window.cancel_animation_frame(frame);
            }
            let _ = window.remove_event_listener_with_callback(
                "resize",
                self.resize_callback.as_ref().unchecked_ref(),
            );
        }
    }
}

#[derive(Clone, Copy)]
struct Drag {
    pointer: i32,
    x: i32,
    y: i32,
}

enum LayerRequest {
    Edit(LayerEdit),
    Image(String, File),
}

fn download(blob: Blob, name: &str) -> Result<(), String> {
    let window = web_sys::window().ok_or("The browser window is unavailable.")?;
    let document = window.document().ok_or("The download could not start.")?;
    let link: HtmlAnchorElement = document
        .create_element("a")
        .map_err(|_| "Could not create the download link.")?
        .unchecked_into();
    let url = web_sys::Url::create_object_url_with_blob(&blob)
        .map_err(|_| "The browser could not prepare the download.")?;
    link.set_href(&url);
    link.set_download(name);
    let body = document.body().ok_or("The download could not start.")?;
    body.append_child(&link)
        .map_err(|_| "The download link could not be attached.")?;
    link.click();
    link.remove();
    let cleanup = Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    let _ = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(cleanup.unchecked_ref(), 30_000);
    Ok(())
}

#[component]
fn Mark(what: &'static str) -> impl IntoView {
    view! {
        <svg width="24" height="24" aria-hidden="true" focusable="false">
            {leptos::svg::r#use().attr("href", format!("editor-icons.svg#{what}"))}
        </svg>
    }
}

#[component]
pub fn Editor(
    project: Project,
    on_home: Callback<()>,
    save_status: Signal<String>,
    on_retry: Callback<()>,
    on_checkpoint: Callback<crate::project::Checkpoint>,
) -> impl IntoView {
    let doc_width = project.meta.width;
    let doc_height = project.meta.height;
    let doc_name = project.meta.name.clone();
    let filename = format!("{}.png", export::filename_stem(&doc_name));
    let [r, g, b, a] = project.meta.background;
    let color = format!("rgba({r},{g},{b},{})", f32::from(a) / 255.);
    let spec = project.meta.document_spec();
    let source = project.source;
    let checkpoint = project.checkpoint;
    let export_source = StoredValue::new_local(export::Snapshot {
        spec: spec.clone(),
        source: source.clone(),
        checkpoint: checkpoint.clone(),
    });
    let canvas_ref = NodeRef::<html::Canvas>::new();
    let stage = NodeRef::<html::Div>::new();
    let camera = RwSignal::new(Camera {
        width: 1,
        height: 1,
        dpr: 1.0,
        zoom: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
        fit: true,
    });
    let live = StoredValue::new_local(None::<LiveCanvas>);
    let drag = RwSignal::new(None::<Drag>);
    let tool = RwSignal::new(CursorTool::Hand);
    let space = RwSignal::new(false);
    let panel = RwSignal::new(LayerPanel::Closed);
    let stack = RwSignal::new(None::<LayerView>);
    let previews = RwSignal::new(BTreeMap::new());
    let editing = RwSignal::new(false);
    let previewing = RwSignal::new(false);
    let leaving = RwSignal::new(false);
    let strip_open = RwSignal::new(true);
    let info = RwSignal::new(false);
    let ready = RwSignal::new(false);
    let exporting = RwSignal::new(false);
    let worker_backend = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let viewport_document = StoredValue::new((doc_width, doc_height));
    let output_size = Memo::new(move |_| {
        stack.with(|s| {
            s.as_ref()
                .map_or((doc_width, doc_height), |v| v.crop.output_size())
        })
    });

    canvas_ref.on_load(move |canvas: HtmlCanvasElement| {
        let Some(container) = stage.get_untracked() else {
            return;
        };
        let _ = container.focus();
        let measure = move || {
            let width = container.client_width().max(1) as u32;
            let height = container.client_height().max(1) as u32;
            let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio());
            camera.update(|c| {
                c.width = width;
                c.height = height;
                c.dpr = dpr;
                if c.fit {
                    let (w, h) = viewport_document.get_value();
                    c.fit(w, h);
                }
            });
        };
        let result =
            pixlr_renderer::attach(canvas, spec, source, checkpoint, move |event| match event {
                RenderEvent::Ready { worker } => {
                    worker_backend.set(worker);
                    ready.set(true);
                    error.set(None);
                }
                RenderEvent::Error(message) => {
                    error.set(Some(message));
                    exporting.set(false);
                    editing.set(false);
                    leaving.set(false);
                }
                RenderEvent::EditError(message) => {
                    editing.set(false);
                    leaving.set(false);
                    error.set(Some(message));
                }
                RenderEvent::PreviewError(message) => error.set(Some(message)),
                RenderEvent::Layers {
                    view,
                    checkpoint,
                    thumbnail,
                    layer_thumbnails,
                } => {
                    previews.update(|cache| {
                        cache.retain(|id, _| {
                            view.layers
                                .iter()
                                .any(|layer| layer.id == *id && layer.fill.is_none())
                        });
                        cache.extend(layer_thumbnails);
                    });
                    let revision = view.revision;
                    let size = view.crop.output_size();
                    stack.set(Some(view));
                    editing.set(false);
                    if let Some(blob) = checkpoint {
                        export_source.update_value(|s| s.checkpoint = Some(blob.clone()));
                        on_checkpoint.run((revision, blob, thumbnail, size));
                    }
                    if leaving.get_untracked() {
                        on_home.run(());
                    }
                }
                RenderEvent::Png(blob) => {
                    exporting.set(false);
                    if let Err(message) = download(blob, &filename) {
                        error.set(Some(message));
                    }
                }
            });
        let renderer = match result {
            Ok(handle) => handle,
            Err(message) => {
                error.set(Some(message));
                return;
            }
        };
        measure();
        if let Err(message) = renderer.set_viewport(camera.get_untracked().viewport()) {
            error.set(Some(message));
            return;
        }
        let callback = Closure::<dyn FnMut()>::new(measure);
        let observer = match ResizeObserver::new(callback.as_ref().unchecked_ref()) {
            Ok(observer) => observer,
            Err(_) => {
                error.set(Some(
                    "This browser cannot track the canvas size.".to_string(),
                ));
                return;
            }
        };
        if let Some(element) = stage.get_untracked() {
            observer.observe(&element);
        }
        if let Some(window) = web_sys::window() {
            let _ = window
                .add_event_listener_with_callback("resize", callback.as_ref().unchecked_ref());
        }
        let frame = Rc::new(Cell::new(None));
        let pending = Rc::clone(&frame);
        let paint_callback = Closure::<dyn FnMut()>::new(move || {
            pending.set(None);
            live.with_value(|binding| {
                if let Some(binding) = binding {
                    if let Err(message) = binding
                        .renderer
                        .set_viewport(camera.get_untracked().viewport())
                    {
                        error.set(Some(message));
                    }
                }
            });
        });
        live.set_value(Some(LiveCanvas {
            renderer,
            observer,
            resize_callback: callback,
            frame,
            paint_callback,
        }));
    });

    on_cleanup(move || {
        let _ = live.try_update_value(|binding| {
            binding.take();
        });
    });
    Effect::new(move |_| {
        camera.track();
        live.with_value(|binding| {
            if let Some(binding) = binding {
                if let Err(message) = binding.schedule_draw() {
                    error.set(Some(message));
                }
            }
        });
    });
    let fit = move || {
        let (w, h) = output_size.get_untracked();
        camera.update(|c| c.fit(w, h));
    };
    let scale_by = move |factor: f64| camera.update(|c| c.centered_zoom(c.zoom * factor));
    let full = move || camera.update(|c| c.centered_zoom(1.0));
    let pos = move |x: i32, y: i32| {
        stage.get_untracked().map(|el| {
            let rect = el.get_bounding_client_rect();
            (f64::from(x) - rect.left(), f64::from(y) - rect.top())
        })
    };
    let release = move |event: PointerEvent| {
        if drag
            .get_untracked()
            .is_some_and(|d| d.pointer == event.pointer_id())
        {
            drag.set(None);
            if let Some(el) = stage.get_untracked() {
                let _ = el.release_pointer_capture(event.pointer_id());
            }
        }
    };
    let nav_keyboard = move |event: KeyboardEvent| {
        if event.ctrl_key() || event.meta_key() || event.alt_key() {
            return;
        }
        match event.key().as_str() {
            " " => space.set(true),
            "h" | "H" => tool.set(CursorTool::Hand),
            "z" | "Z" => tool.set(CursorTool::Zoom),
            "+" | "=" => scale_by(1.25),
            "-" => scale_by(0.8),
            "0" => fit(),
            "1" => full(),
            "ArrowLeft" => camera.update(|c| {
                c.pan_x -= 24.;
                c.fit = false;
            }),
            "ArrowRight" => camera.update(|c| {
                c.pan_x += 24.;
                c.fit = false;
            }),
            "ArrowUp" => camera.update(|c| {
                c.pan_y -= 24.;
                c.fit = false;
            }),
            "ArrowDown" => camera.update(|c| {
                c.pan_y += 24.;
                c.fit = false;
            }),
            _ => return,
        }
        event.prevent_default();
    };
    let send = move |request: LayerRequest| {
        if !ready.get_untracked() || editing.get_untracked() || exporting.get_untracked() {
            return;
        }
        let result = live.with_value(|binding| {
            let renderer = &binding
                .as_ref()
                .ok_or("The editor is still opening.")?
                .renderer;
            match request {
                LayerRequest::Edit(change) => renderer.edit(change),
                LayerRequest::Image(name, file) => renderer.add_image(name, file.into()),
            }
        });
        match result {
            Ok(()) => {
                error.set(None);
                editing.set(true);
                previewing.set(false);
            }
            Err(message) => error.set(Some(message)),
        }
    };
    let edit = Callback::new(move |change| send(LayerRequest::Edit(change)));
    let layer_busy = Signal::derive(move || !ready.get() || editing.get() || exporting.get());
    let ui = Tools::new(
        stack,
        camera,
        stage,
        (doc_width, doc_height),
        live,
        layer_busy,
        editing,
        error,
        edit,
    );
    let display_size = Memo::new(move |_| ui.display_crop().output_size());
    Effect::new(move |_| {
        let (w, h) = display_size.get();
        viewport_document.set_value((w, h));
        if camera.get_untracked().fit {
            camera.update(|c| c.fit(w, h));
        }
    });
    let fit = move || {
        let (w, h) = display_size.get_untracked();
        camera.update(|c| c.fit(w, h));
    };
    let keyboard = move |e: KeyboardEvent| {
        if e.key() == "Escape" {
            ui.choose(None);
            e.prevent_default();
        } else if e.key() == "0" {
            fit();
            e.prevent_default();
        } else {
            if matches!(e.key().as_str(), "h" | "H" | "z" | "Z") && !e.ctrl_key() && !e.meta_key() {
                ui.choose(None);
            }
            nav_keyboard(e);
        }
    };
    let place = Callback::new(move |asset| ui.place(asset));
    let asset_error = Callback::new(move |message| error.set(Some(message)));
    let import_layer = Callback::new(move |(name, file)| send(LayerRequest::Image(name, file)));
    let preview_opacity = Callback::new(move |(id, opacity): (_, Option<u8>)| {
        if opacity.is_some() && (editing.get_untracked() || exporting.get_untracked()) {
            return;
        }
        let result = live
            .try_with_value(|binding| {
                binding
                    .as_ref()
                    .map(|binding| binding.renderer.preview_opacity(id, opacity))
            })
            .flatten();
        match result {
            Some(Ok(())) => {
                previewing.try_set(opacity.is_some());
            }
            Some(Err(message)) => {
                error.try_set(Some(message));
            }
            None => {}
        }
    });
    let history_enabled = move |redo: bool| {
        ready.get()
            && !editing.get()
            && !exporting.get()
            && stack.with(|state| {
                state
                    .as_ref()
                    .is_some_and(|v| if redo { v.can_redo } else { v.can_undo })
            })
    };
    let history_keys = window_event_listener(leptos::ev::keydown, move |event| {
        if event.default_prevented() || !(event.ctrl_key() || event.meta_key()) || event.alt_key() {
            return;
        }
        let text_input = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .is_some_and(|el| {
                el.closest("textarea, [contenteditable=true], input[type=text], input:not([type])")
                    .ok()
                    .flatten()
                    .is_some()
            });
        if text_input {
            return;
        }
        let redo = match event.key().to_ascii_lowercase().as_str() {
            "z" => event.shift_key(),
            "y" if !event.shift_key() => true,
            _ => return,
        };
        event.prevent_default();
        if untrack(|| history_enabled(redo)) {
            edit.run(if redo {
                LayerEdit::Redo
            } else {
                LayerEdit::Undo
            });
        }
    });
    on_cleanup(move || history_keys.remove());
    let return_home = move |_| {
        if editing.get_untracked() {
            leaving.set(true);
        } else if !exporting.get_untracked() {
            on_home.run(());
        }
    };
    let open_export = move |_| {
        if previewing.get_untracked()
            || untrack(|| ui.has_draft())
            || editing.get_untracked()
            || exporting.get_untracked()
            || !ready.get_untracked()
        {
            return;
        }
        error.set(None);
        exporting.set(true);
    };
    let zoom_label = move || format!("{:.0}%", camera.get().zoom * 100.);
    let tool_buttons = [
        ("arrange", "Arrange", Some(Tool::Arrange)),
        ("crop", "Crop", Some(Tool::Crop)),
        ("cutout", "Cutout", Some(Tool::Cutout)),
        ("adjust", "Adjust", Some(Tool::Adjust)),
        ("filter", "Filter", Some(Tool::Filter)),
        ("liquify", "Liquify", Some(Tool::Liquify)),
        ("retouch", "Retouch", Some(Tool::Retouch)),
        ("draw", "Draw", Some(Tool::Draw)),
        ("text", "Text", Some(Tool::Text)),
        ("elements", "Elements", Some(Tool::Elements)),
    ];

    view! {
        <main class="editor" class:ed-strip-closed=move || !strip_open.get() class:ed-has-tool=move||ui.active.get().is_some() aria-label="Image editor">
            <div class="ed-body">
                <nav class="ed-rail" aria-label="Canvas tools">
                    <button class="ed-home" title="Home · Back to projects" aria-label="Home" disabled=move || exporting.get() on:click=return_home>
                        <Mark what="home"/><span class="ed-tool-name" aria-hidden="true">"Home"</span>
                    </button>
                    <div class="ed-tool-list">
                        {tool_buttons.into_iter().map(|(icon, name,choice)| view! {
                            <button class="ed-tool" disabled=move||choice.is_none()||layer_busy.get() aria-label=name title=name
                            aria-pressed=move||(choice.is_some() && ui.active.get()==choice).to_string()
                            on:click=move|_|{panel.set(LayerPanel::Closed);info.set(false);tool.set(CursorTool::Hand);
                            ui.choose(if ui.active.get_untracked()==choice{None}else{choice});}>
                                <Mark what=icon/><span class="ed-tool-name" aria-hidden="true">{name}</span>
                            </button>
                        }).collect_view()}
                    </div>
                </nav>
                <SettingsPanel ui=ui/>
                <div class="ed-surround">
                    <div class="ed-stage" tabindex="0" node_ref=stage aria-label="Image canvas. Use arrow keys to pan, plus or minus to zoom, zero to fit."
                        class:ed-zoom-cursor=move || tool.get()==CursorTool::Zoom && !space.get()
                        class:ed-dragging=move || drag.get().is_some()
                        on:keydown=keyboard
                        on:keyup=move |event| {if event.key()==" " {space.set(false); event.prevent_default();}}
                        on:blur=move |_| {space.set(false); drag.set(None);}
                        on:dragover=move|e|{if let Some(dt)=e.data_transfer(){if dt.types().includes(&elements::DRAG_TYPE.into(),0){e.prevent_default();dt.set_drop_effect("copy");}}}
                        on:drop=move|e|{if let Some([x,y])=ui.point(e.client_x(),e.client_y()){elements::drop_on_canvas(&e,(x,y),place,asset_error);}}
                        on:wheel=move |event| {
                            event.prevent_default();
                            if let Some((x,y))=pos(event.client_x(),event.client_y()) {
                                let unit=match event.delta_mode(){1=>16.,2=>f64::from(camera.get_untracked().height),_=>1.};
                                let factor=(-event.delta_y()*unit*0.002).clamp(-1.,1.).exp();
                                camera.update(|c| c.zoom_at(c.zoom*factor,x,y));
                            }
                        }
                        on:pointerdown=move |event| {
                            if !event.is_primary() || (event.button()!=0 && event.button()!=1) {return}
                            if let Some(el)=stage.get_untracked(){ let _=el.focus(); }
                            event.prevent_default();
                            if !space.get_untracked() && event.button()==0 && ui.start(&event){return;}
                            if tool.get_untracked()==CursorTool::Zoom && !space.get_untracked() && event.button()==0 {
                                if let Some((x,y))=pos(event.client_x(),event.client_y()) {
                                    let factor=if event.alt_key(){0.8}else{1.25};
                                    camera.update(|c| c.zoom_at(c.zoom*factor,x,y));
                                }
                            } else {
                                if let Some(el)=stage.get_untracked(){ let _=el.set_pointer_capture(event.pointer_id()); }
                                drag.set(Some(Drag {pointer:event.pointer_id(), x:event.client_x(), y:event.client_y()}));
                            }
                        }
                        on:pointermove=move |event| {
                            if ui.motion(&event){return;}
                            if let Some(last)=drag.get_untracked().filter(|d| d.pointer==event.pointer_id()) {
                                camera.update(|c| {c.pan_x+=f64::from(event.client_x()-last.x); c.pan_y+=f64::from(event.client_y()-last.y); c.fit=false;});
                                drag.set(Some(Drag {pointer:last.pointer, x:event.client_x(), y:event.client_y()}));
                            }
                        }
                        on:pointerleave=move|_|ui.hover.set(None)
                        on:pointerup=move|e|{if !ui.finish(&e,false){release(e);}}
                        on:pointercancel=move|e|{ui.finish(&e,true);release(e);}
                        on:lostpointercapture=move|e|{ui.finish(&e,true);drag.set(None);}>
                        <canvas node_ref=canvas_ref aria-label="Document preview"></canvas>
                        <ToolOverlay ui=ui/>
                    </div>
                    <button class="ed-dimensions" aria-label="Document information" title="Document information" aria-controls="ed-document-info"
                        aria-expanded=move || info.get().to_string() on:click=move |_| { info.update(|v| *v = !*v); panel.set(LayerPanel::Closed); }>
                        {move || output_size.get().0}" × "{move || output_size.get().1}" px @ "{zoom_label}
                    </button>
                    <aside class="ed-popover ed-info" id="ed-document-info" hidden=move || !info.get() aria-label="Document information">
                        <div class="ed-panel-title">
                            <h1>{doc_name}</h1>
                            <button aria-label="Close document information" on:click=move |_| info.set(false)><Mark what="close"/></button>
                        </div>
                        <dl><dt>"Width"</dt><dd>{move||output_size.get().0}" px"</dd><dt>"Height"</dt><dd>{move||output_size.get().1}" px"</dd>
                            <dt>"Renderer"</dt><dd>{move || if !ready.get() {"Loading…"} else if worker_backend.get() {"Worker WebGL2"} else {"WebGL2"}}</dd></dl>
                        <div class="ed-nav-choices" role="group" aria-label="Canvas navigation">
                            <button aria-label="Pan tool" title="Pan (H)" aria-pressed=move || (tool.get()==CursorTool::Hand).to_string()
                                on:click=move |_| { ui.choose(None);tool.set(CursorTool::Hand); info.set(false); if let Some(el)=stage.get_untracked(){let _=el.focus();} }>"Pan"</button>
                            <button aria-label="Zoom tool" title="Zoom (Z)" aria-pressed=move || (tool.get()==CursorTool::Zoom).to_string()
                                on:click=move |_| { ui.choose(None);tool.set(CursorTool::Zoom); info.set(false); if let Some(el)=stage.get_untracked(){let _=el.focus();} }>"Zoom"</button>
                            <button aria-label="Fit image" title="Fit image (0)" on:click=move |_| {fit(); info.set(false);}>"Fit"</button>
                        </div>
                        <p class="ed-save-status" role="status">{move || save_status.get()}</p>
                    </aside>
                    <Show when=move || !ready.get() && error.get().is_none()>
                        <p class="ed-canvas-message" role="status">"Opening canvas…"</p>
                    </Show>
                    {move || error.get().map(|message| view!{<div class="ed-canvas-message ed-error" role="alert">{message}
                        <button aria-label="Dismiss error" on:click=move |_| error.set(None)><Mark what="close"/></button>
                    </div>})}
                    <Show when=move || save_status.get().starts_with("Save failed")>
                        <div class="ed-save-warning" role="alert">{move || save_status.get()}
                            <button on:click=move |_| on_retry.run(())>"Retry"</button>
                        </div>
                    </Show>
                </div>
                <LayerStrip stack=stack previews=previews panel=panel strip_open=strip_open info=info
                    busy=layer_busy edit=edit import_layer=import_layer preview_opacity=preview_opacity background=color
                    width=doc_width height=doc_height />
            </div>
            <footer class="ed-footer">
                <div class="ed-view-controls">
                    <div class="ed-zoom-controls" role="group" aria-label="Canvas zoom">
                        <button title="Zoom out (−)" aria-label="Zoom out" on:click=move |_| scale_by(0.8)><Mark what="zoom-out"/></button>
                        <label class="ed-percent" title="Zoom level">
                            <span aria-hidden="true">{zoom_label}</span>
                            <select aria-label="Zoom level" on:change=move |event| {
                                let value=event_target_value(&event);
                                if value=="fit" {fit();}
                                else if let Ok(percent)=value.parse::<f64>() {camera.update(|c| c.centered_zoom(percent/100.));}
                                event_target::<web_sys::HtmlSelectElement>(&event).set_selected_index(0);
                            }>
                                <option value="" disabled selected hidden>{zoom_label}</option>
                                {[1000,800,600,500,400,300,200,175,150,125,100,75,50,25,10].into_iter().map(|level| view!{
                                    <option value=level.to_string()>{level}"%"</option>
                                }).collect_view()}
                                <option value="fit">"Fit"</option>
                            </select>
                        </label>
                        <button title="Zoom in (+)" aria-label="Zoom in" on:click=move |_| scale_by(1.25)><Mark what="zoom"/></button>
                    </div>
                    <div class="ed-history" role="group" aria-label="Edit history">
                        <button aria-label="Undo" title="Undo (Ctrl/?+Z)" disabled=move || !history_enabled(false) on:click=move |_| edit.run(LayerEdit::Undo)><span>"Undo"</span><Mark what="undo"/></button>
                        <button aria-label="Redo" title="Redo (Ctrl/?+Shift+Z)" disabled=move || !history_enabled(true) on:click=move |_| edit.run(LayerEdit::Redo)><Mark what="redo"/><span>"Redo"</span></button>
                    </div>
                </div>
                <div class="ed-actions">
                    <button class="ed-close" title="Close and return to projects" disabled=move || exporting.get() on:click=return_home>"Close"</button>
                    <button class="ed-download" title=move||if ui.has_draft(){"Apply or cancel the current preview before downloading"}else{"Export image"}
                        disabled=move || layer_busy.get() || previewing.get() || ui.has_draft() on:click=open_export>
                        <Mark what="save"/>{move || if exporting.get() {"Saving…"} else {"Save"}}
                    </button>
                </div>
            </footer>
            <Show when=move || exporting.get()>
                <export::ExportDialog snapshot=export_source.get_value() size=output_size.get_untracked() on_close=Callback::new(move|()|exporting.set(false))/>
            </Show>
        </main>
    }
}

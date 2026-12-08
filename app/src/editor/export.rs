use leptos::{html, prelude::*};
use pixlr_engine::{DocumentSpec, ExportEvent, ExportFormat, ExportRequest, ExportSettings};
use pixlr_renderer::{js_error, packet, unpack};
use std::time::Duration;
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::{
    Blob, ErrorEvent, HtmlDialogElement, HtmlImageElement, ImageBitmap, MessageEvent, Url, Worker,
};

#[derive(Clone)]
pub(super) struct Snapshot {
    pub spec: DocumentSpec,
    pub source: Option<Blob>,
    pub checkpoint: Option<Blob>,
}

struct Job {
    worker: Worker,
    _message: Closure<dyn FnMut(MessageEvent)>,
    _error: Closure<dyn FnMut(ErrorEvent)>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.worker.set_onmessage(None);
        self.worker.set_onerror(None);
        self.worker.terminate();
    }
}

struct ObjectUrl(String);
impl Drop for ObjectUrl {
    fn drop(&mut self) {
        let _ = Url::revoke_object_url(&self.0);
    }
}

async fn decode_svg(blob: Blob, width: u32, height: u32) -> Result<ImageBitmap, String> {
    let url = ObjectUrl(Url::create_object_url_with_blob(&blob).map_err(js_error)?);
    let img = HtmlImageElement::new().map_err(js_error)?;
    img.set_src(&url.0);
    JsFuture::from(img.decode()).await.map_err(js_error)?;
    if (img.natural_width(), img.natural_height()) != (width, height) {
        return Err("SVG decoder returned an unexpected tile size.".into());
    }
    JsFuture::from(
        window()
            .create_image_bitmap_with_html_image_element(&img)
            .map_err(js_error)?,
    )
    .await
    .map_err(js_error)?
    .dyn_into()
    .map_err(js_error)
}

pub(super) fn filename_stem(name: &str) -> &str {
    name.rsplit_once('.')
        .and_then(|(base, ext)| {
            (!base.is_empty()
                && ["jpg", "jpeg", "png", "webp"]
                    .iter()
                    .any(|e| ext.eq_ignore_ascii_case(e)))
            .then_some(base)
        })
        .unwrap_or(name)
}

struct Encoded {
    blob: Blob,
    url: ObjectUrl,
}

#[derive(Clone, Copy)]
struct Status {
    progress: RwSignal<Option<(u8, String)>>,
    error: RwSignal<Option<String>>,
    output: RwSignal<Option<Encoded>, LocalStorage>,
}

impl Status {
    fn fail(self, msg: String) {
        self.progress.set(None);
        self.error.set(Some(msg));
    }
}

fn start(source: Snapshot, settings: ExportSettings, status: Status) -> Result<Job, String> {
    let worker = pixlr_renderer::export_worker()?;
    let w = worker.clone();
    let message = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
        let result = (|| {
            let (event, parts) = unpack::<ExportEvent>(e.data())?;
            match event {
                ExportEvent::Boot => {
                    let msg = packet(&ExportRequest::Render {
                        document: source.spec.clone(),
                        settings,
                    })?;
                    msg.push(&source.source.clone().map_or(JsValue::NULL, Into::into));
                    msg.push(&source.checkpoint.clone().map_or(JsValue::NULL, Into::into));
                    w.post_message(&msg).map_err(js_error)?;
                }
                ExportEvent::Progress { percent, stage } => {
                    status.progress.set(Some((percent, stage)))
                }
                ExportEvent::Error(msg) => status.fail(msg),
                ExportEvent::DecodeSvg { width, height } => {
                    let blob = parts.get(1).dyn_into().map_err(js_error)?;
                    let target = w.clone();
                    spawn_local(async move {
                        let result = decode_svg(blob, width, height).await;
                        match result {
                            Ok(bitmap) => {
                                if let Ok(msg) = packet(&ExportRequest::SvgDecoded) {
                                    msg.push(&bitmap);
                                    let transfer = js_sys::Array::of1(&bitmap);
                                    if let Err(e) =
                                        target.post_message_with_transfer(&msg, &transfer)
                                    {
                                        // A canceled worker may have already terminated.
                                        if let Ok(msg) =
                                            packet(&ExportRequest::SvgError(js_error(e)))
                                        {
                                            let _ = target.post_message(&msg);
                                        }
                                    }
                                    bitmap.close();
                                }
                            }
                            Err(e) => {
                                if let Ok(msg) = packet(&ExportRequest::SvgError(e)) {
                                    let _ = target.post_message(&msg);
                                }
                            }
                        }
                    });
                }
                ExportEvent::Finished => {
                    let blob = parts.get(1).dyn_into::<Blob>().map_err(js_error)?;
                    if blob.type_() != settings.format.mime() || blob.size() == 0. {
                        return Err("The encoder returned an invalid file.".into());
                    }
                    let url = ObjectUrl(Url::create_object_url_with_blob(&blob).map_err(js_error)?);
                    status.output.set(Some(Encoded { blob, url }));
                    status.progress.set(None);
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            status.fail(e);
        }
    });
    let error = Closure::<dyn FnMut(ErrorEvent)>::new(move |e: ErrorEvent| {
        status.fail(if e.message().is_empty() {
            "The export worker could not start.".into()
        } else {
            e.message()
        });
    });
    worker.set_onmessage(Some(message.as_ref().unchecked_ref()));
    worker.set_onerror(Some(error.as_ref().unchecked_ref()));
    Ok(Job {
        worker,
        _message: message,
        _error: error,
    })
}

#[component]
pub(super) fn ExportDialog(
    snapshot: Snapshot,
    size: (u32, u32),
    on_close: Callback<()>,
) -> impl IntoView {
    let name = RwSignal::new(filename_stem(&snapshot.spec.name).to_string());
    let snapshot = StoredValue::new_local(snapshot);
    let width = RwSignal::new(size.0);
    let height = RwSignal::new(size.1);
    let format = RwSignal::new(ExportFormat::Png);
    let quality = RwSignal::new(90u8);
    let matte = RwSignal::new("#ffffff".to_string());
    let status = Status {
        progress: RwSignal::new(None),
        error: RwSignal::new(None),
        output: RwSignal::new_local(None),
    };
    let job = StoredValue::new_local(None::<Job>);
    let timer = StoredValue::new_local(None::<TimeoutHandle>);
    let dialog = NodeRef::<html::Dialog>::new();
    dialog.on_load(move |d: HtmlDialogElement| {
        let _ = d.show_modal();
    });
    Effect::new(move |_| {
        let format = format.get();
        let q = if format == ExportFormat::Png {
            90
        } else {
            quality.get()
        };
        let bg = if format == ExportFormat::Jpeg {
            matte.get()
        } else {
            "#ffffff".into()
        };
        let matte = std::array::from_fn(|i| {
            u8::from_str_radix(bg.get(1 + i * 2..3 + i * 2).unwrap_or("ff"), 16).unwrap_or(255)
        });
        let settings = ExportSettings {
            width: width.get(),
            height: height.get(),
            format,
            quality: q,
            matte,
        };
        job.set_value(None);
        timer.update_value(|t| {
            if let Some(t) = t.take() {
                t.clear();
            }
        });
        status.error.set(None);
        status.output.set(None);
        if let Err(message) = settings.validate() {
            status.fail(message);
            return;
        }
        status.progress.set(Some((0, "Preparing preview".into())));
        let run = move || match start(snapshot.get_value(), settings, status) {
            Ok(worker) => job.set_value(Some(worker)),
            Err(e) => status.fail(e),
        };
        match set_timeout_with_handle(run, Duration::from_millis(180)) {
            Ok(t) => timer.set_value(Some(t)),
            Err(_) => status.fail("Could not schedule the export.".into()),
        }
    });
    on_cleanup(move || {
        let _ = job.try_update_value(|j| {
            j.take();
        });
        let _ = timer.try_update_value(|t| {
            if let Some(t) = t.take() {
                t.clear();
            }
        });
    });
    let save = move |_| {
        let name = name.get_untracked();
        let stem = filename_stem(name.trim());
        if stem.is_empty() {
            return;
        }
        let file = status
            .output
            .with_untracked(|out| out.as_ref().map(|out| out.blob.clone()));
        if let Some(blob) = file {
            let name = format!("{stem}.{}", format.get_untracked().extension());
            match super::download(blob, &name) {
                Ok(()) => on_close.run(()),
                Err(e) => status.fail(e),
            }
        }
    };
    view! {
        <dialog class="ed-export" aria-labelledby="export-title" node_ref=dialog on:cancel=move|e:web_sys::Event|{e.prevent_default();on_close.run(());}>
            <h2 id="export-title">"Export image"</h2>
            <div class="ed-export-body">
                <figure class="ed-export-preview" class:ed-export-loading=move||status.output.with(|v|v.is_none()) && status.error.with(|e|e.is_none())>
                    <div class="ed-export-image">{move||status.output.with(|v|v.as_ref().map(|file|view!{<img alt="Export preview" src=file.url.0.clone()/>}))}</div>
                    <figcaption>{move||status.output.with(|v|v.as_ref().map(|file| {
                        let bytes=file.blob.size();
                        if bytes<1024. {format!("{} bytes",bytes as u64)}else if bytes<1048576.{format!("{:.1} KiB",bytes/1024.)}else{format!("{:.1} MiB",bytes/1048576.)}
                    }))}</figcaption>
                </figure>
                <div class="ed-export-fields">
                    <label>"Filename"<input aria-label="Filename" type="text" maxlength="220" prop:value=move||name.get() on:input=move|e|name.set(event_target_value(&e)) /></label>
                    <div class="ed-export-format" role="group" aria-label="File format">
                        {[(ExportFormat::Png,"PNG"),(ExportFormat::Jpeg,"JPEG"),(ExportFormat::Webp,"WebP")].into_iter().map(|(f,label)|view!{
                            <button aria-pressed=move||(format.get()==f).to_string() on:click=move|_|format.set(f)>{label}</button>
                        }).collect_view()}
                    </div>
                    <div class="ed-export-dims">
                        <label>"Width (px)"<input type="number" min="1" max="8192" prop:value=move||width.get().to_string() on:input=move|e|width.set(event_target_value(&e).parse().unwrap_or(0)) /></label>
                        <label>"Height (px)"<input type="number" min="1" max="8192" prop:value=move||height.get().to_string() on:input=move|e|height.set(event_target_value(&e).parse().unwrap_or(0)) /></label>
                    </div>
                    <Show when=move||format.get()!=ExportFormat::Png>
                        <label><span>"Quality · "{move||quality.get()}"%"</span><input aria-label="Quality" type="range" min="1" max="100" prop:value=move||quality.get().to_string() on:input=move|e|quality.set(event_target_value(&e).parse().unwrap_or(90)) /></label>
                    </Show>
                    <Show when=move||format.get()==ExportFormat::Jpeg>
                        <label>"Matte color"<input type="color" prop:value=move||matte.get() on:input=move|e|matte.set(event_target_value(&e)) /></label>
                    </Show>
                </div>
            </div>
            <div class="ed-export-status" aria-live="polite">
                {move||status.progress.get().map(|(p,s)|view!{<p>{s}" · "{p}"%"</p><progress max="100" value=p.to_string() aria-label="Export progress"></progress>})}
                {move||status.error.get().map(|e|view!{<p role="alert">{e}</p>})}
            </div>
            <footer><button on:click=move|_|on_close.run(())>"Cancel"</button>
                <button class="ed-export-confirm" disabled=move||name.get().trim().is_empty()||status.output.with(|v|v.is_none()) on:click=save>
                    {move||match format.get(){ExportFormat::Png=>"Download PNG",ExportFormat::Jpeg=>"Download JPEG",ExportFormat::Webp=>"Download WebP"}}
                </button>
            </footer>
        </dialog>
    }
}

mod export;
mod workspace;

use futures_channel::mpsc;
use futures_util::StreamExt;
use js_sys::{Array, Uint8Array};
use pixlr_engine::{Command, Document, DocumentSpec, LayerEdit, Reply};
use pixlr_renderer::{
    gpu::{Gpu, Surface},
    js_error, packet, unpack,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, BlobPropertyBag, DedicatedWorkerGlobalScope, MessageEvent, OffscreenCanvas};
use workspace::Workspace;

fn scope() -> DedicatedWorkerGlobalScope {
    js_sys::global().unchecked_into()
}

fn send(reply: Reply) -> Result<(), String> {
    scope()
        .post_message(packet(&reply)?.as_ref())
        .map_err(js_error)
}

async fn bytes(blob: Blob) -> Result<Vec<u8>, String> {
    let buffer = JsFuture::from(blob.array_buffer())
        .await
        .map_err(js_error)?;
    Ok(Uint8Array::new(&buffer).to_vec())
}

async fn attachment(parts: &Array, index: u32) -> Result<Vec<u8>, String> {
    let blob = parts
        .get(index)
        .dyn_into::<Blob>()
        .map_err(|_| "Missing artwork data.")?;
    if blob.size() == 0. || blob.size() > 96. * 1024. * 1024. {
        return Err("Choose a nonempty artwork file up to 96 MiB.".into());
    }
    bytes(blob).await
}

async fn open(spec: DocumentSpec, worker_canvas: bool, parts: &Array) -> Result<Workspace, String> {
    let encoded = match parts.get(2).dyn_into::<Blob>() {
        Ok(blob) => Some(bytes(blob).await?),
        Err(_) => None,
    };
    let mut document = Document::open(spec, encoded.as_deref())?;
    drop(encoded);
    if let Ok(checkpoint) = parts.get(3).dyn_into::<Blob>() {
        document.restore_checkpoint(&bytes(checkpoint).await?)?;
    }
    let gpu = if worker_canvas {
        let canvas = parts
            .get(1)
            .dyn_into::<OffscreenCanvas>()
            .map_err(js_error)?;
        Some(Gpu::new(
            Surface::Worker(canvas),
            document.output_size(),
            &document.rgba,
        )?)
    } else {
        None
    };
    let mut workspace = Workspace::new(document, gpu);
    workspace.publish_layers(false, false)?;
    if worker_canvas {
        send(Reply::Ready)?;
    } else {
        Workspace::transfer_pixels(
            Reply::Upload,
            workspace.document.output_size(),
            &workspace.document.rgba,
        )?;
    }
    Ok(workspace)
}

fn download(document: &Document) -> Result<(), String> {
    let bytes = document.png()?;
    let options = BlobPropertyBag::new();
    options.set_type("image/png");
    let data = Uint8Array::from(bytes.as_slice());
    let blob = Blob::new_with_u8_array_sequence_and_options(&Array::of1(&data), &options)
        .map_err(js_error)?;
    let message = packet(&Reply::Png)?;
    message.push(&blob);
    scope().post_message(&message).map_err(js_error)
}

async fn process(
    current: &mut Option<Workspace>,
    command: Command,
    parts: Array,
) -> Result<(), String> {
    if let Command::Open {
        document,
        worker_canvas,
    } = command
    {
        *current = Some(open(document, worker_canvas, &parts).await?);
        return Ok(());
    }
    let workspace = current.as_mut().ok_or("The image is still loading.")?;
    match command {
        Command::Edit(edit) => {
            let affects_pixels = !matches!(
                edit,
                LayerEdit::Select { .. } | LayerEdit::Pick { .. } | LayerEdit::SetLocked { .. }
            );
            workspace.invalidate_for_edit(&edit);
            let changed = workspace.document.edit(edit)?;
            workspace.commit(changed, affects_pixels)
        }
        Command::AddImage { name } => {
            let encoded = attachment(&parts, 1).await?;
            let changed = workspace.document.add_image(name, &encoded)?;
            workspace.commit(changed, true)
        }
        Command::SetText { id, text, center } => {
            let png = attachment(&parts, 1).await?;
            let changed = workspace.document.set_text(id, text, center, &png)?;
            if let Some(id) = id {
                workspace.invalidate_thumbnail(id);
            }
            workspace.commit(changed, true)
        }
        Command::AddElement { name, info, center } => {
            let png = attachment(&parts, 1).await?;
            let original = attachment(&parts, 2).await?;
            let changed = workspace
                .document
                .add_element(name, info, center, &png, &original)?;
            workspace.commit(changed, true)
        }
        Command::View(view) => workspace.draw(view),
        Command::PreviewOpacity { .. }
        | Command::PreviewEffects { .. }
        | Command::PreviewLiquify { .. }
        | Command::PreviewTransform { .. }
        | Command::PreviewCrop { .. } => {
            let ack = packet(&Reply::Previewed)?;
            if let Err(error) = workspace.preview(command) {
                let _ = workspace.cancel_preview();
                ack.push(&error.into());
            }
            scope().post_message(&ack).map_err(js_error)
        }
        Command::DownloadPng => {
            let preview = workspace.cancel_preview();
            download(&workspace.document)?;
            if let Err(error) = preview {
                send(Reply::Error(error))?;
            }
            Ok(())
        }
        Command::Open { .. } => unreachable!(),
    }
}

fn main() {
    if scope().location().search().ends_with("&export") {
        export::start();
        return;
    }
    // A single consumer preserves the order of edits, file reads and exports, even
    // when obtaining a source Blob suspends the current command.
    let (inbox, mut messages) = mpsc::unbounded::<JsValue>();
    spawn_local(async move {
        let mut current = None;
        while let Some(data) = messages.next().await {
            match unpack::<Command>(data) {
                Ok((command, parts)) => {
                    let is_edit = matches!(
                        command,
                        Command::Edit(_)
                            | Command::AddImage { .. }
                            | Command::SetText { .. }
                            | Command::AddElement { .. }
                    );
                    if let Err(error) = process(&mut current, command, parts).await {
                        if is_edit && let Some(workspace) = current.as_mut() {
                            let _ = workspace.cancel_preview();
                        }
                        let _ = send(if is_edit {
                            Reply::EditError(error)
                        } else {
                            Reply::Error(error)
                        });
                    }
                }
                Err(error) => {
                    let _ = send(Reply::Error(error));
                }
            }
        }
    });
    let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        let _ = inbox.unbounded_send(event.data());
    });
    scope().set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();
    // Probe before transferring the canvas so a main-thread WebGL context is
    // still available in browsers that only support it there.
    let worker_gl = OffscreenCanvas::new(1, 1)
        .ok()
        .and_then(|canvas| canvas.get_context("webgl2").ok().flatten())
        .is_some();
    let _ = send(Reply::Boot { worker_gl });
}

use js_sys::{Array, Date, Promise, Reflect, Uint8Array};
use pixlr_engine::{validate_dimensions, DocumentSpec};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, ops::Deref, rc::Rc};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Blob, CanvasRenderingContext2d, ClipboardItem, Event, HtmlCanvasElement, IdbDatabase,
    IdbRequest, IdbTransaction, IdbTransactionMode, ImageBitmap, Window,
};

const METADATA: &str = "projects";
const SOURCES: &str = "sources";
const MAX_IMPORT_BYTES: f64 = 96.0 * 1024.0 * 1024.0;
const IMAGE_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];
pub type Checkpoint = (u32, Blob, Option<String>, (u32, u32));

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub id: String,
    pub document: DocumentSpec,
    pub updated_ms: f64,
    pub thumbnail: Option<String>,
    pub has_source: bool,
    #[serde(default)]
    pub revision: u32,
    #[serde(default)]
    pub output_size: Option<(u32, u32)>,
}

impl ProjectMeta {
    pub fn document_spec(&self) -> DocumentSpec {
        self.document.clone()
    }
    pub fn size(&self) -> (u32, u32) {
        self.output_size.unwrap_or((self.width, self.height))
    }
}

impl Deref for ProjectMeta {
    type Target = DocumentSpec;

    fn deref(&self) -> &DocumentSpec {
        &self.document
    }
}

#[derive(Clone, PartialEq)]
pub struct Project {
    pub meta: ProjectMeta,
    pub source: Option<Blob>,
    pub checkpoint: Option<Blob>,
    pub saved_revision: Option<u32>,
}

impl Project {
    pub fn blank(name: &str, width: u32, height: u32, background: [u8; 4]) -> Result<Self, String> {
        validate_dimensions(width, height)?;
        let id = window()?.crypto().map_err(browser_error)?.random_uuid();
        let name = name.trim();
        Ok(Self {
            meta: ProjectMeta {
                id,
                document: DocumentSpec {
                    name: if name.is_empty() {
                        "Untitled".into()
                    } else {
                        name.into()
                    },
                    width,
                    height,
                    background,
                },
                updated_ms: Date::now(),
                thumbnail: None,
                has_source: false,
                revision: 0,
                output_size: None,
            },
            source: None,
            checkpoint: None,
            saved_revision: None,
        })
    }

    pub async fn from_blob(name: &str, blob: Blob) -> Result<Self, String> {
        if blob.size() == 0.0 {
            return Err("The image is empty. Choose a different file.".into());
        }
        if blob.size() > MAX_IMPORT_BYTES {
            return Err("Choose an image smaller than 96 MiB.".into());
        }
        validate_image_header(&blob).await?;

        let bitmap: ImageBitmap = JsFuture::from(
            window()?
                .create_image_bitmap_with_blob(&blob)
                .map_err(browser_error)?,
        )
        .await
        .map_err(|_| "The image could not be decoded. Try a different file.".to_string())?
        .dyn_into()
        .map_err(browser_error)?;
        let project = Self::blank(name, bitmap.width(), bitmap.height(), [0; 4]);
        let thumbnail = if project.is_ok() {
            thumbnail(&bitmap).ok()
        } else {
            None
        };
        bitmap.close();
        let mut project = project?;
        project.meta.thumbnail = thumbnail;
        project.meta.has_source = true;
        project.source = Some(blob);
        Ok(project)
    }
}

fn window() -> Result<Window, String> {
    web_sys::window().ok_or_else(|| "The browser window is unavailable.".to_string())
}

async fn validate_image_header(blob: &Blob) -> Result<(), String> {
    // Large JPEG metadata segments can put the frame header beyond the first slice.
    let mut end = blob.size().min(64.0 * 1024.0);
    loop {
        let prefix = blob
            .slice_with_f64_and_f64(0.0, end)
            .map_err(browser_error)?;
        let bytes = JsFuture::from(prefix.array_buffer())
            .await
            .map_err(browser_error)?;
        let bytes = Uint8Array::new(&bytes).to_vec();
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            && !bytes.starts_with(&[0xff, 0xd8, 0xff])
            && !(bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
        {
            return Err("Choose a PNG, JPEG, or WebP image.".into());
        }
        if let Ok(size) = imagesize::blob_size(&bytes) {
            let width = u32::try_from(size.width)
                .map_err(|_| "Image width exceeds the supported limit.")?;
            let height = u32::try_from(size.height)
                .map_err(|_| "Image height exceeds the supported limit.")?;
            return validate_dimensions(width, height);
        }
        if end >= blob.size() {
            return Err("The image header is damaged. Choose a different file.".into());
        }
        end = (end * 4.0).min(blob.size());
    }
}

fn browser_error(error: JsValue) -> String {
    if let Some(ex) = error.dyn_ref::<web_sys::DomException>() {
        return format!("{} ({})", ex.message(), ex.name());
    }
    if let Some(error) = error.dyn_ref::<js_sys::Error>() {
        return error.message().into();
    }
    error
        .as_string()
        .unwrap_or_else(|| "The browser could not complete this operation.".into())
}

fn thumbnail(bitmap: &ImageBitmap) -> Result<String, String> {
    let document = window()?.document().ok_or("Missing browser document")?;
    let canvas = document
        .create_element("canvas")
        .map_err(browser_error)?
        .dyn_into::<HtmlCanvasElement>()
        .map_err(|_| "Canvas unavailable")?;
    let scale = (192.0 / f64::from(bitmap.width()))
        .min(128.0 / f64::from(bitmap.height()))
        .min(1.0);
    canvas.set_width((f64::from(bitmap.width()) * scale).round().max(1.0) as u32);
    canvas.set_height((f64::from(bitmap.height()) * scale).round().max(1.0) as u32);
    let ctx = canvas
        .get_context("2d")
        .map_err(browser_error)?
        .ok_or("Preview unavailable")?
        .dyn_into::<CanvasRenderingContext2d>()
        .map_err(|_| "Preview unavailable")?;
    ctx.draw_image_with_image_bitmap_and_dw_and_dh(
        bitmap,
        0.0,
        0.0,
        canvas.width().into(),
        canvas.height().into(),
    )
    .map_err(browser_error)?;
    canvas
        .to_data_url_with_type("image/png")
        .map_err(browser_error)
}

pub async fn clipboard_image() -> Result<Blob, String> {
    let hint = "Clipboard access is unavailable. Paste an image with Ctrl+V or ⌘V.";
    let navigator = window()?.navigator();
    let clipboard = Reflect::get(navigator.as_ref(), &"clipboard".into()).map_err(|_| hint)?;
    if clipboard.is_null()
        || clipboard.is_undefined()
        || !Reflect::has(&clipboard, &"read".into()).unwrap_or(false)
    {
        return Err(hint.into());
    }
    let items = JsFuture::from(navigator.clipboard().read())
        .await
        .map_err(|_| hint)?;
    for item in Array::from(&items).iter() {
        let item: ClipboardItem = item.dyn_into().map_err(browser_error)?;
        let types = item.types();
        for mime in IMAGE_TYPES {
            if types
                .iter()
                .any(|ty| ty.as_string().as_deref() == Some(mime))
            {
                return JsFuture::from(item.get_type(mime))
                    .await
                    .map_err(|_| hint.to_string())?
                    .dyn_into()
                    .map_err(browser_error);
            }
        }
    }
    Err("The clipboard contains no PNG, JPEG, or WebP image. Copy an image and paste again.".into())
}

struct Database(IdbDatabase);

impl Drop for Database {
    fn drop(&mut self) {
        self.0.close();
    }
}

async fn database() -> Result<Database, String> {
    let factory = window()?
        .indexed_db()
        .map_err(browser_error)?
        .ok_or("Local project storage is unavailable in this browser.")?;
    let open = factory
        .open_with_u32("raster-workspace", 1)
        .map_err(browser_error)?;
    let upgrade_request = open.clone();
    let upgrade = Closure::<dyn FnMut(Event)>::new(move |_| {
        let result: Result<(), JsValue> = (|| {
            let db: IdbDatabase = upgrade_request.result()?.dyn_into()?;
            for name in [METADATA, SOURCES] {
                if !db.object_store_names().contains(name) {
                    db.create_object_store(name)?;
                }
            }
            Ok(())
        })();
        if result.is_err() {
            if let Some(tx) = upgrade_request.transaction() {
                let _ = tx.abort();
            }
        }
    });
    open.set_onupgradeneeded(Some(upgrade.as_ref().unchecked_ref()));
    let result = request_result(&open).await;
    open.set_onupgradeneeded(None);
    Ok(Database(result?.dyn_into().map_err(browser_error)?))
}

pub(crate) async fn request_result(request: &IdbRequest) -> Result<JsValue, String> {
    let completed = Promise::new(&mut |resolve, reject| {
        request.set_onsuccess(Some(&resolve));
        request.set_onerror(Some(&reject));
    });
    let result = JsFuture::from(completed).await;
    request.set_onsuccess(None);
    request.set_onerror(None);
    if result.is_err() {
        return Err(request
            .error()
            .ok()
            .flatten()
            .map(|e| browser_error(e.into()))
            .unwrap_or_else(|| "Could not access local project storage.".into()));
    }
    request.result().map_err(browser_error)
}

fn project_transaction(db: &Database, mode: IdbTransactionMode) -> Result<IdbTransaction, String> {
    let stores = Array::new();
    stores.push(&METADATA.into());
    stores.push(&SOURCES.into());
    db.0.transaction_with_str_sequence_and_mode(&stores, mode)
        .map_err(browser_error)
}

// Phase 1 source keys are strings. Compound keys keep the editable stack
// alongside the original without changing the database version.
fn checkpoint_key(project_id: &JsValue) -> JsValue {
    Array::of2(project_id, &"layers".into()).into()
}

pub async fn save_project(project: &Project) -> Result<(), String> {
    if project.meta.revision > 0 && project.checkpoint.is_none() {
        return Err("The current layer stack is unavailable.".into());
    }
    let meta = serde_wasm_bindgen::to_value(&project.meta).map_err(|e| e.to_string())?;
    let db = database().await?;
    let tx = project_transaction(&db, IdbTransactionMode::Readwrite)?;
    let key = JsValue::from_str(&project.meta.id);
    let metadata = tx.object_store(METADATA).map_err(browser_error)?;
    let assets = tx.object_store(SOURCES).map_err(browser_error)?;
    let read = metadata.get(&key).map_err(browser_error)?;
    let expected = project.saved_revision;
    let source = project.source.clone();
    let checkpoint = project.checkpoint.clone();
    let failure = Rc::new(RefCell::new(None));
    let report = Rc::clone(&failure);
    let previous = read.clone();
    let transaction = tx.clone();
    // The revision check and all writes run in the same active IndexedDB
    // transaction. A stale tab or a quota failure cannot replace a good stack.
    let write = Closure::<dyn FnMut()>::new(move || {
        let result = (|| -> Result<(), String> {
            let previous = previous.result().map_err(browser_error)?;
            let stored = if previous.is_undefined() {
                None
            } else {
                let row: ProjectMeta =
                    serde_wasm_bindgen::from_value(previous).map_err(|e| e.to_string())?;
                Some(row.revision)
            };
            if expected != stored {
                return Err("Another tab saved this project. Download your current image or reopen the saved project.".into());
            }
            if expected.is_none() {
                if let Some(blob) = &source {
                    assets.put_with_key(blob, &key).map_err(browser_error)?;
                }
            }
            if let Some(blob) = &checkpoint {
                assets
                    .put_with_key(blob, &checkpoint_key(&key))
                    .map_err(browser_error)?;
            }
            metadata.put_with_key(&meta, &key).map_err(browser_error)?;
            Ok(())
        })();
        if let Err(error) = result {
            report.replace(Some(error));
            let _ = transaction.abort();
        }
    });
    read.set_onsuccess(Some(write.as_ref().unchecked_ref()));
    let result = transaction_done(&tx).await;
    read.set_onsuccess(None);
    let error = failure.take();
    error.map_or(result, Err)
}

pub(crate) async fn transaction_done(tx: &IdbTransaction) -> Result<(), String> {
    let completed = Promise::new(&mut |resolve, reject| {
        tx.set_oncomplete(Some(&resolve));
        tx.set_onabort(Some(&reject));
    });
    JsFuture::from(completed).await.map_err(|_| {
        tx.error()
            .map(|err| browser_error(err.into()))
            .unwrap_or_else(|| {
                "Local storage could not complete the transaction. Check available storage and retry.".into()
            })
    })?;
    Ok(())
}

pub async fn list_projects() -> Result<Vec<ProjectMeta>, String> {
    let db = database().await?;
    let tx = db.0.transaction_with_str(METADATA).map_err(browser_error)?;
    let request = tx
        .object_store(METADATA)
        .map_err(browser_error)?
        .get_all()
        .map_err(browser_error)?;
    let values = request_result(&request).await?;
    let mut projects: Vec<ProjectMeta> =
        serde_wasm_bindgen::from_value(values).map_err(|e| e.to_string())?;
    projects.sort_by(|a, b| b.updated_ms.total_cmp(&a.updated_ms));
    Ok(projects)
}

pub async fn load_project(id: &str) -> Result<Project, String> {
    let db = database().await?;
    let tx = project_transaction(&db, IdbTransactionMode::Readonly)?;
    let key = JsValue::from_str(id);
    let request = tx
        .object_store(METADATA)
        .map_err(browser_error)?
        .get(&key)
        .map_err(browser_error)?;
    let assets = tx.object_store(SOURCES).map_err(browser_error)?;
    let image_request = assets.get(&key).map_err(browser_error)?;
    let layers_request = assets.get(&checkpoint_key(&key)).map_err(browser_error)?;
    transaction_done(&tx).await?;
    let value = request.result().map_err(browser_error)?;
    if value.is_undefined() {
        return Err("This temporary project is no longer in local storage.".into());
    }
    let meta: ProjectMeta = serde_wasm_bindgen::from_value(value).map_err(|e| e.to_string())?;
    validate_dimensions(meta.width, meta.height)?;
    let source = if meta.has_source {
        Some(
            image_request
                .result()
                .map_err(browser_error)?
                .dyn_into::<Blob>()
                .map_err(|_| "The saved source image is missing. Reopen the original file.")?,
        )
    } else {
        None
    };
    let checkpoint = if meta.revision > 0 {
        Some(
            layers_request
                .result()
                .map_err(browser_error)?
                .dyn_into::<Blob>()
                .map_err(|_| "The saved layer data is missing.")?,
        )
    } else {
        None
    };
    let saved_revision = Some(meta.revision);
    Ok(Project {
        meta,
        source,
        checkpoint,
        saved_revision,
    })
}

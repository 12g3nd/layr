use super::artwork::{message, Artwork};
use crate::project::{request_result, transaction_done};
use js_sys::Array;
use pixlr_engine::ElementInfo;
use serde::{Deserialize, Serialize};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use web_sys::{Blob, IdbDatabase, IdbTransaction, IdbTransactionMode};

const ITEMS: &str = "items";
const SOURCES: &str = "sources";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub info: ElementInfo,
    pub thumbnail: String,
    pub tags: Vec<String>,
}

struct Database(IdbDatabase);
impl Drop for Database {
    fn drop(&mut self) {
        self.0.close()
    }
}
impl Database {
    async fn open() -> Result<Self, String> {
        let factory = web_sys::window()
            .ok_or("The browser is unavailable.")?
            .indexed_db()
            .map_err(message)?
            .ok_or("My Elements cannot access IndexedDB.")?;
        let req = factory.open_with_u32("layr-elements", 1).map_err(message)?;
        let request = req.clone();
        let upgrade = Closure::<dyn FnMut()>::new(move || {
            let create = || -> Result<(), JsValue> {
                let db: IdbDatabase = request.result()?.dyn_into()?;
                let items = db.create_object_store(ITEMS)?;
                items.create_index_with_str("by-name", "name")?;
                let options = web_sys::IdbIndexParameters::new();
                options.set_multi_entry(true);
                items.create_index_with_str_and_optional_parameters("by-tag", "tags", &options)?;
                db.create_object_store(SOURCES)?;
                Ok(())
            };
            if create().is_err() {
                if let Some(tx) = request.transaction() {
                    let _ = tx.abort();
                }
            }
        });
        req.set_onupgradeneeded(Some(upgrade.as_ref().unchecked_ref()));
        let db = request_result(&req).await;
        req.set_onupgradeneeded(None);
        Ok(Self(db?.dyn_into().map_err(message)?))
    }
    fn transaction(&self, mode: IdbTransactionMode) -> Result<IdbTransaction, String> {
        let names = Array::of2(&ITEMS.into(), &SOURCES.into());
        self.0
            .transaction_with_str_sequence_and_mode(&names, mode)
            .map_err(message)
    }
}

pub async fn list() -> Result<Vec<Entry>, String> {
    let db = Database::open().await?;
    let tx = db.0.transaction_with_str(ITEMS).map_err(message)?;
    let req = tx
        .object_store(ITEMS)
        .map_err(message)?
        .get_all()
        .map_err(message)?;
    let values = request_result(&req).await?;
    let mut entries: Vec<Entry> =
        serde_wasm_bindgen::from_value(values).map_err(|_| "Saved elements could not be read.")?;
    entries.sort_by_cached_key(|e| e.name.to_lowercase());
    Ok(entries)
}

pub async fn store(art: &Artwork, tags: &str) -> Result<(), String> {
    let entry = Entry {
        name: art.name.clone(),
        info: art.info.clone(),
        thumbnail: art.thumbnail.clone(),
        tags: tags
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(str::to_lowercase)
            .collect(),
    };
    let key = JsValue::from_str(&entry.info.source);
    let meta = serde_wasm_bindgen::to_value(&entry)
        .map_err(|_| "The library entry could not be saved.")?;
    let db = Database::open().await?;
    let tx = db.transaction(IdbTransactionMode::Readwrite)?;
    let sources = tx.object_store(SOURCES).map_err(message)?;
    let items = tx.object_store(ITEMS).map_err(message)?;
    let data = Array::of2(&art.original, &art.png);
    let writes = items
        .put_with_key(&meta, &key)
        .and_then(|_| sources.put_with_key(&data, &key));
    if let Err(e) = writes {
        let _ = tx.abort();
        return Err(message(e));
    }
    transaction_done(&tx).await
}

pub async fn remove(id: &str) -> Result<(), String> {
    let db = Database::open().await?;
    let tx = db.transaction(IdbTransactionMode::Readwrite)?;
    let key = JsValue::from_str(id);
    let deletes = tx
        .object_store(ITEMS)
        .and_then(|s| s.delete(&key))
        .and_then(|_| tx.object_store(SOURCES))
        .and_then(|s| s.delete(&key));
    if let Err(e) = deletes {
        let _ = tx.abort();
        return Err(message(e));
    }
    transaction_done(&tx).await
}

pub async fn read(id: &str) -> Result<Artwork, String> {
    let db = Database::open().await?;
    let tx = db.transaction(IdbTransactionMode::Readonly)?;
    let key = JsValue::from_str(id);
    let meta = tx
        .object_store(ITEMS)
        .map_err(message)?
        .get(&key)
        .map_err(message)?;
    let data = tx
        .object_store(SOURCES)
        .map_err(message)?
        .get(&key)
        .map_err(message)?;
    // Attach both handlers before yielding. A paired response can otherwise
    // arrive while the future for its sibling is completing.
    let meta_result = request_result(&meta);
    let bytes_result = request_result(&data);
    let (meta, data) = futures::join!(meta_result, bytes_result);
    let item: Entry =
        serde_wasm_bindgen::from_value(meta?).map_err(|_| "This library item was removed.")?;
    let data = data?;
    if !Array::is_array(&data) {
        return Err("The element source is unavailable.".into());
    }
    let blobs = Array::from(&data);
    let original: Blob = blobs
        .get(0)
        .dyn_into()
        .map_err(|_| "The element source is unavailable.")?;
    let png: Blob = blobs
        .get(1)
        .dyn_into()
        .map_err(|_| "The element preview is unavailable.")?;
    Ok(Artwork {
        info: item.info,
        name: item.name,
        thumbnail: item.thumbnail,
        original,
        png,
    })
}

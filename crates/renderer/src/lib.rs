mod bridge;
mod effects;
pub mod gpu;
pub use bridge::{RenderEvent, RendererHandle, attach};
pub use effects::{EffectLayer, FrameAction};

pub fn export_worker() -> Result<web_sys::Worker, String> {
    web_sys::Worker::new(concat!(
        "./layr-worker.js?v=",
        env!("LAYR_WORKER_BUILD"),
        "&export"
    ))
    .map_err(js_error)
}

use js_sys::Array;
use serde::{Serialize, de::DeserializeOwned};
use wasm_bindgen::JsValue;

pub fn js_error(error: JsValue) -> String {
    if let Some(s) = error.as_string() {
        return s;
    }
    js_sys::Reflect::get(&error, &"message".into())
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_else(|| "The browser could not complete the operation.".into())
}

/// Structured-clone carries browser objects alongside the shared Rust command.
/// A transferable canvas/buffer must remain an object rather than a JSON field.
pub fn packet<T: Serialize>(command: &T) -> Result<Array, String> {
    let parts = Array::new();
    parts.push(
        &serde_json::to_string(command)
            .map_err(|e| e.to_string())?
            .into(),
    );
    Ok(parts)
}

pub fn unpack<T: DeserializeOwned>(data: JsValue) -> Result<(T, Array), String> {
    if !Array::is_array(&data) {
        return Err("Invalid worker message.".into());
    }
    let parts = Array::from(&data);
    let command = parts.get(0).as_string().ok_or("Missing worker command.")?;
    Ok((
        serde_json::from_str(&command).map_err(|e| e.to_string())?,
        parts,
    ))
}

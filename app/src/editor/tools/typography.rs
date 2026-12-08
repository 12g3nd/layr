use super::{Blob, TextAlign, TextSpec};
use js_sys::Promise;
use leptos::prelude::document;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

pub(super) async fn rasterize(spec: &TextSpec) -> Result<Blob, String> {
    if spec.content.trim().is_empty() {
        return Err("Enter some text first.".into());
    }
    if spec.content.len() > 8192 || !(1.0..=512.0).contains(&spec.size) {
        return Err("Use up to 8192 bytes of text and a font size from 1 to 512 px.".into());
    }
    let (family, weight) = match spec.font.as_str() {
        "DM Sans" => ("DM Sans", 400),
        "DM Sans Light" => ("DM Sans", 300),
        "DM Sans Bold" => ("DM Sans", 700),
        "DM Sans Black" => ("DM Sans", 900),
        "Fahkwang" => ("Fahkwang", 600),
        _ => return Err("Choose a bundled typeface.".into()),
    };
    let font = format!("{weight} {}px \"{family}\"", spec.size);
    let fonts = JsFuture::from(document().fonts().load_with_text(&font, &spec.content))
        .await
        .map_err(|_| "The bundled typeface could not be loaded.")?;
    if js_sys::Array::from(&fonts).length() == 0 {
        return Err("The bundled typeface is unavailable.".into());
    }
    let canvas: HtmlCanvasElement = document()
        .create_element("canvas")
        .map_err(|_| "Canvas unavailable.")?
        .unchecked_into();
    let ctx: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .ok()
        .flatten()
        .ok_or("Text rendering is unavailable.")?
        .unchecked_into();
    ctx.set_font(&font);
    let lines: Vec<_> = spec.content.split('\n').collect();
    let mut max_width = 0f64;
    let mut inset = 1f64;
    for line in &lines {
        let m = ctx
            .measure_text(line)
            .map_err(|_| "Could not measure this text.")?;
        max_width = max_width.max(m.width()).max(m.actual_bounding_box_right());
        inset = inset.max(m.actual_bounding_box_left());
    }
    let pad = inset.ceil() + 1.;
    let line_height = f64::from(spec.size) * 1.35;
    let w = (max_width + 2. * pad).ceil() as u32;
    let h = (line_height * lines.len() as f64 + pad * 2.).ceil() as u32;
    pixlr_engine::validate_dimensions(w, h)?;
    canvas.set_width(w);
    canvas.set_height(h);
    ctx.set_font(&font);
    ctx.set_text_baseline("alphabetic");
    let (align, x) = match spec.align {
        TextAlign::Left => ("left", pad),
        TextAlign::Center => ("center", f64::from(w) / 2.),
        TextAlign::Right => ("right", f64::from(w) - pad),
    };
    ctx.set_text_align(align);
    let [r, g, b, a] = spec.color;
    ctx.set_fill_style_str(&format!("rgba({r},{g},{b},{})", f64::from(a) / 255.));
    for (i, line) in lines.iter().enumerate() {
        ctx.fill_text(line, x, pad + f64::from(spec.size) + i as f64 * line_height)
            .map_err(|_| "Could not render this line of text.")?;
    }
    let encoded = Promise::new(&mut |ok, err| {
        if canvas.to_blob(&ok).is_err() {
            let _ = err.call0(&JsValue::NULL);
        }
    });
    JsFuture::from(encoded)
        .await
        .ok()
        .and_then(|v| v.dyn_into().ok())
        .ok_or_else(|| "Could not encode the text layer.".into())
}

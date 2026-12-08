use super::{bytes, packet, scope, unpack};
use futures_channel::mpsc;
use futures_util::StreamExt;
use js_sys::{Array, Reflect, Uint8Array};
use pixlr_engine::{
    Document, DocumentSpec, ExportArt, ExportEvent, ExportFormat, ExportLayer, ExportRaster,
    ExportRequest, ExportSettings, TextAlign, TextSpec, svg,
};
use pixlr_renderer::js_error;
use wasm_bindgen::{Clamped, JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Blob, BlobPropertyBag, FontFace, FontFaceSet, ImageBitmap, ImageData, ImageEncodeOptions,
    MessageEvent, OffscreenCanvas, OffscreenCanvasRenderingContext2d,
};

fn send(event: &ExportEvent, object: Option<&JsValue>) -> Result<(), String> {
    let data = packet(event)?;
    if let Some(object) = object {
        data.push(object);
    }
    scope().post_message(&data).map_err(js_error)
}

fn progress(percent: u8, stage: &str) -> Result<(), String> {
    send(
        &ExportEvent::Progress {
            percent,
            stage: stage.into(),
        },
        None,
    )
}

fn context(w: u32, h: u32) -> Result<(OffscreenCanvas, OffscreenCanvasRenderingContext2d), String> {
    let canvas = OffscreenCanvas::new(w, h).map_err(js_error)?;
    let ctx = canvas
        .get_context("2d")
        .map_err(js_error)?
        .ok_or("A worker 2D canvas is unavailable.")?
        .dyn_into()
        .map_err(|_| "Worker 2D context is unavailable.")?;
    Ok((canvas, ctx))
}

fn blob(data: &[u8], mime: &str) -> Result<Blob, String> {
    let opts = BlobPropertyBag::new();
    opts.set_type(mime);
    Blob::new_with_u8_array_sequence_and_options(&Array::of1(&Uint8Array::from(data)), &opts)
        .map_err(js_error)
}

async fn load_font(text: &TextSpec) -> Result<String, String> {
    let (family, weight, url) = match text.font.as_str() {
        "DM Sans" => ("DM Sans", "400", "./media/dm-sans-latin.woff2"),
        "DM Sans Light" => ("DM Sans", "300", "./media/dm-sans-latin.woff2"),
        "DM Sans Bold" => ("DM Sans", "700", "./media/dm-sans-latin.woff2"),
        "DM Sans Black" => ("DM Sans", "900", "./media/dm-sans-latin.woff2"),
        "Fahkwang" => ("Fahkwang", "600", "./media/fahkwang-semibold-latin.woff2"),
        _ => return Err("The text layer uses an unavailable typeface.".into()),
    };
    let fonts: FontFaceSet = Reflect::get(&scope(), &"fonts".into())
        .map_err(js_error)?
        .dyn_into()
        .map_err(js_error)?;
    let font = FontFace::new_with_str(family, &format!("url('{url}')")).map_err(js_error)?;
    font.set_weight(weight);
    JsFuture::from(font.load().map_err(js_error)?)
        .await
        .map_err(js_error)?;
    fonts.add(&font).map_err(js_error)?;
    Ok(format!("{weight} {}px \"{family}\"", text.size))
}

enum Artwork {
    Text(TextSpec, String, f64),
    Svg(svg::Vector),
}

impl Artwork {
    async fn prepare(art: &ExportArt) -> Result<Self, String> {
        match art {
            ExportArt::Svg(data) => Ok(Self::Svg(svg::sanitize(data)?)),
            ExportArt::Text(text) => {
                let font = load_font(text).await?;
                let (_, ctx) = context(1, 1)?;
                ctx.set_font(&font);
                let mut inset = 1f64;
                for line in text.content.split('\n') {
                    inset = inset.max(
                        ctx.measure_text(line)
                            .map_err(js_error)?
                            .actual_bounding_box_left(),
                    );
                }
                Ok(Self::Text(text.clone(), font, inset.ceil() + 1.))
            }
        }
    }

    async fn tile(
        &self,
        layer: &ExportLayer,
        tile: ExportRaster,
        inbox: &mut mpsc::UnboundedReceiver<JsValue>,
    ) -> Result<Vec<u8>, String> {
        let (w, h) = (tile.width, tile.height);
        let (_canvas, ctx) = context(w, h)?;
        let [rw, rh] = layer.resolution;
        let (ox, oy) = (tile.x as f64, tile.y as f64);
        match self {
            Self::Text(t, font, pad) => {
                let [nw, nh] = layer.native;
                ctx.set_transform(
                    rw as f64 / f64::from(nw),
                    0.,
                    0.,
                    rh as f64 / f64::from(nh),
                    -ox,
                    -oy,
                )
                .map_err(js_error)?;
                ctx.set_font(font);
                ctx.set_text_baseline("alphabetic");
                let (align, x) = match t.align {
                    TextAlign::Left => ("left", *pad),
                    TextAlign::Center => ("center", f64::from(nw) / 2.),
                    TextAlign::Right => ("right", f64::from(nw) - pad),
                };
                ctx.set_text_align(align);
                let [r, g, b, a] = t.color;
                ctx.set_fill_style_str(&format!("rgba({r},{g},{b},{})", f64::from(a) / 255.));
                for (i, line) in t.content.split('\n').enumerate() {
                    ctx.fill_text(line, x, pad + f64::from(t.size) * (1. + 1.35 * i as f64))
                        .map_err(js_error)?;
                }
            }
            Self::Svg(vector) => {
                // Firefox exposes SVG image decoding through an HTMLImageElement. Request a
                // clipped viewport of the original vector and receive its transferable bitmap.
                let sx = rw as f64 / f64::from(vector.width);
                let sy = rh as f64 / f64::from(vector.height);
                let markup = format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><g transform="matrix({sx} 0 0 {sy} {} {})">{}</g></svg>"#,
                    -ox, -oy, vector.svg
                );
                let data = blob(markup.as_bytes(), "image/svg+xml")?;
                send(
                    &ExportEvent::DecodeSvg {
                        width: w,
                        height: h,
                    },
                    Some(&data),
                )?;
                let reply = inbox.next().await.ok_or("Export was canceled.")?;
                let (reply, parts) = unpack::<ExportRequest>(reply)?;
                match reply {
                    ExportRequest::SvgDecoded => {
                        let img: ImageBitmap = parts.get(1).dyn_into().map_err(js_error)?;
                        let drawn = ctx.draw_image_with_image_bitmap(&img, 0., 0.);
                        img.close();
                        drawn.map_err(js_error)?;
                    }
                    ExportRequest::SvgError(error) => return Err(error),
                    _ => return Err("Unexpected SVG decoder response.".into()),
                }
            }
        }
        Ok(ctx
            .get_image_data(0., 0., f64::from(w), f64::from(h))
            .map_err(js_error)?
            .data()
            .0)
    }
}

async fn render(
    spec: DocumentSpec,
    s: ExportSettings,
    parts: Array,
    inbox: &mut mpsc::UnboundedReceiver<JsValue>,
) -> Result<Blob, String> {
    s.validate()?;
    progress(2, "Opening document")?;
    let source = match parts.get(1).dyn_into::<Blob>() {
        Ok(blob) => Some(bytes(blob).await?),
        Err(_) => None,
    };
    let mut doc = Document::open(spec, source.as_deref())?;
    drop(source);
    if let Ok(blob) = parts.get(2).dyn_into::<Blob>() {
        doc.restore_checkpoint(&bytes(blob).await?)?;
    }
    let mut layers = doc.export_layers(s)?;
    // Crop, masks, retouch and displacement are already represented in the native composite.
    let mut out =
        if doc.output_size() == (s.width, s.height) && layers.iter().all(|l| l.art.is_none()) {
            layers.clear();
            std::mem::take(&mut doc.rgba)
        } else {
            doc.rgba = Vec::new();
            vec![0; (s.width * s.height * 4) as usize]
        };
    for (i, layer) in layers.iter().enumerate() {
        let mut plane = vec![0; out.len()];
        let art = match &layer.art {
            Some(a) => Some(Artwork::prepare(a).await?),
            None => None,
        };
        // Adjacent strips often touch the same source tiles. At most eight
        // decoded tiles (about 32 MiB) survive between strips of this layer.
        let mut cached = std::collections::VecDeque::<(ExportRaster, Vec<u8>)>::new();
        let mut last = 0;
        for top in (0..s.height).step_by(64) {
            let end = (top + 64).min(s.height);
            let band = doc.export_band(layer, s, top..end, &mut plane);
            if let Some(art) = &art {
                for tile in band.rasters(layer) {
                    let pixels = if let Some(i) = cached.iter().position(|(key, _)| *key == tile) {
                        cached.remove(i).unwrap().1
                    } else {
                        if cached.len() == 8 {
                            cached.pop_front();
                        }
                        art.tile(layer, tile, inbox).await?
                    };
                    band.paint(&mut plane, tile, &pixels);
                    cached.push_back((tile, pixels));
                }
            }
            let percent = (6.
                + 80. * (i as f64 + f64::from(end) / f64::from(s.height)) / layers.len() as f64)
                as u8;
            if percent != last {
                progress(percent, "Rendering layers")?;
                last = percent;
            }
        }
        doc.composite_export_layer(layer, s, &mut plane, &mut out, i == 0);
    }
    drop(doc);
    progress(90, "Encoding image")?;
    if s.format != ExportFormat::Webp {
        return blob(&s.encode_still(&out)?, s.format.mime());
    }
    if let Ok(image) = native_webp(s, &out).await {
        return Ok(image);
    }
    blob(&s.encode_still(&out)?, s.format.mime())
}

async fn native_webp(s: ExportSettings, out: &[u8]) -> Result<Blob, String> {
    let (canvas, ctx) = context(s.width, s.height)?;
    let pixels = ImageData::new_with_u8_clamped_array_and_sh(Clamped(out), s.width, s.height)
        .map_err(js_error)?;
    ctx.put_image_data(&pixels, 0., 0.).map_err(js_error)?;
    let opts = ImageEncodeOptions::new();
    opts.set_type(s.format.mime());
    opts.set_quality(f64::from(s.quality) / 100.);
    let image: Blob = JsFuture::from(
        canvas
            .convert_to_blob_with_options(&opts)
            .map_err(js_error)?,
    )
    .await
    .map_err(js_error)?
    .dyn_into()
    .map_err(js_error)?;
    let header = bytes(image.slice_with_f64_and_f64(0., 12.).map_err(js_error)?).await?;
    if image.type_() != "image/webp" || !s.format.matches_header(&header) {
        return Err("The native WebP encoder is unavailable.".into());
    }
    Ok(image)
}

pub fn start() {
    let (sender, mut inbox) = mpsc::unbounded();
    let cb = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
        let _ = sender.unbounded_send(e.data());
    });
    scope().set_onmessage(Some(cb.as_ref().unchecked_ref()));
    cb.forget();
    spawn_local(async move {
        let result = async {
            send(&ExportEvent::Boot, None)?;
            let data = inbox.next().await.ok_or("Export was canceled.")?;
            let (request, parts) = unpack::<ExportRequest>(data)?;
            let ExportRequest::Render { document, settings } = request else {
                return Err("Missing export settings.".into());
            };
            let image = render(document, settings, parts, &mut inbox).await?;
            let header = bytes(image.slice_with_f64_and_f64(0., 12.).map_err(js_error)?).await?;
            if image.type_() != settings.format.mime() || !settings.format.matches_header(&header) {
                return Err("The encoder returned an unexpected image format.".into());
            }
            send(&ExportEvent::Finished, Some(&image))
        }
        .await;
        if let Err(e) = result {
            let _ = send(&ExportEvent::Error(e), None);
        }
        scope().close();
    });
}

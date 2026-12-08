use super::{catalog, svg, Placement};
use js_sys::{Array, Promise, Uint8Array};
use pixlr_engine::{validate_dimensions, ElementInfo};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AbortSignal, Blob, BlobPropertyBag, CanvasRenderingContext2d, HtmlCanvasElement,
    HtmlImageElement, RequestInit, Response, Url,
};

pub(super) fn message(error: JsValue) -> String {
    error
        .as_string()
        .or_else(|| {
            js_sys::Reflect::get(&error, &"message".into())
                .ok()?
                .as_string()
        })
        .unwrap_or_else(|| "The browser could not complete the operation.".into())
}

pub fn blob(bytes: &[u8], mime: &str) -> Result<Blob, String> {
    let args = Array::of1(&Uint8Array::from(bytes));
    let options = BlobPropertyBag::new();
    options.set_type(mime);
    Blob::new_with_u8_array_sequence_and_options(&args, &options).map_err(message)
}

pub async fn bytes(blob: &Blob) -> Result<Vec<u8>, String> {
    JsFuture::from(blob.array_buffer())
        .await
        .map(|v| Uint8Array::new(&v).to_vec())
        .map_err(message)
}

pub async fn response_text(
    url: &str,
    signal: Option<&AbortSignal>,
    max_size: usize,
) -> Result<String, String> {
    let opts = RequestInit::new();
    opts.set_signal(signal);
    let win = web_sys::window().ok_or("The browser is unavailable.")?;
    let value = JsFuture::from(win.fetch_with_str_and_init(url, &opts))
        .await
        .map_err(|_| {
            if !win.navigator().on_line() {
                "You're offline. Use My Elements, or reconnect and retry."
            } else {
                "Iconify could not be reached. Check your connection and retry."
            }
        })?;
    let response: Response = value.dyn_into().map_err(message)?;
    if let Some(err) = catalog::status_error(response.status()) {
        return Err(err.into());
    }
    let value = JsFuture::from(response.blob().map_err(message)?)
        .await
        .map_err(message)?;
    let blob: Blob = value.dyn_into().map_err(message)?;
    if blob.size() > max_size as f64 {
        return Err("The catalogue response is too large.".into());
    }
    String::from_utf8(bytes(&blob).await?)
        .map_err(|_| "The catalogue returned invalid text.".into())
}

fn canvas(
    width: u32,
    height: u32,
) -> Result<(HtmlCanvasElement, CanvasRenderingContext2d), String> {
    let document = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("The browser is unavailable.")?;
    let canvas: HtmlCanvasElement = document
        .create_element("canvas")
        .map_err(message)?
        .dyn_into()
        .map_err(|_| "The browser could not create an element canvas.")?;
    canvas.set_width(width);
    canvas.set_height(height);
    let ctx: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .map_err(message)?
        .ok_or("The element preview is unavailable.")?
        .unchecked_into();
    Ok((canvas, ctx))
}

struct ObjectUrl(String);
impl Drop for ObjectUrl {
    fn drop(&mut self) {
        let _ = Url::revoke_object_url(&self.0);
    }
}

async fn image(blob: &Blob) -> Result<HtmlImageElement, String> {
    let url = ObjectUrl(Url::create_object_url_with_blob(blob).map_err(message)?);
    let image = HtmlImageElement::new().map_err(message)?;
    image.set_src(&url.0);
    JsFuture::from(image.decode())
        .await
        .map_err(|_| "This image is damaged or unsupported.")?;
    Ok(image)
}

async fn png(canvas: &HtmlCanvasElement) -> Result<Blob, String> {
    let p = Promise::new(&mut |resolve, reject| {
        if let Err(e) = canvas.to_blob(&resolve) {
            let _ = reject.call1(&JsValue::NULL, &e);
        }
    });
    JsFuture::from(p)
        .await
        .map_err(message)?
        .dyn_into()
        .map_err(|_| "The browser could not render this element.".into())
}

#[derive(Clone)]
pub struct Artwork {
    pub info: ElementInfo,
    pub name: String,
    pub original: Blob,
    pub png: Blob,
    pub thumbnail: String,
}

fn fitted(w: u32, h: u32, limit: u32) -> (u32, u32) {
    let ratio = f64::from(limit) / f64::from(w.max(h));
    (
        ((f64::from(w) * ratio).round() as u32).max(1),
        ((f64::from(h) * ratio).round() as u32).max(1),
    )
}

impl Artwork {
    pub fn place(self, point: Option<(f32, f32)>) -> Placement {
        Placement {
            name: self.name,
            info: self.info,
            original: self.original,
            png: self.png,
            point,
        }
    }
    async fn render(
        name: String,
        info: ElementInfo,
        original: Blob,
        image: HtmlImageElement,
        size: (u32, u32),
    ) -> Result<Self, String> {
        let (w, h) = size;
        let (tw, th) = fitted(w, h, 72);
        let (thumb, ctx) = canvas(tw, th)?;
        ctx.draw_image_with_html_image_element_and_dw_and_dh(&image, 0., 0., tw.into(), th.into())
            .map_err(message)?;
        let thumbnail = thumb.to_data_url_with_type("image/png").map_err(message)?;
        let png = if info.mime == "image/png" {
            original.clone()
        } else {
            let (raster, ctx) = canvas(w, h)?;
            ctx.draw_image_with_html_image_element_and_dw_and_dh(
                &image,
                0.,
                0.,
                w.into(),
                h.into(),
            )
            .map_err(message)?;
            png(&raster).await?
        };
        Ok(Self {
            name,
            info,
            original,
            png,
            thumbnail,
        })
    }
    pub async fn vector(
        name: String,
        mut info: ElementInfo,
        input: &[u8],
        from_catalog: bool,
    ) -> Result<Self, String> {
        let vector = svg::sanitize(input)?;
        (info.width, info.height) = if from_catalog {
            fitted(vector.width, vector.height, 256)
        } else {
            (vector.width, vector.height)
        };
        let size = if from_catalog || vector.width.max(vector.height) < 512 {
            fitted(
                vector.width,
                vector.height,
                if from_catalog { 1024 } else { 512 },
            )
        } else {
            (vector.width, vector.height)
        };
        let original = blob(vector.svg.as_bytes(), "image/svg+xml")?;
        let render = blob(
            vector.render_svg(size.0, size.1).as_bytes(),
            "image/svg+xml",
        )?;
        Self::render(name, info, original, image(&render).await?, size).await
    }
    pub async fn remote(id: &str) -> Result<Self, String> {
        let info = catalog::attribution(id).ok_or("This collection is unavailable.")?;
        let (_, name) = catalog::parts(id).ok_or("Unknown element.")?;
        let url = catalog::image_url(id).ok_or("Unknown element.")?;
        let raw = response_text(&url, None, svg::MAX_BYTES).await?;
        Self::vector(name.replace('-', " "), info, raw.as_bytes(), true).await
    }
    pub async fn local(file: web_sys::File) -> Result<Self, String> {
        if file.size() > 32. * 1024. * 1024. {
            return Err("Choose an element smaller than 32 MiB.".into());
        }
        let name = file.name();
        let raw = bytes(&file).await?;
        let svg = file.type_() == "image/svg+xml"
            || name.to_ascii_lowercase().ends_with(".svg")
            || raw.iter().copied().find(|b| !b.is_ascii_whitespace()) == Some(b'<');
        let mime = if svg {
            "image/svg+xml"
        } else if raw.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if raw.starts_with(&[0xff, 0xd8, 0xff]) {
            "image/jpeg"
        } else if raw.starts_with(b"RIFF") && raw.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else {
            return Err("Choose an SVG, PNG, JPEG or WebP image.".into());
        };
        use sha2::{Digest, Sha256};
        let hash = format!("{:x}", Sha256::digest(&raw));
        let mut info = ElementInfo {
            source: format!("local:{hash}"),
            author: String::new(),
            license: String::new(),
            license_url: String::new(),
            source_url: String::new(),
            notice: format!("Imported local file · {name}"),
            mime: mime.into(),
            width: 0,
            height: 0,
        };
        if svg {
            return Self::vector(name, info, &raw, false).await;
        }
        let size = imagesize::blob_size(&raw).map_err(|_| "The image header is damaged.")?;
        let w = u32::try_from(size.width).map_err(|_| "The image is too large.")?;
        let h = u32::try_from(size.height).map_err(|_| "The image is too large.")?;
        validate_dimensions(w, h)?;
        let source = blob(&raw, mime)?;
        // Browser decoding applies camera orientation. Use the decoded raster's
        // dimensions for placement, including JPEGs rotated by EXIF.
        let decoded = image(&source).await?;
        let size = (decoded.natural_width(), decoded.natural_height());
        validate_dimensions(size.0, size.1)?;
        (info.width, info.height) = size;
        Self::render(name, info, source, decoded, size).await
    }
}

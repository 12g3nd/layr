use quick_xml::{Reader, XmlVersion, events::Event};
use std::collections::BTreeMap;

const INVALID: &str = "This SVG is malformed or has unsupported artwork.";
const UNSAFE: &str = "This SVG contains active content or external references.";
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
const NAMES: &[&str] = &[
    "svg",
    "g",
    "path",
    "rect",
    "circle",
    "ellipse",
    "polygon",
    "polyline",
    "line",
    "defs",
    "linearGradient",
    "radialGradient",
    "stop",
    "clipPath",
    "mask",
    "title",
    "desc",
    "use",
    "symbol",
];
const PAINT: &[&str] = &[
    "fill",
    "stroke",
    "color",
    "stop-color",
    "stop-opacity",
    "opacity",
    "fill-opacity",
    "stroke-opacity",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-dasharray",
    "stroke-dashoffset",
    "fill-rule",
    "clip-rule",
    "clip-path",
    "mask",
    "display",
    "visibility",
    "vector-effect",
    "paint-order",
];
const GEOMETRY: &[&str] = &[
    "d",
    "cx",
    "cy",
    "r",
    "x",
    "y",
    "x1",
    "y1",
    "x2",
    "y2",
    "rx",
    "ry",
    "fx",
    "fy",
    "fr",
    "points",
    "transform",
    "gradientTransform",
    "gradientUnits",
    "spreadMethod",
    "offset",
    "maskUnits",
    "maskContentUnits",
    "clipPathUnits",
    "preserveAspectRatio",
    "viewBox",
    "width",
    "height",
    "pathLength",
];

fn id(value: &str) -> bool {
    !value.is_empty()
        && value.len() < 256
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn attribute(
    attrs: &mut BTreeMap<String, String>,
    key: &str,
    value: &str,
) -> Result<(), &'static str> {
    let value = value.trim();
    if key.starts_with("on") || key == "xml:base" {
        return Err(UNSAFE);
    }
    if key == "xmlns" {
        return (value == "http://www.w3.org/2000/svg")
            .then_some(())
            .ok_or(UNSAFE);
    }
    if key == "xmlns:xlink" {
        return (value == "http://www.w3.org/1999/xlink")
            .then_some(())
            .ok_or(UNSAFE);
    }
    if key == "style" {
        for declaration in value.split(';').filter(|s| !s.trim().is_empty()) {
            let (k, v) = declaration.split_once(':').ok_or(INVALID)?;
            if !PAINT.contains(&k.trim()) {
                return Err(UNSAFE);
            }
            attribute(attrs, k.trim(), v)?;
        }
        return Ok(());
    }
    if matches!(key, "href" | "xlink:href") {
        if !value.strip_prefix('#').is_some_and(id) {
            return Err(UNSAFE);
        }
        attrs.insert("href".into(), value.into());
        return Ok(());
    }
    if key == "id" {
        if !id(value) {
            return Err(INVALID);
        }
    } else if PAINT.contains(&key) || GEOMETRY.contains(&key) {
        let lower = value.to_ascii_lowercase();
        if lower.contains("url") {
            if !value
                .strip_prefix("url(#")
                .and_then(|s| s.strip_suffix(')'))
                .is_some_and(id)
            {
                return Err(UNSAFE);
            }
        } else if !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" .,+-()#%\t\r\n".contains(&b))
        {
            return Err(UNSAFE);
        }
    } else if key.starts_with("data-")
        || key.starts_with("aria-")
        || matches!(
            key,
            "version"
                | "role"
                | "class"
                | "focusable"
                | "enable-background"
                | "xml:space"
                | "xmlns:svg"
                | "baseProfile"
        )
    {
        return Ok(());
    } else {
        return Err(INVALID);
    }
    attrs.insert(key.into(), value.into());
    Ok(())
}

pub struct Vector {
    pub svg: String,
    pub width: u32,
    pub height: u32,
}

impl Vector {
    pub fn render_svg(&self, width: u32, height: u32) -> String {
        self.svg.replacen(
            &format!("width=\"{}\" height=\"{}\"", self.width, self.height),
            &format!("width=\"{width}\" height=\"{height}\""),
            1,
        )
    }
}

fn dimensions(attrs: &mut BTreeMap<String, String>) -> Result<(u32, u32), &'static str> {
    let length = |s: String| {
        s.trim_end_matches("px")
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n > 0.0)
    };
    let width = attrs.remove("width").and_then(length);
    let height = attrs.remove("height").and_then(length);
    let dims = if let Some(v) = attrs.get("viewBox") {
        let d: Vec<_> = v
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .map(str::parse::<f64>)
            .collect::<Result<_, _>>()
            .map_err(|_| INVALID)?;
        if d.len() != 4 || !d.iter().all(|v| v.is_finite()) || d[2] <= 0. || d[3] <= 0. {
            return Err(INVALID);
        }
        (width.unwrap_or(d[2]), height.unwrap_or(d[3]))
    } else {
        let w = width.ok_or(INVALID)?;
        let h = height.ok_or(INVALID)?;
        attrs.insert("viewBox".into(), format!("0 0 {w} {h}"));
        (w, h)
    };
    let size = (dims.0.round().max(1.) as u32, dims.1.round().max(1.) as u32);
    crate::validate_dimensions(size.0, size.1)
        .map_err(|_| "The SVG dimensions exceed Layr's image limits.")?;
    Ok(size)
}

pub fn sanitize(input: &[u8]) -> Result<Vector, String> {
    if input.len() > MAX_BYTES {
        return Err("SVGs must be 2 MiB or smaller.".into());
    }
    let input = std::str::from_utf8(input)
        .map_err(|_| INVALID)?
        .trim_start_matches('\u{feff}');
    let mut reader = Reader::from_str(input);
    let mut out = String::new();
    let mut depth = 0usize;
    let mut count = 0usize;
    let mut size = None;
    loop {
        let event = reader.read_event().map_err(|_| INVALID)?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                let tag_name = tag.name();
                let name = std::str::from_utf8(tag_name.as_ref()).map_err(|_| INVALID)?;
                if !NAMES.contains(&name) {
                    return Err(UNSAFE.into());
                }
                if depth == 0 && (name != "svg" || size.is_some()) {
                    return Err(INVALID.into());
                }
                count += 1;
                if depth > 64 || count > 20_000 {
                    return Err("The SVG is too complex to import.".into());
                }
                let mut attrs = BTreeMap::new();
                for a in tag.attributes() {
                    let a = a.map_err(|_| INVALID)?;
                    let key = std::str::from_utf8(a.key.as_ref()).map_err(|_| INVALID)?;
                    let value = a
                        .normalized_value(XmlVersion::Implicit1_0)
                        .map_err(|_| INVALID)?;
                    attribute(&mut attrs, key, &value)?;
                }
                out.push('<');
                out.push_str(name);
                if depth == 0 {
                    let (w, h) = dimensions(&mut attrs)?;
                    size = Some((w, h));
                    out.push_str(&format!(
                        " xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\""
                    ));
                }
                for (k, v) in attrs {
                    out.push_str(&format!(" {k}=\"{}\"", quick_xml::escape::escape(&v)));
                }
                if matches!(event, Event::Empty(_)) {
                    out.push_str("/>")
                } else {
                    out.push('>');
                    depth += 1
                }
            }
            Event::End(tag) => {
                depth = depth.checked_sub(1).ok_or(INVALID)?;
                out.push_str("</");
                out.push_str(std::str::from_utf8(tag.name().as_ref()).map_err(|_| INVALID)?);
                out.push('>')
            }
            Event::Text(_) | Event::Comment(_) | Event::Decl(_) => {}
            Event::Eof => break,
            _ => return Err(UNSAFE.into()),
        }
    }
    let (width, height) = size.filter(|_| depth == 0).ok_or(INVALID)?;
    Ok(Vector {
        svg: out,
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalized_svg_preserves_viewbox_paint_gradient_and_coordinates() {
        let input=br##"<svg width="1em" height="1em" viewBox="-2 0 16 8"><defs><linearGradient id="a"><stop offset="0" stop-color="#ba7"/></linearGradient></defs><path style="fill:url(#a);opacity:.7" d="M1 2L4 5z"/></svg>"##;
        let doc = sanitize(input).unwrap();
        assert_eq!((doc.width, doc.height), (16, 8));
        assert!(doc.svg.contains("viewBox=\"-2 0 16 8\""));
        assert!(doc.svg.contains("fill=\"url(#a)\""));
        assert!(
            doc.render_svg(256, 128)
                .contains("width=\"256\" height=\"128\"")
        );
    }
    #[test]
    fn rejects_script_external_paint_resources_and_rebound_namespaces() {
        for node in [
            r#"<script/>"#,
            r#"<foreignObject/>"#,
            r#"<use href="https://example.invalid/a"/>"#,
            r#"<path onload="x"/>"#,
            r#"<g style="fill:url(https://example.invalid/a)"/>"#,
            r#"<rect fill="u&#x72;l(https://example.invalid/a)"/>"#,
            r#"<svg xmlns="https://example.invalid"/>"#,
            r#"<image/>"#,
        ] {
            assert!(
                sanitize(format!("<svg viewBox=\"0 0 32 32\">{node}</svg>").as_bytes()).is_err(),
                "{node}"
            );
        }
        assert!(sanitize(br#"<!DOCTYPE svg><svg width="1" height="1"/>"#).is_err());
    }
}

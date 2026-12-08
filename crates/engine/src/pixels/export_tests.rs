use super::*;
use crate::{ElementInfo, ExportFormat, ExportSettings, TextAlign, TextSpec};

fn settings(width: u32, height: u32, format: ExportFormat) -> ExportSettings {
    ExportSettings {
        width,
        height,
        format,
        quality: 95,
        matte: [223, 184, 32],
    }
}

#[test]
fn jpeg_matte_and_quality_are_encoded_in_the_file() {
    let s = settings(64, 32, ExportFormat::Jpeg);
    let mut pixels = vec![0; 64 * 32 * 4];
    for y in 0..32 {
        for x in 32..64 {
            let i = (y * 64 + x) * 4;
            pixels[i..i + 4].copy_from_slice(&[
                (x * 11 + y * 19) as u8,
                (x * 7 + y * 13) as u8,
                70,
                255,
            ]);
        }
    }
    let file = s.encode_still(&pixels).unwrap();
    let image = image::load_from_memory(&file).unwrap().to_rgb8();
    assert_eq!(image.dimensions(), (64, 32));
    assert!(
        image
            .get_pixel(1, 1)
            .0
            .into_iter()
            .zip(s.matte)
            .all(|(a, b)| a.abs_diff(b) <= 2)
    );
    let low = ExportSettings { quality: 5, ..s }
        .encode_still(&pixels)
        .unwrap();
    assert!(low.len() < file.len());
    let png = ExportSettings {
        format: ExportFormat::Png,
        ..s
    }
    .encode_still(&pixels)
    .unwrap();
    assert_eq!(
        image::load_from_memory(&png).unwrap().to_rgba8().as_raw(),
        &pixels
    );
}

#[test]
fn output_scale_uses_original_artwork_and_preserves_tile_boundaries() {
    let mut d = Document::open(
        DocumentSpec {
            name: "Test".into(),
            width: 2050,
            height: 1,
            background: [0; 4],
        },
        None,
    )
    .unwrap();
    let cache = encode_png(1, 1, &[229, 11, 7, 255]).unwrap();
    let info = ElementInfo {
        mime: "image/svg+xml".into(),
        source: "local".into(),
        ..Default::default()
    };
    d.add_element("Vector".into(), info, [1025., 0.5], &cache, b"<svg/>")
        .unwrap();
    let id = d.selected;
    d.edit(LayerEdit::SetTransform {
        id,
        transform: Transform {
            x: 0.,
            y: 0.,
            width: 2050.,
            height: 1.,
            rotation: 0.,
        },
    })
    .unwrap();
    let s = settings(2050, 1, ExportFormat::Png);
    let plans = d.export_layers(s).unwrap();
    let plan = &plans[1];
    assert!(matches!(plan.art, Some(ExportArt::Svg(_))));
    let mut raw = vec![0; 2050 * 4];
    let band = d.export_band(plan, s, 0..1, &mut raw);
    let tiles = band.rasters(plan);
    assert_eq!(tiles.len(), 3);
    for t in tiles {
        let mut data = vec![0; (t.width * t.height * 4) as usize];
        for (x, p) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *p = [(t.x + x as u64) as u8, 40, 81, 255];
        }
        band.paint(&mut raw, t, &data);
    }
    for (x, p) in raw.as_chunks::<4>().0.iter().enumerate() {
        assert_eq!(p, &[x as u8, 40, 81, 255]);
    }
    let text = TextSpec {
        content: "Layr".into(),
        font: "DM Sans".into(),
        align: TextAlign::Left,
        color: [255; 4],
        size: 12.,
    };
    d.set_text(None, text, [1., 0.5], &cache).unwrap();
    assert!(matches!(
        d.export_layers(s).unwrap()[2].art,
        Some(ExportArt::Text(_))
    ));
}

#[test]
fn natural_size_export_matches_crop_rotation_blend_and_alpha() {
    let mut d = Document::open(
        DocumentSpec {
            name: "Test".into(),
            width: 4,
            height: 3,
            background: [127, 161, 39, 140],
        },
        None,
    )
    .unwrap();
    d.edit(LayerEdit::Add {
        name: "Tint".into(),
        color: [73, 141, 215, 138],
    })
    .unwrap();
    d.edit(LayerEdit::SetBlend {
        id: d.selected,
        blend: BlendMode::Overlay,
    })
    .unwrap();
    d.edit(LayerEdit::SetCrop {
        crop: Crop {
            x: 1,
            y: 0,
            width: 2,
            height: 3,
            flip_x: true,
            flip_y: false,
            turns: 1,
        },
    })
    .unwrap();
    let (w, h) = d.output_size();
    let s = settings(w, h, ExportFormat::Png);
    let mut result = vec![0; (w * h * 4) as usize];
    for (i, l) in d.export_layers(s).unwrap().into_iter().enumerate() {
        let mut raw = vec![0; result.len()];
        d.export_band(&l, s, 0..h, &mut raw);
        d.composite_export_layer(&l, s, &mut raw, &mut result, i == 0);
    }
    assert_eq!(result, d.rgba);
}

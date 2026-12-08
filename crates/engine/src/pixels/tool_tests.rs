use super::*;
use crate::{Brush, ElementInfo, TextAlign, TextSpec};

fn spec(w: u32, h: u32) -> DocumentSpec {
    DocumentSpec {
        name: "Tools".into(),
        width: w,
        height: h,
        background: [0; 4],
    }
}
fn red_chart(w: u32, h: u32) -> Vec<u8> {
    encode_png(
        w,
        h,
        &(1..=w * h)
            .flat_map(|n| [n as u8, 0, 0, 255])
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

#[test]
fn crop_maps_pointer_without_losing_original_pixels() {
    let src = red_chart(4, 3);
    let mut doc = Document::open(spec(4, 3), Some(&src)).unwrap();
    let original = doc.rgba.clone();
    let crop = Crop {
        x: 1,
        y: 0,
        width: 2,
        height: 3,
        turns: 1,
        flip_x: true,
        flip_y: false,
    };
    for t in 0..4 {
        for fx in [false, true] {
            for fy in [false, true] {
                let c = Crop {
                    turns: t,
                    flip_x: fx,
                    flip_y: fy,
                    ..crop
                };
                let [u, v] = c.from_document(1.5, 2.25);
                assert_eq!(c.to_document(u, v), [1.5, 2.25]);
            }
        }
    }
    let mut scratch = Vec::new();
    doc.preview_crop(crop, &mut scratch).unwrap();
    assert_eq!(doc.rgba, original);
    assert_eq!(
        scratch
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[0])
            .collect::<Vec<_>>(),
        [11, 7, 3, 10, 6, 2]
    );
    doc.edit(LayerEdit::SetCrop { crop }).unwrap();
    assert_eq!(doc.rgba, scratch);
    assert_eq!(decode(&doc.png().unwrap()).unwrap().dimensions(), (3, 2));
    let mut recovered = Document::open(spec(4, 3), Some(&src)).unwrap();
    recovered
        .restore_checkpoint(&doc.checkpoint().unwrap())
        .unwrap();
    assert_eq!(recovered.crop, crop);
    assert_eq!(recovered.rgba, doc.rgba);
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(doc.rgba, original);
    assert!(
        doc.edit(LayerEdit::SetCrop {
            crop: Crop {
                x: u32::MAX,
                ..crop
            }
        })
        .is_err()
    );
}

#[test]
fn arrange_preview_hit_test_and_undo_use_layer_coordinates() {
    let mut doc = Document::open(spec(6, 6), None).unwrap();
    doc.add_image("Marks".into(), &red_chart(2, 1)).unwrap();
    let id = doc.selected;
    let old = doc.rgba.clone();
    let t = Transform {
        x: 1.,
        y: 2.,
        width: 4.,
        height: 2.,
        rotation: 90.,
    };
    let mut scratch = Vec::new();
    doc.preview_transform(id, t, &mut scratch).unwrap();
    assert_eq!(doc.rgba, old);
    doc.edit(LayerEdit::SetTransform { id, transform: t })
        .unwrap();
    assert_eq!(doc.rgba, scratch);
    for y in 0..6 {
        for x in 0..6 {
            let i = ((y * 6 + x) * 4) as usize;
            assert_eq!(
                doc.rgba[i + 3],
                if (2..4).contains(&x) && (1..5).contains(&y) {
                    255
                } else {
                    0
                }
            );
        }
    }
    doc.edit(LayerEdit::Select { id: 1 }).unwrap();
    doc.edit(LayerEdit::Pick { x: 2.5, y: 1.5 }).unwrap();
    assert_eq!(doc.selected, id);
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(doc.rgba, old);
    doc.edit(LayerEdit::SetLocked { id, locked: true }).unwrap();
    assert!(doc.preview_transform(id, t, &mut scratch).is_err());
    assert!(
        doc.edit(LayerEdit::SetTransform { id, transform: t })
            .is_err()
    );
}

#[test]
fn filters_blur_associated_edges_and_adjust_only_the_selected_layer() {
    let mut doc = Document::open(spec(3, 3), None).unwrap();
    doc.add_image(
        "Red pixel".into(),
        &encode_png(1, 1, &[255, 0, 0, 255]).unwrap(),
    )
    .unwrap();
    let id = doc.selected;
    let basic = doc.rgba.clone();
    let effects = Effects {
        blur: 1,
        grayscale: true,
        ..Default::default()
    };
    doc.edit(LayerEdit::SetEffects { id, effects }).unwrap();
    assert_eq!(doc.rgba, [54, 54, 54, 28].repeat(9));
    assert_eq!(doc.layer_pixels(id, true).unwrap(), basic);
    assert_eq!(doc.composite_below(id).unwrap(), vec![0; 36]);
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(doc.rgba, basic);
    let mut doc = Document::open(
        DocumentSpec {
            background: [64, 96, 128, 255],
            ..spec(1, 1)
        },
        None,
    )
    .unwrap();
    for (e, expected) in [
        (
            Effects {
                exposure: 1.,
                ..Default::default()
            },
            [128, 192, 255, 255],
        ),
        (
            Effects {
                temperature: 1.,
                ..Default::default()
            },
            [90, 96, 103, 255],
        ),
        (
            Effects {
                saturation: -1.,
                ..Default::default()
            },
            [92, 92, 92, 255],
        ),
        (
            Effects {
                contrast: 0.5,
                ..Default::default()
            },
            [1, 65, 129, 255],
        ),
    ] {
        doc.edit(LayerEdit::SetEffects { id: 1, effects: e })
            .unwrap();
        assert_eq!(doc.rgba, expected);
    }
    let before = doc.view();
    assert!(
        doc.edit(LayerEdit::SetEffects {
            id: 1,
            effects: Effects {
                contrast: f32::NAN,
                ..Default::default()
            }
        })
        .is_err()
    );
    assert_eq!(doc.view(), before);
}

#[test]
fn brush_crosses_tiles_once_and_eraser_reveals_underlying_layer() {
    let mut doc = Document::open(
        DocumentSpec {
            background: [10, 20, 30, 255],
            ..spec(258, 4)
        },
        None,
    )
    .unwrap();
    doc.edit(LayerEdit::Add {
        name: "Ink".into(),
        color: [0; 4],
    })
    .unwrap();
    let id = doc.selected;
    let brush = Brush {
        size: 1.,
        color: [255, 0, 0, 255],
        opacity: 128,
        erase: false,
        softness: 0.,
    };
    let coords = vec![[252.5, 1.5], [257.5, 1.5], [252.5, 1.5]];
    let empty = doc.rgba.clone();
    let rev = doc.view().revision;
    doc.edit(LayerEdit::Stroke {
        id,
        brush,
        points: coords.clone(),
    })
    .unwrap();
    assert_eq!(doc.view().revision, rev + 1);
    assert_eq!(doc.layers[1].tiles.len(), 2);
    let top = doc.layer_pixels(id, true).unwrap();
    for x in 252..258 {
        assert_eq!(&top[(258 + x) * 4..(259 + x) * 4], &[255, 0, 0, 128]);
    }
    let painted = doc.rgba.clone();
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(doc.rgba, empty);
    doc.edit(LayerEdit::Redo).unwrap();
    assert_eq!(doc.rgba, painted);
    doc.edit(LayerEdit::Stroke {
        id,
        brush: Brush {
            opacity: 255,
            erase: true,
            ..brush
        },
        points: coords,
    })
    .unwrap();
    assert_eq!(doc.rgba, empty);
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(doc.rgba, painted);
}

#[test]
fn soft_brush_feathers_edge_pixels() {
    let mut doc = Document::open(spec(32, 32), None).unwrap();
    let id = doc.selected;
    doc.edit(LayerEdit::Stroke {
        id,
        brush: Brush {
            size: 20.,
            color: [255, 255, 255, 255],
            opacity: 255,
            erase: false,
            softness: 0.8,
        },
        points: vec![[16.5, 16.5]],
    })
    .unwrap();
    let pixels = doc.layer_pixels(id, true).unwrap();
    let alpha_at = |x: usize, y: usize| pixels[(y * 32 + x) * 4 + 3];
    let center = alpha_at(16, 16);
    let mid = alpha_at(23, 16);
    assert_eq!(center, 255);
    assert!(
        mid > 0 && mid < center,
        "expected feathered edge, got {mid}"
    );
}

#[test]
fn text_is_editable_after_restore_and_element_owns_original_and_high_res_cache() {
    let mut doc = Document::open(spec(4, 4), None).unwrap();
    let text = TextSpec {
        content: "Layr".into(),
        font: "DM Sans".into(),
        align: TextAlign::Center,
        size: 14.,
        color: [20, 40, 60, 255],
    };
    let run = encode_png(2, 1, &[20, 40, 60, 255].repeat(2)).unwrap();
    doc.set_text(None, text.clone(), [2., 2.5], &run).unwrap();
    let txt = doc.selected;
    let info = ElementInfo {
        source: "openmoji:sun".into(),
        license: "CC BY-SA 4.0".into(),
        mime: "image/svg+xml".into(),
        width: 2,
        height: 2,
        ..Default::default()
    };
    let svg = b"<svg viewBox='0 0 2 2'><path d='M0 0h2v2z'/></svg>";
    doc.add_element("Sun".into(), info.clone(), [2., 2.], &red_chart(8, 8), svg)
        .unwrap();
    let sticker = doc.selected;
    let layer = &doc.layers[doc.index(sticker).unwrap()];
    assert_eq!(layer.state.transform.width, 2.);
    assert_eq!(layer.native.width, 8.);
    let pixels = doc.rgba.clone();
    let mut recovered = Document::open(spec(4, 4), None).unwrap();
    recovered
        .restore_checkpoint(&doc.checkpoint().unwrap())
        .unwrap();
    assert_eq!(recovered.rgba, pixels);
    assert_eq!(
        recovered.element_original(sticker).unwrap(),
        Some(svg.as_slice())
    );
    let state = recovered.view();
    assert_eq!(state.layers[1].text.as_ref(), Some(&text));
    assert_eq!(state.layers[2].element.as_ref(), Some(&info));
    let changed = TextSpec {
        content: "After reload".into(),
        align: TextAlign::Right,
        ..text.clone()
    };
    recovered
        .set_text(Some(txt), changed.clone(), [0., 0.], &red_chart(3, 1))
        .unwrap();
    assert_eq!(recovered.view().layers[1].text.as_ref(), Some(&changed));
    recovered.edit(LayerEdit::Undo).unwrap();
    assert_eq!(recovered.view().layers[1].text.as_ref(), Some(&text));
    assert_eq!(recovered.rgba, pixels);
}

#[test]
fn opens_an_independent_phase_two_binary_fixture() {
    let mut bytes = b"LAYR\x02".to_vec();
    for n in [2u32, 1, 9, 3, 2, 2, 1, 4] {
        bytes.extend_from_slice(&n.to_le_bytes());
    }
    bytes.extend_from_slice(b"Base");
    bytes.extend_from_slice(&[1, 255, 0, 0, 0, 0, 0, 0]);
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&3u32.to_le_bytes());
    bytes.extend_from_slice(b"Ink");
    bytes.extend_from_slice(&[1, 255, 0, 1, 1, 2, 3, 255, 0, 0, 0, 0]);
    let mut doc = Document::open(spec(2, 1), None).unwrap();
    doc.restore_checkpoint(&bytes).unwrap();
    assert_eq!(doc.rgba, [1, 2, 3, 255].repeat(2));
    assert_eq!(doc.view().revision, 9);
    assert_eq!(doc.crop, Crop::full(2, 1));
    assert_eq!(doc.view().layers[1].transform.width, 2.);
    assert!(doc.checkpoint().unwrap().starts_with(b"LAYR\x03"));
}

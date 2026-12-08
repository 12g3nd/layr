use super::*;
use crate::{LiquifyMode, LiquifyStroke, MaskEdit, MaskShape, RetouchMode};

fn spec(w: u32, h: u32) -> DocumentSpec {
    DocumentSpec {
        name: "Advanced tools".into(),
        width: w,
        height: h,
        background: [50, 60, 70, 255],
    }
}
fn px(doc: &Document, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * doc.output_size().0 + x) * 4) as usize;
    doc.rgba[i..i + 4].try_into().unwrap()
}
fn mask(doc: &mut Document, edit: MaskEdit) -> bool {
    doc.edit(LayerEdit::Mask { id: 1, edit }).unwrap()
}
fn chart(w: u32, h: u32) -> Vec<u8> {
    let data: Vec<_> = (0..w * h)
        .flat_map(|n| [(n % w % 251) as u8, (n / w) as u8, 91, 255])
        .collect();
    encode_png(w, h, &data).unwrap()
}
#[test]
fn feathered_mask_crosses_tiles_as_one_edit_and_restores_source() {
    let mut doc = Document::open(spec(520, 11), None).unwrap();
    let original = doc.rgba.clone();
    assert!(mask(
        &mut doc,
        MaskEdit::Stroke {
            keep: false,
            size: 8.,
            feather: 3.,
            points: vec![[251.5, 5.5], [258.5, 5.5]]
        }
    ));
    assert_eq!(doc.journal.undo.len(), 1);
    for x in 251..259 {
        assert_eq!(px(&doc, x, 5)[3], 0);
    }
    assert_eq!(px(&doc, 256, 2)[3], 127);
    let edge = doc.rgba.clone();
    assert!(mask(
        &mut doc,
        MaskEdit::Stroke {
            keep: true,
            size: 1.,
            feather: 0.,
            points: vec![[256.5, 5.5]]
        }
    ));
    assert_eq!(px(&doc, 256, 5), [50, 60, 70, 255]);
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(doc.rgba, edge);
    assert!(mask(&mut doc, MaskEdit::Invert));
    assert_eq!(px(&doc, 256, 2)[3], 128);
    assert_eq!(px(&doc, 100, 5)[3], 0);
    assert!(mask(&mut doc, MaskEdit::Reset));
    assert_eq!(doc.rgba, original);
    assert!(doc.layers[0].tiles.is_empty());
}

#[test]
fn geometric_masks_follow_affine_restore_and_pick_transparency() {
    let mut doc = Document::open(spec(16, 16), None).unwrap();
    mask(
        &mut doc,
        MaskEdit::Shape {
            shape: MaskShape::Ellipse,
            from: [4., 4.],
            to: [12., 12.],
            feather: 0.,
        },
    );
    assert_eq!(px(&doc, 4, 4)[3], 0);
    assert_eq!(px(&doc, 8, 8)[3], 255);
    let saved = doc.checkpoint().unwrap();
    assert!(saved.starts_with(b"LAYR\x04"));
    let mut recovered = Document::open(spec(16, 16), None).unwrap();
    recovered.restore_checkpoint(&saved).unwrap();
    assert_eq!(recovered.rgba, doc.rgba);
    let t = Transform {
        x: 3.,
        ..recovered.layers[0].state.transform
    };
    recovered
        .edit(LayerEdit::SetTransform {
            id: 1,
            transform: t,
        })
        .unwrap();
    assert_eq!(px(&recovered, 5, 8)[3], 0);
    assert_eq!(px(&recovered, 10, 8)[3], 255);
    let before = recovered.rgba.clone();
    assert!(
        recovered
            .restore_checkpoint(&saved[..saved.len() - 1])
            .is_err()
    );
    assert_eq!(recovered.rgba, before);
    recovered
        .edit(LayerEdit::SetLocked {
            id: 1,
            locked: true,
        })
        .unwrap();
    assert!(
        recovered
            .edit(LayerEdit::Mask {
                id: 1,
                edit: MaskEdit::Reset
            })
            .is_err()
    );
}

#[test]
fn overlapping_clone_uses_pointer_down_pixels_and_mask_at_tile_boundary() {
    let data = chart(270, 7);
    let mut doc = Document::open(spec(270, 7), Some(&data)).unwrap();
    mask(
        &mut doc,
        MaskEdit::Stroke {
            keep: false,
            size: 1.,
            feather: 0.,
            points: vec![[256.5, 3.5]],
        },
    );
    let start = doc.rgba.clone();
    let op = LayerEdit::Retouch {
        id: 1,
        mode: RetouchMode::Clone,
        source: [250.5, 3.5],
        size: 1.,
        opacity: 255,
        points: vec![[254.5, 3.5], [260.5, 3.5]],
    };
    assert!(doc.edit(op.clone()).unwrap());
    for x in [254, 255, 257, 258, 259] {
        assert_eq!(px(&doc, x, 3)[0], ((x - 4) % 251) as u8);
    }
    // Masked donor at 256 and masked destination at 256 are both protected.
    assert_eq!(px(&doc, 260, 3)[0], 9);
    assert_eq!(px(&doc, 256, 3)[3], 0);
    let edited = doc.rgba.clone();
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(doc.rgba, start);
    doc.edit(LayerEdit::Redo).unwrap();
    assert_eq!(doc.rgba, edited);
    doc.edit(LayerEdit::SetLocked {
        id: 1,
        locked: true,
    })
    .unwrap();
    assert!(doc.edit(op).is_err());
    assert_eq!(doc.rgba, edited);
}

#[test]
fn healing_transfers_donor_texture_to_local_target_color() {
    let mut data = Vec::new();
    for y in 0..9 {
        for x in 0..20 {
            let shade = if x == 4 && y == 4 {
                90
            } else if x < 10 {
                30
            } else {
                180
            };
            data.extend_from_slice(&[shade, shade, shade, 255]);
        }
    }
    let mut doc = Document::open(spec(20, 9), Some(&encode_png(20, 9, &data).unwrap())).unwrap();
    assert!(
        doc.edit(LayerEdit::Retouch {
            id: 1,
            mode: RetouchMode::Heal,
            source: [4.5, 4.5],
            size: 2.,
            opacity: 255,
            points: vec![[15.5, 4.5]]
        })
        .unwrap()
    );
    let [r, g, b, a] = px(&doc, 15, 4);
    assert!(r > 180 && r < 240);
    assert_eq!([g, b, a], [r, r, 255]);
    assert_eq!(px(&doc, 4, 4), [90, 90, 90, 255]);
    assert_eq!(px(&doc, 18, 4), [180, 180, 180, 255]);
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(doc.rgba, data);
}

#[test]
fn transparent_healing_destination_and_transparent_clone_donor_preserve_raw_pixels() {
    let pixels = [
        [250, 30, 15, 255],
        [40, 20, 10, 128],
        [155, 67, 98, 0],
        [250, 250, 250, 0],
    ]
    .concat();
    let data = encode_png(4, 1, &pixels).unwrap();
    let mut doc = Document::open(spec(4, 1), Some(&data)).unwrap();
    let edit = |mode, source, x| LayerEdit::Retouch {
        id: 1,
        mode,
        source: [source, 0.5],
        size: 1.,
        opacity: 255,
        points: vec![[x, 0.5]],
    };
    assert!(!doc.edit(edit(RetouchMode::Heal, 0.5, 2.5)).unwrap());
    assert!(!doc.edit(edit(RetouchMode::Clone, 2.5, 1.5)).unwrap());
    assert_eq!(doc.rgba, pixels);
    assert!(!doc.view().can_undo);
}

fn node(field: &LiquifyPreview, x: u32, y: u32) -> [f32; 2] {
    let i = ((y * field.width + x) * 4) as usize;
    [
        i16::from_le_bytes([field.bytes[i], field.bytes[i + 1]]) as f32 / 32.,
        i16::from_le_bytes([field.bytes[i + 2], field.bytes[i + 3]]) as f32 / 32.,
    ]
}
#[test]
fn gpu_field_preview_agrees_with_committed_sampling_and_checkpoint_across_tiles() {
    let data = chart(512, 16);
    let mut doc = Document::open(spec(512, 16), Some(&data)).unwrap();
    let original = doc.rgba.clone();
    let original_checkpoint = doc.checkpoint().unwrap();
    let stroke = LiquifyStroke {
        mode: LiquifyMode::Push,
        size: 28.,
        strength: 1.,
        points: vec![[251., 8.], [263., 8.]],
    };
    let field = doc.liquify_preview_field(1, &stroke).unwrap();
    assert_eq!(field.step, 2);
    assert_eq!(doc.checkpoint().unwrap(), original_checkpoint);
    assert!(!doc.view().can_undo);
    let source = doc.liquify_preview_source(1).unwrap();
    assert_eq!(source.output_to_local, [[0., 0.], [1., 0.], [0., 1.]]);
    assert_eq!(source.pixels, original);
    assert!(source.mask.is_empty());
    doc.edit(LayerEdit::Liquify { id: 1, stroke }).unwrap();
    let (x, y) = (262, 8);
    let mut offset = 0.;
    // Native center (262.5,8.5) is one quarter of the way between grid nodes.
    for (i, j, weight) in [
        (0, 0, 0.5625),
        (1, 0, 0.1875),
        (0, 1, 0.1875),
        (1, 1, 0.0625),
    ] {
        offset += node(&field, x / 2 + i, y / 2 + j)[0] * weight;
    }
    assert!(offset < -2.);
    let sx = x as f32 + offset;
    let red = |i: u32| f32::from(source.pixels[((y * source.width + i) * 4) as usize]);
    let expected = (red(sx.floor() as u32) * (1. - sx.fract()) + red(sx.ceil() as u32) * sx.fract())
        .round() as u8;
    assert_eq!(px(&doc, x, y)[0], expected);
    assert!(doc.layers[0].tiles.is_empty());
    let edited = doc.rgba.clone();
    let mut restored = Document::open(spec(512, 16), Some(&data)).unwrap();
    restored
        .restore_checkpoint(&doc.checkpoint().unwrap())
        .unwrap();
    assert_eq!(restored.rgba, edited);
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(doc.rgba, original);
    doc.edit(LayerEdit::Redo).unwrap();
    assert_eq!(doc.rgba, edited);
}

#[test]
fn radial_field_direction_restore_mask_and_bound() {
    let mut doc = Document::open(spec(64, 32), None).unwrap();
    let stroke = |mode| LiquifyStroke {
        mode,
        size: 26.,
        strength: 1.,
        points: vec![[32., 16.]],
    };
    for (mode, sign) in [(LiquifyMode::Expand, -1.), (LiquifyMode::Pinch, 1.)] {
        let f = doc.liquify_preview_field(1, &stroke(mode)).unwrap();
        assert!(node(&f, 37, 16)[0] * sign > 0.);
        assert_eq!(node(&f, 47, 16), [0., 0.]);
    }
    doc.edit(LayerEdit::Liquify {
        id: 1,
        stroke: stroke(LiquifyMode::Expand),
    })
    .unwrap();
    let restored = doc
        .liquify_preview_field(1, &stroke(LiquifyMode::Restore))
        .unwrap();
    assert!(
        node(&restored, 37, 16)[0].abs() < doc.layers[0].field.sample(64, 32, [37., 16.])[0].abs()
    );
    mask(&mut doc, MaskEdit::Invert);
    assert!(
        !doc.edit(LayerEdit::Liquify {
            id: 1,
            stroke: stroke(LiquifyMode::Pinch)
        })
        .unwrap()
    );
    assert!(
        doc.liquify_preview_source(1)
            .unwrap()
            .mask
            .iter()
            .all(|a| *a == 0)
    );
    doc.edit(LayerEdit::SetLocked {
        id: 1,
        locked: true,
    })
    .unwrap();
    assert!(
        doc.liquify_preview_field(1, &stroke(LiquifyMode::Push))
            .is_err()
    );
    assert!(
        doc.edit(LayerEdit::Liquify {
            id: 1,
            stroke: stroke(LiquifyMode::Restore)
        })
        .is_err()
    );
    assert!(!Field::valid(&[255; 4], 64, 32));
}

#[test]
fn displaced_source_outside_layer_is_transparent_and_undo_restores_edge() {
    let mut doc = Document::open(spec(40, 12), None).unwrap();
    let original = doc.rgba.clone();
    let stroke = LiquifyStroke {
        mode: LiquifyMode::Push,
        size: 30.,
        strength: 1.,
        points: vec![[0., 6.], [9., 6.]],
    };
    doc.edit(LayerEdit::Liquify { id: 1, stroke }).unwrap();
    assert_eq!(px(&doc, 1, 6), [0; 4]);
    assert_eq!(px(&doc, 33, 6), [50, 60, 70, 255]);
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(doc.rgba, original);
}

#[test]
fn large_sparse_mask_and_liquify_field_have_bounded_storage() {
    let mut doc = Document::open(spec(4096, 3072), None).unwrap();
    mask(
        &mut doc,
        MaskEdit::Shape {
            shape: MaskShape::Rectangle,
            from: [253., 88.],
            to: [259., 95.],
            feather: 0.,
        },
    );
    assert_eq!(doc.layers[0].mask.tiles.len(), 2);
    assert_eq!(doc.layers[0].mask.bytes(), 2 * 256 * 256);
    assert_eq!(px(&doc, 256, 92), [50, 60, 70, 255]);
    assert_eq!(px(&doc, 259, 92), [0; 4]);
    assert!(doc.checkpoint().unwrap().len() < 132_000);
    mask(&mut doc, MaskEdit::Reset);
    let stroke = LiquifyStroke {
        mode: LiquifyMode::Push,
        size: 100.,
        strength: 1.,
        points: vec![[245., 90.], [265., 90.]],
    };
    let field = doc.liquify_preview_field(1, &stroke).unwrap();
    assert_eq!(field.bytes.len(), 257 * 193 * 4);
    assert!(doc.edit(LayerEdit::Liquify { id: 1, stroke }).unwrap());
    let [left, top, right, bottom] = doc.layers[0].field.bounds(4096, 3072);
    assert!(right > left && bottom > top && right - left <= 160 && bottom - top <= 144);
}

#[test]
fn phase_three_checkpoint_regains_mask_editing_without_migration_loss() {
    // Independent v3 one-layer project, with full crop and the original base reference.
    let mut bytes = b"LAYR\x03".to_vec();
    for word in [8u32, 6, 7, 2, 1, 1, 0, 0, 8, 6] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.push(0);
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(b"A");
    bytes.extend_from_slice(&[1, 255, 0, 0, 0, 0, 0, 0, 0]);
    let mut doc = Document::open(spec(8, 6), None).unwrap();
    doc.restore_checkpoint(&bytes).unwrap();
    assert_eq!(doc.revision, 7);
    assert_eq!(doc.layers[0].state.name, "A");
    assert_eq!(doc.checkpoint().unwrap(), bytes);
    mask(&mut doc, MaskEdit::Invert);
    assert_eq!(px(&doc, 1, 1), [0; 4]);
    doc.edit(LayerEdit::Undo).unwrap();
    assert_eq!(px(&doc, 1, 1), [50, 60, 70, 255]);
}

use super::*;
use LayerEdit::*;

fn spec(w: u32, h: u32, bg: [u8; 4]) -> DocumentSpec {
    DocumentSpec {
        name: "Test".into(),
        width: w,
        height: h,
        background: bg,
    }
}
fn add(doc: &mut Document, color: [u8; 4]) -> LayerId {
    assert!(
        doc.edit(Add {
            name: "Overlay".into(),
            color
        })
        .unwrap()
    );
    doc.selected
}

#[test]
fn lossless_png_retains_dimensions_and_unassociated_alpha() {
    let doc_spec = spec(3, 2, [90, 170, 255, 16]);
    let original = Document::open(doc_spec.clone(), None).unwrap();
    let decoded = Document::open(doc_spec, Some(&original.png().unwrap())).unwrap();
    assert_eq!(decoded.rgba, original.rgba);
    assert_eq!(decoded.rgba.len(), 24);
    let mut doc = Document::open(spec(1, 1, [17, 29, 66, 0]), None).unwrap();
    add(&mut doc, [0, 0, 0, 0]);
    assert_eq!(doc.rgba, [17, 29, 66, 0]);
}

#[test]
fn rejects_oversize_before_allocating() {
    assert!(validate_dimensions(0, 20).is_err());
    assert!(validate_dimensions(8192, 8192).is_err());
    assert!(validate_dimensions(4096, 4096).is_ok());
}

#[test]
fn opacity_preview_reuses_scratch_and_keeps_history_checkpoint_and_export_unchanged() {
    let mut doc = Document::open(spec(2, 1, [0, 0, 0, 255]), None).unwrap();
    let id = add(&mut doc, [255, 255, 255, 255]);
    let view = doc.view();
    let saved = doc.checkpoint().unwrap();
    let png = doc.png().unwrap();
    let mut scratch = Vec::new();
    doc.preview_opacity(id, 128, &mut scratch).unwrap();
    assert_eq!(scratch, [128, 128, 128, 255].repeat(2));
    let buffer = scratch.as_ptr();
    doc.preview_opacity(id, 64, &mut scratch).unwrap();
    assert_eq!(scratch.as_ptr(), buffer);
    assert_eq!(scratch, [64, 64, 64, 255].repeat(2));
    assert_eq!(doc.view(), view);
    assert_eq!(doc.checkpoint().unwrap(), saved);
    assert_eq!(doc.png().unwrap(), png);
    doc.edit(SetLocked { id, locked: true }).unwrap();
    assert!(doc.preview_opacity(id, 32, &mut scratch).is_err());
}

#[test]
fn layer_order_opacity_and_each_blend_mode_match_reference_pixels() {
    let mut doc = Document::open(spec(1, 1, [60, 120, 210, 255]), None).unwrap();
    let id = add(&mut doc, [220, 150, 80, 255]);
    for (blend, expected) in [
        (BlendMode::Normal, [220, 150, 80, 255]),
        (BlendMode::Multiply, [52, 71, 66, 255]),
        (BlendMode::Screen, [228, 199, 224, 255]),
        (BlendMode::Overlay, [104, 141, 193, 255]),
    ] {
        doc.edit(SetBlend { id, blend }).unwrap();
        assert_eq!(doc.rgba, expected);
    }
    doc.edit(SetBlend {
        id,
        blend: BlendMode::Normal,
    })
    .unwrap();
    doc.edit(SetOpacity { id, opacity: 128 }).unwrap();
    assert_eq!(doc.rgba, [140, 135, 145, 255]);
    doc.edit(Move { id, index: 0 }).unwrap();
    assert_eq!(doc.rgba, [60, 120, 210, 255]);
    doc.edit(SetVisible {
        id: 1,
        visible: false,
    })
    .unwrap();
    assert_eq!(doc.rgba, [220, 150, 80, 128]);
    doc.edit(Undo).unwrap();
    assert_eq!(doc.rgba, [60, 120, 210, 255]);
    doc.edit(Redo).unwrap();
    assert_eq!(doc.rgba, [220, 150, 80, 128]);
}

#[test]
fn translucent_blending_keeps_both_uncovered_contributions() {
    let mut dst = [255, 0, 0, 128];
    composite(&mut dst, [0, 0, 255, 128], 255, BlendMode::Multiply);
    assert_eq!(dst, [85, 0, 85, 192]);
    let mut clear = [9, 8, 7, 0];
    composite(&mut clear, [63, 158, 245, 80], 255, BlendMode::Overlay);
    assert_eq!(clear, [63, 158, 245, 80]);
}

#[test]
fn raster_writes_are_locked_and_journal_one_transaction_across_tile_edges() {
    let mut doc = Document::open(spec(257, 257, [10, 11, 12, 0]), None).unwrap();
    let paint = [220, 0, 112, 128].repeat(4);
    doc.edit(SetLocked {
        id: 1,
        locked: true,
    })
    .unwrap();
    let before = doc.view();
    assert!(doc.replace_region(1, 255, 255, 2, 2, &paint).is_err());
    assert!(doc.edit(SetOpacity { id: 1, opacity: 20 }).is_err());
    assert!(doc.edit(Move { id: 1, index: 0 }).is_err());
    assert_eq!(doc.view(), before);
    doc.edit(Undo).unwrap();
    let unpainted = doc.rgba.clone();
    assert!(doc.replace_region(1, 255, 255, 2, 2, &paint).unwrap());
    assert_eq!(doc.layers[0].tiles.len(), 4);
    let painted = doc.rgba.clone();
    assert!(doc.view().layers[0].fill.is_none());
    assert!(!doc.replace_region(1, 255, 255, 2, 2, &paint).unwrap());
    doc.edit(Undo).unwrap();
    assert_eq!(doc.rgba, unpainted);
    assert!(doc.layers[0].tiles.is_empty());
    doc.edit(Redo).unwrap();
    assert_eq!(doc.rgba, painted);
    let bad = doc.replace_region(1, u32::MAX, 0, 32, 32, &paint);
    assert!(bad.is_err());
}

#[test]
fn history_eviction_branching_selection_and_monotonic_ids() {
    let mut doc = Document::open(spec(2, 2, [0; 4]), None).unwrap();
    let id = add(&mut doc, [250, 160, 90, 255]);
    doc.edit(Undo).unwrap();
    let newer = add(&mut doc, [42; 4]);
    assert!(newer > id);
    assert!(!doc.view().can_redo);
    assert_eq!(doc.view().revision, 3);
    doc.edit(Select { id: 1 }).unwrap();
    assert_eq!(doc.view().selected, 1);
    doc.journal.limit = std::mem::size_of::<Change>() * 2;
    for opacity in [200, 160, 120] {
        doc.edit(SetOpacity { id: newer, opacity }).unwrap();
    }
    assert_eq!(doc.journal.undo.len(), 2);
    doc.edit(Undo).unwrap();
    doc.edit(Undo).unwrap();
    assert!(!doc.edit(Undo).unwrap());
    assert_eq!(doc.layers[1].state.opacity, 200);
    assert_eq!(doc.selected, 1);
    doc.edit(SetVisible {
        id: newer,
        visible: false,
    })
    .unwrap();
    assert!(!doc.view().can_redo);
    assert!(!doc.edit(Redo).unwrap());
}

#[test]
fn checkpoint_shares_image_payload_roundtrips_tiles_and_rejects_interrupted_saves() {
    let original_spec = spec(5, 3, [3, 2, 1, 255]);
    let mut doc = Document::open(original_spec.clone(), None).unwrap();
    let image = encode_png(1, 1, &[37, 131, 254, 200]).unwrap();
    doc.add_image("Pixel".into(), &image).unwrap();
    let id = doc.selected;
    let center = ((5 + 2) * 4) as usize;
    assert_ne!(&doc.rgba[center..center + 4], &[3, 2, 1, 255]);
    assert_eq!(&doc.rgba[0..4], &[3, 2, 1, 255]);
    let first = doc.checkpoint_parts().unwrap();
    doc.edit(SetBlend {
        id,
        blend: BlendMode::Screen,
    })
    .unwrap();
    let second = doc.checkpoint_parts().unwrap();
    assert!(Rc::ptr_eq(&first[1], &second[1]));
    doc.replace_region(1, 0, 0, 1, 1, &[99, 4, 0, 0]).unwrap();
    doc.edit(SetLocked { id, locked: true }).unwrap();
    let saved = doc.checkpoint().unwrap();
    let mut loaded = Document::open(original_spec, None).unwrap();
    let old_pixels = loaded.rgba.clone();
    assert!(
        loaded
            .restore_checkpoint(&saved[..saved.len() - 1])
            .is_err()
    );
    assert_eq!(loaded.rgba, old_pixels);
    assert_eq!(loaded.view().revision, 0);
    loaded.restore_checkpoint(&saved).unwrap();
    let current = loaded.view();
    assert_eq!(current.layers, doc.view().layers);
    assert_eq!(current.revision, doc.view().revision);
    assert_eq!(current.selected, doc.selected);
    assert!(!current.can_undo && !current.can_redo);
    assert_eq!(loaded.rgba, doc.rgba);
    assert_eq!(loaded.checkpoint().unwrap(), saved);
    assert_eq!(
        decode(&loaded.layer_thumbnail_png(id, 2).unwrap())
            .unwrap()
            .dimensions(),
        (2, 1)
    );
    assert_eq!(
        decode(&loaded.thumbnail_png(10).unwrap())
            .unwrap()
            .dimensions(),
        (5, 3)
    );
}

#[test]
fn oversized_image_layer_fits_with_aspect_ratio_and_centers() {
    let mut doc = Document::open(spec(4, 4, [0; 4]), None).unwrap();
    let pixels = [255, 65, 23, 255].repeat(8 * 4);
    doc.add_image("Wide".into(), &encode_png(8, 4, &pixels).unwrap())
        .unwrap();
    for y in 0..4 {
        let row = &doc.rgba[(y * 16)..((y + 1) * 16)];
        assert_eq!(
            row,
            if y == 1 || y == 2 {
                [255, 65, 23, 255].repeat(4)
            } else {
                vec![0; 16]
            }
        );
    }
}

#[test]
fn downsampling_alpha_ignores_color_hidden_in_transparent_texels() {
    let mut doc = Document::open(spec(1, 1, [0; 4]), None).unwrap();
    let source = encode_png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 0]).unwrap();
    doc.add_image("Edge".into(), &source).unwrap();
    assert_eq!(doc.rgba, [255, 0, 0, 128]);
}

#[test]
fn checkpoint_references_original_photo_without_serializing_its_raster() {
    let source = encode_png(8, 8, &[55, 77, 88, 33].repeat(64)).unwrap();
    let original_spec = spec(8, 8, [0; 4]);
    let mut doc = Document::open(original_spec.clone(), Some(&source)).unwrap();
    let overlay = add(&mut doc, [30, 90, 220, 200]);
    doc.edit(SetVisible {
        id: overlay,
        visible: false,
    })
    .unwrap();
    let saved = doc.checkpoint().unwrap();
    assert!(saved.len() < 256);
    assert!(!saved.windows(8).any(|s| s == &source[..8]));
    let mut reopened = Document::open(original_spec, Some(&source)).unwrap();
    reopened.restore_checkpoint(&saved).unwrap();
    assert_eq!(doc.rgba, reopened.rgba);
}

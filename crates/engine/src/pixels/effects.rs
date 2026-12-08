use crate::Effects;

/// A sliding box kernel takes constant work per pixel at every supported radius.
/// Accumulate associated channels; save straight RGBA8 after each axis to match WebGL.
fn blur_axis(
    src: &[u8],
    dst: &mut [u8],
    width: usize,
    height: usize,
    radius: usize,
    vertical: bool,
) {
    let (lines, length, stride) = if vertical {
        (width, height, width)
    } else {
        (height, width, 1)
    };
    let count = (radius * 2 + 1) as i64;
    for line in 0..lines {
        let origin = if vertical { line } else { line * width };
        let sample = |p: usize| {
            let i = (origin + p * stride) * 4;
            let a = i64::from(src[i + 3]);
            [
                i64::from(src[i]) * a,
                i64::from(src[i + 1]) * a,
                i64::from(src[i + 2]) * a,
                a,
            ]
        };
        let mut sums = sample(0).map(|v| v * (radius + 1) as i64);
        for offset in 1..=radius.min(length - 1) {
            let v = sample(offset);
            for i in 0..4 {
                sums[i] += v[i]
            }
        }
        if radius >= length {
            let edge = sample(length - 1);
            for i in 0..4 {
                sums[i] += edge[i] * (radius + 1 - length) as i64;
            }
        }
        for p in 0..length {
            let i = (origin + p * stride) * 4;
            let a = sums[3];
            for c in 0..3 {
                dst[i + c] = if a == 0 {
                    0
                } else {
                    ((sums[c] + a / 2) / a) as u8
                };
            }
            dst[i + 3] = ((a + count / 2) / count) as u8;
            let old = sample(p.saturating_sub(radius));
            let new = sample((p + radius + 1).min(length - 1));
            for c in 0..4 {
                sums[c] += new[c] - old[c];
            }
        }
    }
}

pub(super) fn apply(pixels: &mut [u8], w: u32, h: u32, e: Effects) {
    apply_scaled(pixels, w, h, e, [e.blur as usize; 2]);
}

pub(super) fn apply_scaled(pixels: &mut [u8], w: u32, h: u32, e: Effects, radius: [usize; 2]) {
    if radius != [0, 0] {
        let mut tmp = vec![0; pixels.len()];
        blur_axis(pixels, &mut tmp, w as usize, h as usize, radius[0], false);
        blur_axis(&tmp, pixels, w as usize, h as usize, radius[1], true);
    }
    if e == (Effects {
        blur: e.blur,
        ..Effects::default()
    }) {
        return;
    }
    let gain = e.exposure.exp2() / 255.;
    let contrast = (2. * e.contrast).exp2();
    let saturation = if e.grayscale { 0. } else { 1. + e.saturation };
    let temperature = [e.temperature * 0.1, 0., -e.temperature * 0.1];
    for p in pixels.as_chunks_mut::<4>().0 {
        let c: [f32; 3] = std::array::from_fn(|i| {
            (f32::from(p[i]) * gain + temperature[i] - 0.5) * contrast + 0.5
        });
        let luma = c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
        for i in 0..3 {
            p[i] = ((luma + (c[i] - luma) * saturation) * 255.)
                .round()
                .clamp(0., 255.) as u8
        }
    }
}

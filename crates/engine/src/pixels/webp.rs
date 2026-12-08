use crate::ExportSettings;
use image::{ExtendedColorType, ImageEncoder, codecs::webp::WebPEncoder};
use std::borrow::Cow;

impl ExportSettings {
    /// Portable worker fallback when a browser cannot encode this canvas as WebP.
    /// VP8L preserves alpha exactly. RGB quantization controls the color error at
    /// lower qualities. At 100 all input channels are passed through unchanged.
    pub fn encode_webp_fallback(self, rgba: &[u8]) -> Result<Vec<u8>, String> {
        self.validate()?;
        if rgba.len() != (self.width * self.height * 4) as usize {
            return Err("Incomplete WebP raster.".into());
        }
        let step = 1. + 31. * ((100. - f64::from(self.quality)) / 99.).powi(2);
        let data = if self.quality == 100 {
            Cow::Borrowed(rgba)
        } else {
            let lut: [u8; 256] = std::array::from_fn(|c| {
                ((c as f64 / step).round() * step).round().clamp(0., 255.) as u8
            });
            let mut pixels = rgba.to_vec();
            for pixel in pixels.as_chunks_mut::<4>().0 {
                for c in &mut pixel[..3] {
                    *c = lut[usize::from(*c)];
                }
            }
            Cow::Owned(pixels)
        };
        let mut bytes = Vec::new();
        WebPEncoder::new_lossless(&mut bytes)
            .write_image(&data, self.width, self.height, ExtendedColorType::Rgba8)
            .map_err(|e| format!("Could not encode WebP: {e}"))?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExportFormat;

    #[test]
    fn worker_fallback_round_trips_exact_alpha_and_bounds_color_error() {
        let mut settings = ExportSettings {
            width: 256,
            height: 1,
            quality: 100,
            format: ExportFormat::Webp,
            matte: [0; 3],
        };
        let source: Vec<u8> = (0..=255u8).flat_map(|i| [i, 255 - i, i / 2, i]).collect();
        let encode = |s: ExportSettings| {
            let bytes = s.encode_webp_fallback(&source).unwrap();
            assert_eq!(&bytes[0..4], b"RIFF");
            assert_eq!(&bytes[8..12], b"WEBP");
            image::load_from_memory_with_format(&bytes, image::ImageFormat::WebP)
                .unwrap()
                .into_rgba8()
                .into_raw()
        };
        let ref_pixels = encode(settings);
        assert_eq!(&ref_pixels[4..], &source[4..]);
        settings.quality = 1;
        let low = encode(settings);
        assert_ne!(low, ref_pixels);
        for (input, output) in source.as_chunks::<4>().0.iter().zip(low.as_chunks::<4>().0) {
            assert_eq!(input[3], output[3]);
            if input[3] > 0 {
                assert!(
                    input[..3]
                        .iter()
                        .zip(output)
                        .all(|(x, y)| x.abs_diff(*y) <= 16)
                );
            }
        }
    }
}

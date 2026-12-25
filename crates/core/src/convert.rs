//! Konversi gambar statis (webp/png/jpg/gif frame pertama) ke stiker WA.

use crate::{wa, Error, Result};
use image::{imageops, DynamicImage, ImageFormat, RgbaImage};
use std::io::Cursor;

/// Skala muat ke dalam `size`x`size`, jaga rasio, taruh di tengah kanvas transparan.
pub(crate) fn fit_rgba(img: &RgbaImage, size: u32) -> RgbaImage {
    let (w, h) = (img.width().max(1), img.height().max(1));
    if w == size && h == size {
        return img.clone();
    }
    let scale = size as f32 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    let resized = imageops::resize(img, nw, nh, imageops::FilterType::Lanczos3);
    let mut canvas = RgbaImage::new(size, size);
    imageops::overlay(&mut canvas, &resized, ((size - nw) / 2) as i64, ((size - nh) / 2) as i64);
    canvas
}

fn fit_canvas(img: &DynamicImage, size: u32) -> RgbaImage {
    fit_rgba(&img.to_rgba8(), size)
}

/// Stiker statis WA: WebP 512x512 dengan alpha, <= 100 KB. Kualitas diturunkan sampai muat.
pub fn static_to_wa(input: &[u8]) -> Result<Vec<u8>> {
    let canvas = fit_canvas(&image::load_from_memory(input)?, wa::SIZE);
    let mut smallest = usize::MAX;
    for q in [90.0, 80.0, 70.0, 60.0, 50.0, 40.0, 30.0, 20.0] {
        let out = webp::Encoder::from_rgba(canvas.as_raw(), wa::SIZE, wa::SIZE).encode(q).to_vec();
        if out.len() <= wa::MAX_STATIC_BYTES {
            return Ok(out);
        }
        smallest = smallest.min(out.len());
    }
    Err(Error::TooLarge { limit: wa::MAX_STATIC_BYTES, got: smallest })
}

/// Ikon tray pack: PNG 96x96, <= 50 KB.
pub fn tray_png(input: &[u8]) -> Result<Vec<u8>> {
    tray_from_image(&image::load_from_memory(input)?)
}

pub fn tray_from_image(img: &DynamicImage) -> Result<Vec<u8>> {
    let canvas = fit_canvas(img, wa::TRAY_SIZE);
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(canvas).write_to(&mut out, ImageFormat::Png)?;
    let out = out.into_inner();
    if out.len() > wa::MAX_TRAY_BYTES {
        return Err(Error::TooLarge { limit: wa::MAX_TRAY_BYTES, got: out.len() });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_png(w: u32, h: u32) -> Vec<u8> {
        let img = RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x * 255 / w) as u8, (y * 255 / h) as u8, 128, 255]));
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(img).write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn static_is_512_webp_under_limit() {
        let out = static_to_wa(&sample_png(300, 200)).unwrap();
        assert!(out.len() <= wa::MAX_STATIC_BYTES);
        let img = image::load_from_memory_with_format(&out, ImageFormat::WebP).unwrap();
        assert_eq!((img.width(), img.height()), (512, 512));
        assert!(!wa::is_animated_webp(&out));
    }

    #[test]
    fn tray_is_96_png() {
        let out = tray_png(&sample_png(512, 512)).unwrap();
        let img = image::load_from_memory_with_format(&out, ImageFormat::Png).unwrap();
        assert_eq!((img.width(), img.height()), (96, 96));
    }

    #[test]
    fn garbage_input_errors() {
        assert!(static_to_wa(b"not an image").is_err());
    }
}

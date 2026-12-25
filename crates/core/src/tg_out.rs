//! Konversi ke format stiker Telegram (WA -> TG) dan ekstraktor `.wastickers`.
//! Statis: WebP sisi terpanjang tepat 512px, <= 512 KB.
//! Animasi: WebM VP9 (yuva420p), sisi terpanjang 512px, <= 3 detik, <= 30 fps, <= 256 KB.

use crate::{wa, Error, Result};
use image::{imageops, DynamicImage, RgbaImage};
use std::io::{Cursor, Read, Write};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

pub const TG_SIZE: u32 = 512;
pub const TG_MAX_STATIC_BYTES: usize = 512_000;
pub const TG_MAX_VIDEO_BYTES: usize = 256_000;
pub const TG_MAX_VIDEO_MS: i32 = 3_000;

const MAX_ARCHIVE_FILES: usize = 120;
const MAX_ENTRY_BYTES: u64 = 10 * 1024 * 1024;

/// Hasil ekstrak file `.wastickers`.
pub struct ExtractedWaPack {
    pub title: Option<String>,
    pub author: Option<String>,
    pub tray_png: Option<Vec<u8>>,
    pub stickers: Vec<(String, Vec<u8>)>,
}

/// Hasil konversi satu stiker untuk Telegram.
pub struct TgSticker {
    pub ext: &'static str,
    pub data: Vec<u8>,
}

/// Resize mempertahankan rasio agar sisi terpanjang tepat `TG_SIZE` (512px).
fn fit_tg_side(img: &RgbaImage) -> RgbaImage {
    let (w, h) = (img.width().max(1), img.height().max(1));
    if w.max(h) == TG_SIZE {
        return img.clone();
    }
    let (nw, nh) = if w >= h {
        (TG_SIZE, ((h as f32 * TG_SIZE as f32 / w as f32).round() as u32).max(1))
    } else {
        (((w as f32 * TG_SIZE as f32 / h as f32).round() as u32).max(1), TG_SIZE)
    };
    imageops::resize(img, nw, nh, imageops::FilterType::Lanczos3)
}

/// Gambar statis (WebP/PNG/JPG) -> stiker statis Telegram (WebP, sisi terpanjang 512px, <= 512 KB).
pub fn static_to_tg(input: &[u8]) -> Result<Vec<u8>> {
    let img = image::load_from_memory(input)?.to_rgba8();
    let resized = fit_tg_side(&img);
    let (w, h) = (resized.width(), resized.height());
    let mut smallest = usize::MAX;
    for q in [92.0, 82.0, 72.0, 60.0, 45.0, 30.0] {
        let out = webp::Encoder::from_rgba(resized.as_raw(), w, h).encode(q).to_vec();
        if out.len() <= TG_MAX_STATIC_BYTES {
            return Ok(out);
        }
        smallest = smallest.min(out.len());
    }
    Err(Error::TooLarge { limit: TG_MAX_STATIC_BYTES, got: smallest })
}

/// Ekstrak file `.wastickers` (zip) menjadi daftar stiker `.webp` terurut.
pub fn extract_wastickers(bytes: &[u8]) -> Result<ExtractedWaPack> {
    let mut zip = ZipArchive::new(Cursor::new(bytes))?;
    if zip.len() > MAX_ARCHIVE_FILES {
        return Err(Error::Pack(format!("terlalu banyak file di arsip ({})", zip.len())));
    }
    let mut title = None;
    let mut author = None;
    let mut tray_png = None;
    let mut stickers = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry.name().rsplit(['/', '\\']).next().unwrap_or("").to_string();
        let lower = raw_name.to_ascii_lowercase();
        let mut buf = Vec::new();
        entry.by_ref().take(MAX_ENTRY_BYTES + 1).read_to_end(&mut buf)?;
        if buf.len() as u64 > MAX_ENTRY_BYTES {
            return Err(Error::Pack(format!("entry '{raw_name}' melebihi batas 10 MB")));
        }
        if lower == "title.txt" {
            title = Some(String::from_utf8_lossy(&buf).trim().to_string());
        } else if lower == "author.txt" {
            author = Some(String::from_utf8_lossy(&buf).trim().to_string());
        } else if lower.ends_with(".png") && tray_png.is_none() {
            tray_png = Some(buf);
        } else if lower.ends_with(".webp") && lower != "tray.webp" {
            stickers.push((raw_name, buf));
        }
    }
    stickers.sort_by(|a, b| numeric_key(&a.0).cmp(&numeric_key(&b.0)).then(a.0.cmp(&b.0)));
    if stickers.is_empty() {
        return Err(Error::Pack("tidak ada file .webp stiker di dalam .wastickers".into()));
    }
    Ok(ExtractedWaPack { title, author, tray_png, stickers })
}

fn numeric_key(name: &str) -> u64 {
    name.split('.').next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(u64::MAX)
}

/// Konversi otomatis: jika input adalah animated WebP, hasilkan `.webm` (butuh fitur `animated` + `ffmpeg`);
/// jika statis, hasilkan `.webp` 512px.
pub fn to_tg_sticker(input: &[u8]) -> Result<TgSticker> {
    if wa::is_animated_webp(input) {
        #[cfg(feature = "animated")]
        {
            return Ok(TgSticker { ext: "webm", data: animated_webp_to_tg_webm(input)? });
        }
        #[cfg(not(feature = "animated"))]
        {
            return Err(Error::Animation("fitur animasi belum aktif".into()));
        }
    }
    Ok(TgSticker { ext: "webp", data: static_to_tg(input)? })
}

/// Animated WebP (WA) -> WebM VP9 dengan alpha untuk Telegram (<= 3 detik, <= 30 fps, <= 256 KB).
#[cfg(feature = "animated")]
pub fn animated_webp_to_tg_webm(input: &[u8]) -> Result<Vec<u8>> {
    use std::process::{Command, Stdio};

    let dec = webp_animation::Decoder::new(input).map_err(|e| Error::Animation(format!("decode animated webp: {e}")))?;
    let mut frames: Vec<(Vec<u8>, i32)> = Vec::new();
    let mut w = 0u32;
    let mut h = 0u32;
    for f in dec.into_iter() {
        let ts = f.timestamp();
        if !frames.is_empty() && ts > TG_MAX_VIDEO_MS {
            break;
        }
        let (fw, fh) = f.dimensions();
        let img = RgbaImage::from_raw(fw, fh, f.data().to_vec())
            .ok_or_else(|| Error::Animation("buffer frame animated webp rusak".into()))?;
        let fitted = fit_tg_side(&img);
        // VP9 yuva420p butuh dimensi genap; bulatkan ke genap (maks 512).
        let ew = (fitted.width() & !1).max(2);
        let eh = (fitted.height() & !1).max(2);
        let fitted = if ew != fitted.width() || eh != fitted.height() {
            imageops::resize(&fitted, ew, eh, imageops::FilterType::Lanczos3)
        } else {
            fitted
        };
        w = fitted.width();
        h = fitted.height();
        frames.push((fitted.into_raw(), ts));
        if frames.len() >= 90 {
            break;
        }
    }
    if frames.is_empty() {
        return Err(Error::Animation("animated webp tidak punya frame".into()));
    }
    let span_ms = if frames.len() >= 2 {
        (frames.last().unwrap().1 - frames[0].1).max(1) as f64
    } else {
        1000.0
    };
    let fps = (((frames.len() as f64) * 1000.0 / span_ms).clamp(5.0, 30.0)).round() as u32;

    let tmp_dir = std::env::temp_dir();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let out_path = tmp_dir.join(format!("stixk_tg_{}_{}.webm", std::process::id(), stamp));

    let mut smallest = usize::MAX;
    for &(crf, step) in &[(32, 1usize), (40, 1), (48, 1), (52, 2), (58, 2)] {
        let eff_fps = (fps / step as u32).max(5);
        let mut child = Command::new("ffmpeg")
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "rawvideo", "-pix_fmt", "rgba",
                "-s", &format!("{w}x{h}"),
                "-r", &eff_fps.to_string(),
                "-i", "pipe:0",
                "-t", "3",
                "-c:v", "libvpx-vp9",
                "-pix_fmt", "yuva420p",
                "-auto-alt-ref", "0",
                "-an",
                "-b:v", "0",
                "-crf", &crf.to_string(),
                "-deadline", "realtime",
                "-cpu-used", "6",
            ])
            .arg(&out_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Animation(format!("ffmpeg tidak tersedia untuk encode .webm Telegram: {e}")))?;

        if let Some(mut stdin) = child.stdin.take() {
            for (rgba, _) in frames.iter().step_by(step) {
                if stdin.write_all(rgba).is_err() {
                    break;
                }
            }
        }
        let status = child.wait_with_output()?;
        if !status.status.success() {
            let _ = std::fs::remove_file(&out_path);
            let msg = String::from_utf8_lossy(&status.stderr);
            return Err(Error::Animation(format!("ffmpeg encode webm gagal: {}", msg.trim())));
        }
        let data = std::fs::read(&out_path)?;
        let _ = std::fs::remove_file(&out_path);
        if data.len() <= TG_MAX_VIDEO_BYTES {
            return Ok(data);
        }
        smallest = smallest.min(data.len());
    }
    Err(Error::TooLarge { limit: TG_MAX_VIDEO_BYTES, got: smallest })
}

/// GIF animasi -> (animated WebP 512x512 <= 500 KB, tray PNG 96x96).
#[cfg(feature = "animated")]
pub fn gif_to_wa(input: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    use image::{codecs::gif::GifDecoder, AnimationDecoder};
    let dec = GifDecoder::new(Cursor::new(input))?;
    let raw_frames = dec.into_frames().collect_frames()?;
    if raw_frames.is_empty() {
        return Err(Error::Animation("gif tidak punya frame".into()));
    }
    let mut rgba = Vec::new();
    let mut total_ms = 0f64;
    for f in raw_frames {
        let (num, den) = f.delay().numer_denom_ms();
        let delay = if den == 0 { 100.0 } else { (num as f64 / den as f64).max(20.0) };
        if !rgba.is_empty() && total_ms >= 10_000.0 {
            break;
        }
        let fitted = crate::convert::fit_rgba(f.buffer(), wa::SIZE);
        rgba.push(fitted.into_raw());
        total_ms += delay;
        if rgba.len() >= 200 {
            break;
        }
    }
    let fps = ((rgba.len() as f64 * 1000.0) / total_ms.max(1.0)).clamp(1.0, 30.0);
    let first = RgbaImage::from_raw(wa::SIZE, wa::SIZE, rgba[0].clone())
        .ok_or_else(|| Error::Animation("frame pertama gif rusak".into()))?;
    let tray = crate::convert::tray_from_image(&DynamicImage::ImageRgba8(first))?;
    let frames = crate::animated::Frames { rgba, fps, size: wa::SIZE };
    Ok((crate::animated::frames_to_wa_webp(&frames)?, tray))
}

/// Kemas stiker Telegram ke dalam satu file `.zip` beserta panduan singkat upload ke @Stickers.
pub fn pack_tg_zip(pack_name: &str, stickers: &[TgSticker]) -> Result<Vec<u8>> {
    if stickers.is_empty() {
        return Err(Error::Pack("tidak ada stiker untuk dikemas".into()));
    }
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let guide = format!(
        "STIXK - Paket Stiker untuk Telegram ({pack_name})\r\n\
         Jumlah: {} stiker\r\n\r\n\
         Cara tambah ke Telegram:\r\n\
         1. Buka bot resmi @Stickers di Telegram.\r\n\
         2. Kirim /newpack (untuk .webp statis) atau /newvideo (untuk .webm animasi).\r\n\
         3. Upload file satu per satu sebagai File (bukan gambar terkompresi), lalu /publish.\r\n",
        stickers.len()
    );
    zip.start_file("cara-upload-telegram.txt", opts)?;
    zip.write_all(guide.as_bytes())?;
    for (i, s) in stickers.iter().enumerate() {
        zip.start_file(format!("{:02}.{}", i + 1, s.ext), opts)?;
        zip.write_all(&s.data)?;
    }
    Ok(zip.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::Pack;
    use image::ImageFormat;

    fn sample_png(w: u32, h: u32) -> Vec<u8> {
        let img = RgbaImage::from_fn(w, h, |x, y| image::Rgba([(x * 255 / w) as u8, (y * 255 / h) as u8, 200, 255]));
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(img).write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn static_to_tg_scales_long_side_to_512() {
        let out = static_to_tg(&sample_png(400, 200)).unwrap();
        assert!(out.len() <= TG_MAX_STATIC_BYTES);
        let img = image::load_from_memory_with_format(&out, ImageFormat::WebP).unwrap();
        assert_eq!((img.width(), img.height()), (512, 256));
    }

    #[test]
    fn roundtrip_extract_wastickers_and_pack_tg_zip() {
        let s = crate::convert::static_to_wa(&sample_png(300, 300)).unwrap();
        let tray = crate::convert::tray_png(&sample_png(300, 300)).unwrap();
        let wa_bytes = Pack {
            title: "Demo".into(),
            author: "Tester".into(),
            tray_png: tray,
            stickers: vec![s.clone(), s.clone(), s],
        }
        .to_wastickers()
        .unwrap();

        let extracted = extract_wastickers(&wa_bytes).unwrap();
        assert_eq!(extracted.title.as_deref(), Some("Demo"));
        assert_eq!(extracted.stickers.len(), 3);

        let converted: Vec<_> = extracted.stickers.iter().map(|(_, b)| to_tg_sticker(b).unwrap()).collect();
        assert!(converted.iter().all(|c| c.ext == "webp"));
        let zip_bytes = pack_tg_zip("Demo", &converted).unwrap();
        let z = ZipArchive::new(Cursor::new(zip_bytes)).unwrap();
        assert_eq!(z.len(), 4);
    }

    #[cfg(feature = "animated")]
    #[test]
    fn animated_webp_to_tg_webm_roundtrip() {
        let webm_in = include_bytes!("../tests/data/alpha.webm");
        let (wa_webp, _) = crate::video::webm_to_wa(webm_in).unwrap();
        let tg = to_tg_sticker(&wa_webp).unwrap();
        assert_eq!(tg.ext, "webm");
        assert!(tg.data.len() <= TG_MAX_VIDEO_BYTES);
        // Pastikan hasil webm bisa didekode kembali oleh decoder VP9 kita sendiri.
        let frames = crate::video::webm_to_frames(&tg.data).unwrap();
        assert!(!frames.rgba.is_empty());
    }
}

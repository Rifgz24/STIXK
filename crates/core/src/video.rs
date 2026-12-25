//! Stiker video Telegram: `.webm` (VP9, dengan atau tanpa alpha via BlockAdditional) -> animated WebP WA.
//! Pure Rust: demuxer EBML/WebM minimal + `vp9dec`.

use crate::{animated, convert, wa, Error, Result};
use image::{DynamicImage, RgbaImage};
use vp9dec::{Decoder, Frame, PlaneData};

const MAX_FRAMES: usize = 300;
const MAX_DURATION_MS: i64 = 10_000;

fn vid_err(m: impl ToString) -> Error {
    Error::Animation(format!("webm: {}", m.to_string()))
}

struct Packet<'a> {
    ts_ms: i64,
    data: &'a [u8],
    alpha: Option<&'a [u8]>,
}

// --- EBML / WebM demuxer minimal ---

fn read_vint(buf: &[u8], keep_marker: bool) -> Result<(u64, usize, bool)> {
    let first = *buf.first().ok_or_else(|| vid_err("eof saat baca vint"))?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || buf.len() < len {
        return Err(vid_err("vint rusak"));
    }
    let mask = if keep_marker { 0xFF } else { 0xFFu8.checked_shr(len as u32).unwrap_or(0) };
    let mut val = (first & mask) as u64;
    for &b in &buf[1..len] {
        val = (val << 8) | b as u64;
    }
    let unknown = !keep_marker && val == (1u64 << (7 * len)) - 1;
    Ok((val, len, unknown))
}

fn read_uint(buf: &[u8]) -> u64 {
    buf.iter().fold(0u64, |acc, &b| (acc << 8) | b as u64)
}

struct Elem<'a> {
    id: u64,
    data: &'a [u8],
    next: usize,
}

fn next_elem(buf: &[u8]) -> Result<Option<Elem<'_>>> {
    if buf.is_empty() {
        return Ok(None);
    }
    let (id, id_len, _) = read_vint(buf, true)?;
    let (size, sz_len, unknown) = read_vint(&buf[id_len..], false)?;
    let start = id_len + sz_len;
    let end = if unknown {
        buf.len()
    } else {
        let end = start.checked_add(size as usize).ok_or_else(|| vid_err("ukuran elemen overflow"))?;
        if end > buf.len() {
            return Err(vid_err("elemen terpotong"));
        }
        end
    };
    Ok(Some(Elem { id, data: &buf[start..end], next: end }))
}

fn parse_block<'a>(block: &'a [u8]) -> Result<(u64, i16, &'a [u8])> {
    let (track, n, _) = read_vint(block, false)?;
    if block.len() < n + 3 {
        return Err(vid_err("block terlalu pendek"));
    }
    let rel_ts = i16::from_be_bytes([block[n], block[n + 1]]);
    let flags = block[n + 2];
    if (flags & 0x06) != 0 {
        return Err(vid_err("lacing pada video track tidak didukung"));
    }
    Ok((track, rel_ts, &block[n + 3..]))
}

fn parse_block_additions<'a>(mut buf: &'a [u8]) -> Result<Option<&'a [u8]>> {
    while let Some(e) = next_elem(buf)? {
        buf = &buf[e.next..];
        if e.id == 0xA6 {
            // BlockMore
            let mut sub = e.data;
            let mut add_id = 1u64;
            let mut additional = None;
            while let Some(m) = next_elem(sub)? {
                sub = &sub[m.next..];
                match m.id {
                    0xEE => add_id = read_uint(m.data),
                    0xA5 => additional = Some(m.data),
                    _ => {}
                }
            }
            if add_id == 1 && additional.is_some() {
                return Ok(additional);
            }
        }
    }
    Ok(None)
}

fn demux_vp9(mut webm: &[u8]) -> Result<Vec<Packet<'_>>> {
    let mut seg = None;
    while let Some(e) = next_elem(webm)? {
        webm = &webm[e.next..];
        if e.id == 0x18538067 {
            seg = Some(e.data);
            break;
        }
    }
    let mut cur = seg.ok_or_else(|| vid_err("Segment WebM tidak ditemukan"))?;
    let mut ts_scale: u64 = 1_000_000;
    let mut video_track: Option<u64> = None;
    let mut packets = Vec::new();

    while let Some(e) = next_elem(cur)? {
        cur = &cur[e.next..];
        match e.id {
            0x1549A966 => {
                // Info
                let mut sub = e.data;
                while let Some(i) = next_elem(sub)? {
                    sub = &sub[i.next..];
                    if i.id == 0x2AD7B1 {
                        ts_scale = read_uint(i.data).max(1);
                    }
                }
            }
            0x1654AE6B => {
                // Tracks
                let mut sub = e.data;
                while let Some(t) = next_elem(sub)? {
                    sub = &sub[t.next..];
                    if t.id != 0xAE {
                        continue;
                    }
                    let (mut num, mut ttype, mut codec) = (None, 0u64, "");
                    let mut ent = t.data;
                    while let Some(f) = next_elem(ent)? {
                        ent = &ent[f.next..];
                        match f.id {
                            0xD7 => num = Some(read_uint(f.data)),
                            0x83 => ttype = read_uint(f.data),
                            0x86 => codec = std::str::from_utf8(f.data).unwrap_or(""),
                            _ => {}
                        }
                    }
                    if ttype == 1 && video_track.is_none() {
                        if codec != "V_VP9" {
                            return Err(vid_err(format!("codec video '{codec}' tidak didukung (hanya V_VP9)")));
                        }
                        video_track = num;
                    }
                }
            }
            0x1F43B675 => {
                // Cluster
                let Some(vtrack) = video_track else { continue };
                let mut sub = e.data;
                let mut cluster_ts: i64 = 0;
                while let Some(c) = next_elem(sub)? {
                    sub = &sub[c.next..];
                    match c.id {
                        0xE7 => cluster_ts = read_uint(c.data) as i64,
                        0xA3 => {
                            let (track, rel, data) = parse_block(c.data)?;
                            if track == vtrack {
                                let ts_ms = (cluster_ts + rel as i64) * ts_scale as i64 / 1_000_000;
                                packets.push(Packet { ts_ms, data, alpha: None });
                            }
                        }
                        0xA0 => {
                            let mut bg = c.data;
                            let mut blk = None;
                            let mut alpha = None;
                            while let Some(b) = next_elem(bg)? {
                                bg = &bg[b.next..];
                                match b.id {
                                    0xA1 => blk = Some(parse_block(b.data)?),
                                    0x75A1 => alpha = parse_block_additions(b.data)?,
                                    _ => {}
                                }
                            }
                            if let Some((track, rel, data)) = blk {
                                if track == vtrack {
                                    let ts_ms = (cluster_ts + rel as i64) * ts_scale as i64 / 1_000_000;
                                    packets.push(Packet { ts_ms, data, alpha });
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    if video_track.is_none() {
        return Err(vid_err("track video tidak ditemukan"));
    }
    Ok(packets)
}

// --- Konversi YUV (+ alpha) ke RGBA ---

fn plane_u8(p: &PlaneData, bit_depth: u8) -> Vec<u8> {
    match p {
        PlaneData::U8(v) => v.clone(),
        PlaneData::U16(v) => {
            let shift = bit_depth.saturating_sub(8);
            v.iter().map(|&x| (x >> shift).min(255) as u8).collect()
        }
    }
}

fn frame_to_rgba(color: &Frame, alpha: Option<&Frame>) -> RgbaImage {
    let (w, h) = (color.width as usize, color.height as usize);
    let y_p = plane_u8(&color.y, color.bit_depth);
    let u_p = plane_u8(&color.u, color.bit_depth);
    let v_p = plane_u8(&color.v, color.bit_depth);
    let cw = (w + color.subsampling_x as usize) >> color.subsampling_x as usize;

    let a_p = alpha.filter(|a| a.width == color.width && a.height == color.height).map(|a| plane_u8(&a.y, a.bit_depth));

    let mut out = vec![0u8; w * h * 4];
    for row in 0..h {
        let crow = row >> color.subsampling_y as usize;
        for col in 0..w {
            let yi = row * w + col;
            let ci = crow * cw + (col >> color.subsampling_x as usize);
            // BT.601 limited range (standar VP9/WebM)
            let y = y_p[yi] as f32 - 16.0;
            let u = u_p[ci] as f32 - 128.0;
            let v = v_p[ci] as f32 - 128.0;
            let r = (1.164383 * y + 1.596027 * v).round().clamp(0.0, 255.0) as u8;
            let g = (1.164383 * y - 0.391762 * u - 0.812968 * v).round().clamp(0.0, 255.0) as u8;
            let b = (1.164383 * y + 2.017232 * u).round().clamp(0.0, 255.0) as u8;
            let a = a_p.as_ref().map_or(255, |ap| ap[yi]);
            let o = yi * 4;
            out[o..o + 4].copy_from_slice(&[r, g, b, a]);
        }
    }
    RgbaImage::from_raw(color.width, color.height, out).expect("ukuran buffer RGBA cocok")
}

/// Decode `.webm` (VP9) jadi frame RGBA 512x512 untuk WhatsApp.
pub fn webm_to_frames(webm: &[u8]) -> Result<animated::Frames> {
    let packets = demux_vp9(webm)?;
    if packets.is_empty() {
        return Err(vid_err("tidak ada frame video"));
    }
    let first_ts = packets[0].ts_ms;
    let mut color_dec = Decoder::new();
    let mut alpha_dec = Decoder::new();
    let mut rgba = Vec::new();
    let mut kept_ts = Vec::new();

    for pkt in &packets {
        if pkt.ts_ms - first_ts >= MAX_DURATION_MS || rgba.len() >= MAX_FRAMES {
            break;
        }
        let cframes = color_dec.decode_frame(pkt.data).map_err(|e| vid_err(format!("decode vp9: {e}")))?;
        let aframes = match pkt.alpha {
            Some(a) => alpha_dec.decode_frame(a).map_err(|e| vid_err(format!("decode alpha: {e}")))?,
            None => Vec::new(),
        };
        let mut a_iter = aframes.into_iter().filter_map(|df| df.frame);
        for df in cframes {
            let Some(cframe) = df.frame else { continue };
            let aframe = a_iter.next();
            let img = frame_to_rgba(&cframe, aframe.as_ref());
            rgba.push(convert::fit_rgba(&img, wa::SIZE).into_raw());
            kept_ts.push(pkt.ts_ms - first_ts);
            if rgba.len() >= MAX_FRAMES {
                break;
            }
        }
    }
    if rgba.is_empty() {
        return Err(vid_err("tidak ada frame tampil"));
    }
    let fps = if kept_ts.len() >= 2 {
        let span = (*kept_ts.last().unwrap() - kept_ts[0]).max(1) as f64;
        (((kept_ts.len() - 1) as f64 * 1000.0) / span).clamp(1.0, 30.0)
    } else {
        15.0
    };
    Ok(animated::Frames { rgba, fps, size: wa::SIZE })
}

/// Konversi `.webm` (VP9) ke (animated WebP, tray PNG dari frame pertama).
pub fn webm_to_wa(webm: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let frames = webm_to_frames(webm)?;
    let first = RgbaImage::from_raw(frames.size, frames.size, frames.rgba[0].clone()).ok_or_else(|| vid_err("frame pertama rusak"))?;
    let tray = convert::tray_from_image(&DynamicImage::ImageRgba8(first))?;
    Ok((animated::frames_to_wa_webp(&frames)?, tray))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_vp9_with_alpha_and_converts_to_wa() {
        let webm = include_bytes!("../tests/data/alpha.webm");
        let frames = webm_to_frames(webm).unwrap();
        assert_eq!(frames.rgba.len(), 10);
        assert!((frames.fps - 10.0).abs() < 1.0, "fps={}", frames.fps);

        // Pojok kiri atas harus transparan (di luar lingkaran alpha), tengah harus opaque.
        let alpha_at = |f: &[u8], x: usize, y: usize| f[(y * 512 + x) * 4 + 3];
        assert_eq!(alpha_at(&frames.rgba[0], 10, 10), 0);
        assert_eq!(alpha_at(&frames.rgba[0], 256, 256), 255);
        assert_eq!(alpha_at(&frames.rgba[9], 256, 256), 255);

        let (webp, tray) = webm_to_wa(webm).unwrap();
        assert!(webp.len() <= wa::MAX_ANIMATED_BYTES);
        assert!(wa::is_animated_webp(&webp));
        assert!(tray.starts_with(b"\x89PNG"));
    }

    #[test]
    fn rejects_garbage() {
        assert!(webm_to_frames(b"not a webm").is_err());
    }
}

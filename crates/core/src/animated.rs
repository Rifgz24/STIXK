//! Stiker animasi: `.tgs` (Lottie gzip) -> frame RGBA -> animated WebP untuk WhatsApp.
//! Lottie dirender CPU murni lewat velato + vello_cpu, tanpa FFmpeg/rlottie.

use crate::{wa, Error, Result};
use std::io::Read;
use velato::{Composition, RenderSink, Renderer};
use vello_cpu::{kurbo::BezPath, Pixmap, RenderContext, Resources};
use webp_animation::{Encoder, EncoderOptions, EncodingConfig};

const MAX_TGS_BYTES: u64 = 2 * 1024 * 1024;
const MAX_FPS: f64 = 30.0;
const MAX_SECONDS: f64 = 10.0;

/// Urutan percobaan kompres: (kelipatan skip frame, kualitas). Berhenti di yang pertama muat.
const ATTEMPTS: &[(usize, f32)] = &[
    (1, 80.0), (1, 65.0), (1, 50.0), (2, 65.0), (2, 50.0), (2, 35.0), (3, 50.0), (3, 35.0), (3, 20.0), (4, 25.0), (4, 10.0),
];

/// Frame RGBA lurus (non-premultiplied) berukuran `size`x`size`, tersampel pada `fps`.
pub struct Frames {
    pub rgba: Vec<Vec<u8>>,
    pub fps: f64,
    pub size: u32,
}

fn anim_err(m: impl ToString) -> Error {
    Error::Animation(m.to_string())
}

struct Sink {
    ctx: RenderContext,
}

fn to_path(shape: &impl kurbo::Shape) -> BezPath {
    // Lottie dan vello_cpu memakai versi kurbo yang sama (satu crate), jadi tipe path identik.
    shape.to_path(0.1)
}

impl RenderSink for Sink {
    fn push_layer(&mut self, blend: impl Into<peniko::BlendMode>, alpha: f32, transform: kurbo::Affine, shape: &impl kurbo::Shape) {
        self.ctx.set_transform(transform);
        self.ctx.push_layer(Some(&to_path(shape)), Some(blend.into()), Some(alpha), None, None);
    }

    fn push_clip_layer(&mut self, transform: kurbo::Affine, shape: &impl kurbo::Shape) {
        self.ctx.set_transform(transform);
        self.ctx.push_clip_layer(&to_path(shape));
    }

    fn pop_layer(&mut self) {
        self.ctx.pop_layer();
    }

    fn draw(&mut self, stroke: Option<&kurbo::Stroke>, transform: kurbo::Affine, brush: &peniko::Brush, shape: &impl kurbo::Shape) {
        self.ctx.set_transform(transform);
        match brush {
            peniko::Brush::Solid(c) => self.ctx.set_paint(*c),
            peniko::Brush::Gradient(g) => self.ctx.set_paint(g.clone()),
            peniko::Brush::Image(_) => return,
        }
        let path = to_path(shape);
        match stroke {
            Some(s) => {
                self.ctx.set_stroke(s.clone());
                self.ctx.stroke_path(&path);
            }
            None => {
                self.ctx.set_fill_rule(peniko::Fill::NonZero);
                self.ctx.fill_path(&path);
            }
        }
    }

    fn draw_image(&mut self, _: &velato::model::ImageAsset, _: kurbo::Affine, _: f64) {}
}

fn unpremultiply(px: &[vello_cpu::color::PremulRgba8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(px.len() * 4);
    for p in px {
        let a = p.a as u32;
        let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a / 2) / a).min(255) as u8 };
        out.extend_from_slice(&[un(p.r), un(p.g), un(p.b), p.a]);
    }
    out
}

/// Exporter Telegram membuang properti transform yang bernilai default (`p`, `a`, `s`, `r`, `o`),
/// padahal parser velato mewajibkannya. Isi kembali dengan default spesifikasi Lottie.
fn fill_transform_defaults(v: &mut serde_json::Value) {
    use serde_json::{json, Value};
    match v {
        Value::Object(map) => {
            let is_shape_tr = map.get("ty").and_then(Value::as_str) == Some("tr");
            let fill = |t: &mut serde_json::Map<String, Value>| {
                for (key, default) in [
                    ("o", json!({"a": 0, "k": 100})),
                    ("r", json!({"a": 0, "k": 0})),
                    ("p", json!({"a": 0, "k": [0, 0, 0]})),
                    ("a", json!({"a": 0, "k": [0, 0, 0]})),
                    ("s", json!({"a": 0, "k": [100, 100, 100]})),
                ] {
                    t.entry(key).or_insert(default);
                }
            };
            if is_shape_tr {
                fill(map);
            }
            if let Some(Value::Object(ks)) = map.get_mut("ks") {
                fill(ks);
            }
            map.values_mut().for_each(fill_transform_defaults);
        }
        Value::Array(items) => items.iter_mut().for_each(fill_transform_defaults),
        _ => {}
    }
}

/// Render `.tgs` jadi frame RGBA 512x512 pada fps <= 30 dan durasi <= 10 detik.
pub fn tgs_to_frames(tgs: &[u8]) -> Result<Frames> {
    let mut json = Vec::new();
    flate2::read::GzDecoder::new(tgs).take(MAX_TGS_BYTES).read_to_end(&mut json).map_err(|e| anim_err(format!("gunzip: {e}")))?;
    let mut value: serde_json::Value = serde_json::from_slice(&json).map_err(|e| anim_err(format!("json: {e}")))?;
    fill_transform_defaults(&mut value);
    let comp = Composition::from_json(value).map_err(|e| anim_err(format!("lottie: {e}")))?;
    if comp.width == 0 || comp.height == 0 || comp.frame_rate <= 0.0 {
        return Err(anim_err("lottie: dimensi atau frame rate tidak valid"));
    }

    let src_frames = comp.frames.end - comp.frames.start;
    let seconds = (src_frames / comp.frame_rate).min(MAX_SECONDS);
    let fps = comp.frame_rate.min(MAX_FPS);
    let count = ((seconds * fps).floor() as usize).max(1);

    let size = wa::SIZE;
    let scale = size as f64 / comp.width.max(comp.height) as f64;
    let offset = kurbo::Vec2::new((size as f64 - comp.width as f64 * scale) / 2.0, (size as f64 - comp.height as f64 * scale) / 2.0);
    let transform = kurbo::Affine::translate(offset) * kurbo::Affine::scale(scale);

    let mut sink = Sink { ctx: RenderContext::new(size as u16, size as u16) };
    let mut resources = Resources::new();
    let mut renderer = Renderer::new();
    let mut rgba = Vec::with_capacity(count);
    for i in 0..count {
        let frame = comp.frames.start + i as f64 / fps * comp.frame_rate;
        sink.ctx.reset();
        renderer.try_append(&comp, frame, transform, 1.0, &mut sink).map_err(|e| anim_err(format!("render frame {i}: {e:?}")))?;
        let mut pixmap = Pixmap::new(size as u16, size as u16);
        sink.ctx.flush();
        sink.ctx.render(&mut pixmap, &mut resources);
        rgba.push(unpremultiply(pixmap.data()));
    }
    Ok(Frames { rgba, fps, size })
}

fn encode(frames: &Frames, skip: usize, quality: f32) -> Result<Vec<u8>> {
    let opts = EncoderOptions { encoding_config: Some(EncodingConfig::new_lossy(quality)), ..Default::default() };
    let mut enc = Encoder::new_with_options((frames.size, frames.size), opts).map_err(anim_err)?;
    let step_ms = 1000.0 * skip as f64 / frames.fps;
    let used: Vec<_> = frames.rgba.iter().step_by(skip).collect();
    for (i, f) in used.iter().enumerate() {
        enc.add_frame(f, (i as f64 * step_ms).round() as i32).map_err(anim_err)?;
    }
    let end = (used.len() as f64 * step_ms).round() as i32;
    Ok(enc.finalize(end).map_err(anim_err)?.to_vec())
}

/// Encode frame jadi animated WebP <= 500 KB (turunkan fps dan kualitas bertahap).
pub fn frames_to_wa_webp(frames: &Frames) -> Result<Vec<u8>> {
    if frames.rgba.is_empty() {
        return Err(anim_err("tidak ada frame"));
    }
    let mut smallest = usize::MAX;
    for &(skip, quality) in ATTEMPTS {
        let out = encode(frames, skip, quality)?;
        if out.len() <= wa::MAX_ANIMATED_BYTES {
            return Ok(out);
        }
        smallest = smallest.min(out.len());
    }
    Err(Error::TooLarge { limit: wa::MAX_ANIMATED_BYTES, got: smallest })
}

/// Konversi `.tgs` ke (animated WebP, tray PNG dari frame pertama).
pub fn tgs_to_wa(tgs: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let frames = tgs_to_frames(tgs)?;
    let first = image::RgbaImage::from_raw(frames.size, frames.size, frames.rgba[0].clone()).ok_or_else(|| anim_err("frame pertama rusak"))?;
    let tray = crate::convert::tray_from_image(&image::DynamicImage::ImageRgba8(first))?;
    Ok((frames_to_wa_webp(&frames)?, tray))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Lottie minimal: kotak merah bergerak, 30 fps, 30 frame, 100x100.
    const LOTTIE: &str = r#"{"v":"5.5.2","fr":30,"ip":0,"op":30,"w":100,"h":100,"nm":"t","ddd":0,"assets":[],"layers":[
      {"ddd":0,"ind":1,"ty":4,"nm":"box","sr":1,"ks":{"o":{"a":0,"k":100},"r":{"a":0,"k":0},
        "p":{"a":1,"k":[{"t":0,"s":[20,50,0],"e":[80,50,0]},{"t":30,"s":[80,50,0]}]},
        "a":{"a":0,"k":[0,0,0]},"s":{"a":0,"k":[100,100,100]}},"ao":0,
        "shapes":[{"ty":"gr","it":[{"ty":"rc","d":1,"s":{"a":0,"k":[30,30]},"p":{"a":0,"k":[0,0]},"r":{"a":0,"k":0}},
          {"ty":"fl","c":{"a":0,"k":[1,0,0,1]},"o":{"a":0,"k":100},"r":1},
          {"ty":"tr","p":{"a":0,"k":[0,0]},"a":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}]}],
        "ip":0,"op":30,"st":0,"bm":0}]}"#;

    pub fn sample_tgs() -> Vec<u8> {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(LOTTIE.as_bytes()).unwrap();
        gz.finish().unwrap()
    }

    #[test]
    fn tgs_renders_moving_red_box() {
        let f = tgs_to_frames(&sample_tgs()).unwrap();
        assert_eq!(f.rgba.len(), 30);
        let px = |frame: &Vec<u8>, x: usize, y: usize| {
            let i = (y * 512 + x) * 4;
            [frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]
        };
        // kotak mulai di kiri (x=20% -> ~102px) dan berakhir di kanan (~410px)
        assert_eq!(px(&f.rgba[0], 102, 256), [255, 0, 0, 255]);
        assert_eq!(px(&f.rgba[0], 410, 256)[3], 0);
        assert_eq!(px(&f.rgba[29], 410, 256)[0], 255);
        assert_eq!(px(&f.rgba[0], 5, 5)[3], 0);
    }

    #[test]
    fn tgs_to_animated_webp_fits_wa() {
        let (out, tray) = tgs_to_wa(&sample_tgs()).unwrap();
        assert!(out.len() <= wa::MAX_ANIMATED_BYTES);
        assert!(wa::is_animated_webp(&out));
        assert!(tray.starts_with(b"\x89PNG"));
    }

    #[test]
    fn tgs_with_omitted_default_transforms_parses() {
        // Seperti ekspor Telegram: layer tanpa `ks.p`, shape `tr` tanpa `o`/`r`.
        let lottie = LOTTIE.replace(r#""p":{"a":1,"k":[{"t":0,"s":[20,50,0],"e":[80,50,0]},{"t":30,"s":[80,50,0]}]},"#, "").replace(r#","r":{"a":0,"k":0},"o":{"a":0,"k":100}}]}]"#, "}]}]");
        assert_ne!(lottie, LOTTIE);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(lottie.as_bytes()).unwrap();
        let f = tgs_to_frames(&gz.finish().unwrap()).unwrap();
        assert_eq!(f.rgba.len(), 30);
    }

    #[test]
    fn rejects_non_gzip() {
        assert!(tgs_to_frames(b"nope").is_err());
    }
}

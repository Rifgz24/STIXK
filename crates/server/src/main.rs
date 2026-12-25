//! Server HTTP STIXK (Axum): proxy aman Telegram Bot API + konverter TG <-> WA + static file web.

use axum::{
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::{header, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use std::{
    collections::{hash_map::RandomState, HashMap},
    hash::{BuildHasher, Hasher},
    io::{Cursor, Write},
    net::SocketAddr,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use stixk_core::{
    animated, convert, link,
    pack::Pack,
    telegram::{Client, Kind, StickerSet},
    tg_out, video, wa,
};
use tower_http::{
    cors::{Any, CorsLayer},
    services::{ServeDir, ServeFile},
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

const CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_CACHED_FILES: usize = 400;
const MAX_CACHED_PACKS: usize = 60;
const MAX_UPLOAD_BYTES: usize = 60 * 1024 * 1024;
const MAX_UPLOAD_FILES: usize = 60;

static ID_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_sync_id(prefix: &str) -> String {
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    let mut h = RandomState::new().build_hasher();
    h.write_u64(seq);
    h.write_u64(nanos);
    format!("{prefix}_{:012x}{:04x}", h.finish() & 0xffff_ffff_ffff, seq & 0xffff)
}

struct StoredWebPack {
    filename: String,
    mime: &'static str,
    bytes: Arc<Vec<u8>>,
}

struct CacheEntry<T> {
    at: Instant,
    val: T,
}

#[derive(Default)]
struct Cache {
    sets: HashMap<String, CacheEntry<Arc<StickerSet>>>,
    files: HashMap<String, CacheEntry<Arc<Vec<u8>>>>,
    packs: HashMap<String, CacheEntry<StoredWebPack>>,
}

struct AppState {
    tg: Option<Arc<Client>>,
    cache: Mutex<Cache>,
}

impl AppState {
    fn tg_client(&self) -> Result<Arc<Client>, ApiErr> {
        self.tg.clone().ok_or_else(|| {
            ApiErr::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "TG_BOT_TOKEN belum diset di server (.env). Fitur ambil pack Telegram belum aktif.",
            )
        })
    }

    fn get_set(&self, name: &str) -> Result<Arc<StickerSet>, ApiErr> {
        {
            let mut c = self.cache.lock().unwrap();
            if let Some(e) = c.sets.get(name) {
                if e.at.elapsed() < CACHE_TTL {
                    return Ok(e.val.clone());
                }
            }
            c.sets.retain(|_, v| v.at.elapsed() < CACHE_TTL);
        }
        let client = self.tg_client()?;
        let set = Arc::new(client.get_sticker_set(name).map_err(ApiErr::from_core)?);
        self.cache
            .lock()
            .unwrap()
            .sets
            .insert(name.to_string(), CacheEntry { at: Instant::now(), val: set.clone() });
        Ok(set)
    }

    fn download_file(&self, file_id: &str) -> Result<Arc<Vec<u8>>, ApiErr> {
        if !valid_file_id(file_id) {
            return Err(ApiErr::bad("file_id Telegram tidak valid"));
        }
        {
            let mut c = self.cache.lock().unwrap();
            if let Some(e) = c.files.get(file_id) {
                if e.at.elapsed() < CACHE_TTL {
                    return Ok(e.val.clone());
                }
            }
            if c.files.len() >= MAX_CACHED_FILES {
                c.files.retain(|_, v| v.at.elapsed() < CACHE_TTL);
                if c.files.len() >= MAX_CACHED_FILES {
                    c.files.clear();
                }
            }
        }
        let client = self.tg_client()?;
        let bytes = Arc::new(client.download(file_id).map_err(ApiErr::from_core)?);
        self.cache
            .lock()
            .unwrap()
            .files
            .insert(file_id.to_string(), CacheEntry { at: Instant::now(), val: bytes.clone() });
        Ok(bytes)
    }

    fn put_pack(&self, id: String, filename: String, mime: &'static str, bytes: Vec<u8>) {
        let mut c = self.cache.lock().unwrap();
        if c.packs.len() >= MAX_CACHED_PACKS {
            c.packs.retain(|_, v| v.at.elapsed() < CACHE_TTL);
            if c.packs.len() >= MAX_CACHED_PACKS {
                c.packs.clear();
            }
        }
        c.packs.insert(
            id,
            CacheEntry {
                at: Instant::now(),
                val: StoredWebPack { filename, mime, bytes: Arc::new(bytes) },
            },
        );
    }

    fn get_pack(&self, id: &str) -> Result<(String, &'static str, Arc<Vec<u8>>), ApiErr> {
        if !valid_sync_id(id) {
            return Err(ApiErr::bad("ID pack tidak valid"));
        }
        let mut c = self.cache.lock().unwrap();
        if let Some(e) = c.packs.get(id) {
            if e.at.elapsed() < CACHE_TTL {
                return Ok((e.val.filename.clone(), e.val.mime, e.val.bytes.clone()));
            }
        }
        c.packs.retain(|_, v| v.at.elapsed() < CACHE_TTL);
        Err(ApiErr::new(
            StatusCode::NOT_FOUND,
            "Pack sudah kedaluwarsa di server. Konversi ulang lalu coba lagi.",
        ))
    }
}

fn valid_sync_id(id: &str) -> bool {
    (6..=48).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn valid_file_id(id: &str) -> bool {
    (10..=180).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

struct ApiErr {
    status: StatusCode,
    message: String,
}

impl ApiErr {
    fn new(status: StatusCode, msg: impl Into<String>) -> Self {
        Self { status, message: msg.into() }
    }
    fn bad(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }
    fn from_core(e: stixk_core::Error) -> Self {
        let status = match &e {
            stixk_core::Error::BadLink(_) | stixk_core::Error::Pack(_) | stixk_core::Error::Image(_) => {
                StatusCode::BAD_REQUEST
            }
            stixk_core::Error::TooLarge { .. } | stixk_core::Error::Animation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            stixk_core::Error::Telegram(_) => StatusCode::BAD_GATEWAY,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self::new(status, e.to_string())
    }
}

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.status, Json(serde_json::json!({ "error": self.message }))).into_response()
    }
}

// --- DTOs ---

#[derive(Serialize)]
struct HealthResp {
    ok: bool,
    telegram_ready: bool,
}

#[derive(Deserialize)]
struct InspectReq {
    link: String,
}

#[derive(Serialize)]
struct InspectCounts {
    static_count: usize,
    animated_count: usize,
    video_count: usize,
}

#[derive(Serialize)]
struct InspectSticker {
    index: usize,
    file_id: String,
    preview_file_id: String,
    kind: &'static str,
    emoji: String,
}

#[derive(Serialize)]
struct InspectResp {
    name: String,
    title: String,
    total: usize,
    counts: InspectCounts,
    stickers: Vec<InspectSticker>,
}

#[derive(Deserialize)]
struct TgToWaReq {
    link: String,
    title: Option<String>,
    author: Option<String>,
    indices: Option<Vec<usize>>,
}

#[derive(Serialize)]
struct WebReadyPack {
    id: String,
    title: String,
    author: String,
    sticker_count: usize,
    animated: bool,
    tray_data_url: String,
    filename: String,
    download_url: String,
    tg_link: Option<String>,
    tg_indices: Option<String>,
}

#[derive(Serialize)]
struct ConvertPacksResp {
    packs: Vec<WebReadyPack>,
    skipped: usize,
    batch_download_url: Option<String>,
    batch_filename: Option<String>,
}

struct WaItem {
    webp: Vec<u8>,
    tray: Vec<u8>,
    animated: bool,
    src_index: Option<usize>,
}

/// Split stickers into balanced WhatsApp-valid chunks of 3..=30 stickers so the tail never drops below 3.
fn split_wa_chunks<T>(items: &[T]) -> Vec<&[T]> {
    let n = items.len();
    if n <= wa::MAX_PER_PACK {
        return vec![items];
    }
    let mut out = Vec::new();
    let mut pos = 0;
    while n - pos > wa::MAX_PER_PACK {
        let rem_after = n - (pos + wa::MAX_PER_PACK);
        let take = if rem_after > 0 && rem_after < wa::MIN_PER_PACK {
            wa::MAX_PER_PACK - (wa::MIN_PER_PACK - rem_after)
        } else {
            wa::MAX_PER_PACK
        };
        out.push(&items[pos..pos + take]);
        pos += take;
    }
    if pos < n {
        out.push(&items[pos..]);
    }
    out
}

fn compact_indices(chunk: &[WaItem]) -> Option<String> {
    let mut nums: Vec<usize> = chunk.iter().filter_map(|i| i.src_index).collect();
    if nums.is_empty() {
        return None;
    }
    nums.sort_unstable();
    let mut ranges = Vec::new();
    let mut start = nums[0];
    let mut prev = nums[0];
    for &n in &nums[1..] {
        if n == prev + 1 {
            prev = n;
        } else {
            ranges.push(if start == prev { format!("{start}") } else { format!("{start}-{prev}") });
            start = n;
            prev = n;
        }
    }
    ranges.push(if start == prev { format!("{start}") } else { format!("{start}-{prev}") });
    Some(ranges.join(","))
}

// --- Parallel helper ---

fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Result<R, ApiErr> + Sync) -> Result<Vec<R>, ApiErr> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get()).min(items.len()).min(8);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<Result<R, ApiErr>>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                *slots[i].lock().unwrap() = Some(f(item));
            });
        }
    });
    slots.into_iter().map(|m| m.into_inner().unwrap().expect("slot terisi")).collect()
}

fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(48)
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() { "stixk_pack".into() } else { trimmed.into() }
}

fn build_wa_response(base_name: &str, title: &str, author: &str, items: Vec<WaItem>) -> Result<Response, ApiErr> {
    let (anims, statics): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| i.animated);
    let mut built: Vec<(String, Vec<u8>)> = Vec::new();
    let mut skipped = 0usize;
    let mut total_stickers = 0usize;

    let mut emit = |group: &[WaItem], suffix: &str| -> Result<(), ApiErr> {
        if group.is_empty() {
            return Ok(());
        }
        if group.len() < wa::MIN_PER_PACK {
            skipped += group.len();
            return Ok(());
        }
        let chunks = split_wa_chunks(group);
        let multi = chunks.len() > 1;
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let ptitle = if multi { format!("{title} {}", idx + 1) } else { title.to_string() };
            let pack = Pack {
                title: ptitle,
                author: author.to_string(),
                tray_png: chunk[0].tray.clone(),
                stickers: chunk.iter().map(|i| i.webp.clone()).collect(),
            };
            let bytes = pack.to_wastickers().map_err(ApiErr::from_core)?;
            let fname = if multi {
                format!("{base_name}{suffix}-{}.wastickers", idx + 1)
            } else {
                format!("{base_name}{suffix}.wastickers")
            };
            total_stickers += chunk.len();
            built.push((fname, bytes));
        }
        Ok(())
    };

    let both = !statics.is_empty() && !anims.is_empty();
    emit(&statics, if both { "-statis" } else { "" })?;
    emit(&anims, if both { "-animasi" } else { "" })?;

    if built.is_empty() {
        return Err(ApiErr::bad(format!(
            "WhatsApp butuh minimal {} stiker per jenis (statis atau animasi) dalam satu pack.",
            wa::MIN_PER_PACK
        )));
    }

    let (filename, mime, body) = if built.len() == 1 {
        let (f, b) = built.pop().unwrap();
        (f, "application/octet-stream", b)
    } else {
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        for (f, b) in &built {
            z.start_file(f, opts).map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            z.write_all(b).map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        }
        let bytes = z
            .finish()
            .map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .into_inner();
        (format!("{base_name}-wa-packs.zip"), "application/zip", bytes)
    };

    let pack_count = if mime == "application/zip" { built.len() } else { 1 };
    Ok(download_response(filename, mime, body, pack_count, total_stickers, skipped))
}

fn build_wa_packs_json(
    st: &AppState,
    base_name: &str,
    title: &str,
    author: &str,
    tg_link: Option<&str>,
    items: Vec<WaItem>,
) -> Result<ConvertPacksResp, ApiErr> {
    let (anims, statics): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| i.animated);
    let mut ready: Vec<WebReadyPack> = Vec::new();
    let mut raw_built: Vec<(String, Vec<u8>)> = Vec::new();
    let mut skipped = 0usize;

    let mut emit = |group: &[WaItem], is_anim: bool, suffix: &str| -> Result<(), ApiErr> {
        if group.is_empty() {
            return Ok(());
        }
        if group.len() < wa::MIN_PER_PACK {
            skipped += group.len();
            return Ok(());
        }
        let chunks = split_wa_chunks(group);
        let multi = chunks.len() > 1;
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let ptitle = if multi { format!("{title} {}", idx + 1) } else { title.to_string() };
            let tray = chunk[0].tray.clone();
            let pack = Pack {
                title: ptitle.clone(),
                author: author.to_string(),
                tray_png: tray.clone(),
                stickers: chunk.iter().map(|i| i.webp.clone()).collect(),
            };
            let bytes = pack.to_wastickers().map_err(ApiErr::from_core)?;
            let fname = if multi {
                format!("{base_name}{suffix}-{}.wastickers", idx + 1)
            } else {
                format!("{base_name}{suffix}.wastickers")
            };
            let sync_id = next_sync_id("pk");
            st.put_pack(sync_id.clone(), fname.clone(), "application/octet-stream", bytes.clone());
            raw_built.push((fname.clone(), bytes));
            ready.push(WebReadyPack {
                download_url: format!("/api/packs/{sync_id}/download"),
                id: sync_id,
                title: ptitle,
                author: author.to_string(),
                sticker_count: chunk.len(),
                animated: is_anim,
                tray_data_url: format!("data:image/png;base64,{}", B64.encode(&tray)),
                filename: fname,
                tg_link: tg_link.map(str::to_string),
                tg_indices: compact_indices(chunk),
            });
        }
        Ok(())
    };

    let both = !statics.is_empty() && !anims.is_empty();
    emit(&statics, false, if both { "-static" } else { "" })?;
    emit(&anims, true, if both { "-anim" } else { "" })?;

    if ready.is_empty() {
        return Err(ApiErr::bad(format!(
            "WhatsApp requires at least {} stickers per type (static or animated) in a pack.",
            wa::MIN_PER_PACK
        )));
    }

    let (batch_download_url, batch_filename) = if raw_built.len() > 1 {
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        for (f, b) in &raw_built {
            z.start_file(f, opts).map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            z.write_all(b).map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        }
        let zip_bytes = z
            .finish()
            .map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .into_inner();
        let batch_id = next_sync_id("batch");
        let bname = format!("{base_name}-wa-packs.zip");
        st.put_pack(batch_id.clone(), bname.clone(), "application/zip", zip_bytes);
        (Some(format!("/api/packs/{batch_id}/download")), Some(bname))
    } else {
        (None, None)
    };

    Ok(ConvertPacksResp { packs: ready, skipped, batch_download_url, batch_filename })
}

fn download_response(
    filename: String,
    mime: &'static str,
    body: Vec<u8>,
    packs: usize,
    stickers: usize,
    skipped: usize,
) -> Response {
    let mut resp = Response::new(axum::body::Body::from(body));
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    if let Ok(v) = HeaderValue::from_str(&filename) {
        h.insert(HeaderName::from_static("x-stixk-filename"), v);
    }
    h.insert(HeaderName::from_static("x-stixk-packs"), HeaderValue::from(packs));
    h.insert(HeaderName::from_static("x-stixk-stickers"), HeaderValue::from(stickers));
    h.insert(HeaderName::from_static("x-stixk-skipped"), HeaderValue::from(skipped));
    resp
}

fn convert_uploaded_to_wa(name: &str, bytes: &[u8]) -> Result<WaItem, ApiErr> {
    let lower = name.to_ascii_lowercase();
    let is_gzip = bytes.starts_with(&[0x1F, 0x8B]) || lower.ends_with(".tgs");
    let is_ebml = bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) || lower.ends_with(".webm");
    let is_gif = bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") || lower.ends_with(".gif");

    if is_gzip {
        let (webp, tray) = animated::tgs_to_wa(bytes).map_err(ApiErr::from_core)?;
        return Ok(WaItem { webp, tray, animated: true, src_index: None });
    }
    if is_ebml {
        let (webp, tray) = video::webm_to_wa(bytes).map_err(ApiErr::from_core)?;
        return Ok(WaItem { webp, tray, animated: true, src_index: None });
    }
    if is_gif {
        let (webp, tray) = tg_out::gif_to_wa(bytes).map_err(ApiErr::from_core)?;
        return Ok(WaItem { webp, tray, animated: true, src_index: None });
    }
    if wa::is_animated_webp(bytes) {
        let dec = webp_animation::Decoder::new(bytes)
            .map_err(|e| ApiErr::bad(format!("gagal baca animated webp '{name}': {e}")))?;
        let mut rgba = Vec::new();
        let mut last_ts = 0i32;
        let mut first_ts = None;
        for f in dec.into_iter() {
            let ts = f.timestamp();
            let start = *first_ts.get_or_insert(ts);
            if !rgba.is_empty() && ts - start >= 10_000 {
                break;
            }
            let (fw, fh) = f.dimensions();
            let img = image::RgbaImage::from_raw(fw, fh, f.data().to_vec())
                .ok_or_else(|| ApiErr::bad("frame animated webp rusak"))?;
            let fitted = fit_512(&img);
            rgba.push(fitted.into_raw());
            last_ts = ts;
            if rgba.len() >= 200 {
                break;
            }
        }
        if rgba.is_empty() {
            return Err(ApiErr::bad("animated webp kosong"));
        }
        let span = (last_ts - first_ts.unwrap_or(0)).max(1) as f64;
        let fps = ((rgba.len() as f64 * 1000.0) / span).clamp(1.0, 30.0);
        let first = image::RgbaImage::from_raw(wa::SIZE, wa::SIZE, rgba[0].clone()).unwrap();
        let tray = convert::tray_from_image(&image::DynamicImage::ImageRgba8(first)).map_err(ApiErr::from_core)?;
        let frames = animated::Frames { rgba, fps, size: wa::SIZE };
        let webp = animated::frames_to_wa_webp(&frames).map_err(ApiErr::from_core)?;
        return Ok(WaItem { webp, tray, animated: true, src_index: None });
    }

    let webp = convert::static_to_wa(bytes).map_err(ApiErr::from_core)?;
    let tray = convert::tray_png(bytes).map_err(ApiErr::from_core)?;
    Ok(WaItem { webp, tray, animated: false, src_index: None })
}

fn fit_512(img: &image::RgbaImage) -> image::RgbaImage {
    let (w, h) = (img.width().max(1), img.height().max(1));
    if w == wa::SIZE && h == wa::SIZE {
        return img.clone();
    }
    let scale = wa::SIZE as f32 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    let resized = image::imageops::resize(img, nw, nh, image::imageops::FilterType::Lanczos3);
    let mut canvas = image::RgbaImage::new(wa::SIZE, wa::SIZE);
    image::imageops::overlay(&mut canvas, &resized, ((wa::SIZE - nw) / 2) as i64, ((wa::SIZE - nh) / 2) as i64);
    canvas
}

// --- Handlers ---

async fn health(State(st): State<Arc<AppState>>) -> Json<HealthResp> {
    Json(HealthResp { ok: true, telegram_ready: st.tg.is_some() })
}

async fn tg_inspect(State(st): State<Arc<AppState>>, Json(req): Json<InspectReq>) -> Result<Json<InspectResp>, ApiErr> {
    let name = link::parse_pack_name(&req.link).map_err(ApiErr::from_core)?;
    let set = tokio::task::spawn_blocking(move || st.get_set(&name))
        .await
        .map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;

    if !set.sticker_type.is_empty() && set.sticker_type != "regular" {
        return Err(ApiErr::bad(format!(
            "Tipe pack '{}' belum didukung (hanya pack stiker regular).",
            set.sticker_type
        )));
    }

    let (mut static_count, mut animated_count, mut video_count) = (0, 0, 0);
    let stickers = set
        .stickers
        .iter()
        .enumerate()
        .map(|(index, s)| {
            let kind = match s.kind() {
                Kind::Static => {
                    static_count += 1;
                    "static"
                }
                Kind::Animated => {
                    animated_count += 1;
                    "tgs"
                }
                Kind::Video => {
                    video_count += 1;
                    "webm"
                }
            };
            let preview_file_id = match s.kind() {
                Kind::Static => s.file_id.clone(),
                _ => s.thumbnail.as_ref().map(|t| t.file_id.clone()).unwrap_or_else(|| s.file_id.clone()),
            };
            InspectSticker {
                index,
                file_id: s.file_id.clone(),
                preview_file_id,
                kind,
                emoji: s.emoji.clone().unwrap_or_default(),
            }
        })
        .collect();

    Ok(Json(InspectResp {
        name: set.name.clone(),
        title: set.title.clone(),
        total: set.stickers.len(),
        counts: InspectCounts { static_count, animated_count, video_count },
        stickers,
    }))
}

async fn tg_file(State(st): State<Arc<AppState>>, Path(file_id): Path<String>) -> Result<Response, ApiErr> {
    let bytes = tokio::task::spawn_blocking(move || st.download_file(&file_id))
        .await
        .map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;

    let ct = if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        "video/webm"
    } else {
        "application/octet-stream"
    };

    let mut resp = Response::new(axum::body::Body::from(bytes.as_ref().clone()));
    resp.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=1800"));
    Ok(resp)
}

fn convert_tg_items(
    st: &AppState,
    name: &str,
    indices: Option<&[usize]>,
) -> Result<(Arc<StickerSet>, Vec<WaItem>), ApiErr> {
    let set = st.get_set(name)?;
    if !set.sticker_type.is_empty() && set.sticker_type != "regular" {
        return Err(ApiErr::bad(format!("Tipe pack '{}' belum didukung.", set.sticker_type)));
    }
    let chosen: Vec<(usize, &stixk_core::telegram::Sticker)> = match indices {
        Some(idxs) if !idxs.is_empty() => idxs
            .iter()
            .filter_map(|&i| set.stickers.get(i).map(|s| (i, s)))
            .collect(),
        _ => set.stickers.iter().enumerate().collect(),
    };
    if chosen.is_empty() {
        return Err(ApiErr::bad("Pilih minimal 3 stiker untuk dikonversi."));
    }
    let items = par_map(&chosen, |(idx, s)| {
        let raw = st.download_file(&s.file_id)?;
        match s.kind() {
            Kind::Static => Ok(WaItem {
                webp: convert::static_to_wa(&raw).map_err(ApiErr::from_core)?,
                tray: convert::tray_png(&raw).map_err(ApiErr::from_core)?,
                animated: false,
                src_index: Some(*idx),
            }),
            Kind::Animated => {
                let (webp, tray) = animated::tgs_to_wa(&raw).map_err(ApiErr::from_core)?;
                Ok(WaItem { webp, tray, animated: true, src_index: Some(*idx) })
            }
            Kind::Video => {
                let (webp, tray) = video::webm_to_wa(&raw).map_err(ApiErr::from_core)?;
                Ok(WaItem { webp, tray, animated: true, src_index: Some(*idx) })
            }
        }
    })?;
    Ok((set, items))
}

async fn convert_tg_to_wa(State(st): State<Arc<AppState>>, Json(req): Json<TgToWaReq>) -> Result<Response, ApiErr> {
    let name = link::parse_pack_name(&req.link).map_err(ApiErr::from_core)?;
    let custom_title = req.title.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(64).collect::<String>());
    let author = req
        .author
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("STIXK")
        .chars()
        .take(64)
        .collect::<String>();

    tokio::task::spawn_blocking(move || {
        let (set, items) = convert_tg_items(&st, &name, req.indices.as_deref())?;
        let final_title = custom_title.as_deref().unwrap_or(&set.title);
        let base = sanitize_filename(final_title);
        build_wa_response(&base, final_title, &author, items)
    })
    .await
    .map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
}

async fn convert_tg_to_wa_packs(
    State(st): State<Arc<AppState>>,
    Json(req): Json<TgToWaReq>,
) -> Result<Json<ConvertPacksResp>, ApiErr> {
    let name = link::parse_pack_name(&req.link).map_err(ApiErr::from_core)?;
    let custom_title = req.title.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(64).collect::<String>());
    let author = req
        .author
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("STIXK")
        .chars()
        .take(64)
        .collect::<String>();

    let resp = tokio::task::spawn_blocking(move || {
        let (set, items) = convert_tg_items(&st, &name, req.indices.as_deref())?;
        let final_title = custom_title.as_deref().unwrap_or(&set.title);
        let base = sanitize_filename(final_title);
        build_wa_packs_json(&st, &base, final_title, &author, Some(&set.name), items)
    })
    .await
    .map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    Ok(Json(resp))
}

async fn download_synced_pack(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> Result<Response, ApiErr> {
    let (filename, mime, bytes) = st.get_pack(&id)?;
    let mut resp = Response::new(axum::body::Body::from(bytes.as_ref().clone()));
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    if let Ok(v) = HeaderValue::from_str(&filename) {
        h.insert(HeaderName::from_static("x-stixk-filename"), v);
    }
    Ok(resp)
}

async fn parse_upload_mp(mut mp: Multipart) -> Result<(String, String, Vec<(String, Vec<u8>)>), ApiErr> {
    let mut title = String::from("STIXK Pack");
    let mut author = String::from("STIXK");
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();

    while let Some(field) = mp.next_field().await.map_err(|e| ApiErr::bad(format!("form tidak valid: {e}")))? {
        let field_name = field.name().unwrap_or("").to_string();
        match field_name.as_str() {
            "title" => {
                let v = field.text().await.unwrap_or_default();
                if !v.trim().is_empty() {
                    title = v.trim().chars().take(64).collect();
                }
            }
            "author" => {
                let v = field.text().await.unwrap_or_default();
                if !v.trim().is_empty() {
                    author = v.trim().chars().take(64).collect();
                }
            }
            _ => {
                let fname = field.file_name().unwrap_or("sticker").to_string();
                let data = field
                    .bytes()
                    .await
                    .map_err(|e| ApiErr::bad(format!("gagal baca file '{fname}': {e}")))?;
                if !data.is_empty() {
                    if files.len() >= MAX_UPLOAD_FILES {
                        return Err(ApiErr::bad(format!("maksimal {MAX_UPLOAD_FILES} file per konversi.")));
                    }
                    files.push((fname, data.to_vec()));
                }
            }
        }
    }

    if files.len() < wa::MIN_PER_PACK {
        return Err(ApiErr::bad(format!(
            "Upload minimal {} file untuk membuat pack WhatsApp.",
            wa::MIN_PER_PACK
        )));
    }
    Ok((title, author, files))
}

async fn convert_files_to_wa(mp: Multipart) -> Result<Response, ApiErr> {
    let (title, author, files) = parse_upload_mp(mp).await?;
    tokio::task::spawn_blocking(move || {
        let items = par_map(&files, |(name, bytes)| convert_uploaded_to_wa(name, bytes))?;
        let base = sanitize_filename(&title);
        build_wa_response(&base, &title, &author, items)
    })
    .await
    .map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
}

async fn convert_files_to_wa_packs(
    State(st): State<Arc<AppState>>,
    mp: Multipart,
) -> Result<Json<ConvertPacksResp>, ApiErr> {
    let (title, author, files) = parse_upload_mp(mp).await?;
    let resp = tokio::task::spawn_blocking(move || {
        let items = par_map(&files, |(name, bytes)| convert_uploaded_to_wa(name, bytes))?;
        let base = sanitize_filename(&title);
        build_wa_packs_json(&st, &base, &title, &author, None, items)
    })
    .await
    .map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))??;
    Ok(Json(resp))
}

async fn convert_wa_to_tg(mut mp: Multipart) -> Result<Response, ApiErr> {
    let mut inputs: Vec<(String, Vec<u8>)> = Vec::new();
    let mut pack_name = String::from("stixk_telegram");

    while let Some(field) = mp.next_field().await.map_err(|e| ApiErr::bad(format!("form tidak valid: {e}")))? {
        let fname = field.file_name().unwrap_or("sticker.webp").to_string();
        let data = field
            .bytes()
            .await
            .map_err(|e| ApiErr::bad(format!("gagal baca file '{fname}': {e}")))?;
        if data.is_empty() {
            continue;
        }
        let is_zip = data.starts_with(b"PK\x03\x04") || fname.to_ascii_lowercase().ends_with(".wastickers");
        if is_zip {
            let extracted = tg_out::extract_wastickers(&data).map_err(ApiErr::from_core)?;
            if let Some(t) = extracted.title.filter(|s| !s.is_empty()) {
                pack_name = t;
            }
            for (n, b) in extracted.stickers {
                if inputs.len() >= MAX_UPLOAD_FILES {
                    break;
                }
                inputs.push((n, b));
            }
        } else {
            if inputs.len() >= MAX_UPLOAD_FILES {
                return Err(ApiErr::bad(format!("maksimal {MAX_UPLOAD_FILES} stiker per konversi.")));
            }
            inputs.push((fname, data.to_vec()));
        }
    }

    if inputs.is_empty() {
        return Err(ApiErr::bad("Upload minimal 1 file .wastickers atau gambar (.webp/.png/.jpg)."));
    }

    tokio::task::spawn_blocking(move || {
        let stickers = par_map(&inputs, |(_, bytes)| tg_out::to_tg_sticker(bytes).map_err(ApiErr::from_core))?;
        let count = stickers.len();
        let zip_bytes = tg_out::pack_tg_zip(&pack_name, &stickers).map_err(ApiErr::from_core)?;
        let fname = format!("{}-telegram.zip", sanitize_filename(&pack_name));
        Ok(download_response(fname, "application/zip", zip_bytes, 1, count, 0))
    })
    .await
    .map_err(|e| ApiErr::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
}

fn build_router(state: Arc<AppState>, web_dir: PathBuf, assets_dir: PathBuf) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([header::CONTENT_TYPE])
        .expose_headers([
            header::CONTENT_DISPOSITION,
            HeaderName::from_static("x-stixk-filename"),
            HeaderName::from_static("x-stixk-packs"),
            HeaderName::from_static("x-stixk-stickers"),
            HeaderName::from_static("x-stixk-skipped"),
        ]);

    let api = Router::new()
        .route("/health", get(health))
        .route("/tg/inspect", post(tg_inspect))
        .route("/tg/file/{file_id}", get(tg_file))
        .route("/convert/tg-to-wa", post(convert_tg_to_wa))
        .route("/convert/tg-to-wa-packs", post(convert_tg_to_wa_packs))
        .route("/convert/files-to-wa", post(convert_files_to_wa))
        .route("/convert/files-to-wa-packs", post(convert_files_to_wa_packs))
        .route("/convert/wa-to-tg", post(convert_wa_to_tg))
        .route("/packs/{id}/download", get(download_synced_pack))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
        .with_state(state);

    let index = web_dir.join("index.html");
    Router::new()
        .nest("/api", api)
        .nest_service("/assets", ServeDir::new(assets_dir))
        .fallback_service(ServeDir::new(web_dir).fallback(ServeFile::new(index)))
        .layer(cors)
}

#[tokio::main]
async fn main() {
    let _ = dotenvy::dotenv();
    let tg = Client::from_env().ok().map(Arc::new);
    if tg.is_none() {
        eprintln!("peringatan: TG_BOT_TOKEN tidak ditemukan di .env; endpoint Telegram tidak aktif.");
    }
    let state = Arc::new(AppState { tg, cache: Mutex::new(Cache::default()) });
    let web_dir = std::env::var("STIXK_WEB_DIR").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("web/dist"));
    let assets_dir = PathBuf::from("assets");
    let host: std::net::IpAddr = std::env::var("HOST")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
    let port: u16 = std::env::var("PORT").ok().and_then(|s| s.parse().ok()).unwrap_or(3000);
    let addr = SocketAddr::from((host, port));

    let app = build_router(state, web_dir, assets_dir);
    let listener = tokio::net::TcpListener::bind(addr).await.expect("gagal bind port");
    println!("STIXK server berjalan di http://{addr}");
    axum::serve(listener, app).await.expect("server error");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_file_id_strictly() {
        assert!(valid_file_id("CAACAgIAAxkBAAEB1234567890_-abc"));
        assert!(!valid_file_id("../etc/passwd"));
        assert!(!valid_file_id("short"));
        assert!(!valid_file_id("has space 1234567890"));
    }

    #[test]
    fn sanitizes_filename() {
        assert_eq!(sanitize_filename("Just zoo it!"), "Just_zoo_it");
        assert_eq!(sanitize_filename("!!!"), "stixk_pack");
    }
}

//! Native Tauri 2 backend (Android & Desktop) for STIXK.
//! Runs `stixk-core` conversions locally on device in parallel, reports live progress,
//! persists sticker packs for Android WhatsApp `StickerContentProvider`, and fetches
//! Telegram packs via the configured STIXK proxy server (default) or an optional personal Bot Token.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use stixk_core::{
    animated, convert, link,
    pack::Pack,
    telegram::{Client, Kind},
    tg_out, video, wa,
};
use tauri::{AppHandle, Manager, State};

/// Compile-time default proxy server URL (injected via `STIXK_DEFAULT_SERVER_URL`).
const DEFAULT_SERVER_URL: &str = match option_env!("STIXK_DEFAULT_SERVER_URL") {
    Some(s) => s,
    None => "",
};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AppSettings {
    pub tg_bot_token: String,
    pub server_url: String,
    pub default_author: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            tg_bot_token: String::new(),
            server_url: DEFAULT_SERVER_URL.to_string(),
            default_author: "STIXK".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectCounts {
    pub static_count: usize,
    pub animated_count: usize,
    pub video_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectSticker {
    pub index: usize,
    #[serde(default)]
    pub file_id: String,
    pub preview_file_id: String,
    pub kind: String,
    #[serde(default)]
    pub emoji: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InspectResp {
    pub name: String,
    pub title: String,
    pub total: usize,
    pub counts: InspectCounts,
    pub stickers: Vec<InspectSticker>,
}

/// Pack metadata shared between the app UI and Android `StickerContentProvider.kt`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredMeta {
    pub identifier: String,
    pub name: String,
    pub publisher: String,
    pub tray_image_file: String,
    pub image_data_version: String,
    pub animated_sticker_pack: bool,
    pub stickers: Vec<StoredSticker>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSticker {
    pub image_file: String,
    pub emojis: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedPack {
    pub id: String,
    pub title: String,
    pub author: String,
    pub sticker_count: usize,
    pub animated: bool,
    pub tray_data_url: String,
    pub wastickers_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConvertResult {
    pub packs: Vec<SavedPack>,
    pub skipped: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TgZipResult {
    pub filename: String,
    pub stickers: usize,
    pub saved_path: Option<String>,
    pub blob_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ProgressSnapshot {
    pub done: usize,
    pub total: usize,
    pub active: bool,
}

#[derive(Debug, Deserialize)]
pub struct FilePayload {
    pub name: String,
    pub bytes: Vec<u8>,
}

struct ProgressTracker {
    done: AtomicUsize,
    total: AtomicUsize,
}

impl ProgressTracker {
    fn new() -> Self {
        Self { done: AtomicUsize::new(0), total: AtomicUsize::new(0) }
    }
    fn start(&self, total: usize) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }
    fn inc(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }
    fn finish(&self) {
        self.total.store(0, Ordering::Relaxed);
        self.done.store(0, Ordering::Relaxed);
    }
    fn snapshot(&self) -> ProgressSnapshot {
        let total = self.total.load(Ordering::Relaxed);
        let done = self.done.load(Ordering::Relaxed).min(total);
        ProgressSnapshot { done, total, active: total > 0 }
    }
}

struct AppState {
    settings: Mutex<AppSettings>,
    http: ureq::Agent,
    progress: Arc<ProgressTracker>,
}

fn build_http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(12))
        .timeout_read(Duration::from_secs(25))
        .timeout_write(Duration::from_secs(15))
        .build()
}

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    #[cfg(target_os = "android")]
    let dir = app
        .path()
        .data_dir()
        .map_err(|e| format!("failed to access data_dir: {e}"))?
        .join("files");
    #[cfg(not(target_os = "android"))]
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("failed to access app_data_dir: {e}"))?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn packs_root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = data_dir(app)?.join("packs");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn exports_root(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = data_dir(app)?.join("exports");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(data_dir(app)?.join("settings.json"))
}

fn load_settings_disk(app: &AppHandle) -> AppSettings {
    let mut s: AppSettings = settings_path(app)
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if s.server_url.trim().is_empty() && !DEFAULT_SERVER_URL.is_empty() {
        s.server_url = DEFAULT_SERVER_URL.to_string();
    }
    s
}

fn sanitize_id(raw: &str, suffix: &str) -> String {
    let clean: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .take(28)
        .collect();
    let trimmed = clean.trim_matches('_');
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() % 100_000);
    if trimmed.is_empty() {
        format!("pack{suffix}_{stamp}")
    } else {
        format!("{trimmed}{suffix}_{stamp}")
    }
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

fn read_saved_pack(dir: &Path) -> Option<SavedPack> {
    let meta: StoredMeta = serde_json::from_str(&fs::read_to_string(dir.join("meta.json")).ok()?).ok()?;
    let tray_bytes = fs::read(dir.join(&meta.tray_image_file)).ok()?;
    let tray_data_url = format!("data:image/png;base64,{}", B64.encode(tray_bytes));
    let wp = dir.join("pack.wastickers");
    Some(SavedPack {
        id: meta.identifier,
        title: meta.name,
        author: meta.publisher,
        sticker_count: meta.stickers.len(),
        animated: meta.animated_sticker_pack,
        tray_data_url,
        wastickers_path: wp.exists().then(|| wp.to_string_lossy().into_owned()),
    })
}

fn save_wa_pack(
    root: &Path,
    base_name: &str,
    id_suffix: &str,
    title: &str,
    author: &str,
    animated: bool,
    items: &[(Vec<u8>, Vec<u8>, String)],
) -> Result<SavedPack, String> {
    let id = sanitize_id(base_name, id_suffix);
    let dir = root.join(&id);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let tray = items[0].1.clone();
    fs::write(dir.join("tray.png"), &tray).map_err(|e| e.to_string())?;

    let mut stored_stickers = Vec::with_capacity(items.len());
    let mut raw_stickers = Vec::with_capacity(items.len());
    for (i, (webp, _, emoji)) in items.iter().enumerate() {
        let fname = format!("{}.webp", i + 1);
        fs::write(dir.join(&fname), webp).map_err(|e| e.to_string())?;
        let emojis = if emoji.trim().is_empty() { vec!["🙂".into()] } else { vec![emoji.clone()] };
        stored_stickers.push(StoredSticker { image_file: fname, emojis });
        raw_stickers.push(webp.clone());
    }

    let meta = StoredMeta {
        identifier: id.clone(),
        name: title.to_string(),
        publisher: author.to_string(),
        tray_image_file: "tray.png".into(),
        image_data_version: "1".into(),
        animated_sticker_pack: animated,
        stickers: stored_stickers,
    };
    fs::write(
        dir.join("meta.json"),
        serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let pack_zip = Pack {
        title: title.to_string(),
        author: author.to_string(),
        tray_png: tray.clone(),
        stickers: raw_stickers,
    }
    .to_wastickers()
    .map_err(|e| e.to_string())?;
    let wp_path = dir.join("pack.wastickers");
    fs::write(&wp_path, pack_zip).map_err(|e| e.to_string())?;

    Ok(SavedPack {
        id,
        title: title.to_string(),
        author: author.to_string(),
        sticker_count: items.len(),
        animated,
        tray_data_url: format!("data:image/png;base64,{}", B64.encode(&tray)),
        wastickers_path: Some(wp_path.to_string_lossy().into_owned()),
    })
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

fn convert_any_to_wa(name: &str, bytes: &[u8]) -> Result<(Vec<u8>, Vec<u8>, bool), String> {
    let lower = name.to_ascii_lowercase();
    if bytes.starts_with(&[0x1F, 0x8B]) || lower.ends_with(".tgs") {
        let (w, t) = animated::tgs_to_wa(bytes).map_err(|e| e.to_string())?;
        return Ok((w, t, true));
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) || lower.ends_with(".webm") {
        let (w, t) = video::webm_to_wa(bytes).map_err(|e| e.to_string())?;
        return Ok((w, t, true));
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") || lower.ends_with(".gif") {
        let (w, t) = tg_out::gif_to_wa(bytes).map_err(|e| e.to_string())?;
        return Ok((w, t, true));
    }
    if wa::is_animated_webp(bytes) {
        let dec = webp_animation::Decoder::new(bytes).map_err(|e| format!("decode animated webp: {e}"))?;
        let mut rgba = Vec::new();
        let mut first_ts = None;
        let mut last_ts = 0i32;
        for f in dec.into_iter() {
            let ts = f.timestamp();
            let start = *first_ts.get_or_insert(ts);
            if !rgba.is_empty() && ts - start >= 10_000 {
                break;
            }
            let (fw, fh) = f.dimensions();
            let img = image::RgbaImage::from_raw(fw, fh, f.data().to_vec()).ok_or("corrupt frame")?;
            rgba.push(fit_512(&img).into_raw());
            last_ts = ts;
            if rgba.len() >= 200 {
                break;
            }
        }
        if rgba.is_empty() {
            return Err("empty animated webp".into());
        }
        let span = (last_ts - first_ts.unwrap_or(0)).max(1) as f64;
        let fps = ((rgba.len() as f64 * 1000.0) / span).clamp(1.0, 30.0);
        let first = image::RgbaImage::from_raw(wa::SIZE, wa::SIZE, rgba[0].clone()).ok_or("invalid first frame")?;
        let tray = convert::tray_from_image(&image::DynamicImage::ImageRgba8(first)).map_err(|e| e.to_string())?;
        let webp = animated::frames_to_wa_webp(&animated::Frames { rgba, fps, size: wa::SIZE })
            .map_err(|e| e.to_string())?;
        return Ok((webp, tray, true));
    }
    let webp = convert::static_to_wa(bytes).map_err(|e| e.to_string())?;
    let tray = convert::tray_png(bytes).map_err(|e| e.to_string())?;
    Ok((webp, tray, false))
}

/// Bounded parallel worker pool (max 4 threads on mobile to balance speed and RAM) with live progress.
fn par_map<T: Sync, R: Send>(
    items: &[T],
    progress: &ProgressTracker,
    f: impl Fn(&T) -> Result<R, String> + Sync,
) -> Result<Vec<R>, String> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    progress.start(items.len());
    let workers = std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .min(items.len())
        .min(4);
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<Result<R, String>>>> = items.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let res = f(item);
                progress.inc();
                *slots[i].lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
            });
        }
    });
    progress.finish();
    slots
        .into_iter()
        .map(|m| {
            m.into_inner()
                .unwrap_or_else(|e| e.into_inner())
                .ok_or_else(|| "worker slot empty".to_string())?
        })
        .collect()
}

enum TgSource {
    Proxy(String),
    Direct(Client),
}

fn require_tg_source(settings: &AppSettings) -> Result<TgSource, String> {
    let srv = settings.server_url.trim().trim_end_matches('/');
    if !srv.is_empty() {
        return Ok(TgSource::Proxy(srv.to_string()));
    }
    let tok = settings.tg_bot_token.trim();
    if !tok.is_empty() {
        return Ok(TgSource::Direct(Client::new(tok)));
    }
    Err("Set the STIXK Server URL in Settings (or provide a personal Telegram Bot Token).".into())
}

fn proxy_download_file(agent: &ureq::Agent, base: &str, file_id: &str) -> Result<Vec<u8>, String> {
    let resp = agent
        .get(&format!("{base}/api/tg/file/{file_id}"))
        .call()
        .map_err(|e| format!("Failed to download sticker from proxy: {e}"))?;
    let mut buf = Vec::new();
    resp.into_reader()
        .take(10 * 1024 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

fn proxy_inspect(agent: &ureq::Agent, base: &str, name: &str) -> Result<InspectResp, String> {
    let resp = agent
        .post(&format!("{base}/api/tg/inspect"))
        .send_json(serde_json::json!({ "link": name }))
        .map_err(|e| format!("Failed to reach STIXK proxy server: {e}"))?;
    resp.into_json::<InspectResp>().map_err(|e| e.to_string())
}

// --- Tauri Commands (all async + snake_case so mobile UI never blocks) ---

#[tauri::command(rename_all = "snake_case")]
fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[tauri::command(rename_all = "snake_case")]
fn get_convert_progress(state: State<'_, AppState>) -> ProgressSnapshot {
    state.progress.snapshot()
}

#[tauri::command(rename_all = "snake_case")]
fn save_settings(app: AppHandle, state: State<'_, AppState>, settings: AppSettings) -> Result<(), String> {
    let path = settings_path(&app)?;
    fs::write(&path, serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    *state.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
async fn list_saved_packs(app: AppHandle) -> Result<Vec<SavedPack>, String> {
    let root = packs_root(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut out: Vec<(u64, SavedPack)> = Vec::new();
        for entry in fs::read_dir(&root).map_err(|e| e.to_string())?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(p) = read_saved_pack(&path) {
                    let mtime = fs::metadata(path.join("meta.json"))
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_secs());
                    out.push((mtime, p));
                }
            }
        }
        // Newest batch first; within the same second keep Pack 1, Pack 2, ... in ascending order.
        out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
        Ok(out.into_iter().map(|(_, p)| p).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(rename_all = "snake_case")]
async fn delete_saved_pack(app: AppHandle, id: String) -> Result<(), String> {
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err("Invalid pack ID".into());
    }
    let target = packs_root(&app)?.join(&id);
    tauri::async_runtime::spawn_blocking(move || {
        if target.exists() {
            fs::remove_dir_all(target).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(rename_all = "snake_case")]
async fn export_pack_wastickers(app: AppHandle, id: String) -> Result<String, String> {
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err("Invalid pack ID".into());
    }
    let src = packs_root(&app)?.join(&id).join("pack.wastickers");
    let dst = exports_root(&app)?.join(format!("{id}.wastickers"));
    tauri::async_runtime::spawn_blocking(move || {
        if !src.exists() {
            return Err("Pack .wastickers file not found.".into());
        }
        fs::copy(&src, &dst).map_err(|e| e.to_string())?;
        Ok(dst.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(rename_all = "snake_case")]
async fn inspect_telegram_pack(state: State<'_, AppState>, link: String) -> Result<InspectResp, String> {
    let cfg = state.settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let agent = state.http.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let name = link::parse_pack_name(&link).map_err(|e| e.to_string())?;
        match require_tg_source(&cfg)? {
            TgSource::Proxy(base) => proxy_inspect(&agent, &base, &name),
            TgSource::Direct(client) => {
                let set = client.get_sticker_set(&name).map_err(|e| e.to_string())?;
                if !set.sticker_type.is_empty() && set.sticker_type != "regular" {
                    return Err(format!("Pack type '{}' is not supported yet.", set.sticker_type));
                }
                let (mut s_n, mut a_n, mut v_n) = (0, 0, 0);
                let stickers = set
                    .stickers
                    .iter()
                    .enumerate()
                    .map(|(index, st)| {
                        let kind = match st.kind() {
                            Kind::Static => {
                                s_n += 1;
                                "static".into()
                            }
                            Kind::Animated => {
                                a_n += 1;
                                "tgs".into()
                            }
                            Kind::Video => {
                                v_n += 1;
                                "webm".into()
                            }
                        };
                        let preview_file_id = match st.kind() {
                            Kind::Static => st.file_id.clone(),
                            _ => st.thumbnail.as_ref().map(|t| t.file_id.clone()).unwrap_or_else(|| st.file_id.clone()),
                        };
                        InspectSticker {
                            index,
                            file_id: st.file_id.clone(),
                            preview_file_id,
                            kind,
                            emoji: st.emoji.clone().unwrap_or_default(),
                        }
                    })
                    .collect();
                Ok(InspectResp {
                    name: set.name,
                    title: set.title,
                    total: set.stickers.len(),
                    counts: InspectCounts { static_count: s_n, animated_count: a_n, video_count: v_n },
                    stickers,
                })
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(rename_all = "snake_case")]
async fn fetch_telegram_preview(state: State<'_, AppState>, file_id: String) -> Result<String, String> {
    let cfg = state.settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let agent = state.http.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = match require_tg_source(&cfg)? {
            TgSource::Proxy(base) => proxy_download_file(&agent, &base, &file_id)?,
            TgSource::Direct(client) => client.download(&file_id).map_err(|e| e.to_string())?,
        };
        let mime = if bytes.starts_with(b"\x89PNG") { "image/png" } else { "image/webp" };
        Ok(format!("data:{mime};base64,{}", B64.encode(bytes)))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(rename_all = "snake_case")]
async fn convert_tg_pack_local(
    app: AppHandle,
    state: State<'_, AppState>,
    link: String,
    title: String,
    author: String,
    indices: Vec<usize>,
) -> Result<ConvertResult, String> {
    let cfg = state.settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let agent = state.http.clone();
    let progress = state.progress.clone();
    let root = packs_root(&app)?;

    tauri::async_runtime::spawn_blocking(move || {
        let name = link::parse_pack_name(&link).map_err(|e| e.to_string())?;
        let author = if author.trim().is_empty() { "STIXK" } else { author.trim() };
        let custom_title = title.trim().to_string();

        let (pack_name, pack_title, converted) = match require_tg_source(&cfg)? {
            TgSource::Proxy(base) => {
                let inspected = proxy_inspect(&agent, &base, &name)?;
                let chosen: Vec<_> = if indices.is_empty() {
                    inspected.stickers.iter().cloned().collect()
                } else {
                    indices.iter().filter_map(|&i| inspected.stickers.get(i).cloned()).collect()
                };
                let results = par_map(&chosen, &progress, |st| {
                    let fid = if st.file_id.is_empty() { &st.preview_file_id } else { &st.file_id };
                    let raw = proxy_download_file(&agent, &base, fid)?;
                    let (webp, tray, is_anim) = match st.kind.as_str() {
                        "tgs" => {
                            let (w, t) = animated::tgs_to_wa(&raw).map_err(|e| e.to_string())?;
                            (w, t, true)
                        }
                        "webm" => {
                            let (w, t) = video::webm_to_wa(&raw).map_err(|e| e.to_string())?;
                            (w, t, true)
                        }
                        _ => {
                            let w = convert::static_to_wa(&raw).map_err(|e| e.to_string())?;
                            let t = convert::tray_png(&raw).map_err(|e| e.to_string())?;
                            (w, t, false)
                        }
                    };
                    Ok((webp, tray, st.emoji.clone(), is_anim))
                })?;
                (inspected.name, inspected.title, results)
            }
            TgSource::Direct(client) => {
                let set = client.get_sticker_set(&name).map_err(|e| e.to_string())?;
                let chosen: Vec<_> = if indices.is_empty() {
                    set.stickers.iter().collect()
                } else {
                    indices.iter().filter_map(|&i| set.stickers.get(i)).collect()
                };
                let results = par_map(&chosen, &progress, |st| {
                    let raw = client.download(&st.file_id).map_err(|e| e.to_string())?;
                    let emoji = st.emoji.clone().unwrap_or_default();
                    let (webp, tray, is_anim) = match st.kind() {
                        Kind::Static => {
                            let w = convert::static_to_wa(&raw).map_err(|e| e.to_string())?;
                            let t = convert::tray_png(&raw).map_err(|e| e.to_string())?;
                            (w, t, false)
                        }
                        Kind::Animated => {
                            let (w, t) = animated::tgs_to_wa(&raw).map_err(|e| e.to_string())?;
                            (w, t, true)
                        }
                        Kind::Video => {
                            let (w, t) = video::webm_to_wa(&raw).map_err(|e| e.to_string())?;
                            (w, t, true)
                        }
                    };
                    Ok((webp, tray, emoji, is_anim))
                })?;
                (set.name, set.title, results)
            }
        };

        let mut statics = Vec::new();
        let mut anims = Vec::new();
        for (webp, tray, emoji, is_anim) in converted {
            if is_anim {
                anims.push((webp, tray, emoji));
            } else {
                statics.push((webp, tray, emoji));
            }
        }
        let final_title = if custom_title.is_empty() { pack_title } else { custom_title };
        let base_id = if final_title.trim().is_empty() { &pack_name } else { &final_title };
        store_groups(&root, base_id, &final_title, author, statics, anims)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(rename_all = "snake_case")]
async fn convert_files_to_wa_local(
    app: AppHandle,
    state: State<'_, AppState>,
    title: String,
    author: String,
    files: Vec<FilePayload>,
) -> Result<ConvertResult, String> {
    let root = packs_root(&app)?;
    let progress = state.progress.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let title = if title.trim().is_empty() { "My Pack" } else { title.trim() };
        let author = if author.trim().is_empty() { "STIXK" } else { author.trim() };
        let converted = par_map(&files, &progress, |f| convert_any_to_wa(&f.name, &f.bytes))?;
        let mut statics = Vec::new();
        let mut anims = Vec::new();
        for (webp, tray, is_anim) in converted {
            if is_anim {
                anims.push((webp, tray, String::new()));
            } else {
                statics.push((webp, tray, String::new()));
            }
        }
        store_groups(&root, title, title, author, statics, anims)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn store_groups(
    root: &Path,
    base: &str,
    title: &str,
    author: &str,
    statics: Vec<(Vec<u8>, Vec<u8>, String)>,
    anims: Vec<(Vec<u8>, Vec<u8>, String)>,
) -> Result<ConvertResult, String> {
    let mut saved = Vec::new();
    let mut skipped = 0usize;

    for (group, is_anim, tag) in [(statics, false, ""), (anims, true, "_anim")] {
        if group.is_empty() {
            continue;
        }
        if group.len() < wa::MIN_PER_PACK {
            skipped += group.len();
            continue;
        }
        let chunks = split_wa_chunks(&group);
        let multi = chunks.len() > 1;
        for (idx, chunk) in chunks.into_iter().enumerate() {
            let ptitle = if multi {
                format!("{title} {}", idx + 1)
            } else {
                title.to_string()
            };
            let suffix = if multi { format!("{tag}_p{:02}", idx + 1) } else { tag.to_string() };
            let p = save_wa_pack(root, base, &suffix, &ptitle, author, is_anim, chunk)?;
            saved.push(p);
        }
    }

    if saved.is_empty() {
        return Err("WhatsApp requires at least 3 stickers per type (static or animated).".into());
    }
    let total_st: usize = saved.iter().map(|p| p.sticker_count).sum();
    let message = format!("Saved {} pack(s) ({total_st} stickers) to Library.", saved.len());
    Ok(ConvertResult { packs: saved, skipped, message })
}

#[tauri::command(rename_all = "snake_case")]
async fn convert_wa_to_tg_local(
    app: AppHandle,
    state: State<'_, AppState>,
    files: Vec<FilePayload>,
) -> Result<TgZipResult, String> {
    let out_dir = exports_root(&app)?;
    let progress = state.progress.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut inputs = Vec::new();
        let mut pack_name = "stixk_telegram".to_string();
        for f in files {
            let is_zip = f.bytes.starts_with(b"PK\x03\x04") || f.name.to_ascii_lowercase().ends_with(".wastickers");
            if is_zip {
                let ex = tg_out::extract_wastickers(&f.bytes).map_err(|e| e.to_string())?;
                if let Some(t) = ex.title.filter(|s| !s.is_empty()) {
                    pack_name = t;
                }
                for (_, b) in ex.stickers {
                    inputs.push(b);
                }
            } else {
                inputs.push(f.bytes);
            }
        }
        if inputs.is_empty() {
            return Err("No convertible stickers found.".into());
        }
        let stickers = par_map(&inputs, &progress, |b| tg_out::to_tg_sticker(b).map_err(|e| e.to_string()))?;
        let count = stickers.len();
        let zip_bytes = tg_out::pack_tg_zip(&pack_name, &stickers).map_err(|e| e.to_string())?;
        let fname = format!("{}-telegram.zip", sanitize_id(&pack_name, ""));
        let full = out_dir.join(&fname);
        fs::write(&full, zip_bytes).map_err(|e| e.to_string())?;
        Ok(TgZipResult {
            filename: fname,
            stickers: count,
            saved_path: Some(full.to_string_lossy().into_owned()),
            blob_url: None,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_query_params(url: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let Some((_, q)) = url.split_once('?') else { return map };
    let q = q.split('#').next().unwrap_or(q);
    for pair in q.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(url_decode(k), url_decode(v));
        }
    }
    map
}

fn parse_compact_indices(raw: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let p = part.trim();
        if let Some((a, b)) = p.split_once('-') {
            if let (Ok(s), Ok(e)) = (a.parse::<usize>(), b.parse::<usize>()) {
                let end = e.min(s.saturating_add(120));
                for idx in s..=end {
                    out.push(idx);
                }
            }
        } else if let Ok(v) = p.parse::<usize>() {
            out.push(v);
        }
    }
    out
}

fn allowed_sync_server(server: &str) -> bool {
    let s = server.trim();
    s.starts_with("https://")
        || s.starts_with("http://127.0.0.1")
        || s.starts_with("http://localhost")
        || s.starts_with("http://10.0.2.2")
}

fn save_extracted_wastickers(
    root: &Path,
    bytes: &[u8],
    fallback_title: &str,
    fallback_author: &str,
) -> Result<SavedPack, String> {
    let ex = tg_out::extract_wastickers(bytes).map_err(|e| e.to_string())?;
    let title = ex
        .title
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| if fallback_title.trim().is_empty() { "STIXK Pack".into() } else { fallback_title.trim().into() });
    let author = ex
        .author
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| if fallback_author.trim().is_empty() { "STIXK".into() } else { fallback_author.trim().into() });
    let tray = match ex.tray_png {
        Some(t) if !t.is_empty() => t,
        _ => convert::tray_png(&ex.stickers[0].1).map_err(|e| e.to_string())?,
    };
    let animated = ex.stickers.iter().any(|(_, b)| wa::is_animated_webp(b));
    let items: Vec<(Vec<u8>, Vec<u8>, String)> = ex
        .stickers
        .into_iter()
        .map(|(_, webp)| (webp, tray.clone(), String::new()))
        .collect();
    save_wa_pack(root, &title, "_web", &title, &author, animated, &items)
}

#[tauri::command(rename_all = "snake_case")]
async fn import_synced_pack_from_web(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
) -> Result<SavedPack, String> {
    let cfg = state.settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let agent = state.http.clone();
    let progress = state.progress.clone();
    let root = packs_root(&app)?;

    tauri::async_runtime::spawn_blocking(move || {
        let params = parse_query_params(&url);
        let sync_id = params.get("id").map(|s| s.trim()).unwrap_or("");
        let server = params
            .get("server")
            .map(|s| s.trim().trim_end_matches('/'))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| cfg.server_url.trim().trim_end_matches('/'));
        let title_hint = params.get("title").cloned().unwrap_or_default();
        let author_hint = params
            .get("author")
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| if cfg.default_author.trim().is_empty() { "STIXK".into() } else { cfg.default_author.clone() });

        // Fast path: download the already-converted .wastickers directly from web server (<1s, zero re-encoding).
        if !sync_id.is_empty()
            && sync_id.len() <= 64
            && sync_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            && allowed_sync_server(server)
        {
            if let Ok(resp) = agent.get(&format!("{server}/api/packs/{sync_id}/download")).call() {
                let mut buf = Vec::new();
                if resp.into_reader().take(25 * 1024 * 1024).read_to_end(&mut buf).is_ok() && !buf.is_empty() {
                    return save_extracted_wastickers(&root, &buf, &title_hint, &author_hint);
                }
            }
        }

        // Resilient fallback if server cache recycled on serverless: re-convert that exact TG pack slice locally.
        if let Some(tg_link) = params.get("link").filter(|s| !s.trim().is_empty()) {
            let idxs = params.get("indices").map(|s| parse_compact_indices(s)).unwrap_or_default();
            let base_srv = if allowed_sync_server(server) { server.to_string() } else { cfg.server_url.trim().trim_end_matches('/').to_string() };
            let name = link::parse_pack_name(tg_link).map_err(|e| e.to_string())?;
            let inspected = proxy_inspect(&agent, &base_srv, &name)?;
            let chosen: Vec<_> = if idxs.is_empty() {
                inspected.stickers.iter().take(wa::MAX_PER_PACK).cloned().collect()
            } else {
                idxs.iter().filter_map(|&i| inspected.stickers.get(i).cloned()).collect()
            };
            if chosen.len() < wa::MIN_PER_PACK {
                return Err("Synced pack has fewer than 3 stickers.".into());
            }
            let converted = par_map(&chosen, &progress, |st| {
                let fid = if st.file_id.is_empty() { &st.preview_file_id } else { &st.file_id };
                let raw = proxy_download_file(&agent, &base_srv, fid)?;
                let (webp, tray, is_anim) = match st.kind.as_str() {
                    "tgs" => {
                        let (w, t) = animated::tgs_to_wa(&raw).map_err(|e| e.to_string())?;
                        (w, t, true)
                    }
                    "webm" => {
                        let (w, t) = video::webm_to_wa(&raw).map_err(|e| e.to_string())?;
                        (w, t, true)
                    }
                    _ => {
                        let w = convert::static_to_wa(&raw).map_err(|e| e.to_string())?;
                        let t = convert::tray_png(&raw).map_err(|e| e.to_string())?;
                        (w, t, false)
                    }
                };
                Ok((webp, tray, st.emoji.clone(), is_anim))
            })?;
            let animated = converted.iter().any(|(_, _, _, a)| *a);
            let final_title = if title_hint.trim().is_empty() { inspected.title } else { title_hint };
            let items: Vec<_> = converted.into_iter().map(|(w, t, e, _)| (w, t, e)).collect();
            return save_wa_pack(&root, &final_title, "_web", &final_title, &author_hint, animated, &items);
        }

        Err("Synced pack expired on server. Please convert again on the STIXK website.".into())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command(rename_all = "snake_case")]
async fn get_pack_for_whatsapp(app: AppHandle, id: String) -> Result<SavedPack, String> {
    if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        return Err("Invalid pack ID".into());
    }
    let dir = packs_root(&app)?.join(&id);
    tauri::async_runtime::spawn_blocking(move || {
        read_saved_pack(&dir).ok_or_else(|| "Pack not found in local storage.".into())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let initial = load_settings_disk(app.handle());
            app.manage(AppState {
                settings: Mutex::new(initial),
                http: build_http_agent(),
                progress: Arc::new(ProgressTracker::new()),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            get_convert_progress,
            save_settings,
            list_saved_packs,
            delete_saved_pack,
            export_pack_wastickers,
            inspect_telegram_pack,
            fetch_telegram_preview,
            convert_tg_pack_local,
            convert_files_to_wa_local,
            convert_wa_to_tg_local,
            import_synced_pack_from_web,
            get_pack_for_whatsapp,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run STIXK app");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_wa_chunks_balances_tail_above_min_3() {
        let lens = |n: usize| -> Vec<usize> {
            let v: Vec<usize> = (0..n).collect();
            split_wa_chunks(&v).into_iter().map(|c| c.len()).collect()
        };
        assert_eq!(lens(3), vec![3]);
        assert_eq!(lens(30), vec![30]);
        assert_eq!(lens(31), vec![28, 3]);
        assert_eq!(lens(32), vec![29, 3]);
        assert_eq!(lens(33), vec![30, 3]);
        assert_eq!(lens(34), vec![30, 4]);
        assert_eq!(lens(60), vec![30, 30]);
        assert_eq!(lens(61), vec![30, 28, 3]);
        assert_eq!(lens(62), vec![30, 29, 3]);
    }

    #[test]
    fn sanitize_id_multi_pack_suffixes_are_distinct() {
        let a = sanitize_id("HotCherry", "_anim_p01");
        let b = sanitize_id("HotCherry", "_anim_p02");
        assert_ne!(a, b);
        assert!(a.len() <= 64 && b.len() <= 64);
    }

    #[test]
    fn parses_deep_link_query_and_ranges() {
        let q = parse_query_params(
            "stixk://import?id=pk_abc123&server=https%3A%2F%2Fstixk.vercel.app&title=My%20Pack%201&indices=0-2,5",
        );
        assert_eq!(q.get("id").map(String::as_str), Some("pk_abc123"));
        assert_eq!(q.get("server").map(String::as_str), Some("https://stixk.vercel.app"));
        assert_eq!(q.get("title").map(String::as_str), Some("My Pack 1"));
        assert_eq!(parse_compact_indices(q.get("indices").unwrap()), vec![0, 1, 2, 5]);
    }
}

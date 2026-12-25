//! Thin web-sys HTTP client + Android deep-link sync launcher for STIXK Web.

use serde::{Deserialize, Serialize};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, FormData, Headers, HtmlAnchorElement, Request, RequestInit, Response, Url};

pub const LATEST_RELEASE_URL: &str = "https://github.com/Rifgz24/STIXK/releases/latest";

#[derive(Debug, Clone, Deserialize)]
pub struct InspectCounts {
    pub static_count: usize,
    pub animated_count: usize,
    pub video_count: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InspectSticker {
    pub index: usize,
    pub preview_file_id: String,
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InspectResp {
    pub name: String,
    pub title: String,
    pub total: usize,
    pub counts: InspectCounts,
    pub stickers: Vec<InspectSticker>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WebReadyPack {
    pub id: String,
    pub title: String,
    pub author: String,
    pub sticker_count: usize,
    pub animated: bool,
    pub tray_data_url: String,
    pub filename: String,
    pub download_url: String,
    pub tg_link: Option<String>,
    pub tg_indices: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConvertPacksResp {
    pub packs: Vec<WebReadyPack>,
    pub skipped: usize,
    pub batch_download_url: Option<String>,
    pub batch_filename: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DownloadOutcome {
    pub filename: String,
    pub blob_url: String,
    pub stickers: usize,
}

#[derive(Serialize)]
struct InspectReq<'a> {
    link: &'a str,
}

#[derive(Serialize)]
struct TgToWaReq<'a> {
    link: &'a str,
    title: &'a str,
    author: &'a str,
    indices: &'a [usize],
}

#[derive(Deserialize)]
struct ErrBody {
    error: String,
}

fn window() -> Result<web_sys::Window, String> {
    web_sys::window().ok_or_else(|| "Browser window is unavailable.".into())
}

async fn send(req: &Request) -> Result<Response, String> {
    let resp_val = JsFuture::from(window()?.fetch_with_request(req))
        .await
        .map_err(|_| "Failed to reach the STIXK server. Please try again.".to_string())?;
    resp_val.dyn_into::<Response>().map_err(|_| "Invalid fetch response.".into())
}

async fn extract_error(resp: &Response) -> String {
    if let Ok(p) = resp.text() {
        if let Ok(v) = JsFuture::from(p).await {
            if let Some(txt) = v.as_string() {
                if let Ok(parsed) = serde_json::from_str::<ErrBody>(&txt) {
                    return parsed.error;
                }
                if !txt.trim().is_empty() {
                    return txt;
                }
            }
        }
    }
    format!("Request failed with HTTP status {}.", resp.status())
}

pub async fn inspect_telegram_pack(link: &str) -> Result<InspectResp, String> {
    let body = serde_json::to_string(&InspectReq { link }).map_err(|e| e.to_string())?;
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&wasm_bindgen::JsValue::from_str(&body));
    let headers = Headers::new().map_err(|_| "header error")?;
    headers.set("Content-Type", "application/json").map_err(|_| "header error")?;
    opts.set_headers(&headers);

    let req = Request::new_with_str_and_init("/api/tg/inspect", &opts).map_err(|_| "request error")?;
    let resp = send(&req).await?;
    if !resp.ok() {
        return Err(extract_error(&resp).await);
    }
    let text_val = JsFuture::from(resp.text().map_err(|_| "read error")?)
        .await
        .map_err(|_| "read error")?;
    let text = text_val.as_string().unwrap_or_default();
    serde_json::from_str(&text).map_err(|e| format!("Unexpected server response: {e}"))
}

pub async fn convert_tg_to_wa_packs(
    link: &str,
    title: &str,
    author: &str,
    indices: &[usize],
) -> Result<ConvertPacksResp, String> {
    let body = serde_json::to_string(&TgToWaReq { link, title, author, indices }).map_err(|e| e.to_string())?;
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&wasm_bindgen::JsValue::from_str(&body));
    let headers = Headers::new().map_err(|_| "header error")?;
    headers.set("Content-Type", "application/json").map_err(|_| "header error")?;
    opts.set_headers(&headers);

    let req = Request::new_with_str_and_init("/api/convert/tg-to-wa-packs", &opts).map_err(|_| "request error")?;
    let resp = send(&req).await?;
    if !resp.ok() {
        return Err(extract_error(&resp).await);
    }
    let text = JsFuture::from(resp.text().map_err(|_| "read error")?)
        .await
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default();
    serde_json::from_str(&text).map_err(|e| format!("Unexpected server response: {e}"))
}

pub async fn convert_files_to_wa_packs(
    title: &str,
    author: &str,
    files: &[web_sys::File],
) -> Result<ConvertPacksResp, String> {
    let fd = FormData::new().map_err(|_| "FormData error")?;
    fd.append_with_str("title", title).map_err(|_| "title error")?;
    fd.append_with_str("author", author).map_err(|_| "author error")?;
    for f in files {
        fd.append_with_blob_and_filename("files", f, &f.name()).map_err(|_| "file error")?;
    }
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&fd);

    let req = Request::new_with_str_and_init("/api/convert/files-to-wa-packs", &opts).map_err(|_| "request error")?;
    let resp = send(&req).await?;
    if !resp.ok() {
        return Err(extract_error(&resp).await);
    }
    let text = JsFuture::from(resp.text().map_err(|_| "read error")?)
        .await
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default();
    serde_json::from_str(&text).map_err(|e| format!("Unexpected server response: {e}"))
}

pub async fn convert_wa_to_tg(files: &[web_sys::File]) -> Result<DownloadOutcome, String> {
    let fd = FormData::new().map_err(|_| "FormData error")?;
    for f in files {
        fd.append_with_blob_and_filename("files", f, &f.name()).map_err(|_| "file error")?;
    }
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&fd);

    let req = Request::new_with_str_and_init("/api/convert/wa-to-tg", &opts).map_err(|_| "request error")?;
    let resp = send(&req).await?;
    if !resp.ok() {
        return Err(extract_error(&resp).await);
    }
    let h = resp.headers();
    let header_str = |k: &str| h.get(k).ok().flatten().filter(|s| !s.is_empty());
    let filename = header_str("x-stixk-filename").unwrap_or_else(|| "stixk-telegram.zip".to_string());
    let stickers = header_str("x-stixk-stickers").and_then(|s| s.parse().ok()).unwrap_or(0);

    let blob_val = JsFuture::from(resp.blob().map_err(|_| "blob error")?)
        .await
        .map_err(|_| "blob error")?;
    let blob: Blob = blob_val.dyn_into().map_err(|_| "blob error")?;
    let blob_url = Url::create_object_url_with_blob(&blob).map_err(|_| "url error")?;
    trigger_download(&blob_url, &filename);
    Ok(DownloadOutcome { filename, blob_url, stickers })
}

pub fn trigger_download(blob_url: &str, filename: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Ok(el) = doc.create_element("a") else { return };
    let Ok(a) = el.dyn_into::<HtmlAnchorElement>() else { return };
    a.set_href(blob_url);
    a.set_download(filename);
    a.click();
}

fn enc(s: &str) -> String {
    js_sys::encode_uri_component(s).as_string().unwrap_or_default()
}

pub enum LaunchResult {
    AndroidSyncTriggered,
    RedirectedToRelease,
}

/// Detects Android STIXK app via `intent://` (Chrome) or `stixk://` + visibility fallback (Firefox).
/// If installed, opens STIXK to sync & immediately add the pack to WhatsApp.
/// If not installed (or on non-Android), redirects straight to the latest GitHub Release.
pub fn launch_add_to_whatsapp(pack: &WebReadyPack) -> LaunchResult {
    let Some(win) = web_sys::window() else {
        return LaunchResult::RedirectedToRelease;
    };
    let ua = win.navigator().user_agent().unwrap_or_default().to_ascii_lowercase();
    let is_android = ua.contains("android");
    let is_firefox = ua.contains("firefox") || ua.contains("fxios");

    let origin = win.location().origin().unwrap_or_else(|_| "https://stixk.vercel.app".into());
    let mut query = format!(
        "id={}&server={}&title={}&author={}",
        enc(&pack.id),
        enc(&origin),
        enc(&pack.title),
        enc(&pack.author),
    );
    if let Some(ref link) = pack.tg_link {
        query.push_str(&format!("&link={}", enc(link)));
    }
    if let Some(ref idxs) = pack.tg_indices {
        query.push_str(&format!("&indices={}", enc(idxs)));
    }

    if is_android && !is_firefox {
        // Android Chrome / Chromium natively resolves com.rifgz.stixk or falls back straight to latest release.
        let fallback = enc(LATEST_RELEASE_URL);
        let intent_uri = format!(
            "intent://import?{query}#Intent;scheme=stixk;package=com.rifgz.stixk;S.browser_fallback_url={fallback};end"
        );
        let _ = win.location().set_href(&intent_uri);
        LaunchResult::AndroidSyncTriggered
    } else if is_android {
        // Non-Chromium Android browser fallback: launch custom scheme and redirect to latest release if still visible.
        let deep_uri = format!("stixk://import?{query}");
        let _ = win.location().set_href(&deep_uri);
        let win_clone = win.clone();
        let cb = wasm_bindgen::closure::Closure::once(move || {
            let visible = win_clone
                .document()
                .map(|d| d.visibility_state() == web_sys::VisibilityState::Visible)
                .unwrap_or(true);
            if visible {
                let _ = win_clone.location().set_href(LATEST_RELEASE_URL);
            }
        });
        let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            1600,
        );
        cb.forget();
        LaunchResult::AndroidSyncTriggered
    } else {
        // Desktop / iOS: STIXK APK cannot be installed natively -> open latest GitHub Release.
        let _ = win.open_with_url_and_target(LATEST_RELEASE_URL, "_blank");
        LaunchResult::RedirectedToRelease
    }
}

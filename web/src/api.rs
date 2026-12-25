//! Klien HTTP tipis berbasis web-sys untuk berbicara dengan backend stixk-server.

use serde::{Deserialize, Serialize};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, FormData, Headers, HtmlAnchorElement, Request, RequestInit, Response, Url};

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

#[derive(Debug, Clone)]
pub struct DownloadOutcome {
    pub filename: String,
    pub blob_url: String,
    pub packs: usize,
    pub stickers: usize,
    pub skipped: usize,
}

#[derive(Serialize)]
struct InspectReq<'a> {
    link: &'a str,
}

#[derive(Serialize)]
struct TgToWaReq<'a> {
    link: &'a str,
    author: &'a str,
    indices: &'a [usize],
}

#[derive(Deserialize)]
struct ErrBody {
    error: String,
}

fn window() -> Result<web_sys::Window, String> {
    web_sys::window().ok_or_else(|| "browser window tidak tersedia".into())
}

async fn send(req: &Request) -> Result<Response, String> {
    let resp_val = JsFuture::from(window()?.fetch_with_request(req))
        .await
        .map_err(|_| "Gagal terhubung ke server STIXK. Pastikan stixk-server sedang berjalan.".to_string())?;
    resp_val.dyn_into::<Response>().map_err(|_| "respons fetch tidak valid".into())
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
    format!("Permintaan gagal dengan status HTTP {}.", resp.status())
}

pub async fn inspect_telegram_pack(link: &str) -> Result<InspectResp, String> {
    let body = serde_json::to_string(&InspectReq { link }).map_err(|e| e.to_string())?;
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&wasm_bindgen::JsValue::from_str(&body));
    let headers = Headers::new().map_err(|_| "gagal buat header")?;
    headers.set("Content-Type", "application/json").map_err(|_| "gagal set header")?;
    opts.set_headers(&headers);

    let req = Request::new_with_str_and_init("/api/tg/inspect", &opts).map_err(|_| "gagal buat request")?;
    let resp = send(&req).await?;
    if !resp.ok() {
        return Err(extract_error(&resp).await);
    }
    let text_val = JsFuture::from(resp.text().map_err(|_| "gagal baca respons")?)
        .await
        .map_err(|_| "gagal baca respons")?;
    let text = text_val.as_string().unwrap_or_default();
    serde_json::from_str(&text).map_err(|e| format!("Format respons server tidak dikenali: {e}"))
}

async fn parse_download(resp: Response, fallback_name: &str) -> Result<DownloadOutcome, String> {
    if !resp.ok() {
        return Err(extract_error(&resp).await);
    }
    let h = resp.headers();
    let header_str = |k: &str| h.get(k).ok().flatten().filter(|s| !s.is_empty());
    let filename = header_str("x-stixk-filename").unwrap_or_else(|| fallback_name.to_string());
    let packs = header_str("x-stixk-packs").and_then(|s| s.parse().ok()).unwrap_or(1);
    let stickers = header_str("x-stixk-stickers").and_then(|s| s.parse().ok()).unwrap_or(0);
    let skipped = header_str("x-stixk-skipped").and_then(|s| s.parse().ok()).unwrap_or(0);

    let blob_val = JsFuture::from(resp.blob().map_err(|_| "gagal baca file unduhan")?)
        .await
        .map_err(|_| "gagal baca file unduhan")?;
    let blob: Blob = blob_val.dyn_into().map_err(|_| "blob tidak valid")?;
    let blob_url = Url::create_object_url_with_blob(&blob).map_err(|_| "gagal buat tautan unduhan")?;

    trigger_download(&blob_url, &filename);
    Ok(DownloadOutcome { filename, blob_url, packs, stickers, skipped })
}

pub fn trigger_download(blob_url: &str, filename: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Ok(el) = doc.create_element("a") else { return };
    let Ok(a) = el.dyn_into::<HtmlAnchorElement>() else { return };
    a.set_href(blob_url);
    a.set_download(filename);
    a.click();
}

pub async fn convert_tg_to_wa(link: &str, author: &str, indices: &[usize]) -> Result<DownloadOutcome, String> {
    let body = serde_json::to_string(&TgToWaReq { link, author, indices }).map_err(|e| e.to_string())?;
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&wasm_bindgen::JsValue::from_str(&body));
    let headers = Headers::new().map_err(|_| "gagal buat header")?;
    headers.set("Content-Type", "application/json").map_err(|_| "gagal set header")?;
    opts.set_headers(&headers);

    let req = Request::new_with_str_and_init("/api/convert/tg-to-wa", &opts).map_err(|_| "gagal buat request")?;
    let resp = send(&req).await?;
    parse_download(resp, "stixk.wastickers").await
}

pub async fn convert_files_to_wa(title: &str, author: &str, files: &[web_sys::File]) -> Result<DownloadOutcome, String> {
    let fd = FormData::new().map_err(|_| "gagal buat FormData")?;
    fd.append_with_str("title", title).map_err(|_| "gagal isi judul")?;
    fd.append_with_str("author", author).map_err(|_| "gagal isi pembuat")?;
    for f in files {
        fd.append_with_blob_and_filename("files", f, &f.name())
            .map_err(|_| "gagal lampirkan file")?;
    }
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&fd);

    let req = Request::new_with_str_and_init("/api/convert/files-to-wa", &opts).map_err(|_| "gagal buat request")?;
    let resp = send(&req).await?;
    parse_download(resp, "stixk.wastickers").await
}

pub async fn convert_wa_to_tg(files: &[web_sys::File]) -> Result<DownloadOutcome, String> {
    let fd = FormData::new().map_err(|_| "gagal buat FormData")?;
    for f in files {
        fd.append_with_blob_and_filename("files", f, &f.name())
            .map_err(|_| "gagal lampirkan file")?;
    }
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&fd);

    let req = Request::new_with_str_and_init("/api/convert/wa-to-tg", &opts).map_err(|_| "gagal buat request")?;
    let resp = send(&req).await?;
    parse_download(resp, "stixk-telegram.zip").await
}

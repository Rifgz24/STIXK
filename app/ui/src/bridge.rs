//! Bridge IPC Tauri 2 (native Android) dengan fallback otomatis ke HTTP API lokal saat pratinjau di browser.

use serde::{Deserialize, Serialize};
use wasm_bindgen::{prelude::*, JsCast};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, FormData, Headers, HtmlAnchorElement, Request, RequestInit, Response, Url};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct InspectCounts {
    pub static_count: usize,
    pub animated_count: usize,
    pub video_count: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct InspectSticker {
    pub index: usize,
    pub preview_file_id: String,
    pub kind: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct InspectResp {
    pub name: String,
    pub title: String,
    pub total: usize,
    pub counts: InspectCounts,
    pub stickers: Vec<InspectSticker>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SavedPack {
    pub id: String,
    pub title: String,
    pub author: String,
    pub sticker_count: usize,
    pub animated: bool,
    pub tray_data_url: String,
    pub wastickers_path: Option<String>,
}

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
            server_url: String::new(),
            default_author: "STIXK".into(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ConvertResult {
    pub packs: Vec<SavedPack>,
    pub skipped: usize,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TgZipResult {
    pub filename: String,
    pub stickers: usize,
    pub saved_path: Option<String>,
    pub blob_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct ProgressSnapshot {
    pub done: usize,
    pub total: usize,
    pub active: bool,
}

#[derive(Serialize)]
struct FilePayload {
    name: String,
    bytes: Vec<u8>,
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI_INTERNALS__"], js_name = invoke, catch)]
    async fn tauri_invoke_raw(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "StixkAndroid"], js_name = addPackToWhatsApp, catch)]
    fn android_add_pack(pack_id: &str, pack_title: &str) -> Result<String, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "StixkAndroid"], js_name = shareFile, catch)]
    fn android_share_file(file_path: &str, mime_type: &str) -> Result<String, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "StixkAndroid"], js_name = startBackgroundConvert, catch)]
    fn android_start_bg(title: &str, total: i32) -> Result<(), JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "StixkAndroid"], js_name = updateBackgroundConvert, catch)]
    fn android_update_bg(title: &str, done: i32, total: i32) -> Result<(), JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "StixkAndroid"], js_name = stopBackgroundConvert, catch)]
    fn android_stop_bg() -> Result<(), JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "StixkAndroid"], js_name = consumePendingImportUrl, catch)]
    fn android_consume_import_url() -> Result<String, JsValue>;
}

pub fn consume_pending_import_url() -> Option<String> {
    if !has_android_bridge() {
        return None;
    }
    android_consume_import_url()
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub async fn import_synced_pack_from_web(url: &str) -> Result<SavedPack, String> {
    if is_tauri() {
        #[derive(Serialize)]
        struct Args<'a> {
            url: &'a str,
        }
        return tauri_call::<_, SavedPack>("import_synced_pack_from_web", &Args { url }).await;
    }
    Err("Web-to-APK sync only runs inside the STIXK Android app.".into())
}

pub fn start_bg_convert(title: &str, total: usize) {
    if has_android_bridge() {
        let _ = android_start_bg(title, total as i32);
    }
}

pub fn update_bg_convert(title: &str, done: usize, total: usize) {
    if has_android_bridge() {
        let _ = android_update_bg(title, done as i32, total as i32);
    }
}

pub fn stop_bg_convert() {
    if has_android_bridge() {
        let _ = android_stop_bg();
    }
}

fn has_android_bridge() -> bool {
    let Some(win) = web_sys::window() else { return false };
    js_sys::Reflect::get(&win, &JsValue::from_str("StixkAndroid"))
        .map(|v| !v.is_undefined() && !v.is_null())
        .unwrap_or(false)
}

fn parse_android_reply(raw: Result<String, JsValue>) -> Result<String, String> {
    let s = raw.map_err(|_| "Gagal memanggil bridge Android.".to_string())?;
    let v: serde_json::Value = serde_json::from_str(&s).map_err(|e| e.to_string())?;
    if v.get("ok").and_then(|b| b.as_bool()) == Some(true) {
        Ok(v.get("message").and_then(|m| m.as_str()).unwrap_or("Berhasil.").to_string())
    } else {
        Err(v.get("error").and_then(|m| m.as_str()).unwrap_or("Operasi Android gagal.").to_string())
    }
}

pub fn is_tauri() -> bool {
    let Some(win) = web_sys::window() else { return false };
    js_sys::Reflect::get(&win, &JsValue::from_str("__TAURI_INTERNALS__"))
        .map(|v| !v.is_undefined() && !v.is_null())
        .unwrap_or(false)
}

async fn tauri_call<A: Serialize, R: for<'de> Deserialize<'de>>(cmd: &str, args: &A) -> Result<R, String> {
    let js_args = serde_json::to_string(args)
        .and_then(|s| Ok(js_sys::JSON::parse(&s).map_err(|_| "json").unwrap()))
        .map_err(|e| e.to_string())?;
    let val = tauri_invoke_raw(cmd, js_args).await.map_err(|e| {
        e.as_string()
            .or_else(|| js_sys::JSON::stringify(&e).ok().and_then(|s| s.as_string()))
            .unwrap_or_else(|| "Perintah native gagal dijalankan.".into())
    })?;
    let json = js_sys::JSON::stringify(&val)
        .map_err(|_| "respons native tidak valid")?
        .as_string()
        .unwrap_or_default();
    serde_json::from_str(&json).map_err(|e| format!("Decode respons native gagal: {e}"))
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

pub async fn get_convert_progress() -> ProgressSnapshot {
    if is_tauri() {
        #[derive(Serialize)]
        struct Empty {}
        if let Ok(p) = tauri_call::<_, ProgressSnapshot>("get_convert_progress", &Empty {}).await {
            return p;
        }
    }
    ProgressSnapshot::default()
}

pub async fn sleep_ms(ms: i32) {
    let p = js_sys::Promise::new(&mut |resolve, _| {
        if let Some(win) = web_sys::window() {
            let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = JsFuture::from(p).await;
}

pub async fn get_settings() -> AppSettings {
    if is_tauri() {
        #[derive(Serialize)]
        struct Empty {}
        if let Ok(s) = tauri_call::<_, AppSettings>("get_settings", &Empty {}).await {
            return s;
        }
    }
    storage()
        .and_then(|s| s.get_item("stixk-app-settings").ok().flatten())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub async fn save_settings(settings: &AppSettings) -> Result<(), String> {
    if is_tauri() {
        #[derive(Serialize)]
        struct Args<'a> {
            settings: &'a AppSettings,
        }
        tauri_call::<_, serde_json::Value>("save_settings", &Args { settings }).await?;
        return Ok(());
    }
    if let Some(st) = storage() {
        let raw = serde_json::to_string(settings).map_err(|e| e.to_string())?;
        let _ = st.set_item("stixk-app-settings", &raw);
    }
    Ok(())
}

pub async fn list_saved_packs() -> Vec<SavedPack> {
    if is_tauri() {
        #[derive(Serialize)]
        struct Empty {}
        if let Ok(list) = tauri_call::<_, Vec<SavedPack>>("list_saved_packs", &Empty {}).await {
            return list;
        }
        return Vec::new();
    }
    storage()
        .and_then(|s| s.get_item("stixk-app-packs").ok().flatten())
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn persist_browser_packs(packs: &[SavedPack]) {
    if let Some(st) = storage() {
        if let Ok(raw) = serde_json::to_string(packs) {
            let _ = st.set_item("stixk-app-packs", &raw);
        }
    }
}

pub async fn delete_saved_pack(id: &str) -> Result<(), String> {
    if is_tauri() {
        #[derive(Serialize)]
        struct Args<'a> {
            id: &'a str,
        }
        tauri_call::<_, serde_json::Value>("delete_saved_pack", &Args { id }).await?;
        return Ok(());
    }
    let mut cur = list_saved_packs().await;
    cur.retain(|p| p.id != id);
    persist_browser_packs(&cur);
    Ok(())
}

pub async fn import_to_whatsapp(pack_id: &str) -> Result<String, String> {
    if is_tauri() {
        #[derive(Serialize)]
        struct Args<'a> {
            id: &'a str,
        }
        let pack = tauri_call::<_, SavedPack>("get_pack_for_whatsapp", &Args { id: pack_id }).await?;
        if has_android_bridge() {
            return parse_android_reply(android_add_pack(&pack.id, &pack.title));
        }
        return Err("Bridge Android hanya tersedia saat dijalankan sebagai APK di HP Android.".into());
    }
    Err("Impor langsung ke WhatsApp hanya berjalan di APK Android (bukan pratinjau browser).".into())
}

pub async fn export_wastickers(pack_id: &str) -> Result<String, String> {
    if is_tauri() {
        #[derive(Serialize)]
        struct Args<'a> {
            id: &'a str,
        }
        let path = tauri_call::<_, String>("export_pack_wastickers", &Args { id: pack_id }).await?;
        if has_android_bridge() {
            return parse_android_reply(android_share_file(&path, "application/octet-stream"));
        }
        return Ok(format!("File .wastickers disimpan di {path}"));
    }
    Err("Ekspor file lokal berjalan di APK Android; di web gunakan tombol unduh langsung.".into())
}

pub async fn inspect_telegram(link: &str) -> Result<InspectResp, String> {
    if is_tauri() {
        #[derive(Serialize)]
        struct Args<'a> {
            link: &'a str,
        }
        return tauri_call::<_, InspectResp>("inspect_telegram_pack", &Args { link }).await;
    }
    let body = serde_json::to_string(&serde_json::json!({ "link": link })).map_err(|e| e.to_string())?;
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&JsValue::from_str(&body));
    let h = Headers::new().map_err(|_| "header err")?;
    let _ = h.set("Content-Type", "application/json");
    opts.set_headers(&h);
    let req = Request::new_with_str_and_init("/api/tg/inspect", &opts).map_err(|_| "req err")?;
    let resp = fetch_send(&req).await?;
    if !resp.ok() {
        return Err(read_err(&resp).await);
    }
    let txt = JsFuture::from(resp.text().map_err(|_| "read err")?)
        .await
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default();
    serde_json::from_str(&txt).map_err(|e| e.to_string())
}

pub async fn preview_url(file_id: &str) -> String {
    if is_tauri() {
        #[derive(Serialize)]
        struct Args<'a> {
            file_id: &'a str,
        }
        if let Ok(data_url) = tauri_call::<_, String>("fetch_telegram_preview", &Args { file_id }).await {
            return data_url;
        }
    }
    format!("/api/tg/file/{file_id}")
}

pub async fn convert_tg_to_wa(link: &str, title: &str, author: &str, indices: &[usize]) -> Result<ConvertResult, String> {
    if is_tauri() {
        #[derive(Serialize)]
        struct Args<'a> {
            link: &'a str,
            title: &'a str,
            author: &'a str,
            indices: &'a [usize],
        }
        return tauri_call::<_, ConvertResult>(
            "convert_tg_pack_local",
            &Args { link, title, author, indices },
        )
        .await;
    }
    // Fallback browser preview via stixk-server
    let body = serde_json::to_string(&serde_json::json!({ "link": link, "author": author, "indices": indices }))
        .map_err(|e| e.to_string())?;
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&JsValue::from_str(&body));
    let h = Headers::new().map_err(|_| "header err")?;
    let _ = h.set("Content-Type", "application/json");
    opts.set_headers(&h);
    let req = Request::new_with_str_and_init("/api/convert/tg-to-wa", &opts).map_err(|_| "req err")?;
    let resp = fetch_send(&req).await?;
    if !resp.ok() {
        return Err(read_err(&resp).await);
    }
    let fname = resp
        .headers()
        .get("x-stixk-filename")
        .ok()
        .flatten()
        .unwrap_or_else(|| format!("{link}.wastickers"));
    let count = resp
        .headers()
        .get("x-stixk-stickers")
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(indices.len());
    let blob: Blob = JsFuture::from(resp.blob().map_err(|_| "blob err")?)
        .await
        .map_err(|_| "blob err")?
        .dyn_into()
        .map_err(|_| "blob cast")?;
    let url = Url::create_object_url_with_blob(&blob).map_err(|_| "url err")?;
    trigger_download(&url, &fname);

    let saved = SavedPack {
        id: format!("preview-{link}"),
        title: link.to_string(),
        author: author.to_string(),
        sticker_count: count,
        animated: false,
        tray_data_url: "/stixk-icon.svg".into(),
        wastickers_path: Some(fname.clone()),
    };
    let mut cur = list_saved_packs().await;
    cur.retain(|p| p.id != saved.id);
    cur.insert(0, saved.clone());
    persist_browser_packs(&cur);

    Ok(ConvertResult {
        packs: vec![saved],
        skipped: 0,
        message: format!("Tersimpan & diunduh: {fname} ({count} stiker)"),
    })
}

async fn read_file_bytes(f: &web_sys::File) -> Result<Vec<u8>, String> {
    let ab = JsFuture::from(f.array_buffer())
        .await
        .map_err(|_| format!("Gagal baca file {}", f.name()))?;
    let arr = js_sys::Uint8Array::new(&ab);
    Ok(arr.to_vec())
}

pub async fn convert_files_to_wa(title: &str, author: &str, files: &[web_sys::File]) -> Result<ConvertResult, String> {
    if is_tauri() {
        let mut payloads = Vec::with_capacity(files.len());
        for f in files {
            payloads.push(FilePayload { name: f.name(), bytes: read_file_bytes(f).await? });
        }
        #[derive(Serialize)]
        struct Args<'a> {
            title: &'a str,
            author: &'a str,
            files: Vec<FilePayload>,
        }
        return tauri_call::<_, ConvertResult>(
            "convert_files_to_wa_local",
            &Args { title, author, files: payloads },
        )
        .await;
    }
    let fd = FormData::new().map_err(|_| "fd err")?;
    let _ = fd.append_with_str("title", title);
    let _ = fd.append_with_str("author", author);
    for f in files {
        let _ = fd.append_with_blob_and_filename("files", f, &f.name());
    }
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&fd);
    let req = Request::new_with_str_and_init("/api/convert/files-to-wa", &opts).map_err(|_| "req err")?;
    let resp = fetch_send(&req).await?;
    if !resp.ok() {
        return Err(read_err(&resp).await);
    }
    let fname = resp
        .headers()
        .get("x-stixk-filename")
        .ok()
        .flatten()
        .unwrap_or_else(|| "stixk.wastickers".into());
    let blob: Blob = JsFuture::from(resp.blob().map_err(|_| "blob")?)
        .await
        .map_err(|_| "blob")?
        .dyn_into()
        .map_err(|_| "blob")?;
    let url = Url::create_object_url_with_blob(&blob).map_err(|_| "url")?;
    trigger_download(&url, &fname);
    let saved = SavedPack {
        id: format!("upload-{title}"),
        title: title.to_string(),
        author: author.to_string(),
        sticker_count: files.len(),
        animated: false,
        tray_data_url: "/stixk-icon.svg".into(),
        wastickers_path: Some(fname.clone()),
    };
    Ok(ConvertResult { packs: vec![saved], skipped: 0, message: format!("Berhasil membuat {fname}") })
}

pub async fn convert_wa_to_tg(files: &[web_sys::File]) -> Result<TgZipResult, String> {
    if is_tauri() {
        let mut payloads = Vec::with_capacity(files.len());
        for f in files {
            payloads.push(FilePayload { name: f.name(), bytes: read_file_bytes(f).await? });
        }
        #[derive(Serialize)]
        struct Args {
            files: Vec<FilePayload>,
        }
        return tauri_call::<_, TgZipResult>("convert_wa_to_tg_local", &Args { files: payloads }).await;
    }
    let fd = FormData::new().map_err(|_| "fd err")?;
    for f in files {
        let _ = fd.append_with_blob_and_filename("files", f, &f.name());
    }
    let opts = RequestInit::new();
    opts.set_method("POST");
    opts.set_body(&fd);
    let req = Request::new_with_str_and_init("/api/convert/wa-to-tg", &opts).map_err(|_| "req err")?;
    let resp = fetch_send(&req).await?;
    if !resp.ok() {
        return Err(read_err(&resp).await);
    }
    let fname = resp
        .headers()
        .get("x-stixk-filename")
        .ok()
        .flatten()
        .unwrap_or_else(|| "stixk-telegram.zip".into());
    let stickers = resp
        .headers()
        .get("x-stixk-stickers")
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(files.len());
    let blob: Blob = JsFuture::from(resp.blob().map_err(|_| "blob")?)
        .await
        .map_err(|_| "blob")?
        .dyn_into()
        .map_err(|_| "blob")?;
    let url = Url::create_object_url_with_blob(&blob).map_err(|_| "url")?;
    trigger_download(&url, &fname);
    Ok(TgZipResult { filename: fname, stickers, saved_path: None, blob_url: Some(url) })
}

async fn fetch_send(req: &Request) -> Result<Response, String> {
    let win = web_sys::window().ok_or_else(|| "window tidak tersedia".to_string())?;
    let v = JsFuture::from(win.fetch_with_request(req))
        .await
        .map_err(|_| "Tidak bisa menghubungi server STIXK.".to_string())?;
    v.dyn_into::<Response>().map_err(|_| "respons tidak valid".into())
}

async fn read_err(resp: &Response) -> String {
    if let Ok(p) = resp.text() {
        if let Ok(v) = JsFuture::from(p).await {
            if let Some(t) = v.as_string() {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&t) {
                    if let Some(m) = val.get("error").and_then(|x| x.as_str()) {
                        return m.to_string();
                    }
                }
                if !t.trim().is_empty() {
                    return t;
                }
            }
        }
    }
    format!("Gagal dengan status HTTP {}.", resp.status())
}

fn trigger_download(url: &str, filename: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    let Ok(el) = doc.create_element("a") else { return };
    let Ok(a) = el.dyn_into::<HtmlAnchorElement>() else { return };
    a.set_href(url);
    a.set_download(filename);
    a.click();
}

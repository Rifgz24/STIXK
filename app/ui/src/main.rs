//! STIXK Android Mobile UI (Leptos 0.8 WASM, Liquid Glass, EN default + ID toggle).
//! 3 mobile tabs: Convert, Library (local packs with 1-tap Add to WhatsApp), Settings.

mod bridge;

use bridge::{AppSettings, ConvertResult, InspectResp, ProgressSnapshot, SavedPack, TgZipResult};
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::collections::{BTreeSet, HashMap};
use wasm_bindgen::JsCast;
use web_sys::{Event, File, HtmlInputElement};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    En,
    Id,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Convert,
    Library,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dir {
    TgToWa,
    WaToTg,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceMode {
    TgLink,
    LocalFiles,
}

#[inline]
fn tr(lang: Lang, en: &'static str, id: &'static str) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::Id => id,
    }
}

fn read_dark() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
        .and_then(|el| el.get_attribute("data-theme"))
        .map(|v| v != "light")
        .unwrap_or(true)
}

fn read_lang() -> Lang {
    let saved = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item("stixk-app-lang").ok().flatten());
    if saved.as_deref() == Some("id") { Lang::Id } else { Lang::En }
}

fn apply_dark(dark: bool) {
    let v = if dark { "dark" } else { "light" };
    if let Some(win) = web_sys::window() {
        if let Some(el) = win.document().and_then(|d| d.document_element()) {
            let _ = el.set_attribute("data-theme", v);
        }
        if let Ok(Some(st)) = win.local_storage() {
            let _ = st.set_item("stixk-app-theme", v);
        }
    }
}

fn apply_lang(lang: Lang) {
    let code = match lang { Lang::En => "en", Lang::Id => "id" };
    if let Some(win) = web_sys::window() {
        if let Some(el) = win.document().and_then(|d| d.document_element()) {
            let _ = el.set_attribute("lang", code);
        }
        if let Ok(Some(st)) = win.local_storage() {
            let _ = st.set_item("stixk-app-lang", code);
        }
    }
}

fn files_vec(list: Option<web_sys::FileList>) -> Vec<File> {
    let Some(l) = list else { return Vec::new() };
    (0..l.length()).filter_map(|i| l.get(i)).collect()
}

#[component]
fn App() -> impl IntoView {
    let (dark, set_dark) = signal(read_dark());
    let (lang, set_lang) = signal(read_lang());
    let (tab, set_tab) = signal(Tab::Convert);
    let (dir, set_dir) = signal(Dir::TgToWa);
    let (source_mode, set_source_mode) = signal(SourceMode::TgLink);

    // Settings
    let (settings, set_settings) = signal(AppSettings::default());
    let (settings_msg, set_settings_msg) = signal(Option::<String>::None);

    // Saved Packs (Library)
    let (saved_packs, set_saved_packs) = signal(Vec::<SavedPack>::new());
    let (lib_msg, set_lib_msg) = signal(Option::<(bool, String)>::None);

    // TG Link -> WA
    let (tg_link, set_tg_link) = signal(String::new());
    let (inspect_busy, set_inspect_busy) = signal(false);
    let (inspect_err, set_inspect_err) = signal(Option::<String>::None);
    let (pack, set_pack) = signal(Option::<InspectResp>::None);
    let (preview_urls, set_preview_urls) = signal(HashMap::<String, String>::new());
    let (selected, set_selected) = signal(BTreeSet::<usize>::new());
    let (conv_busy, set_conv_busy) = signal(false);
    let (conv_progress, set_conv_progress) = signal(ProgressSnapshot::default());
    let (conv_err, set_conv_err) = signal(Option::<String>::None);
    let (conv_res, set_conv_res) = signal(Option::<ConvertResult>::None);

    // Local Files -> WA
    let (local_title, set_local_title) = signal(String::from("My Pack"));
    let (local_files, set_local_files) = signal_local(Vec::<File>::new());
    let (local_busy, set_local_busy) = signal(false);
    let (local_err, set_local_err) = signal(Option::<String>::None);
    let (local_res, set_local_res) = signal(Option::<ConvertResult>::None);

    // WA -> TG
    let (wa_files, set_wa_files) = signal_local(Vec::<File>::new());
    let (wa_busy, set_wa_busy) = signal(false);
    let (wa_err, set_wa_err) = signal(Option::<String>::None);
    let (wa_res, set_wa_res) = signal(Option::<TgZipResult>::None);

    let local_input_ref = NodeRef::<leptos::html::Input>::new();
    let wa_input_ref = NodeRef::<leptos::html::Input>::new();

    Effect::new(move |_| {
        spawn_local(async move {
            let s = bridge::get_settings().await;
            set_settings.set(s);
            let packs = bridge::list_saved_packs().await;
            set_saved_packs.set(packs);
        });
    });

    let refresh_library = move || {
        spawn_local(async move {
            set_saved_packs.set(bridge::list_saved_packs().await);
        });
    };

    let toggle_theme = move |_| {
        let next = !dark.get();
        set_dark.set(next);
        apply_dark(next);
    };

    let toggle_lang = move |_| {
        let next = match lang.get() {
            Lang::En => Lang::Id,
            Lang::Id => Lang::En,
        };
        set_lang.set(next);
        apply_lang(next);
    };

    let run_inspect = move |raw: String| {
        let l = lang.get();
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() {
            set_inspect_err.set(Some(
                tr(
                    l,
                    "Paste a Telegram pack link first (example: t.me/addstickers/Animals).",
                    "Tempel link pack Telegram dulu (contoh: t.me/addstickers/Animals).",
                )
                .into(),
            ));
            return;
        }
        set_inspect_err.set(None);
        set_conv_err.set(None);
        set_conv_res.set(None);
        set_inspect_busy.set(true);
        spawn_local(async move {
            match bridge::inspect_telegram(&trimmed).await {
                Ok(resp) => {
                    // Select first 30 stickers by default (1 full WhatsApp pack); user can tap Select all for >30.
                    let initial: BTreeSet<usize> = resp.stickers.iter().take(30).map(|s| s.index).collect();
                    set_selected.set(initial);
                    let proxy_base = settings.get_untracked().server_url.trim().trim_end_matches('/').to_string();
                    let need_ipc_previews = bridge::is_tauri() && proxy_base.is_empty();
                    let ids: Vec<String> = if need_ipc_previews {
                        resp.stickers.iter().take(16).map(|s| s.preview_file_id.clone()).collect()
                    } else {
                        Vec::new()
                    };
                    set_pack.set(Some(resp));
                    if need_ipc_previews {
                        // Fetch previews sequentially only in direct Bot Token mode to avoid IPC contention.
                        for fid in ids {
                            let url = bridge::preview_url(&fid).await;
                            set_preview_urls.update(|m| {
                                m.insert(fid, url);
                            });
                        }
                    }
                }
                Err(e) => {
                    set_pack.set(None);
                    set_inspect_err.set(Some(e));
                }
            }
            set_inspect_busy.set(false);
        });
    };

    let do_convert_tg = move |auto_import_wa: bool| {
        let l = lang.get();
        let Some(p) = pack.get() else { return };
        let idxs: Vec<usize> = selected.get().into_iter().collect();
        if idxs.len() < 3 {
            set_conv_err.set(Some(
                tr(
                    l,
                    "Select at least 3 stickers to create a WhatsApp pack.",
                    "Pilih minimal 3 stiker untuk membuat pack WhatsApp.",
                )
                .into(),
            ));
            return;
        }
        let author = {
            let a = settings.get().default_author.trim().to_string();
            if a.is_empty() { "STIXK".into() } else { a }
        };
        let pack_name = p.name.clone();
        set_conv_err.set(None);
        set_conv_res.set(None);
        set_conv_progress.set(ProgressSnapshot { done: 0, total: idxs.len(), active: true });
        set_conv_busy.set(true);
        // Poll real backend conversion progress every 450ms while busy
        spawn_local(async move {
            while conv_busy.get_untracked() {
                let p = bridge::get_convert_progress().await;
                if p.active {
                    set_conv_progress.set(p);
                }
                bridge::sleep_ms(450).await;
            }
        });
        spawn_local(async move {
            match bridge::convert_tg_to_wa(&pack_name, &author, &idxs).await {
                Ok(mut res) => {
                    if auto_import_wa {
                        if let Some(first) = res.packs.first() {
                            match bridge::import_to_whatsapp(&first.id).await {
                                Ok(msg) => res.message = msg,
                                Err(err) => set_conv_err.set(Some(err)),
                            }
                        }
                    }
                    set_conv_res.set(Some(res));
                    set_saved_packs.set(bridge::list_saved_packs().await);
                }
                Err(e) => set_conv_err.set(Some(e)),
            }
            set_conv_busy.set(false);
            set_conv_progress.set(ProgressSnapshot::default());
        });
    };

    let do_convert_local = move |auto_import_wa: bool| {
        let l = lang.get();
        let files = local_files.get();
        if files.len() < 3 {
            set_local_err.set(Some(
                tr(
                    l,
                    "Select at least 3 files (PNG, JPG, WebP, GIF, .tgs, .webm).",
                    "Pilih minimal 3 file (PNG, JPG, WebP, GIF, .tgs, .webm).",
                )
                .into(),
            ));
            return;
        }
        let title = local_title.get();
        let author = {
            let a = settings.get().default_author.trim().to_string();
            if a.is_empty() { "STIXK".into() } else { a }
        };
        set_local_err.set(None);
        set_local_res.set(None);
        set_local_busy.set(true);
        spawn_local(async move {
            match bridge::convert_files_to_wa(&title, &author, &files).await {
                Ok(mut res) => {
                    if auto_import_wa {
                        if let Some(first) = res.packs.first() {
                            match bridge::import_to_whatsapp(&first.id).await {
                                Ok(msg) => res.message = msg,
                                Err(err) => set_local_err.set(Some(err)),
                            }
                        }
                    }
                    set_local_res.set(Some(res));
                    set_saved_packs.set(bridge::list_saved_packs().await);
                }
                Err(e) => set_local_err.set(Some(e)),
            }
            set_local_busy.set(false);
        });
    };

    let do_convert_wa_to_tg = move |_| {
        let l = lang.get();
        let files = wa_files.get();
        if files.is_empty() {
            set_wa_err.set(Some(
                tr(
                    l,
                    "Select at least 1 .wastickers pack or image (.webp, .png, .jpg).",
                    "Pilih minimal 1 file .wastickers atau gambar (.webp, .png, .jpg).",
                )
                .into(),
            ));
            return;
        }
        set_wa_err.set(None);
        set_wa_res.set(None);
        set_wa_busy.set(true);
        spawn_local(async move {
            match bridge::convert_wa_to_tg(&files).await {
                Ok(res) => set_wa_res.set(Some(res)),
                Err(e) => set_wa_err.set(Some(e)),
            }
            set_wa_busy.set(false);
        });
    };

    view! {
        <div class="app-frame">
            <header class="app-header">
                <div class="app-brand">
                    <img src="/stixk-icon.svg" width="30" height="30" alt="" fetchpriority="high" />
                    <div>
                        <span class="app-brand-name">"STIXK"</span>
                        <span class="app-brand-sub">
                            {move || if bridge::is_tauri() {
                                tr(lang.get(), "Prism v0.1.3", "Prism v0.1.3")
                            } else {
                                tr(lang.get(), "Mobile Preview", "Pratinjau Mobile")
                            }}
                        </span>
                    </div>
                </div>
                <div style="display:flex;gap:0.4rem">
                    <button
                        type="button"
                        class="glass-icon-btn mono"
                        aria-label="Switch language between English and Indonesian"
                        on:click=toggle_lang
                    >
                        {move || match lang.get() { Lang::En => "EN", Lang::Id => "ID" }}
                    </button>
                    <button
                        type="button"
                        class="glass-icon-btn"
                        aria-pressed=move || dark.get().to_string()
                        on:click=toggle_theme
                    >
                        {move || match (lang.get(), dark.get()) {
                            (Lang::En, true) => "Light",
                            (Lang::En, false) => "Dark",
                            (Lang::Id, true) => "Terang",
                            (Lang::Id, false) => "Gelap",
                        }}
                    </button>
                </div>
            </header>

            <main class="app-main">
                {move || match tab.get() {
                    Tab::Convert => view! {
                        <section>
                            <h1 class="screen-title">{move || tr(lang.get(), "Convert Stickers", "Konversi Stiker")}</h1>
                            <p class="screen-sub">
                                {move || tr(lang.get(), "Convert packs, save locally, or add directly to WhatsApp.", "Ubah pack lalu simpan atau impor langsung ke WhatsApp.")}
                            </p>
                        </section>

                        <div class="segment-track" role="tablist" aria-label="Conversion direction">
                            <button
                                type="button"
                                role="tab"
                                class="segment-btn"
                                data-tone="wa"
                                aria-selected=move || (dir.get() == Dir::TgToWa).to_string()
                                on:click=move |_| set_dir.set(Dir::TgToWa)
                            >
                                {move || tr(lang.get(), "Telegram to WA", "Telegram ke WA")}
                            </button>
                            <button
                                type="button"
                                role="tab"
                                class="segment-btn"
                                data-tone="tg"
                                aria-selected=move || (dir.get() == Dir::WaToTg).to_string()
                                on:click=move |_| set_dir.set(Dir::WaToTg)
                            >
                                {move || tr(lang.get(), "WA to Telegram", "WA ke Telegram")}
                            </button>
                        </div>

                        {move || match dir.get() {
                            Dir::TgToWa => view! {
                                <section class="glass-card" aria-label="Sticker source for WhatsApp">
                                    <div class="sub-pills" role="tablist" aria-label="Input source">
                                        <button
                                            type="button"
                                            role="tab"
                                            class="sub-pill"
                                            aria-selected=move || (source_mode.get() == SourceMode::TgLink).to_string()
                                            on:click=move |_| set_source_mode.set(SourceMode::TgLink)
                                        >
                                            {move || tr(lang.get(), "Telegram Link", "Link Telegram")}
                                        </button>
                                        <button
                                            type="button"
                                            role="tab"
                                            class="sub-pill"
                                            aria-selected=move || (source_mode.get() == SourceMode::LocalFiles).to_string()
                                            on:click=move |_| set_source_mode.set(SourceMode::LocalFiles)
                                        >
                                            {move || tr(lang.get(), "Device Files", "File di HP")}
                                        </button>
                                    </div>

                                    {move || match source_mode.get() {
                                        SourceMode::TgLink => view! {
                                            <form on:submit=move |ev| { ev.prevent_default(); run_inspect(tg_link.get()); }>
                                                <div class="field">
                                                    <label for="m-tg-link">{move || tr(lang.get(), "Telegram pack link", "Link pack Telegram")}</label>
                                                    <div class="input-inline">
                                                        <input
                                                            id="m-tg-link"
                                                            type="text"
                                                            class="glass-input"
                                                            placeholder="t.me/addstickers/Animals"
                                                            prop:value=move || tg_link.get()
                                                            on:input=move |ev| set_tg_link.set(event_target_value(&ev))
                                                            disabled=move || inspect_busy.get()
                                                        />
                                                        <button
                                                            type="submit"
                                                            class="btn-action"
                                                            data-tone="tg"
                                                            disabled=move || inspect_busy.get()
                                                        >
                                                            {move || match (lang.get(), inspect_busy.get()) {
                                                                (Lang::En, true) => "Load...",
                                                                (Lang::En, false) => "Load",
                                                                (Lang::Id, true) => "Muat...",
                                                                (Lang::Id, false) => "Muat",
                                                            }}
                                                        </button>
                                                    </div>
                                                    <p class="field-hint">
                                                        {move || tr(lang.get(), "Supports static .webp, animated .tgs, and .webm video stickers.", "Statis .webp, animasi .tgs, dan video .webm didukung penuh.")}
                                                    </p>
                                                </div>
                                            </form>

                                            <div class="chip-row">
                                                <button
                                                    type="button"
                                                    class="glass-chip"
                                                    on:click=move |_| {
                                                        let u = "https://t.me/addstickers/Animals".to_string();
                                                        set_tg_link.set(u.clone());
                                                        run_inspect(u);
                                                    }
                                                >
                                                    {move || tr(lang.get(), "Animals (static)", "Animals (statis)")}
                                                </button>
                                                <button
                                                    type="button"
                                                    class="glass-chip"
                                                    on:click=move |_| {
                                                        let u = "https://t.me/addstickers/HotCherry".to_string();
                                                        set_tg_link.set(u.clone());
                                                        run_inspect(u);
                                                    }
                                                >
                                                    "HotCherry (.tgs)"
                                                </button>
                                            </div>
                                        }.into_any(),

                                        SourceMode::LocalFiles => view! {
                                            <div class="picker-box">
                                                <p>{move || tr(lang.get(), "Choose at least 3 images, GIFs, .tgs, or .webm files from your phone.", "Pilih minimal 3 gambar, GIF, .tgs, atau .webm dari penyimpanan HP.")}</p>
                                                <input
                                                    node_ref=local_input_ref
                                                    id="m-local-files"
                                                    type="file"
                                                    multiple
                                                    accept=".png,.jpg,.jpeg,.webp,.gif,.tgs,.webm,image/*,video/webm"
                                                    class="file-hidden"
                                                    on:change=move |ev: Event| {
                                                        let inp: HtmlInputElement = ev.target().unwrap().unchecked_into();
                                                        let picked = files_vec(inp.files());
                                                        if !picked.is_empty() {
                                                            set_local_err.set(None);
                                                            set_local_files.update(|v| v.extend(picked));
                                                        }
                                                        inp.set_value("");
                                                    }
                                                />
                                                <button
                                                    type="button"
                                                    class="btn-glass"
                                                    on:click=move |_| {
                                                        if let Some(el) = local_input_ref.get() {
                                                            el.click();
                                                        }
                                                    }
                                                >
                                                    {move || tr(lang.get(), "Pick Sticker Files", "Pilih File Stiker")}
                                                </button>
                                            </div>

                                            <div class="field" style="margin-top:0.75rem">
                                                <label for="m-pack-title">{move || tr(lang.get(), "WhatsApp pack title", "Nama pack WhatsApp")}</label>
                                                <input
                                                    id="m-pack-title"
                                                    type="text"
                                                    class="glass-input"
                                                    prop:value=move || local_title.get()
                                                    on:input=move |ev| set_local_title.set(event_target_value(&ev))
                                                />
                                            </div>

                                            {move || {
                                                let list = local_files.get();
                                                (!list.is_empty()).then(|| view! {
                                                    <ul class="file-items">
                                                        {list.into_iter().enumerate().map(|(i, f)| {
                                                            let name = f.name();
                                                            view! {
                                                                <li class="file-item">
                                                                    <span class="file-item-name">{name}</span>
                                                                    <button
                                                                        type="button"
                                                                        class="btn-danger-glass"
                                                                        on:click=move |_| set_local_files.update(|v| { if i < v.len() { v.remove(i); } })
                                                                    >
                                                                        {move || tr(lang.get(), "Remove", "Hapus")}
                                                                    </button>
                                                                </li>
                                                            }
                                                        }).collect_view()}
                                                    </ul>
                                                })
                                            }}

                                            {move || local_busy.get().then(|| view! {
                                                <div class="notice" role="status" style="margin-top:0.75rem">
                                                    <span>
                                                        <strong>{move || tr(lang.get(), "Working:", "Proses:")}</strong>
                                                        {move || tr(lang.get(), "Converting stickers on device...", "Mengonversi stiker secara lokal...")}
                                                    </span>
                                                </div>
                                            })}
                                            {move || local_err.get().map(|e| view! {
                                                <div class="notice" data-kind="error" role="alert" style="margin-top:0.75rem">
                                                    <span><strong>{move || tr(lang.get(), "Error:", "Gagal:")}</strong>{e}</span>
                                                </div>
                                            })}
                                            {move || local_res.get().map(|r| view! {
                                                <div class="notice" data-kind="ok-wa" role="status" style="margin-top:0.75rem">
                                                    <span><strong>{move || tr(lang.get(), "Done:", "Selesai:")}</strong>{r.message}</span>
                                                </div>
                                            })}

                                            <div class="btn-row">
                                                <button
                                                    type="button"
                                                    class="btn-action"
                                                    data-tone="wa"
                                                    disabled=move || local_busy.get() || local_files.get().len() < 3
                                                    on:click=move |_| do_convert_local(true)
                                                >
                                                    {move || tr(lang.get(), "Add to WhatsApp", "Tambah ke WhatsApp")}
                                                </button>
                                                <button
                                                    type="button"
                                                    class="btn-glass"
                                                    disabled=move || local_busy.get() || local_files.get().len() < 3
                                                    on:click=move |_| do_convert_local(false)
                                                >
                                                    {move || tr(lang.get(), "Save to Library", "Simpan ke Koleksi")}
                                                </button>
                                            </div>
                                        }.into_any(),
                                    }}
                                </section>

                                {move || (source_mode.get() == SourceMode::TgLink).then(|| view! {
                                    {move || inspect_busy.get().then(|| view! {
                                        <div class="notice" role="status">
                                            <span>
                                                <strong>{move || tr(lang.get(), "Loading:", "Memuat:")}</strong>
                                                {move || tr(lang.get(), "Fetching sticker pack from Telegram...", "Mengambil daftar stiker dari Telegram...")}
                                            </span>
                                        </div>
                                    })}
                                    {move || inspect_err.get().map(|e| view! {
                                        <div class="notice" data-kind="error" role="alert">
                                            <span><strong>{move || tr(lang.get(), "Error:", "Gagal:")}</strong>{e}</span>
                                        </div>
                                    })}

                                    {move || match pack.get() {
                                        None if !inspect_busy.get() => view! {
                                            <section class="glass-card empty-card">
                                                <h2>{move || tr(lang.get(), "No pack loaded yet", "Belum ada pack dimuat")}</h2>
                                                <p>
                                                    {move || tr(lang.get(), "Paste a Telegram link above to preview stickers and tap Add to WhatsApp.", "Tempel link Telegram di atas untuk melihat pratinjau stiker, lalu ketuk Tambah ke WhatsApp.")}
                                                </p>
                                            </section>
                                        }.into_any(),
                                        None => ().into_any(),
                                        Some(p) => {
                                            let title = p.title.clone();
                                            let total = p.total;
                                            let s_cnt = p.counts.static_count;
                                            let a_cnt = p.counts.animated_count;
                                            let v_cnt = p.counts.video_count;
                                            let stickers = p.stickers.clone();
                                            let all_set: BTreeSet<usize> = stickers.iter().map(|s| s.index).collect();
                                            view! {
                                                <section class="glass-card">
                                                    <div class="pack-head-row">
                                                        <div>
                                                            <h2>{title}</h2>
                                                            <p class="pack-meta-line mono">
                                                                {move || format!("{total} total ({s_cnt} {}, {a_cnt} .tgs, {v_cnt} .webm)", tr(lang.get(), "static", "statis"))}
                                                            </p>
                                                        </div>
                                                        <span class="mono" style="font-size:0.8rem;font-weight:700">
                                                            {move || format!("{}/{}", selected.get().len(), total)}
                                                        </span>
                                                    </div>

                                                    <div class="btn-row" style="margin-top:0">
                                                        <button
                                                            type="button"
                                                            class="btn-action"
                                                            data-tone="wa"
                                                            disabled=move || conv_busy.get() || selected.get().len() < 3
                                                            on:click=move |_| do_convert_tg(true)
                                                        >
                                                            {move || match (lang.get(), conv_busy.get()) {
                                                                (Lang::En, true) => "Converting...",
                                                                (Lang::En, false) => "Add to WhatsApp",
                                                                (Lang::Id, true) => "Mengonversi...",
                                                                (Lang::Id, false) => "Tambah ke WhatsApp",
                                                            }}
                                                        </button>
                                                        <button
                                                            type="button"
                                                            class="btn-glass"
                                                            disabled=move || conv_busy.get() || selected.get().len() < 3
                                                            on:click=move |_| do_convert_tg(false)
                                                        >
                                                            {move || tr(lang.get(), "Save Only", "Simpan Saja")}
                                                        </button>
                                                    </div>

                                                    {move || conv_busy.get().then(|| view! {
                                                        <div class="notice" role="status" style="margin-top:0.75rem">
                                                            <span>
                                                                <strong>{move || tr(lang.get(), "Working:", "Proses:")}</strong>
                                                                {move || {
                                                                    let pr = conv_progress.get();
                                                                    if pr.total > 0 {
                                                                        match lang.get() {
                                                                            Lang::En => format!("Converting {} / {} stickers...", pr.done, pr.total),
                                                                            Lang::Id => format!("Mengonversi {} / {} stiker...", pr.done, pr.total),
                                                                        }
                                                                    } else {
                                                                        tr(lang.get(), "Converting stickers and preparing WhatsApp pack...", "Mengonversi stiker dan menyiapkan paket WhatsApp...").to_string()
                                                                    }
                                                                }}
                                                            </span>
                                                        </div>
                                                    })}
                                                    {move || conv_err.get().map(|e| view! {
                                                        <div class="notice" data-kind="error" role="alert" style="margin-top:0.75rem">
                                                            <span><strong>{move || tr(lang.get(), "Error:", "Gagal:")}</strong>{e}</span>
                                                        </div>
                                                    })}
                                                    {move || conv_res.get().map(|r| view! {
                                                        <div class="notice" data-kind="ok-wa" role="status" style="margin-top:0.75rem">
                                                            <span><strong>{move || tr(lang.get(), "Done:", "Selesai:")}</strong>{r.message}</span>
                                                        </div>
                                                    })}

                                                    <div class="btn-row">
                                                        <button
                                                            type="button"
                                                            class="btn-glass"
                                                            on:click=move |_| set_selected.set(all_set.clone())
                                                        >
                                                            {move || tr(lang.get(), "Select all", "Pilih semua")}
                                                        </button>
                                                        <button
                                                            type="button"
                                                            class="btn-glass"
                                                            on:click=move |_| set_selected.set(BTreeSet::new())
                                                        >
                                                            {move || tr(lang.get(), "Clear", "Batal pilih")}
                                                        </button>
                                                    </div>

                                                    <div class="sticker-grid-mobile" role="group" aria-label="Select stickers">
                                                        {stickers.into_iter().map(|s| {
                                                            let idx = s.index;
                                                            let fid = s.preview_file_id.clone();
                                                            let kind_raw = s.kind.clone();
                                                            let alt = format!("Sticker #{}", idx + 1);
                                                            view! {
                                                                <button
                                                                    type="button"
                                                                    class="sticker-cell"
                                                                    aria-pressed=move || selected.get().contains(&idx).to_string()
                                                                    on:click=move |_| {
                                                                        set_selected.update(|st| {
                                                                            if !st.remove(&idx) {
                                                                                st.insert(idx);
                                                                            }
                                                                        });
                                                                    }
                                                                >
                                                                    <span class="checker-well">
                                                                        <img
                                                                            src=move || {
                                                                                if let Some(u) = preview_urls.get().get(&fid) {
                                                                                    return u.clone();
                                                                                }
                                                                                let base = settings.get().server_url.trim().trim_end_matches('/').to_string();
                                                                                if !base.is_empty() {
                                                                                    format!("{base}/api/tg/file/{fid}")
                                                                                } else {
                                                                                    format!("/api/tg/file/{fid}")
                                                                                }
                                                                            }
                                                                            width="62"
                                                                            height="62"
                                                                            loading="lazy"
                                                                            alt=alt
                                                                        />
                                                                    </span>
                                                                    <span class="cell-meta">
                                                                        <span class="mono">
                                                                            {move || match kind_raw.as_str() {
                                                                                "tgs" => ".tgs",
                                                                                "webm" => ".webm",
                                                                                _ => tr(lang.get(), "Static", "Statis"),
                                                                            }}
                                                                        </span>
                                                                        <span class="cell-check">
                                                                            {move || if selected.get().contains(&idx) { tr(lang.get(), "On", "Ya") } else { "" }}
                                                                        </span>
                                                                    </span>
                                                                </button>
                                                            }
                                                        }).collect_view()}
                                                    </div>
                                                </section>
                                            }.into_any()
                                        }
                                    }}
                                })}
                            }.into_any(),

                            Dir::WaToTg => view! {
                                <section class="glass-card" aria-label="Convert WhatsApp to Telegram">
                                    <div class="picker-box">
                                        <p>{move || tr(lang.get(), "Pick a .wastickers pack or images (.webp, .png, .jpg) to build a Telegram-ready zip for @Stickers.", "Pilih file .wastickers atau gambar (.webp, .png, .jpg) untuk dikemas menjadi zip siap kirim ke @Stickers Telegram.")}</p>
                                        <input
                                            node_ref=wa_input_ref
                                            id="m-wa-files"
                                            type="file"
                                            multiple
                                            accept=".wastickers,.webp,.png,.jpg,.jpeg,image/*"
                                            class="file-hidden"
                                            on:change=move |ev: Event| {
                                                let inp: HtmlInputElement = ev.target().unwrap().unchecked_into();
                                                let picked = files_vec(inp.files());
                                                if !picked.is_empty() {
                                                    set_wa_err.set(None);
                                                    set_wa_files.update(|v| v.extend(picked));
                                                }
                                                inp.set_value("");
                                            }
                                        />
                                        <button
                                            type="button"
                                            class="btn-glass"
                                            on:click=move |_| {
                                                if let Some(el) = wa_input_ref.get() {
                                                    el.click();
                                                }
                                            }
                                        >
                                            {move || tr(lang.get(), "Pick .wastickers / Images", "Pilih .wastickers / Gambar")}
                                        </button>
                                    </div>

                                    {move || {
                                        let list = wa_files.get();
                                        (!list.is_empty()).then(|| view! {
                                            <ul class="file-items">
                                                {list.into_iter().enumerate().map(|(i, f)| {
                                                    let name = f.name();
                                                    view! {
                                                        <li class="file-item">
                                                            <span class="file-item-name">{name}</span>
                                                            <button
                                                                type="button"
                                                                class="btn-danger-glass"
                                                                on:click=move |_| set_wa_files.update(|v| { if i < v.len() { v.remove(i); } })
                                                            >
                                                                {move || tr(lang.get(), "Remove", "Hapus")}
                                                            </button>
                                                        </li>
                                                    }
                                                }).collect_view()}
                                            </ul>
                                        })
                                    }}

                                    {move || wa_busy.get().then(|| view! {
                                        <div class="notice" role="status" style="margin-top:0.75rem">
                                            <span>
                                                <strong>{move || tr(lang.get(), "Working:", "Proses:")}</strong>
                                                {move || tr(lang.get(), "Converting to Telegram format...", "Mengonversi ke format Telegram...")}
                                            </span>
                                        </div>
                                    })}
                                    {move || wa_err.get().map(|e| view! {
                                        <div class="notice" data-kind="error" role="alert" style="margin-top:0.75rem">
                                            <span><strong>{move || tr(lang.get(), "Error:", "Gagal:")}</strong>{e}</span>
                                        </div>
                                    })}
                                    {move || wa_res.get().map(|r| {
                                        let rc = r.clone();
                                        view! {
                                            <div class="notice" data-kind="ok-tg" role="status" style="margin-top:0.75rem">
                                                <span>
                                                    <strong>{move || tr(lang.get(), "Done:", "Selesai:")}</strong>
                                                    {move || match (&rc.saved_path, lang.get()) {
                                                        (Some(p), Lang::En) => format!("{} ({} stickers) saved to {p}", rc.filename, rc.stickers),
                                                        (Some(p), Lang::Id) => format!("{} ({} stiker) tersimpan di {p}", rc.filename, rc.stickers),
                                                        (None, Lang::En) => format!("{} ({} stickers) ready for @Stickers", rc.filename, rc.stickers),
                                                        (None, Lang::Id) => format!("{} ({} stiker) siap diupload ke @Stickers", rc.filename, rc.stickers),
                                                    }}
                                                </span>
                                                <a class="btn-glass" href="https://t.me/Stickers" target="_blank" rel="noopener noreferrer">
                                                    {move || tr(lang.get(), "Open @Stickers on Telegram", "Buka @Stickers di Telegram")}
                                                </a>
                                            </div>
                                        }
                                    })}

                                    <div class="btn-row">
                                        <button
                                            type="button"
                                            class="btn-action"
                                            data-tone="tg"
                                            disabled=move || wa_busy.get() || wa_files.get().is_empty()
                                            on:click=do_convert_wa_to_tg
                                        >
                                            {move || match (lang.get(), wa_busy.get()) {
                                                (Lang::En, true) => "Converting...",
                                                (Lang::En, false) => "Convert to Telegram Zip",
                                                (Lang::Id, true) => "Mengonversi...",
                                                (Lang::Id, false) => "Konversi ke Zip Telegram",
                                            }}
                                        </button>
                                    </div>
                                </section>
                            }.into_any(),
                        }}
                    }.into_any(),

                    Tab::Library => view! {
                        <section>
                            <h1 class="screen-title">{move || tr(lang.get(), "Pack Library", "Koleksi Pack")}</h1>
                            <p class="screen-sub">
                                {move || tr(lang.get(), "Converted packs stored on your phone for 1-tap Add to WhatsApp.", "Pack tersimpan di HP, siap 1-tap Tambah ke WhatsApp kapan saja.")}
                            </p>
                        </section>

                        {move || lib_msg.get().map(|(ok, msg)| view! {
                            <div class="notice" data-kind=if ok { "ok-wa" } else { "error" } role="status">
                                <span>
                                    <strong>{move || if ok { tr(lang.get(), "Info:", "Info:") } else { tr(lang.get(), "Error:", "Gagal:") }}</strong>
                                    {msg}
                                </span>
                            </div>
                        })}

                        {move || {
                            let list = saved_packs.get();
                            if list.is_empty() {
                                view! {
                                    <section class="glass-card empty-card">
                                        <h2>{move || tr(lang.get(), "No saved packs yet", "Belum ada pack tersimpan")}</h2>
                                        <p>{move || tr(lang.get(), "Convert a pack from Telegram or device files first and it will appear here.", "Konversi pack dari Telegram atau file lokal terlebih dulu, nanti hasilnya muncul di rak ini.")}</p>
                                        <div class="btn-row">
                                            <button
                                                type="button"
                                                class="btn-action"
                                                data-tone="wa"
                                                on:click=move |_| set_tab.set(Tab::Convert)
                                            >
                                                {move || tr(lang.get(), "Start Converting", "Mulai Konversi")}
                                            </button>
                                        </div>
                                    </section>
                                }.into_any()
                            } else {
                                view! {
                                    <div class="saved-list">
                                        {list.into_iter().map(|p| {
                                            let id_wa = p.id.clone();
                                            let id_exp = p.id.clone();
                                            let id_del = p.id.clone();
                                            let count = p.sticker_count;
                                            let is_anim = p.animated;
                                            let author = p.author.clone();
                                            let title_alt = format!("Icon {}", p.title);
                                            view! {
                                                <article class="glass-card saved-pack-card">
                                                    <div class="saved-pack-top">
                                                        <span class="checker-well">
                                                            <img src=p.tray_data_url width="62" height="62" alt=title_alt />
                                                        </span>
                                                        <div class="saved-pack-info">
                                                            <h2>{p.title}</h2>
                                                            <p class="mono">
                                                                {move || match lang.get() {
                                                                    Lang::En => format!("{count} stickers, {}, by {author}", if is_anim { "Animated" } else { "Static" }),
                                                                    Lang::Id => format!("{count} stiker, {}, oleh {author}", if is_anim { "Animasi" } else { "Statis" }),
                                                                }}
                                                            </p>
                                                        </div>
                                                    </div>
                                                    <div class="btn-row" style="margin-top:0">
                                                        <button
                                                            type="button"
                                                            class="btn-action"
                                                            data-tone="wa"
                                                            on:click=move |_| {
                                                                let id = id_wa.clone();
                                                                spawn_local(async move {
                                                                    match bridge::import_to_whatsapp(&id).await {
                                                                        Ok(m) => set_lib_msg.set(Some((true, m))),
                                                                        Err(e) => set_lib_msg.set(Some((false, e))),
                                                                    }
                                                                });
                                                            }
                                                        >
                                                            {move || tr(lang.get(), "Add to WA", "Tambah ke WA")}
                                                        </button>
                                                        <button
                                                            type="button"
                                                            class="btn-glass"
                                                            on:click=move |_| {
                                                                let id = id_exp.clone();
                                                                spawn_local(async move {
                                                                    match bridge::export_wastickers(&id).await {
                                                                        Ok(m) => set_lib_msg.set(Some((true, m))),
                                                                        Err(e) => set_lib_msg.set(Some((false, e))),
                                                                    }
                                                                });
                                                            }
                                                        >
                                                            {move || tr(lang.get(), "Export .wastickers", "Ekspor .wastickers")}
                                                        </button>
                                                        <button
                                                            type="button"
                                                            class="btn-danger-glass"
                                                            on:click=move |_| {
                                                                let id = id_del.clone();
                                                                spawn_local(async move {
                                                                    let _ = bridge::delete_saved_pack(&id).await;
                                                                    refresh_library();
                                                                });
                                                            }
                                                        >
                                                            {move || tr(lang.get(), "Delete", "Hapus")}
                                                        </button>
                                                    </div>
                                                </article>
                                            }
                                        }).collect_view()}
                                    </div>
                                }.into_any()
                            }
                        }}
                    }.into_any(),

                    Tab::Settings => view! {
                        <section>
                            <h1 class="screen-title">{move || tr(lang.get(), "Settings", "Setelan")}</h1>
                            <p class="screen-sub">
                                {move || tr(lang.get(), "Configure default pack author and STIXK proxy server.", "Atur nama pembuat pack bawaan dan server proxy STIXK.")}
                            </p>
                        </section>

                        <section class="glass-card">
                            <div class="field">
                                <label for="set-author">{move || tr(lang.get(), "Default pack author", "Nama pembuat pack default")}</label>
                                <input
                                    id="set-author"
                                    type="text"
                                    class="glass-input"
                                    placeholder="STIXK"
                                    prop:value=move || settings.get().default_author
                                    on:input=move |ev| set_settings.update(|s| s.default_author = event_target_value(&ev))
                                />
                            </div>

                            <div class="field">
                                <label for="set-server">{move || tr(lang.get(), "STIXK Proxy Server URL", "URL Server Proxy STIXK")}</label>
                                <input
                                    id="set-server"
                                    type="url"
                                    class="glass-input"
                                    placeholder="https://your-stixk-server.example"
                                    prop:value=move || settings.get().server_url
                                    on:input=move |ev| set_settings.update(|s| s.server_url = event_target_value(&ev))
                                />
                                <p class="field-hint">
                                    {move || tr(
                                        lang.get(),
                                        "Fetches Telegram packs through your server so your Bot Token never leaves the server. Sticker conversion still runs locally on your phone.",
                                        "Mengambil pack Telegram lewat server agar Bot Token tetap aman di server. Konversi stiker tetap berjalan lokal di HP.",
                                    )}
                                </p>
                            </div>

                            <details style="margin-top:0.85rem">
                                <summary style="font-size:0.82rem;font-weight:700;color:var(--muted);min-height:44px;display:flex;align-items:center">
                                    {move || tr(lang.get(), "Advanced: Personal Telegram Bot Token (optional)", "Lanjutan: Bot Token Telegram Pribadi (opsional)")}
                                </summary>
                                <div class="field" style="margin-top:0.4rem">
                                    <label for="set-token">{move || tr(lang.get(), "Personal Bot Token", "Bot Token Pribadi")}</label>
                                    <input
                                        id="set-token"
                                        type="password"
                                        class="glass-input"
                                        placeholder="123456789:AAH..."
                                        prop:value=move || settings.get().tg_bot_token
                                        on:input=move |ev| set_settings.update(|s| s.tg_bot_token = event_target_value(&ev))
                                    />
                                    <p class="field-hint">
                                        {move || tr(lang.get(), "Only used if Proxy Server URL is empty.", "Hanya dipakai jika URL Server Proxy dikosongkan.")}
                                    </p>
                                </div>
                            </details>

                            {move || settings_msg.get().map(|m| view! {
                                <div class="notice" data-kind="ok-tg" role="status" style="margin-top:0.75rem">
                                    <span><strong>{move || tr(lang.get(), "Saved:", "Tersimpan:")}</strong>{m}</span>
                                </div>
                            })}

                            <div class="btn-row">
                                <button
                                    type="button"
                                    class="btn-action"
                                    data-tone="tg"
                                    on:click=move |_| {
                                        let l = lang.get();
                                        let s = settings.get();
                                        spawn_local(async move {
                                            match bridge::save_settings(&s).await {
                                                Ok(()) => set_settings_msg.set(Some(
                                                    tr(l, "Settings saved.", "Pengaturan diperbarui.").into()
                                                )),
                                                Err(e) => set_settings_msg.set(Some(e)),
                                            }
                                        });
                                    }
                                >
                                    {move || tr(lang.get(), "Save Settings", "Simpan Setelan")}
                                </button>
                            </div>
                        </section>

                        <section class="glass-card">
                            <h2 style="margin:0 0 0.35rem;font-size:0.95rem">
                                {move || tr(lang.get(), "WhatsApp Direct Import Status", "Status Impor Langsung WhatsApp")}
                            </h2>
                            <p class="field-hint">
                                {move || if bridge::is_tauri() {
                                    tr(
                                        lang.get(),
                                        "Active via built-in ContentProvider (com.rifgz.stixk.stickercontentprovider). Supports WhatsApp and WhatsApp Business.",
                                        "Aktif melalui ContentProvider bawaan (com.rifgz.stixk.stickercontentprovider). Mendukung WhatsApp dan WhatsApp Business.",
                                    )
                                } else {
                                    tr(
                                        lang.get(),
                                        "Running in browser preview. Install the Android APK release to enable direct Add to WhatsApp.",
                                        "Sedang berjalan di pratinjau browser. Install rilis APK Android untuk mengaktifkan tombol Tambah ke WhatsApp.",
                                    )
                                }}
                            </p>
                        </section>
                    }.into_any(),
                }}
            </main>

            <div class="dock-wrap">
                <nav class="glass-dock" aria-label="Primary app navigation">
                    <button
                        type="button"
                        class="dock-tab"
                        aria-current=move || if tab.get() == Tab::Convert { "page" } else { "false" }
                        on:click=move |_| set_tab.set(Tab::Convert)
                    >
                        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" aria-hidden="true">
                            <path d="M4 7h15M15 3l4 4-4 4M20 17H5M9 13l-4 4 4 4" />
                        </svg>
                        <span>{move || tr(lang.get(), "Convert", "Konversi")}</span>
                    </button>
                    <button
                        type="button"
                        class="dock-tab"
                        aria-current=move || if tab.get() == Tab::Library { "page" } else { "false" }
                        on:click=move |_| { set_tab.set(Tab::Library); refresh_library(); }
                    >
                        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" aria-hidden="true">
                            <rect x="3" y="4" width="18" height="16" rx="3" />
                            <path d="M3 10h18M9 10v10" />
                        </svg>
                        <span>{move || format!("{} ({})", tr(lang.get(), "Library", "Koleksi"), saved_packs.get().len())}</span>
                    </button>
                    <button
                        type="button"
                        class="dock-tab"
                        aria-current=move || if tab.get() == Tab::Settings { "page" } else { "false" }
                        on:click=move |_| set_tab.set(Tab::Settings)
                    >
                        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" aria-hidden="true">
                            <circle cx="12" cy="12" r="3.5" />
                            <path d="M12 2v3M12 19v3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M2 12h3M19 12h3M4.9 19.1L7 17M17 7l2.1-2.1" />
                        </svg>
                        <span>{move || tr(lang.get(), "Settings", "Setelan")}</span>
                    </button>
                </nav>
            </div>
        </div>
    }
}

fn main() {
    leptos::mount::mount_to_body(App);
}

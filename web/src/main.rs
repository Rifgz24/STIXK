//! STIXK Web App (Leptos CSR WASM): two-way Telegram <-> WhatsApp sticker converter.
//! Matches Android app's Convert-First Ready Packs flow while preserving the Tactile Die-Cut Web UI,
//! with smart Add to WhatsApp (syncs directly to STIXK Android APK if installed, or opens latest GitHub Release).

mod api;

use api::{ConvertPacksResp, DownloadOutcome, InspectResp, LaunchResult, LATEST_RELEASE_URL};
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::collections::BTreeSet;
use wasm_bindgen::JsCast;
use web_sys::{DragEvent, Event, File, HtmlInputElement};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    En,
    Id,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    TgToWa,
    WaToTg,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TgInputMode {
    Link,
    Files,
}

#[inline]
fn tr(lang: Lang, en: &'static str, id: &'static str) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::Id => id,
    }
}

fn estimated_packs(count: usize) -> usize {
    if count < 3 { 0 } else { (count + 29) / 30 }
}

fn read_initial_dark() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
        .and_then(|el| el.get_attribute("data-theme"))
        .map(|v| v == "dark")
        .unwrap_or(false)
}

fn read_initial_lang() -> Lang {
    let saved = web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item("stixk-lang").ok().flatten());
    if saved.as_deref() == Some("id") { Lang::Id } else { Lang::En }
}

fn read_initial_author() -> String {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item("stixk-author").ok().flatten())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "STIXK".into())
}

fn save_author(author: &str) {
    let trimmed = author.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Some(st) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = st.set_item("stixk-author", trimmed);
    }
}

fn apply_theme(dark: bool) {
    let val = if dark { "dark" } else { "light" };
    if let Some(win) = web_sys::window() {
        if let Some(el) = win.document().and_then(|d| d.document_element()) {
            let _ = el.set_attribute("data-theme", val);
        }
        if let Ok(Some(st)) = win.local_storage() {
            let _ = st.set_item("stixk-theme", val);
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
            let _ = st.set_item("stixk-lang", code);
        }
    }
}

fn files_from_list(list: Option<web_sys::FileList>) -> Vec<File> {
    let Some(list) = list else { return Vec::new() };
    (0..list.length()).filter_map(|i| list.get(i)).collect()
}

fn format_kb(bytes: f64) -> String {
    if bytes < 1024.0 {
        format!("{:.0} B", bytes)
    } else if bytes < 1024.0 * 1024.0 {
        format!("{:.1} KB", bytes / 1024.0)
    } else {
        format!("{:.2} MB", bytes / (1024.0 * 1024.0))
    }
}

/// Platform marks: paper plane (Telegram) and chat bubble (WhatsApp).
#[component]
fn PlatformIcon(#[prop(into)] platform: Signal<&'static str>) -> impl IntoView {
    view! {
        <span class="platform-glyph" data-platform=move || platform.get() aria-hidden="true">
            {move || if platform.get() == "tg" {
                view! {
                    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round">
                        <path d="M21 4L3 11l6.5 2.5L19 7l-6.5 8.5V20l3.5-3.2L20 19l1-15z" />
                    </svg>
                }.into_any()
            } else {
                view! {
                    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linejoin="round">
                        <path d="M12 3a9 9 0 0 0-7.8 13.5L3 21l4.7-1.2A9 9 0 1 0 12 3z" />
                        <path d="M9.5 9.5c.4 1.8 2.2 3.6 4 4l1.2-1.2 2 1-.5 1.8c-.4.4-1.5.6-3 .1-2.5-.9-4.5-3-5.3-5.3-.5-1.5-.3-2.6.1-3l1.8-.5 1 2-1.3 1.1z" />
                    </svg>
                }.into_any()
            }}
        </span>
    }
}

/// Reusable tactile Ready Packs section: instant Add to WhatsApp (syncs to APK or opens latest release)
/// and Download .wastickers without re-converting.
#[component]
fn ReadyPacksPanel(
    result: ConvertPacksResp,
    lang: ReadSignal<Lang>,
    sync_notice: ReadSignal<Option<String>>,
    set_sync_notice: WriteSignal<Option<String>>,
) -> impl IntoView {
    let pack_count = result.packs.len();
    let skipped = result.skipped;
    let batch_url = result.batch_download_url.clone();
    let batch_name = result.batch_filename.clone();
    view! {
        <section class="ready-packs-panel" aria-label="Converted WhatsApp packs ready to add or download">
            <div class="ready-packs-head">
                <div>
                    <h2>{move || tr(lang.get(), "Ready for WhatsApp", "Siap Tambah ke WhatsApp")}</h2>
                    <p class="field-hint">
                        {move || tr(
                            lang.get(),
                            "Converted once. Tap Add to WhatsApp to sync straight into the STIXK Android app (or install the latest APK if not installed), or download .wastickers directly.",
                            "Sudah dikonversi. Ketuk Tambah ke WhatsApp untuk sinkron langsung ke aplikasi Android STIXK (otomatis ke rilis terbaru jika belum terpasang), atau unduh .wastickers.",
                        )}
                    </p>
                </div>
                {batch_url.zip(batch_name).map(|(url, fname)| view! {
                    <a class="btn-secondary" href=url download=fname>
                        {move || match lang.get() {
                            Lang::En => format!("Download All ({pack_count} packs .zip)"),
                            Lang::Id => format!("Unduh Semua ({pack_count} pack .zip)"),
                        }}
                    </a>
                })}
            </div>

            {(skipped > 0).then(|| view! {
                <div class="status-box" role="status">
                    <span>
                        <span class="status-prefix">{move || tr(lang.get(), "Note:", "Catatan:")}</span>
                        {move || match lang.get() {
                            Lang::En => format!("{skipped} sticker(s) skipped because WhatsApp requires at least 3 stickers per type (static or animated)."),
                            Lang::Id => format!("{skipped} stiker dilewati karena WhatsApp mewajibkan minimal 3 stiker per jenis (statis atau animasi)."),
                        }}
                    </span>
                </div>
            })}

            {move || sync_notice.get().map(|msg| view! {
                <div class="status-box" data-kind="success-wa" role="status">
                    <span>
                        <span class="status-prefix">{move || tr(lang.get(), "WhatsApp:", "WhatsApp:")}</span>
                        {msg}
                    </span>
                    <a class="btn-secondary" href=LATEST_RELEASE_URL target="_blank" rel="noopener noreferrer">
                        {move || tr(lang.get(), "Get Android APK", "Unduh APK Android")}
                    </a>
                </div>
            })}

            <div class="ready-packs-grid">
                {result.packs.into_iter().map(|p| {
                    let p_for_wa = p.clone();
                    let count = p.sticker_count;
                    let is_anim = p.animated;
                    let author = p.author.clone();
                    let alt_text = format!("Tray icon {}", p.title);
                    view! {
                        <article class="ready-pack-card">
                            <div class="ready-pack-top">
                                <span class="sticker-canvas">
                                    <img src=p.tray_data_url width="74" height="74" alt=alt_text />
                                </span>
                                <div class="ready-pack-info">
                                    <h3>{p.title}</h3>
                                    <p class="mono">
                                        {move || match lang.get() {
                                            Lang::En => format!("{count} stickers, {}, by {author}", if is_anim { "Animated" } else { "Static" }),
                                            Lang::Id => format!("{count} stiker, {}, oleh {author}", if is_anim { "Animasi" } else { "Statis" }),
                                        }}
                                    </p>
                                </div>
                            </div>
                            <div class="ready-pack-actions">
                                <button
                                    type="button"
                                    class="btn-primary"
                                    data-tone="wa"
                                    on:click=move |_| {
                                        let l = lang.get();
                                        match api::launch_add_to_whatsapp(&p_for_wa) {
                                            LaunchResult::AndroidSyncTriggered => {
                                                set_sync_notice.set(Some(
                                                    tr(
                                                        l,
                                                        "Syncing pack to STIXK Android app for direct WhatsApp import. If the app is not installed, you will be redirected to the latest release.",
                                                        "Menyinkronkan pack ke aplikasi Android STIXK untuk impor langsung ke WhatsApp. Jika belum terpasang, otomatis diarahkan ke rilis terbaru.",
                                                    )
                                                    .into(),
                                                ));
                                            }
                                            LaunchResult::RedirectedToRelease => {
                                                set_sync_notice.set(Some(
                                                    tr(
                                                        l,
                                                        "Direct Add to WhatsApp runs through the STIXK Android app (opened latest release). On desktop or iOS, use Download .wastickers.",
                                                        "Tambah langsung ke WhatsApp butuh aplikasi Android STIXK (halaman rilis terbaru dibuka). Di desktop/iOS, gunakan Unduh .wastickers.",
                                                    )
                                                    .into(),
                                                ));
                                            }
                                        }
                                    }
                                >
                                    {move || tr(lang.get(), "Add to WhatsApp", "Tambah ke WhatsApp")}
                                </button>
                                <a class="btn-secondary" href=p.download_url download=p.filename>
                                    {move || tr(lang.get(), "Download .wastickers", "Unduh .wastickers")}
                                </a>
                            </div>
                        </article>
                    }
                }).collect_view()}
            </div>
        </section>
    }
}

#[component]
fn App() -> impl IntoView {
    let (dark, set_dark) = signal(read_initial_dark());
    let (lang, set_lang) = signal(read_initial_lang());
    let (direction, set_direction) = signal(Direction::TgToWa);
    let (tg_mode, set_tg_mode) = signal(TgInputMode::Link);

    // Shared Pack Author (persisted in localStorage, editable right on Home)
    let (home_author, set_home_author) = signal(read_initial_author());

    // State: TG Link -> WA
    let (tg_link, set_tg_link) = signal(String::new());
    let (tg_title, set_tg_title) = signal(String::new());
    let (inspect_loading, set_inspect_loading) = signal(false);
    let (inspect_err, set_inspect_err) = signal(Option::<String>::None);
    let (pack, set_pack) = signal(Option::<InspectResp>::None);
    let (selected, set_selected) = signal(BTreeSet::<usize>::new());
    let (tg_converting, set_tg_converting) = signal(false);
    let (tg_convert_err, set_tg_convert_err) = signal(Option::<String>::None);
    let (tg_packs_res, set_tg_packs_res) = signal(Option::<ConvertPacksResp>::None);
    let (tg_sync_notice, set_tg_sync_notice) = signal(Option::<String>::None);

    // State: Upload Files -> WA
    let (up_title, set_up_title) = signal(String::from("My Pack"));
    let (up_files, set_up_files) = signal_local(Vec::<File>::new());
    let (up_drag_over, set_up_drag_over) = signal(false);
    let (up_loading, set_up_loading) = signal(false);
    let (up_err, set_up_err) = signal(Option::<String>::None);
    let (up_packs_res, set_up_packs_res) = signal(Option::<ConvertPacksResp>::None);
    let (up_sync_notice, set_up_sync_notice) = signal(Option::<String>::None);

    // State: WA -> TG
    let (wa_files, set_wa_files) = signal_local(Vec::<File>::new());
    let (wa_drag_over, set_wa_drag_over) = signal(false);
    let (wa_loading, set_wa_loading) = signal(false);
    let (wa_err, set_wa_err) = signal(Option::<String>::None);
    let (wa_outcome, set_wa_outcome) = signal(Option::<DownloadOutcome>::None);

    let up_input_ref = NodeRef::<leptos::html::Input>::new();
    let wa_input_ref = NodeRef::<leptos::html::Input>::new();

    let from_platform = Signal::derive(move || match direction.get() {
        Direction::TgToWa => "tg",
        Direction::WaToTg => "wa",
    });
    let to_platform = Signal::derive(move || match direction.get() {
        Direction::TgToWa => "wa",
        Direction::WaToTg => "tg",
    });

    let toggle_theme = move |_| {
        let next = !dark.get();
        set_dark.set(next);
        apply_theme(next);
    };

    let toggle_lang = move |_| {
        let next = match lang.get() {
            Lang::En => Lang::Id,
            Lang::Id => Lang::En,
        };
        set_lang.set(next);
        apply_lang(next);
    };

    let swap_direction = move |_| {
        set_direction.update(|d| {
            *d = match *d {
                Direction::TgToWa => Direction::WaToTg,
                Direction::WaToTg => Direction::TgToWa,
            };
        });
    };

    let start_tg_convert = move |pack_name: String, title: String, author: String, idxs: Vec<usize>| {
        save_author(&author);
        set_tg_convert_err.set(None);
        set_tg_sync_notice.set(None);
        set_tg_converting.set(true);
        spawn_local(async move {
            match api::convert_tg_to_wa_packs(&pack_name, &title, &author, &idxs).await {
                Ok(res) => set_tg_packs_res.set(Some(res)),
                Err(msg) => set_tg_convert_err.set(Some(msg)),
            }
            set_tg_converting.set(false);
        });
    };

    let run_inspect = move |raw_link: String, auto_convert: bool| {
        let l = lang.get();
        let trimmed = raw_link.trim().to_string();
        if trimmed.is_empty() {
            set_inspect_err.set(Some(
                tr(
                    l,
                    "Paste a Telegram sticker pack link first (for example: https://t.me/addstickers/Animals).",
                    "Tempel link pack Telegram dulu (contoh: https://t.me/addstickers/Animals).",
                )
                .into(),
            ));
            return;
        }
        set_inspect_err.set(None);
        set_tg_convert_err.set(None);
        set_tg_sync_notice.set(None);
        if auto_convert {
            set_tg_packs_res.set(None);
        }
        set_inspect_loading.set(true);
        spawn_local(async move {
            match api::inspect_telegram_pack(&trimmed).await {
                Ok(resp) => {
                    let all_idxs: Vec<usize> = resp.stickers.iter().map(|s| s.index).collect();
                    let all_set: BTreeSet<usize> = all_idxs.iter().copied().collect();
                    set_selected.set(all_set);

                    // Auto-fill Pack Name if empty or still matching previous loaded pack.
                    let cur_title = tg_title.get_untracked();
                    let prev_title = pack.get_untracked().map(|p| p.title);
                    let use_title = if cur_title.trim().is_empty()
                        || prev_title.as_deref() == Some(cur_title.as_str())
                    {
                        set_tg_title.set(resp.title.clone());
                        resp.title.clone()
                    } else {
                        cur_title
                    };

                    let pack_name = resp.name.clone();
                    set_pack.set(Some(resp));
                    set_inspect_loading.set(false);

                    if auto_convert {
                        if all_idxs.len() < 3 {
                            set_tg_convert_err.set(Some(
                                tr(
                                    l,
                                    "Pack has fewer than 3 stickers (WhatsApp requires at least 3).",
                                    "Pack berisi kurang dari 3 stiker (minimal WhatsApp 3 stiker).",
                                )
                                .into(),
                            ));
                        } else {
                            let author = {
                                let a = home_author.get_untracked().trim().to_string();
                                if a.is_empty() { "STIXK".into() } else { a }
                            };
                            start_tg_convert(pack_name, use_title, author, all_idxs);
                        }
                    }
                    return;
                }
                Err(msg) => {
                    set_pack.set(None);
                    set_inspect_err.set(Some(msg));
                }
            }
            set_inspect_loading.set(false);
        });
    };

    let on_inspect_submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        run_inspect(tg_link.get(), true);
    };

    let on_convert_selected_tg = move |_| {
        let l = lang.get();
        let Some(p) = pack.get() else { return };
        let idxs: Vec<usize> = selected.get().into_iter().collect();
        if idxs.len() < 3 {
            set_tg_convert_err.set(Some(
                tr(
                    l,
                    "Select at least 3 stickers to meet WhatsApp pack requirements.",
                    "Pilih minimal 3 stiker agar memenuhi syarat pack WhatsApp.",
                )
                .into(),
            ));
            return;
        }
        let author = {
            let a = home_author.get().trim().to_string();
            if a.is_empty() { "STIXK".into() } else { a }
        };
        let title = {
            let t = tg_title.get().trim().to_string();
            if t.is_empty() { p.title.clone() } else { t }
        };
        start_tg_convert(p.name.clone(), title, author, idxs);
    };

    let on_up_files_pick = move |ev: Event| {
        let input: HtmlInputElement = ev.target().unwrap().unchecked_into();
        let picked = files_from_list(input.files());
        if !picked.is_empty() {
            set_up_err.set(None);
            set_up_files.update(|v| v.extend(picked));
        }
        input.set_value("");
    };

    let on_up_drop = move |ev: DragEvent| {
        ev.prevent_default();
        set_up_drag_over.set(false);
        if let Some(dt) = ev.data_transfer() {
            let dropped = files_from_list(dt.files());
            if !dropped.is_empty() {
                set_up_err.set(None);
                set_up_files.update(|v| v.extend(dropped));
            }
        }
    };

    let on_convert_files_to_wa = move |_| {
        let l = lang.get();
        let files = up_files.get();
        if files.len() < 3 {
            set_up_err.set(Some(
                tr(
                    l,
                    "Add at least 3 images, GIFs, .tgs, or .webm files to create a WhatsApp pack.",
                    "Tambahkan minimal 3 file gambar, GIF, .tgs, atau .webm untuk membuat pack WhatsApp.",
                )
                .into(),
            ));
            return;
        }
        let title = {
            let t = up_title.get().trim().to_string();
            if t.is_empty() { "My Pack".into() } else { t }
        };
        let author = {
            let a = home_author.get().trim().to_string();
            if a.is_empty() { "STIXK".into() } else { a }
        };
        save_author(&author);
        set_up_err.set(None);
        set_up_sync_notice.set(None);
        set_up_packs_res.set(None);
        set_up_loading.set(true);
        spawn_local(async move {
            match api::convert_files_to_wa_packs(&title, &author, &files).await {
                Ok(res) => set_up_packs_res.set(Some(res)),
                Err(msg) => set_up_err.set(Some(msg)),
            }
            set_up_loading.set(false);
        });
    };

    let on_wa_files_pick = move |ev: Event| {
        let input: HtmlInputElement = ev.target().unwrap().unchecked_into();
        let picked = files_from_list(input.files());
        if !picked.is_empty() {
            set_wa_err.set(None);
            set_wa_files.update(|v| v.extend(picked));
        }
        input.set_value("");
    };

    let on_wa_drop = move |ev: DragEvent| {
        ev.prevent_default();
        set_wa_drag_over.set(false);
        if let Some(dt) = ev.data_transfer() {
            let dropped = files_from_list(dt.files());
            if !dropped.is_empty() {
                set_wa_err.set(None);
                set_wa_files.update(|v| v.extend(dropped));
            }
        }
    };

    let on_convert_wa_to_tg = move |_| {
        let l = lang.get();
        let files = wa_files.get();
        if files.is_empty() {
            set_wa_err.set(Some(
                tr(
                    l,
                    "Upload at least 1 .wastickers pack or image (.webp, .png, .jpg) first.",
                    "Upload minimal 1 file .wastickers atau gambar (.webp, .png, .jpg) terlebih dulu.",
                )
                .into(),
            ));
            return;
        }
        set_wa_err.set(None);
        set_wa_outcome.set(None);
        set_wa_loading.set(true);
        spawn_local(async move {
            match api::convert_wa_to_tg(&files).await {
                Ok(out) => set_wa_outcome.set(Some(out)),
                Err(msg) => set_wa_err.set(Some(msg)),
            }
            set_wa_loading.set(false);
        });
    };

    view! {
        <a class="skip-link" href="#converter">
            {move || tr(lang.get(), "Skip to converter", "Langsung ke konverter")}
        </a>

        <header class="topbar">
            <div class="brand-ribbon" aria-hidden="true"></div>
            <div class="shell topbar-inner">
                <a class="brand" href="#converter">
                    <img src="/stixk-icon.svg" width="34" height="34" alt="" fetchpriority="high" />
                    <span class="brand-wordmark">"STIXK"</span>
                </a>
                <nav class="topnav" aria-label="Main navigation">
                    <a class="nav-link" href="#converter">
                        {move || tr(lang.get(), "Converter", "Konverter")}
                    </a>
                    <a class="nav-link" href="#format-rules">
                        {move || tr(lang.get(), "Format Rules", "Aturan Format")}
                    </a>
                    <a class="nav-link" href=LATEST_RELEASE_URL target="_blank" rel="noopener noreferrer">
                        {move || tr(lang.get(), "Android APK", "APK Android")}
                    </a>
                    <button
                        type="button"
                        class="theme-btn mono"
                        aria-label="Switch language between English and Indonesian"
                        on:click=toggle_lang
                    >
                        {move || match lang.get() { Lang::En => "EN / ID", Lang::Id => "ID / EN" }}
                    </button>
                    <button
                        type="button"
                        class="theme-btn"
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
                </nav>
            </div>
        </header>

        <main id="converter">
            <div class="shell">
                <section class="hero-band">
                    <div class="hero-grid">
                        <div class="hero-copy">
                            <h1>
                                {move || tr(
                                    lang.get(),
                                    "Move Sticker Packs Between Telegram and WhatsApp",
                                    "Pindahkan Pack Stiker Telegram dan WhatsApp",
                                )}
                            </h1>
                            <p class="hero-lead">
                                {move || tr(
                                    lang.get(),
                                    "Convert packs once into WhatsApp-ready packs, sync straight into the STIXK Android app for 1-tap Add to WhatsApp, or download .wastickers and Telegram .zip files.",
                                    "Konversi pack sekali jadi paket siap pakai, sinkron langsung ke aplikasi Android STIXK untuk 1-tap Tambah ke WhatsApp, atau unduh file .wastickers dan .zip Telegram.",
                                )}
                            </p>
                            <div class="format-strip" aria-label="Supported formats">
                                <span class="format-chip mono">
                                    {move || tr(lang.get(), "Static .webp / .png", "Statis .webp / .png")}
                                </span>
                                <span class="format-chip mono">"Lottie .tgs"</span>
                                <span class="format-chip mono">"Video .webm VP9"</span>
                                <span class="format-chip mono">".wastickers <-> .zip"</span>
                            </div>
                        </div>

                        <aside class="spec-stamp" aria-label="Active output target limits">
                            <div
                                class="spec-stamp-head"
                                data-dir=move || match direction.get() { Direction::TgToWa => "tg-wa", Direction::WaToTg => "wa-tg" }
                            >
                                <div class="spec-stamp-brand">
                                    <img src="/stixk-icon.svg" width="34" height="34" alt="" />
                                    <span>
                                        <span class="spec-stamp-title">
                                            {move || match direction.get() {
                                                Direction::TgToWa => "Target: WhatsApp",
                                                Direction::WaToTg => "Target: Telegram",
                                            }}
                                        </span>
                                        <span class="spec-stamp-sub">
                                            {move || match (lang.get(), direction.get()) {
                                                (Lang::En, Direction::TgToWa) => "Splits into Name 1, Name 2 at 30 stickers",
                                                (Lang::En, Direction::WaToTg) => "Ready to upload via @Stickers",
                                                (Lang::Id, Direction::TgToWa) => "Pecah otomatis jadi Nama 1, Nama 2 per 30",
                                                (Lang::Id, Direction::WaToTg) => "Siap upload lewat @Stickers",
                                            }}
                                        </span>
                                    </span>
                                </div>
                                <span class="stamp-tag mono">
                                    {move || match direction.get() { Direction::TgToWa => ".wastickers", Direction::WaToTg => ".zip" }}
                                </span>
                            </div>
                            <div class="spec-stamp-body">
                                <div class="stamp-cell">
                                    <span class="stamp-k">{move || tr(lang.get(), "Canvas", "Kanvas")}</span>
                                    <span class="stamp-v mono">
                                        {move || match (lang.get(), direction.get()) {
                                            (_, Direction::TgToWa) => "512 x 512 px",
                                            (Lang::En, Direction::WaToTg) => "512 px long side",
                                            (Lang::Id, Direction::WaToTg) => "Sisi 512 px",
                                        }}
                                    </span>
                                </div>
                                <div class="stamp-cell">
                                    <span class="stamp-k">{move || tr(lang.get(), "Static cap", "Batas statis")}</span>
                                    <span class="stamp-v mono">
                                        {move || match direction.get() { Direction::TgToWa => "<= 100 KB", Direction::WaToTg => "<= 512 KB" }}
                                    </span>
                                </div>
                                <div class="stamp-cell">
                                    <span class="stamp-k">{move || tr(lang.get(), "Animated cap", "Batas animasi")}</span>
                                    <span class="stamp-v mono">
                                        {move || match direction.get() { Direction::TgToWa => "<= 500 KB", Direction::WaToTg => "<= 256 KB VP9" }}
                                    </span>
                                </div>
                                <div class="stamp-cell">
                                    <span class="stamp-k">{move || tr(lang.get(), "Max duration", "Durasi maksimal")}</span>
                                    <span class="stamp-v mono">
                                        {move || match (lang.get(), direction.get()) {
                                            (Lang::En, Direction::TgToWa) => "<= 10 sec",
                                            (Lang::En, Direction::WaToTg) => "<= 3 sec",
                                            (Lang::Id, Direction::TgToWa) => "<= 10 detik",
                                            (Lang::Id, Direction::WaToTg) => "<= 3 detik",
                                        }}
                                    </span>
                                </div>
                            </div>
                        </aside>
                    </div>
                </section>

                <section class="bridge" aria-label="Conversion direction">
                    <button
                        type="button"
                        class="bridge-side"
                        data-platform=move || from_platform.get()
                        on:click=swap_direction
                    >
                        <span class="bridge-left">
                            <PlatformIcon platform=from_platform />
                            <span>
                                <span class="bridge-role">{move || tr(lang.get(), "From", "Asal")}</span>
                                <span class="bridge-name">
                                    {move || match direction.get() { Direction::TgToWa => "Telegram", Direction::WaToTg => "WhatsApp" }}
                                </span>
                            </span>
                        </span>
                        <span class="bridge-tag mono">
                            {move || match direction.get() { Direction::TgToWa => ".webp / .tgs / .webm", Direction::WaToTg => ".wastickers / .webp" }}
                        </span>
                    </button>

                    <button
                        type="button"
                        class="swap-btn"
                        data-swapped=move || (direction.get() == Direction::WaToTg).to_string()
                        aria-label="Swap conversion direction between Telegram and WhatsApp"
                        on:click=swap_direction
                    >
                        <svg class="swap-icon" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="square" aria-hidden="true">
                            <path d="M4 7h15M15 3l4 4-4 4" />
                            <path d="M20 17H5M9 13l-4 4 4 4" />
                        </svg>
                        <span>{move || tr(lang.get(), "Swap", "Tukar arah")}</span>
                    </button>

                    <button
                        type="button"
                        class="bridge-side"
                        data-platform=move || to_platform.get()
                        on:click=swap_direction
                    >
                        <span class="bridge-left">
                            <PlatformIcon platform=to_platform />
                            <span>
                                <span class="bridge-role">{move || tr(lang.get(), "To", "Tujuan")}</span>
                                <span class="bridge-name">
                                    {move || match direction.get() { Direction::TgToWa => "WhatsApp", Direction::WaToTg => "Telegram" }}
                                </span>
                            </span>
                        </span>
                        <span class="bridge-tag mono">
                            {move || match direction.get() { Direction::TgToWa => "WhatsApp / .wastickers", Direction::WaToTg => ".zip (.webp / .webm)" }}
                        </span>
                    </button>
                </section>

                <section class="workbench" aria-label="Conversion workbench">
                    <div
                        class="workbench-seam"
                        data-dir=move || match direction.get() { Direction::TgToWa => "tg-wa", Direction::WaToTg => "wa-tg" }
                        aria-hidden="true"
                    ></div>

                    {move || match direction.get() {
                        Direction::TgToWa => view! {
                            <div class="workbench-tabs" role="tablist" aria-label="Sticker source for WhatsApp">
                                <button
                                    type="button"
                                    role="tab"
                                    class="tab-btn"
                                    aria-selected=move || (tg_mode.get() == TgInputMode::Link).to_string()
                                    on:click=move |_| set_tg_mode.set(TgInputMode::Link)
                                >
                                    {move || tr(lang.get(), "Telegram Pack Link", "Link Pack Telegram")}
                                </button>
                                <button
                                    type="button"
                                    role="tab"
                                    class="tab-btn"
                                    aria-selected=move || (tg_mode.get() == TgInputMode::Files).to_string()
                                    on:click=move |_| set_tg_mode.set(TgInputMode::Files)
                                >
                                    {move || tr(lang.get(), "Upload Files to WhatsApp", "Upload File ke WhatsApp")}
                                </button>
                            </div>

                            <div class="workbench-body">
                                {move || match tg_mode.get() {
                                    TgInputMode::Link => view! {
                                        <form on:submit=on_inspect_submit>
                                            <div class="field-group">
                                                <label class="field-label" for="tg-link-input">
                                                    {move || tr(lang.get(), "Telegram pack link or short name", "Link atau nama pack Telegram")}
                                                </label>
                                                <input
                                                    id="tg-link-input"
                                                    type="text"
                                                    class="text-input"
                                                    placeholder="https://t.me/addstickers/Animals"
                                                    prop:value=move || tg_link.get()
                                                    on:input=move |ev| set_tg_link.set(event_target_value(&ev))
                                                    disabled=move || inspect_loading.get() || tg_converting.get()
                                                />
                                                <p class="field-hint">
                                                    {move || tr(
                                                        lang.get(),
                                                        "Accepts t.me/addstickers/NAME, tg://addstickers?set=NAME, or a public pack name.",
                                                        "Menerima tautan t.me/addstickers/NAMA, tg://addstickers?set=NAMA, atau nama pack publik.",
                                                    )}
                                                </p>
                                            </div>

                                            <div class="fields-two">
                                                <div class="field-group">
                                                    <label class="field-label" for="tg-pack-title">
                                                        {move || tr(lang.get(), "Pack name", "Nama pack")}
                                                    </label>
                                                    <input
                                                        id="tg-pack-title"
                                                        type="text"
                                                        class="text-input"
                                                        placeholder=move || tr(lang.get(), "Auto (from pack title)", "Otomatis (judul pack)")
                                                        prop:value=move || tg_title.get()
                                                        on:input=move |ev| set_tg_title.set(event_target_value(&ev))
                                                        disabled=move || tg_converting.get()
                                                    />
                                                </div>
                                                <div class="field-group">
                                                    <label class="field-label" for="tg-pack-author">
                                                        {move || tr(lang.get(), "Author", "Author")}
                                                    </label>
                                                    <input
                                                        id="tg-pack-author"
                                                        type="text"
                                                        class="text-input"
                                                        placeholder="STIXK"
                                                        prop:value=move || home_author.get()
                                                        on:input=move |ev| set_home_author.set(event_target_value(&ev))
                                                        disabled=move || tg_converting.get()
                                                    />
                                                </div>
                                            </div>

                                            <div class="action-bar">
                                                <button
                                                    type="submit"
                                                    class="btn-primary"
                                                    data-tone="tg"
                                                    disabled=move || inspect_loading.get() || tg_converting.get()
                                                >
                                                    {move || match (lang.get(), inspect_loading.get(), tg_converting.get()) {
                                                        (Lang::En, true, _) => "Fetching...",
                                                        (Lang::En, _, true) => "Converting...",
                                                        (Lang::En, false, false) => "Fetch & Convert",
                                                        (Lang::Id, true, _) => "Memuat...",
                                                        (Lang::Id, _, true) => "Mengonversi...",
                                                        (Lang::Id, false, false) => "Muat & Konversi",
                                                    }}
                                                </button>
                                                <button
                                                    type="button"
                                                    class="btn-secondary"
                                                    disabled=move || inspect_loading.get() || tg_converting.get()
                                                    on:click=move |_| run_inspect(tg_link.get(), false)
                                                >
                                                    {move || tr(lang.get(), "Pick Stickers", "Pilih Stiker")}
                                                </button>
                                            </div>
                                        </form>

                                        <div class="example-row">
                                            <span class="example-label">
                                                {move || tr(lang.get(), "Try a public pack:", "Coba pack publik:")}
                                            </span>
                                            <button
                                                type="button"
                                                class="btn-chip"
                                                disabled=move || inspect_loading.get() || tg_converting.get()
                                                on:click=move |_| {
                                                    let u = "https://t.me/addstickers/Animals".to_string();
                                                    set_tg_link.set(u.clone());
                                                    run_inspect(u, false);
                                                }
                                            >
                                                {move || tr(lang.get(), "Animals (static)", "Animals (statis)")}
                                            </button>
                                            <button
                                                type="button"
                                                class="btn-chip"
                                                disabled=move || inspect_loading.get() || tg_converting.get()
                                                on:click=move |_| {
                                                    let u = "https://t.me/addstickers/HotCherry".to_string();
                                                    set_tg_link.set(u.clone());
                                                    run_inspect(u, false);
                                                }
                                            >
                                                {move || tr(lang.get(), "HotCherry (.tgs animated)", "HotCherry (animasi .tgs)")}
                                            </button>
                                        </div>

                                        {move || inspect_loading.get().then(|| view! {
                                            <div class="status-box" role="status" aria-live="polite">
                                                <span>
                                                    <span class="status-prefix">{move || tr(lang.get(), "Loading:", "Memuat:")}</span>
                                                    {move || tr(lang.get(), "Fetching sticker list from Telegram...", "Mengambil daftar stiker dari Telegram...")}
                                                </span>
                                            </div>
                                        })}

                                        {move || tg_converting.get().then(|| view! {
                                            <div class="status-box" role="status" aria-live="polite">
                                                <span>
                                                    <span class="status-prefix">{move || tr(lang.get(), "Converting:", "Konversi:")}</span>
                                                    {move || match lang.get() {
                                                        Lang::En => format!("Converting {} stickers into ready WhatsApp packs...", selected.get().len()),
                                                        Lang::Id => format!("Mengonversi {} stiker menjadi pack WhatsApp siap pakai...", selected.get().len()),
                                                    }}
                                                </span>
                                            </div>
                                        })}

                                        {move || inspect_err.get().map(|err| view! {
                                            <div class="status-box" data-kind="error" role="alert">
                                                <span>
                                                    <span class="status-prefix">{move || tr(lang.get(), "Error:", "Gagal:")}</span>
                                                    {err}
                                                </span>
                                            </div>
                                        })}

                                        {move || tg_convert_err.get().map(|err| view! {
                                            <div class="status-box" data-kind="error" role="alert">
                                                <span>
                                                    <span class="status-prefix">{move || tr(lang.get(), "Error:", "Gagal:")}</span>
                                                    {err}
                                                </span>
                                            </div>
                                        })}

                                        {move || tg_packs_res.get().map(|res| view! {
                                            <ReadyPacksPanel
                                                result=res
                                                lang=lang
                                                sync_notice=tg_sync_notice
                                                set_sync_notice=set_tg_sync_notice
                                            />
                                        })}

                                        {move || match pack.get() {
                                            None if !inspect_loading.get() && !tg_converting.get() && tg_packs_res.get().is_none() => view! {
                                                <div class="empty-sheet">
                                                    <h2>{move || tr(lang.get(), "Sticker sheet is empty", "Meja stiker masih kosong")}</h2>
                                                    <p>
                                                        {move || tr(
                                                            lang.get(),
                                                            "Paste a Telegram pack link above, customize Pack Name & Author if needed, then click Fetch & Convert or Pick Stickers.",
                                                            "Tempel tautan pack Telegram di atas, atur Nama Pack & Author bila perlu, lalu klik Muat & Konversi atau Pilih Stiker.",
                                                        )}
                                                    </p>
                                                </div>
                                            }.into_any(),
                                            None => ().into_any(),
                                            Some(p) => {
                                                let stickers = p.stickers.clone();
                                                let all_count = p.total;
                                                let stat_n = p.counts.static_count;
                                                let anim_n = p.counts.animated_count;
                                                let vid_n = p.counts.video_count;
                                                let p_title = p.title.clone();
                                                let p_name = p.name.clone();
                                                let all_indices: BTreeSet<usize> = stickers.iter().map(|s| s.index).collect();
                                                let first_30: BTreeSet<usize> = stickers.iter().take(30).map(|s| s.index).collect();

                                                view! {
                                                    <div class="pack-panel">
                                                        <div class="pack-header">
                                                            <div class="pack-meta">
                                                                <h2>{p_title}</h2>
                                                                <p class="pack-sub">
                                                                    <span class="pack-pill mono">{format!("@{p_name}")}</span>
                                                                    <span class="pack-pill mono">{format!("{all_count} total")}</span>
                                                                    {(stat_n > 0).then(|| view! {
                                                                        <span class="pack-pill mono">
                                                                            {move || format!("{stat_n} {}", tr(lang.get(), "static", "statis"))}
                                                                        </span>
                                                                    })}
                                                                    {(anim_n > 0).then(|| view! { <span class="pack-pill mono">{format!("{anim_n} .tgs")}</span> })}
                                                                    {(vid_n > 0).then(|| view! { <span class="pack-pill mono">{format!("{vid_n} .webm")}</span> })}
                                                                </p>
                                                            </div>

                                                            <div class="pack-toolbar">
                                                                <button
                                                                    type="button"
                                                                    class="btn-primary"
                                                                    data-tone="tg"
                                                                    disabled=move || tg_converting.get() || selected.get().len() < 3
                                                                    on:click=on_convert_selected_tg
                                                                >
                                                                    {move || {
                                                                        let n = selected.get().len();
                                                                        let pk = estimated_packs(n);
                                                                        if tg_converting.get() {
                                                                            tr(lang.get(), "Converting...", "Mengonversi...").to_string()
                                                                        } else if pk > 1 {
                                                                            match lang.get() {
                                                                                Lang::En => format!("Convert {n} ({pk} Packs)"),
                                                                                Lang::Id => format!("Konversi {n} ({pk} Pack)"),
                                                                            }
                                                                        } else {
                                                                            match lang.get() {
                                                                                Lang::En => format!("Convert {n} Stickers"),
                                                                                Lang::Id => format!("Konversi {n} Stiker"),
                                                                            }
                                                                        }
                                                                    }}
                                                                </button>
                                                            </div>
                                                        </div>

                                                        <div class="selection-bar">
                                                            <span class="mono">
                                                                {move || match lang.get() {
                                                                    Lang::En => format!("Selected: {} / {} stickers (splits into Name 1, Name 2 above 30)", selected.get().len(), all_count),
                                                                    Lang::Id => format!("Terpilih: {} / {} stiker (di atas 30 dipecah jadi Nama 1, Nama 2)", selected.get().len(), all_count),
                                                                }}
                                                            </span>
                                                            <div class="selection-actions">
                                                                <button
                                                                    type="button"
                                                                    class="btn-secondary"
                                                                    on:click=move |_| set_selected.set(all_indices.clone())
                                                                >
                                                                    {move || format!("{} ({all_count})", tr(lang.get(), "All", "Semua"))}
                                                                </button>
                                                                {(all_count > 30).then(|| view! {
                                                                    <button
                                                                        type="button"
                                                                        class="btn-secondary"
                                                                        on:click=move |_| set_selected.set(first_30.clone())
                                                                    >
                                                                        {move || tr(lang.get(), "First 30", "30 Pertama")}
                                                                    </button>
                                                                })}
                                                                <button
                                                                    type="button"
                                                                    class="btn-secondary"
                                                                    on:click=move |_| set_selected.set(BTreeSet::new())
                                                                >
                                                                    {move || tr(lang.get(), "Clear", "Batal pilih")}
                                                                </button>
                                                            </div>
                                                        </div>

                                                        <div class="sticker-grid" role="group" aria-label="Pack stickers">
                                                            {stickers.into_iter().map(|s| {
                                                                let idx = s.index;
                                                                let img_src = format!("/api/tg/file/{}", s.preview_file_id);
                                                                let kind_raw = s.kind.clone();
                                                                let alt_text = format!("Sticker #{}", idx + 1);
                                                                view! {
                                                                    <button
                                                                        type="button"
                                                                        class="sticker-tile"
                                                                        aria-pressed=move || selected.get().contains(&idx).to_string()
                                                                        on:click=move |_| {
                                                                            set_selected.update(|set| {
                                                                                if !set.remove(&idx) {
                                                                                    set.insert(idx);
                                                                                }
                                                                            });
                                                                        }
                                                                    >
                                                                        <span class="sticker-canvas">
                                                                            <img src=img_src width="74" height="74" loading="lazy" alt=alt_text />
                                                                        </span>
                                                                        <span class="sticker-foot">
                                                                            <span class="kind-tag mono">
                                                                                {move || match kind_raw.as_str() {
                                                                                    "tgs" => ".tgs",
                                                                                    "webm" => ".webm",
                                                                                    _ => tr(lang.get(), "Static", "Statis"),
                                                                                }}
                                                                            </span>
                                                                            {move || selected.get().contains(&idx).then(|| view! {
                                                                                <span class="check-mark">
                                                                                    {move || tr(lang.get(), "Picked", "Dipilih")}
                                                                                </span>
                                                                            })}
                                                                        </span>
                                                                    </button>
                                                                }
                                                            }).collect_view()}
                                                        </div>
                                                    </div>
                                                }.into_any()
                                            }
                                        }}
                                    }.into_any(),

                                    TgInputMode::Files => view! {
                                        <div
                                            class="dropzone"
                                            data-over=move || up_drag_over.get().to_string()
                                            on:dragover=move |ev: DragEvent| { ev.prevent_default(); set_up_drag_over.set(true); }
                                            on:dragleave=move |_| set_up_drag_over.set(false)
                                            on:drop=on_up_drop
                                        >
                                            <p class="dropzone-title">
                                                {move || tr(lang.get(), "Drop or pick sticker files here", "Pilih atau seret file stiker ke meja kerja")}
                                            </p>
                                            <p class="dropzone-sub">
                                                {move || tr(
                                                    lang.get(),
                                                    "Supports PNG, JPG, WebP, GIF, .tgs, and .webm. Minimum 3 files for a WhatsApp pack.",
                                                    "Mendukung PNG, JPG, WebP, GIF, .tgs, dan .webm. Minimal 3 file untuk membuat satu pack WhatsApp.",
                                                )}
                                            </p>
                                            <input
                                                node_ref=up_input_ref
                                                id="files-to-wa-input"
                                                type="file"
                                                multiple
                                                accept=".png,.jpg,.jpeg,.webp,.gif,.tgs,.webm,image/*,video/webm"
                                                class="file-input-hidden"
                                                on:change=on_up_files_pick
                                            />
                                            <button
                                                type="button"
                                                class="btn-secondary"
                                                on:click=move |_| {
                                                    if let Some(el) = up_input_ref.get() {
                                                        el.click();
                                                    }
                                                }
                                            >
                                                {move || tr(lang.get(), "Choose Files from Device", "Pilih File dari Perangkat")}
                                            </button>
                                        </div>

                                        <div class="fields-two">
                                            <div class="field-group">
                                                <label class="field-label" for="up-pack-title">
                                                    {move || tr(lang.get(), "Pack name", "Nama pack")}
                                                </label>
                                                <input
                                                    id="up-pack-title"
                                                    type="text"
                                                    class="text-input"
                                                    placeholder="My Pack"
                                                    prop:value=move || up_title.get()
                                                    on:input=move |ev| set_up_title.set(event_target_value(&ev))
                                                />
                                            </div>
                                            <div class="field-group">
                                                <label class="field-label" for="up-pack-author">
                                                    {move || tr(lang.get(), "Author", "Author")}
                                                </label>
                                                <input
                                                    id="up-pack-author"
                                                    type="text"
                                                    class="text-input"
                                                    placeholder="STIXK"
                                                    prop:value=move || home_author.get()
                                                    on:input=move |ev| set_home_author.set(event_target_value(&ev))
                                                />
                                            </div>
                                        </div>

                                        {move || {
                                            let list = up_files.get();
                                            if list.is_empty() {
                                                view! {
                                                    <div class="empty-sheet">
                                                        <h2>{move || tr(lang.get(), "No files selected yet", "Belum ada file dipilih")}</h2>
                                                        <p>
                                                            {move || tr(
                                                                lang.get(),
                                                                "Add at least 3 files. Static and animated stickers are separated automatically into distinct packs.",
                                                                "Tambahkan minimal 3 file. File statis dan animasi akan dipisah otomatis ke pack masing-masing.",
                                                            )}
                                                        </p>
                                                    </div>
                                                }.into_any()
                                            } else {
                                                view! {
                                                    <ul class="file-list" aria-label="Queued files">
                                                        {list.into_iter().enumerate().map(|(i, f)| {
                                                            let name = f.name();
                                                            let sz = format_kb(f.size());
                                                            let rm_label = format!("Remove {name}");
                                                            view! {
                                                                <li class="file-row">
                                                                    <span class="file-name">{name}</span>
                                                                    <span class="file-size mono">{sz}</span>
                                                                    <button
                                                                        type="button"
                                                                        class="btn-remove"
                                                                        aria-label=rm_label
                                                                        on:click=move |_| set_up_files.update(|v| { if i < v.len() { v.remove(i); } })
                                                                    >
                                                                        {move || tr(lang.get(), "Remove", "Hapus")}
                                                                    </button>
                                                                </li>
                                                            }
                                                        }).collect_view()}
                                                    </ul>
                                                }.into_any()
                                            }
                                        }}

                                        {move || up_loading.get().then(|| view! {
                                            <div class="status-box" role="status" aria-live="polite">
                                                <span>
                                                    <span class="status-prefix">{move || tr(lang.get(), "Working:", "Proses:")}</span>
                                                    {move || tr(lang.get(), "Converting files into ready WhatsApp packs...", "Mengonversi file menjadi pack WhatsApp siap pakai...")}
                                                </span>
                                            </div>
                                        })}

                                        {move || up_err.get().map(|err| view! {
                                            <div class="status-box" data-kind="error" role="alert">
                                                <span>
                                                    <span class="status-prefix">{move || tr(lang.get(), "Error:", "Gagal:")}</span>
                                                    {err}
                                                </span>
                                            </div>
                                        })}

                                        <div class="action-bar">
                                            <button
                                                type="button"
                                                class="btn-primary"
                                                data-tone="tg"
                                                disabled=move || up_loading.get() || up_files.get().len() < 3
                                                on:click=on_convert_files_to_wa
                                            >
                                                {move || {
                                                    let n = up_files.get().len();
                                                    let pk = estimated_packs(n);
                                                    if up_loading.get() {
                                                        tr(lang.get(), "Converting...", "Mengonversi...").to_string()
                                                    } else if pk > 1 {
                                                        match lang.get() {
                                                            Lang::En => format!("Convert {n} Files ({pk} Packs)"),
                                                            Lang::Id => format!("Konversi {n} File ({pk} Pack)"),
                                                        }
                                                    } else {
                                                        tr(lang.get(), "Convert to Packs", "Konversi ke Pack").to_string()
                                                    }
                                                }}
                                            </button>
                                            <button
                                                type="button"
                                                class="btn-secondary"
                                                disabled=move || up_files.get().is_empty() || up_loading.get()
                                                on:click=move |_| {
                                                    set_up_files.set(Vec::new());
                                                    set_up_err.set(None);
                                                    set_up_packs_res.set(None);
                                                    set_up_sync_notice.set(None);
                                                }
                                            >
                                                {move || tr(lang.get(), "Clear list", "Kosongkan daftar")}
                                            </button>
                                        </div>

                                        {move || up_packs_res.get().map(|res| view! {
                                            <ReadyPacksPanel
                                                result=res
                                                lang=lang
                                                sync_notice=up_sync_notice
                                                set_sync_notice=set_up_sync_notice
                                            />
                                        })}
                                    }.into_any(),
                                }}
                            </div>
                        }.into_any(),

                        Direction::WaToTg => view! {
                            <div class="workbench-body">
                                <div
                                    class="dropzone"
                                    data-over=move || wa_drag_over.get().to_string()
                                    on:dragover=move |ev: DragEvent| { ev.prevent_default(); set_wa_drag_over.set(true); }
                                    on:dragleave=move |_| set_wa_drag_over.set(false)
                                    on:drop=on_wa_drop
                                >
                                    <p class="dropzone-title">
                                        {move || tr(lang.get(), "Upload .wastickers pack or WhatsApp sticker files", "Upload pack .wastickers atau file stiker WhatsApp")}
                                    </p>
                                    <p class="dropzone-sub">
                                        {move || tr(
                                            lang.get(),
                                            "Static stickers become 512px WebP (<= 512 KB). Animated .webp stickers become transparent VP9 WebM (<= 3s, <= 256 KB).",
                                            "Stiker statis diubah menjadi WebP 512px (<= 512 KB). Stiker animasi .webp diubah menjadi WebM VP9 transparan (<= 3 detik, <= 256 KB).",
                                        )}
                                    </p>
                                    <input
                                        node_ref=wa_input_ref
                                        id="wa-to-tg-input"
                                        type="file"
                                        multiple
                                        accept=".wastickers,.webp,.png,.jpg,.jpeg,image/*"
                                        class="file-input-hidden"
                                        on:change=on_wa_files_pick
                                    />
                                    <button
                                        type="button"
                                        class="btn-secondary"
                                        on:click=move |_| {
                                            if let Some(el) = wa_input_ref.get() {
                                                el.click();
                                            }
                                        }
                                    >
                                        {move || tr(lang.get(), "Choose .wastickers or Images", "Pilih .wastickers atau Gambar")}
                                    </button>
                                </div>

                                {move || {
                                    let list = wa_files.get();
                                    if list.is_empty() {
                                        view! {
                                            <div class="empty-sheet">
                                                <h2>{move || tr(lang.get(), "No WhatsApp files added yet", "Belum ada file WhatsApp yang dimasukkan")}</h2>
                                                <p>
                                                    {move || tr(
                                                        lang.get(),
                                                        "Select a .wastickers archive or individual .webp images to download a Telegram-ready zip.",
                                                        "Pilih file .wastickers atau kumpulan .webp, lalu unduh zip berisi file yang sudah sesuai batas Telegram.",
                                                    )}
                                                </p>
                                            </div>
                                        }.into_any()
                                    } else {
                                        view! {
                                            <ul class="file-list" aria-label="WhatsApp files">
                                                {list.into_iter().enumerate().map(|(i, f)| {
                                                    let name = f.name();
                                                    let sz = format_kb(f.size());
                                                    let rm_label = format!("Remove {name}");
                                                    view! {
                                                        <li class="file-row">
                                                            <span class="file-name">{name}</span>
                                                            <span class="file-size mono">{sz}</span>
                                                            <button
                                                                type="button"
                                                                class="btn-remove"
                                                                aria-label=rm_label
                                                                on:click=move |_| set_wa_files.update(|v| { if i < v.len() { v.remove(i); } })
                                                            >
                                                                {move || tr(lang.get(), "Remove", "Hapus")}
                                                            </button>
                                                        </li>
                                                    }
                                                }).collect_view()}
                                            </ul>
                                        }.into_any()
                                    }
                                }}

                                {move || wa_loading.get().then(|| view! {
                                    <div class="status-box" role="status" aria-live="polite">
                                        <span>
                                            <span class="status-prefix">{move || tr(lang.get(), "Working:", "Proses:")}</span>
                                            {move || tr(lang.get(), "Converting to Telegram format (.webp / .webm)...", "Mengonversi ke format Telegram (.webp / .webm)...")}
                                        </span>
                                    </div>
                                })}

                                {move || wa_err.get().map(|err| view! {
                                    <div class="status-box" data-kind="error" role="alert">
                                        <span>
                                            <span class="status-prefix">{move || tr(lang.get(), "Error:", "Gagal:")}</span>
                                            {err}
                                        </span>
                                    </div>
                                })}

                                {move || wa_outcome.get().map(|out| {
                                    let url = out.blob_url.clone();
                                    let fname = out.filename.clone();
                                    let out_c = out.clone();
                                    view! {
                                        <div class="status-box" data-kind="success-tg" role="status">
                                            <span>
                                                <span class="status-prefix">{move || tr(lang.get(), "Done:", "Selesai:")}</span>
                                                {move || match lang.get() {
                                                    Lang::En => format!("{} ({} stickers ready for @Stickers)", out_c.filename, out_c.stickers),
                                                    Lang::Id => format!("{} ({} stiker siap upload ke @Stickers)", out_c.filename, out_c.stickers),
                                                }}
                                            </span>
                                            <a class="btn-secondary" href=url download=fname>
                                                {move || tr(lang.get(), "Download again", "Unduh ulang")}
                                            </a>
                                        </div>
                                    }
                                })}

                                <div class="action-bar">
                                    <button
                                        type="button"
                                        class="btn-primary"
                                        data-tone="tg"
                                        disabled=move || wa_loading.get() || wa_files.get().is_empty()
                                        on:click=on_convert_wa_to_tg
                                    >
                                        {move || match (lang.get(), wa_loading.get()) {
                                            (Lang::En, true) => "Converting...",
                                            (Lang::En, false) => "Convert & Download Telegram Zip",
                                            (Lang::Id, true) => "Mengonversi...",
                                            (Lang::Id, false) => "Konversi & Unduh Zip Telegram",
                                        }}
                                    </button>
                                    <button
                                        type="button"
                                        class="btn-secondary"
                                        disabled=move || wa_files.get().is_empty() || wa_loading.get()
                                        on:click=move |_| { set_wa_files.set(Vec::new()); set_wa_err.set(None); set_wa_outcome.set(None); }
                                    >
                                        {move || tr(lang.get(), "Clear list", "Kosongkan daftar")}
                                    </button>
                                </div>
                            </div>
                        }.into_any(),
                    }}
                </section>
            </div>

            <section id="format-rules" class="rules-band">
                <div class="shell rules-spread">
                    <div class="rules-intro">
                        <h2>
                            {move || tr(lang.get(), "Format Rules Handled Automatically", "Aturan Format yang Dibereskan Otomatis")}
                        </h2>
                        <p>
                            {move || tr(
                                lang.get(),
                                "Every sticker is resized, re-encoded, trimmed, and split into valid pack sizes by the Rust engine so imports pass without rejection.",
                                "Setiap stiker diatur ulang ukuran, kualitas, frame rate, dan pembagian pack-nya di sisi Rust sebelum dikemas, supaya tidak ditolak saat diimpor.",
                            )}
                        </p>
                        <div class="workflow-box">
                            <h3>{move || tr(lang.get(), "Web + Android App Sync", "Sinkronisasi Web + APK Android")}</h3>
                            <p>
                                {move || tr(
                                    lang.get(),
                                    "Tap Add to WhatsApp on any converted pack: on Android with STIXK installed, the pack syncs straight to the app and opens WhatsApp automatically. Without the app, you are sent to the latest APK release, or download .wastickers directly.",
                                    "Ketuk Tambah ke WhatsApp di pack yang sudah jadi: di Android dengan STIXK terpasang, pack langsung tersinkron ke aplikasi dan membuka dialog WhatsApp. Jika belum terpasang, otomatis diarahkan ke rilis APK terbaru, atau unduh .wastickers.",
                                )}
                            </p>
                        </div>
                    </div>

                    <div class="rules-ledgers">
                        <article class="rule-panel">
                            <div class="rule-panel-head">
                                <h3>{move || tr(lang.get(), "WhatsApp Spec", "Format WhatsApp")}</h3>
                                <span class="platform-label mono" data-tone="wa">".wastickers"</span>
                            </div>
                            <dl class="spec-list">
                                <div class="spec-row"><dt>{move || tr(lang.get(), "Dimensions", "Dimensi stiker")}</dt><dd class="mono">"512 x 512 px (WebP)"</dd></div>
                                <div class="spec-row"><dt>{move || tr(lang.get(), "Static limit", "Batas statis")}</dt><dd class="mono">"<= 100 KB"</dd></div>
                                <div class="spec-row"><dt>{move || tr(lang.get(), "Animated limit", "Batas animasi")}</dt><dd class="mono">{move || tr(lang.get(), "<= 500 KB, <= 10s", "<= 500 KB, <= 10 dtk")}</dd></div>
                                <div class="spec-row"><dt>{move || tr(lang.get(), "Tray icon", "Ikon tray")}</dt><dd class="mono">"96 x 96 px PNG, <= 50 KB"</dd></div>
                                <div class="spec-row"><dt>{move || tr(lang.get(), "Pack size", "Isi pack")}</dt><dd class="mono">{move || tr(lang.get(), "3 - 30, static or animated only", "3 - 30, pisah statis & animasi")}</dd></div>
                            </dl>
                        </article>

                        <article class="rule-panel">
                            <div class="rule-panel-head">
                                <h3>{move || tr(lang.get(), "Telegram Spec", "Format Telegram")}</h3>
                                <span class="platform-label mono" data-tone="tg">".webp / .webm"</span>
                            </div>
                            <dl class="spec-list">
                                <div class="spec-row"><dt>{move || tr(lang.get(), "Dimensions", "Dimensi stiker")}</dt><dd class="mono">{move || tr(lang.get(), "512 px longest side", "Sisi terpanjang 512 px")}</dd></div>
                                <div class="spec-row"><dt>{move || tr(lang.get(), "Static limit", "Batas statis")}</dt><dd class="mono">"<= 512 KB (WebP)"</dd></div>
                                <div class="spec-row"><dt>{move || tr(lang.get(), "Video limit", "Batas video")}</dt><dd class="mono">"<= 256 KB (VP9 alpha)"</dd></div>
                                <div class="spec-row"><dt>{move || tr(lang.get(), "Duration & FPS", "Durasi & fps")}</dt><dd class="mono">{move || tr(lang.get(), "<= 3s, <= 30 fps, muted", "<= 3 dtk, <= 30 fps, mute")}</dd></div>
                                <div class="spec-row"><dt>{move || tr(lang.get(), "Upload", "Upload")}</dt><dd>{move || tr(lang.get(), "Send zip files to @Stickers", "Kirim isi zip lewat @Stickers")}</dd></div>
                            </dl>
                        </article>
                    </div>
                </div>
            </section>
        </main>

        <footer class="site-footer">
            <div class="shell footer-inner">
                <p>{move || tr(lang.get(), "STIXK, Rust-based sticker converter (Axum + Leptos WASM).", "STIXK, konverter stiker berbasis Rust (Axum + Leptos WASM).")}</p>
                <p><a class="nav-link" href="#converter">{move || tr(lang.get(), "Back to top", "Kembali ke atas")}</a></p>
            </div>
        </footer>
    }
}

fn main() {
    leptos::mount::mount_to_body(App);
}

//! Aplikasi Web STIXK (Leptos CSR WASM): konverter stiker dua arah Telegram <-> WhatsApp.

mod api;

use api::{DownloadOutcome, InspectResp};
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::collections::BTreeSet;
use wasm_bindgen::JsCast;
use web_sys::{DragEvent, Event, File, HtmlInputElement};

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

fn read_initial_dark() -> bool {
    let Some(win) = web_sys::window() else { return false };
    if let Some(doc_el) = win.document().and_then(|d| d.document_element()) {
        if let Some(attr) = doc_el.get_attribute("data-theme") {
            return attr == "dark";
        }
    }
    false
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

/// Ikon platform yang relevan secara langsung: pesawat kertas (Telegram) dan balon pesan (WhatsApp).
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

#[component]
fn App() -> impl IntoView {
    let (dark, set_dark) = signal(read_initial_dark());
    let (direction, set_direction) = signal(Direction::TgToWa);
    let (tg_mode, set_tg_mode) = signal(TgInputMode::Link);

    // State: TG Link -> WA
    let (tg_link, set_tg_link) = signal(String::new());
    let (tg_author, set_tg_author) = signal(String::from("STIXK"));
    let (inspect_loading, set_inspect_loading) = signal(false);
    let (inspect_err, set_inspect_err) = signal(Option::<String>::None);
    let (pack, set_pack) = signal(Option::<InspectResp>::None);
    let (selected, set_selected) = signal(BTreeSet::<usize>::new());
    let (tg_converting, set_tg_converting) = signal(false);
    let (tg_convert_err, set_tg_convert_err) = signal(Option::<String>::None);
    let (tg_outcome, set_tg_outcome) = signal(Option::<DownloadOutcome>::None);

    // State: Upload Files -> WA
    let (up_title, set_up_title) = signal(String::from("Pack Saya"));
    let (up_author, set_up_author) = signal(String::from("STIXK"));
    let (up_files, set_up_files) = signal_local(Vec::<File>::new());
    let (up_drag_over, set_up_drag_over) = signal(false);
    let (up_loading, set_up_loading) = signal(false);
    let (up_err, set_up_err) = signal(Option::<String>::None);
    let (up_outcome, set_up_outcome) = signal(Option::<DownloadOutcome>::None);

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

    let swap_direction = move |_| {
        set_direction.update(|d| {
            *d = match *d {
                Direction::TgToWa => Direction::WaToTg,
                Direction::WaToTg => Direction::TgToWa,
            };
        });
    };

    let run_inspect = move |raw_link: String| {
        let trimmed = raw_link.trim().to_string();
        if trimmed.is_empty() {
            set_inspect_err.set(Some("Tempel link pack Telegram dulu (contoh: https://t.me/addstickers/Animals).".into()));
            return;
        }
        set_inspect_err.set(None);
        set_tg_convert_err.set(None);
        set_tg_outcome.set(None);
        set_inspect_loading.set(true);
        spawn_local(async move {
            match api::inspect_telegram_pack(&trimmed).await {
                Ok(resp) => {
                    let all: BTreeSet<usize> = resp.stickers.iter().map(|s| s.index).collect();
                    set_selected.set(all);
                    set_pack.set(Some(resp));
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
        run_inspect(tg_link.get());
    };

    let on_convert_tg = move |_| {
        let Some(p) = pack.get() else { return };
        let idxs: Vec<usize> = selected.get().into_iter().collect();
        if idxs.len() < 3 {
            set_tg_convert_err.set(Some("Pilih minimal 3 stiker agar memenuhi syarat pack WhatsApp.".into()));
            return;
        }
        let author = tg_author.get();
        let pack_name = p.name.clone();
        set_tg_convert_err.set(None);
        set_tg_outcome.set(None);
        set_tg_converting.set(true);
        spawn_local(async move {
            match api::convert_tg_to_wa(&pack_name, &author, &idxs).await {
                Ok(out) => set_tg_outcome.set(Some(out)),
                Err(msg) => set_tg_convert_err.set(Some(msg)),
            }
            set_tg_converting.set(false);
        });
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
        let files = up_files.get();
        if files.len() < 3 {
            set_up_err.set(Some("Tambahkan minimal 3 file gambar, GIF, .tgs, atau .webm untuk membuat pack WhatsApp.".into()));
            return;
        }
        let title = up_title.get();
        let author = up_author.get();
        set_up_err.set(None);
        set_up_outcome.set(None);
        set_up_loading.set(true);
        spawn_local(async move {
            match api::convert_files_to_wa(&title, &author, &files).await {
                Ok(out) => set_up_outcome.set(Some(out)),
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
        let files = wa_files.get();
        if files.is_empty() {
            set_wa_err.set(Some("Upload minimal 1 file .wastickers atau gambar (.webp, .png, .jpg) terlebih dulu.".into()));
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
        <a class="skip-link" href="#konverter">"Langsung ke konverter"</a>

        <header class="topbar">
            <div class="brand-ribbon" aria-hidden="true"></div>
            <div class="shell topbar-inner">
                <a class="brand" href="#konverter">
                    <img src="/stixk-icon.svg" width="34" height="34" alt="" fetchpriority="high" />
                    <span class="brand-wordmark">"STIXK"</span>
                </a>
                <nav class="topnav" aria-label="Navigasi utama">
                    <a class="nav-link" href="#konverter">"Konverter"</a>
                    <a class="nav-link" href="#aturan-format">"Aturan Format"</a>
                    <button
                        type="button"
                        class="theme-btn"
                        aria-pressed=move || dark.get().to_string()
                        on:click=toggle_theme
                    >
                        {move || if dark.get() { "Tema Terang" } else { "Tema Gelap" }}
                    </button>
                </nav>
            </div>
        </header>

        <main id="konverter">
            <div class="shell">
                // Asymmetric Hero Band + Live Spec Stamp Card
                <section class="hero-band">
                    <div class="hero-grid">
                        <div class="hero-copy">
                            <h1>"Pindahkan Pack Stiker Telegram dan WhatsApp"</h1>
                            <p class="hero-lead">
                                "Tempel tautan pack Telegram atau unggah file stiker, lalu unduh paket .wastickers atau .zip yang sudah disesuaikan ukuran dan durasinya."
                            </p>
                            <div class="format-strip" aria-label="Format yang didukung">
                                <span class="format-chip mono">"Statis .webp / .png"</span>
                                <span class="format-chip mono">"Lottie .tgs"</span>
                                <span class="format-chip mono">"Video .webm VP9"</span>
                                <span class="format-chip mono">".wastickers <-> .zip"</span>
                            </div>
                        </div>

                        <aside class="spec-stamp" aria-label="Ringkasan target format aktif">
                            <div
                                class="spec-stamp-head"
                                data-dir=move || match direction.get() { Direction::TgToWa => "tg-wa", Direction::WaToTg => "wa-tg" }
                            >
                                <div class="spec-stamp-brand">
                                    <img src="/stixk-icon.svg" width="34" height="34" alt="" />
                                    <span>
                                        <span class="spec-stamp-title">
                                            {move || match direction.get() { Direction::TgToWa => "Target: WhatsApp", Direction::WaToTg => "Target: Telegram" }}
                                        </span>
                                        <span class="spec-stamp-sub">
                                            {move || match direction.get() { Direction::TgToWa => "Otomatis pecah per 30 stiker", Direction::WaToTg => "Siap upload lewat @Stickers" }}
                                        </span>
                                    </span>
                                </div>
                                <span class="stamp-tag mono">
                                    {move || match direction.get() { Direction::TgToWa => ".wastickers", Direction::WaToTg => ".zip" }}
                                </span>
                            </div>
                            <div class="spec-stamp-body">
                                <div class="stamp-cell">
                                    <span class="stamp-k">"Kanvas"</span>
                                    <span class="stamp-v mono">
                                        {move || match direction.get() { Direction::TgToWa => "512 x 512 px", Direction::WaToTg => "Sisi 512 px" }}
                                    </span>
                                </div>
                                <div class="stamp-cell">
                                    <span class="stamp-k">"Batas statis"</span>
                                    <span class="stamp-v mono">
                                        {move || match direction.get() { Direction::TgToWa => "<= 100 KB", Direction::WaToTg => "<= 512 KB" }}
                                    </span>
                                </div>
                                <div class="stamp-cell">
                                    <span class="stamp-k">"Batas animasi"</span>
                                    <span class="stamp-v mono">
                                        {move || match direction.get() { Direction::TgToWa => "<= 500 KB", Direction::WaToTg => "<= 256 KB VP9" }}
                                    </span>
                                </div>
                                <div class="stamp-cell">
                                    <span class="stamp-k">"Durasi maksimal"</span>
                                    <span class="stamp-v mono">
                                        {move || match direction.get() { Direction::TgToWa => "<= 10 detik", Direction::WaToTg => "<= 3 detik" }}
                                    </span>
                                </div>
                            </div>
                        </aside>
                    </div>
                </section>

                // Dual-Bridge Direction Switcher
                <section class="bridge" aria-label="Arah konversi">
                    <button
                        type="button"
                        class="bridge-side"
                        data-platform=move || from_platform.get()
                        on:click=swap_direction
                    >
                        <span class="bridge-left">
                            <PlatformIcon platform=from_platform />
                            <span>
                                <span class="bridge-role">"Asal"</span>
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
                        aria-label="Tukar arah konversi antara Telegram dan WhatsApp"
                        on:click=swap_direction
                    >
                        <svg class="swap-icon" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="square" aria-hidden="true">
                            <path d="M4 7h15M15 3l4 4-4 4" />
                            <path d="M20 17H5M9 13l-4 4 4 4" />
                        </svg>
                        <span>"Tukar arah"</span>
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
                                <span class="bridge-role">"Tujuan"</span>
                                <span class="bridge-name">
                                    {move || match direction.get() { Direction::TgToWa => "WhatsApp", Direction::WaToTg => "Telegram" }}
                                </span>
                            </span>
                        </span>
                        <span class="bridge-tag mono">
                            {move || match direction.get() { Direction::TgToWa => ".wastickers / .zip", Direction::WaToTg => ".zip (.webp / .webm)" }}
                        </span>
                    </button>
                </section>

                // Active Tactile Workbench
                <section class="workbench" aria-label="Area kerja konversi">
                    <div
                        class="workbench-seam"
                        data-dir=move || match direction.get() { Direction::TgToWa => "tg-wa", Direction::WaToTg => "wa-tg" }
                        aria-hidden="true"
                    ></div>

                    {move || match direction.get() {
                        Direction::TgToWa => view! {
                            <div class="workbench-tabs" role="tablist" aria-label="Sumber stiker untuk WhatsApp">
                                <button
                                    type="button"
                                    role="tab"
                                    class="tab-btn"
                                    aria-selected=move || (tg_mode.get() == TgInputMode::Link).to_string()
                                    on:click=move |_| set_tg_mode.set(TgInputMode::Link)
                                >
                                    "Link Pack Telegram"
                                </button>
                                <button
                                    type="button"
                                    role="tab"
                                    class="tab-btn"
                                    aria-selected=move || (tg_mode.get() == TgInputMode::Files).to_string()
                                    on:click=move |_| set_tg_mode.set(TgInputMode::Files)
                                >
                                    "Upload File ke WhatsApp"
                                </button>
                            </div>

                            <div class="workbench-body">
                                {move || match tg_mode.get() {
                                    TgInputMode::Link => view! {
                                        <form on:submit=on_inspect_submit>
                                            <div class="field-group">
                                                <label class="field-label" for="tg-link-input">"Link atau nama pack Telegram"</label>
                                                <div class="input-row">
                                                    <input
                                                        id="tg-link-input"
                                                        type="text"
                                                        class="text-input"
                                                        placeholder="https://t.me/addstickers/Animals"
                                                        prop:value=move || tg_link.get()
                                                        on:input=move |ev| set_tg_link.set(event_target_value(&ev))
                                                        disabled=move || inspect_loading.get()
                                                    />
                                                    <button
                                                        type="submit"
                                                        class="btn-primary"
                                                        data-tone="tg"
                                                        disabled=move || inspect_loading.get()
                                                    >
                                                        {move || if inspect_loading.get() { "Memuat pack..." } else { "Muat Pack" }}
                                                    </button>
                                                </div>
                                                <p class="field-hint">
                                                    "Menerima tautan t.me/addstickers/NAMA, tg://addstickers?set=NAMA, atau nama pack publik."
                                                </p>
                                            </div>
                                        </form>

                                        <div class="example-row">
                                            <span class="example-label">"Coba pack publik:"</span>
                                            <button
                                                type="button"
                                                class="btn-chip"
                                                on:click=move |_| {
                                                    let u = "https://t.me/addstickers/Animals".to_string();
                                                    set_tg_link.set(u.clone());
                                                    run_inspect(u);
                                                }
                                            >
                                                "Animals (statis)"
                                            </button>
                                            <button
                                                type="button"
                                                class="btn-chip"
                                                on:click=move |_| {
                                                    let u = "https://t.me/addstickers/HotCherry".to_string();
                                                    set_tg_link.set(u.clone());
                                                    run_inspect(u);
                                                }
                                            >
                                                "HotCherry (animasi .tgs)"
                                            </button>
                                        </div>

                                        {move || inspect_loading.get().then(|| view! {
                                            <div class="status-box" role="status" aria-live="polite">
                                                <span><span class="status-prefix">"Memuat:"</span>"Mengambil daftar stiker dari Telegram..."</span>
                                            </div>
                                        })}

                                        {move || inspect_err.get().map(|err| view! {
                                            <div class="status-box" data-kind="error" role="alert">
                                                <span><span class="status-prefix">"Gagal:"</span>{err}</span>
                                            </div>
                                        })}

                                        {move || match pack.get() {
                                            None if !inspect_loading.get() => view! {
                                                <div class="empty-sheet">
                                                    <h2>"Meja stiker masih kosong"</h2>
                                                    <p>"Tempel tautan pack Telegram di atas atau pilih salah satu pack contoh, lalu pilih stiker yang ingin dimasukkan ke file .wastickers."</p>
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
                                                                    {(stat_n > 0).then(|| view! { <span class="pack-pill mono">{format!("{stat_n} statis")}</span> })}
                                                                    {(anim_n > 0).then(|| view! { <span class="pack-pill mono">{format!("{anim_n} .tgs")}</span> })}
                                                                    {(vid_n > 0).then(|| view! { <span class="pack-pill mono">{format!("{vid_n} .webm")}</span> })}
                                                                </p>
                                                            </div>

                                                            <div class="pack-toolbar">
                                                                <div class="field-group">
                                                                    <label class="field-label" for="wa-author">"Nama pembuat pack"</label>
                                                                    <input
                                                                        id="wa-author"
                                                                        type="text"
                                                                        class="text-input"
                                                                        placeholder="STIXK"
                                                                        prop:value=move || tg_author.get()
                                                                        on:input=move |ev| set_tg_author.set(event_target_value(&ev))
                                                                        disabled=move || tg_converting.get()
                                                                    />
                                                                </div>
                                                                <button
                                                                    type="button"
                                                                    class="btn-primary"
                                                                    data-tone="wa"
                                                                    disabled=move || tg_converting.get() || selected.get().len() < 3
                                                                    on:click=on_convert_tg
                                                                >
                                                                    {move || {
                                                                        if tg_converting.get() {
                                                                            "Mengonversi..."
                                                                        } else {
                                                                            "Konversi & Unduh untuk WhatsApp"
                                                                        }
                                                                    }}
                                                                </button>
                                                            </div>
                                                        </div>

                                                        {move || tg_converting.get().then(|| view! {
                                                            <div class="status-box" role="status" aria-live="polite">
                                                                <span>
                                                                    <span class="status-prefix">"Proses:"</span>
                                                                    {format!("Mengonversi {} stiker. Stiker .tgs dan .webm membutuhkan beberapa detik.", selected.get().len())}
                                                                </span>
                                                            </div>
                                                        })}

                                                        {move || tg_convert_err.get().map(|err| view! {
                                                            <div class="status-box" data-kind="error" role="alert">
                                                                <span><span class="status-prefix">"Gagal:"</span>{err}</span>
                                                            </div>
                                                        })}

                                                        {move || tg_outcome.get().map(|out| {
                                                            let url = out.blob_url.clone();
                                                            let fname = out.filename.clone();
                                                            let summary = if out.skipped > 0 {
                                                                format!("{} ({} stiker, {} pack, {} dilewati karena kurang dari 3 per jenis)", out.filename, out.stickers, out.packs, out.skipped)
                                                            } else {
                                                                format!("{} ({} stiker dalam {} pack)", out.filename, out.stickers, out.packs)
                                                            };
                                                            view! {
                                                                <div class="status-box" data-kind="success-wa" role="status">
                                                                    <span><span class="status-prefix">"Selesai:"</span>{summary}</span>
                                                                    <a class="btn-secondary" href=url download=fname>"Unduh ulang"</a>
                                                                </div>
                                                            }
                                                        })}

                                                        <div class="selection-bar">
                                                            <span class="mono">
                                                                {move || format!("Terpilih: {} / {} stiker (lebih dari 30 otomatis dipecah jadi beberapa pack)", selected.get().len(), all_count)}
                                                            </span>
                                                            <div class="selection-actions">
                                                                <button
                                                                    type="button"
                                                                    class="btn-secondary"
                                                                    on:click=move |_| set_selected.set(all_indices.clone())
                                                                >
                                                                    "Pilih semua"
                                                                </button>
                                                                {(all_count > 30).then(|| view! {
                                                                    <button
                                                                        type="button"
                                                                        class="btn-secondary"
                                                                        on:click=move |_| set_selected.set(first_30.clone())
                                                                    >
                                                                        "Pilih 30 pertama"
                                                                    </button>
                                                                })}
                                                                <button
                                                                    type="button"
                                                                    class="btn-secondary"
                                                                    on:click=move |_| set_selected.set(BTreeSet::new())
                                                                >
                                                                    "Batal pilih"
                                                                </button>
                                                            </div>
                                                        </div>

                                                        <div class="sticker-grid" role="group" aria-label="Daftar stiker dalam pack">
                                                            {stickers.into_iter().map(|s| {
                                                                let idx = s.index;
                                                                let img_src = format!("/api/tg/file/{}", s.preview_file_id);
                                                                let kind_label = match s.kind.as_str() {
                                                                    "tgs" => ".tgs",
                                                                    "webm" => ".webm",
                                                                    _ => "Statis",
                                                                };
                                                                let alt_text = format!("Stiker #{} ({})", idx + 1, kind_label);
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
                                                                            <span class="kind-tag mono">{kind_label}</span>
                                                                            {move || selected.get().contains(&idx).then(|| view! {
                                                                                <span class="check-mark">"Dipilih"</span>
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
                                            <p class="dropzone-title">"Pilih atau seret file stiker ke meja kerja"</p>
                                            <p class="dropzone-sub">
                                                "Mendukung PNG, JPG, WebP, GIF, .tgs, dan .webm. Minimal 3 file untuk membuat satu pack WhatsApp."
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
                                                "Pilih File dari Perangkat"
                                            </button>
                                        </div>

                                        <div class="fields-two">
                                            <div class="field-group">
                                                <label class="field-label" for="up-pack-title">"Nama pack WhatsApp"</label>
                                                <input
                                                    id="up-pack-title"
                                                    type="text"
                                                    class="text-input"
                                                    placeholder="Pack Saya"
                                                    prop:value=move || up_title.get()
                                                    on:input=move |ev| set_up_title.set(event_target_value(&ev))
                                                />
                                            </div>
                                            <div class="field-group">
                                                <label class="field-label" for="up-pack-author">"Pembuat pack"</label>
                                                <input
                                                    id="up-pack-author"
                                                    type="text"
                                                    class="text-input"
                                                    placeholder="STIXK"
                                                    prop:value=move || up_author.get()
                                                    on:input=move |ev| set_up_author.set(event_target_value(&ev))
                                                />
                                            </div>
                                        </div>

                                        {move || {
                                            let list = up_files.get();
                                            if list.is_empty() {
                                                view! {
                                                    <div class="empty-sheet">
                                                        <h2>"Belum ada file dipilih"</h2>
                                                        <p>"Tambahkan minimal 3 file. File statis dan animasi akan dipisah otomatis ke pack masing-masing."</p>
                                                    </div>
                                                }.into_any()
                                            } else {
                                                view! {
                                                    <ul class="file-list" aria-label="Daftar file yang akan dikonversi">
                                                        {list.into_iter().enumerate().map(|(i, f)| {
                                                            let name = f.name();
                                                            let sz = format_kb(f.size());
                                                            let rm_label = format!("Hapus {name}");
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
                                                                        "Hapus"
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
                                                <span><span class="status-prefix">"Proses:"</span>"Mengonversi file menjadi paket .wastickers..."</span>
                                            </div>
                                        })}

                                        {move || up_err.get().map(|err| view! {
                                            <div class="status-box" data-kind="error" role="alert">
                                                <span><span class="status-prefix">"Gagal:"</span>{err}</span>
                                            </div>
                                        })}

                                        {move || up_outcome.get().map(|out| {
                                            let url = out.blob_url.clone();
                                            let fname = out.filename.clone();
                                            let summary = format!("{} ({} stiker dalam {} pack)", out.filename, out.stickers, out.packs);
                                            view! {
                                                <div class="status-box" data-kind="success-wa" role="status">
                                                    <span><span class="status-prefix">"Selesai:"</span>{summary}</span>
                                                    <a class="btn-secondary" href=url download=fname>"Unduh ulang"</a>
                                                </div>
                                            }
                                        })}

                                        <div class="action-bar">
                                            <button
                                                type="button"
                                                class="btn-primary"
                                                data-tone="wa"
                                                disabled=move || up_loading.get() || up_files.get().len() < 3
                                                on:click=on_convert_files_to_wa
                                            >
                                                {move || if up_loading.get() { "Mengonversi..." } else { "Buat Pack WhatsApp (.wastickers)" }}
                                            </button>
                                            <button
                                                type="button"
                                                class="btn-secondary"
                                                disabled=move || up_files.get().is_empty() || up_loading.get()
                                                on:click=move |_| { set_up_files.set(Vec::new()); set_up_err.set(None); set_up_outcome.set(None); }
                                            >
                                                "Kosongkan daftar"
                                            </button>
                                        </div>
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
                                    <p class="dropzone-title">"Upload pack .wastickers atau file stiker WhatsApp"</p>
                                    <p class="dropzone-sub">
                                        "Stiker statis diubah menjadi WebP 512px (<= 512 KB). Stiker animasi .webp diubah menjadi WebM VP9 transparan (<= 3 detik, <= 256 KB)."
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
                                        "Pilih .wastickers atau Gambar"
                                    </button>
                                </div>

                                {move || {
                                    let list = wa_files.get();
                                    if list.is_empty() {
                                        view! {
                                            <div class="empty-sheet">
                                                <h2>"Belum ada file WhatsApp yang dimasukkan"</h2>
                                                <p>"Pilih file .wastickers atau kumpulan .webp, lalu unduh zip berisi file yang sudah sesuai batas Telegram."</p>
                                            </div>
                                        }.into_any()
                                    } else {
                                        view! {
                                            <ul class="file-list" aria-label="Daftar file WhatsApp">
                                                {list.into_iter().enumerate().map(|(i, f)| {
                                                    let name = f.name();
                                                    let sz = format_kb(f.size());
                                                    let rm_label = format!("Hapus {name}");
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
                                                                "Hapus"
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
                                        <span><span class="status-prefix">"Proses:"</span>"Mengonversi ke format Telegram (.webp / .webm)..."</span>
                                    </div>
                                })}

                                {move || wa_err.get().map(|err| view! {
                                    <div class="status-box" data-kind="error" role="alert">
                                        <span><span class="status-prefix">"Gagal:"</span>{err}</span>
                                    </div>
                                })}

                                {move || wa_outcome.get().map(|out| {
                                    let url = out.blob_url.clone();
                                    let fname = out.filename.clone();
                                    let summary = format!("{} ({} stiker siap upload ke @Stickers)", out.filename, out.stickers);
                                    view! {
                                        <div class="status-box" data-kind="success-tg" role="status">
                                            <span><span class="status-prefix">"Selesai:"</span>{summary}</span>
                                            <a class="btn-secondary" href=url download=fname>"Unduh ulang"</a>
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
                                        {move || if wa_loading.get() { "Mengonversi..." } else { "Konversi & Unduh Zip Telegram" }}
                                    </button>
                                    <button
                                        type="button"
                                        class="btn-secondary"
                                        disabled=move || wa_files.get().is_empty() || wa_loading.get()
                                        on:click=move |_| { set_wa_files.set(Vec::new()); set_wa_err.set(None); set_wa_outcome.set(None); }
                                    >
                                        "Kosongkan daftar"
                                    </button>
                                </div>
                            </div>
                        }.into_any(),
                    }}
                </section>
            </div>

            // Section 2: Full-Bleed Inverted Ink Rules Spread
            <section id="aturan-format" class="rules-band">
                <div class="shell rules-spread">
                    <div class="rules-intro">
                        <h2>"Aturan Format yang Dibereskan Otomatis"</h2>
                        <p>
                            "Setiap stiker diatur ulang ukuran, kualitas, frame rate, dan pembagian pack-nya di sisi Rust sebelum dikemas, supaya tidak ditolak saat diimpor."
                        </p>
                        <div class="workflow-box">
                            <h3>"Alur Web vs APK Android"</h3>
                            <p>
                                "Di web, hasil selalu berupa .wastickers atau .zip (dibuka lewat Sticker Maker di Android/iOS). Impor langsung ke WhatsApp tanpa aplikasi pihak ketiga akan tersedia di aplikasi Android STIXK."
                            </p>
                        </div>
                    </div>

                    <div class="rules-ledgers">
                        <article class="rule-panel">
                            <div class="rule-panel-head">
                                <h3>"Format WhatsApp"</h3>
                                <span class="platform-label mono" data-tone="wa">".wastickers"</span>
                            </div>
                            <dl class="spec-list">
                                <div class="spec-row"><dt>"Dimensi stiker"</dt><dd class="mono">"512 x 512 px (WebP)"</dd></div>
                                <div class="spec-row"><dt>"Batas statis"</dt><dd class="mono">"<= 100 KB"</dd></div>
                                <div class="spec-row"><dt>"Batas animasi"</dt><dd class="mono">"<= 500 KB, <= 10 dtk"</dd></div>
                                <div class="spec-row"><dt>"Ikon tray"</dt><dd class="mono">"96 x 96 px PNG, <= 50 KB"</dd></div>
                                <div class="spec-row"><dt>"Isi pack"</dt><dd class="mono">"3 - 30, pisah statis & animasi"</dd></div>
                            </dl>
                        </article>

                        <article class="rule-panel">
                            <div class="rule-panel-head">
                                <h3>"Format Telegram"</h3>
                                <span class="platform-label mono" data-tone="tg">".webp / .webm"</span>
                            </div>
                            <dl class="spec-list">
                                <div class="spec-row"><dt>"Dimensi stiker"</dt><dd class="mono">"Sisi terpanjang 512 px"</dd></div>
                                <div class="spec-row"><dt>"Batas statis"</dt><dd class="mono">"<= 512 KB (WebP)"</dd></div>
                                <div class="spec-row"><dt>"Batas video"</dt><dd class="mono">"<= 256 KB (VP9 alpha)"</dd></div>
                                <div class="spec-row"><dt>"Durasi & fps"</dt><dd class="mono">"<= 3 dtk, <= 30 fps, mute"</dd></div>
                                <div class="spec-row"><dt>"Upload"</dt><dd>"Kirim isi zip lewat @Stickers"</dd></div>
                            </dl>
                        </article>
                    </div>
                </div>
            </section>
        </main>

        <footer class="site-footer">
            <div class="shell footer-inner">
                <p>"STIXK, konverter stiker berbasis Rust (Axum + Leptos WASM)."</p>
                <p><a class="nav-link" href="#konverter">"Kembali ke atas"</a></p>
            </div>
        </footer>
    }
}

fn main() {
    leptos::mount::mount_to_body(App);
}

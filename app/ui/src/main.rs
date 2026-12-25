//! STIXK Android Mobile UI (Leptos 0.8 WASM, Liquid Glass).
//! 3 tab khusus mobile: Konversi, Koleksi (simpan & impor langsung ke WhatsApp), Setelan.

mod bridge;

use bridge::{AppSettings, ConvertResult, InspectResp, SavedPack, TgZipResult};
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::collections::{BTreeSet, HashMap};
use wasm_bindgen::JsCast;
use web_sys::{Event, File, HtmlInputElement};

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

fn read_dark() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
        .and_then(|el| el.get_attribute("data-theme"))
        .map(|v| v != "light")
        .unwrap_or(true)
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

fn files_vec(list: Option<web_sys::FileList>) -> Vec<File> {
    let Some(l) = list else { return Vec::new() };
    (0..l.length()).filter_map(|i| l.get(i)).collect()
}

#[component]
fn App() -> impl IntoView {
    let (dark, set_dark) = signal(read_dark());
    let (tab, set_tab) = signal(Tab::Convert);
    let (dir, set_dir) = signal(Dir::TgToWa);
    let (source_mode, set_source_mode) = signal(SourceMode::TgLink);

    // Settings
    let (settings, set_settings) = signal(AppSettings::default());
    let (settings_msg, set_settings_msg) = signal(Option::<String>::None);

    // Saved Packs (Koleksi)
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
    let (conv_err, set_conv_err) = signal(Option::<String>::None);
    let (conv_res, set_conv_res) = signal(Option::<ConvertResult>::None);

    // Local Files -> WA
    let (local_title, set_local_title) = signal(String::from("Pack Saya"));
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

    // Load initial settings + saved library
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

    let run_inspect = move |raw: String| {
        let trimmed = raw.trim().to_string();
        if trimmed.is_empty() {
            set_inspect_err.set(Some("Tempel link pack Telegram dulu (contoh: t.me/addstickers/Animals).".into()));
            return;
        }
        set_inspect_err.set(None);
        set_conv_err.set(None);
        set_conv_res.set(None);
        set_inspect_busy.set(true);
        spawn_local(async move {
            match bridge::inspect_telegram(&trimmed).await {
                Ok(resp) => {
                    let all: BTreeSet<usize> = resp.stickers.iter().map(|s| s.index).collect();
                    set_selected.set(all);
                    let ids: Vec<String> = resp.stickers.iter().take(24).map(|s| s.preview_file_id.clone()).collect();
                    set_pack.set(Some(resp));
                    // Load previews lazily
                    for fid in ids {
                        let f_clone = fid.clone();
                        spawn_local(async move {
                            let url = bridge::preview_url(&f_clone).await;
                            set_preview_urls.update(|m| {
                                m.insert(f_clone, url);
                            });
                        });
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
        let Some(p) = pack.get() else { return };
        let idxs: Vec<usize> = selected.get().into_iter().collect();
        if idxs.len() < 3 {
            set_conv_err.set(Some("Pilih minimal 3 stiker untuk membuat pack WhatsApp.".into()));
            return;
        }
        let author = {
            let a = settings.get().default_author.trim().to_string();
            if a.is_empty() { "STIXK".into() } else { a }
        };
        let pack_name = p.name.clone();
        set_conv_err.set(None);
        set_conv_res.set(None);
        set_conv_busy.set(true);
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
        });
    };

    let do_convert_local = move |auto_import_wa: bool| {
        let files = local_files.get();
        if files.len() < 3 {
            set_local_err.set(Some("Pilih minimal 3 file (PNG, JPG, WebP, GIF, .tgs, .webm).".into()));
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
        let files = wa_files.get();
        if files.is_empty() {
            set_wa_err.set(Some("Pilih minimal 1 file .wastickers atau gambar (.webp, .png, .jpg).".into()));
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
                            {if bridge::is_tauri() { "Android Native" } else { "Pratinjau Mobile" }}
                        </span>
                    </div>
                </div>
                <button
                    type="button"
                    class="glass-icon-btn"
                    aria-pressed=move || dark.get().to_string()
                    on:click=toggle_theme
                >
                    {move || if dark.get() { "Kaca Terang" } else { "Kaca Gelap" }}
                </button>
            </header>

            <main class="app-main">
                {move || match tab.get() {
                    Tab::Convert => view! {
                        <section>
                            <h1 class="screen-title">"Konversi Stiker"</h1>
                            <p class="screen-sub">"Ubah pack lalu simpan atau impor langsung ke WhatsApp."</p>
                        </section>

                        <div class="segment-track" role="tablist" aria-label="Arah konversi">
                            <button
                                type="button"
                                role="tab"
                                class="segment-btn"
                                data-tone="wa"
                                aria-selected=move || (dir.get() == Dir::TgToWa).to_string()
                                on:click=move |_| set_dir.set(Dir::TgToWa)
                            >
                                "Telegram ke WA"
                            </button>
                            <button
                                type="button"
                                role="tab"
                                class="segment-btn"
                                data-tone="tg"
                                aria-selected=move || (dir.get() == Dir::WaToTg).to_string()
                                on:click=move |_| set_dir.set(Dir::WaToTg)
                            >
                                "WA ke Telegram"
                            </button>
                        </div>

                        {move || match dir.get() {
                            Dir::TgToWa => view! {
                                <section class="glass-card" aria-label="Sumber stiker untuk WhatsApp">
                                    <div class="sub-pills" role="tablist" aria-label="Pilih sumber">
                                        <button
                                            type="button"
                                            role="tab"
                                            class="sub-pill"
                                            aria-selected=move || (source_mode.get() == SourceMode::TgLink).to_string()
                                            on:click=move |_| set_source_mode.set(SourceMode::TgLink)
                                        >
                                            "Link Telegram"
                                        </button>
                                        <button
                                            type="button"
                                            role="tab"
                                            class="sub-pill"
                                            aria-selected=move || (source_mode.get() == SourceMode::LocalFiles).to_string()
                                            on:click=move |_| set_source_mode.set(SourceMode::LocalFiles)
                                        >
                                            "File di HP"
                                        </button>
                                    </div>

                                    {move || match source_mode.get() {
                                        SourceMode::TgLink => view! {
                                            <form on:submit=move |ev| { ev.prevent_default(); run_inspect(tg_link.get()); }>
                                                <div class="field">
                                                    <label for="m-tg-link">"Link pack Telegram"</label>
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
                                                            {move || if inspect_busy.get() { "Muat..." } else { "Muat" }}
                                                        </button>
                                                    </div>
                                                    <p class="field-hint">"Statis .webp, animasi .tgs, dan video .webm didukung penuh."</p>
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
                                                    "Animals (statis)"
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
                                                <p>"Pilih minimal 3 gambar, GIF, .tgs, atau .webm dari penyimpanan HP."</p>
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
                                                    "Pilih File Stiker"
                                                </button>
                                            </div>

                                            <div class="field" style="margin-top:0.75rem">
                                                <label for="m-pack-title">"Nama pack WhatsApp"</label>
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
                                                                        "Hapus"
                                                                    </button>
                                                                </li>
                                                            }
                                                        }).collect_view()}
                                                    </ul>
                                                })
                                            }}

                                            {move || local_busy.get().then(|| view! {
                                                <div class="notice" role="status" style="margin-top:0.75rem">
                                                    <span><strong>"Proses:"</strong>"Mengonversi stiker secara lokal..."</span>
                                                </div>
                                            })}
                                            {move || local_err.get().map(|e| view! {
                                                <div class="notice" data-kind="error" role="alert" style="margin-top:0.75rem">
                                                    <span><strong>"Gagal:"</strong>{e}</span>
                                                </div>
                                            })}
                                            {move || local_res.get().map(|r| view! {
                                                <div class="notice" data-kind="ok-wa" role="status" style="margin-top:0.75rem">
                                                    <span><strong>"Selesai:"</strong>{r.message}</span>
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
                                                    "Tambah ke WhatsApp"
                                                </button>
                                                <button
                                                    type="button"
                                                    class="btn-glass"
                                                    disabled=move || local_busy.get() || local_files.get().len() < 3
                                                    on:click=move |_| do_convert_local(false)
                                                >
                                                    "Simpan ke Koleksi"
                                                </button>
                                            </div>
                                        }.into_any(),
                                    }}
                                </section>

                                // Telegram Pack Result Sheet
                                {move || (source_mode.get() == SourceMode::TgLink).then(|| view! {
                                    {move || inspect_busy.get().then(|| view! {
                                        <div class="notice" role="status">
                                            <span><strong>"Memuat:"</strong>"Mengambil daftar stiker dari Telegram..."</span>
                                        </div>
                                    })}
                                    {move || inspect_err.get().map(|e| view! {
                                        <div class="notice" data-kind="error" role="alert">
                                            <span><strong>"Gagal:"</strong>{e}</span>
                                        </div>
                                    })}

                                    {move || match pack.get() {
                                        None if !inspect_busy.get() => view! {
                                            <section class="glass-card empty-card">
                                                <h2>"Belum ada pack dimuat"</h2>
                                                <p>"Tempel link Telegram di atas untuk melihat pratinjau stiker, lalu ketuk Tambah ke WhatsApp."</p>
                                            </section>
                                        }.into_any(),
                                        None => ().into_any(),
                                        Some(p) => {
                                            let title = p.title.clone();
                                            let total = p.total;
                                            let stickers = p.stickers.clone();
                                            let all_set: BTreeSet<usize> = stickers.iter().map(|s| s.index).collect();
                                            let summary = format!(
                                                "{} total ({} statis, {} .tgs, {} .webm)",
                                                total, p.counts.static_count, p.counts.animated_count, p.counts.video_count
                                            );
                                            view! {
                                                <section class="glass-card">
                                                    <div class="pack-head-row">
                                                        <div>
                                                            <h2>{title}</h2>
                                                            <p class="pack-meta-line mono">{summary}</p>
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
                                                            {move || if conv_busy.get() { "Mengonversi..." } else { "Tambah ke WhatsApp" }}
                                                        </button>
                                                        <button
                                                            type="button"
                                                            class="btn-glass"
                                                            disabled=move || conv_busy.get() || selected.get().len() < 3
                                                            on:click=move |_| do_convert_tg(false)
                                                        >
                                                            "Simpan Saja"
                                                        </button>
                                                    </div>

                                                    {move || conv_busy.get().then(|| view! {
                                                        <div class="notice" role="status" style="margin-top:0.75rem">
                                                            <span><strong>"Proses:"</strong>"Mengonversi stiker dan menyiapkan paket WhatsApp..."</span>
                                                        </div>
                                                    })}
                                                    {move || conv_err.get().map(|e| view! {
                                                        <div class="notice" data-kind="error" role="alert" style="margin-top:0.75rem">
                                                            <span><strong>"Gagal:"</strong>{e}</span>
                                                        </div>
                                                    })}
                                                    {move || conv_res.get().map(|r| view! {
                                                        <div class="notice" data-kind="ok-wa" role="status" style="margin-top:0.75rem">
                                                            <span><strong>"Selesai:"</strong>{r.message}</span>
                                                        </div>
                                                    })}

                                                    <div class="btn-row">
                                                        <button
                                                            type="button"
                                                            class="btn-glass"
                                                            on:click=move |_| set_selected.set(all_set.clone())
                                                        >
                                                            "Pilih semua"
                                                        </button>
                                                        <button
                                                            type="button"
                                                            class="btn-glass"
                                                            on:click=move |_| set_selected.set(BTreeSet::new())
                                                        >
                                                            "Batal pilih"
                                                        </button>
                                                    </div>

                                                    <div class="sticker-grid-mobile" role="group" aria-label="Pilih stiker">
                                                        {stickers.into_iter().map(|s| {
                                                            let idx = s.index;
                                                            let fid = s.preview_file_id.clone();
                                                            let kind = match s.kind.as_str() {
                                                                "tgs" => ".tgs",
                                                                "webm" => ".webm",
                                                                _ => "Statis",
                                                            };
                                                            let alt = format!("Stiker #{}", idx + 1);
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
                                                                            src=move || preview_urls.get().get(&fid).cloned().unwrap_or_else(|| format!("/api/tg/file/{fid}"))
                                                                            width="62"
                                                                            height="62"
                                                                            loading="lazy"
                                                                            alt=alt
                                                                        />
                                                                    </span>
                                                                    <span class="cell-meta">
                                                                        <span class="mono">{kind}</span>
                                                                        <span class="cell-check">
                                                                            {move || if selected.get().contains(&idx) { "Ya" } else { "" }}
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
                                <section class="glass-card" aria-label="Konversi WhatsApp ke Telegram">
                                    <div class="picker-box">
                                        <p>"Pilih file .wastickers atau gambar (.webp, .png, .jpg) untuk dikemas menjadi zip siap kirim ke @Stickers Telegram."</p>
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
                                            "Pilih .wastickers / Gambar"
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
                                                                "Hapus"
                                                            </button>
                                                        </li>
                                                    }
                                                }).collect_view()}
                                            </ul>
                                        })
                                    }}

                                    {move || wa_busy.get().then(|| view! {
                                        <div class="notice" role="status" style="margin-top:0.75rem">
                                            <span><strong>"Proses:"</strong>"Mengonversi ke format Telegram..."</span>
                                        </div>
                                    })}
                                    {move || wa_err.get().map(|e| view! {
                                        <div class="notice" data-kind="error" role="alert" style="margin-top:0.75rem">
                                            <span><strong>"Gagal:"</strong>{e}</span>
                                        </div>
                                    })}
                                    {move || wa_res.get().map(|r| {
                                        let info = match r.saved_path {
                                            Some(ref p) => format!("{} ({} stiker) tersimpan di {p}", r.filename, r.stickers),
                                            None => format!("{} ({} stiker) siap diupload ke @Stickers", r.filename, r.stickers),
                                        };
                                        view! {
                                            <div class="notice" data-kind="ok-tg" role="status" style="margin-top:0.75rem">
                                                <span><strong>"Selesai:"</strong>{info}</span>
                                                <a class="btn-glass" href="https://t.me/Stickers" target="_blank" rel="noopener noreferrer">
                                                    "Buka @Stickers di Telegram"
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
                                            {move || if wa_busy.get() { "Mengonversi..." } else { "Konversi ke Zip Telegram" }}
                                        </button>
                                    </div>
                                </section>
                            }.into_any(),
                        }}
                    }.into_any(),

                    Tab::Library => view! {
                        <section>
                            <h1 class="screen-title">"Koleksi Pack"</h1>
                            <p class="screen-sub">"Pack tersimpan di HP, siap 1-tap Tambah ke WhatsApp kapan saja."</p>
                        </section>

                        {move || lib_msg.get().map(|(ok, msg)| view! {
                            <div class="notice" data-kind=if ok { "ok-wa" } else { "error" } role="status">
                                <span><strong>{if ok { "Info:" } else { "Gagal:" }}</strong>{msg}</span>
                            </div>
                        })}

                        {move || {
                            let list = saved_packs.get();
                            if list.is_empty() {
                                view! {
                                    <section class="glass-card empty-card">
                                        <h2>"Belum ada pack tersimpan"</h2>
                                        <p>"Konversi pack dari Telegram atau file lokal terlebih dulu, nanti hasilnya muncul di rak ini."</p>
                                        <div class="btn-row">
                                            <button
                                                type="button"
                                                class="btn-action"
                                                data-tone="wa"
                                                on:click=move |_| set_tab.set(Tab::Convert)
                                            >
                                                "Mulai Konversi"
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
                                            let kind = if p.animated { "Animasi" } else { "Statis" };
                                            let meta = format!("{} stiker, {}, oleh {}", p.sticker_count, kind, p.author);
                                            view! {
                                                <article class="glass-card saved-pack-card">
                                                    <div class="saved-pack-top">
                                                        <span class="checker-well">
                                                            <img src=p.tray_data_url width="62" height="62" alt=format!("Ikon {}", p.title) />
                                                        </span>
                                                        <div class="saved-pack-info">
                                                            <h2>{p.title}</h2>
                                                            <p class="mono">{meta}</p>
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
                                                            "Tambah ke WA"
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
                                                            "Ekspor .wastickers"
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
                                                            "Hapus"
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
                            <h1 class="screen-title">"Setelan"</h1>
                            <p class="screen-sub">"Atur sumber unduh Telegram dan nama pembuat pack bawaan."</p>
                        </section>

                        <section class="glass-card">
                            <div class="field">
                                <label for="set-author">"Nama pembuat pack default"</label>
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
                                <label for="set-token">"Bot Token Telegram (opsional, disimpan lokal di HP)"</label>
                                <input
                                    id="set-token"
                                    type="password"
                                    class="glass-input"
                                    placeholder="123456789:AAH..."
                                    prop:value=move || settings.get().tg_bot_token
                                    on:input=move |ev| set_settings.update(|s| s.tg_bot_token = event_target_value(&ev))
                                />
                                <p class="field-hint">"Jika diisi, aplikasi mengambil pack Telegram langsung dari HP tanpa server perantara."</p>
                            </div>

                            <div class="field">
                                <label for="set-server">"URL Server STIXK (opsional jika tidak pakai token lokal)"</label>
                                <input
                                    id="set-server"
                                    type="url"
                                    class="glass-input"
                                    placeholder="https://server-stixk-anda.example"
                                    prop:value=move || settings.get().server_url
                                    on:input=move |ev| set_settings.update(|s| s.server_url = event_target_value(&ev))
                                />
                            </div>

                            {move || settings_msg.get().map(|m| view! {
                                <div class="notice" data-kind="ok-tg" role="status" style="margin-top:0.75rem">
                                    <span><strong>"Tersimpan:"</strong>{m}</span>
                                </div>
                            })}

                            <div class="btn-row">
                                <button
                                    type="button"
                                    class="btn-action"
                                    data-tone="tg"
                                    on:click=move |_| {
                                        let s = settings.get();
                                        spawn_local(async move {
                                            match bridge::save_settings(&s).await {
                                                Ok(()) => set_settings_msg.set(Some("Pengaturan diperbarui.".into())),
                                                Err(e) => set_settings_msg.set(Some(e)),
                                            }
                                        });
                                    }
                                >
                                    "Simpan Setelan"
                                </button>
                            </div>
                        </section>

                        <section class="glass-card">
                            <h2 style="margin:0 0 0.35rem;font-size:0.95rem">"Status Impor WhatsApp"</h2>
                            <p class="field-hint">
                                {if bridge::is_tauri() {
                                    "Aktif melalui ContentProvider bawaan (com.rifgz.stixk.stickercontentprovider). Mendukung WhatsApp dan WhatsApp Business."
                                } else {
                                    "Sedang berjalan di pratinjau browser. Build APK Android lewat GitHub Actions untuk mengaktifkan tombol Tambah ke WhatsApp."
                                }}
                            </p>
                        </section>
                    }.into_any(),
                }}
            </main>

            // Floating Liquid Glass Bottom Dock
            <div class="dock-wrap">
                <nav class="glass-dock" aria-label="Menu utama aplikasi">
                    <button
                        type="button"
                        class="dock-tab"
                        aria-current=move || if tab.get() == Tab::Convert { "page" } else { "false" }
                        on:click=move |_| set_tab.set(Tab::Convert)
                    >
                        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" aria-hidden="true">
                            <path d="M4 7h15M15 3l4 4-4 4M20 17H5M9 13l-4 4 4 4" />
                        </svg>
                        <span>"Konversi"</span>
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
                        <span>{move || format!("Koleksi ({})", saved_packs.get().len())}</span>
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
                        <span>"Setelan"</span>
                    </button>
                </nav>
            </div>
        </div>
    }
}

fn main() {
    leptos::mount::mount_to_body(App);
}

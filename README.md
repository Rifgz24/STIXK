<p align="center">
  <img src="assets/stixk-icon.svg" width="84" height="84" alt="STIXK logo" />
</p>

<h1 align="center">STIXK</h1>

<p align="center">
  Two-way Telegram and WhatsApp sticker converter built with Rust.<br />
  Static WebP, animated Lottie (<code>.tgs</code>), and VP9 video (<code>.webm</code>) across CLI, Web, and Android APK.
</p>

<p align="center">
  <a href="https://stixk.vercel.app"><img src="https://img.shields.io/badge/Live%20Web-stixk.vercel.app-15B77E?style=flat-square" alt="Live Web App" /></a>
  <a href="https://github.com/Rifgz24/STIXK/releases"><img src="https://img.shields.io/github/v/release/Rifgz24/STIXK?style=flat-square&color=0783C5" alt="Latest Release" /></a>
  <a href="https://github.com/Rifgz24/STIXK/actions/workflows/android-apk.yml"><img src="https://img.shields.io/github/actions/workflow/status/Rifgz24/STIXK/android-apk.yml?style=flat-square&label=Android%20APK" alt="Android APK Build" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-14171A?style=flat-square" alt="MIT License" /></a>
</p>

---

## What STIXK Does

- **Telegram to WhatsApp**: Paste any public Telegram pack link (`t.me/addstickers/...`) or upload local files (PNG, JPG, WebP, GIF, `.tgs`, `.webm`) to generate WhatsApp-compliant `.wastickers` packs. Packs above 30 stickers split automatically, and static vs. animated stickers are separated per WhatsApp rules.
- **WhatsApp to Telegram**: Drop a `.wastickers` archive or individual `.webp` / image files to export a Telegram-ready `.zip` (512 px static `.webp` <= 512 KB, or transparent VP9 `.webm` <= 256 KB / <= 3s for animated stickers).
- **Web App (Axum + Leptos WASM)**: Tactile dual-bridge workbench with English (default) and Indonesian toggle, plus light and dark themes. Exports `.wastickers` and `.zip` directly in the browser.
- **Android App (Tauri 2 + Kotlin)**: Dedicated Liquid Glass mobile interface with local Pack Library and 1-tap direct **Add to WhatsApp** import via a built-in Android `StickerContentProvider` (`ENABLE_STICKER_PACK` intent). Supports fetching Telegram packs through your STIXK proxy server so your Bot Token never sits inside the APK.

## Architecture

| Path | Role | Stack |
|---|---|---|
| `crates/core` | Shared conversion engine (`static`, `.tgs`, `.webm`, `.gif`, `.wastickers`, WA -> TG) | Rust, `image`, `webp`, `webp-animation`, `velato`, `vello_cpu`, `vp9dec` |
| `crates/cli` | Terminal converter (`stixk tg-to-wa`, `stixk wa-pack`) | Rust, `clap` |
| `crates/server` | HTTP API, cached Telegram Bot API proxy, and static web host | Rust, `axum`, `tokio` |
| `web` | Browser workbench UI (EN/ID, Light/Dark) | Rust, Leptos 0.8 CSR (WASM), `trunk` |
| `app/ui` | Android Liquid Glass mobile UI (EN/ID, 3-tab dock) | Rust, Leptos 0.8 CSR (WASM), `trunk` |
| `app/src-tauri` | Native Android runtime, local Pack Library, and WhatsApp `StickerContentProvider` | Tauri 2, Rust, Kotlin |

## Sticker Format Rules Enforced Automatically

| Rule | WhatsApp (`.wastickers`) | Telegram (`.webp` / `.webm`) |
|---|---|---|
| Dimensions | `512 x 512 px` WebP | `512 px` on longest side |
| Static limit | `<= 100 KB` | `<= 512 KB` WebP |
| Animated limit | `<= 500 KB`, `<= 10s` | `<= 256 KB` VP9 WebM (alpha, `<= 3s`, `<= 30 fps`, muted) |
| Tray icon | `96 x 96 px` PNG, `<= 50 KB` | Not required |
| Pack size | `3 - 30` stickers, all static or all animated | Upload files from zip via `@Stickers` |

## Quick Start

### 1. Configure Bot Token

Create a bot with `@BotFather`, copy `.env.example` to `.env`, and add your token:

```bash
cp .env.example .env
```

```env
TG_BOT_TOKEN=123456789:AAH...
```

### 2. Run the Web App Locally

Requires Rust (`wasm32-unknown-unknown` target) and `trunk`:

```bash
cd web
trunk build --release
cd ..
cargo run --release -p stixk-server
```

Open `http://127.0.0.1:3000`.

### 3. Run the CLI

```bash
cargo run --release -p stixk -- tg-to-wa https://t.me/addstickers/Animals --author "STIXK"
```

### 4. Deploy Server with Docker

```bash
docker build -t stixk-server .
docker run -p 3000:3000 -e TG_BOT_TOKEN="123456789:AAH..." stixk-server
```

To bake your hosted proxy URL into Android APK builds automatically, set the repository variable `STIXK_DEFAULT_SERVER_URL` in **Settings -> Secrets and variables -> Actions -> Variables**.

### 5. Android APK Releases

Download the latest signed ARM64 APK from [GitHub Releases](https://github.com/Rifgz24/STIXK/releases).

Release codename series: **Prism** (`v0.1.x`) -> **Quartz** (`v0.2.x`) -> **Mica** (`v0.3.x`) -> **Opal** (`v1.0.x`).

## Testing

```bash
cargo test --workspace --all-features
```

## License

[MIT](LICENSE)

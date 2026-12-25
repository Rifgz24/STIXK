# Changelog

All notable changes to **STIXK** are documented here.
Versioning follows SemVer with optical glass codenames (`0.1.x` "Prism").

## [0.1.1] - 2026-12-25 ("Prism")

### Added
- **Web-to-APK Sync (`stixk://import`)**: tapping **Add to WhatsApp** on the STIXK website (`https://stixk.vercel.app`) detects if the STIXK Android app is installed; if installed, it opens STIXK, syncs the converted pack directly, and pops up WhatsApp's Add dialog automatically. If not installed, it redirects to the latest GitHub Release.
- **Web App Workflow Parity**: added Pack Name + Author fields on Web home, **Fetch & Convert** / **Pick Stickers** flow, balanced `Name 1`, `Name 2` multi-pack split, and tactile **Ready for WhatsApp** pack cards with per-pack `.wastickers` downloads.

## [0.1.0] - 2026-12-25 ("Prism")

First public release of **STIXK**, a Rust-powered two-way Telegram and WhatsApp sticker converter (Web + Android APK).

### Added
- **Two-Way Conversion Core (`stixk-core`)**:
  - Static stickers (`.webp`, `.png`, `.jpg`) -> 512x512 WebP (<= 100 KB) + 96x96 PNG tray icon.
  - Animated Telegram Lottie (`.tgs`) rendered in pure Rust (`velato` + `vello_cpu`) -> animated WebP (<= 500 KB).
  - Video stickers (`.webm` VP9 with alpha) decoded in pure Rust (`vp9dec`) -> animated WebP (<= 500 KB).
  - GIF -> animated WhatsApp WebP, and WhatsApp `.wastickers` -> Telegram `.zip` for `@Stickers`.
- **Android App (Liquid Glass UI)**:
  - 3-tab mobile layout (`Convert`, `Library`, `Settings`) with Dark Glass / Light Glass themes and bilingual **EN (default) / ID** switcher.
  - Pack Name and Author fields directly on Home (auto-filled from Telegram pack title and editable before converting).
  - **Convert-First Ready Packs Flow**: **Fetch & Convert** or **Pick Stickers** converts once with parallel workers and live progress, then lists ready packs on Home and in Library for instant 1-tap **Add to WhatsApp** without re-converting if cancelled.
  - **Balanced Multi-Pack Split**: packs over 30 stickers split automatically into `Name 1`, `Name 2`, etc., balancing tails (for example 31 -> 28 + 3) to satisfy WhatsApp's 3-to-30 sticker rule.
  - **Background Conversion Service**: Android `ConversionForegroundService` (`dataSync` + partial `WakeLock` + silent progress notification) keeps conversions running reliably when switching apps or locking the screen.
  - **Direct WhatsApp Import**: built-in `StickerContentProvider` supporting WhatsApp and WhatsApp Business plus `.wastickers` share fallback.
  - **Proxy-First Setup**: pre-configured with `https://stixk.vercel.app` so users do not need to create their own Telegram bot, while conversion runs locally on device.
  - Custom STIXK launcher icon and dark `#0A1219` adaptive icon background.
- **Web App (`https://stixk.vercel.app`)**:
  - Leptos WASM frontend + Axum backend deployed on Vercel Fluid Compute with Telegram link inspector, selective picker, and `.wastickers` / Telegram `.zip` downloads.

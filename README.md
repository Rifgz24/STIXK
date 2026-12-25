# STIXK

Konverter stiker dua arah antara Telegram dan WhatsApp berbasis Rust (statis, animasi `.tgs`, video `.webm`, dan paket `.wastickers`).

## Struktur Proyek

- `crates/core`: pustaka inti konversi (statis WebP, Lottie `.tgs` via `velato` + `vello_cpu`, video `.webm` VP9 alpha via `vp9dec`, packer `.wastickers`, dan konversi WA ke Telegram).
- `crates/cli`: CLI `stixk` untuk konversi langsung dari terminal.
- `crates/server`: backend `axum` (proxy aman Bot API Telegram + endpoint konversi + static host web).
- `web`: antarmuka web Rust (Leptos CSR WASM, dibuild dengan `trunk`).

## Persiapan

Salin `.env.example` menjadi `.env` lalu isi token bot dari `@BotFather`:

```powershell
Copy-Item .env.example .env
```

```env
TG_BOT_TOKEN=123456789:AAH...
```

## Menjalankan Web

```powershell
# 1. Build frontend WASM
cd web
trunk build --release
cd ..

# 2. Jalankan server (API + Web UI di http://127.0.0.1:3000)
cargo run --release -p stixk-server
```

## Menjalankan CLI

```powershell
cargo run --release -p stixk -- tg-to-wa https://t.me/addstickers/Animals --author "nama"
```

## Pengujian

```powershell
cargo test --workspace --all-features
```

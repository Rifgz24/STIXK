# STIXK Android Mobile UI Direction (Liquid Glass)

## Owner Override Record (R-37)
- **Rule**: R-10 (Glassmorphism dose cap: max 1-2 elements).
- **Decision**: Owner explicitly requested full Liquid Glass aesthetic for the Android APK, distinct from the tactile warm-paper web UI, while avoiding AI glass slop.
- **Anti-Slop Guardrails**:
  1. Calm atmospheric backdrop derived solely from `stixk-icon.svg` (`#0783C5` cerulean & `#15B77E` emerald) at soft daylight/coastal luminance; zero purple/pink neon gradients or glowing orbs.
  2. Three distinct optical glass depths (crystal floating dock `blur(24px)`, frosted content vellum `blur(14px)`, recessed solid checkerboard sticker wells) with 1px directional specular top highlights.
  3. High-opacity frosted fill guarantees WCAG AA contrast >= 7:1 on body text and >= 5.15:1 on buttons across the worst spot of the backdrop in both Light and Dark glass modes.
  4. Zero neon glow, zero decorative emojis, zero fake metrics.

## Design Read
Reading this as: thumb-first Android utility app for converting and directly importing Telegram/WhatsApp sticker packs, in an optical Liquid Glass style derived from `stixk-icon.svg`, dial ENERGY 2 / RHYTHM 2 / MOTION 2.

## Navigation & Structure (Mobile-First)
- Compact frosted top app bar (`stixk-icon.svg` + `STIXK` + theme toggle).
- Floating Liquid Glass 3-tab bottom dock (`Konversi`, `Koleksi`, `Setelan`) with safe-area bottom inset and 48px touch targets.
- Dedicated local pack shelf (`Koleksi`) with 1-tap direct `Tambah ke WA` import, `.wastickers` export, and delete.

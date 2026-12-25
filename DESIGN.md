# STIXK Design Direction (v2 - Tactile Die-Cut Upgrade)

## Identity & Purpose
- **Product**: STIXK, konverter stiker dua arah antara Telegram dan WhatsApp (statis, animasi `.tgs`, video `.webm`).
- **Logo**: `assets/stixk-icon.svg` (X saling silang 45 derajat: kiri `#15B77E` hijau WA, kanan `#0783C5` biru TG).
- **Direction**: Meja Potong Stiker Taktil + Switcher Dual-Bridge TG <-> WA.
- **Dial**: `ENERGY 3 / RHYTHM 3 / MOTION 2`

## Design Read
Reading this as: expressive tactile web utility for converting Telegram and WhatsApp sticker packs, styled as a die-cut sticker print-bench with bold ink framing, hard paper-sheet offset shadows, and a dual-bridge color polarity derived from `stixk-icon.svg`, dial ENERGY 3 / RHYTHM 3 / MOTION 2.

## Color System (Verified WCAG AA via contrast-check.py)
- **Light Mode (Default, warm matte sticker paper)**:
  - `--bg`: `#F5F1E8` (warm sticker paper), `--surface`: `#FFFFFF`, `--surface-alt`: `#EAE4D7`
  - `--ink`: `#14171A` (15.96:1 on bg, 17.99:1 on surface), `--muted`: `#4B5560` (6.96:1+)
  - `--wa-brand`: `#15B77E` (raw logo green with `#14171A` ink: 6.95:1 PASS!)
  - `--wa`: `#0D8359` (button with `#FFFFFF` ink: 4.76:1 PASS)
  - `--tg`: `#066EA6` (button with `#FFFFFF` ink: 5.54:1 PASS)
  - `--tg-seam`: `#0783C5` (raw logo blue for non-text borders/ribbons)
  - Inverted Rules Band: `--slab-bg`: `#161B20`, `--slab-ink`: `#F7F5F0` (15.91:1), `--slab-muted`: `#B5C0CC` (9.39:1), `--slab-wa`: `#3AD69D` (9.31:1), `--slab-tg`: `#5AC4F4` (8.78:1)
- **Dark Mode (Full toggle, charcoal print desk)**:
  - `--bg`: `#101418`, `--surface`: `#171D23`, `--surface-alt`: `#1E262E`
  - `--ink`: `#F2F4F7` (16.79:1), `--muted`: `#A7B2BE` (8.59:1)
  - `--wa`: `#2FD096` with `#061A12` ink (9.09:1), `--tg`: `#38B2EC` with `#07131A` ink (7.83:1)
  - Inverted Rules Band: `--slab-bg`: `#0A0D10` with `#171D23` cards and crisp borders.

## Typography
- **Display**: `Bricolage Grotesque` (700/800) for chunky, tactile poster-like headings and platform bridge titles.
- **UI Body**: `Plus Jakarta Sans` (400/500/600/700) for crisp Indonesian legibility.
- **Technical Metadata**: `IBM Plex Mono` (500/600, tabular-nums) strictly for dimensions (`512x512`), byte limits (`100 KB`, `500 KB`, `256 KB`), and counts.

## Motifs & Tactile Craft
- **Hard offset shadows** (`4px 4px 0` / `6px 6px 0`, zero mushy blur): evokes layered die-cut sticker sheets resting on a cutting mat.
- **45-degree diagonal cut motif**: chamfered CTA corners + a 45-degree two-tone diagonal seam (`#0783C5` / `#15B77E`) above the workbench that flips when direction swaps.
- **Transparency checkerboard**: inside sticker preview tiles so alpha borders are immediately inspectable.
- **Motion (MOTION 2)**: tactile hover lifts (`translate(-2px, -2px)` + shadow expansion), active press (`translate(2px, 2px)`), 180-degree swap rotation, and crisp panel state transitions (all disabled under `prefers-reduced-motion: reduce`).
- **Rhythm (RHYTHM 3)**: asymmetric 2-column intro + live Spec Stamp card -> full-width Dual-Bridge workbench -> full-bleed inverted dark Rules & Workflow spread -> compact footer.

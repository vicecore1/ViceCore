# ViceCore — Windows x64 Xbox Series (Scarlett) GDK & D3D12 Runtime (`v1.4.2`)

**ViceCore** is an open-source (`GPL-3.0-or-later`) Windows x64 **Xbox Series X|S (Scarlett / Gen9)** GDK compatibility layer, **RDNA2 shader recompiler**, and bilingual desktop launcher written in Rust. Built on the verified `VODKA v0.7.6` + `vodka-rdna` + `larp-amd` runtime architecture, it translates console **PE32+** executables, **`d3d12_xs`** graphics command lists, **`xgameruntime` / `KernelX` / `XMem`** calls, **`DirectStorage` / `BCPack`** streams, and **`XMA2` / Opus** audio natively onto **Windows 10/11 DirectX 12** with Hardware DXR 1.1.

> **Legal & Privacy Notice:** This repository and its releases contain **zero copyrighted game files, assets, keys, or proprietary title binaries**. You must supply your own legally dumped console folder containing `MicrosoftGame.Config`. The runtime and launcher perform **zero startup telemetry** and **zero sibling-folder auto-scanning**.

---

## Quick Start (Packaged Release)

1. Download **`ViceCore-v1.4.2.zip`** and **`ViceCore-v1.4.2-SHA256SUMS.txt`** from [GitHub Releases](https://github.com/vicecore1/ViceCore/releases/latest).
2. Extract the archive to an SSD (keep the full folder structure intact).
3. Double-click **`ViceCore.cmd`** at the root of the extracted folder.
4. Click **Select Folder...** and choose your title folder containing `MicrosoftGame.Config`.
5. Pick a preset (**`Smooth & Sharp`** recommended, **`Performance`**, **`High Quality`**, or **`Custom`**) — check the live **Approx. VRAM fit** bar — and click **PLAY GAME**.

> **Upgrading from `v1.3.3`:** `larp-shader`, `shader_cache.rs`, and all `174` `bin\shader-replace\` binaries match the `v1.3.3` baseline byte-for-byte — existing `v1.3.3` shader caches are reused immediately with **zero rebuild**.

---

## What's New in `v1.4.2`

### 1. Clean Visual Baseline Restored (`v1.3.3` / `VODKA v0.7.6` + `vodka-rdna`)
- **Reverted experimental `v1.4.0` shader rewrite:** Restored `crates/larp-shader/`, `shader_cache.rs`, and all replaced shader sources/DXILs to the verified `v1.3.3` baseline (removing `LARP_SKIPPED_SCALARS`, CFG edge-join changes, and 7 experimental RT shader edits that caused visual corruption and forced full shader rebuilds).
- **Reverted un-adopted `v1.4-rc.1` GPU changes:** Removed `aniso_point_mip` and `buffer_slot_held` (neither is enabled in `VODKA v0.7.7`).
- **Removed experimental neural rendering:** Completely removed neural rendering from the runtime, `F3` overlay, `F10` menu, `F5` hotkey, launcher UI, and mods catalog (`74` entries). Legacy `neural_rendering*` keys in `settings.ini` are automatically stripped on launch, and unconditional ZLUDA/HIP `PATH` injection has been removed.

### 2. Targeted Stability Fixes (Zero Cache Break)
- **FSR 4 → 3.x fallback leak fix (`crates/larp-gpu/src/fsr.rs`):** Destroys a non-null FidelityFX context returned on error before retrying the FSR 3.x fallback (credited to `clancy-larp`).
- **Heap-event record pool sentinel guard (`apps/larp/src/heap_events.rs`):** Stops writing at address `0` when the 48-byte record pool free-list head reaches `0x1_FFFF` (`larp#6419`, credited to `clancy-larp`).

### 3. Simplified Launcher & Verified Defaults
- **Clean 4-card Settings page:** Collapsed 9 cards (~42 controls) down to **4 plain-language groups** (`Display & FPS`, `Graphics`, `Language & Input`, `Advanced` — 24 real, wired options). Safe engine optimizations (`LARP_DEFER_LISTS`, `LARP_REBAR_LOCKFREE`, `LARP_WARM_MANIFEST`, `LARP_HEAP_PASS_HELPERS`, `LARP_DISABLE_ECOQOS`, `LARP_RAW_MOUSE_THREAD`, `LARP_ECORE_OFFLOAD`, `LARP_EVEN_PACING`) run automatically under the hood.
- **Restored sharp defaults & presets:**
  - `Auto` upscaler defaults to **AMD FSR 4 (AI)** (`4.1`, with automatic `3.x` fallback) on AMD RDNA2/3/4 GPUs with `>= 10 GB` VRAM, **NVIDIA DLSS** on RTX GPUs, and **AMD FSR 3.1** otherwise.
  - **`Smooth & Sharp` (default):** `1080p` on mid-range / 8–12 GB GPUs (`1440p` on higher-tier GPUs), **`Full RT`** (keeping native dynamic shadows without VRS blockiness), **`Quality (67%)`**, and **async 2x Frame Generation** (`Series S` profile default for `<= 24 GB` RAM / `<= 12 GB` VRAM).
  - **`Performance`:** `1080p`, `Balanced (58%)`, `Smart RT + VRS`, Frame Generation `Off`.
  - **`High Quality`:** `1440p` (`1080p` on `<= 8 GB`), `Full RT`, `Quality (67%)` (or `Ultra Quality` on high-tier GPUs), async 2x Frame Generation.
- **Environment variable audit:** Removed dead `LARP_VSYNC`, `LARP_TEARING`, and `LARP_WEATHER_FIX` variables; wired **Allow Tearing** to the real **`LARP_NO_TEARING=1`** flag when disabled.

---

## Core Features
- **Upscaling & Frame Generation:** AMD FSR 4.1 / 3.1 + async Present-Queue FSR 3.1 FG, NVIDIA DLSS SR + FG/MFG, Intel XeSS 2 + XeLL + XeSS FG, and optional `OptiScaler` bridge.
- **Crisp TrueType Overlay & Pre-Compile Hold:** Full pipeline pre-compile (`LARP_PIPELINE_HOLD=all`, or `Fast` mode for background compilation), unified `F10` Hub, `F12` Live Mods Manager, `F3` performance overlay, `F6` 30-second benchmark.
- **Built-in Arabic Localization Pack:** Non-destructive runtime hook with 4 bundled Arabic font atlases and pure Arabic/English launcher UI.
- **Community Mods Manager (`74` entries):** 1-click install for `.dll` / `.asi` / `.luau` mods and standalone tools from official GitHub releases.

---

## Building & Testing from Source

```powershell
cargo test -p larp-gpu -p larp-hle -p larp-game -p larp
```

```powershell
$env:CARGO_PROFILE_RELEASE_DEBUG = '0'
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
$env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
$env:RUSTFLAGS = '-C target-cpu=x86-64-v3 -C debuginfo=0 -C strip=symbols -C link-arg=/DEBUG:NONE -C link-arg=/BREPRO -C link-arg=/PDBALTPATH:none'
cargo build --release --bin larp
```

---

## In-Game Hotkeys
- **`F10`** — Unified Settings Hub (`Display` · `Graphics` · `Mods` · `Tools`)
- **`F12`** — Live Mods Manager · **`F3`** — Performance Overlay · **`F6`** — 30s In-Game Benchmark
- **`F7`** — First-Person Camera · **`F8`** — Vehicle Auto-Center · **`F9`** — Visual Reset · **`F11`** — Native Mouse Toggle

---

## License & Attribution

Licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [`LICENSE`](LICENSE) and [`THIRD-PARTY.md`](THIRD-PARTY.md).

Built on the upstream open-source `larp` and `larp-amd` compatibility architecture, sharing the `VODKA v0.7.6` and `vodka-rdna` core with compatible GPL-3.0-or-later fixes credited to `ka1qux/clancy-larp`, `VictoryX-dev/Revive`, `MiniXS`, and community contributors.

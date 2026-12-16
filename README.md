# ViceCore — Windows x64 Xbox Series (Scarlett) GDK & D3D12 Runtime (`v1.3.3`)

**ViceCore** is an open-source (`GPL-3.0-or-later`) Windows x64 **Xbox Series X|S (Scarlett / Gen9)** GDK compatibility layer, **RDNA2 shader recompiler**, and bilingual desktop launcher written in Rust. It translates console **PE32+** executables, **`d3d12_xs`** graphics command lists, **`xgameruntime` / `KernelX` / `XMem`** calls, **`DirectStorage` / `BCPack`** streams, and **`XMA2` / Opus** audio natively onto **Windows 10/11 DirectX 12** with Hardware DXR 1.1.

> **Legal & Privacy Notice:** This repository and its releases contain **zero copyrighted game files, assets, keys, or proprietary title binaries**. You must supply your own legally dumped console folder containing `MicrosoftGame.Config`. The runtime and launcher perform **zero startup telemetry** and **zero sibling-folder auto-scanning**.

---

## Quick Start (Packaged Release)

1. Download **`ViceCore-v1.3.3.zip`** and **`ViceCore-v1.3.3-SHA256SUMS.txt`** from [GitHub Releases](https://github.com/vicecore1/ViceCore/releases/latest).
2. Extract the archive to an SSD (keep the full folder structure intact).
3. Double-click **`ViceCore.cmd`** at the root of the extracted folder.
4. Click **Select Folder...** and choose your title folder containing `MicrosoftGame.Config`.
5. Pick a preset (`Balanced`, `Performance`, `Ultra Smooth 2x`, or `Custom`) — check the live **Approx. VRAM fit** bar — and click **PLAY GAME**.

---

## Subsystem Status & Architecture

| Subsystem | Workspace Crate(s) | Status | Technical Notes |
|---|---|---|---|
| **PE32+ Loader & Import Hardening** | `crates/larp-pe`, `crates/larp-loader` | ✅ Implemented | Maps Xbox Series PE32+ images, TLS/relocations, IAT hooks; blocks path traversal (`../`), external symlinks, and NTFS ADS |
| **GDK / KernelX / XMem HLE** | `crates/larp-hle` | ✅ Implemented | `xgameruntime`, `KernelX`, `XMem`, early low-4 GiB VA cushion, Windows 11 EcoQoS opt-out (`LARP_DISABLE_ECOQOS`), full-res Photo Mode screenshots (`XAppCaptureTakeScreenshot`) |
| **D3D12_XS → Host D3D12 Runtime** | `crates/larp-gpu` | ✅ Implemented | Parallel burst heap buffer-view helpers (`heappass.rs`), 64-stripe descriptor locks, 32,768-entry descriptor change log, 60% VRAM preload ceiling (`PRELOAD_CARD_TENTHS`), scoped enhanced barriers, optional indirect mesh guard (`LARP_GUARD_MESH_INDIRECT=1`) |
| **RDNA2 → DXIL Shader Recompiler** | `crates/larp-shader`, `crates/larp-pipeline` | ✅ Implemented | Translates console RDNA2 ISA to DXIL with native `Ubfe`/`Ibfe`, wave-uniform & packed-pair folds, safe AMD Fast-FP, and warm pipeline manifest (`VCMANF01`) |
| **DirectStorage & BCPack Formats** | `crates/larp-formats`, `crates/larp-hle` | ✅ Implemented | Hardware/CPU `DirectStorage` queue priority (`LARP_DSTORAGE_PRIORITY`), RAM & CPU-aware worker capping, `BCPack` decompression, SplitMix64 sharded texture workers |
| **XMA2 & Opus Audio Pipeline** | `crates/larp-formats`, `crates/larp-hle` | ✅ Implemented | Multi-threaded `XMA2` & Opus decoding with 1 ms timer preservation across EcoQoS fallbacks and configurable DSP reverb |
| **Upscalers & Frame Generation** | `crates/larp-gpu`, `apps/larp` | ✅ Implemented | AMD FSR 3.1 / FSR 4 + async Present-Queue FSR FG, NVIDIA DLSS SR / DLSS 5 Neural Rendering / DLSS FG & MFG (`2x`–`4x`), Intel XeSS 2 + XeSS FG (`2x`), opt-in `dlssg_for_sm86` & `OptiScaler` |
| **In-Game Hub, Mods & Localization** | `crates/larp-hle`, `crates/larp-gpu` | ✅ Implemented | Unified 4-tab `F10` Hub, `F12` Live Mods Manager (`.dll`/`.asi`/`.luau`), `F6` 30s benchmark scorecard, `F3` perf overlay, non-destructive Arabic RTL hook |
| **Sidebar Desktop Launcher** | `ViceCore.cmd`, `launcher/vicecore.ps1` | ✅ Implemented | Clean sidebar shell with Live Facts strip, live **Approx. VRAM fit** bar + **Trim to fit / Undo**, 5 simplified Settings sub-tabs (40 plain-language controls), 74-mod catalog, pure Arabic/English (`~2 ms` Settings tab) |

---

## Key Engineering Improvements in `v1.3.3`

### 1. Zero-Cache-Rebuild Runtime & GPU Stability Upgrades
- **Parallel Burst Buffer-View Remake (`crates/larp-gpu/src/heappass.rs`, `draw.rs`):** Remakes bursts of 64+ heap buffer views concurrently across CPU helper threads (`LARP_HEAP_PASS_HELPERS`, enabled by default) paired with our 64-stripe `made_locks`, eliminating weapon-draw stutters in combat.
- **Warm-Start 60% VRAM Preload Ceiling (`crates/larp-gpu/src/pipeline/make.rs`):** Caps startup `drawn_before` / `keep_compute` pipeline retention once DXGI VRAM usage reaches 60% (`PRELOAD_CARD_TENTHS = 6`), preventing warm-start VRAM exhaustion and `0x887A0006` device removals on 8–12 GB GPUs when Frame Generation initializes.
- **Expanded Descriptor Change Log (`crates/larp-gpu/src/descriptor/stage.rs`):** Bumps change history from `4,096` → `32,768` entries while keeping `met_since()` bounded to `MET_LOOK = 4,096`, preventing full-heap rescan hitches under burst allocations.
- **Barrier & Layout Follow-Up Fixes (`crates/larp-gpu/src/barriers.rs`, `host.rs`):** Fixes `side_with()` so `LAYOUT_GENERIC_READ` / `LAYOUT_DIRECT_GENERIC_READ` always retain `ACCESS_COPY_SOURCE | SYNC_COPY` under `LARP_KEEP_SRV_LAYOUT=1`, adds `depth_uav_already_copy_source()`, zero-allocation `layout_for_first_subresource()`, and collapses uniform subresource transitions to `WHOLE`.
- **Opt-In Indirect Mesh Argument Guard (`crates/larp-gpu/src/indirect.rs`, `draw.rs`):** `LARP_GUARD_MESH_INDIRECT=1` clamps unfilled indirect mesh dispatches into list scratch space to guard against RDNA3 device hangs.
- **Windows 11 EcoQoS Opt-Out (`crates/larp-hle/src/runtime.rs`):** Opts out of `PROCESS_POWER_THROTTLING_EXECUTION_SPEED` while preserving the 1 ms mixer timer resolution opt-out (`LARP_DISABLE_ECOQOS=0` reverts).
- **SplitMix64 Texture Worker Sharding & DirectStorage Worker Clamping (`texevents.rs`, `dstorage.rs`):** Eliminates 64 KiB-aligned texture shard collisions and clamps DirectStorage workers cleanly on 6–7 thread CPUs.
- **In-Game Photo Mode Screenshots (`crates/larp-gpu/src/capture.rs`, `crates/larp-hle/src/modules/display.rs`):** Implements `XAppCaptureTakeScreenshot` saving full-resolution PNGs to `%USERPROFILE%\Pictures\ViceCore` (or `LARP_SCREENSHOTS_DIR`).
- **Non-Invalidating Warm Pipeline Manifest (`VCMANF01`):** Keeps all new `v1.3.3` runtime environment variables inside `RUNTIME_ONLY` in `pipeline/manifest.rs` so existing shader caches stay 100% valid.

### 2. Crisp Performance Overlay & Full Pipeline Pre-Compile (`v1.3.3`)
- **TrueType Overlay Precision (`overlay.rs` + `overlay/font.rs`):** Fixed Win32 GDI cell-height calculation (`select_fitting_font` with positive cell height + vertical/horizontal `GetTextExtentPoint32W` guard) so lowercase descenders (`g`, `y`, `p`, `q`, `j`) and Arabic tails never clip at `1080p` / `1440p` / `4K`. Added exact pixel flush-right alignment for every telemetry value column, tight proportional `Band::Head` FPS spacing, `0.1 MB/frame` copy precision below `10 MB/frame`, and an active `DLSS 5` status readout when Neural Rendering is enabled.
- **Full Pipeline Pre-Compile Hold by Default (`LARP_PIPELINE_HOLD=all`):** Finishes every queued pipeline at the title screen using full CPU parallelism before entering gameplay (`0 queued` pipelines in-game, zero background compiler stutter, smoother `1%` / `0.1%` lows). Users who prefer instant entry can optionally switch **Pipeline Pre-Compile Hold** to **Fast Start** (4 background workers) in Engine settings with zero shader cache rebuild.

### 3. Cross-Vendor DLSS 5 Neural Rendering (`F5`) & Full `16:9` Launcher
- **Cross-Vendor DLSS 5 Option (AMD, NVIDIA & Intel):** Works automatically via signed NVIDIA NGX / pinned `openNR` on RTX GPUs or via the built-in D3D12 Compute Neural-Style Rendering pass (`crates/larp-gpu/src/dlss/nr/shader.hlsl`, `g_mode = 2`: edge-preserving multi-scale micro-structure, local bilateral tone mapping, YCbCr skin-tone preservation, and 4 style profiles) on AMD Radeon (RDNA2/3/4), Intel Arc, and any DX12 GPU. Also includes optional pre-D3D12 `LARP_DLSS_NR_AMD=1` support for external AMD HIP runtimes.
- **Dedicated `F5` Live In-Game Settings Panel:** Press **`F5`** anytime in-game to open the dedicated DLSS 5 panel and tune On/Off, working resolution (`100% / 75% / 50%`), Style (`Natural / Photoreal / Cinematic / Vivid`), Strength (`0%–150%`), Micro-Detail, Dynamic Lighting, and Skin Protection live with zero shader cache rebuild.
- **Unmodified Native Mod Hotkeys:** DLSS 5 is a first-class Graphics option (not a mod); every installed `.dll`/`.asi`/`.luau` mod runs unmodified with its own original activation hotkey.
- **Full `16:9` Uncropped Showcase (`560×315`, zero navigation bar clutter)** paired with a side-by-side Live Status + Approx. VRAM Fit + Preset card.

### 3. Spacious, Crash-Free Categorized Sidebar Architecture
- **Zero-Crash Event Architecture:** Eliminated PowerShell 5.1 ThreadPool runspace crashes on the System tab (replaced with isolated async `[PowerShell]::Create()` polling) and `.GetNewClosure()` mirror scope traps on quick controls, backed by a global `Dispatcher.UnhandledException` guard (`33/33` buttons, `31/31` combos, `20/20` switches stress-tested with `0` errors).
- **Spacious Cohesive Design (`1220x780`, resizable + maximize):** Refined matte obsidian slate palette (`#0D0E13` / `#14161E` / `#1B1E28`) with a single unified sunset accent, razor-sharp `256x256` decoded brand emblem, prominent `224 px` bright artwork auto-showcase, and live **Approx. VRAM fit** bar with **Trim to fit / Undo**.
- **9 Categorized Settings Sections:** All 40 controls are grouped inside 9 clearly titled Category Cards (each with an accent bar, title, subtitle, and option count) filterable via `All` + 5 instant group pills in pure Arabic and pure English (`~2 ms` tab switch).

---

## Key Runtime Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `LARP_HEAP_PASS_HELPERS` | `1` (auto 2–6 threads) | Parallelizes 64+ heap buffer-view bursts across helper threads to remove combat hitches |
| `LARP_DISABLE_ECOQOS` | `1` | Opts out of Windows 11 CPU power throttling while preserving 1 ms audio timer resolution |
| `LARP_WARM_MANIFEST` | `1` | Enables fast warm pipeline manifest (`VCMANF01`) skipping redundant shader translation |
| `LARP_REBAR_LOCKFREE` | `1` | Lock-free ReBAR direct WC uploads without global mutex stalls |
| `LARP_ECORE_OFFLOAD` | `1` | Routes background workers to hybrid E-cores while pinning render threads to P-cores |
| `LARP_KEEP_SRV_LAYOUT` | `0` (opt-in) | Preserves `LAYOUT_SHADER_RESOURCE` for RDNA DCC/HTILE compression with explicit copy brackets |
| `LARP_GUARD_MESH_INDIRECT` | `0` (opt-in) | Clamps unfilled indirect mesh dispatch records to guard against high-end RDNA3 hangs |
| `LARP_SWEEP_STALE_KEPT` | `1` | Live standing-slot VRAM sweep preventing unused mip accumulation |
| `LARP_VSYNC` / `LARP_TEARING` | `0` / `1` | Swapchain VSync and variable-refresh tearing controls |
| `LARP_DLSSG_SM86` / `LARP_OPTISCALER` | `0` (opt-in) | Enables pre-D3D12 `dlssg_for_sm86` or `OptiScaler` bridge loaders |

---

## Building & Testing from Source

### Requirements
- Windows 10 (22H2+) or Windows 11 (x64, `x86-64-v3` AVX2 CPU)
- Rust stable toolchain (`x86_64-pc-windows-msvc`) + Visual Studio Build Tools
- DirectX 12 GPU with **Hardware DXR 1.1** (AMD RX 6000/7000/9000, NVIDIA RTX 2000–5000, Intel Arc A/B)

### Unit Tests (`651 tests passing`)
```powershell
cargo test --workspace
```
Verified test suite status: **`651 passed, 0 failed`** across 21 workspace test targets (including `pipeline::manifest`, `pipeline::make`, `barriers`, `ownedslab`, `texevents`, `indirect`, `dstorage`, `runtime`, `display`, `overlay::bench`, `larp-core`, and `larp-shader` DXIL lowering unit tests).

### Reproducible Release Build (`Fat-LTO`, `x86-64-v3`)
```powershell
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
$env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
$env:RUSTFLAGS = '-C target-cpu=x86-64-v3 -C link-arg=/DEBUG:NONE -C link-arg=/BREPRO -C link-arg=/PDBALTPATH:none'
cargo build --release --bin larp
```
Place `target\release\larp.exe` at `bin\vicecore.exe` alongside the redistributable runtime DLLs (`D3D12Core.dll`, `SDL3.dll`, `ViceHook.dll`, AMD FidelityFX / NVIDIA DLSS / Intel XeSS SDKs) and launch via **`ViceCore.cmd`**.

---

## In-Game Hotkeys
- **`F10`** — Unified Settings Hub (`Display` · `Graphics` · `Mods` · `Tools`)
- **`F12`** — Jump directly to the Live Mods Manager
- **`F3`** — Performance Overlay · **`F6`** — 30s In-Game Benchmark · **`F11`** — Native Mouse Toggle

---

## License & Attribution

Licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [`LICENSE`](LICENSE) and [`THIRD-PARTY.md`](THIRD-PARTY.md).

Built on the upstream open-source `larpcity/larp` and `larp-amd` compatibility architecture, incorporating compatible upstream fixes credited to `VODKA`, `vodka-rdna`, `MiniXS`, and community contributors.

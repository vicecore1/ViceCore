# ViceCore — Windows x64 Xbox Series (Scarlett) GDK & D3D12 Runtime (`v1.2.0`)

**ViceCore** is an open-source (`GPL-3.0-or-later`) Windows x64 **Xbox Series X|S (Scarlett / Gen9)** GDK compatibility layer, **RDNA2 shader recompiler**, and bilingual launcher written in Rust. It translates console **PE32+** executables, **`d3d12_xs`** graphics command lists, **`xgameruntime` / `KernelX` / `XMem`** calls, **`DirectStorage` / `BCPack`** streams, and **`XMA2` / Opus** audio natively onto **Windows 10/11 DirectX 12** with Hardware DXR 1.1.

> **Legal & Privacy Notice:** This repository and its releases contain **zero copyrighted game files, assets, keys, or proprietary title binaries**. You must supply your own legally dumped console folder containing `MicrosoftGame.Config`. The runtime and launcher perform **zero startup telemetry** and **zero sibling-folder auto-scanning**.

---

## Quick Start (Packaged Release)

1. Download **`ViceCore-v1.2.0.zip`** and **`ViceCore-v1.2.0-SHA256SUMS.txt`** from [GitHub Releases](https://github.com/vicecore1/ViceCore/releases/latest).
2. Extract the archive to an SSD (keep the full folder structure intact).
3. Double-click **`ViceCore.cmd`** at the root of the extracted folder.
4. Click **Select Game Folder...** and choose your title folder containing `MicrosoftGame.Config`.
5. Pick a preset (`Balanced`, `Ultra Smooth 2x`, or `Custom`) and click **PLAY**.

---

## Subsystem Status & Architecture

| Subsystem | Workspace Crate(s) | Status | Technical Notes |
|---|---|---|---|
| **PE32+ Loader & Import Hardening** | `crates/larp-pe`, `crates/larp-loader` | ✅ Implemented | Maps Xbox Series PE32+ images, TLS/relocations, IAT hooks; blocks path traversal (`../`), external symlinks, and NTFS ADS |
| **GDK / KernelX / XMem HLE** | `crates/larp-hle` | ✅ Implemented | `xgameruntime`, `KernelX`, `XMem` virtual/physical memory, early low-4 GiB VA cushion (`reserve_low4g_cushion`) before mod loads |
| **D3D12_XS → Host D3D12 Runtime** | `crates/larp-gpu` | ✅ Implemented | Native host command list recording, descriptor heap translation, enhanced barriers, DXR 1.1 BLAS/TLAS management, off-lock `ownedslab` drops |
| **RDNA2 → DXIL Shader Recompiler** | `crates/larp-shader`, `crates/larp-pipeline` | ✅ Implemented | Translates console RDNA2 ISA to DXIL with native `Ubfe`/`Ibfe`, wave-uniform & packed-pair folds, safe AMD Fast-FP, and warm pipeline manifest (`VCMANF01`) |
| **DirectStorage & BCPack Formats** | `crates/larp-formats`, `crates/larp-hle` | ✅ Implemented | Hardware/CPU `DirectStorage` queue priority (`LARP_DSTORAGE_PRIORITY`), `BCPack` decompression, console texture swizzle/tiling decode |
| **XMA2 & Opus Audio Pipeline** | `crates/larp-formats`, `crates/larp-hle` | ✅ Implemented | Multi-threaded `XMA2` & Opus decoding with 8C/16T worker scaling and configurable DSP reverb |
| **Upscalers & Frame Generation** | `crates/larp-gpu`, `apps/larp` | ✅ Implemented | AMD FSR 3.1 / FSR 4 + async Present-Queue FSR FG, NVIDIA DLSS SR / DLSS 5 Neural Rendering / DLSS FG & MFG (`2x`–`4x`), Intel XeSS 2 + XeSS FG (`2x`), opt-in `dlssg_for_sm86` & `OptiScaler` |
| **In-Game Hub, Mods & Localization** | `crates/larp-hle`, `crates/larp-gpu` | ✅ Implemented | Unified 4-tab `F10` Hub, `F12` Live Mods Manager (`.dll`/`.asi`/`.luau`), `F6` 30s benchmark scorecard, `F3` perf overlay, non-destructive Arabic RTL hook |
| **Bilingual Desktop Launcher** | `ViceCore.cmd`, `launcher/vicecore.ps1` | ✅ Implemented | Fast WPF launcher (~1.1s boot, ~25 ms Settings tab via async cache sizing), pure Arabic/English + 6 UI languages, 75-mod GitHub Releases catalog |

---

## Key Engineering Improvements in `v1.2.0`

### 1. Memory, Barriers & Multi-GPU Stability
- **Early Low-4 GiB Virtual Address Cushion (`apps/larp/src/main.rs`, `crates/larp-hle/src/modules/xmem.rs`):** Reserves a zero-commit `MEM_RESERVE` guard below 4 GiB (`512 → 384 → 256 → 128 → 64 MiB` fallback) **before** pre-D3D12 mod/bridge DLLs and drivers initialize, preventing `ADDRESS_32BIT` pool fragmentation crashes on warm starts.
- **Scoped Enhanced Buffer Barriers (`crates/larp-gpu/src/barriers.rs`, `host.rs`):** Replaces `SYNC_ALL` stalls around `HostList::card_constants_at` copies with scoped copy/shader sync barriers.
- **Opt-In RDNA DCC/HTILE Layout Preservation (`LARP_KEEP_SRV_LAYOUT=1`):** Preserves `LAYOUT_SHADER_RESOURCE` compression on AMD RDNA GPUs with explicit in-list copy bracketing in `dlssfg.rs`, `texture.rs`, and `passrec.rs`.
- **VRAM Spillover & Standing-Slot Control:** DXGI non-local shared-RAM spillover detection (`spilling_to_shared` in `cardmem.rs`), live standing-slot VRAM sweep (`LARP_SWEEP_STALE_KEPT`), Alias Pool `HIGH` residency (`LARP_RESIDENCY_ALIAS_POOL=1`), and shoreline/water alias-overlap limit (`LARP_ALIAS_OVERLAP_LIMIT=1`).
- **Non-Invalidating Warm Pipeline Manifest (`VCMANF01`):** Isolates 109+ pure runtime/UI/presentation/mod/localization environment variables into `RUNTIME_ONLY` in `pipeline/manifest.rs` so changing launcher options never invalidates `warm-manifest-v1.bin`.

### 2. Upscaling, Frame Generation & Pre-D3D12 Bridges
- **AMD FidelityFX:** FSR 3.1 / FSR 4 upscaling with aliased-resource barrier synchronization before `COMPUTE_READ` plus async Present-Queue Frame Generation (`LARP_PRESENT_QUEUE=1`, `LARP_FSR_FG_ASYNC=1`).
- **NVIDIA DLSS Stack:** DLSS Super Resolution, **DLSS 5 Neural Rendering** (`crates/larp-gpu/src/dlss/nr.rs`), DLSS FG/MFG (`2x`/`3x`/`4x`), and NVIDIA Reflex, with automatic vendor guard so non-NVIDIA cards skip NGX probes.
- **Intel XeSS 2:** Includes Ultra Quality Plus (`<= 1.35x`), reactive/responsive mask forwarding, post-upscale sharpening, and XeSS Frame Generation (`2x`).
- **Pre-D3D12 Add-On Loaders (`apps/larp/src/mods.rs`):** Opt-in loaders for `dlssg_for_sm86` (RTX 20/30) and `OptiScaler` with collision guards preventing simultaneous dual-DXGI hooking.

---

## Key Runtime Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `LARP_WARM_MANIFEST` | `1` | Enables fast warm pipeline manifest (`VCMANF01`) skipping redundant shader translation |
| `LARP_REBAR_LOCKFREE` | `0` (`1` in launcher) | Lock-free ReBAR ring uploads for reduced CPU render-thread contention |
| `LARP_ECORE_OFFLOAD` | `0` (`1` in launcher) | Routes background workers to hybrid E-cores while pinning render threads to P-cores |
| `LARP_KEEP_SRV_LAYOUT` | `0` (opt-in) | Preserves `LAYOUT_SHADER_RESOURCE` for RDNA DCC/HTILE compression with explicit copy brackets |
| `LARP_SWEEP_STALE_KEPT` | `1` | Live standing-slot VRAM sweep preventing unused mip accumulation |
| `LARP_RESIDENCY_ALIAS_POOL` | `1` | Marks alias render-target pools `HIGH` residency under WDDM VRAM pressure |
| `LARP_ALIAS_OVERLAP_LIMIT` | `1` | Prevents aliased RT/depth overlap halos along geometry & water edges |
| `LARP_DSTORAGE_PRIORITY` | `normal` | Configures DirectStorage worker thread priority |
| `LARP_DLSSG_SM86` / `LARP_OPTISCALER` | `0` (opt-in) | Enables pre-D3D12 `dlssg_for_sm86` or `OptiScaler` bridge loaders |

---

## Building & Testing from Source

### Requirements
- Windows 10 (22H2+) or Windows 11 (x64, `x86-64-v3` AVX2 CPU)
- Rust stable toolchain (`x86_64-pc-windows-msvc`) + Visual Studio Build Tools
- DirectX 12 GPU with **Hardware DXR 1.1** (AMD RX 6000/7000/9000, NVIDIA RTX 2000–5000, Intel Arc A/B)

### Unit Tests (`644 tests passing`)
```powershell
cargo test --workspace
```
Verified test suite status: **`644 passed, 0 failed`** across 21 workspace test targets (including `pipeline::manifest`, `barriers`, `host`, `overlay::bench`, `larp-core` i18n/affinity, and `larp-shader` DXIL lowering unit tests).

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

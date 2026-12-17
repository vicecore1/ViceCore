# ViceCore — Windows x64 Xbox Series (Scarlett) GDK & D3D12 Runtime (`v1.4.1`)

**ViceCore** is an open-source (`GPL-3.0-or-later`) Windows x64 **Xbox Series X|S (Scarlett / Gen9)** GDK compatibility layer, **RDNA2 shader recompiler**, and bilingual desktop launcher written in Rust. It translates console **PE32+** executables, **`d3d12_xs`** graphics command lists, **`xgameruntime` / `KernelX` / `XMem`** calls, **`DirectStorage` / `BCPack`** streams, and **`XMA2` / Opus** audio natively onto **Windows 10/11 DirectX 12** with Hardware DXR 1.1.

> **Legal & Privacy Notice:** This repository and its releases contain **zero copyrighted game files, assets, keys, or proprietary title binaries**, and **zero bundled NVIDIA DLSS 5 (`nvngx_dlssnr.dll`) or ZLUDA binaries**. You must supply your own legally dumped console folder containing `MicrosoftGame.Config` and any optional third-party neural rendering runtimes locally. The runtime and launcher perform **zero startup telemetry** and **zero sibling-folder auto-scanning**.

---

## Quick Start (Packaged Release)

1. Download **`ViceCore-v1.4.1.zip`** and **`ViceCore-v1.4.1-SHA256SUMS.txt`** from [GitHub Releases](https://github.com/vicecore1/ViceCore/releases/latest).
2. Extract the archive to an SSD (keep the full folder structure intact).
3. Double-click **`ViceCore.cmd`** at the root of the extracted folder.
4. Click **Select Folder...** and choose your title folder containing `MicrosoftGame.Config`.
5. Pick a preset (`Balanced`, `Performance`, `Ultra Smooth 2x`, or `Custom`) — check the live **Approx. VRAM fit** bar — and click **PLAY GAME**.

> **Upgrading from `v1.4.0`:** **`larp-shader` and `shaders/replace/` are untouched**, and all new `LARP_DLSS5NR_*` options are registered in `RUNTIME_ONLY` — so **zero shader-cache rebuild** is required.

---

## What's New in `v1.4.1`

### 1. Native AMD DLSS 5 FFI Backend (`crates/larp-gpu/src/dlss/nr/amd.rs`)
- **Direct `dlss5nr_runtime.dll` C API Integration:** Dynamically loads user-supplied `dlss5nr_runtime.dll` (`RedDukeDev/dlss5-nr-amd-custom` `v1.4.1`, MIT-licensed `runtime/include/dlss5nr.h`) on AMD Radeon GPUs (RDNA2 `gfx10-3-generic`, RDNA3, RDNA4) — zero proprietary DLLs bundled.
- **Asynchronous & Linear Modes (`LARP_DLSS5NR_ASYNC`):**
  - **Async Mode (default `1`):** Uses `dlss5nr_process` + `dlss5nr_present` on the graphics queue with real depth & motion vectors from FSR / XeSS / DLSS (`dlssfg::peek_for_nr`), keeping gameplay frame rates responsive on slower RDNA2 cards (default `max_age = 180` to avoid pulsing between evaluations).
  - **Linear Mode (`0`):** Uses `dlss5nr_process_queue` for synchronous per-frame evaluation without async trailing.
- **Automatic `amdhip64_7.dll` Discovery & NVAPI Arch Fix:** Probes loaded modules, `<runtime_dir>`, `<runtime_dir>\zluda`, `HIP_PATH`, `System32`/`PATH`, and `C:\Program Files\AMD\ROCm\7.*\bin` (pre-loading sibling `rocm_kpack.dll` / `amd_comgr*.dll` and prepending `PATH` in the launcher), automatically sets `DLSS5NR_ARCH_NEURAL=0x1B0` / `ZLUDA_NVAPI_GPU_ARCH_NEURAL=0x1B0` so `nvapi_fg.cpp` reports Blackwell to `nvngx_dlssnr.dll` `310.9.16` (avoiding `0xBAD00001`), and reports an exact actionable error if AMD HIP 7.x is missing or if `nvapi64.dll`/`nvngx.dll`/`nvcuda.dll` conflicts with another bridge.
- **Compile-Time ABI Verification:** Verified `#[repr(C)]` struct sizes and field offsets (`56`, `92`, `136`, `296` bytes; `exposure` at offset `112`) matching `dlss5nr.h` `v1.4.1` on `x86_64-pc-windows-msvc`.

### 2. Honest Status Labeling & Launcher Fixes (`v1.4.1`)
- **Transparent Fallback Reporting:** When neither signed NVIDIA NGX/openNR nor AMD `dlss5nr_runtime.dll` + HIP 7.x is present, `F3` displays **`NR FILTER · Fallback <pct>%`** (dim tone) and `F5`/`F10` displays **`Shader fallback (not DLSS 5)`** along with the exact missing prerequisite (never mislabeling the lightweight bilateral filter as real NVIDIA DLSS 5).
- **Fixed `settings.ini` `[picture]` Section Routing:** Added `neural_rendering_style`, `neural_rendering_intensity`, `neural_rendering_structure`, `neural_rendering_tone`, and `neural_rendering_skin` to `$picKeys` in the launcher so saved DLSS 5 style/strength values are written under `[picture]` instead of `[untested]`.
- **Live AMD Runtime Readiness Badge & Async/Linear Selector:** Shows whether `dlss5nr`, its payload, and `amdhip64_7.dll` are ready, and adds an **AMD dlss5nr Mode** (`Async` / `Linear`) selector plus updated VRAM estimate (`0.85 GB` when active with real runtime).
- **Updated Mods Catalog (`76` entries):** Added manual-download links (opening official GitHub release pages only; no auto-fetching of proprietary bundles) for **`RedDukeDev/dlss5-nr-amd-custom` (`1.4.1`)** and **`danielblnc/DLSS-NR-on-AMD` / NeuralHub (`v0.9.0`)**.

---

## Optional: Setting Up Real DLSS 5 on AMD (RDNA2 / RDNA3 / RDNA4)

1. Install **AMD HIP SDK 7.x** for Windows (providing `amdhip64_7.dll`) from [AMD HIP SDK](https://www.amd.com/en/developer/resources/rocm-hub/hip-sdk.html) (on **RDNA2 / RX 6700 XT `gfx1031`**, which standard `rocm-rel-7.2.x` does not officially support, place the 5 runtime DLLs — `amdhip64_7.dll`, `amd_comgr*.dll`, `hiprtc*.dll`, `hiprtc-builtins*.dll`, `rocm_kpack.dll` — from AMD's official TheRock `gfx103X-dgpu` `rocm_sdk_core` Windows wheel inside `mods\tools\dlss5nr\zluda\`).
2. Download **`RedDukeDev/dlss5-nr-amd-custom` (`1.4.1`)** from its official [GitHub Releases](https://github.com/RedDukeDev/dlss5-nr-amd-custom/releases/tag/1.4.1) and copy its `OptiScaler\dlss5nr\` folder to **`mods\tools\dlss5nr\`** inside your ViceCore folder (containing `dlss5nr_runtime.dll`, `nvngx_dlssnr.dll`, `zluda\`, `kernels\`, and `cache\ComputeCache\`).
3. Leave **OptiScaler Bridge** set to **Off** when using the native `dlss5nr` backend (avoids `nvapi64.dll` / `nvngx.dll` collision).
4. Enable **DLSS 5 Neural Rendering** in ViceCore (recommended: **50%–75%** scale and **Async** mode on RX 6000 / RDNA2) and press **`F5`** in-game to tune live.

*(Alternative: **`danielblnc/DLSS-NR-on-AMD` / NeuralHub `v0.9.0`** is also supported when `dlssnr_on_amd.dll` is placed in `mods\tools\dlss-nr-on-amd\` and `dlss5nr_runtime.dll` is absent; on RX 6700 XT, add `[Compute]` / `Backend=HIP` to `%LOCALAPPDATA%\Danielblnc\NeuralHub\settings.ini`.)*

---

## Carried-Forward Highlights (`v1.4.0` & `v1.3.x`)
- **RDNA2 → DXIL Shader & RT Correctness:** Wave32 `v_mbcnt` masking (`larp#2257`), `LARP_JOIN_EDGES`, `LARP_SKIPPED_SCALARS`, signed-overflow SCC (`larp#1837`), bitwise `abs`/`neg` + `v_cvt_rpi_i32_f32` + `image_get_lod` (`larp#2095`), fog tile-list bounds guard (`larp#2998`/`#6302`), per-site `site_webs` (`larp#5459`), lane-pairs ballot/WaveReadLaneAt (`larp#5604`), bit-level `tmin`/`tmax` + 7 RT shader clamps (`larp#4550`/`#4871`).
- **GPU Runtime Fixes:** DLSS 4096 px cap & auto Preset `K`/`M`, sampler sanitization, `slotfree` deferred recycling, D3D12 command-recording guards, Wine/Proton NVIDIA RT `ALLOW_UPDATE` safety, parallel burst buffer-view remake, 60% VRAM preload ceiling.
- **Crisp TrueType Overlay & Bilingual Sidebar Launcher (`1220x780`):** Full pipeline pre-compile (`LARP_PIPELINE_HOLD=all`), unified `F10` Hub, `F12` Live Mods Manager, `F5` DLSS 5 panel, `F3` perf overlay, `F6` benchmark, `76`-mod catalog, pure Arabic/English.

---

## Key Runtime Environment Variables (New in `v1.4.1`)

| Variable | Default | Purpose |
|---|---|---|
| `LARP_DLSS5NR_DLL` | auto-discovered | Explicit path to `dlss5nr_runtime.dll` (or its directory) |
| `LARP_DLSS5NR_ASYNC` | `1` | `1` = Async mode (`dlss5nr_process` + `present`); `0` = Linear (`process_queue`) |
| `LARP_DLSS5NR_PRESET` | `0` | Model preset passed to `nvngx_dlssnr.dll` (`0` = library default; `2` = smaller in 310.9.16) |
| `LARP_DLSS5NR_MAX_AGE` | `180` | Frames before an async result fades out (prevents pulsing on slower RDNA2 GPUs) |

---

## Building & Testing from Source

```powershell
cargo test --workspace
```

```powershell
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
$env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
$env:RUSTFLAGS = '-C target-cpu=x86-64-v3 -C link-arg=/DEBUG:NONE -C link-arg=/BREPRO -C link-arg=/PDBALTPATH:none'
cargo build --release --bin larp
```

---

## In-Game Hotkeys
- **`F10`** — Unified Settings Hub (`Display` · `Graphics` · `Mods` · `Tools`)
- **`F12`** — Live Mods Manager · **`F5`** — DLSS 5 Neural Rendering Panel
- **`F3`** — Performance Overlay · **`F6`** — 30s In-Game Benchmark · **`F11`** — Native Mouse Toggle

---

## License & Attribution

Licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [`LICENSE`](LICENSE) and [`THIRD-PARTY.md`](THIRD-PARTY.md).

Built on the upstream open-source `larpcity/larp` and `larp-amd` compatibility architecture, incorporating compatible GPL-3.0-or-later fixes credited to `VODKA`, `vodka-rdna`, `VictoryX-dev/Revive`, `iamsandakelum/ravana`, `MiniXS`, and community contributors. Native AMD DLSS 5 FFI bindings target the MIT-licensed `dlss5nr.h` C interface from [`RedDukeDev/dlss5-nr-amd-custom`](https://github.com/RedDukeDev/dlss5-nr-amd-custom) (user-supplied runtime; zero binaries redistributed).

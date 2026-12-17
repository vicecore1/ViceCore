# ViceCore — Windows x64 Xbox Series (Scarlett) GDK & D3D12 Runtime (`v1.4.0`)

**ViceCore** is an open-source (`GPL-3.0-or-later`) Windows x64 **Xbox Series X|S (Scarlett / Gen9)** GDK compatibility layer, **RDNA2 shader recompiler**, and bilingual desktop launcher written in Rust. It translates console **PE32+** executables, **`d3d12_xs`** graphics command lists, **`xgameruntime` / `KernelX` / `XMem`** calls, **`DirectStorage` / `BCPack`** streams, and **`XMA2` / Opus** audio natively onto **Windows 10/11 DirectX 12** with Hardware DXR 1.1.

> **Legal & Privacy Notice:** This repository and its releases contain **zero copyrighted game files, assets, keys, or proprietary title binaries**. You must supply your own legally dumped console folder containing `MicrosoftGame.Config`. The runtime and launcher perform **zero startup telemetry** and **zero sibling-folder auto-scanning**.

---

## Quick Start (Packaged Release)

1. Download **`ViceCore-v1.4.0.zip`** and **`ViceCore-v1.4.0-SHA256SUMS.txt`** from [GitHub Releases](https://github.com/vicecore1/ViceCore/releases/latest).
2. Extract the archive to an SSD (keep the full folder structure intact).
3. Double-click **`ViceCore.cmd`** at the root of the extracted folder.
4. Click **Select Folder...** and choose your title folder containing `MicrosoftGame.Config`.
5. Pick a preset (`Balanced`, `Performance`, `Ultra Smooth 2x`, or `Custom`) — check the live **Approx. VRAM fit** bar — and click **PLAY GAME**.

> **Upgrading from `v1.3.x`:** Because `v1.4.0` updates the RDNA2 → DXIL shader recompiler and 7 compiled ray-tracing replacement shaders, your local shader cache automatically refreshes **once** on first launch. With default **Full** pipeline pre-compile (`LARP_PIPELINE_HOLD=all`), compilation finishes cleanly at the menu so gameplay starts with `0 queued` pipelines.

---

## What's New in `v1.4.0`

### 1. RDNA2 → DXIL Shader & Ray-Tracing Correctness (`larp-shader`, `shaders/replace`)
- **Wave32 `v_mbcnt` Lane Masking on 64-Lane Waves (`larp#2257`):** Masks wave32 pixel/vertex all-lane `v_mbcnt_lo_u32_b32` indices to `0..31` and folds `v_mbcnt_hi_u32_b32` to `0` on 64-lane AMD host waves, fixing banding artifacts in lane-dithered glass and lighting passes.
- **Empty Edge-Block Elimination (`LARP_JOIN_EDGES`, `larp ca64b8f7`):** Strips empty forward-edge blocks ahead of loop joins before latch unification (enabled by default on native Windows, off under Wine/vkd3d-proton), lowering VGPR spikes on AMD D3D12 without moving instructions.
- **Skipped-Region Scalar Wave Broadcast (`LARP_SKIPPED_SCALARS`, `emit/origins.rs`):** Adds `Origins` equivalence tracking and wave-wide `WaveActiveOp(UMax)` + `WaveReadLaneAt` broadcast for SGPR scalars written inside compute regions skipped by per-lane `s_cbranch_execz` (enabled by default; override with `0`).
- **Exact Signed-Overflow SCC (`larp#1837`):** Emits true signed-overflow `SCC` flags for `s_add_i32`, `s_sub_i32`, and sign-extended `s_addk_i32`.
- **Bitwise `abs`/`neg`, Exact `v_cvt_rpi_i32_f32`, & `image_get_lod` (`larp#2095`):** Uses bitwise sign-bit masks (`modified_src_bits`) on `v_mov_b32` and `v_cndmask_b32` (preserving denormals and NaN payloads), exact `floor + frac >= 0.5` rounding for `v_cvt_rpi_i32_f32`, and spatial-only coordinate reads for `image_get_lod`.
- **Fog Tile-List Bounds Guard (`larp#2998` / `#6302`):** Adds `emit/by_hash/fog_tile_bounds.rs` so `CS_GenerateRayCoords` (`022eb4531da1421b`) never reserves compacted list slots for out-of-bounds padding tiles on non-even dispatches.
- **Per-Site Parked-Scalar Unspill Webs (`larp#5459`):** Groups neighboring parked-scalar VGPR lanes into disjoint pair webs (`site_webs`) when other sites reuse one of those lanes for unrelated scalars.
- **Lane-Pairs Ballot & `WaveReadLaneAt` Fixes (`larp#5604`):** Rewrites Wave64 ballot dword-1 extracts inside conditional regions and selects halves using `(lane & 32) == 0` for `WaveReadLaneAt`.
- **Bit-Level `tmin` / `tmax` Ray Validation (`larp#4550` & `#4871`):** Uses bit-level endpoint comparison in `emit/rayquery.rs` (immune to FTZ subnormal flush) and clamps negative / `-0.0` `tmin` to `+0.0` while preserving `NaN` across 7 replacement RT compute shaders (recompiled and validated with `dxc.exe`).

### 2. GPU, Ray Tracing, Sampler, Descriptor & D3D12 Runtime Fixes (`larp-gpu`)
- **DLSS 4096 px Cap & Auto Preset `K` / `M` (`larp#6127`, `#6611`):** Enforces the 4096 px (`MAX_TILES = 256`) tiled-lighting render cap, selects DLSS Preset `K` automatically on RTX 20/30 (`0x1E00..=0x25FF`) vs `M` on Ada/Blackwell, and strictly validates `LARP_DLSS_PRESET`.
- **Sampler Sanitization & Aniso/Point-Mip Capability (`larp#6531`):** Queries `D3D12_OPTIONS19::AnisoFilterWithPointMipSupported` and sanitizes `NaN`/infinite/out-of-range LOD, mip bias, address modes, comparison functions, and border colors.
- **Deferred Buffer-View Slot Recycling (`larp#6652`):** Holds freed buffer-view host slots and strides in `slotfree` until in-flight command lists retire, preventing use-after-free descriptor glitches.
- **D3D12 Command-Recording Guards (`larp#6533`):** Guards `copy_resource` self-copies, overlapping/degenerate `copy_texture_region` boxes, zero-flag `clear_dsv`, `resolve_queries` 8-byte alignment & checked overflow, and `execute_indirect` stride/alignment/bounds.
- **Wine/Proton NVIDIA RT `ALLOW_UPDATE` Safety (`larp#6204`):** Keeps whole BLAS builds and emits post-copy UAV barriers under NVIDIA Wine/Proton.

### 3. Carried-Forward Features (`v1.3.x`)
- **Crisp TrueType Overlay & Full Pipeline Pre-Compile:** Zero descender clipping, exact flush-right HUD alignment, `0.1 MB/frame` copy readout, `DLSS 5` status row, and default `LARP_PIPELINE_HOLD=all` (`0 queued` in-game).
- **Cross-Vendor DLSS 5 Neural Rendering (`F5`):** Runs via signed NVIDIA NGX / `openNR` on RTX GPUs or via the built-in D3D12 Compute pass on AMD Radeon and Intel Arc, tuned live with **`F5`**.
- **Parallel Burst Buffer-View Remake, 60% VRAM Preload Ceiling, & Expanded Descriptor Log (`32,768`).**
- **Bilingual Sidebar Launcher (`1220x780`):** Full `16:9` artwork showcase, Live Facts strip, Approx. VRAM fit bar + Trim/Undo, 9 categorized Settings sections, 74-mod catalog, pure Arabic/English.

---

## Subsystem Status & Architecture

| Subsystem | Workspace Crate(s) | Status | Technical Notes |
|---|---|---|---|
| **PE32+ Loader & Import Hardening** | `crates/larp-pe`, `crates/larp-loader` | ✅ Implemented | Maps Xbox Series PE32+ images, TLS/relocations, IAT hooks; blocks path traversal, external symlinks, and NTFS ADS |
| **GDK / KernelX / XMem HLE** | `crates/larp-hle` | ✅ Implemented | `xgameruntime`, `KernelX`, `XMem`, early low-4 GiB VA cushion, Windows 11 EcoQoS opt-out (`LARP_DISABLE_ECOQOS`), full-res PNG screenshots |
| **D3D12_XS → Host D3D12 Runtime** | `crates/larp-gpu` | ✅ Implemented | Parallel burst buffer-view remake (`heappass.rs`), 64-stripe locks, `slotfree` deferred recycling, D3D12 command guards, sampler sanitization, 60% VRAM preload cap |
| **RDNA2 → DXIL Shader Recompiler** | `crates/larp-shader`, `crates/larp-pipeline` | ✅ Implemented | Wave32 `v_mbcnt` fix, `LARP_JOIN_EDGES`, `LARP_SKIPPED_SCALARS`, signed-overflow SCC, fog tile bounds, bit-level `tmin` validation, warm manifest (`VCMANF01`) |
| **DirectStorage & BCPack Formats** | `crates/larp-formats`, `crates/larp-hle` | ✅ Implemented | `DirectStorage` queue priority, RAM/CPU-aware worker capping, `BCPack` decompression, SplitMix64 sharded texture workers |
| **XMA2 & Opus Audio Pipeline** | `crates/larp-formats`, `crates/larp-hle` | ✅ Implemented | Multi-threaded `XMA2` & Opus decoding with 1 ms timer preservation and configurable DSP reverb |
| **Upscalers & Frame Generation** | `crates/larp-gpu`, `apps/larp` | ✅ Implemented | AMD FSR 3.1 / FSR 4 + async Present-Queue FSR FG, NVIDIA DLSS SR (auto Preset `K`/`M`) / DLSS 5 NR (`F5`) / DLSS FG & MFG, Intel XeSS 2 + XeSS FG |
| **In-Game Hub, Mods & Localization** | `crates/larp-hle`, `crates/larp-gpu` | ✅ Implemented | Unified `F10` Hub, `F12` Live Mods Manager (`.dll`/`.asi`/`.luau`), `F6` 30s benchmark, `F3` perf overlay, `F5` DLSS 5 panel, Arabic RTL hook |
| **Sidebar Desktop Launcher** | `ViceCore.cmd`, `launcher/vicecore.ps1` | ✅ Implemented | Clean sidebar shell with Live Facts strip, Approx. VRAM fit bar, 5 Settings sub-tabs, 74-mod catalog, pure Arabic/English |

---

## Key Runtime & Translator Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `LARP_PIPELINE_HOLD` | `all` | Pre-compiles queued pipelines at the menu so gameplay runs with `0 queued` |
| `LARP_JOIN_EDGES` | `1` (Win) / `0` (Wine) | Strips empty forward-edge blocks before latch unification to cut AMD VGPR spikes |
| `LARP_SKIPPED_SCALARS` | `1` | Broadcasts SGPR scalars written inside per-lane skipped compute regions wave-wide |
| `LARP_DLSS_PRESET` | auto (`K` / `M`) | Overrides DLSS SR preset (auto `K` on RTX 20/30, `M` on Ada/Blackwell) |
| `LARP_HEAP_PASS_HELPERS` | `1` (auto 2–6 threads) | Parallelizes 64+ heap buffer-view bursts across helper threads |
| `LARP_DISABLE_ECOQOS` | `1` | Opts out of Windows 11 CPU power throttling while preserving 1 ms audio timer |
| `LARP_WARM_MANIFEST` | `1` | Enables fast warm pipeline manifest (`VCMANF01`) |
| `LARP_REBAR_LOCKFREE` | `1` | Lock-free ReBAR direct WC uploads without global mutex stalls |
| `LARP_ECORE_OFFLOAD` | `1` | Routes background workers to hybrid E-cores while keeping render on P-cores |
| `LARP_KEEP_SRV_LAYOUT` | `0` (opt-in) | Preserves `LAYOUT_SHADER_RESOURCE` for RDNA DCC/HTILE compression |
| `LARP_GUARD_MESH_INDIRECT` | `0` (opt-in) | Clamps unfilled indirect mesh dispatch records on high-end RDNA3 |

---

## Building & Testing from Source

### Requirements
- Windows 10 (22H2+) or Windows 11 (x64, `x86-64-v3` AVX2 CPU)
- Rust stable toolchain (`x86_64-pc-windows-msvc`), Visual Studio Build Tools, and Windows SDK (`dxc.exe`)
- DirectX 12 GPU with **Hardware DXR 1.1** (AMD RX 6000/7000/9000, NVIDIA RTX 2000–5000, Intel Arc A/B)

### Unit & Integration Tests (`678 passing, 0 failed`)
```powershell
cargo test --workspace
```
Verified test suite status: **`678 passed, 0 failed, 37 ignored`** across 22 workspace test targets, plus DXC validation of all replacement shaders in `shaders/replace/`.

### Reproducible Release Build (`Fat-LTO`, `x86-64-v3`)
```powershell
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
$env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
$env:RUSTFLAGS = '-C target-cpu=x86-64-v3 -C link-arg=/DEBUG:NONE -C link-arg=/BREPRO -C link-arg=/PDBALTPATH:none'
cargo build --release --bin larp
```
Place `target\release\larp.exe` at `bin\vicecore.exe` and `target\shader-replace\` at `bin\shader-replace\` alongside the redistributable runtime DLLs (`D3D12Core.dll`, `SDL3.dll`, `ViceHook.dll`, AMD FidelityFX / NVIDIA DLSS / Intel XeSS SDKs), then launch via **`ViceCore.cmd`**.

---

## In-Game Hotkeys
- **`F10`** — Unified Settings Hub (`Display` · `Graphics` · `Mods` · `Tools`)
- **`F12`** — Live Mods Manager · **`F5`** — DLSS 5 Neural Rendering Panel
- **`F3`** — Performance Overlay · **`F6`** — 30s In-Game Benchmark · **`F11`** — Native Mouse Toggle

---

## License & Attribution

Licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [`LICENSE`](LICENSE) and [`THIRD-PARTY.md`](THIRD-PARTY.md).

Built on the upstream open-source `larpcity/larp` and `larp-amd` compatibility architecture, incorporating compatible GPL-3.0-or-later fixes credited to `VODKA`, `vodka-rdna`, `VictoryX-dev/Revive`, `iamsandakelum/ravana`, `MiniXS`, and community contributors.

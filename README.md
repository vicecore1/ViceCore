# ViceCore — Windows x64 Xbox Series (Scarlett) GDK & D3D12 Runtime (`v1.5.0`)

**ViceCore** is an open-source (`GPL-3.0-or-later`) Windows x64 **Xbox Series X|S (Scarlett / Gen9)** GDK compatibility layer, **RDNA2 shader recompiler**, and bilingual desktop launcher written in Rust. Built on the verified `VODKA v0.7.6` + `vodka-rdna` + `larp-amd` runtime architecture, it translates console **PE32+** executables, **`d3d12_xs`** graphics command lists, **`xgameruntime` / `KernelX` / `XMem`** calls, **`DirectStorage` / `BCPack`** streams, and **`XMA2` / Opus** audio natively onto **Windows 10/11 DirectX 12** with Hardware DXR 1.1.

> **Legal & Privacy Notice:** This repository and its releases contain **zero copyrighted game files, assets, keys, or proprietary title binaries**. You must supply your own legally dumped console folder containing `MicrosoftGame.Config`. The runtime and launcher perform **zero startup telemetry** and **zero sibling-folder auto-scanning**.

---

## Quick Start (Packaged Release)

1. Download **`ViceCore-v1.5.0.zip`** and **`ViceCore-v1.5.0-SHA256SUMS.txt`** from [GitHub Releases](https://github.com/vicecore1/ViceCore/releases/latest).
2. Extract the archive to an SSD (keep the full folder structure intact).
3. Double-click **`ViceCore.cmd`** at the root of the extracted folder.
4. Click **Select Folder...** and choose your title folder containing `MicrosoftGame.Config`.
5. Pick a preset (**`Smooth & Sharp`** recommended, **`Performance`**, **`High Quality`**, or **`Custom`**) — check the live **Approx. VRAM fit** bar — and click **PLAY GAME**.

> **Upgrading from `v1.3.3` or `v1.4.2`:** `larp-shader`, `shader_cache.rs`, and all `174` `bin\shader-replace\` binaries match `v1.3.3` byte-for-byte — existing shader caches are reused immediately with **zero rebuild**.

---

## What's New in `v1.5.0`

### 1. Unified Tech Coordinator (`crates/larp-core/src/coordinator.rs`)
A deterministic, 6-layer cross-subsystem compatibility solver backed by a single lock-free `AtomicU32` hot-path mask (zero mutex overhead on the render path, zero `set_var` after worker threads spawn, controllable via `LARP_TECH_GUARD=1|audit|0`):
- **L0 — Pre-D3D12 Bridges & Mods:** Enforces `LARP_NO_MODS=1` across all bridges, blocks NVIDIA-only bridges on AMD/Intel, enforces strict mutual exclusion (`OptiScaler > dlssg_for_sm86 > MFG`), skips `MFG` when XeSS FG is selected, blocks legacy/conflicting DLLs (`VC-005`), and delegates sibling `.asi` plugins when `vicehook.dll` is present (`VC-006`).
- **L1 — Locale & Input:** Locks `XPackageGetUserLocale` to `en-US` whenever the Arabic pack is active (`VC-010`) and disables keyboard/mouse hooks when `LARP_CONTROLS=pad` (`VC-011`).
- **L2 — Upscaler & TAA:** Vendor/SDK-aware fallback and automatic FSR 4 → 3.1 downgrade on non-AMD, RDNA 1, `< 10 GiB` VRAM, or provider refusal (`VC-020`–`VC-024`).
- **L3 — Frame Generation & Swap-Chain Ownership:** Disables FG when upscaler is title-own (`VC-030`), clamps FSR FG to `2x` (`VC-032`), reconciles `LARP_ONE_QUEUE=1` (`VC-034`), prevents `OptiScaler` + `FSR FG proxy` double-wrapping (`VC-035`), and enforces strictly **one** DXGI swap-chain owner (`XeSS FG > FSR FG Proxy > Present Queue > Direct`, `VC-033` / `VC-036`).
- **L4 — Low-Latency Pacers:** Keeps NVIDIA Reflex off on non-NVIDIA GPUs (`VC-040`, no `nvapi64.dll` probing), AMD Anti-Lag 2 off on non-AMD GPUs (`VC-041`), pauses Anti-Lag 2 whenever any FG or FSR FG proxy is active (`VC-042`), and pauses Reflex while XeSS FG's XeLL owns pacing (`VC-043`).
- **L5 — Memory, VRAM, Display & Safety:** Auto-enables **Memory Saver** (`5s / 3s / 2s` idle shadow RAM trim vs `10s / 5s / 2s`) on `<= 24 GiB` RAM hosts (`LARP_MEMORY_SAVER`, `VC-055`), gates AMD-only `LARP_KEEP_SRV_LAYOUT` and `LARP_GUARD_MESH_INDIRECT` by vendor (`VC-053`), disables `LARP_REBAR_LOCKFREE` when GPU upload heaps are disabled/unsupported (`VC-058`), warns on `Series X` with `<= 16 GiB` RAM / `<= 10 GiB` VRAM (`VC-056`), and checks Windows commit headroom (`VC-057`).
- **L6 — CPU Budgets & Env Hygiene:** Bounds `LARP_SUBRENDER_WORKERS` and `LARP_PIPELINE_BACKGROUND_THREADS` to logical/E-core topology (`VC-060`–`VC-061`) and reports deprecated `LARP_*` variables (`VC-062`).
- **Structured Fault Diagnostics:** `host::fail` classifies GPU/commit failures into `VC-ERR-101` (commit/pagefile 1455), `VC-ERR-201` (OOM `0x8007000E`), `VC-ERR-202` (TDR/device removed), and `VC-ERR-203` (`0x887A0020`), and writes a path-redacted JSON report when `LARP_TECH_REPORT` is set.

### 2. CLI Pre-Flight Check, `F10` Hub & Launcher Integration
- **`vicecore.exe doctor [--json] [--console series-s|series-x]`:** Fast, read-only DXGI + host RAM/CPU + SDK + mod compatibility check (respects `--lang ar`).
- **`F10 → Tools → Tech Coordinator`:** Shows live compatibility counts and cycles conflict/adjustment notes on `Enter`, plus immediate feedback when live settings trigger a conflict.
- **Launcher System Tab:** Added the **Tech Check** button (runs `doctor` against the currently selected UI settings), a **Tech Coordinator Ready** status badge, and automatic `logs\tech-report.json` output.

### 3. Internal Audit Fixes
- **Warm pipeline manifest fix (`crates/larp-gpu/src/pipeline/manifest.rs`):** Added `LARP_NO_TEARING`, `LARP_MEMORY_SAVER`, `LARP_TECH_*`, and missing runtime-only variables to `RUNTIME_ONLY` so toggling them never invalidates a warm pipeline manifest (while keeping all shader-description switches hashed).
- **Pre-D3D12 & live mod safety (`apps/larp/src/mods.rs`, `crates/larp-hle/src/mods_runtime.rs`):** Enforced coordinator bridge gates, legacy neural-rendering / CUDA-HIP shim blocking, and `vicehook.dll` sibling `.asi` delegation.
- **Overlay header:** Updated the `F10` hub header to `VICECORE · HUB`.

---

## Core Features
- **Upscaling & Frame Generation:** AMD FSR 4.1 / 3.1 + async Present-Queue FSR 3.1 FG, NVIDIA DLSS SR + FG/MFG, Intel XeSS 2 + XeLL + XeSS FG, and optional `OptiScaler` bridge.
- **Crisp TrueType Overlay & Pre-Compile Hold:** Full pipeline pre-compile (`LARP_PIPELINE_HOLD=all`, or `Fast` mode for background compilation), unified `F10` Hub, `F12` Live Mods Manager, `F3` performance overlay, `F6` 30-second benchmark.
- **Built-in Arabic Localization Pack:** Non-destructive runtime hook with 4 bundled Arabic font atlases and pure Arabic/English launcher UI.
- **Community Mods Manager (`74` entries):** 1-click install for `.dll` / `.asi` / `.luau` mods and standalone tools from official GitHub releases.

---

## Building & Testing from Source

```powershell
cargo test -p larp-core -p larp-gpu -p larp-hle -p larp-game -p larp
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

Built on the upstream open-source `larp` and `larp-amd` compatibility architecture, sharing the `VODKA v0.7.6` and `vodka-rdna` core with compatible GPL-3.0-or-later fixes and ideas credited to `skuza-oss/vodka`, `VGLALALA/vodka-rdna`, `Praisser/DarlingLucia`, `ka1qux/clancy-larp`, `VictoryX-dev/Revive`, `MiniXS`, and community contributors.

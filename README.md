# ViceCore — PC Runtime & Launcher (`v1.2.0`)

An open-source (`GPL-3.0-or-later`) Windows x64 DirectX 12 (`d3d12_xs` → `d3d12`, `xgameruntime` HLE) GDK compatibility layer and interactive launcher for running your own legally dumped **GTA VI** Xbox Series X|S console files on Windows 10/11 PCs with Hardware DXR 1.1.

> **Legal Notice:** This repository and its releases contain **zero copyrighted game files, assets, keys, or binaries**. You must supply your own Xbox Series dump containing `MicrosoftGame.Config`.

---

## Downloads (Ready-to-Run Release)

Download **`ViceCore-v1.2.0.zip`** and **`ViceCore-v1.2.0-SHA256SUMS.txt`** from [GitHub Releases](https://github.com/vicecore1/ViceCore/releases/latest).

1. Extract `ViceCore-v1.2.0.zip` to an SSD.
2. Run **`ViceCore.cmd`**.
3. Click **Select Game Folder...** and pick your GTA VI folder (`MicrosoftGame.Config`).
4. Choose a preset (`Balanced`, `Ultra Smooth 2x`, or `Custom`) and click **PLAY GAME**.

---

## Technical & Performance Highlights (`v1.2.0`)

### GPU, Shader & Memory Runtime (`crates/larp-gpu`, `crates/larp-shader`, `crates/larp-hle`)
- **All Major Upscalers & Frame Generation Built-In:**
  - **AMD FSR 3.1 / FSR 4 (AI)** + Async FSR Frame Generation via dedicated `Present Queue` (`LARP_PRESENT_QUEUE=1`, `LARP_FSR_FG_ASYNC=1`), with aliased-resource barrier ordering prior to `COMPUTE_READ`.
  - **NVIDIA DLSS Super Resolution**, **DLSS 5 Neural Rendering** (`crates/larp-gpu/src/dlss/nr.rs`), and **DLSS Frame Generation / Multi-Frame Generation (`2x`/`3x`/`4x`)** + NVIDIA Reflex.
  - **Intel XeSS 2** (including Ultra Quality Plus, reactive mask forwarding, and post-upscale sharpening) + **XeSS Frame Generation (`2x`)**.
  - **Optional Pre-D3D12 Bridges (`apps/larp/src/mods.rs`):** opt-in support for `dlssg_for_sm86` (RTX 20/30) and `OptiScaler`, with vendor & hook collision guards.
- **RDNA & Multi-GPU Stability / Performance Fixes:**
  - **Early Low-4 GiB VA Cushion (`reserve_low4g_cushion`):** reserved before pre-D3D12 mod/bridge DLLs and drivers load (`512 -> 64 MiB` fallback), preventing Frame 0 `ADDRESS_32BIT` pool fragmentation crashes on warm starts.
  - **Scoped Enhanced Buffer Barriers & Off-Lock Slab Drop:** eliminates `SYNC_ALL` stalls around `HostList::card_constants_at` card copies and drops replaced `ownedslab` `ID3D12Heap`s outside the slab lock.
  - **Opt-In DCC/HTILE Preservation (`LARP_KEEP_SRV_LAYOUT=1`):** preserves `LAYOUT_SHADER_RESOURCE` compression on AMD RDNA with explicit in-list copy bracketing.
  - **VRAM Spillover & Standing-Slot Protection:** DXGI non-local shared-RAM spillover guard (`spilling_to_shared`), live standing-slot VRAM sweep (`LARP_SWEEP_STALE_KEPT`), Alias Pool `HIGH` residency (`LARP_RESIDENCY_ALIAS_POOL=1`), and water/shoreline alias-overlap limit (`LARP_ALIAS_OVERLAP_LIMIT=1`).
  - **Non-Invalidating Warm Pipeline Manifest (`VCMANF01`):** isolates 109+ pure runtime/UI/presentation/mod/Arabic env variables into `RUNTIME_ONLY` so toggling launcher options never busts `warm-manifest-v1.bin`.
  - **DXIL & Shader Optimizations:** native DXIL `Ubfe`/`Ibfe`, wave-uniform & packed-pair folds, RDNA 2 (`0x73df`, `0x73bf`, etc.) Wave64/first-lane workarounds, RX 7600M XT (`0x73f0`) RDNA 3 classification, and safe AMD Fast-FP.
  - **CPU & Audio Scaling:** hybrid P/E-core affinity offloading (`LARP_ECORE_OFFLOAD=1`), lock-free ReBAR uploads (`LARP_REBAR_LOCKFREE=1`), empty command-list skipping, 8C/16T Opus worker scaling, and `LARP_DSTORAGE_PRIORITY`.
- **Security Hardening:** blocks PE title DLL import path traversal (`../`, symlinks outside the title directory, NTFS Alternate Data Streams), redacts user paths from logs (`C:\Users\<user>`), and performs zero network telemetry on startup.

### Unified In-Game Overlays & Launcher (`crates/larp-hle`, `launcher/`)
- **Unified 1-Button In-Game Hub (`F10`) & Live Mods Manager (`F12`):** single 4-tab overlay (`Display` · `Graphics` · `Mods` · `Tools`) that auto-hides restart-only, env-locked, and wrong-GPU-vendor options, with live `.dll`/`.asi`/`.luau` hot-load and enable/disable.
- **In-Game Benchmark (`F6`) & Performance Overlay (`F3`):** 30-second FPS / median / 1% low / 0.1% low / P95 / P99 / peak RAM & VRAM scorecard.
- **Native In-Game Arabic Localization Hook (`crates/larp-hle/src/modules/arabic.rs`):** runtime string & RTL shaping hook supporting 569K strings and 4 selectable font atlases with zero game file modification.
- **Fast Bilingual WPF Launcher (`launcher/vicecore.ps1`):** opens in ~1.1s, instant Settings tab (~25–60 ms via async cache sizing), strict single-language purity (Arabic / English + 6 UI languages), zero sibling-folder auto-scan privacy, and a 75-mod GitHub Releases catalog.

---

## Building from Source

### Requirements
- Windows 10 (22H2+) or Windows 11 (x64, `x86-64-v3` AVX2 CPU)
- Rust stable toolchain (MSVC `x86_64-pc-windows-msvc`) + Visual Studio Build Tools
- DirectX 12 GPU with Hardware DXR 1.1 (AMD RX 6000/7000/9000, NVIDIA RTX 2000–5000, Intel Arc A/B)

### Build & Test
```powershell
# Run the full workspace test suite (644+ tests across 21 crates/targets)
cargo test --workspace

# Build optimized release binary (Fat-LTO, x86-64-v3)
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
$env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
$env:RUSTFLAGS = '-C target-cpu=x86-64-v3'
cargo build --release --bin larp
```
Copy `target\release\larp.exe` to `bin\vicecore.exe` alongside the runtime SDKs (`D3D12Core.dll`, `SDL3.dll`, `ViceHook.dll`, AMD FidelityFX / NVIDIA DLSS / Intel XeSS DLLs) and run `launcher\ViceCore.cmd`.

---

## License & Attribution

Licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — see [`LICENSE`](LICENSE) and [`THIRD-PARTY.md`](THIRD-PARTY.md) for full upstream and SDK attributions (`larpcity/larp` & community contributors, Microsoft DirectX 12 Agility SDK, AMD FidelityFX SDK, NVIDIA DLSS/Streamline, Intel XeSS, SDL3, ViceHook, Tetn5 Arabic Pack).

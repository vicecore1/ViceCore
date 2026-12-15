# ViceCore — PC Runtime & Launcher (`v1.2.0`)

An open-source (`GPL-3.0-or-later`) Windows x64 DirectX 12 (`d3d12_xs` → `d3d12`, `xgameruntime` HLE) compatibility runtime and launcher for running your own legally dumped Xbox Series X|S files on Windows 10/11 PCs with Hardware DXR 1.1.

> **Notice:** Contains **zero copyrighted game files, assets, or keys**. Bring your own files (`MicrosoftGame.Config`).

## Quick Start
1. Download **`ViceCore-v1.2.0.zip`** and **`ViceCore-v1.2.0-SHA256SUMS.txt`** from [Releases](https://github.com/vicecore1/ViceCore/releases/latest).
2. Extract to an SSD and run **`ViceCore.cmd`**.
3. Select your title folder (`MicrosoftGame.Config`), choose a preset, and click **PLAY**.

## Highlights (`v1.2.0`)
- **Upscaling & Frame Generation:** AMD FSR 3.1 / FSR 4 + Async Present-Queue FSR FG, NVIDIA DLSS SR + DLSS 5 Neural Rendering + DLSS FG/MFG (`2x`/`3x`/`4x`), Intel XeSS 2 + XeSS FG (`2x`), and optional pre-D3D12 `dlssg_for_sm86` / `OptiScaler` bridges.
- **GPU & Memory Stability:** Early low-4 GiB VA cushion before mod loads, scoped enhanced buffer barriers, off-lock `ownedslab` drops, opt-in RDNA DCC/HTILE preservation (`LARP_KEEP_SRV_LAYOUT=1`), DXGI shared-RAM spillover protection, live standing-slot VRAM sweep, and non-invalidating warm pipeline manifest (`VCMANF01`).
- **In-Game Tools:** Unified 4-tab `F10` Hub (`Display` · `Graphics` · `Mods` · `Tools`), `F12` Live Mods Manager, `F6` 30s Benchmark, `F3` Performance Overlay, and non-destructive runtime Arabic localization hook.
- **Privacy & Security:** Blocks PE import path traversal / symlinks / NTFS ADS; zero startup telemetry; zero sibling-folder auto-scan.

## Build from Source
```powershell
cargo test --workspace
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
$env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
$env:RUSTFLAGS = '-C target-cpu=x86-64-v3'
cargo build --release --bin larp
```

## License
GNU General Public License v3.0 or later (`GPL-3.0-or-later`) — see [`LICENSE`](LICENSE) and [`THIRD-PARTY.md`](THIRD-PARTY.md).

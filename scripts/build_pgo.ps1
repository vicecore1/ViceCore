# Portable 2-Step LLVM Profile-Guided Optimization (PGO) Builder (x86-64-v3)
# Usage:
#   Step 1: .\scripts\build_pgo.ps1 -Phase Instrument -DeployDir .\dist
#           -> Play for 3 minutes in dense city gameplay, then exit cleanly.
#   Step 2: .\scripts\build_pgo.ps1 -Phase Optimize   -DeployDir .\dist
param(
    [Parameter(Mandatory=$true)]
    [ValidateSet('Instrument','Optimize')]
    [string]$Phase,
    [string]$DeployDir = (Join-Path (Split-Path -Parent $PSScriptRoot) 'dist'),
    [string]$TargetCpu = 'x86-64-v3'
)
$ErrorActionPreference = 'Stop'
$Repo = Split-Path -Parent $PSScriptRoot
$PgoDir = Join-Path $Repo 'target\pgo-data'
New-Item -ItemType Directory -Force -Path $PgoDir | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $DeployDir 'bin') | Out-Null

$remap = "--remap-path-prefix=$Repo=/src"
if ($env:USERPROFILE) { $remap += " --remap-path-prefix=$env:USERPROFILE=/user" }

if ($Phase -eq 'Instrument') {
    Get-ChildItem -LiteralPath $PgoDir -Filter '*.profraw' -ErrorAction SilentlyContinue | Remove-Item -Force
    $env:RUSTFLAGS = "-C target-cpu=$TargetCpu -C profile-generate=$PgoDir $remap"
    Write-Host "[PGO 1/2] Building instrumented release binary ($TargetCpu)..."
    cargo build --manifest-path "$Repo\Cargo.toml" --release -p larp
    if ($LASTEXITCODE -ne 0) { throw "Instrumented build failed ($LASTEXITCODE)" }
    Copy-Item "$Repo\target\release\larp.exe" "$DeployDir\bin\jaxe.exe" -Force
    Write-Host "[PGO 1/2] Deployed instrumented bin\jaxe.exe. Play 3 minutes, exit cleanly, then run -Phase Optimize."
} else {
    $profdata = Get-ChildItem "$env:USERPROFILE\.rustup\toolchains" -Recurse -Filter 'llvm-profdata.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $profdata) {
        Write-Host "[PGO 2/2] Installing rustup llvm-tools component..."
        rustup component add llvm-tools
        $profdata = Get-ChildItem "$env:USERPROFILE\.rustup\toolchains" -Recurse -Filter 'llvm-profdata.exe' -ErrorAction SilentlyContinue | Select-Object -First 1
    }
    if (-not $profdata) { throw "llvm-profdata.exe not found even after rustup component add llvm-tools" }
    $raws = @(Get-ChildItem -LiteralPath $PgoDir -Filter '*.profraw' -ErrorAction SilentlyContinue)
    if ($raws.Count -eq 0) { throw "No .profraw files found in $PgoDir — run -Phase Instrument and play 3 minutes first!" }
    $merged = Join-Path $PgoDir 'merged.profdata'
    & $profdata.FullName merge -o $merged @($raws | ForEach-Object { $_.FullName })
    if ($LASTEXITCODE -ne 0) { throw "llvm-profdata merge failed ($LASTEXITCODE)" }
    $env:RUSTFLAGS = "-C target-cpu=$TargetCpu -C strip=symbols -C debuginfo=0 -C link-arg=/DEBUG:NONE -C profile-use=$merged $remap"
    Write-Host "[PGO 2/2] Building scrubbed PGO-optimized release binary ($TargetCpu)..."
    cargo build --manifest-path "$Repo\Cargo.toml" --release -p larp
    if ($LASTEXITCODE -ne 0) { throw "PGO-optimized build failed ($LASTEXITCODE)" }
    Copy-Item "$Repo\target\release\larp.exe" "$DeployDir\bin\jaxe.exe" -Force
    Write-Host "[PGO 2/2] Deployed scrubbed PGO bin\jaxe.exe!"
}

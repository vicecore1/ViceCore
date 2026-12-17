# ViceCore v1.4.1 - PC Runtime Launcher (Full 16:9 Artwork · Native AMD dlss5nr [F5] · Crisp Overlay · v1.4 Shader & RT Core)
param(
    [switch]$NoGui,
    [switch]$SmokeTest,
    [string]$CaptureOut = '',
    [switch]$CreateDesktopShortcut
)
$ErrorActionPreference = 'Stop'
$script:BootSw = [System.Diagnostics.Stopwatch]::StartNew()

if ([System.Threading.Thread]::CurrentThread.GetApartmentState() -ne 'STA') {
    $argsList = @('-STA', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-WindowStyle', 'Hidden', '-File', $PSCommandPath)
    if ($NoGui) { $argsList += '-NoGui' }
    if ($SmokeTest) { $argsList += '-SmokeTest' }
    if ($CaptureOut) { $argsList += @('-CaptureOut', $CaptureOut) }
    if ($CreateDesktopShortcut) { $argsList += '-CreateDesktopShortcut' }
    $p = Start-Process -FilePath 'powershell.exe' -ArgumentList $argsList -Wait -PassThru -NoNewWindow
    exit $p.ExitCode
}

Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase, Microsoft.VisualBasic

$Root        = $PSScriptRoot
$Bin         = Join-Path $Root 'bin'
$Assets      = Join-Path $Root 'assets'
$ArabicDir   = Join-Path $Root 'arabic'
$ArabicPack  = Join-Path $ArabicDir 'ar_strings_packed.bin'
$ModsDir     = Join-Path $Root 'mods'
$ModsDisDir  = Join-Path $ModsDir 'disabled'
$ModsToolDir = Join-Path $ModsDir 'tools'
$ModsCatPath = Join-Path $Root 'mods-catalog.json'
$Exe         = Join-Path $Bin 'vicecore.exe'
$Ini         = Join-Path $Root 'vicecore.ini'
$IconPath    = Join-Path $Assets 'gta6-icon.ico'
$LogoPath    = Join-Path $Assets 'gtavi-logo.png'
$CacheDir    = Join-Path $Root 'cache'
$DataDir     = Join-Path $Root 'data'
$LogsDir     = Join-Path $Root 'logs'
$Version     = if (Test-Path -LiteralPath "$Root\version.txt") { (Get-Content -LiteralPath "$Root\version.txt" -Raw).Trim() } else { 'v1.4.1' }

$XessUrl          = 'https://github.com/intel/xess/releases/download/v3.0.2/XeSS_SDK_3.0.2.zip'
$XessSha          = '88B8A373F30E33F3558A77A93E634F11B8132FC3047EA1A8EDEEAD32B8471990'
$DlssUrl          = 'https://github.com/NVIDIA/DLSS/raw/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel/nvngx_dlss.dll'
$DlssSha          = 'D00B5B0AB29C3CA101B70C3A5ECB3A01B7EF33766A3383A28A18623083E6123E'
$StreamlineUrl    = 'https://github.com/NVIDIA-RTX/Streamline/releases/download/v2.14.16/streamline-sdk-v2.14.16.zip'
$StreamlineZipSha = '32041E51DB0CAB709A271B72A352281B690C2ABBD669A827809401A5DD23956B'
$DlssgSha         = '8D59D49B36410DD6B62FEF2503A5871D347415BD85D943FA0848563A95DD50C7'
$PortWatchModsUrl = 'https://raw.githubusercontent.com/4lwayz/portwatch-vi/main/data/mods.json'

# 6 Genuine Official Artworks for the Compact Hero Auto-Carousel (Strict Single-Language Titles)
$HeroScenes = @(
    [pscustomobject]@{ File='gtavi-01-jason-lucia-rooftop.jpg'; PillAr='السطح';     PillEn='Rooftop';   TitleAr='جيسون ولوسيا · فوق سطح ليونيدا'; TitleEn='Jason & Lucia · Leonida Rooftop'; AlignY='Top' },
    [pscustomobject]@{ File='gtavi-02-jason-lucia-car.jpg';     PillAr='السيارة';   PillEn='Car';       TitleAr='جيسون ولوسيا · مستعدّان للانطلاق'; TitleEn='Jason & Lucia · Lock & Load';     AlignY='Top' },
    [pscustomobject]@{ File='gtavi-03-jason-lucia-club.jpg';    PillAr='النادي';    PillEn='Club';      TitleAr='لوسيا وجيسون · أضواء فايس سيتي'; TitleEn='Lucia & Jason · Vice City Club';  AlignY='Top' },
    [pscustomobject]@{ File='gtavi-04-lucia-caminos.jpg';       PillAr='لوسيا';     PillEn='Lucia';     TitleAr='لوسيا كامينوس · البطلة';          TitleEn='Lucia Caminos · Character Art';   AlignY='Top' },
    [pscustomobject]@{ File='gtavi-05-jason-duval.jpg';         PillAr='جيسون';     PillEn='Jason';     TitleAr='جيسون دوفال · البطل';             TitleEn='Jason Duval · Character Art';     AlignY='Top' },
    [pscustomobject]@{ File='gtavi-06-vice-city.jpg';           PillAr='فايس سيتي'; PillEn='Vice City'; TitleAr='فايس سيتي · أفق الغروب الساحر';   TitleEn='Vice City · Sunset Skyline';      AlignY='Center' }
)

$script:GameExeName   = ''
$script:TitleId       = ''
$script:BitmapCache   = @{}
$script:CachedCacheMB = $null
$script:TrimUndoState = $null

function Show-Msg([string]$text, [string]$buttons = 'OK', [string]$icon = 'Information', [bool]$isAr = $false) {
    $cap = if ($isAr) { 'مشغّل فايس كور' } else { 'ViceCore · PC Runtime' }
    $mbBtn = [System.Windows.MessageBoxButton]::$buttons
    $mbImg = [System.Windows.MessageBoxImage]::$icon
    [System.Windows.MessageBox]::Show($text, $cap, $mbBtn, $mbImg).ToString()
}

function Protect-UserPath([string]$text) {
    if (-not $text) { return '' }
    $up = $env:USERPROFILE
    if ($up -and $text.IndexOf($up, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
        return [regex]::Replace($text, [regex]::Escape($up), '%USERPROFILE%', [System.Text.RegularExpressions.RegexOptions]::IgnoreCase)
    }
    $text
}

function New-DesktopShortcut([switch]$DirectLaunch, [bool]$isAr = $false) {
    $desk = [Environment]::GetFolderPath('Desktop')
    if (-not $desk -or -not (Test-Path -LiteralPath $desk)) {
        return [pscustomobject]@{ Ok = $false; Path = ''; Msg = 'Desktop folder not found.' }
    }
    $lnkName = if ($DirectLaunch) {
        if ($isAr) { 'فايس كور (دخول مباشر).lnk' } else { 'ViceCore (Direct Play).lnk' }
    } else {
        'ViceCore.lnk'
    }
    $lnkPath = Join-Path $desk $lnkName
    $psExe   = Join-Path $env:WINDIR 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $extra   = if ($DirectLaunch) { ' -NoGui' } else { '' }
    $argsStr = "-STA -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$PSCommandPath`"$extra"
    try {
        $ws = New-Object -ComObject WScript.Shell
        $sc = $ws.CreateShortcut($lnkPath)
        $sc.TargetPath       = $psExe
        $sc.Arguments        = $argsStr
        $sc.WorkingDirectory = $Root
        $sc.WindowStyle      = 7
        $sc.Description      = if ($DirectLaunch) { 'ViceCore Runtime (Direct Launch)' } else { 'ViceCore Runtime Launcher' }
        if (Test-Path -LiteralPath $IconPath) { $sc.IconLocation = "$IconPath,0" }
        $sc.Save()
        [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($sc)
        [void][System.Runtime.InteropServices.Marshal]::ReleaseComObject($ws)
        return [pscustomobject]@{ Ok = $true; Path = $lnkPath; Name = $lnkName }
    } catch {
        return [pscustomobject]@{ Ok = $false; Path = $lnkPath; Msg = $_.Exception.Message }
    }
}

if ($CreateDesktopShortcut) {
    $r = New-DesktopShortcut -isAr:$false
    if ($r.Ok) { Write-Output "SHORTCUT_OK: $($r.Path)"; exit 0 }
    Write-Output "SHORTCUT_ERR: $($r.Msg)"; exit 1
}

function Read-TitleInfo($dir) {
    $cfg = if ($dir) { Join-Path $dir 'MicrosoftGame.Config' } else { $null }
    if (-not $cfg -or -not (Test-Path -LiteralPath $cfg)) { return $null }
    $text = Get-Content -LiteralPath $cfg -Raw
    $exe = [regex]::Match($text, '<Executable\s+Name="([^"]+)"').Groups[1].Value
    $id  = [regex]::Match($text, '<TitleId>\s*([0-9A-Fa-f]+)\s*</TitleId>').Groups[1].Value
    if (-not $exe) { return $null }
    [pscustomobject]@{ Exe = $exe; TitleId = $id.ToUpper() }
}

function Set-Title($dir) {
    $t = Read-TitleInfo $dir
    if ($t) { $script:GameExeName = $t.Exe; $script:TitleId = $t.TitleId }
    [bool]$t
}

function Load-BitmapFast([string]$path, [int]$decodeW = 960) {
    if (-not $path -or -not (Test-Path -LiteralPath $path)) { return $null }
    $cacheKey = "$path|$decodeW"
    if ($script:BitmapCache.ContainsKey($cacheKey)) { return $script:BitmapCache[$cacheKey] }
    try {
        $bmp = New-Object System.Windows.Media.Imaging.BitmapImage
        $bmp.BeginInit()
        $bmp.CacheOption = [System.Windows.Media.Imaging.BitmapCacheOption]::OnLoad
        if ($decodeW -gt 0) { $bmp.DecodePixelWidth = $decodeW }
        $bmp.UriSource = New-Object System.Uri($path, [System.UriKind]::Absolute)
        $bmp.EndInit()
        $bmp.Freeze()
        $script:BitmapCache[$cacheKey] = $bmp
        return $bmp
    } catch { return $null }
}


function Load-BestIconFrame([string]$icoPath) {
    if (-not $icoPath -or -not (Test-Path -LiteralPath $icoPath)) { return $null }
    $cacheKey = "ICON_BEST|$icoPath"
    if ($script:BitmapCache.ContainsKey($cacheKey)) { return $script:BitmapCache[$cacheKey] }
    try {
        $uri = New-Object System.Uri($icoPath, [System.UriKind]::Absolute)
        $dec = [System.Windows.Media.Imaging.BitmapDecoder]::Create(
            $uri,
            [System.Windows.Media.Imaging.BitmapCreateOptions]::PreservePixelFormat,
            [System.Windows.Media.Imaging.BitmapCacheOption]::OnLoad
        )
        $best = $dec.Frames | Sort-Object PixelWidth -Descending | Select-Object -First 1
        if ($best) {
            if ($best.CanFreeze -and -not $best.IsFrozen) { $best.Freeze() }
            $script:BitmapCache[$cacheKey] = $best
            return $best
        }
    } catch {}
    return (Load-BitmapFast $icoPath 0)
}

function Write-UiErrorLog([string]$context, $errObj) {
    try {
        if (-not (Test-Path -LiteralPath $LogsDir)) { New-Item -ItemType Directory -Force $LogsDir | Out-Null }
        $stamp = Get-Date -Format 'yyyy-MM-dd HH:mm:ss'
        $msg = if ($errObj -is [System.Exception]) { "$($errObj.GetType().FullName): $($errObj.Message)" } else { "$errObj" }
        [IO.File]::AppendAllText((Join-Path $LogsDir 'launcher-ui.log'), "[$stamp] [$context] $msg`r`n", [Text.Encoding]::UTF8)
    } catch {}
}

function Get-ShortGpuName([string]$name) {
    $n = ($name -replace '\(TM\)|\(R\)|Corporation|Graphics|Series','').Trim()
    $n = ($n -replace '^(AMD|NVIDIA|Intel)\s+','').Trim()
    $n = ($n -replace '\s{2,}',' ').Trim()
    if ($n.Length -gt 26) { $n = $n.Substring(0, 26).Trim() }
    if ($n) { $n } else { 'DX12 GPU' }
}

function Get-ArabicFontFile([string]$fontLabel) {
    $fontsDir = Join-Path $ArabicDir 'fonts'
    $file = switch ($fontLabel) {
        'Thmanyah Sans'  { 'ar_font_thmanyah_sans.bin' }
        'Thmanyah Serif' { 'ar_font_thmanyah_serif.bin' }
        'Tahoma'         { 'ar_font_tahoma.bin' }
        default          { 'ar_font_ibm_plex.bin' }
    }
    Join-Path $fontsDir $file
}

function Convert-RegQword($val) {
    if ($null -eq $val) { return [uint64]0 }
    if ($val -is [byte[]]) {
        if ($val.Length -ge 8) { return [BitConverter]::ToUInt64($val, 0) }
        if ($val.Length -ge 4) { return [uint64][BitConverter]::ToUInt32($val, 0) }
        return [uint64]0
    }
    try { return [uint64]$val } catch { return [uint64]0 }
}

function Get-Dlss5NrStatus {
    $cands = @(
        (Join-Path $Bin 'dlss5nr\dlss5nr_runtime.dll'),
        (Join-Path $ModsToolDir 'dlss5nr\dlss5nr_runtime.dll'),
        (Join-Path $ModsToolDir 'dlss5-nr-amd-custom\OptiScaler\dlss5nr\dlss5nr_runtime.dll'),
        (Join-Path $ModsToolDir 'dlss5-nr-amd-custom\dlss5nr\dlss5nr_runtime.dll'),
        (Join-Path $ModsToolDir 'optiscaler\OptiScaler\dlss5nr\dlss5nr_runtime.dll'),
        (Join-Path $Root 'dlss5nr\dlss5nr_runtime.dll'),
        (Join-Path $Root 'OptiScaler\dlss5nr\dlss5nr_runtime.dll')
    )
    if ($env:LOCALAPPDATA) { $cands += (Join-Path $env:LOCALAPPDATA 'larp\dlss5nr\dlss5nr_runtime.dll') }
    $dll = $null
    foreach ($c in $cands) { if (Test-Path -LiteralPath $c) { $dll = $c; break } }
    $rtDir = if ($dll) { Split-Path -Parent $dll } else { $null }
    $missing = ''
    if ($rtDir) {
        $req = @('nvngx_dlssnr.dll','zluda\zluda_real.dll','zluda\nvcuda.dll','zluda\nvapi64.dll','zluda\nvngx.dll','kernels\kernels.txt','cache\ComputeCache\zluda2.db')
        foreach ($r in $req) {
            if (-not (Test-Path -LiteralPath (Join-Path $rtDir $r))) { $missing = $r; break }
        }
    }
    $hip7Bin = $null
    $hipChecks = [System.Collections.Generic.List[string]]::new()
    if ($rtDir) { $hipChecks.Add($rtDir); $hipChecks.Add((Join-Path $rtDir 'zluda')) }
    if ($env:HIP_PATH) { $hipChecks.Add((Join-Path $env:HIP_PATH 'bin')) }
    if ($env:SystemRoot) { $hipChecks.Add((Join-Path $env:SystemRoot 'System32')) }
    $pf = if ($env:ProgramFiles) { $env:ProgramFiles } else { 'C:\Program Files' }
    foreach ($base in @((Join-Path $pf 'AMD\ROCm'), (Join-Path $pf 'AMD\HIP'))) {
        if (Test-Path -LiteralPath $base) {
            $dirs = @(Get-ChildItem -LiteralPath $base -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^(\d+)(\.\d+)*$' } | Sort-Object {
                $parts = $_.Name.Split('.'); [int]$parts[0]*10000 + $(if ($parts.Length -gt 1) { [int]$parts[1]*100 } else { 0 }) + $(if ($parts.Length -gt 2) { [int]$parts[2] } else { 0 })
            } -Descending)
            foreach ($d in $dirs) {
                if ([int]($d.Name.Split('.')[0]) -ge 7) { $hipChecks.Add((Join-Path $d.FullName 'bin')) }
            }
        }
    }
    foreach ($hb in $hipChecks) {
        if ($hb -and (Test-Path -LiteralPath (Join-Path $hb 'amdhip64_7.dll'))) { $hip7Bin = $hb; break }
    }
    if (-not $hip7Bin) {
        try {
            $sp = Get-Command 'amdhip64_7.dll' -ErrorAction SilentlyContinue
            if ($sp -and $sp.Source) { $hip7Bin = Split-Path -Parent $sp.Source }
        } catch {}
    }
    $nhDll = $null
    foreach ($nh in @(
        (Join-Path $Bin 'dlss-nr-amd\dlssnr_on_amd.dll'),
        (Join-Path $ModsToolDir 'dlss-nr-on-amd\dlssnr_on_amd.dll'),
        (Join-Path $ModsToolDir 'dlss-nr-amd\dlssnr_on_amd.dll')
    )) { if (Test-Path -LiteralPath $nh) { $nhDll = $nh; break } }
    $state = if (-not $dll) { 'missing_runtime' } elseif ($missing) { 'incomplete' } elseif (-not $hip7Bin) { 'missing_hip' } else { 'ready' }
    [pscustomobject]@{
        DllPath = $dll; RuntimeDir = $rtDir; Missing = $missing; Hip7Bin = $hip7Bin
        NeuralHubDll = $nhDll; State = $state; Ready = ($state -eq 'ready')
    }
}

function Get-HardwareFast {
    $gpuList = [System.Collections.Generic.List[object]]::new()
    try {
        $regRoot = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}'
        foreach ($sub in @(Get-ChildItem -Path $regRoot -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -match '^\d{4}$' })) {
            $p = Get-ItemProperty -Path $sub.PSPath -ErrorAction SilentlyContinue
            if (-not $p -or -not $p.DriverDesc) { continue }
            $n = ([string]$p.DriverDesc).Trim()
            if ($n -match 'Microsoft Basic|Parsec|Virtual|Meta|Citrix|RDP|Indirect') { continue }
            $v = Convert-RegQword $p.'HardwareInformation.qwMemorySize'
            if ($v -eq 0) { $v = Convert-RegQword $p.'HardwareInformation.MemorySize' }
            $isDiscrete = ($n -match 'RTX|GTX|RX\s*\d|Arc\s*[AB]\d|Radeon\s*PRO|Quadro')
            $gpuList.Add([pscustomobject]@{ Name = $n; Vram = $v; Discrete = $isDiscrete })
        }
    } catch {}
    $best   = @($gpuList | Sort-Object @{E={$_.Discrete}; Descending=$true}, @{E={$_.Vram}; Descending=$true}) | Select-Object -First 1
    $name   = if ($best) { $best.Name } else { 'Unknown DX12 GPU' }
    $vram   = if ($best) { [uint64]$best.Vram } else { [uint64]0 }
    $vramGB = [math]::Round($vram / 1GB, 1)

    $vendor = [string]($(switch -Regex ($name) {
        'NVIDIA|GeForce' { 'NVIDIA' }
        'AMD|Radeon'     { 'AMD' }
        'Intel'          { 'Intel' }
        default          { 'Other' }
    }) | Select-Object -First 1)
    $gen = [string]($(switch -Regex ($name) {
        'RX\s*9\d{3}'                     { 'RDNA4' }
        'RX\s*7\d{3}'                     { 'RDNA3' }
        'RX\s*6\d{3}'                     { 'RDNA2' }
        'Radeon\s*(8\d{2}0S|8\d0M)'       { 'RDNA3.5' }
        'RX\s*5\d{3}|RX\s*5[5-9]0|Vega'   { 'No-DXR' }
        'RTX\s*5\d{3}'                    { 'Blackwell' }
        'RTX\s*4\d{3}'                    { 'Ada' }
        'RTX\s*3\d{3}'                    { 'Ampere' }
        'RTX\s*2\d{3}'                    { 'Turing' }
        'GTX\s*\d{3,4}'                   { 'No-DXR' }
        'Arc.*B\d{3}'                     { 'Battlemage' }
        'Arc.*A\d{3}'                     { 'Alchemist' }
        default                           { 'Other' }
    }) | Select-Object -First 1)
    $hasDxr = ($gen -notin 'No-DXR') -and ($name -notmatch 'UHD\s*Graphics|HD\s*Graphics|Iris\s*Xe|GT\s*\d{3,4}')

    $cpu = 'x64 CPU'
    try {
        $cp = (Get-ItemProperty -Path 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0' -Name 'ProcessorNameString' -ErrorAction SilentlyContinue).ProcessorNameString
        if ($cp) { $cpu = ([string]$cp).Trim() }
    } catch {}
    $threads = [Environment]::ProcessorCount
    $cores   = if ($threads -ge 16) { [int][math]::Ceiling($threads / 2) } else { [int][math]::Max(4, [math]::Floor($threads / 2)) }

    $ramGB = 16
    try {
        $ci = New-Object Microsoft.VisualBasic.Devices.ComputerInfo
        if ($ci.TotalPhysicalMemory -gt 0) { $ramGB = [int][math]::Round($ci.TotalPhysicalMemory / 1GB) }
    } catch {}

    $osVer = 'Windows'
    try {
        $cv = Get-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion' -ErrorAction SilentlyContinue
        if ($cv -and $cv.ProductName) {
            $pn = ([string]$cv.ProductName).Trim()
            if ($cv.CurrentBuild -and [int]$cv.CurrentBuild -ge 22000) { $pn = $pn -replace 'Windows 10','Windows 11' }
            $osVer = $pn
        }
    } catch {}

    $fsrReady    = (Test-Path -LiteralPath "$Bin\fsr\amd_fidelityfx_loader_dx12.dll") -and (Test-Path -LiteralPath "$Bin\fsr\amd_fidelityfx_upscaler_dx12.dll") -and (Test-Path -LiteralPath "$Bin\fsr\amd_fidelityfx_framegeneration_dx12.dll")
    $dlssSrReady = Test-Path -LiteralPath "$Bin\dlss\nvngx_dlss.dll"
    $dlssFgReady = Test-Path -LiteralPath "$Bin\dlss\nvngx_dlssg.dll"
    $xessSrReady = Test-Path -LiteralPath "$Bin\xess\libxess.dll"
    $xessFgReady = (Test-Path -LiteralPath "$Bin\xess\libxess_fg.dll") -and (Test-Path -LiteralPath "$Bin\xess\libxell.dll")
    $arabicReady = Test-Path -LiteralPath $ArabicPack
    $dlss5Nr     = Get-Dlss5NrStatus
    $arabicFonts = @(Get-ChildItem -LiteralPath (Join-Path $ArabicDir 'fonts') -Filter 'ar_font_*.bin' -ErrorAction SilentlyContinue).Count

    $gpuTier = [double]$(switch -Regex ($name) {
        '5090|4090'                               { 5.0; break }
        '5080|7900\s*xtx|4080|9070\s*xt'          { 4.6; break }
        '5070|7900\s*xt|9070|4070\s*ti|3090|3080\s*ti' { 4.2; break }
        '7900\s*gre|69[05]0\s*xt|7800\s*xt|4070|5060\s*ti|3080|6800\s*xt' { 3.6; break }
        '7700\s*xt|6800|3070|4060\s*ti|6750\s*xt' { 3.0; break }
        '6700\s*xt|b580|3060\s*ti|2080'           { 2.75; break }
        '6700|7600|4060|3060|a770|b570'           { 2.25; break }
        '66[05]0|a750|a580|20[67]0'               { 1.9; break }
        '3050|6500|6400'                          { 1.4; break }
        default                                   { if ($hasDxr) { 2.4 } else { 0.0 }; break }
    })
    $cpuPts  = if ($cpu -match '[79]800x3d|[79]9[05]0x|1[34]900|ultra\s*9') { 25 }
               elseif ($cpu -match '1[34]700|ultra\s*7|[79]700|5[78]00x3d|1[34]600') { 21 }
               elseif ($threads -ge 16) { 17 }
               elseif ($threads -ge 12) { 15 }
               else { 9 }
    $vramPts = if ($vramGB -ge 16) { 25 } elseif ($vramGB -ge 12) { 22 } elseif ($vramGB -ge 10) { 17 } elseif ($vramGB -ge 8) { 12 } else { 4 }
    $ramPts  = if ($ramGB -ge 32) { 15 } elseif ($ramGB -ge 24) { 13 } elseif ($ramGB -ge 16) { 10 } else { 3 }
    $score   = if (-not $hasDxr) { 10 } else { [int][math]::Min(100, [math]::Max(20, [math]::Round(($gpuTier / 4.6) * 35) + $vramPts + $cpuPts + $ramPts)) }
    $tierEn  = if (-not $hasDxr) { 'No DXR' } elseif ($score -ge 82) { 'Ideal' } elseif ($score -ge 65) { 'Ready' } else { '1080p' }
    $tierAr  = if (-not $hasDxr) { 'لا يدعم تتبع الأشعة' } elseif ($score -ge 82) { 'ممتاز' } elseif ($score -ge 65) { 'جاهز' } else { 'متوسط' }

    [pscustomobject]@{
        Gpu = $name; ShortGpu = Get-ShortGpuName $name; Vendor = $vendor; Gen = $gen; HasDxr = $hasDxr
        GpuTier = $gpuTier; VramGB = [int][math]::Round($vramGB); VramExactGB = $vramGB; RamGB = $ramGB; Cores = $cores; Threads = $threads
        Cpu = $cpu; Os = $osVer
        FsrReady = $fsrReady; DlssSrReady = $dlssSrReady; DlssFgReady = $dlssFgReady
        XessSrReady = $xessSrReady; XessFgReady = $xessFgReady
        ArabicReady = $arabicReady; ArabicFonts = $arabicFonts; Dlss5Nr = $dlss5Nr
        Score = $score; TierEn = $tierEn; TierAr = $tierAr
    }
}

$UiLanguageChoices = @('العربية','English','Deutsch','Français','Polski','Türkçe','中文 (简体)','中文 (繁體)')
$UiLangToCode = @{
    'English' = 'en'; 'العربية' = 'ar'; 'Deutsch' = 'de'; 'Français' = 'fr'
    'Polski' = 'pl'; 'Türkçe' = 'tr'; '中文 (简体)' = 'zh-CN'; '中文 (繁體)' = 'zh-TW'
}

# STRICT SINGLE-LANGUAGE OPTION TABLES (ZERO A-Z in Ar; ZERO Arabic in En!)
$LocalizedChoiceSpecs = [ordered]@{
    ArabicFont = @(
        @{ Key='IBM Plex Arabic'; Ar='خط آي بي إم العربي';  En='IBM Plex Arabic' },
        @{ Key='Thmanyah Sans';   Ar='خط ثمانية الحديث';    En='Thmanyah Sans' },
        @{ Key='Thmanyah Serif';  Ar='خط ثمانية الكلاسيكي'; En='Thmanyah Serif' },
        @{ Key='Tahoma';          Ar='خط تاهوما الواضح';    En='Tahoma' }
    )
    GameLocale = @(
        @{ Key='English (en-US)';       Ar='الإنجليزية';             En='English (US)' },
        @{ Key='Français (fr-FR)';      Ar='الفرنسية';               En='French' },
        @{ Key='Deutsch (de-DE)';       Ar='الألمانية';              En='German' },
        @{ Key='Español (es-ES)';       Ar='الإسبانية';              En='Spanish (Spain)' },
        @{ Key='Español LATAM (es-MX)'; Ar='الإسبانية اللاتينية';    En='Spanish (LATAM)' },
        @{ Key='Italiano (it-IT)';      Ar='الإيطالية';              En='Italian' },
        @{ Key='Português BR (pt-BR)';  Ar='البرتغالية';             En='Portuguese (BR)' },
        @{ Key='Русский (ru-RU)';       Ar='الروسية';                En='Russian' },
        @{ Key='Polski (pl-PL)';        Ar='البولندية';              En='Polish' },
        @{ Key='日本語 (ja-JP)';        Ar='اليابانية';              En='Japanese' },
        @{ Key='한국어 (ko-KR)';        Ar='الكورية';                En='Korean' },
        @{ Key='中文简体 (zh-CN)';      Ar='الصينية المبسطة';        En='Chinese (Simplified)' },
        @{ Key='中文繁體 (zh-TW)';      Ar='الصينية التقليدية';      En='Chinese (Traditional)' }
    )
    Resolution = @(
        @{ Key='2160p'; Ar='فائقة جداً (2160)';  En='4K (2160p)' },
        @{ Key='1440p'; Ar='فائقة (1440)';       En='2K (1440p)' },
        @{ Key='1080p'; Ar='عالية الدقة (1080)'; En='Full HD (1080p)' },
        @{ Key='936p';  Ar='متوسطة (936)';       En='936p (Light)' },
        @{ Key='720p';  Ar='خفيفة (720)';        En='720p (Fastest)' },
        @{ Key='Game';  Ar='افتراضي اللعبة';     En='Game Default' }
    )
    Upscaler = @(
        @{ Key='Auto (Best for GPU)'; Ar='تلقائي (الأفضل لبطاقتك)';  En='Auto (Best for GPU)' },
        @{ Key='AMD FSR 3.1';         Ar='رفع الدقة القياسي (3.1)';  En='AMD FSR 3.1' },
        @{ Key='AMD FSR 4 (AI)';      Ar='رفع الدقة بالذكاء (4)';    En='AMD FSR 4 (AI)' },
        @{ Key='Intel XeSS 2 (AI)';   Ar='رفع الدقة الذكي (إنتل)';   En='Intel XeSS 2 (AI)' },
        @{ Key='NVIDIA DLSS';         Ar='رفع الدقة الذكي (إنفيديا)'; En='NVIDIA DLSS' },
        @{ Key='Native 1:1';          Ar='أصلي بدون رفع دقة';        En='Native 1:1' }
    )
    UpscaleQuality = @(
        @{ Key='Native (100%)';       Ar='أصلي كامل (100%)'; En='Native (100%)' },
        @{ Key='Ultra Quality (77%)'; Ar='فائق (77%)';       En='Ultra Quality (77%)' },
        @{ Key='Quality (67%)';       Ar='جودة عالية (67%)'; En='Quality (67%)' },
        @{ Key='Balanced (58%)';      Ar='متوازن (58%)';     En='Balanced (58%)' },
        @{ Key='Performance (50%)';   Ar='أداء عالٍ (50%)';  En='Performance (50%)' }
    )
    RenderProfile = @(
        @{ Key='Smart RT + VRS'; Ar='تتبع أشعة ذكي + تظليل متغير';    En='Smart RT + VRS (Balanced)' },
        @{ Key='Full RT + VRS';  Ar='تتبع أشعة كامل + تظليل متغير';   En='Full RT + VRS (High Quality)' },
        @{ Key='Full RT';        Ar='تتبع أشعة كامل أصلي';            En='Full RT Native (Heaviest)' },
        @{ Key='Fast RT + VRS';  Ar='أداء فائق للظلال + تظليل متغير'; En='Fast RT + VRS (Max FPS)' }
    )
    FrameRate = @(
        @{ Key='Uncapped'; Ar='مفتوحة بدون قفل'; En='Uncapped (No Limit)' },
        @{ Key='120';      Ar='120 إطاراً';      En='120 FPS' },
        @{ Key='90';       Ar='90 إطاراً';       En='90 FPS' },
        @{ Key='60';       Ar='60 إطاراً';       En='60 FPS' },
        @{ Key='45';       Ar='45 إطاراً';       En='45 FPS' },
        @{ Key='40';       Ar='40 إطاراً';       En='40 FPS' },
        @{ Key='30';       Ar='30 إطاراً';       En='30 FPS' }
    )
    FrameGen = @(
        @{ Key='Off';                   Ar='إيقاف (إطارات حقيقية فقط)'; En='Off (Real FPS Only)' },
        @{ Key='FSR 2x Smooth (Async)'; Ar='مضاعفة ناعمة (موصى به)';    En='FSR 2x Smooth (Async)' },
        @{ Key='FSR 2x (Sync)';         Ar='مضاعفة متزامنة (ضعفان)';    En='FSR 2x (Sync)' },
        @{ Key='DLSS FG 2x';            Ar='مضاعفة إنفيديا (ضعفان)';    En='DLSS FG 2x' },
        @{ Key='DLSS MFG 3x';           Ar='مضاعفة إنفيديا (3 أضعاف)';  En='DLSS MFG 3x' },
        @{ Key='DLSS MFG 4x';           Ar='مضاعفة إنفيديا (4 أضعاف)';  En='DLSS MFG 4x' },
        @{ Key='XeSS FG 2x';            Ar='مضاعفة إنتل (ضعفان)';       En='XeSS FG 2x' }
    )
    DlssPreset = @(
        @{ Key='Auto'; Ar='تلقائي (الأحدث)'; En='Auto (Default M)' },
        @{ Key='M';    Ar='نموذج م (دقة عالية)'; En='Preset M (Transformer)' },
        @{ Key='K';    Ar='نموذج ك (الأخف)';     En='Preset K (Lighter)' },
        @{ Key='L';    Ar='نموذج ل (متوازن)';    En='Preset L (Balanced)' },
        @{ Key='J';    Ar='نموذج ج (كلاسيكي)';   En='Preset J (Classic)' }
    )
    Dlss5 = @(
        @{ Key='Off';       Ar='إيقاف';                     En='Off' },
        @{ Key='On (100%)'; Ar='تشغيل · دقة كاملة (100%)';  En='On · Full (100%)' },
        @{ Key='On (75%)';  Ar='تشغيل · متوازن (75%)';      En='On · Balanced (75%)' },
        @{ Key='On (50%)';  Ar='تشغيل · سريع (50%)';        En='On · Fast (50%)' }
    )
    Dlss5Style = @(
        @{ Key='Natural';   Ar='طبيعي (ناعم)';       En='Natural (Subtle)' },
        @{ Key='Photoreal'; Ar='واقعي (موصى به)';    En='Photoreal (Recommended)' },
        @{ Key='Cinematic'; Ar='سينمائي (غروب)';     En='Cinematic (Vice)' },
        @{ Key='Vivid';     Ar='حيوي (تباين عالٍ)';  En='Vivid (Punchy)' }
    )
    Dlss5Strength = @(
        @{ Key='25%';  Ar='خفيف (25%)';       En='Light (25%)' },
        @{ Key='50%';  Ar='معتدل (50%)';      En='Moderate (50%)' },
        @{ Key='70%';  Ar='واضح (70%)';       En='Crisp (70%)' },
        @{ Key='85%';  Ar='متوازن (85%)';     En='Balanced (85%)' },
        @{ Key='100%'; Ar='كامل (100%)';      En='Full (100%)' },
        @{ Key='125%'; Ar='قوي (125%)';       En='Strong (125%)' },
        @{ Key='150%'; Ar='أقصى قوة (150%)';  En='Maximum (150%)' }
    )
    Dlss5Mode = @(
        @{ Key='Async';  Ar='غير متزامن (سريع وموصى به)'; En='Async (Fast, Recommended)' },
        @{ Key='Linear'; Ar='متزامن (كل إطار — أثقل)';     En='Linear (Every Frame, Slower)' }
    )
    DlssgSm86 = @(
        @{ Key='Off'; Ar='إيقاف';                      En='Off' },
        @{ Key='On';  Ar='تشغيل تلقائي قبل الرسوميات'; En='On (Pre-D3D12)' }
    )
    OptiScaler = @(
        @{ Key='Off'; Ar='إيقاف';                      En='Off' },
        @{ Key='On';  Ar='تشغيل تلقائي قبل الرسوميات'; En='On (Pre-D3D12)' }
    )
    AntiLag = @(
        @{ Key='Auto';                Ar='تلقائي (آمن ومستقر)';       En='Auto (Safe)' },
        @{ Key='AMD Anti-Lag 2';      Ar='تقليل التأخير (إيه إم دي)'; En='AMD Anti-Lag 2' },
        @{ Key='NVIDIA Reflex';       Ar='تقليل التأخير (إنفيديا)';   En='NVIDIA Reflex' },
        @{ Key='NVIDIA Reflex Boost'; Ar='تقليل التأخير الفائق';      En='NVIDIA Reflex Boost' },
        @{ Key='Off';                 Ar='إيقاف';                     En='Off' }
    )
    TextureDetail = @(
        @{ Key='Full';    Ar='كاملة (أعلى وضوح)'; En='Full (Sharpest)' },
        @{ Key='Default'; Ar='افتراضية';          En='Default' },
        @{ Key='Medium';  Ar='متوسطة';            En='Medium' },
        @{ Key='Low';     Ar='منخفضة';            En='Low' }
    )
    TexStreaming = @(
        @{ Key='Auto';    Ar='تلقائي حسب ذاكرة البطاقة'; En='Auto (Match VRAM)' },
        @{ Key='Default'; Ar='افتراضي (عالي)';           En='Default (High)' },
        @{ Key='Low';     Ar='خفيف (يوفر الذاكرة)';      En='Low (Saves VRAM)' }
    )
    Sharpening = @(
        @{ Key='0.5'; Ar='متوسطة (0.5)'; En='Medium (0.5)' },
        @{ Key='0.6'; Ar='واضحة (0.6)';  En='Crisp (0.6)' },
        @{ Key='0.7'; Ar='عالية (0.7)';  En='High (0.7)' },
        @{ Key='0.4'; Ar='ناعمة (0.4)';  En='Soft (0.4)' },
        @{ Key='0.3'; Ar='خفيفة (0.3)';  En='Light (0.3)' },
        @{ Key='0.8'; Ar='قوية (0.8)';   En='Strong (0.8)' },
        @{ Key='0.2'; Ar='0.2';          En='0.2' },
        @{ Key='0.1'; Ar='0.1';          En='0.1' },
        @{ Key='0.9'; Ar='0.9';          En='0.9' },
        @{ Key='1';   Ar='أقصى حدة (1)'; En='Max (1.0)' },
        @{ Key='Off'; Ar='إيقاف';        En='Off' }
    )
    MotionBlur = @(
        @{ Key='Off'; Ar='إيقاف (أوضح)'; En='Off (Cleaner)' },
        @{ Key='On';  Ar='تشغيل';        En='On' }
    )
    DepthOfField = @(
        @{ Key='Off'; Ar='إيقاف (صورة أوضح وأسرع)'; En='Off (Sharper & Faster)' },
        @{ Key='On';  Ar='تشغيل (عزل سينمائي)';     En='On (Cinematic Blur)' }
    )
    Window = @(
        @{ Key='Borderless'; Ar='ملء الشاشة بلا حدود'; En='Borderless Fullscreen' },
        @{ Key='Windowed';   Ar='نافذة عادية';         En='Windowed' }
    )
    Console = @(
        @{ Key='Series S'; Ar='سيريس إس (أسرع وأخف)'; En='Series S (Faster, Less VRAM)' },
        @{ Key='Series X'; Ar='سيريس إكس (تفاصيل أعلى)'; En='Series X (Higher Detail)' }
    )
    Controls = @(
        @{ Key='Auto';             Ar='تلقائي (يد + ماوس)'; En='Auto (Both)' },
        @{ Key='Mouse & Keyboard'; Ar='ماوس وكيبورد فقط';   En='Mouse & Keyboard' },
        @{ Key='Controller Only';  Ar='يد التحكم فقط';      En='Controller Only' }
    )
    Prompts = @(
        @{ Key='Auto';        Ar='تلقائي';       En='Auto' },
        @{ Key='Keyboard';    Ar='كيبورد وماوس'; En='Keyboard & Mouse' },
        @{ Key='PlayStation'; Ar='بلايستيشن';    En='PlayStation' },
        @{ Key='Xbox';        Ar='إكس بوكس';     En='Xbox' }
    )
    SubrenderWorkers = @(
        @{ Key='Auto'; Ar='تلقائي (حسب المعالج)'; En='Auto (Match CPU)' },
        @{ Key='5';    Ar='5 خيوط تصيير';         En='5 Threads' },
        @{ Key='6';    Ar='6 خيوط تصيير';         En='6 Threads' },
        @{ Key='7';    Ar='7 خيوط تصيير';         En='7 Threads' },
        @{ Key='8';    Ar='8 خيوط تصيير';         En='8 Threads' }
    )
    WarmManifest = @(
        @{ Key='On';     Ar='مفعّل (تشغيل فوري)';    En='On (Fastest Warm Boot)' },
        @{ Key='Verify'; Ar='فحص وإصلاح تلقائي';     En='Verify & Repair' },
        @{ Key='Off';    Ar='إيقاف (فحص كامل دائماً)'; En='Off (Full Scan)' }
    )
    PipelineHold = @(
        @{ Key='Full'; Ar='كامل قبل الدخول (بدون طابور · موصى به)'; En='Full Pre-Compile (0 Queued · Recommended)' },
        @{ Key='Fast'; Ar='دخول سريع (استكمال بالخلفية · 4 أنوية)';  En='Fast Start (Background · 4 Threads)' }
    )
}

$ModCategorySpecs = @(
    @{ Key='all';         Ar='جميع المودات';        En='All Categories' },
    @{ Key='menus';       Ar='قوائم وتعديل';        En='Menus & Trainers' },
    @{ Key='gameplay';    Ar='اللعب والكاميرا';     En='Gameplay & Camera' },
    @{ Key='hooks';       Ar='إطارات تشغيل المودات'; En='Mod Frameworks' },
    @{ Key='graphics';    Ar='الرسوميات واللغات';   En='Graphics & Lang' },
    @{ Key='multiplayer'; Ar='اللعب الجماعي';       En='Multiplayer' }
)

function Get-BestUpscaler($hw) {
    if ($hw.Vendor -eq 'NVIDIA' -and $hw.DlssSrReady) { return 'NVIDIA DLSS' }
    if ($hw.Gen -eq 'RDNA4') { return 'AMD FSR 4 (AI)' }
    return 'AMD FSR 3.1'
}

function Get-OptimalDefaults($hw) {
    $defRes = if ($hw.VramGB -gt 0 -and $hw.VramGB -le 8) { '1080p' } else { '1440p' }
    $defCon = if ($hw.VramGB -ge 16 -and $hw.RamGB -ge 32 -and $hw.GpuTier -ge 3.8) { 'Series X' } else { 'Series S' }
    $defTex = if ($hw.VramGB -eq 0 -or $hw.VramGB -ge 12) { 'Full' } else { 'Medium' }
    [ordered]@{
        GameDir            = ''
        ActivePreset       = '1'
        UiLanguage         = 'العربية'
        GameLocale         = 'English (en-US)'
        ArabicMod          = if ($hw.ArabicReady) { 'On' } else { 'Off' }
        ArabicFont         = 'IBM Plex Arabic'
        EnableMods         = 'On'
        Console            = $defCon
        Resolution         = $defRes
        Upscaler           = 'Auto (Best for GPU)'
        UpscaleQuality     = 'Balanced (58%)'
        RenderProfile      = 'Smart RT + VRS'
        Sharpening         = '0.5'
        MotionBlur         = 'Off'
        DepthOfField       = 'Off'
        TexStreaming       = 'Auto'
        FrameRate          = 'Uncapped'
        FrameGen           = 'Off'
        DlssPreset         = 'Auto'
        Dlss5              = 'Off'
        Dlss5Style         = 'Photoreal'
        Dlss5Strength      = '85%'
        Dlss5Mode          = 'Async'
        DlssgSm86          = 'Off'
        OptiScaler         = 'Off'
        AntiLag            = 'Auto'
        Window             = 'Borderless'
        VSync              = 'Off'
        AllowTearing       = 'On'
        EvenPacing         = 'On'
        HidePipelineBanner = 'Off'
        WeatherFix         = 'Off'
        TextureDetail      = $defTex
        Controls           = 'Auto'
        Prompts            = 'Auto'
        RawMouseThread     = 'On'
        Overlay            = 'On'
        SkipIntro          = 'On'
        AutoHygiene        = 'On'
        HeapPassHelpers    = 'On'
        KeepSrvLayout      = 'Off'
        GuardMeshIndirect  = 'Off'
        DisableEcoQos      = 'On'
        SubrenderWorkers   = 'Auto'
        RebarLockFree      = 'On'
        WarmManifest       = 'On'
        PipelineHold       = 'Full'
        ECoreOffload       = 'On'
        HeroScene          = '0'
        AutoCycle          = 'On'
        Extra              = ''
        PublicMigrated     = '5'
    }
}

function Load-Settings($hw, $Defaults) {
    $s = [ordered]@{}
    foreach ($k in $Defaults.Keys) { $s[$k] = $Defaults[$k] }
    if (Test-Path -LiteralPath $Ini) {
        Get-Content -LiteralPath $Ini -Encoding UTF8 | Where-Object { $_ -match '^(\w+)=(.*)$' } | ForEach-Object {
            $k = $Matches[1]; $v = $Matches[2].Trim()
            if ($Defaults.Contains($k) -and $v -ne '') { $s[$k] = $v }
        }
    }
    if ($s.FrameRate -like 'Uncapped*') { $s.FrameRate = 'Uncapped' }
    if ($s.Upscaler -like 'AMD FSR 3.1*') { $s.Upscaler = 'AMD FSR 3.1' }
    if ($s.Upscaler -like 'AMD FSR 4*') { $s.Upscaler = 'AMD FSR 4 (AI)' }
    if ($s.Upscaler -like 'Intel XeSS*') { $s.Upscaler = 'Intel XeSS 2 (AI)' }
    if ($s.Upscaler -like 'NVIDIA DLSS*') { $s.Upscaler = 'NVIDIA DLSS' }
    if ($s.Upscaler -like 'Off*') { $s.Upscaler = 'Native 1:1' }
    if ($s.UpscaleQuality -like 'Balanced*') { $s.UpscaleQuality = 'Balanced (58%)' }
    if ($s.UpscaleQuality -like 'Performance*') { $s.UpscaleQuality = 'Performance (50%)' }
    if ($s.UpscaleQuality -like 'Quality*') { $s.UpscaleQuality = 'Quality (67%)' }
    if ($s.UpscaleQuality -like 'Ultra*') { $s.UpscaleQuality = 'Ultra Quality (77%)' }
    if ($s.UpscaleQuality -like 'Native*') { $s.UpscaleQuality = 'Native (100%)' }
    if ($s.FrameGen -like 'FSR 2x Async*') { $s.FrameGen = 'FSR 2x Smooth (Async)' }
    if ($s.FrameGen -like 'FSR 2x (Present*') { $s.FrameGen = 'FSR 2x (Sync)' }
    if ($s.TextureDetail -eq 'full') { $s.TextureDetail = 'Full' }
    elseif ($s.TextureDetail -eq 'default') { $s.TextureDetail = 'Default' }
    elseif ($s.TextureDetail -eq '1 level down') { $s.TextureDetail = 'Medium' }
    elseif ($s.TextureDetail -eq '2 levels down') { $s.TextureDetail = 'Low' }

    if ($s.UiLanguage -notin $UiLanguageChoices) { $s.UiLanguage = $Defaults.UiLanguage }
    foreach ($k in $LocalizedChoiceSpecs.Keys) {
        $validKeys = @($LocalizedChoiceSpecs[$k] | ForEach-Object { $_.Key })
        if ($s[$k] -notin $validKeys) { $s[$k] = $Defaults[$k] }
    }
    foreach ($flag in @('ArabicMod','EnableMods','Overlay','SkipIntro','AutoHygiene','AutoCycle','VSync','AllowTearing','EvenPacing','HidePipelineBanner','WeatherFix','RawMouseThread','HeapPassHelpers','KeepSrvLayout','GuardMeshIndirect','DisableEcoQos','RebarLockFree','ECoreOffload')) {
        if ($s[$flag] -notin 'On','Off') { $s[$flag] = $Defaults[$flag] }
    }
    $scIdx = 0; [void][int]::TryParse([string]$s.HeroScene, [ref]$scIdx)
    if ($scIdx -lt 0 -or $scIdx -ge $HeroScenes.Count) { $scIdx = 0 }
    $s.HeroScene = [string]$scIdx

    [void](Set-Title $s.GameDir)
    $s
}

function Save-Settings($s) {
    $lines = @($s.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" })
    [IO.File]::WriteAllLines($Ini, $lines, [Text.UTF8Encoding]::new($true))
}

function Test-CachePresent {
    if (-not (Test-Path -LiteralPath $CacheDir)) { return $false }
    try {
        $en = [IO.Directory]::EnumerateFileSystemEntries($CacheDir).GetEnumerator()
        try { return $en.MoveNext() } finally { $en.Dispose() }
    } catch { return $false }
}

function Get-DirSizeMB([string]$path) {
    if (-not (Test-Path -LiteralPath $path)) { return 0.0 }
    $sum = [int64]0
    try {
        $di = New-Object System.IO.DirectoryInfo($path)
        foreach ($f in $di.EnumerateFiles('*', [System.IO.SearchOption]::AllDirectories)) { $sum += $f.Length }
    } catch {}
    return [math]::Round($sum / 1MB, 1)
}

function Get-DetectedPreset($s) {
    if ($s.Dlss5 -ne 'Off' -or $s.DlssgSm86 -ne 'Off' -or $s.OptiScaler -ne 'Off') { return 'custom' }
    if ($s.FrameRate -eq 'Uncapped' -and $s.UpscaleQuality -eq 'Balanced (58%)' -and $s.RenderProfile -eq 'Smart RT + VRS' -and $s.FrameGen -eq 'Off') { return '1' }
    if ($s.FrameRate -eq 'Uncapped' -and $s.UpscaleQuality -eq 'Performance (50%)' -and $s.RenderProfile -eq 'Fast RT + VRS' -and $s.FrameGen -eq 'Off') { return 'perf' }
    if ($s.FrameRate -eq 'Uncapped' -and $s.UpscaleQuality -eq 'Quality (67%)' -and $s.RenderProfile -eq 'Full RT + VRS' -and $s.FrameGen -ne 'Off') { return '2' }
    return 'custom'
}

# === VODKA-STYLE APPROXIMATE VRAM FIT ESTIMATOR (with 1-Click Trim-to-Fit) ===
function Measure-VramFit($hw, $s) {
    $totalGB  = if ($hw.VramExactGB -gt 0) { [double]$hw.VramExactGB } else { 12.0 }
    $budgetGB = [math]::Round($totalGB * 0.88, 2)
    $baseGB   = if ($s.Console -eq 'Series X') { 5.70 } else { 5.40 }
    $resGB    = switch ($s.Resolution) {
        '2160p' { 1.10 }
        '1440p' { 0.50 }
        '1080p' { 0.00 }
        '936p'  { 0.00 }
        '720p'  { 0.00 }
        default { 0.35 }
    }
    $texGB    = switch ($s.TextureDetail) {
        'Full'    { 0.65 }
        'Default' { 0.35 }
        'Medium'  { 0.10 }
        default   { 0.00 }
    }
    $rtGB     = switch ($s.RenderProfile) {
        'Full RT'       { 0.55 }
        'Full RT + VRS' { 0.40 }
        'Smart RT + VRS'{ 0.20 }
        default         { 0.05 }
    }
    $fgGB     = if ($s.FrameGen -match '4x') { 0.75 } elseif ($s.FrameGen -match '3x') { 0.60 } elseif ($s.FrameGen -ne 'Off') { 0.45 } else { 0.0 }
    $nrGB     = if ($s.Dlss5 -ne 'Off') { if ($hw.Vendor -eq 'NVIDIA' -or ($hw.Dlss5Nr -and $hw.Dlss5Nr.Ready)) { 0.85 } else { 0.25 } } else { 0.0 }
    $upGB     = switch ($s.UpscaleQuality) {
        'Native (100%)'       { 0.45 }
        'Ultra Quality (77%)' { 0.30 }
        'Quality (67%)'       { 0.15 }
        default               { 0.00 }
    }
    $extraGB  = [math]::Round($texGB + $rtGB + $fgGB + $nrGB + $upGB, 2)
    $estGB    = [math]::Round($baseGB + $resGB + $extraGB, 2)
    $verdict  = if ($estGB -ge $budgetGB) { 'over' } elseif (($estGB + 0.55) -ge $budgetGB) { 'tight' } else { 'fits' }
    $canTrim  = ($verdict -eq 'over') -and ($s.Dlss5 -ne 'Off' -or $s.FrameGen -ne 'Off' -or $s.Console -eq 'Series X' -or $s.Resolution -eq '2160p' -or $s.TextureDetail -eq 'Full' -or $s.UpscaleQuality -in 'Native (100%)','Ultra Quality (77%)','Quality (67%)')
    [pscustomobject]@{
        TotalGB  = [math]::Round($totalGB, 1)
        BudgetGB = $budgetGB
        BaseGB   = $baseGB
        ResGB    = $resGB
        ExtraGB  = $extraGB
        EstGB    = $estGB
        Verdict  = $verdict
        CanTrim  = $canTrim
    }
}

# === BUILT-IN MOD MANAGER ENGINE ===
function Ensure-ModsDirs {
    if (-not (Test-Path -LiteralPath $ModsDir))     { New-Item -ItemType Directory -Force $ModsDir     | Out-Null }
    if (-not (Test-Path -LiteralPath $ModsDisDir))  { New-Item -ItemType Directory -Force $ModsDisDir  | Out-Null }
    if (-not (Test-Path -LiteralPath $ModsToolDir)) { New-Item -ItemType Directory -Force $ModsToolDir | Out-Null }
}

function Get-InstalledMods {
    Ensure-ModsDirs
    $list = [System.Collections.Generic.List[object]]::new()
    foreach ($f in @(Get-ChildItem -LiteralPath $ModsDir -File -ErrorAction SilentlyContinue | Where-Object { $_.Extension -match '^\.(dll|asi|luau)$' } | Sort-Object Name)) {
        $list.Add([pscustomobject]@{ Name = $f.Name; Path = $f.FullName; Kind = 'plugin'; Enabled = $true; SizeKB = [int][math]::Ceiling($f.Length / 1KB) })
    }
    foreach ($f in @(Get-ChildItem -LiteralPath $ModsDisDir -File -ErrorAction SilentlyContinue | Where-Object { $_.Extension -match '^\.(dll|asi|luau)$' } | Sort-Object Name)) {
        $list.Add([pscustomobject]@{ Name = $f.Name; Path = $f.FullName; Kind = 'plugin'; Enabled = $false; SizeKB = [int][math]::Ceiling($f.Length / 1KB) })
    }
    foreach ($d in @(Get-ChildItem -LiteralPath $ModsToolDir -Directory -ErrorAction SilentlyContinue | Sort-Object Name)) {
        $list.Add([pscustomobject]@{ Name = $d.Name; Path = $d.FullName; Kind = 'tool'; Enabled = $true; SizeKB = [int][math]::Round((Get-DirSizeMB $d.FullName) * 1024) })
    }
    @($list)
}

function Load-ModsCatalog {
    if (-not (Test-Path -LiteralPath $ModsCatPath)) { return @() }
    try {
        $raw = [IO.File]::ReadAllText($ModsCatPath, [Text.UTF8Encoding]::new($false))
        $obj = $raw | ConvertFrom-Json
        if ($obj -and $obj.mods) { return @($obj.mods) }
    } catch {}
    @()
}

function Install-ModFromArchiveOrFile([string]$srcFile, [string]$modId, [string]$compat) {
    Ensure-ModsDirs
    $ext = [IO.Path]::GetExtension($srcFile).ToLower()
    $installedFiles = [System.Collections.Generic.List[string]]::new()
    if ($ext -in '.dll','.asi','.luau') {
        $dst = Join-Path $ModsDir ([IO.Path]::GetFileName($srcFile))
        Copy-Item -LiteralPath $srcFile -Destination $dst -Force
        $installedFiles.Add([IO.Path]::GetFileName($srcFile))
        return @($installedFiles)
    }
    if ($ext -in '.zip','.7z') {
        $tmp = Join-Path $env:TEMP ("vicecore-mod-" + (Get-Random))
        try {
            New-Item -ItemType Directory -Force $tmp | Out-Null
            if ($ext -eq '.zip') {
                Expand-Archive -LiteralPath $srcFile -DestinationPath $tmp -Force
            } else {
                $tarExe = Get-Command tar.exe -ErrorAction SilentlyContinue
                $z7Exe  = Get-Command 7z.exe -ErrorAction SilentlyContinue
                if ($tarExe) {
                    $p = Start-Process -FilePath $tarExe.Source -ArgumentList @('-xf', $srcFile, '-C', $tmp) -Wait -PassThru -WindowStyle Hidden
                    if ($p.ExitCode -ne 0) { throw "tar.exe failed extracting .7z (exit $($p.ExitCode))" }
                } elseif ($z7Exe) {
                    $p = Start-Process -FilePath $z7Exe.Source -ArgumentList @('x', '-y', "-o$tmp", $srcFile) -Wait -PassThru -WindowStyle Hidden
                    if ($p.ExitCode -ne 0) { throw "7z.exe failed extracting .7z (exit $($p.ExitCode))" }
                } else {
                    throw 'No .7z extractor found'
                }
            }
            $srcRoot = $tmp
            $topDirs  = @(Get-ChildItem -LiteralPath $tmp -Directory -ErrorAction SilentlyContinue)
            $topFiles = @(Get-ChildItem -LiteralPath $tmp -File -ErrorAction SilentlyContinue)
            if ($topDirs.Count -eq 1 -and $topFiles.Count -eq 0) { $srcRoot = $topDirs[0].FullName }
            $plugins = @(Get-ChildItem -LiteralPath $srcRoot -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Extension -match '^\.(dll|asi|luau)$' -and $_.Name -notmatch '^(vcruntime|msvcp|concrt|ucrt)' })
            if ($compat -eq 'standalone' -or $plugins.Count -eq 0) {
                $safeId = ($modId -replace '[^A-Za-z0-9._-]','_')
                if (-not $safeId) { $safeId = [IO.Path]::GetFileNameWithoutExtension($srcFile) }
                $toolDst = Join-Path $ModsToolDir $safeId
                if (Test-Path -LiteralPath $toolDst) { Remove-Item -LiteralPath $toolDst -Recurse -Force -ErrorAction SilentlyContinue }
                New-Item -ItemType Directory -Force $toolDst | Out-Null
                Copy-Item -Path (Join-Path $srcRoot '*') -Destination $toolDst -Recurse -Force
                $installedFiles.Add("tools\$safeId")
            } else {
                foreach ($pf in $plugins) { Copy-Item -LiteralPath $pf.FullName -Destination (Join-Path $ModsDir $pf.Name) -Force; $installedFiles.Add($pf.Name) }
                foreach ($cf in @(Get-ChildItem -LiteralPath $tmp -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Extension -match '^\.(ini|toml)$' -and $_.Length -lt 262144 })) {
                    Copy-Item -LiteralPath $cf.FullName -Destination (Join-Path $ModsDir $cf.Name) -Force
                }
            }
        } finally { if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue } }
        return @($installedFiles)
    }
    $safeId = if ($modId) { ($modId -replace '[^A-Za-z0-9._-]','_') } else { [IO.Path]::GetFileNameWithoutExtension($srcFile) }
    $toolDst = Join-Path $ModsToolDir $safeId
    New-Item -ItemType Directory -Force $toolDst | Out-Null
    Copy-Item -LiteralPath $srcFile -Destination (Join-Path $toolDst ([IO.Path]::GetFileName($srcFile))) -Force
    $installedFiles.Add("tools\$safeId")
    @($installedFiles)
}

function Download-AndInstallCatalogMod($mod, [bool]$isAr = $false) {
    if (-not $mod) { return [pscustomobject]@{ Ok = $false; Msg = $(if ($isAr) { 'لم يتم اختيار مود.' } else { 'No mod selected.' }) } }
    $dispName = if ($isAr -and $mod.name_ar) { [string]$mod.name_ar } elseif ($mod.name_en) { [string]$mod.name_en } else { [string]$mod.name }
    if ($mod.PSObject.Properties['manual_only'] -and [bool]$mod.manual_only) {
        $mTxt = if ($isAr) { "يُنزَّل هذا المكوّن مباشرة من صفحة مطوّره الرسمية — جارٍ فتح الصفحة..." } else { "Download $dispName directly from its official release page — opening..." }
        return [pscustomobject]@{ Ok = $false; OpenPage = $true; Msg = $mTxt }
    }
    $url = [string]$mod.download_url; $fname = [string]$mod.asset_name
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    $ProgressPreference = 'SilentlyContinue'
    if (-not $url -and $mod.repo) {
        try {
            $rel = Invoke-RestMethod -Uri "https://api.github.com/repos/$($mod.repo)/releases/latest" -Headers @{ 'User-Agent' = 'vicecore-launcher'; 'Accept' = 'application/vnd.github+json' } -TimeoutSec 15
            $asset = @($rel.assets | Where-Object { $_.name -match '\.(dll|asi|luau|zip|7z|exe)$' -and $_.name -notmatch 'source|linux|sdk|sha256' }) | Select-Object -First 1
            if ($asset) { $url = [string]$asset.browser_download_url; $fname = [string]$asset.name }
        } catch {}
    }
    if (-not $url) {
        $mTxt = if ($isAr) { "لا يوجد ملف تثبيت مباشر لهذه الإضافة — جارٍ فتح صفحة المشروع الرسمية..." } else { "No direct archive for $dispName — opening official page..." }
        return [pscustomobject]@{ Ok = $false; OpenPage = $true; Msg = $mTxt }
    }
    if (-not $fname) { $fname = ($url.Split('/')[-1]) }
    $tmp = Join-Path $env:TEMP ("vicecore-dl-" + (Get-Random))
    try {
        New-Item -ItemType Directory -Force $tmp | Out-Null
        $dlFile = Join-Path $tmp $fname
        Invoke-WebRequest -Uri $url -OutFile $dlFile -UseBasicParsing -Headers @{ 'User-Agent' = 'vicecore-launcher' } -TimeoutSec 180
        $items = @(Install-ModFromArchiveOrFile $dlFile ([string]$mod.id) ([string]$mod.compat))
        $okMsg = if ($isAr) { "تم تثبيت «$dispName» بنجاح." } else { "Installed $dispName successfully." }
        return [pscustomobject]@{ Ok = $true; Items = $items; Msg = $okMsg }
    } catch {
        $erMsg = if ($isAr) { "تعذّر تنزيل «$dispName»." } else { "Download failed for $dispName`: $($_.Exception.Message)" }
        return [pscustomobject]@{ Ok = $false; Msg = $erMsg }
    } finally { if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue } }
}

function Sync-PortWatchModsCatalog($existing) {
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $ProgressPreference = 'SilentlyContinue'
        $pw = Invoke-RestMethod -Uri $PortWatchModsUrl -Headers @{ 'User-Agent' = 'vicecore-launcher' } -TimeoutSec 15
        $byRepo = @{}
        $merged = [System.Collections.Generic.List[object]]::new()
        foreach ($m in @($existing)) { $merged.Add($m); if ($m.repo) { $byRepo[$m.repo.ToLower()] = $true } }
        $added = 0
        foreach ($pm in @($pw.mods)) {
            if ($pm.category -eq 'launchers') { continue }
            $r = if ($pm.repo) { [string]$pm.repo } elseif ($pm.gh -and $pm.gh.repo) { [string]$pm.gh.repo } else { '' }
            if (-not $r -or $byRepo.ContainsKey($r.ToLower())) { continue }
            $desc = if ($pm.description) { [string]$pm.description } elseif ($pm.gh -and $pm.gh.description) { [string]$pm.gh.description } else { "Community mod ($r)." }
            $lic  = if ($pm.gh -and $pm.gh.licence) { [string]$pm.gh.licence } else { 'Community' }
            $cat  = switch ([string]$pm.category) { 'hooks'{'hooks'} 'menus'{'menus'} 'graphics'{'graphics'} 'multiplayer'{'multiplayer'} default{'gameplay'} }
            $merged.Add([pscustomobject]@{
                id = [string]$pm.id; name = [string]$pm.name; name_ar = 'إضافة مجتمع جديدة'; name_en = [string]$pm.name
                category = $cat; compat = 'standalone'; repo = $r; license = $lic; tag = ''
                asset_name = ''; download_url = ''; release_url = "https://github.com/$r/releases"
                type_ar = 'إضافة مجتمع'; type_en = 'Community Mod'
                desc_ar = 'إضافة مجتمعية جديدة تم جلبها من دليل المودات.'
                desc_en = $desc
                how_ar = 'متاح عبر صفحة المشروع الرسمية.'
                how_en = 'Available via the official project page.'
            })
            $byRepo[$r.ToLower()] = $true; $added++
        }
        if ($added -gt 0) {
            $payload = [ordered]@{ updated = (Get-Date -Format 'yyyy-MM-dd'); source = 'Community Live Sync'; mods = @($merged) }
            [IO.File]::WriteAllText($ModsCatPath, ($payload | ConvertTo-Json -Depth 6), [Text.UTF8Encoding]::new($false))
        }
        return [pscustomobject]@{ Ok = $true; Added = $added; Mods = @($merged) }
    } catch { return [pscustomobject]@{ Ok = $false; Added = 0; Mods = @($existing); Err = $_.Exception.Message } }
}

function Get-Launch($hw, $s) {
    $e = [ordered]@{}
    $uiLangCode = if ($UiLangToCode.ContainsKey($s.UiLanguage)) { $UiLangToCode[$s.UiLanguage] } else { 'ar' }
    $gameLocMatch = [regex]::Match($s.GameLocale, '\(([A-Za-z]{2}-[A-Za-z]{2})\)')
    $gameLocaleCode = if ($gameLocMatch.Success) { $gameLocMatch.Groups[1].Value } else { 'en-US' }
    $e.LARP_GAME_LOCALE = $gameLocaleCode

    $arabicActive = $false
    if ($s.ArabicMod -eq 'On' -and (Test-Path -LiteralPath $ArabicPack)) {
        $e.LARP_ARABIC_PACK   = $ArabicPack
        $fontPath = Get-ArabicFontFile $s.ArabicFont
        if (Test-Path -LiteralPath $fontPath) { $e.LARP_ARABIC_FONT = $fontPath }
        $e.LARP_ARABIC_MODE   = 'hook'
        $e.LARP_ARABIC_REPORT = Join-Path $LogsDir 'arabic-report.json'
        $e.LARP_GAME_LOCALE   = 'en-US'
        $arabicActive = $true
    }
    if ($s.EnableMods -eq 'Off') { $e.LARP_NO_MODS = '1' } else { $e.LARP_MODS_DIR = $ModsDir }

    $texVal = switch ($s.TextureDetail) { 'Full'{'full'} 'Medium'{'1 level down'} 'Low'{'2 levels down'} default{'default'} }
    $texStr = switch ($s.TexStreaming) {
        'Default' { 'default' }
        'Low'     { 'low' }
        default   { if ($hw.VramGB -ge 12 -or $hw.VramGB -eq 0) { 'default' } else { 'low' } }
    }
    $sharpVal = if ($s.Sharpening -eq 'Off') { 'off' } else { $s.Sharpening }

    $game = [ordered]@{
        language = $uiLangCode; texture_detail = $texVal; texture_quality = 'default'
        texture_streaming_quality = $texStr
        lod_scale = 'default'; grass_lod = 'default'; small_cull_threshold = 'default'; tree_tessellation_enabled = 'default'
        vehicle_hd_count = 'default'; vrs_enabled = 'off'; directional_shadow_quality = 'default'; reflection_quality = 'default'
        global_illumination_quality = 'default'; volumetrics_quality = 'default'; particle_quality = 'default'
        hair_gpu_memory_budget = if ($hw.VramGB -ge 12 -or $hw.VramGB -eq 0) { 'default' } else { 'low' }
        local_shadow_quality = 'default'; shadow_soft_shadows = 'default'; directional_screen_space_shadow_quality = 'default'
        world_height_shadow_quality = 'default'; rt_directional_shadows = 'default'; rt_local_shadows = 'default'
        rt_lod_light_shadows = 'default'; rt_dynamic_shadows = 'default'; bvh_quality = 'default'; shadow_grass_shadows = 'default'
        shadow_long_shadows = 'default'; shadow_particle_shadows = 'default'; shadow_alpha_shadow_quality = 'default'
        shadow_alpha_tinted_shadows = 'default'; ssro_sample_count = 'default'; hair_simulation_quality = 'default'
        water_simulation_quality = 'default'; water_surface_wave_sim_quality = 'default'; damage_models_enabled = 'default'
        vehicle_lod_bias = 'default'; max_tex_upgrades_per_frame = 'default'; imposter_quality = 'default'; tree_quality = 'default'
        decal_quality = 'default'; lighting_quality = 'default'; volumetrics_lighting_quality = 'default'; water_quality = 'default'
        water_lighting_quality = 'default'; water_reflection_res_x = 'default'; water_reflection_res_y = 'default'
        water_reflection_ssr = 'default'; water_tessellation_quality = 'default'; tessellation = 'default'; pom_quality = 'default'
        deepsurface_quality = 'default'; subsurface_scatter_quality = 'default'; fur_display_quality = 'default'
        mirror_quality = 'default'; alpha_transmission = 'default'; map_msaa = 'default'; decoration_resolution_shift = 'default'
        motion_blur = if ($s.MotionBlur -eq 'On') { 'default' } else { 'off' }
        upscaler_sharpening = $sharpVal; manual_mip_bias = 'default'; taa = 'default'
    }

    if ($s.RenderProfile -eq 'Full RT + VRS') {
        $game['vrs_enabled'] = 'on'
    } elseif ($s.RenderProfile -eq 'Smart RT + VRS') {
        $game['vrs_enabled'] = 'on'
        $game['volumetrics_quality'] = 'low'
        $game['volumetrics_lighting_quality'] = 'low'
        $game['rt_local_shadows'] = 'low'
        $game['shadow_soft_shadows'] = 'low'
        $game['rt_dynamic_shadows'] = 'off'
    } elseif ($s.RenderProfile -eq 'Fast RT + VRS') {
        $game['vrs_enabled'] = 'on'
        $game['volumetrics_quality'] = 'low'
        $game['volumetrics_lighting_quality'] = 'low'
        $game['rt_local_shadows'] = 'low'
        $game['shadow_soft_shadows'] = 'low'
        $game['rt_dynamic_shadows'] = 'off'
        $game['reflection_quality'] = 'low'
        $game['shadow_grass_shadows'] = 'off'
        $game['shadow_particle_shadows'] = 'off'
        $game['ssro_sample_count'] = 'low'
    }
    if ($s.DepthOfField -eq 'Off') { $e.LARP_NO_DOF = '1' }

    if ($s.Resolution -ne 'Game') {
        $e.LARP_RESOLUTION = switch ($s.Resolution) { '2160p'{'3840x2160'} '1440p'{'2560x1440'} '1080p'{'1920x1080'} '936p'{'1664x936'} '720p'{'1280x720'} default{'2560x1440'} }
    }
    $modeVal = switch ($s.UpscaleQuality) { 'Native (100%)'{'native'} 'Ultra Quality (77%)'{'ultra quality'} 'Quality (67%)'{'quality'} 'Balanced (58%)'{'balanced'} 'Performance (50%)'{'performance'} default{'balanced'} }
    $wantUp = if ($s.Upscaler -eq 'Auto (Best for GPU)') { Get-BestUpscaler $hw } else { $s.Upscaler }
    $upLabel = 'FSR 3.1'
    if ($wantUp -eq 'NVIDIA DLSS' -and $hw.Vendor -eq 'NVIDIA' -and $hw.DlssSrReady) {
        $e.LARP_DLSS_PRESET = if ($s.DlssPreset -eq 'Auto') { 'M' } else { $s.DlssPreset }
        $upLabel = 'DLSS'
        $game['upscaler'] = 'dlss'; $game['upscaler_mode'] = $modeVal
    } elseif ($wantUp -eq 'Intel XeSS 2 (AI)' -and $hw.XessSrReady) {
        $upLabel = 'XeSS 2'
        $game['upscaler'] = 'xess'; $game['upscaler_mode'] = $modeVal
    } elseif ($wantUp -eq 'AMD FSR 4 (AI)') {
        $e.LARP_FSR_VERSION = '4.1'; $upLabel = 'FSR 4'
        $game['upscaler'] = 'fsr'; $game['upscaler_mode'] = $modeVal
    } elseif ($wantUp -eq 'Native 1:1') {
        $e.LARP_UPSCALER = 'off'; $game['upscaler'] = 'off'; $game['scaling_mode'] = '1/1'; $upLabel = 'Native'
    } else {
        $e.LARP_FSR_VERSION = '3.1'; $upLabel = 'FSR 3.1'
        $game['upscaler'] = 'fsr'; $game['upscaler_mode'] = $modeVal
    }

    $game['frame_rate'] = switch ($s.FrameRate) { 'Uncapped'{'120'} '120'{'120'} '90'{'90'} '60'{'60'} '45'{'45'} '40'{'40'} '30'{'30'} default{'120'} }

    $fgPick = $s.FrameGen
    if (($fgPick -like 'DLSS*') -and ($hw.Vendor -ne 'NVIDIA' -or (-not $hw.DlssFgReady))) { $fgPick = 'FSR 2x Smooth (Async)' }
    if ($fgPick -ne 'Off' -and $game['upscaler'] -notin 'fsr','dlss','xess') {
        $e.Remove('LARP_UPSCALER')
        $e.LARP_FSR_VERSION = '3.1'; $upLabel = 'FSR'
        $game['upscaler'] = 'fsr'; $game['upscaler_mode'] = 'native'
    }
    if ($fgPick -eq 'FSR 2x Smooth (Async)') {
        $e.LARP_FSR_FG_VERSION = '3.1'
        $e.LARP_FSR_FG_PROXY = '0'; $e.LARP_PRESENT_QUEUE = '1'; $e.LARP_FSR_FG_ASYNC = '1'
        $game['frame_generation'] = '2x'; $game['frame_generator'] = 'fsr'
    } elseif ($fgPick -eq 'FSR 2x (Sync)') {
        $e.LARP_FSR_FG_VERSION = '3.1'
        $e.LARP_FSR_FG_PROXY = '0'; $e.LARP_PRESENT_QUEUE = '1'; $e.LARP_FSR_FG_ASYNC = '0'
        $game['frame_generation'] = '2x'; $game['frame_generator'] = 'fsr'
    } elseif ($fgPick -match '^DLSS\s+(?:FG|MFG)\s+([234])x') {
        $mult = "$($Matches[1])x"
        $e.LARP_FSR_FG_PROXY = '0'; $e.LARP_PRESENT_QUEUE = '1'; $e.LARP_FSR_FG_ASYNC = '0'
        $game['frame_generation'] = $mult; $game['frame_generator'] = 'dlss'
    } elseif ($fgPick -eq 'XeSS FG 2x') {
        $e.LARP_XESS_FG = '2'
        $e.LARP_FSR_FG_PROXY = '0'; $e.LARP_PRESENT_QUEUE = '0'; $e.LARP_FSR_FG_ASYNC = '0'
        $game['frame_generation'] = '2x'; $game['frame_generator'] = 'xess'
    } else {
        $e.LARP_FSR_FG_PROXY = '0'; $e.LARP_PRESENT_QUEUE = '0'; $e.LARP_FSR_FG_ASYNC = '0'; $game['frame_generation'] = 'off'
    }
    $e.LARP_EVEN_PACING = if ($s.EvenPacing -eq 'Off' -and $fgPick -eq 'Off') { '0' } else { '1' }

    if ($s.Dlss5 -eq 'On (100%)') {
        $game['neural_rendering'] = 'on'; $game['neural_rendering_scale'] = '100%'
    } elseif ($s.Dlss5 -eq 'On (75%)') {
        $game['neural_rendering'] = 'on'; $game['neural_rendering_scale'] = '75%'
    } elseif ($s.Dlss5 -eq 'On (50%)') {
        $game['neural_rendering'] = 'on'; $game['neural_rendering_scale'] = '50%'
    } else {
        $game['neural_rendering'] = 'off'
    }
    $game['neural_rendering_style'] = ([string]$s.Dlss5Style).ToLower()
    $game['neural_rendering_intensity'] = [string]$s.Dlss5Strength
    if ($s.Dlss5 -ne 'Off' -and $hw.Vendor -eq 'AMD') {
        $stNr = Get-Dlss5NrStatus
        $hw.Dlss5Nr = $stNr
        if ($stNr.DllPath) {
            $e.LARP_DLSS5NR_DLL            = $stNr.DllPath
            $e.LARP_DLSS5NR_ASYNC          = if ($s.Dlss5Mode -eq 'Linear') { '0' } else { '1' }
            $e.DLSS5NR_ARCH_NEURAL         = '0x1B0'
            $e.ZLUDA_NVAPI_GPU_ARCH_NEURAL = '0x1B0'
        } elseif ($stNr.NeuralHubDll) {
            $e.LARP_DLSS_NR_AMD     = '1'
            $e.LARP_DLSS_NR_AMD_DLL = $stNr.NeuralHubDll
        }
    }

    if ($s.DlssgSm86 -eq 'On' -and $hw.Vendor -eq 'NVIDIA' -and $s.OptiScaler -ne 'On') {
        $e.LARP_DLSSG_SM86 = '1'
        foreach ($candRoot in @((Join-Path $Bin 'dlssg_sm86'), (Join-Path $Root 'dlssg_sm86'), (Join-Path $ModsToolDir 'dlssg-for-sm86'), (Join-Path $ModsToolDir 'dlssg_sm86'))) {
            if (Test-Path -LiteralPath $candRoot) {
                $hit = Get-ChildItem -LiteralPath $candRoot -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -in 'version.dll','dlssg_for_sm86.asi','dlssg_sm86.dll' } | Select-Object -First 1
                if ($hit) { $e.LARP_DLSSG_SM86_DLL = $hit.FullName; break }
            }
        }
    }
    if ($s.OptiScaler -eq 'On') {
        $e.LARP_OPTISCALER = '1'
        foreach ($candRoot in @((Join-Path $Bin 'optiscaler'), (Join-Path $Root 'optiscaler'), (Join-Path $ModsToolDir 'optiscaler'))) {
            if (Test-Path -LiteralPath $candRoot) {
                $hit = Get-ChildItem -LiteralPath $candRoot -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -in 'OptiScaler.dll','dxgi.dll','nvngx.dll','winmm.dll','version.dll' } | Select-Object -First 1
                if ($hit) { $e.LARP_OPTISCALER_DLL = $hit.FullName; break }
            }
        }
    }

    $latPick = $s.AntiLag
    if ($latPick -eq 'Auto') {
        if ($hw.Vendor -eq 'NVIDIA' -and $fgPick -notlike 'XeSS*') { $latPick = 'NVIDIA Reflex' }
        elseif ($hw.Vendor -eq 'AMD' -and $fgPick -eq 'Off') { $latPick = 'AMD Anti-Lag 2' }
        else { $latPick = 'Off' }
    }
    $game['reflex'] = 'off'; $game['antilag2'] = 'off'
    if ($fgPick -like 'XeSS*') { $game['reflex'] = 'off' }
    elseif ($latPick -eq 'NVIDIA Reflex' -and $hw.Vendor -eq 'NVIDIA') { $game['reflex'] = 'on' }
    elseif ($latPick -eq 'NVIDIA Reflex Boost' -and $hw.Vendor -eq 'NVIDIA') { $game['reflex'] = 'boost' }
    elseif ($latPick -eq 'AMD Anti-Lag 2' -and $fgPick -eq 'Off') { $game['antilag2'] = 'on' }

    $e.LARP_DISPLAY_MODE = $s.Window.ToLower()
    $e.LARP_VSYNC        = if ($s.VSync -eq 'On') { '1' } else { '0' }
    $e.LARP_TEARING      = if ($s.AllowTearing -eq 'Off') { '0' } else { '1' }
    if ($s.HidePipelineBanner -eq 'On') { $e.LARP_HIDE_PIPELINE_BANNER = '1' }
    if ($s.WeatherFix -eq 'On') { $e.LARP_WEATHER_FIX = '1' }

    $e.LARP_CONTROLS = switch ($s.Controls) { 'Mouse & Keyboard'{'mnk'} 'Controller Only'{'pad'} default{'auto'} }
    $e.LARP_MNK = if ($s.Controls -eq 'Controller Only') { '0' } else { '1' }
    switch ($s.Prompts) { 'Keyboard'{$e.LARP_PROMPTS='keys'} 'PlayStation'{$e.LARP_PROMPTS='playstation'} 'Xbox'{$e.LARP_PROMPTS='xbox'} default{ if ($s.Controls -eq 'Mouse & Keyboard'){$e.LARP_PROMPTS='keys'} } }

    if ($hw.Gen -eq 'RDNA2') { $e.LARP_HEAP_FIRST_LANE = '1'; $e.LARP_MESH_COUNTS = 'exact' }
    if ($s.Overlay -eq 'On') { $e.LARP_PERF_OVERLAY = '1' }

    # Core v1.4.1 Engine Settings (runtime-only toggles)
    # Full Pre-Compile (default): finishes ALL pipelines at the menu before entering gameplay (0 queued in game, rock-solid 1% lows).
    if ($s.PipelineHold -eq 'Fast') {
        $e.LARP_PIPELINE_HOLD = 'drawn'; $e.LARP_KEEP_DRAWN = '1'; $e.LARP_PIPELINE_WAIT_MS = '4'
        $e.LARP_PIPELINE_BACKGROUND_THREADS = '4'
    } else {
        $e.LARP_PIPELINE_HOLD = 'all'; $e.LARP_KEEP_DRAWN = '1'
    }
    $e.LARP_DEFER_LISTS       = '1'
    $e.LARP_REBAR_LOCKFREE    = if ($s.RebarLockFree -eq 'Off') { '0' } else { '1' }
    $e.LARP_WARM_MANIFEST     = switch ($s.WarmManifest) { 'Verify'{'verify'} 'Off'{'0'} default{'1'} }
    $e.LARP_HEAP_PASS_HELPERS = if ($s.HeapPassHelpers -eq 'Off') { '0' } else { '1' }
    if ($s.KeepSrvLayout -eq 'On') { $e.LARP_KEEP_SRV_LAYOUT = '1' }
    if ($s.GuardMeshIndirect -eq 'On') { $e.LARP_GUARD_MESH_INDIRECT = '1' }
    $e.LARP_DISABLE_ECOQOS    = if ($s.DisableEcoQos -eq 'Off') { '0' } else { '1' }
    $e.LARP_RAW_MOUSE_THREAD  = if ($s.RawMouseThread -eq 'Off') { '0' } else { '1' }
    $e.LARP_ECORE_OFFLOAD     = if ($s.ECoreOffload -eq 'Off') { '0' } else { '1' }
    $e.LARP_RECORD_PRIORITY = 'on'; $e.LARP_WINDOW_PRIORITY = '1'
    $e.LARP_CATALOG_MMAP = '1'; $e.LARP_PIPELINE_IDLE_S = '0'; $e.LARP_HEAP_TRIM = '1'
    $e.LARP_ARENA_KEEP = '256'; $e.LARP_DENORMALS = 'flush'; $e.LARP_JOBPOOL_SCALE = '4'
    $e.LARP_OPT_FENCE_WAIT = '1'; $e.LARP_OPT_SKIP_UNTOUCHED_LISTS = '1'; $e.LARP_RESIDENCY_PRIORITY = '1'
    $e.LARP_RESIDENCY_ALIAS_POOL = '1'; $e.LARP_ALIAS_OVERLAP_LIMIT = '1'; $e.LARP_HDR_RT_32BIT = '1'
    $e.LARP_BLAS_FAST_TRACE = '1'; $e.LARP_CORES = 'fast'
    $e.LARP_FG_FLICK_DEG = '14'; $e.LARP_TEXTURE_AT_CACHE = '1'; $e.LARP_SWAPCHAIN_MATCH_OUTPUT = '1'; $e.LARP_DSP_REVERB = '0'
    if ($s.SubrenderWorkers -in '5','6','7','8') { $e.LARP_SUBRENDER_WORKERS = $s.SubrenderWorkers }
    elseif ($hw.Cores -ge 8) { $e.LARP_SUBRENDER_WORKERS = '5' }
    if ($hw.RamGB -le 18 -and $hw.Threads -lt 12) { $e.LARP_PRELOAD_THREADS = 'medium' }
    if ($hw.VramGB -gt 0 -and $hw.VramGB -le 12) { $e.LARP_TEX_BLOCK_MB = '32' }
    if ($hw.VramGB -gt 0 -and $hw.VramGB -lt 12) { $e.LARP_LOAD_RESET = '0' }
    $e.LARP_SHADER_REPLACE = Join-Path $Bin 'shader-replace'

    foreach ($kv in ($s.Extra -split ';')) { if ($kv.Trim() -match '^(LARP_\w+)=(.*)$') { $e[$Matches[1]] = $Matches[2].Trim() } }
    $consoleArg = if ($s.Console -eq 'Series X') { 'series-x' } else { 'series-s' }
    $cmd = @('--console', $consoleArg)
    if ($hw.VramGB -gt 0 -and $hw.VramGB -le 8) { $cmd += @('--stream-budget', '2000') }
    elseif ($hw.VramGB -gt 8 -and $hw.VramGB -le 10) { $cmd += @('--stream-budget', '3200') }

    $resAr = switch ($s.Resolution) { '2160p'{'دقة فائقة جداً'} '1440p'{'دقة فائقة'} '1080p'{'دقة عالية'} '936p'{'دقة متوسطة'} '720p'{'دقة خفيفة'} default{'دقة اللعبة'} }
    $rtAr  = switch ($s.RenderProfile) { 'Smart RT + VRS'{'تتبع أشعة ذكي'} 'Full RT + VRS'{'تتبع أشعة كامل'} 'Fast RT + VRS'{'أداء فائق'} default{'تتبع أشعة أصلي'} }
    $rtEn  = switch ($s.RenderProfile) { 'Smart RT + VRS'{'Smart RT + VRS'} 'Full RT + VRS'{'Full RT + VRS'} 'Fast RT + VRS'{'Fast RT + VRS'} default{'Full RT'} }
    $fgAr  = if ($fgPick -ne 'Off') { ' · مضاعفة الإطارات' } else { '' }
    $nrAr  = if ($s.Dlss5 -ne 'Off') { ' · تصيير عصبي' } else { '' }
    $fpsAr = if ($s.FrameRate -eq 'Uncapped') { 'إطارات مفتوحة' } else { "$($s.FrameRate) إطاراً" }
    $arAr  = if ($arabicActive) { ' · تعريب مفعّل' } else { '' }
    $fgEn  = if ($fgPick -ne 'Off') { " + $fgPick" } else { '' }
    $nrEn  = if ($s.Dlss5 -ne 'Off') { ' + DLSS 5' } else { '' }
    $fpsEn = if ($s.FrameRate -eq 'Uncapped') { 'Uncapped FPS' } else { "$($s.FrameRate) FPS" }
    $arEn  = if ($arabicActive) { ' · Arabic' } else { '' }

    [pscustomobject]@{
        Env = $e; Cmd = $cmd; Game = $game; ArabicActive = $arabicActive
        SummaryAr = "$resAr · $rtAr$fgAr$nrAr · $fpsAr$arAr"
        SummaryEn = "$($s.Resolution) · $upLabel$fgEn$nrEn · $rtEn · $fpsEn$arEn"
    }
}

function Set-GameSettingsIni($game) {
    if (-not $script:TitleId) { return $null }
    $dir = Join-Path $DataDir $script:TitleId; $file = Join-Path $dir 'settings.ini'
    New-Item -ItemType Directory -Force $dir | Out-Null
    $picKeys = @('language','resolution','frame_rate','upscaler','upscaler_mode','upscaler_sharpening','exposure','borderless','frame_generation','frame_generator','neural_rendering','neural_rendering_scale','neural_rendering_style','neural_rendering_intensity','neural_rendering_structure','neural_rendering_tone','neural_rendering_skin','antilag2','reflex','taa','motion_blur','texture_detail','scaling_mode')
    $sections = [ordered]@{ picture = [ordered]@{}; untested = [ordered]@{} }; $cur = 'untested'
    if (Test-Path -LiteralPath $file) {
        foreach ($line in ([IO.File]::ReadAllLines($file))) {
            $trim = $line.Trim()
            if ($trim -match '^\[([^\]]+)\]$') { $cur = $Matches[1].Trim().ToLower(); if (-not $sections.Contains($cur)) { $sections[$cur] = [ordered]@{} } }
            elseif ($trim -match '^([A-Za-z0-9_]+)\s*=\s*(.*)$') {
                $ek = $Matches[1].Trim(); $ev = $Matches[2].Trim()
                $targetSec = if ($ek -in $picKeys) { 'picture' } elseif ($cur -eq 'picture' -and $ek -notin $picKeys) { 'untested' } else { $cur }
                if (-not $sections.Contains($targetSec)) { $sections[$targetSec] = [ordered]@{} }
                $sections[$targetSec][$ek] = $ev
            }
        }
    }
    foreach ($k in $game.Keys) {
        $sec = if ($k -in $picKeys) { 'picture' } else { 'untested' }
        foreach ($sn in @($sections.Keys)) { if ($sn -ne $sec -and $sections[$sn].Contains($k)) { $sections[$sn].Remove($k) } }
        $sections[$sec][$k] = [string]$game[$k]
    }
    foreach ($badKey in @('motion_blur_scale','motion_blur_limit')) { foreach ($sn in @($sections.Keys)) { if ($sections[$sn].Contains($badKey)) { $sections[$sn].Remove($badKey) } } }
    $sb = [Text.StringBuilder]::new()
    foreach ($sn in $sections.Keys) {
        if ($sections[$sn].Count -eq 0) { continue }
        if ($sb.Length -gt 0) { [void]$sb.Append("`r`n") }
        [void]$sb.Append("[$sn]`r`n")
        foreach ($ek in $sections[$sn].Keys) { [void]$sb.Append("$ek = $($sections[$sn][$ek])`r`n") }
    }
    [IO.File]::WriteAllText($file, $sb.ToString(), [Text.UTF8Encoding]::new($false))
    $file
}

function Get-Xess {
    $dir = Join-Path $Bin 'xess'
    if (@('libxess.dll','libxess_fg.dll','libxell.dll' | Where-Object { -not (Test-Path -LiteralPath (Join-Path $dir $_)) }).Count -eq 0) { return $true }
    $tmp = Join-Path $env:TEMP "vicecore-xess-$(Get-Random)"
    try {
        New-Item -ItemType Directory -Force $tmp, $dir | Out-Null
        $zip = Join-Path $tmp 'xess.zip'
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $ProgressPreference = 'SilentlyContinue'
        Invoke-WebRequest -Uri $XessUrl -OutFile $zip -UseBasicParsing -Headers @{ 'User-Agent' = 'vicecore-launcher' } -TimeoutSec 600
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $XessSha) { throw 'XeSS SHA-256 mismatch' }
        Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $tmp 'x') -Force
        foreach ($f in 'libxess.dll','libxess_fg.dll','libxell.dll') { Copy-Item -LiteralPath (Join-Path $tmp "x\bin\$f") $dir -Force }
        $true
    } catch { $false }
    finally { if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue } }
}

function Get-Dlss {
    $dir = Join-Path $Bin 'dlss'
    $srPath = Join-Path $dir 'nvngx_dlss.dll'
    $fgPath = Join-Path $dir 'nvngx_dlssg.dll'
    if ((Test-Path -LiteralPath $srPath) -and (Test-Path -LiteralPath $fgPath)) { return $true }
    $tmp = Join-Path $env:TEMP "vicecore-dlss-$(Get-Random)"
    try {
        New-Item -ItemType Directory -Force $tmp, $dir | Out-Null
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $ProgressPreference = 'SilentlyContinue'
        if (-not (Test-Path -LiteralPath $srPath)) {
            $srTmp = Join-Path $tmp 'nvngx_dlss.dll'
            Invoke-WebRequest -Uri $DlssUrl -OutFile $srTmp -UseBasicParsing -Headers @{ 'User-Agent' = 'vicecore-launcher' } -TimeoutSec 300
            if ((Get-FileHash -LiteralPath $srTmp -Algorithm SHA256).Hash -ne $DlssSha) { throw 'DLSS SHA-256 mismatch' }
            Copy-Item -LiteralPath $srTmp $srPath -Force
        }
        if (-not (Test-Path -LiteralPath $fgPath)) {
            $zip = Join-Path $tmp 'streamline.zip'
            Invoke-WebRequest -Uri $StreamlineUrl -OutFile $zip -UseBasicParsing -Headers @{ 'User-Agent' = 'vicecore-launcher' } -TimeoutSec 600
            if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $StreamlineZipSha) { throw 'Streamline SHA-256 mismatch' }
            Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $tmp 'sl') -Force
            $fgTmp = Join-Path $tmp 'sl\bin\x64\nvngx_dlssg.dll'
            if ((Get-FileHash -LiteralPath $fgTmp -Algorithm SHA256).Hash -ne $DlssgSha) { throw 'DLSSG SHA-256 mismatch' }
            Copy-Item -LiteralPath $fgTmp $fgPath -Force
        }
        $true
    } catch { $false }
    finally { if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue } }
}

function Invoke-AutoHygiene([int]$KeepLogs = 6, [int]$KeepDumps = 2) {
    $removed = 0; $freed = [int64]0
    if (Test-Path -LiteralPath $LogsDir) {
        $runs = @(Get-ChildItem -LiteralPath $LogsDir -Filter 'run-*.log' -File -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending)
        if ($runs.Count -gt $KeepLogs) {
            foreach ($old in ($runs | Select-Object -Skip $KeepLogs)) {
                $stamp = $old.BaseName -replace '^run-',''
                foreach ($f in @($old.FullName, "$($old.FullName).err", (Join-Path $LogsDir "frames-$stamp.csv"), (Join-Path $LogsDir "settings-$stamp.txt"))) {
                    if (Test-Path -LiteralPath $f) { $freed += (Get-Item -LiteralPath $f).Length; Remove-Item -LiteralPath $f -Force -ErrorAction SilentlyContinue; $removed++ }
                }
            }
        }
        $dumps = @(Get-ChildItem -LiteralPath $LogsDir -Filter '*.dmp' -File -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending)
        if ($dumps.Count -gt $KeepDumps) {
            foreach ($d in ($dumps | Select-Object -Skip $KeepDumps)) { $freed += $d.Length; Remove-Item -LiteralPath $d.FullName -Force -ErrorAction SilentlyContinue; $removed++ }
        }
    }
    [pscustomobject]@{ Removed = $removed; FreedMB = [math]::Round($freed / 1MB, 2) }
}

function Get-StorageStats([bool]$computeCacheSize = $false) {
    $savesPath  = if ($script:TitleId) { Join-Path $DataDir "$($script:TitleId)\saves" } else { '' }
    $saveCount  = if ($savesPath -and (Test-Path -LiteralPath $savesPath)) { @(Get-ChildItem -LiteralPath $savesPath -Directory -ErrorAction SilentlyContinue).Count } else { 0 }
    $logCount   = if (Test-Path -LiteralPath $LogsDir) { @(Get-ChildItem -LiteralPath $LogsDir -Filter 'run-*.log' -File -ErrorAction SilentlyContinue).Count } else { 0 }
    $benchCount = if (Test-Path -LiteralPath $LogsDir) { @(Get-ChildItem -LiteralPath $LogsDir -Filter 'benchmark-*.txt' -File -ErrorAction SilentlyContinue).Count } else { 0 }
    $modsOn     = @(Get-InstalledMods | Where-Object { $_.Enabled }).Count
    if ($computeCacheSize) { $script:CachedCacheMB = Get-DirSizeMB $CacheDir }
    [pscustomobject]@{ CacheMB = $script:CachedCacheMB; CacheWarm = Test-CachePresent; SaveCount = $saveCount; LogCount = $logCount; BenchCount = $benchCount; ModsActive = $modsOn }
}

function Start-Game($s, $hw) {
    $isAr = ($s.UiLanguage -eq 'العربية')
    if (-not (Test-Path -LiteralPath $Exe)) {
        Show-Msg $(if ($isAr) { 'ملف التشغيل الأساسي غير موجود.' } else { 'Missing runtime binary: bin\vicecore.exe' }) 'OK' 'Error' $isAr | Out-Null; return
    }
    if (-not $hw.HasDxr) {
        $dxrMsg = if ($isAr) { 'بطاقة الرسوميات قد لا تدعم تتبع الأشعة. هل تريد المتابعة؟' } else { "Your GPU ($($hw.Gpu)) may lack Hardware DXR 1.1. Launch anyway?" }
        if ((Show-Msg $dxrMsg 'YesNo' 'Warning' $isAr) -ne 'Yes') { return }
    }
    if (-not $s.GameDir -or -not (Set-Title $s.GameDir) -or -not (Test-Path -LiteralPath (Join-Path $s.GameDir $script:GameExeName))) {
        Show-Msg $(if ($isAr) { 'يرجى تحديد مجلد ملفات اللعبة أولاً.' } else { 'Please select your game folder (containing MicrosoftGame.Config) first.' }) 'OK' 'Warning' $isAr | Out-Null; return
    }
    $running = @(Get-Process vicecore -ErrorAction SilentlyContinue)
    if ($running) {
        if ((Show-Msg $(if ($isAr) { 'اللعبة تعمل حالياً. هل تريد إعادة التشغيل؟' } else { 'Game is already running. Relaunch?' }) 'YesNo' 'Question' $isAr) -ne 'Yes') { return }
        $running | Stop-Process -Force -ErrorAction SilentlyContinue; $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
    }
    if ($s.AutoHygiene -eq 'On') { [void](Invoke-AutoHygiene 6 2) }

    if ($hw.Vendor -eq 'NVIDIA' -and ($s.Upscaler -in 'Auto (Best for GPU)','NVIDIA DLSS' -or $s.FrameGen -like 'DLSS*') -and ((-not $hw.DlssSrReady) -or (-not $hw.DlssFgReady))) {
        if (Get-Dlss) {
            $hw.DlssSrReady = Test-Path -LiteralPath "$Bin\dlss\nvngx_dlss.dll"
            $hw.DlssFgReady = Test-Path -LiteralPath "$Bin\dlss\nvngx_dlssg.dll"
        }
    }
    if (($s.Upscaler -eq 'Intel XeSS 2 (AI)' -or $s.FrameGen -like 'XeSS*') -and ((-not $hw.XessSrReady) -or (-not $hw.XessFgReady))) {
        if (Get-Xess) {
            $hw.XessSrReady = Test-Path -LiteralPath "$Bin\xess\libxess.dll"
            $hw.XessFgReady = (Test-Path -LiteralPath "$Bin\xess\libxess_fg.dll") -and (Test-Path -LiteralPath "$Bin\xess\libxell.dll")
        }
    }
    $l = Get-Launch $hw $s
    if ($l.Env.Contains('LARP_XESS_FG') -and -not $hw.XessFgReady) {
        $l.Env.Remove('LARP_XESS_FG')
        $l.Env.LARP_FSR_FG_VERSION = '3.1'
        $l.Env.LARP_FSR_FG_PROXY = '0'; $l.Env.LARP_PRESENT_QUEUE = '1'; $l.Env.LARP_FSR_FG_ASYNC = '1'
        $l.Game['frame_generation'] = '2x'; $l.Game['frame_generator'] = 'fsr'
    }

    Ensure-ModsDirs; New-Item -ItemType Directory -Force $CacheDir, $DataDir, $LogsDir | Out-Null
    [void](Set-GameSettingsIni $l.Game)
    Get-ChildItem env: | Where-Object Name -match '^(LARP|JAXE|VICTORY|DLSS5NR)_|ZLUDA_NVAPI_GPU_ARCH_NEURAL' | ForEach-Object { Remove-Item "env:$($_.Name)" }
    $env:LARP_GAME_DIR = $s.GameDir; $env:LARP_CACHE_DIR = $CacheDir; $env:LARP_DATA_DIR = $DataDir
    $env:LARP_FSR_PATH = Join-Path $Bin 'fsr'; $env:LARP_XESS_PATH = Join-Path $Bin 'xess'; $env:LARP_DLSS_PATH = Join-Path $Bin 'dlss'
    foreach ($k in $l.Env.Keys) { Set-Item "env:$k" ([string]$l.Env[$k]) }
    if ($hw.Vendor -eq 'AMD' -and $hw.Dlss5Nr -and $hw.Dlss5Nr.Hip7Bin) {
        $hb = [string]$hw.Dlss5Nr.Hip7Bin
        if (($env:PATH -split ';') -notcontains $hb) { $env:PATH = "$hb;$env:PATH" }
    }

    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'; $log = Join-Path $LogsDir "run-$stamp.log"
    @("version=$Version", "$($hw.Cpu) | $($hw.Cores)C/$($hw.Threads)T | $($hw.RamGB) GB RAM | $($hw.Gpu) ($($hw.Vendor)/$($hw.Gen)) $($hw.VramGB) GB", $l.SummaryEn, "command: $($l.Cmd -join ' ')") +
        ($l.Game.GetEnumerator() | ForEach-Object { "game: $($_.Name) = $($_.Value)" }) +
        (Get-ChildItem env: | Where-Object Name -match '^(LARP|JAXE)_' | Sort-Object Name | ForEach-Object { "$($_.Name)=$(Protect-UserPath $_.Value)" }) |
        Set-Content -LiteralPath (Join-Path $LogsDir "settings-$stamp.txt") -Encoding UTF8

    $args = @('run', "`"$(Join-Path $s.GameDir $script:GameExeName)`"", '--execute') + $l.Cmd + @('--')
    if ($s.SkipIntro -eq 'On') { $args += '-skipToIIS' }
    Start-Process -FilePath $Exe -WorkingDirectory $Root -ArgumentList $args -WindowStyle Hidden -RedirectStandardOutput $log -RedirectStandardError "$log.err" | Out-Null
}

try {
    $hw       = Get-HardwareFast
    $Defaults = Get-OptimalDefaults $hw
    $s        = Load-Settings $hw $Defaults

    if ($NoGui) { Start-Game $s $hw; exit 0 }

# === SPACIOUS VODKA-SHELL ARCHITECTURE · COHESIVE OBSIDIAN SLATE + VICE SUNSET ACCENT ===
# Surface Tokens:
#   Outer Frame / Rail / Footer : #0D0E13 (clean deep obsidian charcoal — zero purple cast)
#   Inset Content Page          : #14161E (elevated slate, hairline edge #222633)
#   Cards / Category Surfaces   : #1B1E28 (border #262A38, 12px radius)
#   Recessed Inputs / Wells     : #11131B (border #232735, 8px radius)
#   Neutral Controls            : #232735 (hover #2E3346)
#   Typography                  : #F4F6FA primary · #B4BBCB secondary · #7E879B hints
#   Single Signature Accent     : ViceSunset (#E84D7B -> #F39C52), dark ink #140B10
[xml]$xaml = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="ViceCore"
        Width="1220" Height="780" MinWidth="1040" MinHeight="660"
        WindowStartupLocation="CenterScreen"
        WindowStyle="None" AllowsTransparency="True" Background="Transparent"
        ResizeMode="CanResizeWithGrip"
        UseLayoutRounding="True" SnapsToDevicePixels="True"
        FontFamily="Segoe UI Variable Text, Segoe UI, Tahoma"
        TextOptions.TextFormattingMode="Ideal"
        TextOptions.TextRenderingMode="ClearType">
  <Window.Resources>
    <LinearGradientBrush x:Key="ViceSunset" StartPoint="0,0" EndPoint="1,0">
      <GradientStop Color="#E84D7B" Offset="0.00"/>
      <GradientStop Color="#F39C52" Offset="1.00"/>
    </LinearGradientBrush>
    <LinearGradientBrush x:Key="ViceSunsetVert" StartPoint="0,0" EndPoint="0,1">
      <GradientStop Color="#E84D7B" Offset="0.00"/>
      <GradientStop Color="#F39C52" Offset="1.00"/>
    </LinearGradientBrush>

    <!-- Titlebar Window Buttons -->
    <Style x:Key="WinBtn" TargetType="Button">
      <Setter Property="Width" Value="42"/><Setter Property="Height" Value="36"/>
      <Setter Property="Background" Value="Transparent"/><Setter Property="Foreground" Value="#8F98AD"/>
      <Setter Property="BorderThickness" Value="0"/><Setter Property="FontSize" Value="12"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="b" Background="{TemplateBinding Background}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Background" Value="#1E222E"/><Setter Property="Foreground" Value="#F4F6FA"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>
    <Style x:Key="WinCloseBtn" TargetType="Button" BasedOn="{StaticResource WinBtn}">
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="b" Background="{TemplateBinding Background}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Background" Value="#D13B4D"/><Setter Property="Foreground" Value="#FFFFFF"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <!-- Neutral Action Button -->
    <Style x:Key="VodkaBtn" TargetType="Button">
      <Setter Property="Height" Value="35"/><Setter Property="Padding" Value="14,0"/>
      <Setter Property="Background" Value="#232735"/><Setter Property="Foreground" Value="#ECEFF6"/>
      <Setter Property="BorderBrush" Value="#2F3447"/><Setter Property="BorderThickness" Value="1"/>
      <Setter Property="FontSize" Value="12.2"/><Setter Property="FontWeight" Value="SemiBold"/>
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="b" Background="{TemplateBinding Background}" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="{TemplateBinding BorderThickness}" CornerRadius="8" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Background" Value="#2D3244"/><Setter TargetName="b" Property="BorderBrush" Value="#3E455C"/></Trigger>
              <Trigger Property="IsPressed" Value="True"><Setter TargetName="b" Property="Opacity" Value="0.86"/></Trigger>
              <Trigger Property="IsEnabled" Value="False"><Setter Property="Opacity" Value="0.42"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <!-- Primary Accent Button -->
    <Style x:Key="AccentBtn" TargetType="Button" BasedOn="{StaticResource VodkaBtn}">
      <Setter Property="Background" Value="{StaticResource ViceSunset}"/>
      <Setter Property="Foreground" Value="#140B10"/>
      <Setter Property="BorderThickness" Value="0"/>
      <Setter Property="FontWeight" Value="Bold"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="b" Background="{TemplateBinding Background}" CornerRadius="8" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Opacity" Value="0.92"/></Trigger>
              <Trigger Property="IsPressed" Value="True"><Setter TargetName="b" Property="Opacity" Value="0.82"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style x:Key="GhostLinkBtn" TargetType="Button">
      <Setter Property="Background" Value="Transparent"/><Setter Property="Foreground" Value="#F39C52"/>
      <Setter Property="BorderThickness" Value="0"/><Setter Property="Padding" Value="10,4"/>
      <Setter Property="FontSize" Value="12.2"/><Setter Property="FontWeight" Value="SemiBold"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="b" Background="{TemplateBinding Background}" CornerRadius="7" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Background" Value="#242838"/><Setter Property="Foreground" Value="#FFB876"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <!-- Sidebar Rail Navigation Item -->
    <Style x:Key="RailNavBtn" TargetType="Button">
      <Setter Property="Height" Value="44"/><Setter Property="Padding" Value="13,0"/>
      <Setter Property="Background" Value="Transparent"/><Setter Property="Foreground" Value="#96A0B5"/>
      <Setter Property="BorderThickness" Value="0"/><Setter Property="FontSize" Value="13.8"/><Setter Property="FontWeight" Value="SemiBold"/>
      <Setter Property="HorizontalContentAlignment" Value="Stretch"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Margin" Value="0,0,0,4"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="b" Background="{TemplateBinding Background}" CornerRadius="9" Padding="{TemplateBinding Padding}">
              <ContentPresenter VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Background" Value="#181B24"/><Setter Property="Foreground" Value="#F4F6FA"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <!-- Segmented Filter / Mode Pill Button -->
    <Style x:Key="SegBtn" TargetType="Button">
      <Setter Property="Height" Value="32"/><Setter Property="Padding" Value="13,0"/>
      <Setter Property="Background" Value="Transparent"/><Setter Property="Foreground" Value="#9EA7BC"/>
      <Setter Property="BorderThickness" Value="0"/><Setter Property="FontSize" Value="12.2"/><Setter Property="FontWeight" Value="SemiBold"/>
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="b" Background="{TemplateBinding Background}" CornerRadius="7" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter Property="Foreground" Value="#F4F6FA"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <!-- Live Fact Pill Button -->
    <Style x:Key="FactPillBtn" TargetType="Button">
      <Setter Property="Height" Value="31"/><Setter Property="Padding" Value="12,0"/>
      <Setter Property="Background" Value="#1B1E28"/><Setter Property="Foreground" Value="#D6DCE8"/>
      <Setter Property="BorderBrush" Value="#262A38"/><Setter Property="BorderThickness" Value="1"/>
      <Setter Property="FontSize" Value="11.8"/><Setter Property="FontWeight" Value="SemiBold"/>
      <Setter Property="Cursor" Value="Hand"/><Setter Property="Margin" Value="0,0,8,0"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="b" Background="{TemplateBinding Background}" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="{TemplateBinding BorderThickness}" CornerRadius="8" Padding="{TemplateBinding Padding}">
              <ContentPresenter VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Background" Value="#242836"/><Setter TargetName="b" Property="BorderBrush" Value="#3A4056"/><Setter Property="Foreground" Value="#FFFFFF"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <!-- Hero Carousel Pill Button -->
    <Style x:Key="SlidePillBtn" TargetType="Button">
      <Setter Property="Background" Value="#9911131B"/><Setter Property="Foreground" Value="#DCE1EC"/>
      <Setter Property="BorderThickness" Value="0"/><Setter Property="Padding" Value="9,3"/>
      <Setter Property="FontSize" Value="11"/><Setter Property="FontWeight" Value="SemiBold"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="sb" Background="{TemplateBinding Background}" CornerRadius="6" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="sb" Property="Background" Value="#CC2A2F42"/><Setter Property="Foreground" Value="#FFFFFF"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <!-- Sleek Pill Toggle Switch -->
    <Style x:Key="ToggleSwitch" TargetType="CheckBox">
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="VerticalAlignment" Value="Center"/>
      <Setter Property="Foreground" Value="#F4F6FA"/>
      <Setter Property="FontSize" Value="12.2"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="CheckBox">
            <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
              <Border x:Name="track" Width="44" Height="24" CornerRadius="12" Background="#292E3E" VerticalAlignment="Center">
                <Ellipse x:Name="knob" Width="18" Height="18" Fill="#9EA7BC" HorizontalAlignment="Left" Margin="3,0,3,0"/>
              </Border>
              <ContentPresenter Margin="8,0,0,0" VerticalAlignment="Center"/>
            </StackPanel>
            <ControlTemplate.Triggers>
              <Trigger Property="IsChecked" Value="True">
                <Setter TargetName="track" Property="Background" Value="{StaticResource ViceSunset}"/>
                <Setter TargetName="knob" Property="HorizontalAlignment" Value="Right"/>
                <Setter TargetName="knob" Property="Fill" Value="#140B10"/>
              </Trigger>
              <Trigger Property="IsEnabled" Value="False"><Setter Property="Opacity" Value="0.42"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <!-- Styled CheckBox (Cohesive Slate + Sunset Checkmark) -->
    <Style TargetType="CheckBox">
      <Setter Property="Foreground" Value="#E2E7F0"/><Setter Property="FontSize" Value="12"/><Setter Property="VerticalContentAlignment" Value="Center"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="CheckBox">
            <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
              <Border x:Name="cbx" Width="17" Height="17" CornerRadius="5" Background="#11131B" BorderBrush="#3A4157" BorderThickness="1.3" Margin="0,0,7,0" VerticalAlignment="Center">
                <Path x:Name="chkMark" Data="M 3,8.5 L 6.5,12 L 13,4.5" Stroke="#140B10" StrokeThickness="2.2" StrokeStartLineCap="Round" StrokeEndLineCap="Round" Visibility="Collapsed"/>
              </Border>
              <ContentPresenter VerticalAlignment="Center"/>
            </StackPanel>
            <ControlTemplate.Triggers>
              <Trigger Property="IsChecked" Value="True">
                <Setter TargetName="cbx" Property="Background" Value="{StaticResource ViceSunset}"/>
                <Setter TargetName="cbx" Property="BorderBrush" Value="Transparent"/>
                <Setter TargetName="chkMark" Property="Visibility" Value="Visible"/>
              </Trigger>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="cbx" Property="BorderBrush" Value="#E84D7B"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <!-- Clean Filled ComboBox -->
    <Style TargetType="ComboBoxItem">
      <Setter Property="Background" Value="#171A24"/><Setter Property="Foreground" Value="#E6EAF2"/>
      <Setter Property="Padding" Value="12,8"/><Setter Property="FontSize" Value="12"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="ComboBoxItem">
            <Border x:Name="bd" Background="{TemplateBinding Background}" Padding="{TemplateBinding Padding}"><ContentPresenter/></Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsHighlighted" Value="True"><Setter TargetName="bd" Property="Background" Value="#252A3A"/><Setter Property="Foreground" Value="#FFFFFF"/></Trigger>
              <Trigger Property="IsSelected" Value="True"><Setter TargetName="bd" Property="Background" Value="#2F2230"/><Setter Property="Foreground" Value="#F39C52"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style TargetType="ComboBox">
      <Setter Property="Height" Value="34"/><Setter Property="FontSize" Value="12"/>
      <Setter Property="Foreground" Value="#F0F3F8"/><Setter Property="Background" Value="#232735"/>
      <Setter Property="BorderThickness" Value="0"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="ComboBox">
            <Grid>
              <ToggleButton Focusable="False" ClickMode="Press" IsChecked="{Binding IsDropDownOpen, Mode=TwoWay, RelativeSource={RelativeSource TemplatedParent}}">
                <ToggleButton.Template>
                  <ControlTemplate TargetType="ToggleButton">
                    <Border x:Name="bd" Background="#232735" BorderBrush="#2F3548" BorderThickness="1" CornerRadius="8">
                      <Grid>
                        <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="26"/></Grid.ColumnDefinitions>
                        <Path Grid.Column="1" HorizontalAlignment="Center" VerticalAlignment="Center" Data="M 0 0 L 4.5 4.5 L 9 0 Z" Fill="#A9B2C6"/>
                      </Grid>
                    </Border>
                    <ControlTemplate.Triggers><Trigger Property="IsMouseOver" Value="True"><Setter TargetName="bd" Property="Background" Value="#2D3244"/><Setter TargetName="bd" Property="BorderBrush" Value="#434B66"/></Trigger></ControlTemplate.Triggers>
                  </ControlTemplate>
                </ToggleButton.Template>
              </ToggleButton>
              <ContentPresenter IsHitTestVisible="False" Content="{TemplateBinding SelectionBoxItem}" ContentTemplate="{TemplateBinding SelectionBoxItemTemplate}" Margin="11,0,28,0" VerticalAlignment="Center"/>
              <Popup IsOpen="{TemplateBinding IsDropDownOpen}" Placement="Bottom" AllowsTransparency="True" Focusable="False" PopupAnimation="Fade">
                <Border Background="#171A24" BorderBrush="#363C50" BorderThickness="1" CornerRadius="8" Margin="0,4,0,0" MinWidth="{TemplateBinding ActualWidth}" MaxHeight="270">
                  <ScrollViewer VerticalScrollBarVisibility="Auto"><StackPanel IsItemsHost="True"/></ScrollViewer>
                </Border>
              </Popup>
            </Grid>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <!-- Recessed TextBox -->
    <Style x:Key="VodkaInput" TargetType="TextBox">
      <Setter Property="Height" Value="35"/><Setter Property="Background" Value="#11131B"/>
      <Setter Property="Foreground" Value="#F0F3F8"/><Setter Property="CaretBrush" Value="#F39C52"/>
      <Setter Property="BorderBrush" Value="#262B3A"/><Setter Property="BorderThickness" Value="1"/><Setter Property="Padding" Value="12,0"/>
      <Setter Property="VerticalContentAlignment" Value="Center"/><Setter Property="FontSize" Value="12"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="TextBox">
            <Border x:Name="ib" Background="{TemplateBinding Background}" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="{TemplateBinding BorderThickness}" CornerRadius="8" Padding="{TemplateBinding Padding}">
              <ScrollViewer x:Name="PART_ContentHost" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsKeyboardFocused" Value="True"><Setter TargetName="ib" Property="BorderBrush" Value="#E84D7B"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style TargetType="ListBoxItem">
      <Setter Property="Background" Value="Transparent"/><Setter Property="Foreground" Value="#F0F3F8"/>
      <Setter Property="Padding" Value="12,9"/><Setter Property="Margin" Value="0,0,0,6"/><Setter Property="HorizontalContentAlignment" Value="Stretch"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="ListBoxItem">
            <Border x:Name="bd" Background="#161922" BorderBrush="#232735" BorderThickness="1" CornerRadius="9" Padding="{TemplateBinding Padding}">
              <ContentPresenter/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="bd" Property="Background" Value="#202433"/><Setter TargetName="bd" Property="BorderBrush" Value="#32384C"/></Trigger>
              <Trigger Property="IsSelected" Value="True"><Setter TargetName="bd" Property="Background" Value="#261D28"/><Setter TargetName="bd" Property="BorderBrush" Value="#E84D7B"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style TargetType="ScrollBar">
      <Setter Property="Width" Value="7"/><Setter Property="MinWidth" Value="7"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="ScrollBar">
            <Border Background="Transparent" Margin="2,0,0,0">
              <Track x:Name="PART_Track" IsDirectionReversed="True">
                <Track.Thumb>
                  <Thumb Cursor="Hand">
                    <Thumb.Template>
                      <ControlTemplate TargetType="Thumb">
                        <Border x:Name="tb" Background="#3A4054" CornerRadius="3.5"/>
                        <ControlTemplate.Triggers><Trigger Property="IsMouseOver" Value="True"><Setter TargetName="tb" Property="Background" Value="#E84D7B"/></Trigger></ControlTemplate.Triggers>
                      </ControlTemplate>
                    </Thumb.Template>
                  </Thumb>
                </Track.Thumb>
              </Track>
            </Border>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>
  </Window.Resources>

  <!-- OUTER MATTE OBSIDIAN FRAME -->
  <Border x:Name="RootShell" Background="#0D0E13" BorderBrush="#262A38" BorderThickness="1" CornerRadius="13">
    <Grid x:Name="RootClipHost">
      <Grid x:Name="MainGrid">
        <Grid.RowDefinitions>
          <RowDefinition Height="36"/>
          <RowDefinition Height="*"/>
          <RowDefinition Height="76"/>
        </Grid.RowDefinitions>

        <!-- ROW 0: MINIMAL 36PX TITLEBAR -->
        <Grid x:Name="DragBar" Grid.Row="0" Background="#0D0E13">
          <Grid.ColumnDefinitions>
            <ColumnDefinition Width="*"/>
            <ColumnDefinition Width="Auto"/>
          </Grid.ColumnDefinitions>
          <StackPanel Grid.Column="1" Orientation="Horizontal" VerticalAlignment="Center">
            <ComboBox x:Name="CbUiLanguage" Width="116" Height="26" FontSize="11.2" Margin="0,0,10,0"/>
            <Button x:Name="BtnMin"   Content="—" Style="{StaticResource WinBtn}"/>
            <Button x:Name="BtnMax"   Content="▢" Style="{StaticResource WinBtn}" FontSize="11"/>
            <Button x:Name="BtnClose" Content="✕" Style="{StaticResource WinCloseBtn}"/>
          </StackPanel>
        </Grid>

        <!-- ROW 1: 228PX SIDEBAR RAIL + SPACIOUS INSET CONTENT PAGE -->
        <Grid Grid.Row="1">
          <Grid.ColumnDefinitions>
            <ColumnDefinition Width="228"/>
            <ColumnDefinition Width="*"/>
          </Grid.ColumnDefinitions>

          <!-- SIDEBAR RAIL -->
          <Grid Grid.Column="0" Background="#0D0E13" Margin="14,6,14,14">
            <Grid.RowDefinitions>
              <RowDefinition Height="Auto"/>
              <RowDefinition Height="*"/>
              <RowDefinition Height="Auto"/>
            </Grid.RowDefinitions>

            <!-- CRISP 256x256 BRAND EMBLEM + ITALIC WORDMARK + VERSION BADGE -->
            <StackPanel Grid.Row="0" Margin="6,4,6,26">
              <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                <Border Width="40" Height="40" CornerRadius="10" Background="#161822" BorderBrush="#2E3345" BorderThickness="1" Margin="0,0,11,0">
                  <Grid x:Name="TopIconClip">
                    <Image x:Name="ImgTopIcon" Width="38" Height="38" Stretch="UniformToFill" RenderOptions.BitmapScalingMode="HighQuality" SnapsToDevicePixels="True" UseLayoutRounding="True"/>
                  </Grid>
                </Border>
                <StackPanel VerticalAlignment="Center">
                  <TextBlock x:Name="TxtBrand" Text="VICECORE" FontFamily="Segoe UI Variable Display, Segoe UI" FontSize="23" FontWeight="Black" FontStyle="Italic" Foreground="#F4F6FA" LineHeight="24"/>
                  <Border HorizontalAlignment="Left" Background="{StaticResource ViceSunset}" CornerRadius="4" Padding="7,1.5" Margin="0,4,0,0">
                    <TextBlock x:Name="TxtVersionPill" Text="v1.4.1" FontSize="10" FontWeight="Black" Foreground="#140B10"/>
                  </Border>
                </StackPanel>
              </StackPanel>
            </StackPanel>

            <!-- VERTICAL NAVIGATION -->
            <StackPanel Grid.Row="1">
              <Button x:Name="BtnNavPlay" Style="{StaticResource RailNavBtn}">
                <Grid>
                  <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                    <Border x:Name="IndNavPlay" Width="3" Height="18" CornerRadius="1.5" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0" Visibility="Visible"/>
                    <TextBlock Text="▶" FontSize="11.5" Foreground="#F39C52" Width="22" VerticalAlignment="Center"/>
                    <TextBlock x:Name="LblNavPlay" Text="Play" VerticalAlignment="Center"/>
                  </StackPanel>
                </Grid>
              </Button>
              <Button x:Name="BtnNavSettings" Style="{StaticResource RailNavBtn}">
                <Grid>
                  <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                    <Border x:Name="IndNavSettings" Width="3" Height="18" CornerRadius="1.5" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0" Visibility="Hidden"/>
                    <TextBlock Text="⚙" FontSize="14" Foreground="#8F98AD" Width="22" VerticalAlignment="Center"/>
                    <TextBlock x:Name="LblNavSettings" Text="Settings" VerticalAlignment="Center"/>
                  </StackPanel>
                </Grid>
              </Button>
              <Button x:Name="BtnNavMods" Style="{StaticResource RailNavBtn}">
                <Grid>
                  <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                    <Border x:Name="IndNavMods" Width="3" Height="18" CornerRadius="1.5" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0" Visibility="Hidden"/>
                    <TextBlock Text="❖" FontSize="13.5" Foreground="#8F98AD" Width="22" VerticalAlignment="Center"/>
                    <TextBlock x:Name="LblNavMods" Text="Mods" VerticalAlignment="Center"/>
                  </StackPanel>
                  <Border HorizontalAlignment="Right" VerticalAlignment="Center" Background="{StaticResource ViceSunset}" CornerRadius="9" Padding="7,1">
                    <TextBlock x:Name="TxtNavModsPill" Text="75" FontSize="10.2" FontWeight="Black" Foreground="#140B10"/>
                  </Border>
                </Grid>
              </Button>
              <Button x:Name="BtnNavSystem" Style="{StaticResource RailNavBtn}">
                <Grid>
                  <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                    <Border x:Name="IndNavSystem" Width="3" Height="18" CornerRadius="1.5" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0" Visibility="Hidden"/>
                    <TextBlock Text="◈" FontSize="13.5" Foreground="#8F98AD" Width="22" VerticalAlignment="Center"/>
                    <TextBlock x:Name="LblNavSystem" Text="System" VerticalAlignment="Center"/>
                  </StackPanel>
                </Grid>
              </Button>
            </StackPanel>

            <!-- RAIL BOTTOM UTILITY CARDS -->
            <StackPanel Grid.Row="2">
              <Button x:Name="BtnRailShortcut" Style="{StaticResource VodkaBtn}" Height="40" Background="#191C26" BorderBrush="#282D3D" HorizontalContentAlignment="Stretch" Padding="12,0" Margin="0,0,0,8">
                <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                  <TextBlock Text="✦" FontSize="12" Foreground="#F39C52" Margin="0,0,8,0" VerticalAlignment="Center"/>
                  <TextBlock x:Name="LblRailShortcut" Text="Desktop Shortcut" FontSize="11.8" FontWeight="Bold" Foreground="#ECEFF6" VerticalAlignment="Center"/>
                </StackPanel>
              </Button>
              <Border x:Name="CardRailPc" Background="#171A24" BorderBrush="#252938" BorderThickness="1" CornerRadius="10" Padding="12,10" Cursor="Hand">
                <StackPanel>
                  <Grid>
                    <TextBlock x:Name="TxtRailGpu" Text="RX 6700 XT" FontSize="12" FontWeight="Bold" Foreground="#F4F6FA" TextTrimming="CharacterEllipsis"/>
                    <TextBlock x:Name="TxtRailScore" HorizontalAlignment="Right" Text="70%" FontSize="11.5" FontWeight="Black" Foreground="#F39C52"/>
                  </Grid>
                  <TextBlock x:Name="TxtRailSub" Text="12 GB · Ready" FontSize="10.8" Foreground="#8F98AD" Margin="0,3,0,0" TextTrimming="CharacterEllipsis"/>
                </StackPanel>
              </Border>
            </StackPanel>
          </Grid>

          <!-- SPACIOUS INSET CONTENT PAGE -->
          <Border x:Name="ContentPageBorder" Grid.Column="1" Background="#14161E" BorderBrush="#232735" BorderThickness="1,1,0,0" CornerRadius="14,0,0,0">
            <Grid Margin="28,18,28,14">
              <Grid.RowDefinitions>
                <RowDefinition Height="Auto"/>
                <RowDefinition Height="*"/>
              </Grid.RowDefinitions>

              <!-- PAGE HEADER -->
              <Grid Grid.Row="0" Margin="0,0,0,14">
                <Grid.ColumnDefinitions>
                  <ColumnDefinition Width="*"/>
                  <ColumnDefinition Width="Auto"/>
                </Grid.ColumnDefinitions>
                <StackPanel Grid.Column="0">
                  <TextBlock x:Name="TxtPageTitle" Text="Ready to play" FontFamily="Segoe UI Variable Display, Segoe UI" FontSize="25" FontWeight="ExtraBold" Foreground="#F4F6FA"/>
                  <TextBlock x:Name="TxtPageSub" Text="" FontSize="12.2" Foreground="#8F98AD" Margin="0,3,0,0"/>
                </StackPanel>
                <Button x:Name="BtnPageAction" Grid.Column="1" Content="" Style="{StaticResource VodkaBtn}" VerticalAlignment="Center" Visibility="Collapsed"/>
              </Grid>

              <!-- ==================== PAGE 1: PLAY (FULL 16:9 UNCROPPED ARTWORK · ZERO NAV BAR · DLSS 5 OPTION) ==================== -->
              <ScrollViewer x:Name="ViewPlay" Grid.Row="1" VerticalScrollBarVisibility="Auto">
                <StackPanel Margin="0,0,8,10">

                  <!-- TOP HERO ROW: EXACT 16:9 FULL-FRAME ARTWORK (560x315, 0% CROP, NO NAV BAR) + COMPANION STATUS/VRAM/PRESET CARD -->
                  <Grid Margin="0,0,0,14">
                    <Grid.ColumnDefinitions>
                      <ColumnDefinition Width="560"/>
                      <ColumnDefinition Width="14"/>
                      <ColumnDefinition Width="*"/>
                    </Grid.ColumnDefinitions>

                    <!-- PURE UNOBSTRUCTED 16:9 OFFICIAL ARTWORK FRAME (CLICK TO STEP, AUTO-CROSSFADES SMOOTHLY) -->
                    <Border x:Name="HeroCard" Grid.Column="0" Width="560" Height="315" CornerRadius="14" Background="#0F1118" BorderBrush="#2A3042" BorderThickness="1" ClipToBounds="True" Cursor="Hand">
                      <Grid x:Name="HeroClipHost">
                        <Grid x:Name="FullArtStage" FlowDirection="LeftToRight" IsHitTestVisible="False">
                          <Image x:Name="ImgSlideA" Stretch="UniformToFill" HorizontalAlignment="Center" VerticalAlignment="Center" RenderOptions.BitmapScalingMode="HighQuality" Opacity="1"/>
                          <Image x:Name="ImgSlideB" Stretch="UniformToFill" HorizontalAlignment="Center" VerticalAlignment="Center" RenderOptions.BitmapScalingMode="HighQuality" Opacity="0"/>
                        </Grid>
                        <!-- Crisp official logo cleanly placed in the top-left corner — zero bar blocking the art -->
                        <Image x:Name="ImgHeroLogo" Height="44" HorizontalAlignment="Left" VerticalAlignment="Top" Margin="14,12,0,0" Stretch="Uniform" RenderOptions.BitmapScalingMode="HighQuality" IsHitTestVisible="False">
                          <Image.Effect>
                            <DropShadowEffect Color="#000000" BlurRadius="14" ShadowDepth="2" Opacity="0.72"/>
                          </Image.Effect>
                        </Image>
                        <!-- Whisper-thin 2.5px auto-crossfade progress line flush at bottom edge -->
                        <Border VerticalAlignment="Bottom" Height="2.5" Background="#24000000" IsHitTestVisible="False">
                          <Border x:Name="AutoProgressBar" HorizontalAlignment="Left" Width="0" Background="{StaticResource ViceSunset}"/>
                        </Border>
                      </Grid>
                    </Border>

                    <!-- COMPANION CARD (315px TALL): LIVE STATUS + APPROX VRAM FIT + QUICK PRESETS -->
                    <Border Grid.Column="2" Height="315" Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="14" Padding="15,13">
                      <Grid>
                        <Grid.RowDefinitions>
                          <RowDefinition Height="Auto"/>
                          <RowDefinition Height="Auto"/>
                          <RowDefinition Height="*"/>
                        </Grid.RowDefinitions>

                        <!-- 4 COMPACT CLICKABLE LIVE STATUS PILLS (2x2 GRID) -->
                        <Grid Grid.Row="0" Margin="0,0,0,10">
                          <Grid.RowDefinitions><RowDefinition Height="Auto"/><RowDefinition Height="6"/><RowDefinition Height="Auto"/></Grid.RowDefinitions>
                          <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="6"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
                          <Button x:Name="BtnFactGame" Grid.Row="0" Grid.Column="0" Style="{StaticResource FactPillBtn}" Height="29" Margin="0" Padding="9,0" HorizontalContentAlignment="Stretch">
                            <StackPanel Orientation="Horizontal">
                              <Ellipse x:Name="DotFactGame" Width="7" Height="7" Fill="#F39C52" Margin="0,0,6,0" VerticalAlignment="Center"/>
                              <TextBlock x:Name="TxtFactGame" Text="Game folder" FontSize="11.2" VerticalAlignment="Center" TextTrimming="CharacterEllipsis"/>
                            </StackPanel>
                          </Button>
                          <Button x:Name="BtnFactRuntimes" Grid.Row="0" Grid.Column="2" Style="{StaticResource FactPillBtn}" Height="29" Margin="0" Padding="9,0" HorizontalContentAlignment="Stretch">
                            <StackPanel Orientation="Horizontal">
                              <Ellipse x:Name="DotFactRuntimes" Width="7" Height="7" Fill="#34D399" Margin="0,0,6,0" VerticalAlignment="Center"/>
                              <TextBlock x:Name="TxtFactRuntimes" Text="Runtimes" FontSize="11.2" VerticalAlignment="Center" TextTrimming="CharacterEllipsis"/>
                            </StackPanel>
                          </Button>
                          <Button x:Name="BtnFactShaders" Grid.Row="2" Grid.Column="0" Style="{StaticResource FactPillBtn}" Height="29" Margin="0" Padding="9,0" HorizontalContentAlignment="Stretch">
                            <StackPanel Orientation="Horizontal">
                              <Ellipse x:Name="DotFactShaders" Width="7" Height="7" Fill="#34D399" Margin="0,0,6,0" VerticalAlignment="Center"/>
                              <TextBlock x:Name="TxtFactShaders" Text="Shaders" FontSize="11.2" VerticalAlignment="Center" TextTrimming="CharacterEllipsis"/>
                            </StackPanel>
                          </Button>
                          <Button x:Name="BtnFactArabic" Grid.Row="2" Grid.Column="2" Style="{StaticResource FactPillBtn}" Height="29" Margin="0" Padding="9,0" HorizontalContentAlignment="Stretch">
                            <StackPanel Orientation="Horizontal">
                              <Ellipse x:Name="DotFactArabic" Width="7" Height="7" Fill="#34D399" Margin="0,0,6,0" VerticalAlignment="Center"/>
                              <TextBlock x:Name="TxtFactArabic" Text="Arabic" FontSize="11.2" VerticalAlignment="Center" TextTrimming="CharacterEllipsis"/>
                            </StackPanel>
                          </Button>
                        </Grid>

                        <!-- LIVE APPROXIMATE VRAM FIT BAR -->
                        <Border Grid.Row="1" Background="#13151D" BorderBrush="#242836" BorderThickness="1" CornerRadius="10" Padding="11,9" Margin="0,0,0,10">
                          <StackPanel>
                            <Grid Margin="0,0,0,6">
                              <TextBlock x:Name="LblVramFit" Text="Approx. VRAM fit" FontSize="11.6" FontWeight="Bold" Foreground="#F4F6FA"/>
                              <TextBlock x:Name="TxtVramUsage" HorizontalAlignment="Right" Text="6.4 / 10.6 GB" FontSize="11.2" FontWeight="SemiBold" Foreground="#34D399"/>
                            </Grid>
                            <Grid x:Name="VramTrackGrid" Height="8" Margin="0,0,0,6">
                              <Border Background="#252A3A" CornerRadius="4"/>
                              <StackPanel x:Name="VramBarStack" Orientation="Horizontal" ClipToBounds="True">
                                <Border x:Name="BarVramBase"  Height="8" Width="120" Background="#E84D7B"/>
                                <Border x:Name="BarVramRes"   Height="8" Width="24"  Background="#EF7568"/>
                                <Border x:Name="BarVramExtra" Height="8" Width="32"  Background="#F39C52"/>
                              </StackPanel>
                              <Border x:Name="VramLimitTick" Width="2" Height="11" Background="#F4F6FA" HorizontalAlignment="Left" VerticalAlignment="Center" Margin="220,0,0,0"/>
                            </Grid>
                            <WrapPanel Margin="0,0,0,4">
                              <StackPanel Orientation="Horizontal" Margin="0,0,9,0">
                                <Border Width="7" Height="7" CornerRadius="2" Background="#E84D7B" Margin="0,0,4,0" VerticalAlignment="Center"/>
                                <TextBlock x:Name="TxtLegBase" Text="Base" FontSize="10.2" Foreground="#9EA7BC"/>
                              </StackPanel>
                              <StackPanel Orientation="Horizontal" Margin="0,0,9,0">
                                <Border Width="7" Height="7" CornerRadius="2" Background="#EF7568" Margin="0,0,4,0" VerticalAlignment="Center"/>
                                <TextBlock x:Name="TxtLegRes" Text="Res" FontSize="10.2" Foreground="#9EA7BC"/>
                              </StackPanel>
                              <StackPanel Orientation="Horizontal">
                                <Border Width="7" Height="7" CornerRadius="2" Background="#F39C52" Margin="0,0,4,0" VerticalAlignment="Center"/>
                                <TextBlock x:Name="TxtLegExtra" Text="Features" FontSize="10.2" Foreground="#9EA7BC"/>
                              </StackPanel>
                            </WrapPanel>
                            <Grid>
                              <TextBlock x:Name="TxtVramHint" Text="" FontSize="10.6" FontWeight="SemiBold" Foreground="#34D399" VerticalAlignment="Center"/>
                              <StackPanel HorizontalAlignment="Right" Orientation="Horizontal">
                                <Button x:Name="BtnTrimFit" Content="Trim to fit" Style="{StaticResource GhostLinkBtn}" Padding="6,1" FontSize="10.6" Visibility="Collapsed"/>
                                <Button x:Name="BtnUndoFit" Content="Undo" Style="{StaticResource GhostLinkBtn}" Padding="6,1" FontSize="10.6" Visibility="Collapsed"/>
                              </StackPanel>
                            </Grid>
                          </StackPanel>
                        </Border>

                        <!-- QUICK PRESET 2x2 GRID -->
                        <StackPanel Grid.Row="2" VerticalAlignment="Bottom">
                          <Grid Margin="0,0,0,6">
                            <TextBlock x:Name="LblQuickPreset" Text="Preset" FontSize="12.2" FontWeight="Bold" Foreground="#F4F6FA"/>
                            <Button x:Name="BtnAllSettings" HorizontalAlignment="Right" Content="All settings →" Style="{StaticResource GhostLinkBtn}" Padding="6,1" FontSize="11.2"/>
                          </Grid>
                          <Border Background="#11131B" BorderBrush="#232735" BorderThickness="1" CornerRadius="9" Padding="3">
                            <Grid>
                              <Grid.RowDefinitions><RowDefinition Height="Auto"/><RowDefinition Height="3"/><RowDefinition Height="Auto"/></Grid.RowDefinitions>
                              <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="3"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
                              <Button x:Name="BtnPreset1"      Grid.Row="0" Grid.Column="0" Content="Balanced"        Style="{StaticResource SegBtn}" Height="29" Padding="6,0" FontSize="11.5"/>
                              <Button x:Name="BtnPresetPerf"   Grid.Row="0" Grid.Column="2" Content="Performance"     Style="{StaticResource SegBtn}" Height="29" Padding="6,0" FontSize="11.5"/>
                              <Button x:Name="BtnPreset2"      Grid.Row="2" Grid.Column="0" Content="Ultra Smooth 2x" Style="{StaticResource SegBtn}" Height="29" Padding="6,0" FontSize="11.5"/>
                              <Button x:Name="BtnPresetCustom" Grid.Row="2" Grid.Column="2" Content="Custom"          Style="{StaticResource SegBtn}" Height="29" Padding="6,0" FontSize="11.5"/>
                            </Grid>
                          </Border>
                          <TextBlock x:Name="HintQuickPreset" Text="" FontSize="10.4" Foreground="#7E879B" Margin="2,5,2,0" TextTrimming="CharacterEllipsis"/>
                        </StackPanel>
                      </Grid>
                    </Border>
                  </Grid>

                  <!-- GAME FOLDER BAR -->
                  <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="16,10" Margin="0,0,0,14">
                    <Grid>
                      <Grid.ColumnDefinitions>
                        <ColumnDefinition Width="Auto"/>
                        <ColumnDefinition Width="*"/>
                        <ColumnDefinition Width="Auto"/>
                      </Grid.ColumnDefinitions>
                      <TextBlock x:Name="LblGameFolder" Grid.Column="0" Text="Game Folder" FontSize="12.6" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center" Margin="0,0,14,0"/>
                      <TextBox x:Name="TxtGameDir" Grid.Column="1" FlowDirection="LeftToRight" Style="{StaticResource VodkaInput}" Height="33" Margin="0,0,10,0"/>
                      <Button x:Name="BtnBrowse" Grid.Column="2" Content="Select Folder..." Style="{StaticResource VodkaBtn}" Height="33"/>
                    </Grid>
                  </Border>

                  <!-- QUICK GRAPHICS, UPSCALING & DLSS 5 OPTION CARD -->
                  <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,14">
                    <StackPanel>
                      <StackPanel Orientation="Horizontal" Margin="0,0,0,8">
                        <Border Width="3.5" Height="17" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0" VerticalAlignment="Center"/>
                        <TextBlock x:Name="LblQuickCardTitle" Text="Graphics, Upscaling &amp; DLSS 5" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA"/>
                      </StackPanel>

                      <!-- ROW 1: CONSOLE PROFILE -->
                      <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,10">
                        <Grid>
                          <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                          <StackPanel Grid.Column="0" VerticalAlignment="Center" Margin="0,0,16,0">
                            <TextBlock x:Name="LblQuickConsole" Text="Console profile" FontSize="12.8" FontWeight="SemiBold" Foreground="#F4F6FA"/>
                            <TextBlock x:Name="HintQuickConsole" Text="" FontSize="11" Foreground="#7E879B" Margin="0,2,0,0" TextWrapping="Wrap"/>
                          </StackPanel>
                          <Border Grid.Column="1" Background="#11131B" BorderBrush="#232735" BorderThickness="1" CornerRadius="9" Padding="3">
                            <StackPanel Orientation="Horizontal">
                              <Button x:Name="BtnConS" Content="Series S" Style="{StaticResource SegBtn}" Height="29" Width="106" Margin="0,0,2,0"/>
                              <Button x:Name="BtnConX" Content="Series X" Style="{StaticResource SegBtn}" Height="29" Width="106"/>
                            </StackPanel>
                          </Border>
                        </Grid>
                      </Border>

                      <!-- ROW 2: RESOLUTION + UPSCALER + QUALITY -->
                      <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,10">
                        <Grid>
                          <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                          <StackPanel Grid.Column="0" VerticalAlignment="Center" Margin="0,0,16,0">
                            <TextBlock x:Name="LblQuickDisplay" Text="Resolution &amp; Upscaler" FontSize="12.8" FontWeight="SemiBold" Foreground="#F4F6FA"/>
                            <TextBlock x:Name="HintQuickDisplay" Text="" FontSize="11" Foreground="#7E879B" Margin="0,2,0,0" TextWrapping="Wrap"/>
                          </StackPanel>
                          <StackPanel Grid.Column="1" Orientation="Horizontal">
                            <ComboBox x:Name="CbQuickRes" Width="144" Margin="0,0,8,0"/>
                            <ComboBox x:Name="CbQuickUp"  Width="176" Margin="0,0,8,0"/>
                            <ComboBox x:Name="CbQuickUpQ" Width="144"/>
                          </StackPanel>
                        </Grid>
                      </Border>

                      <!-- ROW 3: FRAME GENERATION + FPS LIMIT -->
                      <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,10">
                        <Grid>
                          <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                          <StackPanel Grid.Column="0" VerticalAlignment="Center" Margin="0,0,16,0">
                            <TextBlock x:Name="LblQuickFg" Text="Frame generation &amp; FPS limit" FontSize="12.8" FontWeight="SemiBold" Foreground="#F4F6FA"/>
                            <WrapPanel Margin="0,6,0,0">
                              <CheckBox x:Name="ChkArabicMod" Content="Arabic Localization" FontWeight="SemiBold" Margin="0,0,16,0"/>
                              <CheckBox x:Name="ChkOverlay"   Content="FPS Counter" Margin="0,0,16,0"/>
                              <CheckBox x:Name="ChkSkipIntro" Content="Skip Intro"/>
                            </WrapPanel>
                          </StackPanel>
                          <StackPanel Grid.Column="1" Orientation="Horizontal" VerticalAlignment="Center">
                            <ComboBox x:Name="CbQuickFg"  Width="200" Margin="0,0,8,0"/>
                            <ComboBox x:Name="CbQuickFps" Width="164"/>
                          </StackPanel>
                        </Grid>
                      </Border>

                      <!-- ROW 4: DLSS 5 FIRST-CLASS OPTION (AMD & NVIDIA + CLEAR F5 HOTKEY NOTE) -->
                      <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,10,0,2">
                        <Grid>
                          <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                          <StackPanel Grid.Column="0" VerticalAlignment="Center" Margin="0,0,16,0">
                            <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                              <TextBlock x:Name="LblQuickDlss5" Text="DLSS 5 Neural Rendering" FontSize="12.8" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                              <Border Background="#2A2030" BorderBrush="#4CE84D7B" BorderThickness="1" CornerRadius="5" Padding="7,1.5" Margin="8,0,0,0" VerticalAlignment="Center">
                                <TextBlock x:Name="BadgeQuickDlss5Key" Text="F5 · AMD &amp; NVIDIA" FontSize="10.2" FontWeight="Bold" Foreground="#F39C52"/>
                              </Border>
                            </StackPanel>
                            <TextBlock x:Name="HintQuickDlss5" Text="" FontSize="11" Foreground="#B4BBCB" Margin="0,3,0,0" TextWrapping="Wrap"/>
                          </StackPanel>
                          <StackPanel Grid.Column="1" Orientation="Horizontal" VerticalAlignment="Center">
                            <ComboBox x:Name="CbQuickDlss5"      Width="190" Margin="0,0,8,0"/>
                            <ComboBox x:Name="CbQuickDlss5Style" Width="174"/>
                          </StackPanel>
                        </Grid>
                      </Border>
                    </StackPanel>
                  </Border>
                </StackPanel>
              </ScrollViewer>

              <!-- ==================== PAGE 2: SETTINGS (9 CLEAR CATEGORY CARDS WITH NAMED HEADERS ABOVE EACH!) ==================== -->
              <Grid x:Name="ViewSettings" Grid.Row="1" Visibility="Collapsed">
                <Grid.RowDefinitions>
                  <RowDefinition Height="Auto"/>
                  <RowDefinition Height="14"/>
                  <RowDefinition Height="*"/>
                </Grid.RowDefinitions>

                <!-- CATEGORY FILTER PILLS (ALL + 5 FOCUSED GROUPS) + RESET OPTIMAL -->
                <Grid Grid.Row="0">
                  <Grid.ColumnDefinitions>
                    <ColumnDefinition Width="*"/>
                    <ColumnDefinition Width="Auto"/>
                  </Grid.ColumnDefinitions>
                  <Border Grid.Column="0" HorizontalAlignment="Left" Background="#11131B" BorderBrush="#242836" BorderThickness="1" CornerRadius="10" Padding="4">
                    <StackPanel Orientation="Horizontal">
                      <Button x:Name="BtnSetAll"      Content="All"               Style="{StaticResource SegBtn}" Margin="0,0,2,0"/>
                      <Button x:Name="BtnSetDisplay"  Content="Display"           Style="{StaticResource SegBtn}" Margin="0,0,2,0"/>
                      <Button x:Name="BtnSetUpscale"  Content="Upscaling &amp; FG" Style="{StaticResource SegBtn}" Margin="0,0,2,0"/>
                      <Button x:Name="BtnSetQuality"  Content="Quality &amp; World" Style="{StaticResource SegBtn}" Margin="0,0,2,0"/>
                      <Button x:Name="BtnSetControls" Content="Arabic &amp; Input" Style="{StaticResource SegBtn}" Margin="0,0,2,0"/>
                      <Button x:Name="BtnSetEngine"   Content="Engine &amp; Advanced" Style="{StaticResource SegBtn}"/>
                    </StackPanel>
                  </Border>
                  <Button x:Name="BtnResetOptimal" Grid.Column="1" Content="Reset Optimal" Style="{StaticResource VodkaBtn}" Height="36"/>
                </Grid>

                <!-- SCROLLABLE CATEGORIZED SETTINGS STACK -->
                <ScrollViewer x:Name="SettingsScroll" Grid.Row="2" VerticalScrollBarVisibility="Auto">
                  <StackPanel Margin="0,0,8,12">

                    <!-- ===== GROUP 1: DISPLAY (2 NAMED CATEGORY BLOCKS) ===== -->
                    <StackPanel x:Name="GrpDisplay">
                      <!-- CATEGORY 1 HEADER -->
                      <Grid Margin="2,2,2,8">
                        <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                          <Border Width="3.5" Height="18" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0"/>
                          <TextBlock x:Name="CatTitleDisplay1" Text="Screen &amp; Output" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                          <TextBlock x:Name="CatSubDisplay1" Text="" FontSize="11.5" Foreground="#7E879B" Margin="10,0,0,0" VerticalAlignment="Center"/>
                        </StackPanel>
                        <Border HorizontalAlignment="Right" Background="#1F2330" CornerRadius="6" Padding="8,2">
                          <TextBlock x:Name="CatCntDisplay1" Text="3" FontSize="10.8" FontWeight="SemiBold" Foreground="#B4BBCB"/>
                        </Border>
                      </Grid>
                      <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,4" Margin="0,0,0,18">
                        <StackPanel>
                          <Border Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblRes" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescRes" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbResolution" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblWin" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescWin" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbWindow" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblFps" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescFps" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbFrameRate" Grid.Column="1"/>
                            </Grid>
                          </Border>
                        </StackPanel>
                      </Border>

                      <!-- CATEGORY 2 HEADER -->
                      <Grid Margin="2,0,2,8">
                        <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                          <Border Width="3.5" Height="18" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0"/>
                          <TextBlock x:Name="CatTitleDisplay2" Text="Sync, Pacing &amp; Overlay" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                          <TextBlock x:Name="CatSubDisplay2" Text="" FontSize="11.5" Foreground="#7E879B" Margin="10,0,0,0" VerticalAlignment="Center"/>
                        </StackPanel>
                        <Border HorizontalAlignment="Right" Background="#1F2330" CornerRadius="6" Padding="8,2">
                          <TextBlock x:Name="CatCntDisplay2" Text="5" FontSize="10.8" FontWeight="SemiBold" Foreground="#B4BBCB"/>
                        </Border>
                      </Grid>
                      <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,4" Margin="0,0,0,20">
                        <StackPanel>
                          <Border Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblVSync" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescVSync" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkVSync" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblTearing" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescTearing" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkAllowTearing" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblPacing" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescPacing" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkEvenPacing" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblOverlayRow" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescOverlayRow" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkOverlaySet" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblHideBanner" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescHideBanner" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkHidePipelineBanner" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                        </StackPanel>
                      </Border>
                    </StackPanel>

                    <!-- ===== GROUP 2: UPSCALING & FRAME GEN (2 NAMED CATEGORY BLOCKS) ===== -->
                    <StackPanel x:Name="GrpUpscale">
                      <!-- CATEGORY 3 HEADER -->
                      <Grid Margin="2,0,2,8">
                        <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                          <Border Width="3.5" Height="18" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0"/>
                          <TextBlock x:Name="CatTitleUpscale1" Text="Upscaling &amp; Frame Generation" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                          <TextBlock x:Name="CatSubUpscale1" Text="" FontSize="11.5" Foreground="#7E879B" Margin="10,0,0,0" VerticalAlignment="Center"/>
                        </StackPanel>
                        <Border HorizontalAlignment="Right" Background="#1F2330" CornerRadius="6" Padding="8,2">
                          <TextBlock x:Name="CatCntUpscale1" Text="5" FontSize="10.8" FontWeight="SemiBold" Foreground="#B4BBCB"/>
                        </Border>
                      </Grid>
                      <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,4" Margin="0,0,0,18">
                        <StackPanel>
                          <Border Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblUp" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescUp" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbUpscaler" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblUpQ" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescUpQ" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbUpscaleQuality" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblFg" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescFg" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbFrameGen" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblLat" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescLat" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbAntiLag" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblSharp" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescSharp" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbSharpening" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0">
                                <StackPanel Orientation="Horizontal">
                                  <TextBlock x:Name="LblDlss5" FontSize="13" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                                  <Border Background="#2A2030" BorderBrush="#4CE84D7B" BorderThickness="1" CornerRadius="5" Padding="7,1" Margin="8,0,0,0" VerticalAlignment="Center">
                                    <TextBlock x:Name="BadgeSetDlss5Key" Text="F5 · AMD &amp; NVIDIA" FontSize="10" FontWeight="Bold" Foreground="#F39C52"/>
                                  </Border>
                                </StackPanel>
                                <TextBlock x:Name="DescDlss5" FontSize="11.4" Foreground="#9EA7BC" Margin="0,3,0,0" TextWrapping="Wrap"/>
                              </StackPanel>
                              <ComboBox x:Name="CbDlss5" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblDlss5Style" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescDlss5Style" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbDlss5Style" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblDlss5Strength" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescDlss5Strength" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbDlss5Strength" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblDlss5Mode" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescDlss5Mode" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbDlss5Mode" Grid.Column="1"/>
                            </Grid>
                          </Border>
                        </StackPanel>
                      </Border>

                      <!-- CATEGORY 4 HEADER -->
                      <Grid Margin="2,0,2,8">
                        <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                          <Border Width="3.5" Height="18" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0"/>
                          <TextBlock x:Name="CatTitleUpscale2" Text="Advanced Models &amp; Bridges" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                          <TextBlock x:Name="CatSubUpscale2" Text="" FontSize="11.5" Foreground="#7E879B" Margin="10,0,0,0" VerticalAlignment="Center"/>
                        </StackPanel>
                        <Border HorizontalAlignment="Right" Background="#1F2330" CornerRadius="6" Padding="8,2">
                          <TextBlock x:Name="CatCntUpscale2" Text="4" FontSize="10.8" FontWeight="SemiBold" Foreground="#B4BBCB"/>
                        </Border>
                      </Grid>
                      <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,4" Margin="0,0,0,20">
                        <StackPanel>
                          <Border Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblDlssPreset" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescDlssPreset" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbDlssPreset" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblDlssgSm86" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescDlssgSm86" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbDlssgSm86" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblOptiScaler" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescOptiScaler" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbOptiScaler" Grid.Column="1"/>
                            </Grid>
                          </Border>
                        </StackPanel>
                      </Border>
                    </StackPanel>

                    <!-- ===== GROUP 3: QUALITY & WORLD (1 NAMED CATEGORY BLOCK) ===== -->
                    <StackPanel x:Name="GrpQuality">
                      <!-- CATEGORY 5 HEADER -->
                      <Grid Margin="2,0,2,8">
                        <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                          <Border Width="3.5" Height="18" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0"/>
                          <TextBlock x:Name="CatTitleQuality" Text="Graphics &amp; World Quality" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                          <TextBlock x:Name="CatSubQuality" Text="" FontSize="11.5" Foreground="#7E879B" Margin="10,0,0,0" VerticalAlignment="Center"/>
                        </StackPanel>
                        <Border HorizontalAlignment="Right" Background="#1F2330" CornerRadius="6" Padding="8,2">
                          <TextBlock x:Name="CatCntQuality" Text="7" FontSize="10.8" FontWeight="SemiBold" Foreground="#B4BBCB"/>
                        </Border>
                      </Grid>
                      <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,4" Margin="0,0,0,20">
                        <StackPanel>
                          <Border Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblCon" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescCon" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbConsole" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblRt" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescRt" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbRenderProfile" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblTex" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescTex" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbTextureDetail" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblTexStream" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescTexStream" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbTexStreaming" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblDof" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescDof" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbDepthOfField" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblBlur" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescBlur" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbMotionBlur" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblWeather" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescWeather" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkWeatherFix" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                        </StackPanel>
                      </Border>
                    </StackPanel>

                    <!-- ===== GROUP 4: ARABIC & CONTROLS (2 NAMED CATEGORY BLOCKS) ===== -->
                    <StackPanel x:Name="GrpControls">
                      <!-- CATEGORY 6 HEADER -->
                      <Grid Margin="2,0,2,8">
                        <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                          <Border Width="3.5" Height="18" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0"/>
                          <TextBlock x:Name="CatTitleArabic" Text="Arabic Localization &amp; Language" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                          <TextBlock x:Name="CatSubArabic" Text="" FontSize="11.5" Foreground="#7E879B" Margin="10,0,0,0" VerticalAlignment="Center"/>
                        </StackPanel>
                        <Border HorizontalAlignment="Right" Background="#1F2330" CornerRadius="6" Padding="8,2">
                          <TextBlock x:Name="CatCntArabic" Text="3" FontSize="10.8" FontWeight="SemiBold" Foreground="#B4BBCB"/>
                        </Border>
                      </Grid>
                      <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,4" Margin="0,0,0,18">
                        <StackPanel>
                          <Border Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblArModRow" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescArModRow" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkArabicModSet" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblArFont" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescArFont" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbArabicFont" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblLoc" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescLoc" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbGameLocale" Grid.Column="1"/>
                            </Grid>
                          </Border>
                        </StackPanel>
                      </Border>

                      <!-- CATEGORY 7 HEADER -->
                      <Grid Margin="2,0,2,8">
                        <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                          <Border Width="3.5" Height="18" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0"/>
                          <TextBlock x:Name="CatTitleInput" Text="Controls &amp; Fast Input" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                          <TextBlock x:Name="CatSubInput" Text="" FontSize="11.5" Foreground="#7E879B" Margin="10,0,0,0" VerticalAlignment="Center"/>
                        </StackPanel>
                        <Border HorizontalAlignment="Right" Background="#1F2330" CornerRadius="6" Padding="8,2">
                          <TextBlock x:Name="CatCntInput" Text="4" FontSize="10.8" FontWeight="SemiBold" Foreground="#B4BBCB"/>
                        </Border>
                      </Grid>
                      <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,4" Margin="0,0,0,20">
                        <StackPanel>
                          <Border Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblCtrl" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescCtrl" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbControls" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblPrm" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescPrm" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbPrompts" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblRawMouse" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescRawMouse" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkRawMouseThread" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblSkipRow" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescSkipRow" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkSkipIntroSet" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                        </StackPanel>
                      </Border>
                    </StackPanel>

                    <!-- ===== GROUP 5: ENGINE & ADVANCED (2 NAMED CATEGORY BLOCKS) ===== -->
                    <StackPanel x:Name="GrpEngine">
                      <!-- CATEGORY 8 HEADER -->
                      <Grid Margin="2,0,2,8">
                        <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                          <Border Width="3.5" Height="18" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0"/>
                          <TextBlock x:Name="CatTitleEngine1" Text="GPU &amp; Engine Optimizations" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                          <TextBlock x:Name="CatSubEngine1" Text="" FontSize="11.5" Foreground="#7E879B" Margin="10,0,0,0" VerticalAlignment="Center"/>
                        </StackPanel>
                        <Border HorizontalAlignment="Right" Background="#1F2330" CornerRadius="6" Padding="8,2">
                          <TextBlock x:Name="CatCntEngine1" Text="4" FontSize="10.8" FontWeight="SemiBold" Foreground="#B4BBCB"/>
                        </Border>
                      </Grid>
                      <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,4" Margin="0,0,0,18">
                        <StackPanel>
                          <Border Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblHeapHelpers" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescHeapHelpers" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkHeapPassHelpers" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblKeepSrv" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescKeepSrv" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkKeepSrvLayout" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblMeshGuard" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescMeshGuard" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkGuardMeshIndirect" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblEcoQos" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescEcoQos" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkDisableEcoQos" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                        </StackPanel>
                      </Border>

                      <!-- CATEGORY 9 HEADER -->
                      <Grid Margin="2,0,2,8">
                        <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                          <Border Width="3.5" Height="18" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0"/>
                          <TextBlock x:Name="CatTitleEngine2" Text="CPU Threads, Cache &amp; Launch Flags" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                          <TextBlock x:Name="CatSubEngine2" Text="" FontSize="11.5" Foreground="#7E879B" Margin="10,0,0,0" VerticalAlignment="Center"/>
                        </StackPanel>
                        <Border HorizontalAlignment="Right" Background="#1F2330" CornerRadius="6" Padding="8,2">
                          <TextBlock x:Name="CatCntEngine2" Text="6" FontSize="10.8" FontWeight="SemiBold" Foreground="#B4BBCB"/>
                        </Border>
                      </Grid>
                      <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,4" Margin="0,0,0,10">
                        <StackPanel>
                          <Border Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblSubrender" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescSubrender" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbSubrenderWorkers" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblManifest" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescManifest" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbWarmManifest" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="248"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblPipelineHold" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescPipelineHold" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <ComboBox x:Name="CbPipelineHold" Grid.Column="1"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblRebar" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescRebar" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkRebarLockFree" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblECore" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescECore" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <CheckBox x:Name="ChkECoreOffload" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                            </Grid>
                          </Border>
                          <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12">
                            <Grid><Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="290"/></Grid.ColumnDefinitions>
                              <StackPanel Grid.Column="0" Margin="0,0,18,0"><TextBlock x:Name="LblExtra" FontSize="13" FontWeight="SemiBold" Foreground="#F4F6FA"/><TextBlock x:Name="DescExtra" FontSize="11.4" Foreground="#7E879B" Margin="0,3,0,0" TextWrapping="Wrap"/></StackPanel>
                              <TextBox x:Name="TxtExtra" Grid.Column="1" FlowDirection="LeftToRight" Style="{StaticResource VodkaInput}"/>
                            </Grid>
                          </Border>
                        </StackPanel>
                      </Border>
                    </StackPanel>
                  </StackPanel>
                </ScrollViewer>
              </Grid>

              <!-- ==================== PAGE 3: MODS (SPACIOUS 2-COLUMN MANAGER) ==================== -->
              <Grid x:Name="ViewMods" Grid.Row="1" Visibility="Collapsed">
                <Grid.RowDefinitions>
                  <RowDefinition Height="Auto"/>
                  <RowDefinition Height="12"/>
                  <RowDefinition Height="*"/>
                  <RowDefinition Height="Auto"/>
                </Grid.RowDefinitions>

                <Border Grid.Row="0" Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="16,12">
                  <Grid>
                    <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                    <StackPanel Grid.Column="0" VerticalAlignment="Center" Margin="0,0,14,0">
                      <CheckBox x:Name="ChkEnableMods" Content="" Foreground="#F4F6FA" FontWeight="Bold" Margin="0,0,0,4"/>
                      <TextBlock x:Name="TxtModGuide" Text="" FontSize="11.4" Foreground="#8F98AD" TextWrapping="Wrap"/>
                    </StackPanel>
                    <StackPanel Grid.Column="1" Orientation="Horizontal" VerticalAlignment="Center">
                      <Button x:Name="BtnAddLocalMod" Content="" Style="{StaticResource AccentBtn}" Height="35" Margin="0,0,8,0"/>
                      <Button x:Name="BtnOpenModsDir" Content="" Style="{StaticResource VodkaBtn}" Height="35"/>
                    </StackPanel>
                  </Grid>
                </Border>

                <Grid Grid.Row="2">
                  <Grid.ColumnDefinitions>
                    <ColumnDefinition Width="1.58*"/>
                    <ColumnDefinition Width="14"/>
                    <ColumnDefinition Width="0.90*"/>
                  </Grid.ColumnDefinitions>

                  <Border Grid.Column="0" Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="16,13">
                    <Grid>
                      <Grid.RowDefinitions>
                        <RowDefinition Height="Auto"/><RowDefinition Height="10"/>
                        <RowDefinition Height="*"/><RowDefinition Height="10"/>
                        <RowDefinition Height="Auto"/><RowDefinition Height="10"/>
                        <RowDefinition Height="Auto"/>
                      </Grid.RowDefinitions>
                      <Grid Grid.Row="0">
                        <Grid.ColumnDefinitions><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/><ColumnDefinition Width="172"/></Grid.ColumnDefinitions>
                        <TextBlock x:Name="LblCatalogMods" Grid.Column="0" Text="" FontSize="13" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center" Margin="0,0,12,0"/>
                        <TextBox x:Name="TxtModSearch" Grid.Column="1" Style="{StaticResource VodkaInput}" Height="33" Margin="0,0,8,0"/>
                        <ComboBox x:Name="CbModCat" Grid.Column="2" Height="33" FontSize="11.5"/>
                      </Grid>
                      <ListBox x:Name="LstCatalogMods" Grid.Row="2" Background="Transparent" BorderThickness="0" Padding="0,0,6,0" ScrollViewer.HorizontalScrollBarVisibility="Disabled"/>
                      <Border Grid.Row="4" Background="#13151D" BorderBrush="#242836" BorderThickness="1" CornerRadius="10" Padding="13,10">
                        <StackPanel>
                          <Grid Margin="0,0,0,4">
                            <TextBlock x:Name="TxtModDetTitle" Text="" FontSize="12.8" FontWeight="Bold" Foreground="#F4F6FA"/>
                            <TextBlock x:Name="TxtModDetMeta" HorizontalAlignment="Right" Text="" FontSize="10.8" Foreground="#F39C52"/>
                          </Grid>
                          <TextBlock x:Name="TxtModDetWhat" Text="" FontSize="11.5" Foreground="#C8CFDE" TextWrapping="Wrap" Margin="0,0,0,4"/>
                          <TextBlock x:Name="TxtModDetHow"  Text="" FontSize="11.2" FontWeight="SemiBold" Foreground="#F39C52" TextWrapping="Wrap"/>
                        </StackPanel>
                      </Border>
                      <WrapPanel Grid.Row="6">
                        <Button x:Name="BtnModInstall" Content="" Style="{StaticResource AccentBtn}" Height="34" Margin="0,0,8,0"/>
                        <Button x:Name="BtnModOpenUrl" Content="" Style="{StaticResource VodkaBtn}"  Height="34" Margin="0,0,8,0"/>
                        <Button x:Name="BtnModSyncPw"  Content="" Style="{StaticResource VodkaBtn}"  Height="34"/>
                      </WrapPanel>
                    </Grid>
                  </Border>

                  <Border Grid.Column="2" Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="16,13">
                    <Grid>
                      <Grid.RowDefinitions>
                        <RowDefinition Height="Auto"/><RowDefinition Height="10"/>
                        <RowDefinition Height="*"/><RowDefinition Height="10"/>
                        <RowDefinition Height="Auto"/>
                      </Grid.RowDefinitions>
                      <Grid Grid.Row="0">
                        <TextBlock x:Name="LblInstalledMods" Text="" FontSize="13" FontWeight="Bold" Foreground="#F4F6FA" VerticalAlignment="Center"/>
                        <Border HorizontalAlignment="Right" Background="{StaticResource ViceSunset}" CornerRadius="8" Padding="8,1.5">
                          <TextBlock x:Name="TxtInstalledCount" Text="0" FontSize="10.6" FontWeight="Black" Foreground="#140B10"/>
                        </Border>
                      </Grid>
                      <ListBox x:Name="LstInstalledMods" Grid.Row="2" Background="Transparent" BorderThickness="0" ScrollViewer.HorizontalScrollBarVisibility="Disabled"/>
                      <WrapPanel Grid.Row="4">
                        <Button x:Name="BtnModToggle"  Content="" Style="{StaticResource VodkaBtn}" Height="32" Padding="11,0" FontSize="11.4" Margin="0,0,6,0"/>
                        <Button x:Name="BtnModRemove"  Content="" Style="{StaticResource VodkaBtn}" Height="32" Padding="11,0" FontSize="11.4" Margin="0,0,6,0"/>
                        <Button x:Name="BtnModRefresh" Content="" Style="{StaticResource VodkaBtn}" Height="32" Padding="11,0" FontSize="11.4"/>
                      </WrapPanel>
                    </Grid>
                  </Border>
                </Grid>

                <TextBlock x:Name="TxtModStatus" Grid.Row="3" FontSize="11.6" FontWeight="SemiBold" Foreground="#F39C52" Margin="2,8,2,0" Text=""/>
              </Grid>

              <!-- ==================== PAGE 4: SYSTEM (HARDWARE, RUNTIMES, STORAGE, TOOLS) ==================== -->
              <ScrollViewer x:Name="ViewSystem" Grid.Row="1" Visibility="Collapsed" VerticalScrollBarVisibility="Auto">
                <StackPanel Margin="0,0,8,10">
                  <!-- 4 CLEAN STAT TILES -->
                  <Grid Margin="0,0,0,16">
                    <Grid.ColumnDefinitions>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="12"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="12"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="12"/>
                      <ColumnDefinition Width="*"/>
                    </Grid.ColumnDefinitions>
                    <Border Grid.Column="0" Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="16,13">
                      <StackPanel><TextBlock x:Name="LblStatCache" FontSize="11.2" Foreground="#8F98AD"/><TextBlock x:Name="StatCache" Text="..." FontSize="15.5" FontWeight="Bold" Foreground="#F4F6FA" Margin="0,4,0,0"/></StackPanel>
                    </Border>
                    <Border Grid.Column="2" Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="16,13">
                      <StackPanel><TextBlock x:Name="LblStatSaves" FontSize="11.2" Foreground="#8F98AD"/><TextBlock x:Name="StatSaves" Text="..." FontSize="15.5" FontWeight="Bold" Foreground="#F4F6FA" Margin="0,4,0,0"/></StackPanel>
                    </Border>
                    <Border Grid.Column="4" Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="16,13">
                      <StackPanel><TextBlock x:Name="LblStatArabic" FontSize="11.2" Foreground="#8F98AD"/><TextBlock x:Name="StatArabic" Text="..." FontSize="15.5" FontWeight="Bold" Foreground="#F39C52" Margin="0,4,0,0"/></StackPanel>
                    </Border>
                    <Border Grid.Column="6" Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="16,13">
                      <StackPanel><TextBlock x:Name="LblStatMods" FontSize="11.2" Foreground="#8F98AD"/><TextBlock x:Name="StatMods" Text="..." FontSize="15.5" FontWeight="Bold" Foreground="#E84D7B" Margin="0,4,0,0"/></StackPanel>
                    </Border>
                  </Grid>

                  <!-- HARDWARE & RUNTIME SDK STATUS CARD -->
                  <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,16" Margin="0,0,0,16">
                    <StackPanel>
                      <StackPanel Orientation="Horizontal" Margin="0,0,0,10">
                        <Border Width="3.5" Height="17" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0" VerticalAlignment="Center"/>
                        <TextBlock x:Name="LblSysHwTitle" Text="Hardware &amp; Graphics Runtimes" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA"/>
                      </StackPanel>
                      <TextBlock x:Name="TxtSysMyPc" FontSize="12.4" Foreground="#C8CFDE" TextWrapping="Wrap" Margin="0,0,0,12"/>
                      <WrapPanel>
                        <Border Background="#13151D" BorderBrush="#242836" BorderThickness="1" CornerRadius="8" Padding="12,7" Margin="0,0,8,8"><TextBlock x:Name="TxtRtFsr" FontSize="11.8" FontWeight="SemiBold" Foreground="#34D399"/></Border>
                        <Border Background="#13151D" BorderBrush="#242836" BorderThickness="1" CornerRadius="8" Padding="12,7" Margin="0,0,8,8"><TextBlock x:Name="TxtRtDlss" FontSize="11.8" FontWeight="SemiBold" Foreground="#D6DCE8"/></Border>
                        <Border Background="#13151D" BorderBrush="#242836" BorderThickness="1" CornerRadius="8" Padding="12,7" Margin="0,0,8,8"><TextBlock x:Name="TxtRtXess" FontSize="11.8" FontWeight="SemiBold" Foreground="#D6DCE8"/></Border>
                        <Border Background="#13151D" BorderBrush="#242836" BorderThickness="1" CornerRadius="8" Padding="12,7" Margin="0,0,8,8"><TextBlock x:Name="TxtRtArabic" FontSize="11.8" FontWeight="SemiBold" Foreground="#F39C52"/></Border>
                      </WrapPanel>
                    </StackPanel>
                  </Border>

                  <!-- SHORTCUTS, FOLDERS & MAINTENANCE CARD -->
                  <Border Background="#1B1E28" BorderBrush="#262A38" BorderThickness="1" CornerRadius="12" Padding="20,16">
                    <StackPanel>
                      <StackPanel Orientation="Horizontal" Margin="0,0,0,12">
                        <Border Width="3.5" Height="17" CornerRadius="2" Background="{StaticResource ViceSunsetVert}" Margin="0,0,10,0" VerticalAlignment="Center"/>
                        <TextBlock x:Name="LblSysToolsTitle" Text="Shortcuts, Logs &amp; Maintenance" FontSize="14.5" FontWeight="Bold" Foreground="#F4F6FA"/>
                      </StackPanel>
                      <WrapPanel Margin="0,0,0,12">
                        <Button x:Name="BtnShortcutLauncher" Content="" Style="{StaticResource AccentBtn}" Margin="0,0,8,8"/>
                        <Button x:Name="BtnShortcutDirect"   Content="" Style="{StaticResource VodkaBtn}"  Margin="0,0,8,8"/>
                        <Button x:Name="BtnOpenSaves"        Content="" Style="{StaticResource VodkaBtn}"  Margin="0,0,8,8"/>
                        <Button x:Name="BtnLatestLog"        Content="" Style="{StaticResource VodkaBtn}"  Margin="0,0,8,8"/>
                        <Button x:Name="BtnLatestBench"      Content="" Style="{StaticResource VodkaBtn}"  Margin="0,0,8,8"/>
                        <Button x:Name="BtnEditBindings"     Content="" Style="{StaticResource VodkaBtn}"  Margin="0,0,8,8"/>
                        <Button x:Name="BtnAddDlss"          Content="" Style="{StaticResource VodkaBtn}"  Margin="0,0,8,8"/>
                        <Button x:Name="BtnCleanLogs"        Content="" Style="{StaticResource VodkaBtn}"  Margin="0,0,8,8"/>
                        <Button x:Name="BtnResetCache"       Content="" Style="{StaticResource VodkaBtn}"  Margin="0,0,8,8"/>
                      </WrapPanel>
                      <Border BorderBrush="#242836" BorderThickness="0,1,0,0" Padding="0,12,0,0">
                        <Grid>
                          <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="Auto"/></Grid.ColumnDefinitions>
                          <TextBlock x:Name="LblAutoHygiene" Grid.Column="0" FontSize="12.6" Foreground="#D6DCE8" VerticalAlignment="Center"/>
                          <CheckBox x:Name="ChkAutoHygiene" Grid.Column="1" Style="{StaticResource ToggleSwitch}"/>
                        </Grid>
                      </Border>
                      <TextBlock x:Name="TxtSysStatus" FontSize="12" FontWeight="SemiBold" Foreground="#F39C52" Margin="0,10,0,0" Text=""/>
                    </StackPanel>
                  </Border>
                </StackPanel>
              </ScrollViewer>
            </Grid>
          </Border>
        </Grid>

        <!-- ROW 2: PINNED 76PX ACTION FOOTER (PLAY GAME ALWAYS AT END) -->
        <Border Grid.Row="2" Background="#0D0E13" BorderBrush="#222633" BorderThickness="0,1,0,0" Padding="22,0">
          <Grid>
            <Grid.ColumnDefinitions>
              <ColumnDefinition Width="*"/>
              <ColumnDefinition Width="Auto"/>
            </Grid.ColumnDefinitions>

            <StackPanel Grid.Column="0" Orientation="Horizontal" VerticalAlignment="Center" Margin="0,0,16,0">
              <Ellipse x:Name="DotReady" Width="9" Height="9" Fill="#34D399" VerticalAlignment="Center" Margin="0,0,11,0"/>
              <StackPanel VerticalAlignment="Center">
                <TextBlock x:Name="TxtReady" Text="" FontSize="13" FontWeight="Bold" Foreground="#F4F6FA" TextTrimming="CharacterEllipsis"/>
                <TextBlock x:Name="TxtFooterSummary" Text="" FontSize="11.5" Foreground="#8F98AD" Margin="0,2,0,0" TextTrimming="CharacterEllipsis"/>
              </StackPanel>
            </StackPanel>

            <StackPanel Grid.Column="1" Orientation="Horizontal" VerticalAlignment="Center">
              <Button x:Name="BtnKeys" Content="Hotkeys" Style="{StaticResource VodkaBtn}" Height="44" Padding="16,0" Margin="0,0,10,0"/>
              <Button x:Name="BtnPlay" Width="216" Height="48" Cursor="Hand">
                <Button.Template>
                  <ControlTemplate TargetType="Button">
                    <Border x:Name="pb" CornerRadius="10" Background="{StaticResource ViceSunset}">
                      <Border.Effect>
                        <DropShadowEffect Color="#E84D7B" BlurRadius="22" ShadowDepth="0" Opacity="0.34"/>
                      </Border.Effect>
                      <TextBlock x:Name="TxtPlayBtn" Text="▶   PLAY GAME" FontFamily="Segoe UI Variable Display, Segoe UI" Foreground="#140B10" FontSize="15.8" FontWeight="Black" HorizontalAlignment="Center" VerticalAlignment="Center"/>
                    </Border>
                    <ControlTemplate.Triggers>
                      <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="pb" Property="Opacity" Value="0.93"/></Trigger>
                      <Trigger Property="IsPressed" Value="True"><Setter TargetName="pb" Property="Opacity" Value="0.82"/></Trigger>
                    </ControlTemplate.Triggers>
                  </ControlTemplate>
                </Button.Template>
              </Button>
            </StackPanel>
          </Grid>
        </Border>
      </Grid>
    </Grid>
  </Border>
</Window>
'@

    $reader = New-Object System.Xml.XmlNodeReader $xaml
    $win = [Windows.Markup.XamlReader]::Load($reader)
    function Ctrl($name) { $win.FindName($name) }

    # Auto-clamp window size gracefully on smaller displays (1366x768 / 125%-150% DPI)
    try {
        $wa = [System.Windows.SystemParameters]::WorkArea
        if ($wa.Width -gt 800 -and $win.Width -gt ($wa.Width - 32)) { $win.Width = [math]::Max(1040, $wa.Width - 32) }
        if ($wa.Height -gt 600 -and $win.Height -gt ($wa.Height - 32)) { $win.Height = [math]::Max(660, $wa.Height - 32) }
    } catch {}

    # === GLOBAL ZERO-CRASH DISPATCHER GUARD ===
    $win.Dispatcher.Add_UnhandledException({
        param($sender, $ev)
        Write-UiErrorLog 'DispatcherUnhandled' $ev.Exception
        $ev.Handled = $true
        try {
            $isArNow = ($s -and $s.UiLanguage -eq 'العربية')
            $m = if ($isArNow) { "حدث خطأ بسيط وتمت معالجته بأمان:`n$($ev.Exception.Message)" } else { "A UI error was caught safely:`n$($ev.Exception.Message)" }
            if (-not $SmokeTest -and -not $CaptureOut) { Show-Msg $m 'OK' 'Warning' $isArNow | Out-Null }
        } catch {}
    })

    function Update-RoundedClips {
        try {
            $isMax = ($win.WindowState -eq [System.Windows.WindowState]::Maximized)
            $rad = if ($isMax) { 0.0 } else { 12.2 }
            $rs = Ctrl 'RootShell'
            if ($rs) { $rs.CornerRadius = [System.Windows.CornerRadius]::new($(if ($isMax) { 0 } else { 13 })) }
            $hostG = Ctrl 'RootClipHost'
            if ($hostG) {
                $w = if ($hostG.ActualWidth -gt 0) { $hostG.ActualWidth } else { $win.Width - 2 }
                $h = if ($hostG.ActualHeight -gt 0) { $hostG.ActualHeight } else { $win.Height - 2 }
                $rg = New-Object System.Windows.Media.RectangleGeometry([System.Windows.Rect]::new(0, 0, $w, $h), $rad, $rad)
                $rg.Freeze(); $hostG.Clip = $rg
            }
            $icoG = Ctrl 'TopIconClip'
            if ($icoG) {
                $ig = New-Object System.Windows.Media.RectangleGeometry([System.Windows.Rect]::new(0, 0, 38, 38), 9, 9)
                $ig.Freeze(); $icoG.Clip = $ig
            }
            $heroG = Ctrl 'HeroClipHost'
            if ($heroG -and $heroG.ActualWidth -gt 10) {
                $hg = New-Object System.Windows.Media.RectangleGeometry([System.Windows.Rect]::new(0, 0, $heroG.ActualWidth, $heroG.ActualHeight), 13, 13)
                $hg.Freeze(); $heroG.Clip = $hg
            }
        } catch {}
    }
    $win.Add_Loaded({ Update-RoundedClips; Update-VramFitUI })
    $win.Add_StateChanged({
        Update-RoundedClips
        $bMax = Ctrl 'BtnMax'
        if ($bMax) { $bMax.Content = if ($win.WindowState -eq 'Maximized') { '❐' } else { '▢' } }
    })
    (Ctrl 'RootClipHost').Add_SizeChanged({ Update-RoundedClips; Update-VramFitUI })
    (Ctrl 'HeroClipHost').Add_SizeChanged({ Update-RoundedClips })

    # === RAZOR-SHARP 256x256 EMBLEM + OFFICIAL LOGO ===
    if (Test-Path -LiteralPath $IconPath) {
        try {
            $icoBest = Load-BestIconFrame $IconPath
            if ($icoBest) { $win.Icon = $icoBest; (Ctrl 'ImgTopIcon').Source = $icoBest }
        } catch {}
    }
    if (Test-Path -LiteralPath $LogoPath) {
        try {
            $logoBmp = Load-BitmapFast $LogoPath 420
            if ($logoBmp) { (Ctrl 'ImgHeroLogo').Source = $logoBmp }
        } catch {}
    }

    $bc            = New-Object System.Windows.Media.BrushConverter
    $brSunset      = $win.FindResource('ViceSunset')
    $brRailActive  = $bc.ConvertFromString('#1A1D28')
    $brSegActive   = $bc.ConvertFromString('#272C3D')
    $brWhite       = $bc.ConvertFromString('#F4F6FA')
    $brDarkInk     = $bc.ConvertFromString('#140B10')
    $brMuted       = $bc.ConvertFromString('#8F98AD')
    $brSub         = $bc.ConvertFromString('#C8CFDE')
    $brGreen       = $bc.ConvertFromString('#34D399')
    $brGold        = $bc.ConvertFromString('#F39C52')
    $brRose        = $bc.ConvertFromString('#E84D7B')
    $brRed         = $bc.ConvertFromString('#F05252')
    $brTrans       = [System.Windows.Media.Brushes]::Transparent

    $script:ActiveTab        = 'Play'
    $script:ActiveSetFilter  = 'All'
    $script:CatalogMods      = $null
    $script:CatalogCount     = if (Test-Path -LiteralPath $ModsCatPath) { [regex]::Matches(([IO.File]::ReadAllText($ModsCatPath)), '"id"\s*:').Count } else { 0 }
    $script:FilteredCatalog  = @()
    $script:InstalledItems   = @()
    $script:ModsLoaded       = $false
    $script:Suppress         = $false
    $script:CacheScanStarted = $false
    $script:CacheScanPs      = $null
    $script:CacheScanAsync   = $null
    $script:CachePollTimer   = $null

    # === CLEAN FULL 16:9 AUTO-CROSSFADE ARTWORK SHOWCASE (ZERO NAVIGATION BAR CLUTTER) ===
    $script:HeroSceneIdx  = [int]$s.HeroScene
    $script:FrontIsA      = $true
    $script:AutoCycleOn   = $true
    $script:AutoTickCount = 0
    $script:AutoDurationT = 65
    $imgA = Ctrl 'ImgSlideA'; $imgB = Ctrl 'ImgSlideB'; $progBar = Ctrl 'AutoProgressBar'

    function Switch-HeroSlide([int]$nextIdx, [bool]$animate = $true) {
        if ($HeroScenes.Count -eq 0) { return }
        $nextIdx = (($nextIdx % $HeroScenes.Count) + $HeroScenes.Count) % $HeroScenes.Count
        $script:HeroSceneIdx = $nextIdx; $s.HeroScene = [string]$nextIdx; $script:AutoTickCount = 0
        $sc = $HeroScenes[$nextIdx]
        $bmp = Load-BitmapFast (Join-Path $Assets $sc.File) 1120
        $inImg  = if ($script:FrontIsA) { $imgB } else { $imgA }
        $outImg = if ($script:FrontIsA) { $imgA } else { $imgB }
        $script:FrontIsA = -not $script:FrontIsA
        if ($bmp) { $inImg.Source = $bmp }
        $inImg.VerticalAlignment = [System.Windows.VerticalAlignment]::Center
        if ($animate -and -not $SmokeTest -and -not $CaptureOut) {
            $fadeIn  = New-Object System.Windows.Media.Animation.DoubleAnimation(0.0, 1.0, [System.Windows.Duration]::new([TimeSpan]::FromMilliseconds(560)))
            $fadeOut = New-Object System.Windows.Media.Animation.DoubleAnimation(1.0, 0.0, [System.Windows.Duration]::new([TimeSpan]::FromMilliseconds(560)))
            $inImg.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $fadeIn)
            $outImg.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $fadeOut)
        } else {
            $inImg.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $null)
            $outImg.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $null)
            $inImg.Opacity = 1.0; $outImg.Opacity = 0.0
        }
    }

    $script:SlideTimer = New-Object System.Windows.Threading.DispatcherTimer
    $script:SlideTimer.Interval = [TimeSpan]::FromMilliseconds(100)
    $script:SlideTimer.Add_Tick({
        if (-not $script:AutoCycleOn -or $script:ActiveTab -ne 'Play') { return }
        $script:AutoTickCount++
        $maxW = 560.0
        $progBar.Width = [math]::Min($maxW, $maxW * ($script:AutoTickCount / [double]$script:AutoDurationT))
        if ($script:AutoTickCount -ge $script:AutoDurationT) { Switch-HeroSlide ($script:HeroSceneIdx + 1) $true }
    })

    (Ctrl 'HeroCard').Add_MouseLeftButtonUp({ Switch-HeroSlide ($script:HeroSceneIdx + 1) $true })

    # === LOCALIZED COMBOBOX HELPERS ===
    function Find-SpecIndex($specs, [string]$key) {
        for ($i = 0; $i -lt $specs.Count; $i++) { if ($specs[$i].Key -eq $key) { return $i } }
        0
    }

    function Populate-Combo($cb, $specs, [string]$selectedKey, [bool]$isAr) {
        if (-not $cb) { return }
        $cb.Items.Clear()
        foreach ($item in $specs) { [void]$cb.Items.Add($(if ($isAr) { $item.Ar } else { $item.En })) }
        $cb.SelectedIndex = Find-SpecIndex $specs $selectedKey
    }

    function Populate-LocalizedCombos {
        $prev = $script:Suppress; $script:Suppress = $true
        try {
            $isAr = ($s.UiLanguage -eq 'العربية')
            $cbLang = Ctrl 'CbUiLanguage'
            if ($cbLang.Items.Count -eq 0) { foreach ($u in $UiLanguageChoices) { [void]$cbLang.Items.Add($u) } }
            $cbLang.SelectedItem = $s.UiLanguage

            foreach ($k in $LocalizedChoiceSpecs.Keys) {
                $cb = Ctrl "Cb$k"
                if ($cb) { Populate-Combo $cb $LocalizedChoiceSpecs[$k] ([string]$s[$k]) $isAr }
            }
            Populate-Combo (Ctrl 'CbQuickRes') $LocalizedChoiceSpecs['Resolution']     ([string]$s.Resolution)     $isAr
            Populate-Combo (Ctrl 'CbQuickUp')  $LocalizedChoiceSpecs['Upscaler']       ([string]$s.Upscaler)       $isAr
            Populate-Combo (Ctrl 'CbQuickUpQ') $LocalizedChoiceSpecs['UpscaleQuality'] ([string]$s.UpscaleQuality) $isAr
            Populate-Combo (Ctrl 'CbQuickFg')  $LocalizedChoiceSpecs['FrameGen']       ([string]$s.FrameGen)       $isAr
            Populate-Combo (Ctrl 'CbQuickFps')        $LocalizedChoiceSpecs['FrameRate']  ([string]$s.FrameRate)  $isAr
            Populate-Combo (Ctrl 'CbQuickDlss5')      $LocalizedChoiceSpecs['Dlss5']      ([string]$s.Dlss5)      $isAr
            Populate-Combo (Ctrl 'CbQuickDlss5Style') $LocalizedChoiceSpecs['Dlss5Style'] ([string]$s.Dlss5Style) $isAr

            $cbCat = Ctrl 'CbModCat'; $oldCat = if ($cbCat.SelectedIndex -ge 0) { $cbCat.SelectedIndex } else { 0 }
            $cbCat.Items.Clear()
            foreach ($mc in $ModCategorySpecs) { [void]$cbCat.Items.Add($(if ($isAr) { $mc.Ar } else { $mc.En })) }
            $cbCat.SelectedIndex = [math]::Min($oldCat, $ModCategorySpecs.Count - 1)
        } finally { $script:Suppress = $prev }
    }

    # === 100% CRASH-SAFE ASYNC CACHE SIZE SCANNER (ISOLATED POWERSHELL RUNSPACE + UI TIMER) ===
    function Stop-AsyncCacheSizeScan {
        try { if ($script:CachePollTimer) { $script:CachePollTimer.Stop(); $script:CachePollTimer = $null } } catch {}
        try { if ($script:CacheScanPs) { $script:CacheScanPs.Dispose(); $script:CacheScanPs = $null } } catch {}
        $script:CacheScanAsync = $null
    }

    function Start-AsyncCacheSizeScan {
        if ($script:CacheScanStarted -or $null -ne $script:CachedCacheMB -or $SmokeTest -or $CaptureOut) { return }
        if (-not (Test-Path -LiteralPath $CacheDir)) { $script:CachedCacheMB = 0.0; return }
        $script:CacheScanStarted = $true
        try {
            $psBg = [System.Management.Automation.PowerShell]::Create()
            [void]$psBg.AddScript({
                param([string]$dir)
                $sum = [int64]0
                try {
                    $di = New-Object System.IO.DirectoryInfo($dir)
                    foreach ($f in $di.EnumerateFiles('*', [System.IO.SearchOption]::AllDirectories)) { $sum += $f.Length }
                } catch {}
                [math]::Round($sum / 1MB, 1)
            }).AddArgument($CacheDir)
            $script:CacheScanPs    = $psBg
            $script:CacheScanAsync = $psBg.BeginInvoke()

            $script:CachePollTimer = New-Object System.Windows.Threading.DispatcherTimer
            $script:CachePollTimer.Interval = [TimeSpan]::FromMilliseconds(140)
            $script:CachePollTimer.Add_Tick({
                if ($null -eq $script:CacheScanAsync -or -not $script:CacheScanAsync.IsCompleted) { return }
                $mb = 0.0
                try {
                    $res = $script:CacheScanPs.EndInvoke($script:CacheScanAsync)
                    if ($res -and $res.Count -gt 0) { $mb = [double]$res[0] }
                } catch {} finally { Stop-AsyncCacheSizeScan }
                $script:CachedCacheMB = $mb
                try {
                    $isArNow = ($s.UiLanguage -eq 'العربية')
                    (Ctrl 'StatCache').Text = if ($mb -gt 0) { if ($isArNow) { "$mb ميجابايت" } else { "$mb MB" } } else { if ($isArNow) { 'فارغ' } else { 'Empty (0 MB)' } }
                } catch {}
            })
            $script:CachePollTimer.Start()
        } catch {
            Write-UiErrorLog 'Start-AsyncCacheSizeScan' $_.Exception
            Stop-AsyncCacheSizeScan
        }
    }

    function Switch-SettingsFilter([string]$filter) {
        $script:ActiveSetFilter = $filter
        $groups = @(
            @('Display',  'GrpDisplay',  'BtnSetDisplay'),
            @('Upscale',  'GrpUpscale',  'BtnSetUpscale'),
            @('Quality',  'GrpQuality',  'BtnSetQuality'),
            @('Controls', 'GrpControls', 'BtnSetControls'),
            @('Engine',   'GrpEngine',   'BtnSetEngine')
        )
        $allOn = ($filter -eq 'All')
        $bAll = Ctrl 'BtnSetAll'
        $bAll.Background = if ($allOn) { $brSegActive } else { $brTrans }
        $bAll.Foreground = if ($allOn) { $brWhite } else { $brMuted }
        foreach ($g in $groups) {
            $on = ($filter -eq $g[0])
            (Ctrl $g[1]).Visibility = if ($allOn -or $on) { 'Visible' } else { 'Collapsed' }
            $b = Ctrl $g[2]
            $b.Background = if ($on) { $brSegActive } else { $brTrans }
            $b.Foreground = if ($on) { $brWhite } else { $brMuted }
        }
        $sv = Ctrl 'SettingsScroll'
        if ($sv) { $sv.ScrollToTop() }
    }

    function Switch-Tab([string]$tab) {
        $script:ActiveTab = $tab
        foreach ($row in @(
            @('Play',     'ViewPlay',     'BtnNavPlay',     'IndNavPlay'),
            @('Settings', 'ViewSettings', 'BtnNavSettings', 'IndNavSettings'),
            @('Mods',     'ViewMods',     'BtnNavMods',     'IndNavMods'),
            @('System',   'ViewSystem',   'BtnNavSystem',   'IndNavSystem')
        )) {
            $on = ($tab -eq $row[0])
            (Ctrl $row[1]).Visibility = if ($on) { 'Visible' } else { 'Collapsed' }
            $b = Ctrl $row[2]
            $b.Background = if ($on) { $brRailActive } else { $brTrans }
            $b.Foreground = if ($on) { $brWhite } else { $brMuted }
            (Ctrl $row[3]).Visibility = if ($on) { 'Visible' } else { 'Hidden' }
        }
        if ($tab -eq 'Play') {
            if ($script:AutoCycleOn -and -not $SmokeTest -and -not $CaptureOut) { $script:SlideTimer.Start() }
        } else {
            try { $script:SlideTimer.Stop() } catch {}
        }
        if ($tab -eq 'Mods' -and -not $script:ModsLoaded) {
            $script:ModsLoaded = $true
            if ($null -eq $script:CatalogMods) { $script:CatalogMods = @(Load-ModsCatalog); $script:CatalogCount = $script:CatalogMods.Count }
            Refresh-ModsUI
        } elseif ($tab -eq 'System') {
            Refresh-Storage $false
            Start-AsyncCacheSizeScan
        }
        Update-PageHeader
    }

    function Update-PageHeader {
        $isAr = ($s.UiLanguage -eq 'العربية')
        $warm = Test-CachePresent
        if ($isAr) {
            switch ($script:ActiveTab) {
                'Play'     { (Ctrl 'TxtPageTitle').Text = if ($warm) { 'جاهز للعب' } else { 'تشغيل اللعبة' }; (Ctrl 'TxtPageSub').Text = "بطاقة الرسوميات ($($hw.VramGB) جيجابايت) · الذاكرة العشوائية $($hw.RamGB) جيجابايت · جاهزية $($hw.Score)%" }
                'Settings' { (Ctrl 'TxtPageTitle').Text = 'الإعدادات المصنّفة'; (Ctrl 'TxtPageSub').Text = 'كل مجموعة تحمل اسم صنفها بوضوح مع شرح مبسّط — تُطبّق تلقائياً عند التشغيل القادم.' }
                'Mods'     { (Ctrl 'TxtPageTitle').Text = 'المودات والإضافات'; (Ctrl 'TxtPageSub').Text = 'ثبّت أي مود بضغطة واحدة، أو اضغط الزر الثاني عشر العلوي داخل اللعبة لإدارتها فورياً.' }
                'System'   { (Ctrl 'TxtPageTitle').Text = 'النظام والصيانة'; (Ctrl 'TxtPageSub').Text = 'فحص العتاد والمكتبات الرسومية والاختصارات وحالة ذاكرة التخزين المؤقت.' }
            }
        } else {
            switch ($script:ActiveTab) {
                'Play'     { (Ctrl 'TxtPageTitle').Text = if ($warm) { 'Ready to play' } else { 'Play' }; (Ctrl 'TxtPageSub').Text = "$($hw.ShortGpu) · $($hw.VramGB) GB video memory · $($hw.RamGB) GB RAM" }
                'Settings' { (Ctrl 'TxtPageTitle').Text = 'Settings'; (Ctrl 'TxtPageSub').Text = 'Every option is grouped under its category heading — changes apply on next launch (F10 in game for live edits).' }
                'Mods'     { (Ctrl 'TxtPageTitle').Text = 'Mods'; (Ctrl 'TxtPageSub').Text = '1-click community catalog & local mod manager — press F12 in game to toggle mods live.' }
                'System'   { (Ctrl 'TxtPageTitle').Text = 'System'; (Ctrl 'TxtPageSub').Text = 'Hardware diagnostics, upscaler SDK status, desktop shortcuts, logs, and shader cache.' }
            }
        }
    }

    function Update-VramFitUI {
        $isAr = ($s.UiLanguage -eq 'العربية')
        $fit = Measure-VramFit $hw $s
        $trackW = (Ctrl 'VramTrackGrid').ActualWidth
        if ($trackW -lt 100) { $trackW = 290.0 }
        $scale = [math]::Max($fit.EstGB, $fit.TotalGB)
        if ($scale -le 0) { $scale = 12.0 }

        $bwBase  = [math]::Max(12, [math]::Round($trackW * ($fit.BaseGB  / $scale)))
        $bwRes   = [math]::Max(0,  [math]::Round($trackW * ($fit.ResGB   / $scale)))
        $bwExtra = [math]::Max(0,  [math]::Round($trackW * ($fit.ExtraGB / $scale)))
        (Ctrl 'BarVramBase').Width  = $bwBase
        (Ctrl 'BarVramRes').Width   = $bwRes
        (Ctrl 'BarVramExtra').Width = $bwExtra
        $totFillW = [math]::Min($trackW, $bwBase + $bwRes + $bwExtra)
        $barStack = Ctrl 'VramBarStack'
        if ($barStack) {
            $vg = New-Object System.Windows.Media.RectangleGeometry([System.Windows.Rect]::new(0, 0, [math]::Max(9, $totFillW), 9), 4.5, 4.5)
            $vg.Freeze(); $barStack.Clip = $vg
        }
        $tickX = [math]::Min($trackW - 4, [math]::Round($trackW * ($fit.BudgetGB / $scale)))
        (Ctrl 'VramLimitTick').Margin = [System.Windows.Thickness]::new($tickX, 0, 0, 0)

        $barColor = switch ($fit.Verdict) { 'over' { $brRed } 'tight' { $brGold } default { $brGreen } }
        (Ctrl 'TxtVramUsage').Foreground = $barColor
        if ($isAr) {
            (Ctrl 'LblVramFit').Text   = 'تقدير ذاكرة الرسوميات'
            (Ctrl 'TxtVramUsage').Text = "$($fit.EstGB) / $($fit.BudgetGB) جيجابايت متاحة"
            (Ctrl 'TxtLegBase').Text   = "الأساس $($fit.BaseGB)"
            (Ctrl 'TxtLegRes').Text    = "الدقة $($fit.ResGB)"
            (Ctrl 'TxtLegExtra').Text  = "الميزات $($fit.ExtraGB)"
            (Ctrl 'TxtVramHint').Text  = if ($fit.Verdict -eq 'over') { 'الاستهلاك يتجاوز الحد الآمن' } elseif ($fit.Verdict -eq 'tight') { 'الهامش المتبقي ضيّق' } else { 'مناسب ومستقر لبطاقتك' }
            (Ctrl 'BtnTrimFit').Content = 'تقليص تلقائي'
            (Ctrl 'BtnUndoFit').Content = 'تراجع'
        } else {
            (Ctrl 'LblVramFit').Text   = 'Approx. VRAM fit'
            (Ctrl 'TxtVramUsage').Text = "$($fit.EstGB) / $($fit.BudgetGB) GB usable"
            (Ctrl 'TxtLegBase').Text   = "Base $($fit.BaseGB) GB"
            (Ctrl 'TxtLegRes').Text    = "Resolution $($fit.ResGB) GB"
            (Ctrl 'TxtLegExtra').Text  = "Features $($fit.ExtraGB) GB"
            (Ctrl 'TxtVramHint').Text  = if ($fit.Verdict -eq 'over') { 'Exceeds safe usable VRAM' } elseif ($fit.Verdict -eq 'tight') { 'Tight VRAM headroom' } else { 'Fits comfortably' }
            (Ctrl 'BtnTrimFit').Content = 'Trim to fit'
            (Ctrl 'BtnUndoFit').Content = 'Undo'
        }
        (Ctrl 'TxtVramHint').Foreground = $barColor
        (Ctrl 'BtnTrimFit').Visibility = if ($fit.CanTrim -and $null -eq $script:TrimUndoState) { 'Visible' } else { 'Collapsed' }
        (Ctrl 'BtnUndoFit').Visibility = if ($null -ne $script:TrimUndoState) { 'Visible' } else { 'Collapsed' }
    }

    function Apply-UiStrings {
        $isAr = ($s.UiLanguage -eq 'العربية')
        (Ctrl 'MainGrid').FlowDirection = if ($isAr) { [System.Windows.FlowDirection]::RightToLeft } else { [System.Windows.FlowDirection]::LeftToRight }
        $cp = Ctrl 'ContentPageBorder'
        $cp.CornerRadius    = if ($isAr) { [System.Windows.CornerRadius]::new(0, 14, 0, 0) } else { [System.Windows.CornerRadius]::new(14, 0, 0, 0) }
        $cp.BorderThickness = if ($isAr) { [System.Windows.Thickness]::new(0, 1, 1, 0) } else { [System.Windows.Thickness]::new(1, 1, 0, 0) }

        $catCnt = if ($null -ne $script:CatalogMods) { $script:CatalogMods.Count } else { $script:CatalogCount }
        (Ctrl 'TxtNavModsPill').Text = "$catCnt"
        $verNum = ($Version -replace '^v','')
        (Ctrl 'TxtVersionPill').Text = if ($isAr) { "الإصدار $verNum" } else { $Version }
        $sc = $HeroScenes[$script:HeroSceneIdx]

        if ($isAr) {
            $win.Title                         = 'مشغّل فايس كور'
            (Ctrl 'TxtBrand').Text             = 'فايس كور'
            (Ctrl 'LblNavPlay').Text           = 'تشغيل'
            (Ctrl 'LblNavSettings').Text       = 'الإعدادات'
            (Ctrl 'LblNavMods').Text           = 'المودات'
            (Ctrl 'LblNavSystem').Text         = 'النظام'
            (Ctrl 'LblRailShortcut').Text      = 'اختصار سطح المكتب'
            (Ctrl 'TxtRailGpu').Text           = "البطاقة ($($hw.VramGB) جيجابايت)"
            (Ctrl 'TxtRailScore').Text         = "$($hw.Score)%"
            (Ctrl 'TxtRailSub').Text           = "$($hw.TierAr) · $($hw.RamGB) جيجابايت رام"
            (Ctrl 'LblGameFolder').Text        = 'مجلد اللعبة'
            (Ctrl 'BtnBrowse').Content         = 'اختر المجلد...'
            (Ctrl 'LblQuickCardTitle').Text    = 'الرسوميات ورفع الدقة و DLSS 5'
            (Ctrl 'BtnAllSettings').Content    = 'جميع الإعدادات ←'
            (Ctrl 'LblQuickPreset').Text       = 'النمط السريع'
            (Ctrl 'LblQuickConsole').Text      = 'ملف الكونسول'
            (Ctrl 'HintQuickConsole').Text     = 'سيريس إس يستهلك ذاكرة أقل وأسرع. سيريس إكس يعرض تفاصيل أعلى.'
            (Ctrl 'BtnConS').Content           = 'سيريس إس'
            (Ctrl 'BtnConX').Content           = 'سيريس إكس'
            (Ctrl 'BtnPreset1').Content        = 'متوازن'
            (Ctrl 'BtnPresetPerf').Content     = 'أقصى أداء'
            (Ctrl 'BtnPreset2').Content        = 'سلاسة مضاعفة'
            (Ctrl 'BtnPresetCustom').Content   = 'مخصّص'
            (Ctrl 'LblQuickDisplay').Text      = 'الدقة ومحرك رفع الدقة'
            (Ctrl 'HintQuickDisplay').Text     = 'اختر دقة الشاشة وتقنية رفع الدقة المناسبة لبطاقتك.'
            (Ctrl 'LblQuickFg').Text           = 'توليد الإطارات وخيارات سريعة'
            $stNrUi = Get-Dlss5NrStatus; $hw.Dlss5Nr = $stNrUi
            (Ctrl 'LblQuickDlss5').Text        = 'التصيير العصبي DLSS 5'
            if ($hw.Vendor -eq 'AMD') {
                switch ($stNrUi.State) {
                    'ready'           { $bTxt = 'F5 · AMD جاهز (حقيقي)'; $hTxt = 'محرك DLSS 5 الحقيقي (dlss5nr) مع AMD HIP SDK 7.x جاهزان. اضغط F5 داخل اللعبة لتعديل النمط والقوة مباشرة.' }
                    'missing_hip'     { $bTxt = 'F5 · ينقص HIP SDK 7.x'; $hTxt = 'ملفات dlss5nr مثبّتة، لكن ينقص AMD HIP SDK 7.x (amdhip64_7.dll) على الجهاز — بدونه يعمل فلتر بديل خفيف فقط.' }
                    'incomplete'      { $bTxt = 'F5 · ملفات ناقصة'; $hTxt = "مجلد dlss5nr ناقص ($($stNrUi.Missing)) — أعد استخراجه من تبويب المودات. بدونه يعمل فلتر بديل خفيف فقط." }
                    default           { $bTxt = 'F5 · فلتر بديل (بدون dlss5nr)'; $hTxt = 'لتشغيل DLSS 5 الحقيقي على AMD: ضع حزمة dlss5nr في mods\tools\dlss5nr وثبّت AMD HIP SDK 7.x (انظر تبويب المودات). بدونه يعمل فلتر خفيف فقط.' }
                }
            } elseif ($hw.Vendor -eq 'NVIDIA') {
                $bTxt = 'F5 · NVIDIA NGX'
                $hTxt = 'يستخدم NVIDIA NGX / openNR على بطاقات RTX عند توفّر الملفات، وإلا يعمل فلتر بديل خفيف. اضغط F5 داخل اللعبة للتعديل.'
            } else {
                $bTxt = 'F5 · فلتر بديل خفيف'
                $hTxt = 'لا يتوفر محرك DLSS 5 أصلي لهذه البطاقة — يعمل فلتر تحسين خفيف عبر F5 (ليس DLSS 5 الحقيقي).'
            }
            (Ctrl 'BadgeQuickDlss5Key').Text   = $bTxt
            (Ctrl 'HintQuickDlss5').Text       = $hTxt
            (Ctrl 'BadgeSetDlss5Key').Text     = $bTxt
            (Ctrl 'ChkArabicMod').Content      = 'تعريب اللعبة المدمج'
            (Ctrl 'ChkOverlay').Content        = 'عداد الإطارات'
            (Ctrl 'ChkSkipIntro').Content      = 'تخطي المقدمة'
            (Ctrl 'BtnKeys').Content           = 'اختصارات اللعب'

            # Settings Filter Pills
            (Ctrl 'BtnSetAll').Content         = 'الكل'
            (Ctrl 'BtnSetDisplay').Content     = 'العرض'
            (Ctrl 'BtnSetUpscale').Content     = 'رفع الدقة والإطارات'
            (Ctrl 'BtnSetQuality').Content     = 'الجودة والعالم'
            (Ctrl 'BtnSetControls').Content    = 'التعريب والتحكم'
            (Ctrl 'BtnSetEngine').Content      = 'المحرك والمتقدم'
            (Ctrl 'BtnResetOptimal').Content   = 'إعادة المثالي'

            # 9 Category Section Headers (Arabic — ZERO A-Z letters!)
            (Ctrl 'CatTitleDisplay1').Text = 'الشاشة ودقة العرض';          (Ctrl 'CatSubDisplay1').Text = 'الدقة، نمط النافذة وسقف الإطارات';        (Ctrl 'CatCntDisplay1').Text = '3 خيارات'
            (Ctrl 'CatTitleDisplay2').Text = 'التزامن والسلاسة والعداد';    (Ctrl 'CatSubDisplay2').Text = 'توقيت الإطارات ومنع التمزق والشريط';     (Ctrl 'CatCntDisplay2').Text = '5 خيارات'
            (Ctrl 'CatTitleUpscale1').Text = 'رفع الدقة و DLSS 5 والإطارات';  (Ctrl 'CatSubUpscale1').Text = 'محرك الترقية ومضاعفة السلاسة و DLSS 5 (مفتاح F5)'; (Ctrl 'CatCntUpscale1').Text = '9 خيارات'
            (Ctrl 'CatTitleUpscale2').Text = 'جسور ونماذج الترقية المتقدمة'; (Ctrl 'CatSubUpscale2').Text = 'خيارات اختيارية للجسور الخارجية';                  (Ctrl 'CatCntUpscale2').Text = '3 خيارات'
            (Ctrl 'CatTitleQuality').Text  = 'جودة الرسوميات والعالم';      (Ctrl 'CatSubQuality').Text  = 'الإضاءة والخامات والمؤثرات والطقس';      (Ctrl 'CatCntQuality').Text  = '7 خيارات'
            (Ctrl 'CatTitleArabic').Text   = 'التعريب ولغة اللعبة';         (Ctrl 'CatSubArabic').Text   = 'حزمة التعريب المدمجة واختيار الخط';       (Ctrl 'CatCntArabic').Text   = '3 خيارات'
            (Ctrl 'CatTitleInput').Text    = 'التحكم والإدخال السريع';      (Ctrl 'CatSubInput').Text    = 'يد التحكم والماوس وتخطي المقدمة';         (Ctrl 'CatCntInput').Text    = '4 خيارات'
            (Ctrl 'CatTitleEngine1').Text  = 'تسريع الرسوميات والأداء';     (Ctrl 'CatSubEngine1').Text  = 'تحسينات المعالجة ومنع التقطيع والخنق';    (Ctrl 'CatCntEngine1').Text  = '4 خيارات'
            (Ctrl 'CatTitleEngine2').Text  = 'الخيوط والذاكرة والتشغيل';    (Ctrl 'CatSubEngine2').Text  = 'توزيع الأنوية والشيدرات والمتغيرات';      (Ctrl 'CatCntEngine2').Text  = '6 خيارات'

            # Settings Labels + Plain 1-Line Arabic Descriptions (ZERO A-Z letters!)
            (Ctrl 'LblRes').Text         = 'دقة العرض';                 (Ctrl 'DescRes').Text         = 'دقة الصورة النهائية على شاشتك. دقة 1080 أخف على بطاقات 8 جيجابايت.'
            (Ctrl 'LblWin').Text         = 'نمط النافذة';               (Ctrl 'DescWin').Text         = 'ملء الشاشة بلا حدود يعطي تبديلاً سريعاً وسلاسة عالية.'
            (Ctrl 'LblFps').Text         = 'حد الإطارات';               (Ctrl 'DescFps').Text         = 'مفتوحة لأعلى سلاسة، أو ثبّت رقماً لتخفيف حرارة البطاقة.'
            (Ctrl 'LblVSync').Text       = 'المزامنة العمودية';         (Ctrl 'DescVSync').Text       = 'تمنع تقطّع الصورة الأفقي لكنها قد تضيف تأخيراً بسيطاً في التحكم.'
            (Ctrl 'LblTearing').Text     = 'السماح بالتمزق الفوري';     (Ctrl 'DescTearing').Text     = 'يقلل تأخير الاستجابة للشاشات السريعة. أوقفه إذا ظهرت خطوط أفقية.'
            (Ctrl 'LblPacing').Text      = 'تنظيم توقيت الإطارات';      (Ctrl 'DescPacing').Text      = 'يوزّع الإطارات بتوقيت متساوٍ لتقليل التقطيع اللحظي.'
            (Ctrl 'LblOverlayRow').Text  = 'عداد الإطارات والأداء';     (Ctrl 'DescOverlayRow').Text  = 'يعرض الإطارات وزمن الإطار واستهلاك الذاكرة أثناء اللعب.'
            (Ctrl 'LblHideBanner').Text  = 'إخفاء شريط الشيدرات';       (Ctrl 'DescHideBanner').Text  = 'يُخفي شريط التقدّم العلوي مع استمرار التحضير في الخلفية.'

            (Ctrl 'LblUp').Text          = 'محرك رفع الدقة';            (Ctrl 'DescUp').Text          = 'تلقائي يختار التقنية الأفضل والأسرع لبطاقة الرسوميات لديك.'
            (Ctrl 'LblUpQ').Text         = 'جودة رفع الدقة';            (Ctrl 'DescUpQ').Text         = 'متوازن يعطي أفضل توازن بين الوضوح العالي وزيادة الإطارات.'
            (Ctrl 'LblFg').Text          = 'توليد ومضاعفة الإطارات';    (Ctrl 'DescFg').Text          = 'يضاعف سلاسة الحركة بإنشاء إطارات وسيطة ناعمة بين الإطارات الحقيقية.'
            (Ctrl 'LblLat').Text         = 'تقليل تأخير الاستجابة';     (Ctrl 'DescLat').Text         = 'تلقائي يفعّل تقليل التأخير الآمن والمناسب لنوع بطاقتك.'
            (Ctrl 'LblSharp').Text       = 'حدة ووضوح الصورة';          (Ctrl 'DescSharp').Text       = 'يعزّز تفاصيل الخامات والحواف بعد رفع الدقة.'
            (Ctrl 'LblDlssPreset').Text  = 'نموذج ترقية إنفيديا';       (Ctrl 'DescDlssPreset').Text  = 'يحدّد نموذج الذكاء الاصطناعي لبطاقات إنفيديا. اتركه تلقائياً إن لم تكن متأكداً.'
            (Ctrl 'LblDlss5').Text         = 'التصيير العصبي DLSS 5';    (Ctrl 'DescDlss5').Text         = 'يستخدم NGX على بطاقات RTX، أو مكتبة dlss5nr_runtime.dll مع HIP SDK 7.x على AMD؛ وعند غيابهما يعمل فلتر بديل خفيف فقط. (مفتاح F5)'
            (Ctrl 'LblDlss5Style').Text    = 'نمط DLSS 5 البصري';       (Ctrl 'DescDlss5Style').Text    = 'اختر طابع الصورة (واقعي، سينمائي، طبيعي أو حيوي) — قابل للتعديل الفوري عبر F5.'
            (Ctrl 'LblDlss5Strength').Text = 'قوة تأثير DLSS 5';        (Ctrl 'DescDlss5Strength').Text = 'يحدّد شدة التحسين البصري وتفاصيل الخامات — قابل للتعديل الفوري داخل اللعبة عبر F5.'
            (Ctrl 'LblDlss5Mode').Text     = 'وضع تشغيل AMD dlss5nr';   (Ctrl 'DescDlss5Mode').Text     = 'غير متزامن يحافظ على سلاسة الإطارات (موصى به لبطاقات RDNA2/RX 6700 XT)؛ متزامن يعالج كل إطار مباشرةً لكنه أثقل.'
            (Ctrl 'LblDlssgSm86').Text   = 'مضاعفة إطارات الجيل 20 و30'; (Ctrl 'DescDlssgSm86').Text   = 'جسر اختياري لتشغيل مضاعفة الإطارات على بطاقات إنفيديا الأقدم.'
            (Ctrl 'LblOptiScaler').Text  = 'جسر ترقية وتوليد الإطارات'; (Ctrl 'DescOptiScaler').Text  = 'يحمّل أداة الجسر تلقائياً من مجلد الأدوات قبل بدء الرسوميات.'

            (Ctrl 'LblCon').Text         = 'ملف الكونسول';              (Ctrl 'DescCon').Text         = 'سيريس إس موصى به لمعظم البطاقات؛ سيريس إكس لبطاقات 16 جيجابايت فأعلى.'
            (Ctrl 'LblRt').Text          = 'جودة تتبع الأشعة والظلال';  (Ctrl 'DescRt').Text          = 'تتبع الأشعة الذكي يحافظ على الإضاءة والانعكاسات مع رفع الإطارات.'
            (Ctrl 'LblTex').Text         = 'دقة الخامات';               (Ctrl 'DescTex').Text         = 'كاملة لبطاقات 12 جيجابايت فأكثر؛ متوسطة لبطاقات 8 جيجابايت.'
            (Ctrl 'LblTexStream').Text   = 'جودة تدفّق الخامات';        (Ctrl 'DescTexStream').Text   = 'خفيف يقلّل استهلاك ذاكرة البطاقة أثناء القيادة السريعة.'
            (Ctrl 'LblDof').Text         = 'عزل الخلفية البصري';        (Ctrl 'DescDof').Text         = 'إيقافه يجعل المشهد البعيد أوضح ويوفر عدة إطارات إضافية.'
            (Ctrl 'LblBlur').Text        = 'ضبابية الحركة';             (Ctrl 'DescBlur').Text        = 'إيقافها يمنح وضوحاً أعلى عند تحريك الكاميرا بسرعة.'
            (Ctrl 'LblWeather').Text     = 'إصلاح الطقس الديناميكي';    (Ctrl 'DescWeather').Text     = 'فعّله فقط إذا لاحظت توقّف تغيّر الطقس داخل العالم المفتوح.'

            (Ctrl 'LblArModRow').Text    = 'تعريب اللعبة المدمج';       (Ctrl 'DescArModRow').Text    = 'يعرّب النصوص والحوارات فورياً بدون تعديل أي ملف من ملفات اللعبة.'
            (Ctrl 'LblArFont').Text      = 'خط التعريب داخل اللعبة';    (Ctrl 'DescArFont').Text      = 'اختر شكل الخط العربي المفضّل للعرض داخل القوائم والترجمة.'
            (Ctrl 'LblLoc').Text         = 'لغة اللعبة الأصلية';        (Ctrl 'DescLoc').Text         = 'اللغة الأساسية للعبة عند إيقاف حزمة التعريب.'
            (Ctrl 'LblCtrl').Text        = 'طريقة التحكم';              (Ctrl 'DescCtrl').Text        = 'تلقائي يدعم الماوس والكيبورد ويد التحكم معاً بسلاسة.'
            (Ctrl 'LblPrm').Text         = 'أيقونات الأزرار';           (Ctrl 'DescPrm').Text         = 'تحديد شكل أيقونات الأزرار الظاهرة على الشاشة.'
            (Ctrl 'LblRawMouse').Text    = 'خيط قراءة الماوس السريع';   (Ctrl 'DescRawMouse').Text    = 'يقرأ حركة الماوس بخيط مستقل لمنع التهنيج اللحظي عند الدوران السريع.'
            (Ctrl 'LblSkipRow').Text     = 'تخطي فيديوهات البداية';     (Ctrl 'DescSkipRow').Text     = 'ينقلك مباشرة إلى القائمة الرئيسية لتسريع الدخول.'

            (Ctrl 'LblHeapHelpers').Text = 'مسرّع القتال المتوازي';     (Ctrl 'DescHeapHelpers').Text = 'يبني عروض الذاكرة على عدة أنوية لإزالة التقطيع اللحظي عند سحب السلاح.'
            (Ctrl 'LblKeepSrv').Text     = 'الحفاظ على ضغط ذاكرة الرسوميات'; (Ctrl 'DescKeepSrv').Text = 'خيار تجريبي يحافظ على ضغط الذاكرة في بطاقات إيه إم دي الحديثة.'
            (Ctrl 'LblMeshGuard').Text   = 'حماية الشبكات ثلاثية الأبعاد'; (Ctrl 'DescMeshGuard').Text = 'فعّله فقط إذا واجهت تجمّداً مفاجئاً على بطاقات الفئة العليا.'
            (Ctrl 'LblEcoQos').Text      = 'منع خنق طاقة المعالج';      (Ctrl 'DescEcoQos').Text      = 'يمنع ويندوز 11 من خفض سرعة خيوط اللعبة والصوت تلقائياً.'
            (Ctrl 'LblSubrender').Text   = 'خيوط تصيير المشهد';         (Ctrl 'DescSubrender').Text   = 'عدد الخيوط التي تجهّز المشهد. تلقائي يضبط العدد الأنسب لمعالجك.'
            (Ctrl 'LblManifest').Text    = 'فهرس الشيدرات السريع';      (Ctrl 'DescManifest').Text    = 'يتخطّى إعادة فحص الشيدرات المحفوظة لتسريع التشغيل بدرجة كبيرة.'
            (Ctrl 'LblPipelineHold').Text = 'تجميع الشيدرات قبل الدخول'; (Ctrl 'DescPipelineHold').Text = 'يُنهي جميع الشيدرات في القائمة قبل بدء اللعب لمنع طابور الانتظار والتقطيع.'
            (Ctrl 'LblRebar').Text       = 'كتابة سريعة مباشرة للذاكرة'; (Ctrl 'DescRebar').Text      = 'يقلل تأخير نقل البيانات إلى ذاكرة البطاقة بدون أقفال متكررة.'
            (Ctrl 'LblECore').Text       = 'توزيع مهام الخلفية للأنوية'; (Ctrl 'DescECore').Text      = 'ينقل المهام الثانوية للأنوية الموفّرة في المعالجات الهجينة.'
            (Ctrl 'LblExtra').Text       = 'متغيرات متقدمة إضافية';     (Ctrl 'DescExtra').Text       = 'للمستخدمين المتقدمين فقط: متغيرات بيئة مفصولة بفاصلة منقوطة.'

            # Mods & System
            (Ctrl 'ChkEnableMods').Content  = 'تفعيل المودات عند التشغيل'
            (Ctrl 'TxtModGuide').Text       = 'كل مود يعمل بمفتاح تفعيله الأصلي كما صمّمه مطوّره دون أي تعديل على ملفاته — واضغط F12 داخل اللعبة لإدارة المودات (و F5 لإعدادات DLSS 5).'
            (Ctrl 'BtnAddLocalMod').Content = '+ إضافة مود من جهازك'
            (Ctrl 'BtnOpenModsDir').Content = 'فتح مجلد المودات'
            (Ctrl 'LblCatalogMods').Text    = "الدليل ($catCnt)"
            (Ctrl 'LblInstalledMods').Text  = 'المثبّت لديك'
            (Ctrl 'BtnModInstall').Content  = '⬇ تثبيت المود'
            (Ctrl 'BtnModOpenUrl').Content  = 'صفحة المطور'
            (Ctrl 'BtnModSyncPw').Content   = 'تحديث القائمة'
            (Ctrl 'BtnModToggle').Content   = 'تفعيل / تعطيل'
            (Ctrl 'BtnModRemove').Content   = 'حذف'
            (Ctrl 'BtnModRefresh').Content  = 'تحديث'

            (Ctrl 'LblStatCache').Text        = 'ذاكرة التخزين المؤقت'
            (Ctrl 'LblStatSaves').Text        = 'الحفظ / السجلات / الاختبارات'
            (Ctrl 'LblStatArabic').Text       = 'حزمة التعريب المدمجة'
            (Ctrl 'LblStatMods').Text         = 'المودات المفعّلة'
            (Ctrl 'LblSysHwTitle').Text       = 'العتاد ومكتبات الرسوميات'
            (Ctrl 'LblSysToolsTitle').Text    = 'الاختصارات والمجلدات والصيانة'
            (Ctrl 'BtnShortcutLauncher').Content = '+ اختصار سطح المكتب'
            (Ctrl 'BtnShortcutDirect').Content   = '+ اختصار دخول مباشر'
            (Ctrl 'BtnOpenSaves').Content     = 'مجلد الحفظ'
            (Ctrl 'BtnLatestLog').Content     = 'آخر سجل تشغيل'
            (Ctrl 'BtnLatestBench').Content   = 'تقرير الأداء'
            (Ctrl 'BtnEditBindings').Content  = 'أزرار التحكم'
            (Ctrl 'BtnAddDlss').Content       = 'إضافة مكتبة إنفيديا'
            (Ctrl 'BtnCleanLogs').Content     = 'تنظيف السجلات'
            (Ctrl 'BtnResetCache').Content    = 'مسح التخزين المؤقت'
            (Ctrl 'LblAutoHygiene').Text      = 'تنظيف السجلات القديمة تلقائياً عند كل تشغيل'
        } else {
            $win.Title                         = 'ViceCore · PC Runtime'
            (Ctrl 'TxtBrand').Text             = 'VICECORE'
            (Ctrl 'LblNavPlay').Text           = 'Play'
            (Ctrl 'LblNavSettings').Text       = 'Settings'
            (Ctrl 'LblNavMods').Text           = 'Mods'
            (Ctrl 'LblNavSystem').Text         = 'System'
            (Ctrl 'LblRailShortcut').Text      = 'Desktop Shortcut'
            (Ctrl 'TxtRailGpu').Text           = $hw.ShortGpu
            (Ctrl 'TxtRailScore').Text         = "$($hw.Score)%"
            (Ctrl 'TxtRailSub').Text           = "$($hw.VramGB) GB · $($hw.TierEn)"
            (Ctrl 'LblGameFolder').Text        = 'Game Folder'
            (Ctrl 'BtnBrowse').Content         = 'Select Folder...'
            (Ctrl 'LblQuickCardTitle').Text    = 'Graphics, Upscaling & DLSS 5'
            (Ctrl 'BtnAllSettings').Content    = 'All settings →'
            (Ctrl 'LblQuickPreset').Text       = 'Preset'
            (Ctrl 'LblQuickConsole').Text      = 'Console profile'
            (Ctrl 'HintQuickConsole').Text     = 'Series S uses less video memory. Series X shows more detail.'
            (Ctrl 'BtnConS').Content           = 'Series S'
            (Ctrl 'BtnConX').Content           = 'Series X'
            (Ctrl 'BtnPreset1').Content        = 'Balanced'
            (Ctrl 'BtnPresetPerf').Content     = 'Performance'
            (Ctrl 'BtnPreset2').Content        = 'Ultra Smooth 2x'
            (Ctrl 'BtnPresetCustom').Content   = 'Custom'
            (Ctrl 'LblQuickDisplay').Text      = 'Resolution & Upscaler'
            (Ctrl 'HintQuickDisplay').Text     = 'Output resolution, upscaling engine, and internal quality mode.'
            (Ctrl 'LblQuickFg').Text           = 'Frame generation & quick options'
            $stNrUi = Get-Dlss5NrStatus; $hw.Dlss5Nr = $stNrUi
            (Ctrl 'LblQuickDlss5').Text        = 'DLSS 5 Neural Rendering'
            if ($hw.Vendor -eq 'AMD') {
                switch ($stNrUi.State) {
                    'ready'           { $bTxt = 'F5 · AMD Ready (dlss5nr)'; $hTxt = 'Real DLSS 5 (dlss5nr) + AMD HIP SDK 7.x are ready. Press F5 in-game to tune style & strength live.' }
                    'missing_hip'     { $bTxt = 'F5 · Need HIP SDK 7.x'; $hTxt = 'dlss5nr runtime found, but AMD HIP SDK 7.x (amdhip64_7.dll) is missing — without it only a lightweight shader fallback runs.' }
                    'incomplete'      { $bTxt = 'F5 · Incomplete Runtime'; $hTxt = "dlss5nr folder is missing $($stNrUi.Missing) — re-extract from the Mods tab. Otherwise only a shader fallback runs." }
                    default           { $bTxt = 'F5 · Fallback (No dlss5nr)'; $hTxt = 'For real DLSS 5 on AMD: place dlss5nr in mods\tools\dlss5nr and install AMD HIP SDK 7.x (see Mods tab). Otherwise shader fallback runs.' }
                }
            } elseif ($hw.Vendor -eq 'NVIDIA') {
                $bTxt = 'F5 · NVIDIA NGX'
                $hTxt = 'Uses NVIDIA NGX / openNR on RTX when installed, otherwise a lightweight shader fallback. Press F5 in-game to tune live.'
            } else {
                $bTxt = 'F5 · Shader Fallback'
                $hTxt = 'No native DLSS 5 runtime on this GPU — runs a lightweight bilateral shader filter via F5 (not real DLSS 5).'
            }
            (Ctrl 'BadgeQuickDlss5Key').Text   = $bTxt
            (Ctrl 'HintQuickDlss5').Text       = $hTxt
            (Ctrl 'BadgeSetDlss5Key').Text     = $bTxt
            (Ctrl 'ChkArabicMod').Content      = 'Arabic Localization'
            (Ctrl 'ChkOverlay').Content        = 'FPS Counter'
            (Ctrl 'ChkSkipIntro').Content      = 'Skip Intro'
            (Ctrl 'BtnKeys').Content           = 'Hotkeys'

            (Ctrl 'BtnSetAll').Content         = 'All'
            (Ctrl 'BtnSetDisplay').Content     = 'Display'
            (Ctrl 'BtnSetUpscale').Content     = 'Upscaling & FG'
            (Ctrl 'BtnSetQuality').Content     = 'Quality & World'
            (Ctrl 'BtnSetControls').Content    = 'Arabic & Input'
            (Ctrl 'BtnSetEngine').Content      = 'Engine & Advanced'
            (Ctrl 'BtnResetOptimal').Content   = 'Reset Optimal'

            # 9 Category Section Headers (English)
            (Ctrl 'CatTitleDisplay1').Text = 'Screen & Output';                (Ctrl 'CatSubDisplay1').Text = 'Resolution, window mode & framerate limit';  (Ctrl 'CatCntDisplay1').Text = '3 options'
            (Ctrl 'CatTitleDisplay2').Text = 'Sync, Pacing & Overlay';         (Ctrl 'CatSubDisplay2').Text = 'VSync, frame pacing & performance HUD';       (Ctrl 'CatCntDisplay2').Text = '5 options'
            (Ctrl 'CatTitleUpscale1').Text = 'Upscaling, Frame Gen & DLSS 5';  (Ctrl 'CatSubUpscale1').Text = 'FSR / DLSS / XeSS, Frame Gen & DLSS 5 (F5)'; (Ctrl 'CatCntUpscale1').Text = '9 options'
            (Ctrl 'CatTitleUpscale2').Text = 'Optional External Bridges';      (Ctrl 'CatSubUpscale2').Text = 'DLSS preset, dlssg_for_sm86 & OptiScaler';   (Ctrl 'CatCntUpscale2').Text = '3 options'
            (Ctrl 'CatTitleQuality').Text  = 'Graphics & World Quality';       (Ctrl 'CatSubQuality').Text  = 'Console profile, RT, textures & effects';     (Ctrl 'CatCntQuality').Text  = '7 options'
            (Ctrl 'CatTitleArabic').Text   = 'Arabic Localization & Language'; (Ctrl 'CatSubArabic').Text   = 'Built-in Arabic translation & font atlas';    (Ctrl 'CatCntArabic').Text   = '3 options'
            (Ctrl 'CatTitleInput').Text    = 'Controls & Fast Input';          (Ctrl 'CatSubInput').Text    = 'Gamepad, prompts, raw mouse & intro skip';    (Ctrl 'CatCntInput').Text    = '4 options'
            (Ctrl 'CatTitleEngine1').Text  = 'GPU & Engine Optimizations';     (Ctrl 'CatSubEngine1').Text  = 'Parallel helpers, barriers & Win11 EcoQoS';   (Ctrl 'CatCntEngine1').Text  = '4 options'
            (Ctrl 'CatTitleEngine2').Text  = 'CPU Threads, Cache & Flags';     (Ctrl 'CatSubEngine2').Text  = 'Worker threads, warm manifest & overrides';   (Ctrl 'CatCntEngine2').Text  = '6 options'

            (Ctrl 'LblRes').Text         = 'Resolution';                (Ctrl 'DescRes').Text         = 'Final output resolution. 1080p is recommended for 8 GB GPUs.'
            (Ctrl 'LblWin').Text         = 'Window Mode';               (Ctrl 'DescWin').Text         = 'Borderless fullscreen gives fast Alt-Tab and smooth presentation.'
            (Ctrl 'LblFps').Text         = 'FPS Limit';                 (Ctrl 'DescFps').Text         = 'Uncapped for max framerate, or cap to reduce GPU heat and fan noise.'
            (Ctrl 'LblVSync').Text       = 'VSync';                     (Ctrl 'DescVSync').Text       = 'Prevents horizontal screen tearing, but can add slight input latency.'
            (Ctrl 'LblTearing').Text     = 'Allow Tearing';             (Ctrl 'DescTearing').Text     = 'Lowers display latency on VRR/high-Hz monitors. Turn off if you see tearing.'
            (Ctrl 'LblPacing').Text      = 'Even Frame Pacing';         (Ctrl 'DescPacing').Text      = 'Spaces frames evenly to eliminate micro-stutter and uneven frame times.'
            (Ctrl 'LblOverlayRow').Text  = 'Performance Overlay';       (Ctrl 'DescOverlayRow').Text  = 'Shows live FPS, frame time, and VRAM usage (toggle anytime with F3).'
            (Ctrl 'LblHideBanner').Text  = 'Hide Shader Progress Bar';  (Ctrl 'DescHideBanner').Text  = 'Hides the top shader compile progress bar while compilation continues.'

            (Ctrl 'LblUp').Text          = 'Upscaler Engine';           (Ctrl 'DescUp').Text          = 'Auto selects the fastest native upscaler supported by your GPU.'
            (Ctrl 'LblUpQ').Text         = 'Upscale Quality';           (Ctrl 'DescUpQ').Text         = 'Balanced gives the best mix of sharp visuals and real FPS gains.'
            (Ctrl 'LblFg').Text          = 'Frame Generation';          (Ctrl 'DescFg').Text          = 'Generates smooth intermediate frames (FSR 2x Async, DLSS FG/MFG, XeSS FG).'
            (Ctrl 'LblLat').Text         = 'Low Latency';               (Ctrl 'DescLat').Text         = 'Auto enables safe GPU latency reduction (Anti-Lag 2 or NVIDIA Reflex).'
            (Ctrl 'LblSharp').Text       = 'Image Sharpening';          (Ctrl 'DescSharp').Text       = 'Sharpens fine texture edges after upscaling.'
            (Ctrl 'LblDlssPreset').Text  = 'DLSS Model Preset';         (Ctrl 'DescDlssPreset').Text  = 'Selects NVIDIA DLSS neural model (K is lighter on older RTX 20/30 cards).'
            (Ctrl 'LblDlss5').Text         = 'DLSS 5 Neural Rendering';   (Ctrl 'DescDlss5').Text         = 'Uses NVIDIA NGX/openNR on RTX, optional local dlss5nr_runtime.dll + HIP SDK 7.x on AMD, or a lightweight shader fallback (honestly labeled) when absent. Press F5 in-game.'
            (Ctrl 'LblDlss5Style').Text    = 'DLSS 5 Style Preset';       (Ctrl 'DescDlss5Style').Text    = 'Visual tone profile (Natural, Photoreal, Cinematic, or Vivid) — editable live via F5.'
            (Ctrl 'LblDlss5Strength').Text = 'DLSS 5 Strength';           (Ctrl 'DescDlss5Strength').Text = 'Overall neural enhancement strength (25%–150%) — editable live in-game via F5.'
            (Ctrl 'LblDlss5Mode').Text     = 'AMD dlss5nr Mode';          (Ctrl 'DescDlss5Mode').Text     = 'Async keeps gameplay FPS responsive via motion reprojection (recommended on RDNA2 / RX 6700 XT); Linear runs every frame synchronously.'
            (Ctrl 'LblDlssgSm86').Text   = 'dlssg_for_sm86 (RTX 20/30)';(Ctrl 'DescDlssgSm86').Text   = 'Optional pre-D3D12 bridge enabling DLSS Frame Gen on RTX 20/30 GPUs.'
            (Ctrl 'LblOptiScaler').Text  = 'OptiScaler Bridge';         (Ctrl 'DescOptiScaler').Text  = 'Loads OptiScaler automatically before D3D12 init from mods\\tools\\optiscaler.'

            (Ctrl 'LblCon').Text         = 'Console Profile';           (Ctrl 'DescCon').Text         = 'Series S saves VRAM and boosts FPS; Series X increases world detail.'
            (Ctrl 'LblRt').Text          = 'RT & VRS Profile';          (Ctrl 'DescRt').Text          = 'Smart RT + VRS keeps reflections and lighting while trimming heavy shadows.'
            (Ctrl 'LblTex').Text         = 'Texture Detail';            (Ctrl 'DescTex').Text         = 'Full for 12 GB+ VRAM GPUs; Medium for 8–10 GB cards.'
            (Ctrl 'LblTexStream').Text   = 'Texture Streaming Quality'; (Ctrl 'DescTexStream').Text   = 'Low reduces VRAM spikes while driving fast through dense areas.'
            (Ctrl 'LblDof').Text         = 'Depth of Field';            (Ctrl 'DescDof').Text         = 'Turning DoF off makes distant scenes crisper and saves GPU frame time.'
            (Ctrl 'LblBlur').Text        = 'Motion Blur';               (Ctrl 'DescBlur').Text        = 'Turning motion blur off keeps camera pans razor-sharp.'
            (Ctrl 'LblWeather').Text     = 'Dynamic Weather Fix';       (Ctrl 'DescWeather').Text     = 'Enable if dynamic weather transitions stop advancing in free roam.'

            (Ctrl 'LblArModRow').Text    = 'Built-in Arabic Pack';      (Ctrl 'DescArModRow').Text    = 'Translates 569K in-game strings via non-destructive runtime hook.'
            (Ctrl 'LblArFont').Text      = 'Arabic Font Atlas';         (Ctrl 'DescArFont').Text      = 'Choose which Arabic typeface renders inside menus and subtitles.'
            (Ctrl 'LblLoc').Text         = 'Original Game Locale';      (Ctrl 'DescLoc').Text         = 'Default game language used when Arabic hook is disabled.'
            (Ctrl 'LblCtrl').Text        = 'Input Controls';            (Ctrl 'DescCtrl').Text        = 'Auto supports Mouse & Keyboard and Gamepads seamlessly.'
            (Ctrl 'LblPrm').Text         = 'Button Prompts';            (Ctrl 'DescPrm').Text         = 'Force Keyboard, PlayStation, or Xbox button icons on screen.'
            (Ctrl 'LblRawMouse').Text    = 'Raw Mouse Input Thread';    (Ctrl 'DescRawMouse').Text    = 'Dedicated raw-input mouse thread eliminates camera turn hitching.'
            (Ctrl 'LblSkipRow').Text     = 'Skip Intro Movies';         (Ctrl 'DescSkipRow').Text     = 'Jumps directly to the main menu on launch.'

            (Ctrl 'LblHeapHelpers').Text = 'Parallel Gunfight View Helpers'; (Ctrl 'DescHeapHelpers').Text = 'Remakes bursts of 64+ heap buffer views across CPU cores (fixes weapon-draw stutter).'
            (Ctrl 'LblKeepSrv').Text     = 'RDNA DCC/HTILE Preservation';    (Ctrl 'DescKeepSrv').Text     = 'Opt-in barrier mode keeping shader-resource compression intact on AMD RDNA GPUs.'
            (Ctrl 'LblMeshGuard').Text   = 'Indirect Mesh Argument Guard';   (Ctrl 'DescMeshGuard').Text   = 'Clamps unfilled indirect mesh records (enable if RX 7900 XT hangs in mesh draws).'
            (Ctrl 'LblEcoQos').Text      = 'Disable Windows 11 EcoQoS';      (Ctrl 'DescEcoQos').Text      = 'Prevents Windows 11 from throttling CPU clocks or 1 ms audio timers.'
            (Ctrl 'LblSubrender').Text   = 'Subrender Worker Threads';       (Ctrl 'DescSubrender').Text   = 'Controls parallel scene recording threads (Auto matches your CPU core count).'
            (Ctrl 'LblManifest').Text    = 'Warm Pipeline Manifest';         (Ctrl 'DescManifest').Text    = 'Skips re-hashing cached pipelines on warm startups for instant boot.'
            (Ctrl 'LblPipelineHold').Text = 'Pipeline Pre-Compile Hold';     (Ctrl 'DescPipelineHold').Text = 'Finishes all queued pipelines at the menu before entering gameplay (0 queued in game, smoother 1% lows).'
            (Ctrl 'LblRebar').Text       = 'Lock-Free ReBAR Direct Writes';  (Ctrl 'DescRebar').Text       = 'Writes announced heap ranges straight into ReBAR VRAM without global mutex stalls.'
            (Ctrl 'LblECore').Text       = 'Hybrid CPU E-Core Offload';      (Ctrl 'DescECore').Text       = 'Pins background DirectStorage and shader workers onto E-cores on hybrid CPUs.'
            (Ctrl 'LblExtra').Text       = 'Extra Environment Flags';        (Ctrl 'DescExtra').Text       = 'Advanced overrides separated by semicolons (e.g. LARP_STALL_S=0).'

            (Ctrl 'ChkEnableMods').Content  = 'Enable Mods on Launch'
            (Ctrl 'TxtModGuide').Text       = 'Every mod runs unmodified with its own original native hotkey — press F12 in-game to manage mods (and F5 for DLSS 5 settings).'
            (Ctrl 'BtnAddLocalMod').Content = '+ Add Local Mod'
            (Ctrl 'BtnOpenModsDir').Content = 'Open Mods Folder'
            (Ctrl 'LblCatalogMods').Text    = "Catalog ($catCnt)"
            (Ctrl 'LblInstalledMods').Text  = 'Installed'
            (Ctrl 'BtnModInstall').Content  = '⬇ Install Mod'
            (Ctrl 'BtnModOpenUrl').Content  = 'Author Page'
            (Ctrl 'BtnModSyncPw').Content   = 'Sync Catalog'
            (Ctrl 'BtnModToggle').Content   = 'Toggle'
            (Ctrl 'BtnModRemove').Content   = 'Remove'
            (Ctrl 'BtnModRefresh').Content  = 'Refresh'

            (Ctrl 'LblStatCache').Text        = 'Shader Cache'
            (Ctrl 'LblStatSaves').Text        = 'Saves / Logs / Benches'
            (Ctrl 'LblStatArabic').Text       = 'Arabic Pack'
            (Ctrl 'LblStatMods').Text         = 'Active Mods'
            (Ctrl 'LblSysHwTitle').Text       = 'Hardware & Graphics Runtimes'
            (Ctrl 'LblSysToolsTitle').Text    = 'Shortcuts, Folders & Maintenance'
            (Ctrl 'BtnShortcutLauncher').Content = '+ Desktop Shortcut'
            (Ctrl 'BtnShortcutDirect').Content   = '+ Direct-Play Shortcut'
            (Ctrl 'BtnOpenSaves').Content     = 'Saves Folder'
            (Ctrl 'BtnLatestLog').Content     = 'Latest Log'
            (Ctrl 'BtnLatestBench').Content   = 'Latest Benchmark'
            (Ctrl 'BtnEditBindings').Content  = 'Key Bindings'
            (Ctrl 'BtnAddDlss').Content       = 'Add NVIDIA DLSS'
            (Ctrl 'BtnCleanLogs').Content     = 'Clean Logs'
            (Ctrl 'BtnResetCache').Content    = 'Clear Cache'
            (Ctrl 'LblAutoHygiene').Text      = 'Auto-clean old run logs and crash dumps on every launch'
        }

        $playBtn = Ctrl 'BtnPlay'; $playBtn.ApplyTemplate() | Out-Null
        $playTxt = $playBtn.Template.FindName('TxtPlayBtn', $playBtn)
        if ($playTxt) { $playTxt.Text = if ($isAr) { '▶   تشغيل اللعبة' } else { '▶   PLAY GAME' } }

        Update-PageHeader
        Refresh-HardwareHeader
    }

    function Build-CatalogRowVisual($cm, [bool]$isAr) {
        $sp = New-Object System.Windows.Controls.StackPanel
        $top = New-Object System.Windows.Controls.DockPanel; $top.LastChildFill = $true
        $badgeTxt = switch ($cm.compat) {
            'builtin'     { if ($isAr) { 'مدمج بالمحرك' } else { 'Built-in' } }
            'direct_dll'  { if ($isAr) { 'تثبيت مباشر' } else { 'Direct Install' } }
            'vise_plugin' { if ($isAr) { 'يتطلب الإطار الأساسي' } else { 'Requires VISE' } }
            default       { if ($isAr) { 'أداة مستقلة' } else { 'Standalone' } }
        }
        $pill = New-Object System.Windows.Controls.Border
        $pill.Background = if ($cm.compat -in 'direct_dll','builtin') { $bc.ConvertFromString('#2CE84D7B') } else { $bc.ConvertFromString('#1FFFFFFF') }
        $pill.CornerRadius = [System.Windows.CornerRadius]::new(6)
        $pill.Padding = [System.Windows.Thickness]::new(7, 2, 7, 2)
        $pill.Margin = [System.Windows.Thickness]::new(6, 0, 0, 0)
        [System.Windows.Controls.DockPanel]::SetDock($pill, [System.Windows.Controls.Dock]::Right)
        $pt = New-Object System.Windows.Controls.TextBlock
        $pt.Text = $badgeTxt; $pt.FontSize = 9.8; $pt.FontWeight = 'Bold'
        $pt.Foreground = if ($cm.compat -in 'direct_dll','builtin') { $brGold } else { $brMuted }
        $pill.Child = $pt; [void]$top.Children.Add($pill)

        $dispName = if ($isAr -and $cm.name_ar) { [string]$cm.name_ar } elseif ($cm.name_en) { [string]$cm.name_en } else { [string]$cm.name }
        $typeTxt  = if ($isAr -and $cm.type_ar) { [string]$cm.type_ar } elseif ($cm.type_en) { [string]$cm.type_en } else { '' }
        $tTitle = New-Object System.Windows.Controls.TextBlock
        $tTitle.Text = if ($typeTxt) { "$dispName  ·  $typeTxt" } else { $dispName }
        $tTitle.FontSize = 12; $tTitle.FontWeight = 'Bold'; $tTitle.Foreground = $brWhite; $tTitle.TextTrimming = 'CharacterEllipsis'
        [void]$top.Children.Add($tTitle); [void]$sp.Children.Add($top)

        $shortDesc = if ($isAr -and $cm.desc_ar) { [string]$cm.desc_ar } else { [string]$cm.desc_en }
        $tDesc = New-Object System.Windows.Controls.TextBlock
        $tDesc.Text = $shortDesc; $tDesc.FontSize = 10.8; $tDesc.Foreground = $brMuted
        $tDesc.TextWrapping = 'Wrap'; $tDesc.Margin = [System.Windows.Thickness]::new(0, 3, 0, 0)
        [void]$sp.Children.Add($tDesc)
        return $sp
    }

    function Refresh-ModsUI {
        $isAr = ($s.UiLanguage -eq 'العربية')
        $script:InstalledItems = @(Get-InstalledMods)
        $lstI = Ctrl 'LstInstalledMods'; $lstI.Items.Clear()
        foreach ($im in $script:InstalledItems) {
            $sp = New-Object System.Windows.Controls.StackPanel; $sp.Orientation = 'Horizontal'
            $stTxt = if ($im.Kind -eq 'tool') { if ($isAr) { 'أداة' } else { 'Tool' } } elseif ($im.Enabled) { if ($isAr) { 'مفعّل' } else { 'Active' } } else { if ($isAr) { 'معطّل' } else { 'Off' } }
            $tb1 = New-Object System.Windows.Controls.TextBlock; $tb1.Text = "● $stTxt  "; $tb1.FontSize = 10.8; $tb1.FontWeight = 'Bold'; $tb1.Foreground = if ($im.Enabled) { $brGreen } else { $brMuted }
            $unit = if ($isAr) { 'كيلوبايت' } else { 'KB' }
            $tb2 = New-Object System.Windows.Controls.TextBlock; $tb2.Text = "$($im.Name) ($($im.SizeKB) $unit)"; $tb2.FontSize = 11.2; $tb2.Foreground = $brWhite
            [void]$sp.Children.Add($tb1); [void]$sp.Children.Add($tb2); [void]$lstI.Items.Add($sp)
        }
        if ($script:InstalledItems.Count -eq 0) {
            $emp = New-Object System.Windows.Controls.TextBlock
            $emp.Text = if ($isAr) { 'لا توجد مودات مثبّتة بعد — اختر أي مود واضغط «تثبيت المود».' } else { 'No mods installed yet — pick any mod on the left and click Install.' }
            $emp.FontSize = 11.2; $emp.Foreground = $brMuted; $emp.TextWrapping = 'Wrap'
            [void]$lstI.Items.Add($emp)
        }
        (Ctrl 'TxtInstalledCount').Text = "$($script:InstalledItems.Count)"

        $catIdx = (Ctrl 'CbModCat').SelectedIndex
        $catPick = if ($catIdx -ge 0 -and $catIdx -lt $ModCategorySpecs.Count) { [string]$ModCategorySpecs[$catIdx].Key } else { 'all' }
        $q = ((Ctrl 'TxtModSearch').Text).Trim().ToLower()
        $lstC = Ctrl 'LstCatalogMods'; $prevIdx = $lstC.SelectedIndex; $lstC.Items.Clear()
        $filtered = [System.Collections.Generic.List[object]]::new()
        foreach ($cm in $script:CatalogMods) {
            $catOk = ($catPick -eq 'all' -or ($catPick -eq 'hooks' -and $cm.category -eq 'hooks') -or ($catPick -eq 'menus' -and $cm.category -eq 'menus') -or
                ($catPick -eq 'gameplay' -and $cm.category -in 'gameplay','camera') -or ($catPick -eq 'graphics' -and $cm.category -in 'graphics','localizations') -or ($catPick -eq 'multiplayer' -and $cm.category -eq 'multiplayer'))
            if (-not $catOk) { continue }
            $nAr = if ($cm.name_ar) { [string]$cm.name_ar } else { '' }
            if ($q -and ($cm.name.ToLower() -notlike "*$q*") -and ($nAr -notlike "*$q*") -and ($cm.desc_en.ToLower() -notlike "*$q*") -and ($cm.desc_ar -notlike "*$q*")) { continue }
            $filtered.Add($cm); [void]$lstC.Items.Add((Build-CatalogRowVisual $cm $isAr))
        }
        $script:FilteredCatalog = @($filtered)
        if ($script:FilteredCatalog.Count -gt 0) {
            $lstC.SelectedIndex = if ($prevIdx -ge 0 -and $prevIdx -lt $script:FilteredCatalog.Count) { $prevIdx } else { 0 }
        }
        Update-SelectedModDetail
    }

    function Update-SelectedModDetail {
        $idx = (Ctrl 'LstCatalogMods').SelectedIndex
        if ($idx -lt 0 -or $idx -ge $script:FilteredCatalog.Count) { return }
        $m = $script:FilteredCatalog[$idx]; $isAr = ($s.UiLanguage -eq 'العربية')
        $dispName = if ($isAr -and $m.name_ar) { [string]$m.name_ar } elseif ($m.name_en) { [string]$m.name_en } else { [string]$m.name }
        $desc = if ($isAr -and $m.desc_ar) { [string]$m.desc_ar } else { [string]$m.desc_en }
        $how  = if ($isAr -and $m.how_ar)  { [string]$m.how_ar }  elseif ($m.how_en) { [string]$m.how_en } else { '' }
        (Ctrl 'TxtModDetTitle').Text = $dispName
        (Ctrl 'TxtModDetMeta').Text  = if ($isAr) { if ($m.compat -eq 'builtin') { 'مدمج بالمحرك' } else { 'مفتوح المصدر' } } else { if ($m.repo) { "$($m.repo) · $($m.license)" } else { "$($m.license)" } }
        (Ctrl 'TxtModDetWhat').Text  = if ($isAr) { "الوصف: $desc" } else { "What it does: $desc" }
        (Ctrl 'TxtModDetHow').Text   = if ($how) { if ($isAr) { "الاستخدام: $how" } else { "How to use: $how" } } else { '' }
    }

    function Refresh-HardwareHeader {
        $isAr = ($s.UiLanguage -eq 'العربية')
        if ($isAr) {
            (Ctrl 'TxtSysMyPc').FlowDirection = [System.Windows.FlowDirection]::RightToLeft
            (Ctrl 'TxtSysMyPc').Text  = "ذاكرة البطاقة الرسومية: $($hw.VramGB) جيجابايت  ·  الذاكرة العشوائية: $($hw.RamGB) جيجابايت  ·  المعالج: $($hw.Threads) خيط معالجة  ·  التقييم: $($hw.Score)% ($($hw.TierAr))"
            (Ctrl 'StatArabic').Text  = if ($hw.ArabicReady) { "569 ألف نص · $($hw.ArabicFonts) خطوط" } else { 'غير مثبت' }
            (Ctrl 'TxtRtFsr').Text    = if ($hw.FsrReady)    { '● مكتبة رفع الدقة القياسية جاهزة' } else { '○ مكتبة رفع الدقة غير موجودة' }
            (Ctrl 'TxtRtDlss').Text   = if ($hw.DlssSrReady) { '● مكتبة إنفيديا جاهزة' } else { '○ مكتبة إنفيديا اختيارية' }
            (Ctrl 'TxtRtXess').Text   = if ($hw.XessSrReady) { '● مكتبة إنتل جاهزة' } else { '○ مكتبة إنتل اختيارية' }
            (Ctrl 'TxtRtArabic').Text = if ($hw.ArabicReady) { '● التعريب المدمج جاهز' } else { '○ التعريب غير مثبت' }
        } else {
            (Ctrl 'TxtSysMyPc').FlowDirection = [System.Windows.FlowDirection]::LeftToRight
            (Ctrl 'TxtSysMyPc').Text  = "$($hw.Gpu) ($($hw.VramGB) GB VRAM, $($hw.Gen))  ·  $($hw.Cpu) ($($hw.Threads)T)  ·  $($hw.RamGB) GB RAM  ·  $($hw.Os)"
            (Ctrl 'StatArabic').Text  = if ($hw.ArabicReady) { "569K Strings · $($hw.ArabicFonts) Fonts" } else { 'Not Installed' }
            (Ctrl 'TxtRtFsr').Text    = if ($hw.FsrReady)    { '● AMD FSR 3.1/4 Ready' } else { '○ AMD FSR Missing' }
            (Ctrl 'TxtRtDlss').Text   = if ($hw.DlssSrReady) { if ($hw.DlssFgReady) { '● NVIDIA DLSS SR + FG Ready' } else { '● NVIDIA DLSS SR Ready' } } else { '○ NVIDIA DLSS Optional' }
            (Ctrl 'TxtRtXess').Text   = if ($hw.XessSrReady) { if ($hw.XessFgReady) { '● Intel XeSS 2 + FG Ready' } else { '● Intel XeSS 2 Ready' } } else { '○ Intel XeSS Optional' }
            (Ctrl 'TxtRtArabic').Text = if ($hw.ArabicReady) { '● Built-in Arabic Pack Ready' } else { '○ Arabic Pack Missing' }
        }
    }

    function Refresh-Storage([bool]$computeCacheSize = $false) {
        $isAr = ($s.UiLanguage -eq 'العربية')
        $st = Get-StorageStats $computeCacheSize
        if ($null -ne $st.CacheMB) {
            (Ctrl 'StatCache').Text = if ($st.CacheMB -gt 0) { if ($isAr) { "$($st.CacheMB) ميجابايت" } else { "$($st.CacheMB) MB" } } else { if ($isAr) { 'فارغ' } else { 'Empty (0 MB)' } }
        } else {
            (Ctrl 'StatCache').Text = if ($st.CacheWarm) { if ($isAr) { 'جاهز وسريع' } else { 'Warm & Ready' } } else { if ($isAr) { 'جديد' } else { 'Clean' } }
        }
        (Ctrl 'StatSaves').Text = "$($st.SaveCount) / $($st.LogCount) / $($st.BenchCount)"
        (Ctrl 'StatMods').Text  = if ($isAr) { "$($st.ModsActive) مفعّل" } else { "$($st.ModsActive) Active" }
        Refresh-HardwareHeader
    }

    function Load-Form {
        $script:Suppress = $true
        try {
            (Ctrl 'CbUiLanguage').SelectedItem = $s.UiLanguage
            foreach ($k in $LocalizedChoiceSpecs.Keys) {
                $cb = Ctrl "Cb$k"
                if ($cb) { $cb.SelectedIndex = Find-SpecIndex $LocalizedChoiceSpecs[$k] ([string]$s[$k]) }
            }
            (Ctrl 'CbQuickRes').SelectedIndex = Find-SpecIndex $LocalizedChoiceSpecs['Resolution']     ([string]$s.Resolution)
            (Ctrl 'CbQuickUp').SelectedIndex  = Find-SpecIndex $LocalizedChoiceSpecs['Upscaler']       ([string]$s.Upscaler)
            (Ctrl 'CbQuickUpQ').SelectedIndex = Find-SpecIndex $LocalizedChoiceSpecs['UpscaleQuality'] ([string]$s.UpscaleQuality)
            (Ctrl 'CbQuickFg').SelectedIndex  = Find-SpecIndex $LocalizedChoiceSpecs['FrameGen']       ([string]$s.FrameGen)
            (Ctrl 'CbQuickFps').SelectedIndex        = Find-SpecIndex $LocalizedChoiceSpecs['FrameRate']  ([string]$s.FrameRate)
            (Ctrl 'CbQuickDlss5').SelectedIndex      = Find-SpecIndex $LocalizedChoiceSpecs['Dlss5']      ([string]$s.Dlss5)
            (Ctrl 'CbQuickDlss5Style').SelectedIndex = Find-SpecIndex $LocalizedChoiceSpecs['Dlss5Style'] ([string]$s.Dlss5Style)

            (Ctrl 'ChkArabicMod').IsChecked          = ($s.ArabicMod -eq 'On')
            (Ctrl 'ChkArabicModSet').IsChecked       = ($s.ArabicMod -eq 'On')
            (Ctrl 'ChkEnableMods').IsChecked         = ($s.EnableMods -eq 'On')
            (Ctrl 'ChkOverlay').IsChecked            = ($s.Overlay -eq 'On')
            (Ctrl 'ChkOverlaySet').IsChecked         = ($s.Overlay -eq 'On')
            (Ctrl 'ChkSkipIntro').IsChecked          = ($s.SkipIntro -eq 'On')
            (Ctrl 'ChkSkipIntroSet').IsChecked       = ($s.SkipIntro -eq 'On')
            (Ctrl 'ChkAutoHygiene').IsChecked        = ($s.AutoHygiene -eq 'On')
            (Ctrl 'ChkVSync').IsChecked              = ($s.VSync -eq 'On')
            (Ctrl 'ChkAllowTearing').IsChecked       = ($s.AllowTearing -eq 'On')
            (Ctrl 'ChkEvenPacing').IsChecked         = ($s.EvenPacing -eq 'On')
            (Ctrl 'ChkHidePipelineBanner').IsChecked = ($s.HidePipelineBanner -eq 'On')
            (Ctrl 'ChkWeatherFix').IsChecked         = ($s.WeatherFix -eq 'On')
            (Ctrl 'ChkRawMouseThread').IsChecked     = ($s.RawMouseThread -eq 'On')
            (Ctrl 'ChkHeapPassHelpers').IsChecked    = ($s.HeapPassHelpers -eq 'On')
            (Ctrl 'ChkKeepSrvLayout').IsChecked      = ($s.KeepSrvLayout -eq 'On')
            (Ctrl 'ChkGuardMeshIndirect').IsChecked  = ($s.GuardMeshIndirect -eq 'On')
            (Ctrl 'ChkDisableEcoQos').IsChecked      = ($s.DisableEcoQos -eq 'On')
            (Ctrl 'ChkRebarLockFree').IsChecked      = ($s.RebarLockFree -eq 'On')
            (Ctrl 'ChkECoreOffload').IsChecked       = ($s.ECoreOffload -eq 'On')

            (Ctrl 'TxtGameDir').Text          = $s.GameDir
            (Ctrl 'TxtExtra').Text            = $s.Extra
        } finally { $script:Suppress = $false }
    }

    function Read-Form {
        if ($null -ne (Ctrl 'CbUiLanguage').SelectedItem) { $s.UiLanguage = [string](Ctrl 'CbUiLanguage').SelectedItem }
        foreach ($k in $LocalizedChoiceSpecs.Keys) {
            $cb = Ctrl "Cb$k"
            if ($cb) {
                $idx = $cb.SelectedIndex; $specs = $LocalizedChoiceSpecs[$k]
                if ($idx -ge 0 -and $idx -lt $specs.Count) { $s[$k] = [string]$specs[$idx].Key }
            }
        }
        $s.ArabicMod          = if ((Ctrl 'ChkArabicMod').IsChecked)          { 'On' } else { 'Off' }
        $s.EnableMods         = if ((Ctrl 'ChkEnableMods').IsChecked)         { 'On' } else { 'Off' }
        $s.Overlay            = if ((Ctrl 'ChkOverlay').IsChecked)            { 'On' } else { 'Off' }
        $s.SkipIntro          = if ((Ctrl 'ChkSkipIntro').IsChecked)          { 'On' } else { 'Off' }
        $s.AutoHygiene        = if ((Ctrl 'ChkAutoHygiene').IsChecked)        { 'On' } else { 'Off' }
        $s.VSync              = if ((Ctrl 'ChkVSync').IsChecked)              { 'On' } else { 'Off' }
        $s.AllowTearing       = if ((Ctrl 'ChkAllowTearing').IsChecked)       { 'On' } else { 'Off' }
        $s.EvenPacing         = if ((Ctrl 'ChkEvenPacing').IsChecked)         { 'On' } else { 'Off' }
        $s.HidePipelineBanner = if ((Ctrl 'ChkHidePipelineBanner').IsChecked) { 'On' } else { 'Off' }
        $s.WeatherFix         = if ((Ctrl 'ChkWeatherFix').IsChecked)         { 'On' } else { 'Off' }
        $s.RawMouseThread     = if ((Ctrl 'ChkRawMouseThread').IsChecked)     { 'On' } else { 'Off' }
        $s.HeapPassHelpers    = if ((Ctrl 'ChkHeapPassHelpers').IsChecked)    { 'On' } else { 'Off' }
        $s.KeepSrvLayout      = if ((Ctrl 'ChkKeepSrvLayout').IsChecked)      { 'On' } else { 'Off' }
        $s.GuardMeshIndirect  = if ((Ctrl 'ChkGuardMeshIndirect').IsChecked)  { 'On' } else { 'Off' }
        $s.DisableEcoQos      = if ((Ctrl 'ChkDisableEcoQos').IsChecked)      { 'On' } else { 'Off' }
        $s.RebarLockFree      = if ((Ctrl 'ChkRebarLockFree').IsChecked)      { 'On' } else { 'Off' }
        $s.ECoreOffload       = if ((Ctrl 'ChkECoreOffload').IsChecked)       { 'On' } else { 'Off' }
        $s.GameDir            = (Ctrl 'TxtGameDir').Text.Trim()
        $s.Extra              = (Ctrl 'TxtExtra').Text.Trim()
    }

    function Apply-Preset([string]$id) {
        $script:TrimUndoState = $null
        if ($id -eq 'custom') { $s.ActivePreset = 'custom'; Switch-Tab 'Settings'; return }
        $s.Resolution    = if ($hw.VramGB -gt 0 -and $hw.VramGB -le 8) { '1080p' } else { '1440p' }
        $s.TextureDetail = if ($hw.VramGB -eq 0 -or $hw.VramGB -ge 12) { 'Full' } else { 'Medium' }
        $s.Upscaler      = 'Auto (Best for GPU)'; $s.FrameRate = 'Uncapped'; $s.MotionBlur = 'Off'; $s.DepthOfField = 'Off'
        $s.AntiLag = 'Auto'; $s.Dlss5 = 'Off'; $s.Dlss5Mode = 'Async'; $s.DlssgSm86 = 'Off'; $s.OptiScaler = 'Off'
        if ($id -eq '1') {
            $s.UpscaleQuality = 'Balanced (58%)'; $s.RenderProfile = 'Smart RT + VRS'; $s.Sharpening = '0.5'; $s.FrameGen = 'Off'
        } elseif ($id -eq 'perf') {
            $s.UpscaleQuality = 'Performance (50%)'; $s.RenderProfile = 'Fast RT + VRS'; $s.Sharpening = '0.6'; $s.FrameGen = 'Off'
        } else {
            $s.UpscaleQuality = 'Quality (67%)'; $s.RenderProfile = 'Full RT + VRS'; $s.Sharpening = '0.4'
            $s.FrameGen = if ($hw.Vendor -eq 'NVIDIA' -and $hw.DlssFgReady -and $hw.Gen -in 'Blackwell','Ada') { 'DLSS FG 2x' } else { 'FSR 2x Smooth (Async)' }
        }
        $s.ActivePreset = $id
        Load-Form; Refresh-UI
        if (-not $SmokeTest -and -not $CaptureOut) { try { Save-Settings $s } catch {} }
    }

    function Invoke-BrowseGameDir {
        try {
            $isAr = ($s.UiLanguage -eq 'العربية')
            Add-Type -AssemblyName System.Windows.Forms
            $d = New-Object Windows.Forms.FolderBrowserDialog
            $d.Description = if ($isAr) { 'اختر مجلد ملفات اللعبة' } else { 'Select your game folder (containing MicrosoftGame.Config)' }
            if ($s.GameDir -and (Test-Path -LiteralPath $s.GameDir)) { $d.SelectedPath = $s.GameDir }
            if ($d.ShowDialog() -eq 'OK') {
                (Ctrl 'TxtGameDir').Text = $d.SelectedPath
                Read-Form
                if (-not $SmokeTest -and -not $CaptureOut) { Save-Settings $s }
                Refresh-UI
            }
        } catch { Write-UiErrorLog 'Invoke-BrowseGameDir' $_.Exception }
    }

    function Refresh-UI {
        if ($script:Suppress) { return }
        Read-Form
        $isAr = ($s.UiLanguage -eq 'العربية')
        $l = Get-Launch $hw $s
        Apply-UiStrings

        (Ctrl 'CbArabicFont').IsEnabled = ($s.ArabicMod -eq 'On')
        (Ctrl 'TxtFooterSummary').Text  = if ($isAr) { $l.SummaryAr } else { $l.SummaryEn }

        # Preset segmented control highlight
        $presetId = Get-DetectedPreset $s; $s.ActivePreset = $presetId
        foreach ($pair in @(@('1','BtnPreset1'),@('perf','BtnPresetPerf'),@('2','BtnPreset2'),@('custom','BtnPresetCustom'))) {
            $b = Ctrl $pair[1]; $on = ($presetId -eq $pair[0])
            $b.Background = if ($on) { $brSunset } else { $brTrans }
            $b.Foreground = if ($on) { $brDarkInk } else { $brMuted }
            $b.FontWeight = if ($on) { 'Black' } else { 'SemiBold' }
        }
        (Ctrl 'HintQuickPreset').Text = if ($isAr) {
            switch ($presetId) {
                '1'    { 'توازن ذكي بين أعلى إطارات حقيقية وجودة الإضاءة والانعكاسات.' }
                'perf' { 'أقصى عدد إطارات حقيقية بدون توليد للبطاقات المتوسطة.' }
                '2'    { 'جودة كاملة مع مضاعفة إطارات ناعمة غير متزامنة.' }
                default{ 'إعدادات مخصّصة يدوياً — اضغط على «جميع الإعدادات» للتعديل.' }
            }
        } else {
            switch ($presetId) {
                '1'    { 'Balanced mix of real FPS, Smart RT + VRS, and crisp visuals.' }
                'perf' { 'Maximum real native FPS with lightweight shadows and VRS.' }
                '2'    { 'Full RT quality paired with smooth async 2x Frame Generation.' }
                default{ 'Custom settings mix — open Settings to tune every knob.' }
            }
        }

        # Console segmented control highlight
        foreach ($pair in @(@('Series S','BtnConS'),@('Series X','BtnConX'))) {
            $b = Ctrl $pair[1]; $on = ($s.Console -eq $pair[0])
            $b.Background = if ($on) { $brSegActive } else { $brTrans }
            $b.Foreground = if ($on) { $brWhite } else { $brMuted }
        }

        # Live Facts Strip + Footer Readiness
        $warm  = Test-CachePresent
        $ready = (Test-Path -LiteralPath $Exe) -and $s.GameDir -and (Set-Title $s.GameDir) -and (Test-Path -LiteralPath (Join-Path $s.GameDir $script:GameExeName))
        (Ctrl 'DotFactGame').Fill     = if ($ready) { $brGreen } else { $brRose }
        (Ctrl 'DotFactRuntimes').Fill = if ($hw.FsrReady) { $brGreen } else { $brGold }
        (Ctrl 'DotFactShaders').Fill  = if ($warm) { $brGreen } else { $brGold }
        (Ctrl 'DotFactArabic').Fill   = if ($hw.ArabicReady -and $s.ArabicMod -eq 'On') { $brGreen } else { $brGold }

        if ($isAr) {
            (Ctrl 'TxtFactGame').Text     = if ($ready) { 'مجلد اللعبة جاهز' } else { 'اختر مجلد اللعبة' }
            (Ctrl 'TxtFactRuntimes').Text = if ($hw.FsrReady) { 'المكتبات الرسومية جاهزة' } else { 'فحص المكتبات' }
            (Ctrl 'TxtFactShaders').Text  = if ($warm) { 'الشيدرات جاهزة وسريعة' } else { 'أول تشغيل يبني الشيدرات' }
            (Ctrl 'TxtFactArabic').Text   = if ($s.ArabicMod -eq 'On' -and $hw.ArabicReady) { 'التعريب مفعّل' } else { 'التعريب متاح' }
        } else {
            (Ctrl 'TxtFactGame').Text     = if ($ready) { 'Game folder ready' } else { 'Select game folder' }
            (Ctrl 'TxtFactRuntimes').Text = if ($hw.FsrReady) { 'Runtimes verified' } else { 'Check runtimes' }
            (Ctrl 'TxtFactShaders').Text  = if ($warm) { 'Shaders ready' } else { 'First launch caches shaders' }
            (Ctrl 'TxtFactArabic').Text   = if ($s.ArabicMod -eq 'On' -and $hw.ArabicReady) { 'Arabic pack active' } else { 'Arabic pack available' }
        }

        if ($ready) {
            (Ctrl 'DotReady').Fill = $brGreen
            (Ctrl 'TxtReady').Text = if ($isAr) { 'جاهز للتشغيل · كل الملفات الأساسية سليمة' } else { "Ready to Play · $($hw.ShortGpu) ($($hw.VramGB) GB)" }
        } else {
            (Ctrl 'DotReady').Fill = $brRose
            (Ctrl 'TxtReady').Text = if ($isAr) { 'حدّد مجلد ملفات اللعبة أولاً لبدء التشغيل' } else { 'Select your game folder first to enable Play' }
        }

        Update-VramFitUI
        if ($script:ModsLoaded) { Refresh-ModsUI }
    }

    # === MIRROR MAPS (ZERO .GetNewClosure() — SHARED $script:Suppress GUARANTEED!) ===
    $script:ComboMirrors = @{
        'CbQuickRes'       = 'CbResolution'
        'CbResolution'     = 'CbQuickRes'
        'CbQuickUp'        = 'CbUpscaler'
        'CbUpscaler'       = 'CbQuickUp'
        'CbQuickUpQ'       = 'CbUpscaleQuality'
        'CbUpscaleQuality' = 'CbQuickUpQ'
        'CbQuickFg'        = 'CbFrameGen'
        'CbFrameGen'       = 'CbQuickFg'
        'CbQuickFps'        = 'CbFrameRate'
        'CbFrameRate'       = 'CbQuickFps'
        'CbQuickDlss5'      = 'CbDlss5'
        'CbDlss5'           = 'CbQuickDlss5'
        'CbQuickDlss5Style' = 'CbDlss5Style'
        'CbDlss5Style'      = 'CbQuickDlss5Style'
    }
    $script:CheckMirrors = @{
        'ChkArabicMod'    = 'ChkArabicModSet'
        'ChkArabicModSet' = 'ChkArabicMod'
        'ChkOverlay'      = 'ChkOverlaySet'
        'ChkOverlaySet'   = 'ChkOverlay'
        'ChkSkipIntro'    = 'ChkSkipIntroSet'
        'ChkSkipIntroSet' = 'ChkSkipIntro'
    }

    function Sync-MirroredCombo($sender) {
        if ($script:Suppress -or $null -eq $sender) { return }
        $script:TrimUndoState = $null
        $partnerName = $script:ComboMirrors[[string]$sender.Name]
        if ($partnerName) {
            $partner = Ctrl $partnerName
            if ($partner -and $partner.SelectedIndex -ne $sender.SelectedIndex -and $sender.SelectedIndex -ge 0 -and $sender.SelectedIndex -lt $partner.Items.Count) {
                $script:Suppress = $true
                try { $partner.SelectedIndex = $sender.SelectedIndex } finally { $script:Suppress = $false }
            }
        }
        Refresh-UI
    }

    function Sync-MirroredCheck($sender) {
        if ($script:Suppress -or $null -eq $sender) { return }
        $partnerName = $script:CheckMirrors[[string]$sender.Name]
        if ($partnerName) {
            $partner = Ctrl $partnerName
            if ($partner -and $partner.IsChecked -ne $sender.IsChecked) {
                $script:Suppress = $true
                try { $partner.IsChecked = $sender.IsChecked } finally { $script:Suppress = $false }
            }
        }
        Refresh-UI
    }

    # === WIRE EVENTS (100% CRASH-SAFE) ===
    (Ctrl 'DragBar').Add_MouseLeftButtonDown({
        param($sender, $ev)
        if ($ev.OriginalSource -is [System.Windows.Controls.Primitives.ButtonBase]) { return }
        if ($ev.ClickCount -eq 2) {
            $win.WindowState = if ($win.WindowState -eq 'Maximized') { 'Normal' } else { 'Maximized' }
            return
        }
        try { $win.DragMove() } catch {}
    })
    (Ctrl 'BtnMin').Add_Click({ $win.WindowState = 'Minimized' })
    (Ctrl 'BtnMax').Add_Click({ $win.WindowState = if ($win.WindowState -eq 'Maximized') { 'Normal' } else { 'Maximized' } })
    (Ctrl 'BtnClose').Add_Click({ $win.Close() })

    (Ctrl 'BtnNavPlay').Add_Click({ Switch-Tab 'Play' })
    (Ctrl 'BtnNavSettings').Add_Click({ Switch-Tab 'Settings' })
    (Ctrl 'BtnNavMods').Add_Click({ Switch-Tab 'Mods' })
    (Ctrl 'BtnNavSystem').Add_Click({ Switch-Tab 'System' })
    (Ctrl 'CardRailPc').Add_MouseLeftButtonUp({ Switch-Tab 'System' })
    (Ctrl 'BtnAllSettings').Add_Click({ Switch-Tab 'Settings' })

    (Ctrl 'BtnFactGame').Add_Click({ Invoke-BrowseGameDir })
    (Ctrl 'BtnFactRuntimes').Add_Click({ Switch-Tab 'System' })
    (Ctrl 'BtnFactShaders').Add_Click({ Switch-Tab 'System' })
    (Ctrl 'BtnFactArabic').Add_Click({ Switch-Tab 'Mods' })

    (Ctrl 'BtnSetAll').Add_Click({ Switch-SettingsFilter 'All' })
    (Ctrl 'BtnSetDisplay').Add_Click({ Switch-SettingsFilter 'Display' })
    (Ctrl 'BtnSetUpscale').Add_Click({ Switch-SettingsFilter 'Upscale' })
    (Ctrl 'BtnSetQuality').Add_Click({ Switch-SettingsFilter 'Quality' })
    (Ctrl 'BtnSetControls').Add_Click({ Switch-SettingsFilter 'Controls' })
    (Ctrl 'BtnSetEngine').Add_Click({ Switch-SettingsFilter 'Engine' })

    (Ctrl 'BtnPreset1').Add_Click({ Apply-Preset '1' })
    (Ctrl 'BtnPresetPerf').Add_Click({ Apply-Preset 'perf' })
    (Ctrl 'BtnPreset2').Add_Click({ Apply-Preset '2' })
    (Ctrl 'BtnPresetCustom').Add_Click({ Apply-Preset 'custom' })
    (Ctrl 'BtnResetOptimal').Add_Click({ Apply-Preset '1' })

    (Ctrl 'BtnConS').Add_Click({ $s.Console = 'Series S'; Load-Form; Refresh-UI })
    (Ctrl 'BtnConX').Add_Click({ $s.Console = 'Series X'; Load-Form; Refresh-UI })

    # Trim-to-fit / Undo
    (Ctrl 'BtnTrimFit').Add_Click({
        $script:TrimUndoState = [ordered]@{
            Console = $s.Console; Resolution = $s.Resolution; TextureDetail = $s.TextureDetail
            FrameGen = $s.FrameGen; Dlss5 = $s.Dlss5; UpscaleQuality = $s.UpscaleQuality
        }
        $s.Dlss5 = 'Off'
        if ((Measure-VramFit $hw $s).Verdict -eq 'over') { $s.FrameGen = 'Off' }
        if ((Measure-VramFit $hw $s).Verdict -eq 'over') { $s.Console = 'Series S' }
        if ((Measure-VramFit $hw $s).Verdict -eq 'over' -and $s.Resolution -eq '2160p') { $s.Resolution = '1440p' }
        if ((Measure-VramFit $hw $s).Verdict -eq 'over') { $s.TextureDetail = 'Medium' }
        if ((Measure-VramFit $hw $s).Verdict -eq 'over') { $s.UpscaleQuality = 'Performance (50%)' }
        Load-Form; Refresh-UI
    })
    (Ctrl 'BtnUndoFit').Add_Click({
        if ($null -ne $script:TrimUndoState) {
            foreach ($k in $script:TrimUndoState.Keys) { $s[$k] = $script:TrimUndoState[$k] }
            $script:TrimUndoState = $null
            Load-Form; Refresh-UI
        }
    })

    (Ctrl 'CbUiLanguage').Add_SelectionChanged({
        if ($script:Suppress) { return }
        Read-Form; Populate-LocalizedCombos; Refresh-UI
        if ($script:ActiveTab -eq 'System') { Refresh-Storage $false }
    })

    foreach ($cn in $script:ComboMirrors.Keys) {
        $cb = Ctrl $cn
        if ($cb) { $cb.Add_SelectionChanged({ param($sender, $ev); Sync-MirroredCombo $sender }) }
    }
    foreach ($k in $LocalizedChoiceSpecs.Keys) {
        $cn = "Cb$k"
        if ($script:ComboMirrors.ContainsKey($cn)) { continue }
        $cb = Ctrl $cn
        if ($cb) { $cb.Add_SelectionChanged({ if (-not $script:Suppress) { $script:TrimUndoState = $null; Refresh-UI } }) }
    }

    foreach ($kn in $script:CheckMirrors.Keys) {
        $ck = Ctrl $kn
        if ($ck) {
            $ck.Add_Checked({ param($sender, $ev); Sync-MirroredCheck $sender })
            $ck.Add_Unchecked({ param($sender, $ev); Sync-MirroredCheck $sender })
        }
    }
    foreach ($chk in @('ChkEnableMods','ChkAutoHygiene','ChkVSync','ChkAllowTearing','ChkEvenPacing','ChkHidePipelineBanner','ChkWeatherFix','ChkRawMouseThread','ChkHeapPassHelpers','ChkKeepSrvLayout','ChkGuardMeshIndirect','ChkDisableEcoQos','ChkRebarLockFree','ChkECoreOffload')) {
        $ck = Ctrl $chk
        if ($ck) {
            $ck.Add_Checked({ if (-not $script:Suppress) { Refresh-UI } })
            $ck.Add_Unchecked({ if (-not $script:Suppress) { Refresh-UI } })
        }
    }
    (Ctrl 'TxtGameDir').Add_TextChanged({ if (-not $script:Suppress) { Refresh-UI } })
    (Ctrl 'TxtExtra').Add_TextChanged({ if (-not $script:Suppress) { Refresh-UI } })

    function Invoke-CreateShortcut([bool]$direct) {
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            $r = New-DesktopShortcut -DirectLaunch:$direct -isAr:$isAr
            if ($r.Ok) {
                $msg = if ($isAr) { 'تم إنشاء الاختصار على سطح المكتب بنجاح.' } else { "Created '$($r.Name)' on your Desktop." }
                (Ctrl 'TxtSysStatus').Text = $msg
                Show-Msg $msg 'OK' 'Information' $isAr | Out-Null
            } else { Show-Msg $r.Msg 'OK' 'Error' $isAr | Out-Null }
        } catch {
            Write-UiErrorLog 'Invoke-CreateShortcut' $_.Exception
            Show-Msg $_.Exception.Message 'OK' 'Error' $isAr | Out-Null
        }
    }
    (Ctrl 'BtnRailShortcut').Add_Click({ Invoke-CreateShortcut $false })
    (Ctrl 'BtnShortcutLauncher').Add_Click({ Invoke-CreateShortcut $false })
    (Ctrl 'BtnShortcutDirect').Add_Click({ Invoke-CreateShortcut $true })

    # Mods handlers (all safely guarded)
    (Ctrl 'CbModCat').Add_SelectionChanged({ if (-not $script:Suppress -and $script:ModsLoaded) { Refresh-ModsUI } })
    (Ctrl 'TxtModSearch').Add_TextChanged({ if ($script:ModsLoaded) { Refresh-ModsUI } })
    (Ctrl 'LstCatalogMods').Add_SelectionChanged({ Update-SelectedModDetail })
    (Ctrl 'BtnModRefresh').Add_Click({
        try { Refresh-ModsUI; (Ctrl 'TxtModStatus').Text = $(if ($s.UiLanguage -eq 'العربية') { 'تم تحديث قائمة المودات.' } else { 'Refreshed mods list.' }) }
        catch { Write-UiErrorLog 'BtnModRefresh' $_.Exception }
    })
    (Ctrl 'BtnOpenModsDir').Add_Click({
        try { Ensure-ModsDirs; Start-Process explorer.exe $ModsDir }
        catch { Write-UiErrorLog 'BtnOpenModsDir' $_.Exception }
    })
    (Ctrl 'BtnAddLocalMod').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            Add-Type -AssemblyName System.Windows.Forms
            $dlg = New-Object Windows.Forms.OpenFileDialog
            $dlg.Title = if ($isAr) { 'اختر ملف المود لإضافته' } else { 'Add Mod File (.dll / .asi / .luau / .zip / .7z)' }
            $dlg.Filter = 'Mods (*.dll;*.asi;*.luau;*.zip;*.7z)|*.dll;*.asi;*.luau;*.zip;*.7z|All Files (*.*)|*.*'
            $dlg.Multiselect = $true
            if ($dlg.ShowDialog() -eq 'OK') {
                $added = [System.Collections.Generic.List[string]]::new()
                foreach ($f in $dlg.FileNames) { foreach ($it in @(Install-ModFromArchiveOrFile $f '' 'direct_dll')) { $added.Add($it) } }
                Refresh-ModsUI
                (Ctrl 'TxtModStatus').Text = if ($isAr) { "تمت إضافة $($added.Count) ملف بنجاح." } else { "Added: $($added -join ', ')" }
            }
        } catch {
            Write-UiErrorLog 'BtnAddLocalMod' $_.Exception
            (Ctrl 'TxtModStatus').Text = if ($isAr) { 'تعذّرت إضافة ملف المود.' } else { "Failed adding mod: $($_.Exception.Message)" }
        }
    })
    (Ctrl 'BtnModToggle').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            $idx = (Ctrl 'LstInstalledMods').SelectedIndex
            if ($idx -lt 0 -or $idx -ge $script:InstalledItems.Count) {
                (Ctrl 'TxtModStatus').Text = if ($isAr) { 'اختر موداً من قائمة المثبّت لديك أولاً.' } else { 'Select an installed mod first.' }; return
            }
            $im = $script:InstalledItems[$idx]
            if ($im.Kind -ne 'plugin') { (Ctrl 'TxtModStatus').Text = if ($isAr) { 'هذه أداة مستقلة تعمل من داخل مجلد الأدوات.' } else { 'Standalone tool located inside mods\tools\.' }; return }
            Ensure-ModsDirs
            Move-Item -LiteralPath $im.Path -Destination (Join-Path $(if ($im.Enabled) { $ModsDisDir } else { $ModsDir }) $im.Name) -Force
            Refresh-ModsUI
            (Ctrl 'TxtModStatus').Text = if ($im.Enabled) { if ($isAr) { 'تم تعطيل المود.' } else { "Disabled $($im.Name)." } } else { if ($isAr) { 'تم تفعيل المود.' } else { "Enabled $($im.Name)." } }
        } catch { Write-UiErrorLog 'BtnModToggle' $_.Exception }
    })
    (Ctrl 'BtnModRemove').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            $idx = (Ctrl 'LstInstalledMods').SelectedIndex
            if ($idx -lt 0 -or $idx -ge $script:InstalledItems.Count) {
                (Ctrl 'TxtModStatus').Text = if ($isAr) { 'اختر موداً من قائمة المثبّت لديك أولاً.' } else { 'Select an installed mod first.' }; return
            }
            $im = $script:InstalledItems[$idx]
            if ((Show-Msg $(if ($isAr) { 'هل تريد حذف هذا المود نهائياً؟' } else { "Remove mod '$($im.Name)'?" }) 'YesNo' 'Question' $isAr) -ne 'Yes') { return }
            Remove-Item -LiteralPath $im.Path -Recurse -Force -ErrorAction SilentlyContinue
            Refresh-ModsUI
            (Ctrl 'TxtModStatus').Text = if ($isAr) { 'تم حذف المود.' } else { "Removed $($im.Name)." }
        } catch { Write-UiErrorLog 'BtnModRemove' $_.Exception }
    })
    (Ctrl 'BtnModInstall').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            $idx = (Ctrl 'LstCatalogMods').SelectedIndex
            if ($idx -lt 0 -or $idx -ge $script:FilteredCatalog.Count) { return }
            $m = $script:FilteredCatalog[$idx]
            (Ctrl 'TxtModStatus').Text = if ($isAr) { 'جارٍ تنزيل وتثبيت المود...' } else { "Downloading and installing $($m.name)..." }
            [System.Windows.Threading.Dispatcher]::CurrentDispatcher.Invoke([Action]{}, [System.Windows.Threading.DispatcherPriority]::Render)
            $res = Download-AndInstallCatalogMod $m $isAr
            if ($res.Ok) { Refresh-ModsUI; (Ctrl 'TxtModStatus').Text = $res.Msg }
            elseif ($res.OpenPage -and $m.release_url) { (Ctrl 'TxtModStatus').Text = $res.Msg; Start-Process $m.release_url }
            else { (Ctrl 'TxtModStatus').Text = $res.Msg }
        } catch {
            Write-UiErrorLog 'BtnModInstall' $_.Exception
            (Ctrl 'TxtModStatus').Text = if ($isAr) { 'تعذّر تثبيت المود حالياً.' } else { "Install failed: $($_.Exception.Message)" }
        }
    })
    (Ctrl 'BtnModOpenUrl').Add_Click({
        try {
            $idx = (Ctrl 'LstCatalogMods').SelectedIndex
            if ($idx -lt 0 -or $idx -ge $script:FilteredCatalog.Count) { return }
            $m = $script:FilteredCatalog[$idx]; if ($m.release_url) { Start-Process $m.release_url }
        } catch { Write-UiErrorLog 'BtnModOpenUrl' $_.Exception }
    })
    (Ctrl 'BtnModSyncPw').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            (Ctrl 'TxtModStatus').Text = if ($isAr) { 'جارٍ تحديث قائمة المودات...' } else { 'Syncing live mods catalog...' }
            [System.Windows.Threading.Dispatcher]::CurrentDispatcher.Invoke([Action]{}, [System.Windows.Threading.DispatcherPriority]::Render)
            $res = Sync-PortWatchModsCatalog $script:CatalogMods
            if ($res.Ok) {
                $script:CatalogMods = @($res.Mods); Apply-UiStrings; Refresh-ModsUI
                (Ctrl 'TxtModStatus').Text = if ($isAr) { "تم التحديث بنجاح ($($script:CatalogMods.Count) مود متاح)." } else { "Synced ($($script:CatalogMods.Count) mods, +$($res.Added) new)." }
            } else { (Ctrl 'TxtModStatus').Text = if ($isAr) { 'تعذّر الاتصال لتحديث القائمة.' } else { "Sync failed: $($res.Err)" } }
        } catch { Write-UiErrorLog 'BtnModSyncPw' $_.Exception }
    })

    # Launch & System handlers (all safely guarded)
    (Ctrl 'BtnPlay').Add_Click({
        try { Read-Form; Save-Settings $s; Start-Game $s $hw }
        catch {
            Write-UiErrorLog 'BtnPlay' $_.Exception
            Show-Msg $_.Exception.Message 'OK' 'Error' ($s.UiLanguage -eq 'العربية') | Out-Null
        }
    })
    (Ctrl 'BtnBrowse').Add_Click({ Invoke-BrowseGameDir })
    (Ctrl 'BtnOpenSaves').Add_Click({
        try {
            $sp = if ($script:TitleId) { Join-Path $DataDir "$($script:TitleId)\saves" } else { $DataDir }
            New-Item -ItemType Directory -Force $sp | Out-Null
            Start-Process explorer.exe $sp
        } catch { Write-UiErrorLog 'BtnOpenSaves' $_.Exception }
    })
    (Ctrl 'BtnLatestLog').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            $latest = Get-ChildItem -LiteralPath $LogsDir -Filter 'run-*.log' -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
            if ($latest) { Start-Process notepad.exe $latest.FullName } else { Show-Msg $(if ($isAr) { 'لا توجد سجلات تشغيل بعد.' } else { 'No run logs yet.' }) 'OK' 'Information' $isAr | Out-Null }
        } catch { Write-UiErrorLog 'BtnLatestLog' $_.Exception }
    })
    (Ctrl 'BtnLatestBench').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            $latest = Get-ChildItem -LiteralPath $LogsDir -Filter 'benchmark-*.txt' -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
            if ($latest) { Start-Process notepad.exe $latest.FullName } else { Show-Msg $(if ($isAr) { 'لا توجد تقارير أداء بعد. اضغط الزر السادس العلوي أثناء اللعب لبدء الاختبار.' } else { 'No benchmarks yet. Press F6 in-game to run a 30s benchmark.' }) 'OK' 'Information' $isAr | Out-Null }
        } catch { Write-UiErrorLog 'BtnLatestBench' $_.Exception }
    })
    (Ctrl 'BtnEditBindings').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            $bp = Join-Path $Bin 'bindings.ini'
            if (Test-Path -LiteralPath $bp) { Start-Process notepad.exe $bp }
            else { Show-Msg $(if ($isAr) { 'لم يتم إنشاء ملف أزرار التحكم بعد — شغّل اللعبة مرة واحدة أولاً.' } else { 'Key bindings file will be generated on first game launch.' }) 'OK' 'Information' $isAr | Out-Null }
        } catch { Write-UiErrorLog 'BtnEditBindings' $_.Exception }
    })
    (Ctrl 'BtnAddDlss').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            Add-Type -AssemblyName System.Windows.Forms
            $dlg = New-Object Windows.Forms.OpenFileDialog
            $dlg.Filter = 'DLL (*.dll)|*.dll'; $dlg.Multiselect = $true
            if ($dlg.ShowDialog() -eq 'OK') {
                $dstDir = Join-Path $Bin 'dlss'; New-Item -ItemType Directory -Force $dstDir | Out-Null
                foreach ($f in $dlg.FileNames) { Copy-Item -LiteralPath $f -Destination $dstDir -Force }
                $hw.DlssSrReady = Test-Path -LiteralPath "$Bin\dlss\nvngx_dlss.dll"; $hw.DlssFgReady = Test-Path -LiteralPath "$Bin\dlss\nvngx_dlssg.dll"
                Refresh-UI
                (Ctrl 'TxtSysStatus').Text = if ($isAr) { "تمت إضافة $($dlg.FileNames.Count) ملف بنجاح." } else { "Added $($dlg.FileNames.Count) DLSS file(s)." }
            }
        } catch { Write-UiErrorLog 'BtnAddDlss' $_.Exception }
    })
    (Ctrl 'BtnCleanLogs').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            $h = Invoke-AutoHygiene 6 2; Refresh-Storage $false
            (Ctrl 'TxtSysStatus').Text = if ($isAr) { "تم تنظيف $($h.Removed) ملف قديم وتوفير $($h.FreedMB) ميجابايت." } else { "Cleaned $($h.Removed) old file(s), freed $($h.FreedMB) MB." }
        } catch { Write-UiErrorLog 'BtnCleanLogs' $_.Exception }
    })
    (Ctrl 'BtnResetCache').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        try {
            if (Get-Process vicecore -ErrorAction SilentlyContinue) { Show-Msg $(if ($isAr) { 'أغلق اللعبة أولاً.' } else { 'Close the game first.' }) 'OK' 'Warning' $isAr | Out-Null; return }
            $confirm = Show-Msg $(if ($isAr) { 'هل تريد مسح ذاكرة التخزين المؤقت للشيدرات؟ (ملفات الحفظ آمنة ولن تُمس)' } else { 'Clear shader cache? (Your save files will NOT be touched.)' }) 'YesNo' 'Question' $isAr
            if ($confirm -ne 'Yes') { return }
            if (Test-Path -LiteralPath $CacheDir) {
                Remove-Item -LiteralPath $CacheDir -Recurse -Force -ErrorAction SilentlyContinue
                $script:CachedCacheMB = 0.0; Refresh-Storage $false; Refresh-UI
                (Ctrl 'TxtSysStatus').Text = if ($isAr) { 'تم مسح التخزين المؤقت (ملفات الحفظ لم تُمس).' } else { 'Shader cache cleared (saves untouched).' }
            }
        } catch { Write-UiErrorLog 'BtnResetCache' $_.Exception }
    })
    (Ctrl 'BtnKeys').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        $txt = if ($isAr) {
@"
إعدادات DLSS 5 المباشرة (AMD و NVIDIA):
  F5  : فتح وتعديل إعدادات DLSS 5 مباشرة (تشغيل/إيقاف · الدقة · النمط · القوة · التفاصيل · الإضاءة · حماية البشرة)

مركز التحكم والمودات:
  F10 : فتح مركز التحكم الموحّد (العرض · الرسوميات · DLSS 5 · المودات · الأدوات)
  F12 : قائمة المودات (كل مود يعمل بمفتاح تفعيله الأصلي دون أي تعديل على ملفاته)

اختصارات سريعة:
  F3  : عداد الأداء والإطارات
  F6  : اختبار الأداء السريع (30 ثانية)
  F7  : منظور الشخص الأول
  F8  : توسيط كاميرا السيارة
  F9  : إعادة ضبط الإضاءة والظلال
  F11 : قفل وفك قفل مؤشر الماوس
"@
        } else {
@"
DLSS 5 LIVE SETTINGS (AMD & NVIDIA):
  F5       : Open DLSS 5 Neural Rendering Live Panel (On/Off · Scale · Style · Strength · Micro-Detail · Tone · Skin)

UNIFIED HUB & MODS (MODS KEEP ORIGINAL HOTKEYS):
  F10      : Open Unified Hub (Display · Graphics · DLSS 5 · Mods · Tools)
  F12      : Live Mods Manager (every mod activates via its own unmodified native key)

Direct Shortcuts:
  F3       : Toggle FPS & Performance HUD
  F6       : Start / Stop 30s FPS Benchmark
  F7       : Toggle First-Person Camera
  F8       : Toggle Vehicle Auto-Center
  F9       : Visual Frame & Shadow Reset
  F11      : Toggle Mouse Cursor Lock
  [  /  ]  : Adjust Mouse Sensitivity
"@
        }
        Show-Msg $txt 'OK' 'Information' $isAr | Out-Null
    })

    $win.Add_Closing({
        try { $script:SlideTimer.Stop() } catch {}
        Stop-AsyncCacheSizeScan
        if (-not $SmokeTest -and -not $CaptureOut) { try { Read-Form; Save-Settings $s } catch {} }
    })

    # === FAST INITIALIZATION ===
    Populate-LocalizedCombos
    Load-Form
    Switch-HeroSlide $script:HeroSceneIdx $false
    Switch-SettingsFilter 'All'
    Switch-Tab 'Play'
    Refresh-UI
    Update-RoundedClips

    if ($CaptureOut) {
        $win.Left = -32000; $win.Top = -32000
        $win.Show()
        function Save-Shot([string]$outPath) {
            $win.UpdateLayout()
            Update-RoundedClips
            Update-VramFitUI
            [System.Windows.Threading.Dispatcher]::CurrentDispatcher.Invoke([Action]{}, [System.Windows.Threading.DispatcherPriority]::Render)
            [System.Windows.Threading.Dispatcher]::CurrentDispatcher.Invoke([Action]{}, [System.Windows.Threading.DispatcherPriority]::ApplicationIdle)
            $rootEl = Ctrl 'RootShell'
            $w = [int][math]::Ceiling($rootEl.ActualWidth); $h = [int][math]::Ceiling($rootEl.ActualHeight)
            $rtb = New-Object System.Windows.Media.Imaging.RenderTargetBitmap($w, $h, 96, 96, [System.Windows.Media.PixelFormats]::Pbgra32)
            $rtb.Render($rootEl)
            $enc = New-Object System.Windows.Media.Imaging.PngBitmapEncoder
            $enc.Frames.Add([System.Windows.Media.Imaging.BitmapFrame]::Create($rtb))
            $fs = [IO.File]::Open($outPath, [IO.FileMode]::Create)
            try { $enc.Save($fs) } finally { $fs.Close() }
            Write-Output "SHOT_OK: $outPath (${w}x${h})"
        }
        $base = $CaptureOut -replace '\.png$',''
        $progBar.Width = 240
        # 1) Arabic Play (Spacious 1220x780 + 242px Bright Official Art + Crisp 256px Logo)
        $s.UiLanguage = 'العربية'; Populate-LocalizedCombos; Load-Form; Switch-HeroSlide 0 $false; Switch-Tab 'Play'; Refresh-UI
        Save-Shot "$base-play-ar.png"
        # 2) Arabic Categorized Settings (All view + Engine filter)
        Switch-Tab 'Settings'; Switch-SettingsFilter 'All'
        Save-Shot "$base-settings-all-ar.png"
        Switch-SettingsFilter 'Upscale'
        Save-Shot "$base-settings-upscale-ar.png"
        Switch-SettingsFilter 'Engine'
        Save-Shot "$base-settings-engine-ar.png"
        # 3) Arabic Mods & System
        Switch-Tab 'Mods'; Refresh-ModsUI
        Save-Shot "$base-mods-ar.png"
        Switch-Tab 'System'
        Save-Shot "$base-system-ar.png"
        # 4) English Play & Categorized Settings
        $s.UiLanguage = 'English'; Populate-LocalizedCombos; Load-Form; Switch-HeroSlide 1 $false; Switch-Tab 'Play'; Refresh-UI
        Save-Shot "$base-play-en.png"
        Switch-Tab 'Settings'; Switch-SettingsFilter 'All'
        Save-Shot "$base-settings-all-en.png"
        $win.Close()
        exit 0
    }

    if ($SmokeTest) {
        $win.Left = -32000; $win.Top = -32000
        $win.Add_ContentRendered({
            $ms = $script:BootSw.ElapsedMilliseconds
            $swSet = [System.Diagnostics.Stopwatch]::StartNew()
            Switch-Tab 'Settings'
            $setMs = $swSet.ElapsedMilliseconds
            Switch-Tab 'Play'
            $l = Get-Launch $hw $s
            $fit = Measure-VramFit $hw $s
            [Console]::WriteLine("WPF_WINDOW_OK: BootMs=$ms | SettingsTabMs=$setMs | Version=$Version | GPU=$($hw.Gpu) ($($hw.VramGB)GB) | Score=$($hw.Score) | VramFit=$($fit.EstGB)/$($fit.BudgetGB)GB($($fit.Verdict)) | FPS=$($l.Game.frame_rate) | HeapHelpers=$($l.Env.LARP_HEAP_PASS_HELPERS) | EcoQos=$($l.Env.LARP_DISABLE_ECOQOS) | AutoCycle=$($script:AutoCycleOn) | Mods=$($script:CatalogCount) | GameDirEmpty=$([string]::IsNullOrWhiteSpace($s.GameDir))")
            $win.Close()
        })
        [void]$win.ShowDialog()
        exit 0
    }

    $script:SlideTimer.Start()
    [void]$win.ShowDialog()
} catch {
    Write-UiErrorLog 'StartupFatal' $_.Exception
    Show-Msg "Launcher startup error:`n$($_.Exception.Message)`n$($_.ScriptStackTrace)" 'OK' 'Error' $false | Out-Null
    exit 1
}

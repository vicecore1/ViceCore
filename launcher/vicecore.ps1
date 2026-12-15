# ViceCore - GTA VI PC Runtime Launcher (v1.2.0 · Full-Bleed Frosted Glass · Auto Carousel · Strict Language Purity)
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
$Version     = if (Test-Path -LiteralPath "$Root\version.txt") { (Get-Content -LiteralPath "$Root\version.txt" -Raw).Trim() } else { 'v1.2.0' }

$XessUrl          = 'https://github.com/intel/xess/releases/download/v3.0.2/XeSS_SDK_3.0.2.zip'
$XessSha          = '88B8A373F30E33F3558A77A93E634F11B8132FC3047EA1A8EDEEAD32B8471990'
$DlssUrl          = 'https://github.com/NVIDIA/DLSS/raw/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel/nvngx_dlss.dll'
$DlssSha          = 'D00B5B0AB29C3CA101B70C3A5ECB3A01B7EF33766A3383A28A18623083E6123E'
$StreamlineUrl    = 'https://github.com/NVIDIA-RTX/Streamline/releases/download/v2.14.16/streamline-sdk-v2.14.16.zip'
$StreamlineZipSha = '32041E51DB0CAB709A271B72A352281B690C2ABBD669A827809401A5DD23956B'
$DlssgSha         = '8D59D49B36410DD6B62FEF2503A5871D347415BD85D943FA0848563A95DD50C7'
$PortWatchModsUrl = 'https://raw.githubusercontent.com/4lwayz/portwatch-vi/main/data/mods.json'

# 6 Genuine Official Rockstar Games GTA VI Artworks (Full-bleed auto-crossfade carousel — NEVER leaves frame!)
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

function Show-Msg([string]$text, [string]$buttons = 'OK', [string]$icon = 'Information', [bool]$isAr = $false) {
    $cap = if ($isAr) { 'مشغّل فايس كور' } else { 'ViceCore · GTA VI PC Runtime' }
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

function New-GtaDesktopShortcut([switch]$DirectLaunch, [bool]$isAr = $false) {
    $desk = [Environment]::GetFolderPath('Desktop')
    if (-not $desk -or -not (Test-Path -LiteralPath $desk)) {
        return [pscustomobject]@{ Ok = $false; Path = ''; Msg = 'Desktop folder not found.' }
    }
    $lnkName = if ($DirectLaunch) {
        if ($isAr) { 'GTA VI (دخول مباشر).lnk' } else { 'GTA VI (Direct Play).lnk' }
    } else {
        'GTA VI.lnk'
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
        $sc.Description      = if ($DirectLaunch) { 'ViceCore · GTA VI (Direct Launch)' } else { 'ViceCore · GTA VI Launcher' }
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
    $r = New-GtaDesktopShortcut -isAr:$false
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

function Load-BitmapFast([string]$path, [int]$decodeW = 1280) {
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

function Get-ShortGpuName([string]$name) {
    $n = ($name -replace '\(TM\)|\(R\)|Corporation|Graphics|Series','').Trim()
    $n = ($n -replace '^(AMD|NVIDIA|Intel)\s+','').Trim()
    $n = ($n -replace '\s{2,}',' ').Trim()
    if ($n.Length -gt 24) { $n = $n.Substring(0, 24).Trim() }
    if ($n) { $n.ToUpper() } else { 'DX12 GPU' }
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
    $vramGB = [int][math]::Round($vram / 1GB)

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
        GpuTier = $gpuTier; VramGB = $vramGB; RamGB = $ramGB; Cores = $cores; Threads = $threads
        Cpu = $cpu; Os = $osVer
        FsrReady = $fsrReady; DlssSrReady = $dlssSrReady; DlssFgReady = $dlssFgReady
        XessSrReady = $xessSrReady; XessFgReady = $xessFgReady
        ArabicReady = $arabicReady; ArabicFonts = $arabicFonts
        Score = $score; TierEn = $tierEn; TierAr = $tierAr
    }
}

$UiLanguageChoices = @('العربية','English','Deutsch','Français','Polski','Türkçe','中文 (简体)','中文 (繁體)')
$UiLangToCode = @{
    'English' = 'en'; 'العربية' = 'ar'; 'Deutsch' = 'de'; 'Français' = 'fr'
    'Polski' = 'pl'; 'Türkçe' = 'tr'; '中文 (简体)' = 'zh-CN'; '中文 (繁體)' = 'zh-TW'
}

# STRICT SINGLE-LANGUAGE OPTION TABLES:
# Every Ar label contains ZERO English letters (A-Z); every En label contains ZERO Arabic letters!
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
        @{ Key='Auto (Best for GPU)'; Ar='تلقائي (الأفضل لبطاقتك)'; En='Auto (Best for GPU)' },
        @{ Key='AMD FSR 3.1';         Ar='رفع الدقة القياسي (3.1)'; En='AMD FSR 3.1' },
        @{ Key='AMD FSR 4 (AI)';      Ar='رفع الدقة بالذكاء (4)';   En='AMD FSR 4 (AI)' },
        @{ Key='Intel XeSS 2 (AI)';   Ar='رفع الدقة الذكي (إنتل)';  En='Intel XeSS 2 (AI)' },
        @{ Key='NVIDIA DLSS';         Ar='رفع الدقة الذكي (إنفيديا)'; En='NVIDIA DLSS' },
        @{ Key='Native 1:1';          Ar='أصلي بدون رفع دقة';       En='Native 1:1' }
    )
    UpscaleQuality = @(
        @{ Key='Native (100%)';       Ar='أصلي كامل (100%)'; En='Native (100%)' },
        @{ Key='Ultra Quality (77%)'; Ar='فائق (77%)';       En='Ultra Quality (77%)' },
        @{ Key='Quality (67%)';       Ar='جودة عالية (67%)'; En='Quality (67%)' },
        @{ Key='Balanced (58%)';      Ar='متوازن (58%)';     En='Balanced (58%)' },
        @{ Key='Performance (50%)';   Ar='أداء عالٍ (50%)';  En='Performance (50%)' }
    )
    RenderProfile = @(
        @{ Key='Smart RT + VRS'; Ar='تتبع أشعة ذكي + تظليل متغير'; En='Smart RT + VRS (Fastest)' },
        @{ Key='Full RT + VRS';  Ar='تتبع أشعة كامل + تظليل متغير'; En='Full RT + VRS (Balanced)' },
        @{ Key='Full RT';        Ar='تتبع أشعة كامل أصلي';         En='Full RT Native (Heaviest)' },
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
    Dlss5 = @(
        @{ Key='Off';       Ar='إيقاف';                    En='Off' },
        @{ Key='On (100%)'; Ar='تشغيل (دقة كاملة 100%)';  En='On (100% Native)' },
        @{ Key='On (75%)';  Ar='تشغيل (متوازن 75%)';      En='On (75% Balanced)' },
        @{ Key='On (50%)';  Ar='تشغيل (سريع 50%)';        En='On (50% Fast)' }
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
        @{ Key='Auto';                Ar='تلقائي (آمن ومستقر)';     En='Auto (Safe)' },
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
    Window = @(
        @{ Key='Borderless'; Ar='ملء الشاشة بلا حدود'; En='Borderless Fullscreen' },
        @{ Key='Windowed';   Ar='نافذة عادية';         En='Windowed' }
    )
    Console = @(
        @{ Key='Series S'; Ar='سيريس إس (أسرع وأخف)'; En='Xbox Series S (Faster)' },
        @{ Key='Series X'; Ar='سيريس إكس (أثقل)';     En='Xbox Series X (Heavier)' }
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
        GameDir        = ''
        ActivePreset   = '1'
        UiLanguage     = 'العربية'
        GameLocale     = 'English (en-US)'
        ArabicMod      = if ($hw.ArabicReady) { 'On' } else { 'Off' }
        ArabicFont     = 'IBM Plex Arabic'
        EnableMods     = 'On'
        Console        = $defCon
        Resolution     = $defRes
        Upscaler       = 'Auto (Best for GPU)'
        UpscaleQuality = 'Balanced (58%)'
        RenderProfile  = 'Smart RT + VRS'
        Sharpening     = '0.5'
        MotionBlur     = 'Off'
        FrameRate      = 'Uncapped'
        FrameGen       = 'Off'
        Dlss5          = 'Off'
        DlssgSm86      = 'Off'
        OptiScaler     = 'Off'
        AntiLag        = 'Auto'
        Window         = 'Borderless'
        TextureDetail  = $defTex
        Controls       = 'Auto'
        Prompts        = 'Auto'
        Overlay        = 'On'
        SkipIntro      = 'On'
        AutoHygiene    = 'On'
        HeroScene      = '0'
        AutoCycle      = 'On'
        Extra          = ''
        PublicMigrated = '4'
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
    foreach ($flag in @('ArabicMod','EnableMods','Overlay','SkipIntro','AutoHygiene','AutoCycle')) {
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
    if ($s.FrameRate -eq 'Uncapped' -and $s.UpscaleQuality -eq 'Quality (67%)' -and $s.RenderProfile -eq 'Full RT + VRS' -and $s.FrameGen -ne 'Off') { return '2' }
    return 'custom'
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
            $payload = [ordered]@{ updated = (Get-Date -Format 'yyyy-MM-dd'); source = 'PortWatch VI Live Sync'; mods = @($merged) }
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
    $sharpVal = if ($s.Sharpening -eq 'Off') { 'off' } else { $s.Sharpening }

    $game = [ordered]@{
        language = $uiLangCode; texture_detail = $texVal; texture_quality = 'default'
        texture_streaming_quality = if ($hw.VramGB -ge 12 -or $hw.VramGB -eq 0) { 'default' } else { 'low' }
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
        $e.LARP_NO_DOF = '1'
    } elseif ($s.RenderProfile -eq 'Smart RT + VRS') {
        $game['vrs_enabled'] = 'on'
        $game['volumetrics_quality'] = 'low'
        $game['volumetrics_lighting_quality'] = 'low'
        $game['rt_local_shadows'] = 'low'
        $game['shadow_soft_shadows'] = 'low'
        $game['rt_dynamic_shadows'] = 'off'
        $e.LARP_NO_DOF = '1'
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
        $e.LARP_NO_DOF = '1'
    }

    if ($s.Resolution -ne 'Game') {
        $e.LARP_RESOLUTION = switch ($s.Resolution) { '2160p'{'3840x2160'} '1440p'{'2560x1440'} '1080p'{'1920x1080'} '936p'{'1664x936'} '720p'{'1280x720'} default{'2560x1440'} }
    }
    $modeVal  = switch ($s.UpscaleQuality) { 'Native (100%)'{'native'} 'Ultra Quality (77%)'{'ultra quality'} 'Quality (67%)'{'quality'} 'Balanced (58%)'{'balanced'} 'Performance (50%)'{'performance'} default{'balanced'} }
    # Write live-editable display options via settings.ini so the F10 In-Game Hub can edit every one of them live!
    $wantUp = if ($s.Upscaler -eq 'Auto (Best for GPU)') { Get-BestUpscaler $hw } else { $s.Upscaler }
    $upLabel = 'FSR 3.1'
    if ($wantUp -eq 'NVIDIA DLSS' -and $hw.Vendor -eq 'NVIDIA' -and $hw.DlssSrReady) {
        $e.LARP_DLSS_PRESET = 'M'; $upLabel = 'DLSS'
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
    if ($fgPick -ne 'Off') { $e.LARP_EVEN_PACING = '1' }

    if ($hw.Vendor -eq 'NVIDIA' -and $s.Dlss5 -eq 'On (100%)') {
        $game['neural_rendering'] = 'on'; $game['neural_rendering_scale'] = '100%'
    } elseif ($hw.Vendor -eq 'NVIDIA' -and $s.Dlss5 -eq 'On (75%)') {
        $game['neural_rendering'] = 'on'; $game['neural_rendering_scale'] = '75%'
    } elseif ($hw.Vendor -eq 'NVIDIA' -and $s.Dlss5 -eq 'On (50%)') {
        $game['neural_rendering'] = 'on'; $game['neural_rendering_scale'] = '50%'
    } else {
        $game['neural_rendering'] = 'off'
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

    $antiLagActive = $false; $latPick = $s.AntiLag
    if ($latPick -eq 'Auto') {
        if ($hw.Vendor -eq 'NVIDIA' -and $fgPick -notlike 'XeSS*') { $latPick = 'NVIDIA Reflex' }
        elseif ($hw.Vendor -eq 'AMD' -and $fgPick -eq 'Off') { $latPick = 'AMD Anti-Lag 2' }
        else { $latPick = 'Off' }
    }
    $game['reflex'] = 'off'; $game['antilag2'] = 'off'
    if ($fgPick -like 'XeSS*') { $game['reflex'] = 'off' }
    elseif ($latPick -eq 'NVIDIA Reflex' -and $hw.Vendor -eq 'NVIDIA') { $game['reflex'] = 'on' }
    elseif ($latPick -eq 'NVIDIA Reflex Boost' -and $hw.Vendor -eq 'NVIDIA') { $game['reflex'] = 'boost' }
    elseif ($latPick -eq 'AMD Anti-Lag 2' -and $fgPick -eq 'Off') { $game['antilag2'] = 'on'; $antiLagActive = $true }

    $e.LARP_DISPLAY_MODE = $s.Window.ToLower()
    $e.LARP_CONTROLS = switch ($s.Controls) { 'Mouse & Keyboard'{'mnk'} 'Controller Only'{'pad'} default{'auto'} }
    $e.LARP_MNK = if ($s.Controls -eq 'Controller Only') { '0' } else { '1' }
    switch ($s.Prompts) { 'Keyboard'{$e.LARP_PROMPTS='keys'} 'PlayStation'{$e.LARP_PROMPTS='playstation'} 'Xbox'{$e.LARP_PROMPTS='xbox'} default{ if ($s.Controls -eq 'Mouse & Keyboard'){$e.LARP_PROMPTS='keys'} } }

    if ($hw.Gen -eq 'RDNA2') { $e.LARP_HEAP_FIRST_LANE = '1'; $e.LARP_MESH_COUNTS = 'exact' }
    if ($s.Overlay -eq 'On') { $e.LARP_PERF_OVERLAY = '1' }

    $e.LARP_PIPELINE_HOLD = 'drawn'; $e.LARP_KEEP_DRAWN = '1'; $e.LARP_PIPELINE_WAIT_MS = '4'
    $e.LARP_PIPELINE_BACKGROUND_THREADS = '1'; $e.LARP_DEFER_LISTS = '1'; $e.LARP_REBAR_LOCKFREE = '1'
    $e.LARP_RECORD_PRIORITY = 'on'; $e.LARP_WINDOW_PRIORITY = '1'; $e.LARP_RAW_MOUSE_THREAD = '1'
    $e.LARP_CATALOG_MMAP = '1'; $e.LARP_PIPELINE_IDLE_S = '0'; $e.LARP_HEAP_TRIM = '1'
    $e.LARP_ARENA_KEEP = '256'; $e.LARP_DENORMALS = 'flush'; $e.LARP_JOBPOOL_SCALE = '4'
    $e.LARP_OPT_FENCE_WAIT = '1'; $e.LARP_OPT_SKIP_UNTOUCHED_LISTS = '1'; $e.LARP_RESIDENCY_PRIORITY = '1'
    $e.LARP_RESIDENCY_ALIAS_POOL = '1'; $e.LARP_ALIAS_OVERLAP_LIMIT = '1'; $e.LARP_HDR_RT_32BIT = '1'
    $e.LARP_BLAS_FAST_TRACE = '1'; $e.LARP_CORES = 'fast'; $e.LARP_ECORE_OFFLOAD = '1'
    $e.LARP_FG_FLICK_DEG = '14'; $e.LARP_TEXTURE_AT_CACHE = '1'; $e.LARP_SWAPCHAIN_MATCH_OUTPUT = '1'; $e.LARP_DSP_REVERB = '0'
    if ($hw.Cores -ge 8) { $e.LARP_SUBRENDER_WORKERS = '5' }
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
    $rtAr  = switch ($s.RenderProfile) { 'Smart RT + VRS'{'تتبع أشعة ذكي + تظليل متغير'} 'Full RT + VRS'{'تتبع أشعة كامل + تظليل متغير'} 'Fast RT + VRS'{'أداء فائق + تظليل متغير'} default{'تتبع أشعة كامل'} }
    $rtEn  = switch ($s.RenderProfile) { 'Smart RT + VRS'{'Smart RT + VRS'} 'Full RT + VRS'{'Full RT + VRS'} 'Fast RT + VRS'{'Fast RT + VRS'} default{'Full RT'} }
    $fgAr  = if ($fgPick -ne 'Off') { ' · مضاعفة الإطارات' } else { '' }
    $nrAr  = if ($s.Dlss5 -ne 'Off') { ' · تصيير عصبي' } else { '' }
    $exAr  = $(if ($s.DlssgSm86 -eq 'On') { ' · مضاعفة 20 و30' } else { '' }) + $(if ($s.OptiScaler -eq 'On') { ' · جسر الرسوميات' } else { '' })
    $fpsAr = if ($s.FrameRate -eq 'Uncapped') { 'إطارات مفتوحة' } else { "$($s.FrameRate) إطاراً" }
    $arAr  = if ($arabicActive) { ' · تعريب مفعّل' } else { '' }
    $fgEn  = if ($fgPick -ne 'Off') { " + $fgPick" } else { '' }
    $nrEn  = if ($s.Dlss5 -ne 'Off') { ' + DLSS 5' } else { '' }
    $exEn  = $(if ($s.DlssgSm86 -eq 'On') { ' + dlssg_sm86' } else { '' }) + $(if ($s.OptiScaler -eq 'On') { ' + OptiScaler' } else { '' })
    $fpsEn = if ($s.FrameRate -eq 'Uncapped') { 'Uncapped FPS' } else { "$($s.FrameRate) FPS" }
    $arEn  = if ($arabicActive) { ' · Arabic' } else { '' }

    [pscustomobject]@{
        Env = $e; Cmd = $cmd; Game = $game; ArabicActive = $arabicActive
        SummaryAr = "$resAr · $rtAr$fgAr$nrAr$exAr · $fpsAr$arAr"
        SummaryEn = "$($s.Resolution) · $upLabel$fgEn$nrEn$exEn · $rtEn · $fpsEn$arEn"
    }
}

function Set-GameSettingsIni($game) {
    if (-not $script:TitleId) { return $null }
    $dir = Join-Path $DataDir $script:TitleId; $file = Join-Path $dir 'settings.ini'
    New-Item -ItemType Directory -Force $dir | Out-Null
    $picKeys = @('language','resolution','frame_rate','upscaler','upscaler_mode','upscaler_sharpening','exposure','borderless','frame_generation','frame_generator','neural_rendering','neural_rendering_scale','antilag2','reflex','taa','motion_blur','texture_detail','scaling_mode')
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
        Show-Msg $(if ($isAr) { 'يرجى تحديد مجلد ملفات اللعبة أولاً.' } else { 'Please select your GTA VI folder (containing MicrosoftGame.Config) first.' }) 'OK' 'Warning' $isAr | Out-Null; return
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
    Get-ChildItem env: | Where-Object Name -match '^(LARP|JAXE|VICTORY)_' | ForEach-Object { Remove-Item "env:$($_.Name)" }
    $env:LARP_GAME_DIR = $s.GameDir; $env:LARP_CACHE_DIR = $CacheDir; $env:LARP_DATA_DIR = $DataDir
    $env:LARP_FSR_PATH = Join-Path $Bin 'fsr'; $env:LARP_XESS_PATH = Join-Path $Bin 'xess'; $env:LARP_DLSS_PATH = Join-Path $Bin 'dlss'
    foreach ($k in $l.Env.Keys) { Set-Item "env:$k" ([string]$l.Env[$k]) }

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

[xml]$xaml = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="ViceCore"
        Width="1120" Height="740" MinWidth="1040" MinHeight="700"
        WindowStartupLocation="CenterScreen"
        WindowStyle="None" AllowsTransparency="True" Background="Transparent"
        ResizeMode="CanMinimize"
        FontFamily="Segoe UI Variable Text, Segoe UI, Tahoma"
        TextOptions.TextFormattingMode="Ideal"
        TextOptions.TextRenderingMode="ClearType">
  <Window.Resources>
    <!-- AUTHENTIC GTA VI OFFICIAL SERIES PALETTE ONLY: Vice Sunset Rose -> Warm Peach Gold + Deep Plum-Obsidian Glass -->
    <LinearGradientBrush x:Key="ViceSunset" StartPoint="0,0" EndPoint="1,0">
      <GradientStop Color="#EE4F84" Offset="0.00"/>
      <GradientStop Color="#FA7B72" Offset="0.52"/>
      <GradientStop Color="#FFB168" Offset="1.00"/>
    </LinearGradientBrush>
    <LinearGradientBrush x:Key="ViceSunsetBorder" StartPoint="0,0" EndPoint="1,1">
      <GradientStop Color="#F05689" Offset="0.00"/>
      <GradientStop Color="#FFAE68" Offset="1.00"/>
    </LinearGradientBrush>
    <LinearGradientBrush x:Key="GlassRim" StartPoint="0,0" EndPoint="0,1">
      <GradientStop Color="#38FFFFFF" Offset="0.0"/>
      <GradientStop Color="#14FFFFFF" Offset="1.0"/>
    </LinearGradientBrush>

    <Style x:Key="WinBtn" TargetType="Button">
      <Setter Property="Width" Value="30"/><Setter Property="Height" Value="28"/>
      <Setter Property="Background" Value="#66160E1E"/><Setter Property="Foreground" Value="#F3E9EE"/>
      <Setter Property="BorderBrush" Value="#2EFFFFFF"/><Setter Property="BorderThickness" Value="1"/>
      <Setter Property="FontSize" Value="11"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="b" Background="{TemplateBinding Background}" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="1" CornerRadius="8">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Background" Value="#AA2C182D"/><Setter TargetName="b" Property="BorderBrush" Value="#F05689"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style x:Key="GlassBtn" TargetType="Button">
      <Setter Property="Background" Value="#7A181020"/><Setter Property="Foreground" Value="#F7EFEA"/>
      <Setter Property="BorderBrush" Value="#2CFFFFFF"/><Setter Property="BorderThickness" Value="1"/>
      <Setter Property="Padding" Value="12,5"/><Setter Property="FontSize" Value="11.2"/><Setter Property="FontWeight" Value="SemiBold"/>
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="b" Background="{TemplateBinding Background}" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="1" CornerRadius="9" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="b" Property="Background" Value="#B42A172B"/><Setter TargetName="b" Property="BorderBrush" Value="#F05689"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style x:Key="SunsetBtn" TargetType="Button" BasedOn="{StaticResource GlassBtn}">
      <Setter Property="Background" Value="#AA311526"/><Setter Property="Foreground" Value="#FFD8C2"/>
      <Setter Property="BorderBrush" Value="#E86588"/>
    </Style>

    <Style x:Key="NavTabBtn" TargetType="Button">
      <Setter Property="Background" Value="Transparent"/><Setter Property="Foreground" Value="#D6C8D2"/>
      <Setter Property="BorderBrush" Value="Transparent"/><Setter Property="BorderThickness" Value="1"/>
      <Setter Property="Padding" Value="16,6"/><Setter Property="FontSize" Value="12.2"/><Setter Property="FontWeight" Value="Bold"/>
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="tb" Background="{TemplateBinding Background}" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="{TemplateBinding BorderThickness}" CornerRadius="9" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="tb" Property="Background" Value="#55FFFFFF"/><Setter Property="Foreground" Value="#FFFFFF"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style x:Key="SlidePillBtn" TargetType="Button">
      <Setter Property="Background" Value="#7A130D1B"/><Setter Property="Foreground" Value="#E5D9E1"/>
      <Setter Property="BorderBrush" Value="#28FFFFFF"/><Setter Property="BorderThickness" Value="1"/>
      <Setter Property="Padding" Value="10,4"/><Setter Property="FontSize" Value="10.6"/><Setter Property="FontWeight" Value="SemiBold"/>
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border x:Name="sb" Background="{TemplateBinding Background}" BorderBrush="{TemplateBinding BorderBrush}" BorderThickness="1" CornerRadius="8" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="sb" Property="Background" Value="#BB2B172B"/><Setter TargetName="sb" Property="BorderBrush" Value="#FFAE68"/><Setter Property="Foreground" Value="#FFFFFF"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style TargetType="CheckBox">
      <Setter Property="Foreground" Value="#F5ECE6"/><Setter Property="FontSize" Value="11.4"/><Setter Property="VerticalContentAlignment" Value="Center"/>
      <Setter Property="Cursor" Value="Hand"/>
    </Style>

    <Style TargetType="ListBoxItem">
      <Setter Property="Background" Value="Transparent"/><Setter Property="Foreground" Value="#F5ECE6"/>
      <Setter Property="Padding" Value="11,8"/><Setter Property="Margin" Value="0,0,0,6"/><Setter Property="HorizontalContentAlignment" Value="Stretch"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="ListBoxItem">
            <Border x:Name="bd" Background="#86140D1C" BorderBrush="#22FFFFFF" BorderThickness="1" CornerRadius="10" Padding="{TemplateBinding Padding}">
              <ContentPresenter/>
            </Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="bd" Property="BorderBrush" Value="#99F05689"/><Setter TargetName="bd" Property="Background" Value="#B4231428"/></Trigger>
              <Trigger Property="IsSelected" Value="True"><Setter TargetName="bd" Property="BorderBrush" Value="#F05689"/><Setter TargetName="bd" Property="Background" Value="#CC2C152B"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style TargetType="ComboBoxItem">
      <Setter Property="Background" Value="#160E1E"/><Setter Property="Foreground" Value="#F5ECE6"/>
      <Setter Property="Padding" Value="10,6"/><Setter Property="FontSize" Value="11.2"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="ComboBoxItem">
            <Border x:Name="bd" Background="{TemplateBinding Background}" Padding="{TemplateBinding Padding}"><ContentPresenter/></Border>
            <ControlTemplate.Triggers>
              <Trigger Property="IsHighlighted" Value="True"><Setter TargetName="bd" Property="Background" Value="#351930"/><Setter Property="Foreground" Value="#FFCCA0"/></Trigger>
              <Trigger Property="IsSelected" Value="True"><Setter TargetName="bd" Property="Background" Value="#421C36"/><Setter Property="Foreground" Value="#FFFFFF"/></Trigger>
            </ControlTemplate.Triggers>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style TargetType="ComboBox">
      <Setter Property="Height" Value="31"/><Setter Property="FontSize" Value="11.2"/>
      <Setter Property="Foreground" Value="#F7EFEA"/><Setter Property="Background" Value="#9A140D1C"/>
      <Setter Property="BorderBrush" Value="#2AFFFFFF"/><Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="ComboBox">
            <Grid>
              <ToggleButton Focusable="False" ClickMode="Press" IsChecked="{Binding IsDropDownOpen, Mode=TwoWay, RelativeSource={RelativeSource TemplatedParent}}">
                <ToggleButton.Template>
                  <ControlTemplate TargetType="ToggleButton">
                    <Border x:Name="bd" Background="#9A140D1C" BorderBrush="#2AFFFFFF" BorderThickness="1" CornerRadius="9">
                      <Grid>
                        <Grid.ColumnDefinitions><ColumnDefinition Width="*"/><ColumnDefinition Width="22"/></Grid.ColumnDefinitions>
                        <Path Grid.Column="1" HorizontalAlignment="Center" VerticalAlignment="Center" Data="M 0 0 L 4 4 L 8 0 Z" Fill="#FFAE68"/>
                      </Grid>
                    </Border>
                    <ControlTemplate.Triggers><Trigger Property="IsMouseOver" Value="True"><Setter TargetName="bd" Property="BorderBrush" Value="#F05689"/></Trigger></ControlTemplate.Triggers>
                  </ControlTemplate>
                </ToggleButton.Template>
              </ToggleButton>
              <ContentPresenter IsHitTestVisible="False" Content="{TemplateBinding SelectionBoxItem}" ContentTemplate="{TemplateBinding SelectionBoxItemTemplate}" Margin="10,0,24,0" VerticalAlignment="Center"/>
              <Popup IsOpen="{TemplateBinding IsDropDownOpen}" Placement="Bottom" AllowsTransparency="True" Focusable="False" PopupAnimation="Fade">
                <Border Background="#F2140D1C" BorderBrush="#F05689" BorderThickness="1" CornerRadius="9" Margin="0,3,0,0" MinWidth="{TemplateBinding ActualWidth}" MaxHeight="260">
                  <ScrollViewer VerticalScrollBarVisibility="Auto"><StackPanel IsItemsHost="True"/></ScrollViewer>
                </Border>
              </Popup>
            </Grid>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>

    <Style TargetType="ScrollBar">
      <Setter Property="Width" Value="7"/><Setter Property="MinWidth" Value="7"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="ScrollBar">
            <Border Background="#44100A16" CornerRadius="4" Margin="2,0,0,0">
              <Track x:Name="PART_Track" IsDirectionReversed="True">
                <Track.Thumb>
                  <Thumb Cursor="Hand">
                    <Thumb.Template>
                      <ControlTemplate TargetType="Thumb">
                        <Border x:Name="tb" Background="#66F05689" CornerRadius="3.5"/>
                        <ControlTemplate.Triggers><Trigger Property="IsMouseOver" Value="True"><Setter TargetName="tb" Property="Background" Value="#FFAE68"/></Trigger></ControlTemplate.Triggers>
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

  <!-- OUTER ROUNDED SHELL WITH TRUE GEOMETRY-CLIPPED FULL-BLEED LIVE ARTWORK + REAL FROSTED GLASS -->
  <Border x:Name="RootShell" Background="#0D0912" BorderBrush="#44FFFFFF" BorderThickness="1.2" CornerRadius="18">
    <Grid x:Name="RootClipHost">
      <!-- LAYER 0: FULL-BLEED EDGE-TO-EDGE OFFICIAL GTA VI AUTO-CROSSFADE CANVAS (NEVER LEAVES FRAME, NEVER DISAPPEARS!) -->
      <Border CornerRadius="17" ClipToBounds="True" IsHitTestVisible="False">
        <Grid x:Name="FullArtStage" FlowDirection="LeftToRight" Background="#0D0912">
          <Image x:Name="ImgSlideA" Stretch="UniformToFill" HorizontalAlignment="Center" VerticalAlignment="Top"
                 RenderOptions.BitmapScalingMode="HighQuality" RenderTransformOrigin="0.5,0.20" Opacity="1">
            <Image.RenderTransform>
              <ScaleTransform x:Name="ScaleA" ScaleX="1.00" ScaleY="1.00"/>
            </Image.RenderTransform>
          </Image>
          <Image x:Name="ImgSlideB" Stretch="UniformToFill" HorizontalAlignment="Center" VerticalAlignment="Top"
                 RenderOptions.BitmapScalingMode="HighQuality" RenderTransformOrigin="0.5,0.20" Opacity="0">
            <Image.RenderTransform>
              <ScaleTransform x:Name="ScaleB" ScaleX="1.00" ScaleY="1.00"/>
            </Image.RenderTransform>
          </Image>
        </Grid>
      </Border>

      <!-- LAYER 1: HARDWARE-CACHED FROSTED GLASS OVERLAY (ZERO RE-BLUR STUTTER IN SETTINGS/MODS!) -->
      <Border x:Name="FrostedBackdrop" CornerRadius="17" ClipToBounds="True" IsHitTestVisible="False" CacheMode="BitmapCache">
        <Border.OpacityMask>
          <LinearGradientBrush x:Name="FrostMask" StartPoint="0,0" EndPoint="0,1">
            <GradientStop Color="#22FFFFFF" Offset="0.00"/>
            <GradientStop Color="#00FFFFFF" Offset="0.12"/>
            <GradientStop Color="#00FFFFFF" Offset="0.46"/>
            <GradientStop Color="#EEFFFFFF" Offset="0.58"/>
            <GradientStop Color="#FFFFFFFF" Offset="1.00"/>
          </LinearGradientBrush>
        </Border.OpacityMask>
        <Rectangle>
          <Rectangle.Fill>
            <VisualBrush Visual="{Binding ElementName=FullArtStage}" Stretch="None" AlignmentX="Left" AlignmentY="Top"/>
          </Rectangle.Fill>
          <Rectangle.Effect>
            <BlurEffect x:Name="FrostBlur" Radius="24" RenderingBias="Performance"/>
          </Rectangle.Effect>
        </Rectangle>
      </Border>

      <!-- LAYER 2: RESTRAINED CINEMATIC VIGNETTE FOR CRISP LEGIBILITY (WARM VICE PLUM-OBSIDIAN ONLY) -->
      <Border x:Name="ShadeOverlay" CornerRadius="17" IsHitTestVisible="False">
        <Border.Background>
          <LinearGradientBrush x:Name="ShadeBrush" StartPoint="0,0" EndPoint="0,1">
            <GradientStop Color="#660E0914" Offset="0.00"/>
            <GradientStop Color="#080E0914" Offset="0.16"/>
            <GradientStop Color="#000E0914" Offset="0.40"/>
            <GradientStop Color="#9A0E0914" Offset="0.56"/>
            <GradientStop Color="#D40E0914" Offset="0.76"/>
            <GradientStop Color="#E80C0811" Offset="1.00"/>
          </LinearGradientBrush>
        </Border.Background>
      </Border>

      <!-- LAYER 3: INTERACTIVE FLOATING FROSTED GLASS INTERFACE -->
      <Grid x:Name="MainGrid">
        <Grid.RowDefinitions>
          <RowDefinition Height="Auto"/>
          <RowDefinition Height="*"/>
        </Grid.RowDefinitions>

        <!-- FLOATING FROSTED TOP CAPSULE BAR -->
        <Border x:Name="DragBar" Grid.Row="0" Background="#8C130C1A" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="14" Margin="16,12,16,0" Padding="14,7">
          <Grid>
            <Grid.ColumnDefinitions>
              <ColumnDefinition Width="Auto"/>
              <ColumnDefinition Width="*"/>
              <ColumnDefinition Width="Auto"/>
            </Grid.ColumnDefinitions>

            <!-- Official GTA VI Emblem + Pure Brand + Top Tabs (HOME | MODS RIGHT NEXT TO HOME | SETTINGS) -->
            <StackPanel Grid.Column="0" Orientation="Horizontal" VerticalAlignment="Center">
              <Border Width="32" Height="32" CornerRadius="8" BorderBrush="#66FFAE68" BorderThickness="1" Background="#160E1E" Margin="0,0,10,0">
                <Grid x:Name="TopIconClip">
                  <Image x:Name="ImgTopIcon" Stretch="UniformToFill" RenderOptions.BitmapScalingMode="HighQuality"/>
                </Grid>
              </Border>
              <TextBlock x:Name="TxtBrand" Text="فايس كور" FontFamily="Segoe UI Variable Display, Segoe UI" FontSize="16" FontWeight="Black" Foreground="#FFFFFF" VerticalAlignment="Center" Margin="0,0,16,0"/>

              <Border Background="#660E0914" BorderBrush="#26FFFFFF" BorderThickness="1" CornerRadius="11" Padding="4,3" VerticalAlignment="Center">
                <StackPanel Orientation="Horizontal">
                  <Button x:Name="BtnTabHome"     Content="الرئيسية"     Style="{StaticResource NavTabBtn}" Margin="0,0,4,0"/>
                  <Button x:Name="BtnTabMods"     Content="المودات (30)" Style="{StaticResource NavTabBtn}" Margin="0,0,4,0"/>
                  <Button x:Name="BtnTabSettings" Content="الإعدادات"    Style="{StaticResource NavTabBtn}"/>
                </StackPanel>
              </Border>
            </StackPanel>

            <!-- Desktop Shortcut + Language Switcher + Window Controls -->
            <StackPanel Grid.Column="2" Orientation="Horizontal" VerticalAlignment="Center">
              <Button x:Name="BtnTopShortcut" Content="+ اختصار سطح المكتب" Style="{StaticResource SunsetBtn}" Padding="11,4.5" FontSize="10.8" Margin="0,0,8,0"/>
              <ComboBox x:Name="CbUiLanguage" Width="106" Height="28" FontSize="11" Margin="0,0,8,0"/>
              <Button x:Name="BtnMin"   Content="—" Style="{StaticResource WinBtn}" Margin="0,0,5,0"/>
              <Button x:Name="BtnClose" Content="✕" Style="{StaticResource WinBtn}"/>
            </StackPanel>
          </Grid>
        </Border>

        <!-- BODY AREA -->
        <Grid Grid.Row="1" Margin="18,10,18,16">

          <!-- ================= VIEW 1: FULL-BLEED CINEMATIC HOME ================= -->
          <Grid x:Name="ViewHome" Visibility="Visible">
            <Grid.RowDefinitions>
              <RowDefinition Height="*"/>
              <RowDefinition Height="Auto"/>
              <RowDefinition Height="10"/>
              <RowDefinition Height="Auto"/>
              <RowDefinition Height="10"/>
              <RowDefinition Height="Auto"/>
            </Grid.RowDefinitions>

            <!-- OPEN HERO STAGE (100% UNOBSTRUCTED REAL ROCKSTAR ARTWORK + FLOATING LOGO + AUTO-CAROUSEL BAR) -->
            <Grid Grid.Row="0" Margin="4,4,4,10">
              <Grid.RowDefinitions>
                <RowDefinition Height="Auto"/>
                <RowDefinition Height="*"/>
                <RowDefinition Height="Auto"/>
              </Grid.RowDefinitions>

              <!-- Floating Official Logo & Frosted Readiness Pill -->
              <Grid Grid.Row="0">
                <Image x:Name="ImgHeroLogo" Height="64" HorizontalAlignment="Left" VerticalAlignment="Top" Stretch="Uniform" RenderOptions.BitmapScalingMode="HighQuality" IsHitTestVisible="False">
                  <Image.Effect>
                    <DropShadowEffect Color="#000000" BlurRadius="18" ShadowDepth="2" Opacity="0.85"/>
                  </Image.Effect>
                </Image>
                <Border x:Name="BadgePcScore" HorizontalAlignment="Right" VerticalAlignment="Top" Background="#88140D1C" BorderBrush="#44FFAE68" BorderThickness="1" CornerRadius="10" Padding="12,5">
                  <TextBlock x:Name="TxtPcScore" Text="" FontSize="11" FontWeight="Bold" Foreground="#FFE0C6"/>
                </Border>
              </Grid>

              <!-- Bottom Rim of Open Artwork: Scene Title + Sleek Frosted Auto-Carousel Dock -->
              <Grid Grid.Row="2">
                <Grid.ColumnDefinitions>
                  <ColumnDefinition Width="*"/>
                  <ColumnDefinition Width="Auto"/>
                </Grid.ColumnDefinitions>

                <StackPanel Grid.Column="0" VerticalAlignment="Bottom">
                  <TextBlock x:Name="TxtHeroTitle" Text="" FontFamily="Segoe UI Variable Display, Segoe UI" FontSize="26" FontWeight="Black" Foreground="#FFFFFF">
                    <TextBlock.Effect>
                      <DropShadowEffect Color="#000000" BlurRadius="16" ShadowDepth="2" Opacity="0.95"/>
                    </TextBlock.Effect>
                  </TextBlock>
                  <TextBlock x:Name="TxtHeroSub" Text="" FontSize="11.6" FontWeight="SemiBold" Foreground="#FFD8BA" Margin="0,2,0,0">
                    <TextBlock.Effect>
                      <DropShadowEffect Color="#000000" BlurRadius="10" ShadowDepth="1" Opacity="0.9"/>
                    </TextBlock.Effect>
                  </TextBlock>
                </StackPanel>

                <!-- Frosted Auto-Carousel Controls + Animated Progress Bar -->
                <Border Grid.Column="1" FlowDirection="LeftToRight" VerticalAlignment="Bottom" Background="#92130C1A" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="12" Padding="7,6" Margin="14,0,0,0">
                  <StackPanel>
                    <StackPanel Orientation="Horizontal" VerticalAlignment="Center">
                      <Button x:Name="BtnScenePrev" Content="◀" Style="{StaticResource SlidePillBtn}" Width="26" Height="25" Padding="0" Margin="0,0,4,0"/>
                      <StackPanel x:Name="ScenePillsHost" Orientation="Horizontal"/>
                      <Button x:Name="BtnSceneNext" Content="▶" Style="{StaticResource SlidePillBtn}" Width="26" Height="25" Padding="0" Margin="4,0,4,0"/>
                      <Button x:Name="BtnAutoToggle" Content="❚❚" Style="{StaticResource SlidePillBtn}" Width="28" Height="25" Padding="0" FontSize="9.5"/>
                    </StackPanel>
                    <!-- Smooth Auto-Advance Sunset Progress Track -->
                    <Border Background="#26FFFFFF" Height="2.5" CornerRadius="1.5" Margin="2,6,2,0" ClipToBounds="True">
                      <Border x:Name="AutoProgressBar" HorizontalAlignment="Left" Width="0" Background="{StaticResource ViceSunset}" CornerRadius="1.5"/>
                    </Border>
                  </StackPanel>
                </Border>
              </Grid>
            </Grid>

            <!-- FROSTED GLASS GAME FOLDER BAR -->
            <Border x:Name="CardGameFolder" Grid.Row="1" Background="#96150E1D" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="13" Padding="14,8">
              <Grid>
                <Grid.ColumnDefinitions>
                  <ColumnDefinition Width="Auto"/>
                  <ColumnDefinition Width="*"/>
                  <ColumnDefinition Width="Auto"/>
                </Grid.ColumnDefinitions>
                <StackPanel Grid.Column="0" Orientation="Horizontal" VerticalAlignment="Center" Margin="0,0,12,0">
                  <Ellipse x:Name="DotReady" Width="9" Height="9" Fill="#FFAE68" VerticalAlignment="Center" Margin="0,0,8,0"/>
                  <TextBlock x:Name="LblGameFolder" Text="مجلد اللعبة:" FontSize="11.6" FontWeight="Bold" Foreground="#FFF6F0" VerticalAlignment="Center"/>
                </StackPanel>
                <TextBox x:Name="TxtGameDir" Grid.Column="1" FlowDirection="LeftToRight" Height="30" Background="#880B0710" Foreground="#F5ECE6" BorderBrush="#28FFFFFF" Padding="9,5" VerticalContentAlignment="Center" FontSize="11" Margin="0,0,10,0"/>
                <Button x:Name="BtnBrowse" Grid.Column="2" Content="اختر المجلد..." Style="{StaticResource SunsetBtn}" Height="30" Padding="15,0" FontSize="11.2"/>
              </Grid>
            </Border>

            <!-- 3 FROSTED GLASS PLAY MODE CARDS (DISCIPLINED GTA VI PALETTE ONLY!) -->
            <Grid Grid.Row="3">
              <Grid.ColumnDefinitions>
                <ColumnDefinition Width="*"/><ColumnDefinition Width="12"/>
                <ColumnDefinition Width="*"/><ColumnDefinition Width="12"/>
                <ColumnDefinition Width="*"/>
              </Grid.ColumnDefinitions>

              <Border x:Name="CardPreset1" Grid.Column="0" Background="#B0241223" BorderBrush="{StaticResource ViceSunsetBorder}" BorderThickness="1.8" CornerRadius="14" Padding="15,12" Cursor="Hand">
                <StackPanel>
                  <Grid Margin="0,0,0,5">
                    <Border HorizontalAlignment="Left" Background="#44F05689" BorderBrush="#88FFAE68" BorderThickness="1" CornerRadius="6" Padding="8,2">
                      <TextBlock x:Name="P1Tag" Text="" FontSize="9.8" FontWeight="Bold" Foreground="#FFE1C8"/>
                    </Border>
                    <TextBlock x:Name="P1Check" HorizontalAlignment="Right" VerticalAlignment="Center" Text="" FontSize="10.2" FontWeight="Bold" Foreground="#FFAE68"/>
                  </Grid>
                  <TextBlock x:Name="P1Title" Text="" FontFamily="Segoe UI Variable Display, Segoe UI" FontSize="15" FontWeight="Bold" Foreground="#FFFFFF"/>
                  <TextBlock x:Name="P1Spec" Text="" FontSize="10.5" FontWeight="SemiBold" Foreground="#FFBE88" Margin="0,3,0,4" TextTrimming="CharacterEllipsis"/>
                  <TextBlock x:Name="P1Desc" Text="" FontSize="10.6" Foreground="#DDD0DA" TextWrapping="Wrap"/>
                </StackPanel>
              </Border>

              <Border x:Name="CardPreset2" Grid.Column="2" Background="#8A140D1C" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="14" Padding="15,12" Cursor="Hand">
                <StackPanel>
                  <Grid Margin="0,0,0,5">
                    <Border HorizontalAlignment="Left" Background="#28FFFFFF" BorderBrush="#38FFFFFF" BorderThickness="1" CornerRadius="6" Padding="8,2">
                      <TextBlock x:Name="P2Tag" Text="" FontSize="9.8" FontWeight="Bold" Foreground="#F3E5EC"/>
                    </Border>
                    <TextBlock x:Name="P2Check" HorizontalAlignment="Right" VerticalAlignment="Center" Text="" FontSize="10.2" FontWeight="Bold" Foreground="#FFAE68"/>
                  </Grid>
                  <TextBlock x:Name="P2Title" Text="" FontFamily="Segoe UI Variable Display, Segoe UI" FontSize="15" FontWeight="Bold" Foreground="#FFFFFF"/>
                  <TextBlock x:Name="P2Spec" Text="" FontSize="10.5" FontWeight="SemiBold" Foreground="#FFBE88" Margin="0,3,0,4" TextTrimming="CharacterEllipsis"/>
                  <TextBlock x:Name="P2Desc" Text="" FontSize="10.6" Foreground="#DDD0DA" TextWrapping="Wrap"/>
                </StackPanel>
              </Border>

              <Border x:Name="CardPreset3" Grid.Column="4" Background="#8A140D1C" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="14" Padding="15,12" Cursor="Hand">
                <StackPanel>
                  <Grid Margin="0,0,0,5">
                    <Border HorizontalAlignment="Left" Background="#28FFFFFF" BorderBrush="#38FFFFFF" BorderThickness="1" CornerRadius="6" Padding="8,2">
                      <TextBlock x:Name="P3Tag" Text="" FontSize="9.8" FontWeight="Bold" Foreground="#F3E5EC"/>
                    </Border>
                    <TextBlock x:Name="P3Check" HorizontalAlignment="Right" VerticalAlignment="Center" Text="" FontSize="10.2" FontWeight="Bold" Foreground="#FFAE68"/>
                  </Grid>
                  <TextBlock x:Name="P3Title" Text="" FontFamily="Segoe UI Variable Display, Segoe UI" FontSize="15" FontWeight="Bold" Foreground="#FFFFFF"/>
                  <TextBlock x:Name="P3Spec" Text="" FontSize="10.5" FontWeight="SemiBold" Foreground="#FFBE88" Margin="0,3,0,4" TextTrimming="CharacterEllipsis"/>
                  <TextBlock x:Name="P3Desc" Text="" FontSize="10.6" Foreground="#DDD0DA" TextWrapping="Wrap"/>
                </StackPanel>
              </Border>
            </Grid>

            <!-- FROSTED GLASS BOTTOM LAUNCH BAR -->
            <Border Grid.Row="5" Background="#A2150E1E" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="15" Padding="16,12">
              <Grid>
                <Grid.ColumnDefinitions>
                  <ColumnDefinition Width="*"/>
                  <ColumnDefinition Width="Auto"/>
                </Grid.ColumnDefinitions>
                <StackPanel Grid.Column="0" VerticalAlignment="Center" Margin="0,0,14,0">
                  <TextBlock x:Name="TxtReady" Text="" FontSize="12" FontWeight="Bold" Foreground="#FFF6F0" Margin="0,0,0,8"/>
                  <WrapPanel VerticalAlignment="Center">
                    <CheckBox x:Name="ChkArabicMod" Content="تعريب اللعبة المدمج" Foreground="#FFD8BA" FontWeight="Bold" Margin="0,0,10,3"/>
                    <ComboBox x:Name="CbArabicFont" Width="148" Height="26" FontSize="10.6" Margin="0,0,14,3"/>
                    <CheckBox x:Name="ChkOverlay"   Content="عداد الإطارات" Margin="0,0,14,3"/>
                    <CheckBox x:Name="ChkSkipIntro" Content="تخطي المقدمة" Margin="0,0,14,3"/>
                    <Button x:Name="BtnKeys" Content="اختصارات اللعب" Style="{StaticResource GlassBtn}" Height="26" Padding="10,2" FontSize="10.6"/>
                  </WrapPanel>
                </StackPanel>
                <Button x:Name="BtnPlay" Grid.Column="1" Width="236" Height="54" Cursor="Hand">
                  <Button.Template>
                    <ControlTemplate TargetType="Button">
                      <Border x:Name="pb" CornerRadius="13" BorderBrush="#88FFE0C2" BorderThickness="1.2" Background="{StaticResource ViceSunset}">
                        <Border.Effect>
                          <DropShadowEffect Color="#EE4F84" BlurRadius="22" ShadowDepth="0" Opacity="0.52"/>
                        </Border.Effect>
                        <TextBlock x:Name="TxtPlayBtn" Text="▶   تشغيل اللعبة" FontFamily="Segoe UI Variable Display, Segoe UI" Foreground="#140A12" FontSize="17.5" FontWeight="Black" HorizontalAlignment="Center" VerticalAlignment="Center"/>
                      </Border>
                      <ControlTemplate.Triggers>
                        <Trigger Property="IsMouseOver" Value="True"><Setter TargetName="pb" Property="Opacity" Value="0.94"/></Trigger>
                        <Trigger Property="IsPressed" Value="True"><Setter TargetName="pb" Property="Opacity" Value="0.82"/></Trigger>
                      </ControlTemplate.Triggers>
                    </ControlTemplate>
                  </Button.Template>
                </Button>
              </Grid>
            </Border>
          </Grid>

          <!-- ================= VIEW 2: MODS MANAGER (FROSTED OVER LIVE ARTWORK!) ================= -->
          <Grid x:Name="ViewMods" Visibility="Collapsed">
            <Grid.RowDefinitions>
              <RowDefinition Height="Auto"/>
              <RowDefinition Height="10"/>
              <RowDefinition Height="*"/>
              <RowDefinition Height="Auto"/>
            </Grid.RowDefinitions>

            <Border Grid.Row="0" Background="#A2170F20" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="14" Padding="15,11">
              <Grid>
                <Grid.ColumnDefinitions>
                  <ColumnDefinition Width="*"/>
                  <ColumnDefinition Width="Auto"/>
                </Grid.ColumnDefinitions>
                <StackPanel Grid.Column="0" VerticalAlignment="Center" Margin="0,0,14,0">
                  <StackPanel Orientation="Horizontal" Margin="0,0,0,4">
                    <TextBlock x:Name="ModSecTitle" Text="" FontSize="14.5" FontWeight="Black" Foreground="#FFD8BA" VerticalAlignment="Center" Margin="0,0,16,0"/>
                    <CheckBox x:Name="ChkEnableMods" Content="" Foreground="#F7EFEA" FontWeight="Bold"/>
                  </StackPanel>
                  <TextBlock x:Name="TxtModGuide" Text="" FontSize="11.2" Foreground="#DCD0DA" TextWrapping="Wrap"/>
                </StackPanel>
                <StackPanel Grid.Column="1" Orientation="Horizontal" VerticalAlignment="Center">
                  <Button x:Name="BtnAddLocalMod" Content="" Style="{StaticResource SunsetBtn}" Height="32" Margin="0,0,8,0"/>
                  <Button x:Name="BtnOpenModsDir" Content="" Style="{StaticResource GlassBtn}" Height="32"/>
                </StackPanel>
              </Grid>
            </Border>

            <Grid Grid.Row="2">
              <Grid.ColumnDefinitions>
                <ColumnDefinition Width="1.62*"/>
                <ColumnDefinition Width="12"/>
                <ColumnDefinition Width="0.88*"/>
              </Grid.ColumnDefinitions>

              <Border Grid.Column="0" Background="#9E140D1C" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="14" Padding="14,11">
                <Grid>
                  <Grid.RowDefinitions>
                    <RowDefinition Height="Auto"/>
                    <RowDefinition Height="8"/>
                    <RowDefinition Height="*"/>
                    <RowDefinition Height="8"/>
                    <RowDefinition Height="Auto"/>
                    <RowDefinition Height="8"/>
                    <RowDefinition Height="Auto"/>
                  </Grid.RowDefinitions>

                  <Grid Grid.Row="0">
                    <Grid.ColumnDefinitions>
                      <ColumnDefinition Width="Auto"/>
                      <ColumnDefinition Width="*"/>
                      <ColumnDefinition Width="164"/>
                    </Grid.ColumnDefinitions>
                    <TextBlock x:Name="LblCatalogMods" Grid.Column="0" Text="" FontSize="12" FontWeight="Bold" Foreground="#FFBE88" VerticalAlignment="Center" Margin="0,0,10,0"/>
                    <TextBox x:Name="TxtModSearch" Grid.Column="1" Height="29" Background="#880B0710" Foreground="#F5ECE6" BorderBrush="#2AFFFFFF" Padding="9,4" FontSize="11.2" VerticalContentAlignment="Center" Margin="0,0,8,0"/>
                    <ComboBox x:Name="CbModCat" Grid.Column="2" Height="29" FontSize="10.8"/>
                  </Grid>

                  <ListBox x:Name="LstCatalogMods" Grid.Row="2" Background="Transparent" BorderThickness="0" ScrollViewer.HorizontalScrollBarVisibility="Disabled"/>

                  <Border Grid.Row="4" Background="#B41D1124" BorderBrush="#55F05689" BorderThickness="1" CornerRadius="11" Padding="12,9">
                    <StackPanel>
                      <Grid Margin="0,0,0,4">
                        <TextBlock x:Name="TxtModDetTitle" Text="" FontSize="12.6" FontWeight="Black" Foreground="#FFFFFF"/>
                        <TextBlock x:Name="TxtModDetMeta" HorizontalAlignment="Right" Text="" FontSize="10.2" FontWeight="SemiBold" Foreground="#FFBE88"/>
                      </Grid>
                      <TextBlock x:Name="TxtModDetWhat" Text="" FontSize="11.2" Foreground="#F3EAE6" TextWrapping="Wrap" Margin="0,0,0,4"/>
                      <TextBlock x:Name="TxtModDetHow"  Text="" FontSize="10.8" FontWeight="SemiBold" Foreground="#FFD8BA" TextWrapping="Wrap"/>
                    </StackPanel>
                  </Border>

                  <WrapPanel Grid.Row="6">
                    <Button x:Name="BtnModInstall" Content="" Style="{StaticResource SunsetBtn}" Height="32" Padding="14,4" FontSize="11.2" Margin="0,0,8,0"/>
                    <Button x:Name="BtnModOpenUrl" Content="" Style="{StaticResource GlassBtn}"  Height="32" Padding="12,4" FontSize="11"   Margin="0,0,8,0"/>
                    <Button x:Name="BtnModSyncPw"  Content="" Style="{StaticResource GlassBtn}"  Height="32" Padding="12,4" FontSize="11"/>
                  </WrapPanel>
                </Grid>
              </Border>

              <Border Grid.Column="2" Background="#9E140D1C" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="14" Padding="14,11">
                <Grid>
                  <Grid.RowDefinitions>
                    <RowDefinition Height="Auto"/>
                    <RowDefinition Height="8"/>
                    <RowDefinition Height="*"/>
                    <RowDefinition Height="8"/>
                    <RowDefinition Height="Auto"/>
                  </Grid.RowDefinitions>
                  <Grid Grid.Row="0">
                    <TextBlock x:Name="LblInstalledMods" Text="" FontSize="12" FontWeight="Bold" Foreground="#FFBE88" VerticalAlignment="Center"/>
                    <Border HorizontalAlignment="Right" Background="#44F05689" BorderBrush="#88FFAE68" BorderThickness="1" CornerRadius="7" Padding="8,2">
                      <TextBlock x:Name="TxtInstalledCount" Text="0" FontSize="10.5" FontWeight="Bold" Foreground="#FFF6F0"/>
                    </Border>
                  </Grid>
                  <ListBox x:Name="LstInstalledMods" Grid.Row="2" Background="Transparent" BorderThickness="0" ScrollViewer.HorizontalScrollBarVisibility="Disabled"/>
                  <WrapPanel Grid.Row="4">
                    <Button x:Name="BtnModToggle"  Content="" Style="{StaticResource SunsetBtn}" Height="31" Padding="11,4" FontSize="10.8" Margin="0,0,6,0"/>
                    <Button x:Name="BtnModRemove"  Content="" Style="{StaticResource GlassBtn}"  Height="31" Padding="11,4" FontSize="10.8" Margin="0,0,6,0"/>
                    <Button x:Name="BtnModRefresh" Content="" Style="{StaticResource GlassBtn}"  Height="31" Padding="10,4" FontSize="10.8"/>
                  </WrapPanel>
                </Grid>
              </Border>
            </Grid>

            <TextBlock x:Name="TxtModStatus" Grid.Row="3" FontSize="11" FontWeight="SemiBold" Foreground="#FFD8BA" Margin="4,8,4,0" Text=""/>
          </Grid>

          <!-- ================= VIEW 3: SETTINGS (FROSTED OVER LIVE ARTWORK, 100% SINGLE LANGUAGE!) ================= -->
          <ScrollViewer x:Name="ViewSettings" Visibility="Collapsed" VerticalScrollBarVisibility="Auto">
            <StackPanel>
              <Grid Margin="0,0,0,12">
                <Grid.ColumnDefinitions>
                  <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                  <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                  <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                  <ColumnDefinition Width="*"/>
                </Grid.ColumnDefinitions>
                <Border Grid.Column="0" Background="#9E150E1D" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="12" Padding="13,10">
                  <StackPanel><TextBlock x:Name="LblStatCache" Text="" FontSize="10.2" Foreground="#CBBDC8"/><TextBlock x:Name="StatCache" Text="..." FontSize="13.5" FontWeight="Bold" Foreground="#FFF6F0" Margin="0,2,0,0"/></StackPanel>
                </Border>
                <Border Grid.Column="2" Background="#9E150E1D" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="12" Padding="13,10">
                  <StackPanel><TextBlock x:Name="LblStatSaves" Text="" FontSize="10.2" Foreground="#CBBDC8"/><TextBlock x:Name="StatSaves" Text="..." FontSize="13.5" FontWeight="Bold" Foreground="#FFF6F0" Margin="0,2,0,0"/></StackPanel>
                </Border>
                <Border Grid.Column="4" Background="#9E150E1D" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="12" Padding="13,10">
                  <StackPanel><TextBlock x:Name="LblStatArabic" Text="" FontSize="10.2" Foreground="#CBBDC8"/><TextBlock x:Name="StatArabic" Text="..." FontSize="13.5" FontWeight="Bold" Foreground="#FFD8BA" Margin="0,2,0,0"/></StackPanel>
                </Border>
                <Border Grid.Column="6" Background="#9E150E1D" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="12" Padding="13,10">
                  <StackPanel><TextBlock x:Name="LblStatMods" Text="" FontSize="10.2" Foreground="#CBBDC8"/><TextBlock x:Name="StatMods" Text="..." FontSize="13.5" FontWeight="Bold" Foreground="#FF9EB8" Margin="0,2,0,0"/></StackPanel>
                </Border>
              </Grid>

              <Border Background="#A2140D1C" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="14" Padding="16,13" Margin="0,0,0,12">
                <StackPanel>
                  <Grid Margin="0,0,0,10">
                    <TextBlock x:Name="Sec1Title" Text="" FontSize="13.2" FontWeight="Bold" Foreground="#FFBE88" VerticalAlignment="Center"/>
                    <Button x:Name="BtnResetOptimal" HorizontalAlignment="Right" Content="" Style="{StaticResource SunsetBtn}" Padding="12,4" FontSize="10.8"/>
                  </Grid>
                  <Grid Margin="0,0,0,10">
                    <Grid.ColumnDefinitions>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/>
                    </Grid.ColumnDefinitions>
                    <StackPanel Grid.Column="0"><TextBlock x:Name="LblRes"   Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbResolution"/></StackPanel>
                    <StackPanel Grid.Column="2"><TextBlock x:Name="LblUp"    Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbUpscaler"/></StackPanel>
                    <StackPanel Grid.Column="4"><TextBlock x:Name="LblUpQ"   Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbUpscaleQuality"/></StackPanel>
                    <StackPanel Grid.Column="6"><TextBlock x:Name="LblRt"    Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbRenderProfile"/></StackPanel>
                    <StackPanel Grid.Column="8"><TextBlock x:Name="LblFg"    Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbFrameGen"/></StackPanel>
                  </Grid>
                  <Grid>
                    <Grid.ColumnDefinitions>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/>
                    </Grid.ColumnDefinitions>
                    <StackPanel Grid.Column="0"><TextBlock x:Name="LblFps"   Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbFrameRate"/></StackPanel>
                    <StackPanel Grid.Column="2"><TextBlock x:Name="LblLat"   Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbAntiLag"/></StackPanel>
                    <StackPanel Grid.Column="4"><TextBlock x:Name="LblTex"   Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbTextureDetail"/></StackPanel>
                    <StackPanel Grid.Column="6"><TextBlock x:Name="LblSharp" Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbSharpening"/></StackPanel>
                    <StackPanel Grid.Column="8"><TextBlock x:Name="LblBlur"  Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbMotionBlur"/></StackPanel>
                  </Grid>
                  <Grid Margin="0,10,0,0">
                    <Grid.ColumnDefinitions>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/>
                    </Grid.ColumnDefinitions>
                    <StackPanel Grid.Column="0"><TextBlock x:Name="LblDlss5"      Text="" FontSize="10.6" Foreground="#FFBE88" FontWeight="SemiBold" Margin="0,0,0,4"/><ComboBox x:Name="CbDlss5"/></StackPanel>
                    <StackPanel Grid.Column="2"><TextBlock x:Name="LblDlssgSm86"  Text="" FontSize="10.6" Foreground="#FFBE88" FontWeight="SemiBold" Margin="0,0,0,4"/><ComboBox x:Name="CbDlssgSm86"/></StackPanel>
                    <StackPanel Grid.Column="4"><TextBlock x:Name="LblOptiScaler" Text="" FontSize="10.6" Foreground="#FFBE88" FontWeight="SemiBold" Margin="0,0,0,4"/><ComboBox x:Name="CbOptiScaler"/></StackPanel>
                  </Grid>
                </StackPanel>
              </Border>

              <Border Background="#A2140D1C" BorderBrush="{StaticResource GlassRim}" BorderThickness="1" CornerRadius="14" Padding="16,13">
                <StackPanel>
                  <TextBlock x:Name="Sec2Title" Text="" FontSize="13.2" FontWeight="Bold" Foreground="#FFBE88" Margin="0,0,0,10"/>
                  <Grid Margin="0,0,0,12">
                    <Grid.ColumnDefinitions>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/><ColumnDefinition Width="10"/>
                      <ColumnDefinition Width="*"/>
                    </Grid.ColumnDefinitions>
                    <StackPanel Grid.Column="0"><TextBlock x:Name="LblCon"  Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbConsole"/></StackPanel>
                    <StackPanel Grid.Column="2"><TextBlock x:Name="LblCtrl" Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbControls"/></StackPanel>
                    <StackPanel Grid.Column="4"><TextBlock x:Name="LblPrm"  Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbPrompts"/></StackPanel>
                    <StackPanel Grid.Column="6"><TextBlock x:Name="LblLoc"  Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbGameLocale"/></StackPanel>
                    <StackPanel Grid.Column="8"><TextBlock x:Name="LblWin"  Text="" FontSize="10.6" Foreground="#DDD0DA" Margin="0,0,0,4"/><ComboBox x:Name="CbWindow"/></StackPanel>
                  </Grid>

                  <WrapPanel Margin="0,0,0,10">
                    <Button x:Name="BtnShortcutLauncher" Content="" Style="{StaticResource SunsetBtn}" Margin="0,0,8,7"/>
                    <Button x:Name="BtnShortcutDirect"   Content="" Style="{StaticResource SunsetBtn}" Margin="0,0,8,7"/>
                    <Button x:Name="BtnOpenSaves"        Content="" Style="{StaticResource GlassBtn}"  Margin="0,0,8,7"/>
                    <Button x:Name="BtnLatestLog"        Content="" Style="{StaticResource GlassBtn}"  Margin="0,0,8,7"/>
                    <Button x:Name="BtnLatestBench"      Content="" Style="{StaticResource GlassBtn}"  Margin="0,0,8,7"/>
                    <Button x:Name="BtnEditBindings"     Content="" Style="{StaticResource GlassBtn}"  Margin="0,0,8,7"/>
                    <Button x:Name="BtnAddDlss"          Content="" Style="{StaticResource GlassBtn}"  Margin="0,0,8,7"/>
                    <Button x:Name="BtnCleanLogs"        Content="" Style="{StaticResource GlassBtn}"  Margin="0,0,8,7"/>
                    <Button x:Name="BtnResetCache"       Content="" Style="{StaticResource GlassBtn}"  Margin="0,0,8,7"/>
                  </WrapPanel>

                  <Grid Margin="0,0,0,8">
                    <Grid.ColumnDefinitions><ColumnDefinition Width="Auto"/><ColumnDefinition Width="*"/></Grid.ColumnDefinitions>
                    <TextBlock x:Name="LblExtra" Text="" Foreground="#CBBDC8" FontSize="10.8" VerticalAlignment="Center" Margin="0,0,10,0"/>
                    <TextBox x:Name="TxtExtra" Grid.Column="1" FlowDirection="LeftToRight" Height="29" Background="#880B0710" Foreground="#F5ECE6" BorderBrush="#28FFFFFF" Padding="8,4" VerticalContentAlignment="Center"/>
                  </Grid>
                  <CheckBox x:Name="ChkAutoHygiene" Content="" Margin="0,0,0,6"/>
                  <TextBlock x:Name="TxtSysStatus" FontSize="11" FontWeight="SemiBold" Foreground="#FFD8BA" Text=""/>
                  <TextBlock x:Name="TxtSysMyPc"   FontSize="10.4" Foreground="#BFAFB9" TextWrapping="Wrap" Margin="0,4,0,0" Text=""/>
                </StackPanel>
              </Border>
            </StackPanel>
          </ScrollViewer>
        </Grid>
      </Grid>
    </Grid>
  </Border>
</Window>
'@

    $reader = New-Object System.Xml.XmlNodeReader $xaml
    $win = [Windows.Markup.XamlReader]::Load($reader)
    function Ctrl($name) { $win.FindName($name) }

    function Update-RoundedClips {
        $hostG = Ctrl 'RootClipHost'
        if ($hostG) {
            $w = if ($hostG.ActualWidth -gt 0) { $hostG.ActualWidth } else { $win.Width - 2.4 }
            $h = if ($hostG.ActualHeight -gt 0) { $hostG.ActualHeight } else { $win.Height - 2.4 }
            $rg = New-Object System.Windows.Media.RectangleGeometry([System.Windows.Rect]::new(0, 0, $w, $h), 16.8, 16.8)
            $rg.Freeze()
            $hostG.Clip = $rg
        }
        $icoG = Ctrl 'TopIconClip'
        if ($icoG) {
            $iw = if ($icoG.ActualWidth -gt 0) { $icoG.ActualWidth } else { 30.0 }
            $ih = if ($icoG.ActualHeight -gt 0) { $icoG.ActualHeight } else { 30.0 }
            $ig = New-Object System.Windows.Media.RectangleGeometry([System.Windows.Rect]::new(0, 0, $iw, $ih), 7.0, 7.0)
            $ig.Freeze()
            $icoG.Clip = $ig
        }
    }
    $win.Add_Loaded({ Update-RoundedClips })
    (Ctrl 'RootClipHost').Add_SizeChanged({ Update-RoundedClips })

    if (Test-Path -LiteralPath $IconPath) {
        try {
            $icoBmp = Load-BitmapFast $IconPath 0
            if ($icoBmp) { $win.Icon = $icoBmp; (Ctrl 'ImgTopIcon').Source = $icoBmp }
        } catch {}
    }
    if (Test-Path -LiteralPath $LogoPath) {
        $logoBmp = Load-BitmapFast $LogoPath 480
        if ($logoBmp) { (Ctrl 'ImgHeroLogo').Source = $logoBmp }
    }

    $bc            = New-Object System.Windows.Media.BrushConverter
    $brSunsetBd    = $win.FindResource('ViceSunsetBorder')
    $brGlassRim    = $win.FindResource('GlassRim')
    $brCardActive  = $bc.ConvertFromString('#B4281226')
    $brCardIdle    = $bc.ConvertFromString('#88140D1C')
    $brTabActive   = $bc.ConvertFromString('#9E34152B')
    $brRose        = $bc.ConvertFromString('#F05689')
    $brGold        = $bc.ConvertFromString('#FFAE68')
    $brWhite       = $bc.ConvertFromString('#FFFFFF')
    $brMuted       = $bc.ConvertFromString('#D4C4CE')
    $brSub         = $bc.ConvertFromString('#DDD0DA')
    $brTrans       = [System.Windows.Media.Brushes]::Transparent

    $script:ActiveTab       = 'Home'
    $script:CatalogMods     = $null
    $script:CatalogCount    = if (Test-Path -LiteralPath $ModsCatPath) { [regex]::Matches(([IO.File]::ReadAllText($ModsCatPath)), '"id"\s*:').Count } else { 0 }
    $script:FilteredCatalog = @()
    $script:InstalledItems  = @()
    $script:ModsLoaded      = $false
    $script:Suppress        = $false

    # === FULL-BLEED AUTO-CROSSFADE CAROUSEL ENGINE (NEVER DISAPPEARS, NEVER LEAVES FRAME!) ===
    $script:HeroSceneIdx  = [int]$s.HeroScene
    $script:FrontIsA      = $true
    $script:AutoCycleOn   = ($s.AutoCycle -ne 'Off')
    $script:AutoTickCount = 0
    $script:AutoDurationT = 60  # 60 ticks * 100ms = 6.0 seconds per slide
    $script:SceneButtons  = @()

    $imgA   = Ctrl 'ImgSlideA'; $imgB   = Ctrl 'ImgSlideB'
    $scaleA = Ctrl 'ScaleA';    $scaleB = Ctrl 'ScaleB'
    $progBar = Ctrl 'AutoProgressBar'

    function Rebuild-ScenePills {
        $isAr = ($s.UiLanguage -eq 'العربية')
        $hostP = Ctrl 'ScenePillsHost'
        $hostP.Children.Clear()
        $btns = [System.Collections.Generic.List[object]]::new()
        for ($i = 0; $i -lt $HeroScenes.Count; $i++) {
            $sc = $HeroScenes[$i]
            $b = New-Object System.Windows.Controls.Button
            $b.Content = if ($isAr) { $sc.PillAr } else { $sc.PillEn }
            $b.Tag = $i
            $b.Style = $win.FindResource('SlidePillBtn')
            $b.Margin = [System.Windows.Thickness]::new(2, 0, 2, 0)
            $b.Height = 25
            $b.Padding = [System.Windows.Thickness]::new(9, 0, 9, 0)
            $b.Add_Click({ param($sender, $ev); Switch-HeroSlide ([int]$sender.Tag) $true })
            [void]$hostP.Children.Add($b)
            $btns.Add($b)
        }
        $script:SceneButtons = @($btns)
        Highlight-ScenePills
    }

    function Highlight-ScenePills {
        for ($i = 0; $i -lt $script:SceneButtons.Count; $i++) {
            $b = $script:SceneButtons[$i]
            if ($i -eq $script:HeroSceneIdx) {
                $b.Background  = $bc.ConvertFromString('#CC38172E')
                $b.BorderBrush = $brGold
                $b.Foreground  = $brWhite
            } else {
                $b.Background  = $bc.ConvertFromString('#7A130D1B')
                $b.BorderBrush = $bc.ConvertFromString('#28FFFFFF')
                $b.Foreground  = $brMuted
            }
        }
    }

    function Start-KenBurns($scaleObj) {
        $anim = New-Object System.Windows.Media.Animation.DoubleAnimation
        $anim.From = 1.00; $anim.To = 1.045
        $anim.Duration = [System.Windows.Duration]::new([TimeSpan]::FromSeconds(6.8))
        $anim.EasingFunction = New-Object System.Windows.Media.Animation.SineEase
        $scaleObj.BeginAnimation([System.Windows.Media.ScaleTransform]::ScaleXProperty, $anim)
        $scaleObj.BeginAnimation([System.Windows.Media.ScaleTransform]::ScaleYProperty, $anim)
    }

    function Switch-HeroSlide([int]$idx, [bool]$animate = $true) {
        $newIdx = (($idx % $HeroScenes.Count) + $HeroScenes.Count) % $HeroScenes.Count
        $script:HeroSceneIdx  = $newIdx
        $script:AutoTickCount = 0
        $s.HeroScene = [string]$newIdx
        $sc   = $HeroScenes[$newIdx]
        $bmp  = Load-BitmapFast (Join-Path $Assets $sc.File) 1280
        if ($bmp) {
            $valign = if ($sc.AlignY -eq 'Center') { [System.Windows.VerticalAlignment]::Center } else { [System.Windows.VerticalAlignment]::Top }
            if (-not $animate -or $null -eq $imgA.Source) {
                $imgA.VerticalAlignment = $valign
                $imgA.Source = $bmp
                $imgA.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $null); $imgA.Opacity = 1.0
                $imgB.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $null); $imgB.Opacity = 0.0
                $script:FrontIsA = $true
                Start-KenBurns $scaleA
            } else {
                $dur = [System.Windows.Duration]::new([TimeSpan]::FromMilliseconds(750))
                $fadeIn  = New-Object System.Windows.Media.Animation.DoubleAnimation(0.0, 1.0, $dur)
                $fadeOut = New-Object System.Windows.Media.Animation.DoubleAnimation(1.0, 0.0, $dur)
                if ($script:FrontIsA) {
                    $imgB.VerticalAlignment = $valign; $imgB.Source = $bmp
                    Start-KenBurns $scaleB
                    $imgB.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $fadeIn)
                    $imgA.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $fadeOut)
                    $script:FrontIsA = $false
                } else {
                    $imgA.VerticalAlignment = $valign; $imgA.Source = $bmp
                    Start-KenBurns $scaleA
                    $imgA.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $fadeIn)
                    $imgB.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $fadeOut)
                    $script:FrontIsA = $true
                }
            }
        }
        $isAr = ($s.UiLanguage -eq 'العربية')
        (Ctrl 'TxtHeroTitle').Text = if ($isAr) { $sc.TitleAr } else { $sc.TitleEn }
        Highlight-ScenePills
    }

    # Automatic smooth slideshow timer (runs cleanly on WPF Dispatcher, pauses when user toggles pause)
    $script:SlideTimer = New-Object System.Windows.Threading.DispatcherTimer
    $script:SlideTimer.Interval = [TimeSpan]::FromMilliseconds(100)
    $script:SlideTimer.Add_Tick({
        if (-not $script:AutoCycleOn) { return }
        $script:AutoTickCount++
        $parentW = if ($progBar.Parent -and $progBar.Parent.ActualWidth -gt 10) { $progBar.Parent.ActualWidth } else { 320.0 }
        $progBar.Width = [math]::Min($parentW, ($script:AutoTickCount / [double]$script:AutoDurationT) * $parentW)
        if ($script:AutoTickCount -ge $script:AutoDurationT) {
            Switch-HeroSlide ($script:HeroSceneIdx + 1) $true
        }
    })

    (Ctrl 'BtnScenePrev').Add_Click({ Switch-HeroSlide ($script:HeroSceneIdx - 1) $true })
    (Ctrl 'BtnSceneNext').Add_Click({ Switch-HeroSlide ($script:HeroSceneIdx + 1) $true })
    (Ctrl 'BtnAutoToggle').Add_Click({
        $script:AutoCycleOn = -not $script:AutoCycleOn
        $s.AutoCycle = if ($script:AutoCycleOn) { 'On' } else { 'Off' }
        (Ctrl 'BtnAutoToggle').Content = if ($script:AutoCycleOn) { '❚❚' } else { '▶' }
        if (-not $script:AutoCycleOn) { $progBar.Width = 0 }
    })

    # === STRICT SINGLE-LANGUAGE COMBOBOX POPULATION ===
    foreach ($ul in $UiLanguageChoices) { [void](Ctrl 'CbUiLanguage').Items.Add($ul) }

    function Find-SpecIndex($specList, [string]$key) {
        for ($i = 0; $i -lt $specList.Count; $i++) { if ($specList[$i].Key -eq $key) { return $i } }
        return 0
    }

    function Populate-LocalizedCombos {
        $isAr = ($s.UiLanguage -eq 'العربية')
        $prevSup = $script:Suppress; $script:Suppress = $true
        try {
            foreach ($k in $LocalizedChoiceSpecs.Keys) {
                $cb = Ctrl "Cb$k"
                $specs = $LocalizedChoiceSpecs[$k]
                $cb.Items.Clear()
                foreach ($sp in $specs) { [void]$cb.Items.Add($(if ($isAr) { [string]$sp.Ar } else { [string]$sp.En })) }
                $cb.SelectedIndex = Find-SpecIndex $specs ([string]$s[$k])
            }
            $cbCat = Ctrl 'CbModCat'
            $curCatIdx = if ($cbCat.SelectedIndex -ge 0 -and $cbCat.SelectedIndex -lt $ModCategorySpecs.Count) { $cbCat.SelectedIndex } else { 0 }
            $cbCat.Items.Clear()
            foreach ($sp in $ModCategorySpecs) { [void]$cbCat.Items.Add($(if ($isAr) { [string]$sp.Ar } else { [string]$sp.En })) }
            $cbCat.SelectedIndex = $curCatIdx
        } finally { $script:Suppress = $prevSup }
    }

    # Switch between Home (clear top art + frosted bottom glass) and Mods/Settings (full-window frosted glass over live art — artwork NEVER disappears!)
    $script:CacheScanStarted = $false
    $script:CacheScanTask    = $null

    function Start-AsyncCacheSizeScan {
        if ($script:CacheScanStarted -or $SmokeTest -or $CaptureOut) { return }
        if ($null -ne $script:CachedCacheMB) { return }
        if (-not (Test-Path -LiteralPath $CacheDir)) { $script:CachedCacheMB = 0.0; return }
        $script:CacheScanStarted = $true
        $dirPath = $CacheDir
        $disp    = $win.Dispatcher
        $script:CacheScanTask = [System.Threading.Tasks.Task]::Run([Action]{
            $sum = [int64]0
            try {
                $di = New-Object System.IO.DirectoryInfo($dirPath)
                foreach ($f in $di.EnumerateFiles('*', [System.IO.SearchOption]::AllDirectories)) { $sum += $f.Length }
            } catch {}
            $mb = [math]::Round($sum / 1MB, 1)
            try {
                [void]$disp.BeginInvoke([Action]{
                    $script:CachedCacheMB = $mb
                    $isArNow = ($s.UiLanguage -eq 'العربية')
                    (Ctrl 'StatCache').Text = if ($mb -gt 0) {
                        if ($isArNow) { "$mb ميجابايت" } else { "$mb MB" }
                    } else {
                        if ($isArNow) { 'فارغ' } else { 'Empty (0 MB)' }
                    }
                })
            } catch {}
        })
    }

    function Set-FrostProfile([bool]$fullWindowFrost) {
        $mask  = Ctrl 'FrostMask'
        $shade = Ctrl 'ShadeBrush'
        $blur  = Ctrl 'FrostBlur'
        if ($fullWindowFrost) {
            if ($blur) { $blur.Radius = 18 }
            $mask.GradientStops[0].Color = [System.Windows.Media.Color]::FromArgb(255,255,255,255)
            $mask.GradientStops[1].Color = [System.Windows.Media.Color]::FromArgb(255,255,255,255)
            $mask.GradientStops[2].Color = [System.Windows.Media.Color]::FromArgb(255,255,255,255)
            $shade.GradientStops[0].Color = [System.Windows.Media.Color]::FromArgb(196,14,9,20)
            $shade.GradientStops[1].Color = [System.Windows.Media.Color]::FromArgb(204,14,9,20)
            $shade.GradientStops[2].Color = [System.Windows.Media.Color]::FromArgb(212,14,9,20)
        } else {
            if ($blur) { $blur.Radius = 24 }
            $mask.GradientStops[0].Color = [System.Windows.Media.Color]::FromArgb(34,255,255,255)
            $mask.GradientStops[1].Color = [System.Windows.Media.Color]::FromArgb(0,255,255,255)
            $mask.GradientStops[2].Color = [System.Windows.Media.Color]::FromArgb(0,255,255,255)
            $shade.GradientStops[0].Color = [System.Windows.Media.Color]::FromArgb(102,14,9,20)
            $shade.GradientStops[1].Color = [System.Windows.Media.Color]::FromArgb(8,14,9,20)
            $shade.GradientStops[2].Color = [System.Windows.Media.Color]::FromArgb(0,14,9,20)
        }
    }

    function Switch-Tab([string]$tab) {
        $script:ActiveTab = $tab
        (Ctrl 'ViewHome').Visibility     = if ($tab -eq 'Home')     { 'Visible' } else { 'Collapsed' }
        (Ctrl 'ViewMods').Visibility     = if ($tab -eq 'Mods')     { 'Visible' } else { 'Collapsed' }
        (Ctrl 'ViewSettings').Visibility = if ($tab -eq 'Settings') { 'Visible' } else { 'Collapsed' }
        Set-FrostProfile ($tab -ne 'Home')

        # Pause background Ken-Burns/carousel timer outside Home so Settings & Mods have 0 background UI ticks!
        if ($tab -eq 'Home') {
            if ($script:AutoCycleOn -and -not $SmokeTest -and -not $CaptureOut) { $script:SlideTimer.Start() }
        } else {
            try { $script:SlideTimer.Stop() } catch {}
        }

        foreach ($pair in @(@('Home','BtnTabHome'),@('Mods','BtnTabMods'),@('Settings','BtnTabSettings'))) {
            $b = Ctrl $pair[1]
            if ($tab -eq $pair[0]) { $b.Background = $brTabActive; $b.BorderBrush = $brSunsetBd; $b.Foreground = $brWhite }
            else { $b.Background = $brTrans; $b.BorderBrush = $brTrans; $b.Foreground = $brMuted }
        }
        if ($tab -eq 'Mods' -and -not $script:ModsLoaded) {
            $script:ModsLoaded = $true
            if ($null -eq $script:CatalogMods) {
                $script:CatalogMods = @(Load-ModsCatalog)
                $script:CatalogCount = $script:CatalogMods.Count
            }
            Refresh-ModsUI
        } elseif ($tab -eq 'Settings') {
            # Instant non-blocking UI update (<5 ms) + single off-thread cache size scan!
            Refresh-Storage $false
            Start-AsyncCacheSizeScan
        }
    }

    function Apply-UiStrings {
        $isAr = ($s.UiLanguage -eq 'العربية')
        (Ctrl 'MainGrid').FlowDirection = if ($isAr) { [System.Windows.FlowDirection]::RightToLeft } else { [System.Windows.FlowDirection]::LeftToRight }
        $catCnt = if ($null -ne $script:CatalogMods) { $script:CatalogMods.Count } else { $script:CatalogCount }
        $sc = $HeroScenes[$script:HeroSceneIdx]

        if ($isAr) {
            $win.Title                        = 'مشغّل فايس كور'
            (Ctrl 'TxtBrand').Text            = 'فايس كور'
            (Ctrl 'BtnTabHome').Content       = 'الرئيسية'
            (Ctrl 'BtnTabMods').Content       = "المودات ($catCnt)"
            (Ctrl 'BtnTabSettings').Content   = 'الإعدادات'
            (Ctrl 'BtnTopShortcut').Content   = '+ اختصار سطح المكتب'
            (Ctrl 'TxtHeroTitle').Text        = $sc.TitleAr
            (Ctrl 'LblGameFolder').Text       = 'مجلد اللعبة:'
            (Ctrl 'BtnBrowse').Content        = 'اختر المجلد...'
            (Ctrl 'P1Tag').Text               = 'مقترح 1 · أعلى إطارات حقيقية'
            (Ctrl 'P1Title').Text             = 'أداء حقيقي · تتبع أشعة ذكي'
            (Ctrl 'P1Spec').Text              = 'دقة فائقة · تظليل متغير · بدون توليد · إطارات مفتوحة'
            (Ctrl 'P1Desc').Text              = 'مقترحنا الأول لأعلى إطارات حقيقية: يحافظ على الإضاءة والانعكاسات مع التظليل المتغير والشيدرات المطوّرة.'
            (Ctrl 'P2Tag').Text               = 'مقترح 2 · جودة وسلاسة فائقة'
            (Ctrl 'P2Title').Text             = 'جودة كاملة · سلاسة مضاعفة'
            (Ctrl 'P2Spec').Text              = 'جودة عالية · تتبع أشعة كامل · مضاعفة ناعمة'
            (Ctrl 'P2Desc').Text              = 'مقترحنا الثاني لأقصى جمال بصري: تتبع أشعة كامل بنسبة 100% مع مضاعفة إطارات غير متزامنة ناعمة.'
            (Ctrl 'P3Tag').Text               = 'تحكم يدوي كامل'
            (Ctrl 'P3Title').Text             = 'مخصّص · إعداداتك الخاصة'
            (Ctrl 'P3Desc').Text              = 'اضغط لفتح الإعدادات وتخصيص الدقة ومحرك رفع الدقة وتتبع الأشعة وتوليد الإطارات كما تشاء.'
            (Ctrl 'ChkArabicMod').Content     = 'تعريب اللعبة المدمج'
            (Ctrl 'ChkOverlay').Content       = 'عداد الإطارات'
            (Ctrl 'ChkSkipIntro').Content     = 'تخطي المقدمة'
            (Ctrl 'BtnKeys').Content          = 'اختصارات اللعب'
            (Ctrl 'ModSecTitle').Text         = 'مكتبة المودات والإضافات'
            (Ctrl 'ChkEnableMods').Content    = 'تفعيل المودات عند التشغيل'
            (Ctrl 'TxtModGuide').Text         = 'دليل سريع: اختر أي مود للتثبيت المباشر، وأثناء اللعب اضغط الزر الثاني عشر العلوي لفتح قائمة المودات وتفعيل أو تشغيل أي مود فوراً.'
            (Ctrl 'BtnAddLocalMod').Content   = '+ إضافة مود من جهازك'
            (Ctrl 'BtnOpenModsDir').Content   = 'فتح مجلد المودات'
            (Ctrl 'LblCatalogMods').Text      = "المودات المتوفرة ($catCnt)"
            (Ctrl 'LblInstalledMods').Text    = 'المودات المثبّتة لديك'
            (Ctrl 'BtnModInstall').Content    = '⬇ تثبيت المود المحدد'
            (Ctrl 'BtnModOpenUrl').Content    = 'صفحة المطور'
            (Ctrl 'BtnModSyncPw').Content     = 'تحديث القائمة'
            (Ctrl 'BtnModToggle').Content     = 'تفعيل / تعطيل'
            (Ctrl 'BtnModRemove').Content     = 'حذف'
            (Ctrl 'BtnModRefresh').Content    = 'تحديث'
            (Ctrl 'LblStatCache').Text        = 'حجم ذاكرة التخزين المؤقت'
            (Ctrl 'LblStatSaves').Text        = 'الحفظ / السجلات / الاختبارات'
            (Ctrl 'LblStatArabic').Text       = 'حزمة التعريب المدمجة'
            (Ctrl 'LblStatMods').Text         = 'المودات المفعّلة'
            (Ctrl 'Sec1Title').Text           = '1 · إعدادات العرض والرسوميات'
            (Ctrl 'BtnResetOptimal').Content  = 'إعادة للإعدادات المثالية'
            (Ctrl 'LblRes').Text              = 'دقة العرض'
            (Ctrl 'LblUp').Text               = 'محرك رفع الدقة'
            (Ctrl 'LblUpQ').Text              = 'جودة رفع الدقة'
            (Ctrl 'LblRt').Text               = 'ملف تتبع الأشعة'
            (Ctrl 'LblFps').Text              = 'حد الإطارات'
            (Ctrl 'LblFg').Text               = 'توليد الإطارات'
            (Ctrl 'LblLat').Text              = 'تقليل التأخير'
            (Ctrl 'LblTex').Text              = 'دقة الخامات'
            (Ctrl 'LblSharp').Text            = 'حدة الصورة'
            (Ctrl 'LblBlur').Text             = 'ضبابية الحركة'
            (Ctrl 'LblDlss5').Text            = 'التصيير العصبي (الجيل الخامس)'
            (Ctrl 'LblDlssgSm86').Text        = 'مضاعفة إطارات الجيل 20 و30'
            (Ctrl 'LblOptiScaler').Text       = 'جسر ترقية وتوليد الإطارات'
            (Ctrl 'LblWin').Text              = 'نمط النافذة'
            (Ctrl 'Sec2Title').Text           = '2 · التحكم واللغة والاختصارات والصيانة'
            (Ctrl 'LblCon').Text              = 'ملف الكونسول'
            (Ctrl 'LblCtrl').Text             = 'طريقة التحكم'
            (Ctrl 'LblPrm').Text              = 'أيقونات الأزرار'
            (Ctrl 'LblLoc').Text              = 'لغة اللعبة الأصلية'
            (Ctrl 'BtnShortcutLauncher').Content = '+ اختصار سطح المكتب'
            (Ctrl 'BtnShortcutDirect').Content   = '+ اختصار دخول مباشر'
            (Ctrl 'BtnOpenSaves').Content     = 'مجلد الحفظ'
            (Ctrl 'BtnLatestLog').Content     = 'آخر سجل تشغيل'
            (Ctrl 'BtnLatestBench').Content   = 'تقرير الأداء'
            (Ctrl 'BtnEditBindings').Content  = 'أزرار التحكم'
            (Ctrl 'BtnAddDlss').Content       = 'إضافة مكتبة إنفيديا'
            (Ctrl 'BtnCleanLogs').Content     = 'تنظيف السجلات'
            (Ctrl 'BtnResetCache').Content    = 'مسح التخزين المؤقت'
            (Ctrl 'LblExtra').Text            = 'خيارات متقدمة (اختياري):'
            (Ctrl 'ChkAutoHygiene').Content   = 'تنظيف السجلات القديمة تلقائياً عند كل تشغيل'
        } else {
            $win.Title                        = 'ViceCore · GTA VI PC Runtime'
            (Ctrl 'TxtBrand').Text            = 'VICECORE'
            (Ctrl 'BtnTabHome').Content       = 'Home'
            (Ctrl 'BtnTabMods').Content       = "Mods ($catCnt)"
            (Ctrl 'BtnTabSettings').Content   = 'Settings'
            (Ctrl 'BtnTopShortcut').Content   = '+ Desktop Shortcut'
            (Ctrl 'TxtHeroTitle').Text        = $sc.TitleEn
            (Ctrl 'LblGameFolder').Text       = 'Game Folder:'
            (Ctrl 'BtnBrowse').Content        = 'Select Folder...'
            (Ctrl 'P1Tag').Text               = 'PROPOSED #1 · REAL FPS'
            (Ctrl 'P1Title').Text             = 'Pure FPS · Smart RT + VRS'
            (Ctrl 'P1Spec').Text              = '1440p Balanced · Smart RT + VRS · Real FPS'
            (Ctrl 'P1Desc').Text              = 'Our top real-FPS pick: keeps RT lighting & reflections while enabling Hardware VRS and optimized shaders.'
            (Ctrl 'P2Tag').Text               = 'PROPOSED #2 · ULTRA SMOOTH 2X'
            (Ctrl 'P2Title').Text             = 'Full RT Quality · 2x Smooth'
            (Ctrl 'P2Spec').Text              = '1440p Quality · Full RT + VRS · 2x Frame Gen'
            (Ctrl 'P2Desc').Text              = 'Our top visual pick: 100% Full RT lighting & shadows with Quality upscaling and async 2x Frame Generation.'
            (Ctrl 'P3Tag').Text               = 'FULL MANUAL CONTROL'
            (Ctrl 'P3Title').Text             = 'Custom · Your Settings'
            (Ctrl 'P3Desc').Text              = 'Click to open Settings and customize resolution, upscaler, RT/VRS profile, frame generation, and extra flags.'
            (Ctrl 'ChkArabicMod').Content     = 'Arabic Localization'
            (Ctrl 'ChkOverlay').Content       = 'FPS Counter'
            (Ctrl 'ChkSkipIntro').Content     = 'Skip Intro'
            (Ctrl 'BtnKeys').Content          = 'Hotkeys'
            (Ctrl 'ModSecTitle').Text         = 'Mods Manager & Curated Catalog'
            (Ctrl 'ChkEnableMods').Content    = 'Enable Mods on Launch'
            (Ctrl 'TxtModGuide').Text         = 'Quick Guide: Install any mod below with 1 click — press F12 inside the game anytime to open the In-Game Mods Manager to toggle and run mods live.'
            (Ctrl 'BtnAddLocalMod').Content   = '+ Add Local Mod'
            (Ctrl 'BtnOpenModsDir').Content   = 'Open Mods Folder'
            (Ctrl 'LblCatalogMods').Text      = "Available Mods ($catCnt)"
            (Ctrl 'LblInstalledMods').Text    = 'Installed Mods'
            (Ctrl 'BtnModInstall').Content    = '⬇ Install Selected Mod'
            (Ctrl 'BtnModOpenUrl').Content    = 'Author Page'
            (Ctrl 'BtnModSyncPw').Content     = 'Sync Catalog'
            (Ctrl 'BtnModToggle').Content     = 'Enable / Disable'
            (Ctrl 'BtnModRemove').Content     = 'Remove'
            (Ctrl 'BtnModRefresh').Content    = 'Refresh'
            (Ctrl 'LblStatCache').Text        = 'Shader Cache Size'
            (Ctrl 'LblStatSaves').Text        = 'Saves / Logs / Benchmarks'
            (Ctrl 'LblStatArabic').Text       = 'Built-in Arabic Pack'
            (Ctrl 'LblStatMods').Text         = 'Active Mods'
            (Ctrl 'Sec1Title').Text           = '1 · Display & Graphics'
            (Ctrl 'BtnResetOptimal').Content  = 'Reset Optimal Defaults'
            (Ctrl 'LblRes').Text              = 'Resolution'
            (Ctrl 'LblUp').Text               = 'Upscaler'
            (Ctrl 'LblUpQ').Text              = 'Upscale Quality'
            (Ctrl 'LblRt').Text               = 'RT & VRS Profile'
            (Ctrl 'LblFps').Text              = 'Frame Rate Limit'
            (Ctrl 'LblFg').Text               = 'Frame Generation'
            (Ctrl 'LblLat').Text              = 'Low Latency'
            (Ctrl 'LblTex').Text              = 'Texture Detail'
            (Ctrl 'LblSharp').Text            = 'Sharpening'
            (Ctrl 'LblBlur').Text             = 'Motion Blur'
            (Ctrl 'LblDlss5').Text            = 'DLSS 5 Neural Rendering'
            (Ctrl 'LblDlssgSm86').Text        = 'dlssg_for_sm86 (RTX 20/30)'
            (Ctrl 'LblOptiScaler').Text       = 'OptiScaler Bridge'
            (Ctrl 'LblWin').Text              = 'Window Mode'
            (Ctrl 'Sec2Title').Text           = '2 · Controls, Language, Shortcuts & Maintenance'
            (Ctrl 'LblCon').Text              = 'Console Profile'
            (Ctrl 'LblCtrl').Text             = 'Controls'
            (Ctrl 'LblPrm').Text              = 'Button Prompts'
            (Ctrl 'LblLoc').Text              = 'Original Game Locale'
            (Ctrl 'BtnShortcutLauncher').Content = '+ Desktop Shortcut'
            (Ctrl 'BtnShortcutDirect').Content   = '+ Direct-Play Shortcut'
            (Ctrl 'BtnOpenSaves').Content     = 'Saves Folder'
            (Ctrl 'BtnLatestLog').Content     = 'Latest Log'
            (Ctrl 'BtnLatestBench').Content   = 'Benchmark Report'
            (Ctrl 'BtnEditBindings').Content  = 'Key Bindings'
            (Ctrl 'BtnAddDlss').Content       = 'Add NVIDIA DLSS'
            (Ctrl 'BtnCleanLogs').Content     = 'Clean Logs'
            (Ctrl 'BtnResetCache').Content    = 'Clear Cache'
            (Ctrl 'LblExtra').Text            = 'Extra Flags (Optional):'
            (Ctrl 'ChkAutoHygiene').Content   = 'Auto-clean old logs on every launch'
        }

        $playBtn = Ctrl 'BtnPlay'
        $playBtn.ApplyTemplate() | Out-Null
        $playTxt = $playBtn.Template.FindName('TxtPlayBtn', $playBtn)
        if ($playTxt) { $playTxt.Text = if ($isAr) { '▶   تشغيل اللعبة' } else { '▶   PLAY GAME' } }

        Rebuild-ScenePills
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
        $pill.Background = if ($cm.compat -in 'direct_dll','builtin') { $bc.ConvertFromString('#44F05689') } else { $bc.ConvertFromString('#24FFFFFF') }
        $pill.BorderBrush = if ($cm.compat -in 'direct_dll','builtin') { $bc.ConvertFromString('#99FFAE68') } else { $bc.ConvertFromString('#40FFFFFF') }
        $pill.BorderThickness = [System.Windows.Thickness]::new(1)
        $pill.CornerRadius = [System.Windows.CornerRadius]::new(6)
        $pill.Padding = [System.Windows.Thickness]::new(7, 1.5, 7, 1.5)
        $pill.Margin = [System.Windows.Thickness]::new(6, 0, 0, 0)
        [System.Windows.Controls.DockPanel]::SetDock($pill, [System.Windows.Controls.Dock]::Right)
        $pt = New-Object System.Windows.Controls.TextBlock
        $pt.Text = $badgeTxt; $pt.FontSize = 9.6; $pt.FontWeight = 'Bold'
        $pt.Foreground = if ($cm.compat -eq 'direct_dll') { $bc.ConvertFromString('#FFE0C6') } else { $brMuted }
        $pill.Child = $pt
        [void]$top.Children.Add($pill)

        $dispName = if ($isAr -and $cm.name_ar) { [string]$cm.name_ar } elseif ($cm.name_en) { [string]$cm.name_en } else { [string]$cm.name }
        $typeTxt  = if ($isAr -and $cm.type_ar) { [string]$cm.type_ar } elseif ($cm.type_en) { [string]$cm.type_en } else { '' }
        $tTitle = New-Object System.Windows.Controls.TextBlock
        $tTitle.Text = if ($typeTxt) { "$dispName  ·  $typeTxt" } else { $dispName }
        $tTitle.FontSize = 11.6; $tTitle.FontWeight = 'Bold'; $tTitle.Foreground = $brWhite; $tTitle.TextTrimming = 'CharacterEllipsis'
        [void]$top.Children.Add($tTitle)
        [void]$sp.Children.Add($top)

        $shortDesc = if ($isAr -and $cm.desc_ar) { [string]$cm.desc_ar } else { [string]$cm.desc_en }
        $tDesc = New-Object System.Windows.Controls.TextBlock
        $tDesc.Text = $shortDesc; $tDesc.FontSize = 10.4; $tDesc.Foreground = $brSub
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
            $tb1 = New-Object System.Windows.Controls.TextBlock
            $tb1.Text = "● $stTxt   "; $tb1.FontSize = 10.6; $tb1.FontWeight = 'Bold'
            $tb1.Foreground = if ($im.Enabled) { $brGold } else { $brMuted }
            $unit = if ($isAr) { 'كيلوبايت' } else { 'KB' }
            $tb2 = New-Object System.Windows.Controls.TextBlock
            $tb2.Text = "$($im.Name)  ($($im.SizeKB) $unit)"; $tb2.FontSize = 10.8; $tb2.Foreground = $brWhite
            [void]$sp.Children.Add($tb1); [void]$sp.Children.Add($tb2)
            [void]$lstI.Items.Add($sp)
        }
        if ($script:InstalledItems.Count -eq 0) {
            $emp = New-Object System.Windows.Controls.TextBlock
            $emp.Text = if ($isAr) { 'لا توجد مودات مثبّتة بعد — اختر أي مود من القائمة المجاورة واضغط «تثبيت المود المحدد».' } else { 'No mods installed yet — pick any mod on the left and click Install.' }
            $emp.FontSize = 10.8; $emp.Foreground = $brMuted; $emp.TextWrapping = 'Wrap'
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
            $filtered.Add($cm)
            [void]$lstC.Items.Add((Build-CatalogRowVisual $cm $isAr))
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
        (Ctrl 'TxtModDetMeta').Text  = if ($isAr) { if ($m.compat -eq 'builtin') { 'مدمج مباشرة في المحرك' } else { 'ترخيص مفتوح المصدر' } } else { if ($m.repo) { "$($m.repo) · $($m.license)" } else { "$($m.license)" } }
        (Ctrl 'TxtModDetWhat').Text  = if ($isAr) { "ماذا يفعل: $desc" } else { "What it does: $desc" }
        (Ctrl 'TxtModDetHow').Text   = if ($how) { if ($isAr) { "طريقة الاستخدام: $how" } else { "How to use: $how" } } else { '' }
    }

    function Refresh-HardwareHeader {
        $isAr = ($s.UiLanguage -eq 'العربية')
        (Ctrl 'TxtPcScore').Text = if ($isAr) { "جاهزية الجهاز: $($hw.Score)% · $($hw.TierAr)" } else { "PC Ready: $($hw.Score)% · $($hw.TierEn)" }
        if ($isAr) {
            (Ctrl 'TxtSysMyPc').FlowDirection = [System.Windows.FlowDirection]::RightToLeft
            (Ctrl 'TxtSysMyPc').Text = "مواصفات الجهاز: ذاكرة البطاقة الرسومية $($hw.VramGB) جيجابايت · الذاكرة العشوائية $($hw.RamGB) جيجابايت · المعالج $($hw.Threads) خيط معالجة"
            (Ctrl 'StatArabic').Text = if ($hw.ArabicReady) { "569 ألف نص · $($hw.ArabicFonts) خطوط" } else { 'غير مثبت' }
        } else {
            (Ctrl 'TxtSysMyPc').FlowDirection = [System.Windows.FlowDirection]::LeftToRight
            (Ctrl 'TxtSysMyPc').Text = "$($hw.Gpu) ($($hw.VramGB) GB VRAM) | $($hw.Cpu) ($($hw.Threads)T) | $($hw.RamGB) GB RAM | $($hw.Os)"
            (Ctrl 'StatArabic').Text = if ($hw.ArabicReady) { "569K Strings · $($hw.ArabicFonts) Fonts" } else { 'Not Installed' }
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
            foreach ($k in $LocalizedChoiceSpecs.Keys) { (Ctrl "Cb$k").SelectedIndex = Find-SpecIndex $LocalizedChoiceSpecs[$k] ([string]$s[$k]) }
            (Ctrl 'ChkArabicMod').IsChecked   = ($s.ArabicMod -eq 'On')
            (Ctrl 'ChkEnableMods').IsChecked  = ($s.EnableMods -eq 'On')
            (Ctrl 'ChkOverlay').IsChecked     = ($s.Overlay -eq 'On')
            (Ctrl 'ChkSkipIntro').IsChecked   = ($s.SkipIntro -eq 'On')
            (Ctrl 'ChkAutoHygiene').IsChecked = ($s.AutoHygiene -eq 'On')
            (Ctrl 'TxtGameDir').Text          = $s.GameDir
            (Ctrl 'TxtExtra').Text            = $s.Extra
            (Ctrl 'BtnAutoToggle').Content    = if ($script:AutoCycleOn) { '❚❚' } else { '▶' }
        } finally { $script:Suppress = $false }
    }

    function Read-Form {
        if ($null -ne (Ctrl 'CbUiLanguage').SelectedItem) { $s.UiLanguage = [string](Ctrl 'CbUiLanguage').SelectedItem }
        foreach ($k in $LocalizedChoiceSpecs.Keys) {
            $idx = (Ctrl "Cb$k").SelectedIndex; $specs = $LocalizedChoiceSpecs[$k]
            if ($idx -ge 0 -and $idx -lt $specs.Count) { $s[$k] = [string]$specs[$idx].Key }
        }
        $s.ArabicMod   = if ((Ctrl 'ChkArabicMod').IsChecked) { 'On' } else { 'Off' }
        $s.EnableMods  = if ((Ctrl 'ChkEnableMods').IsChecked) { 'On' } else { 'Off' }
        $s.Overlay     = if ((Ctrl 'ChkOverlay').IsChecked) { 'On' } else { 'Off' }
        $s.SkipIntro   = if ((Ctrl 'ChkSkipIntro').IsChecked) { 'On' } else { 'Off' }
        $s.AutoHygiene = if ((Ctrl 'ChkAutoHygiene').IsChecked) { 'On' } else { 'Off' }
        $s.GameDir     = (Ctrl 'TxtGameDir').Text.Trim()
        $s.Extra       = (Ctrl 'TxtExtra').Text.Trim()
    }

    function Apply-Preset([string]$id) {
        if ($id -eq 'custom') {
            $s.ActivePreset = 'custom'
            Switch-Tab 'Settings'
            return
        }
        $s.Resolution    = if ($hw.VramGB -gt 0 -and $hw.VramGB -le 8) { '1080p' } else { '1440p' }
        $s.TextureDetail = if ($hw.VramGB -eq 0 -or $hw.VramGB -ge 12) { 'Full' } else { 'Medium' }
        $s.Upscaler      = 'Auto (Best for GPU)'; $s.FrameRate = 'Uncapped'; $s.MotionBlur = 'Off'; $s.AntiLag = 'Auto'; $s.Dlss5 = 'Off'; $s.DlssgSm86 = 'Off'; $s.OptiScaler = 'Off'
        if ($id -eq '1') {
            $s.UpscaleQuality = 'Balanced (58%)'
            $s.RenderProfile  = 'Smart RT + VRS'
            $s.Sharpening     = '0.5'
            $s.FrameGen       = 'Off'
        } else {
            $s.UpscaleQuality = 'Quality (67%)'
            $s.RenderProfile  = 'Full RT + VRS'
            $s.Sharpening     = '0.4'
            $s.FrameGen       = if ($hw.Vendor -eq 'NVIDIA' -and $hw.DlssFgReady -and $hw.Gen -in 'Blackwell','Ada') { 'DLSS FG 2x' } else { 'FSR 2x Smooth (Async)' }
        }
        $s.ActivePreset = $id
        Load-Form; Refresh-UI
        if (-not $SmokeTest -and -not $CaptureOut) { Save-Settings $s }
    }

    function Refresh-UI {
        if ($script:Suppress) { return }
        Read-Form
        $isAr = ($s.UiLanguage -eq 'العربية')
        $l = Get-Launch $hw $s
        Apply-UiStrings

        (Ctrl 'CbArabicFont').IsEnabled = ($s.ArabicMod -eq 'On')
        (Ctrl 'TxtHeroSub').Text = if ($isAr) { $l.SummaryAr } else { $l.SummaryEn }

        $presetId = Get-DetectedPreset $s
        $s.ActivePreset = $presetId
        (Ctrl 'P3Spec').Text = if ($presetId -eq 'custom') {
            if ($isAr) { $l.SummaryAr } else { $l.SummaryEn }
        } else {
            if ($isAr) { 'افتح الإعدادات · خصّص كل خيار بحرية' } else { 'Open Settings · Tune Every Option' }
        }
        $actLbl = if ($isAr) { '● مفعّل' } else { '● ACTIVE' }
        foreach ($pair in @(@('1','CardPreset1','P1Check'),@('2','CardPreset2','P2Check'),@('custom','CardPreset3','P3Check'))) {
            $c = Ctrl $pair[1]; $k = Ctrl $pair[2]; $on = ($presetId -eq $pair[0])
            $c.BorderBrush     = if ($on) { $brSunsetBd } else { $brGlassRim }
            $c.BorderThickness = if ($on) { [System.Windows.Thickness]::new(1.8) } else { [System.Windows.Thickness]::new(1) }
            $c.Background      = if ($on) { $brCardActive } else { $brCardIdle }
            $k.Text            = if ($on) { $actLbl } else { '' }
        }

        $warm  = Test-CachePresent
        $ready = (Test-Path -LiteralPath $Exe) -and $s.GameDir -and (Set-Title $s.GameDir) -and (Test-Path -LiteralPath (Join-Path $s.GameDir $script:GameExeName))
        if ($ready) {
            (Ctrl 'DotReady').Fill = $brGold
            if ($isAr) {
                $cTxt = if ($warm) { 'التخزين المؤقت السريع جاهز' } else { 'أول تشغيل يبني التخزين المؤقت تلقائياً' }
                (Ctrl 'TxtReady').Text = "جاهز للتشغيل · ملفات اللعبة متوفرة · $cTxt"
            } else {
                $cTxt = if ($warm) { 'Warm shader cache ready' } else { 'First launch builds shader cache' }
                (Ctrl 'TxtReady').Text = "Ready to Play · $($hw.ShortGpu) ($($hw.VramGB) GB) · $cTxt"
            }
        } else {
            (Ctrl 'DotReady').Fill = $brRose
            (Ctrl 'TxtReady').Text = if ($isAr) { 'اضغط «اختر المجلد...» بالأعلى لتحديد مجلد اللعبة' } else { 'Click "Select Folder..." above to pick your GTA VI folder' }
        }
        if ($script:ModsLoaded) { Refresh-ModsUI }
    }

    # === WIRE EVENTS ===
    (Ctrl 'DragBar').Add_MouseLeftButtonDown({
        param($sender, $ev)
        if ($ev.OriginalSource -is [System.Windows.Controls.Primitives.ButtonBase]) { return }
        try { $win.DragMove() } catch {}
    })
    (Ctrl 'BtnMin').Add_Click({ $win.WindowState = 'Minimized' })
    (Ctrl 'BtnClose').Add_Click({ $win.Close() })
    (Ctrl 'BtnTabHome').Add_Click({ Switch-Tab 'Home' })
    (Ctrl 'BtnTabMods').Add_Click({ Switch-Tab 'Mods' })
    (Ctrl 'BtnTabSettings').Add_Click({ Switch-Tab 'Settings' })
    (Ctrl 'CardPreset1').Add_MouseLeftButtonUp({ Apply-Preset '1' })
    (Ctrl 'CardPreset2').Add_MouseLeftButtonUp({ Apply-Preset '2' })
    (Ctrl 'CardPreset3').Add_MouseLeftButtonUp({ Apply-Preset 'custom' })
    (Ctrl 'BtnResetOptimal').Add_Click({ Apply-Preset '1' })

    (Ctrl 'CbUiLanguage').Add_SelectionChanged({
        if ($script:Suppress) { return }
        Read-Form; Populate-LocalizedCombos; Refresh-UI
        if ($script:ActiveTab -eq 'Settings') { Refresh-Storage $false }
    })
    foreach ($k in $LocalizedChoiceSpecs.Keys) { (Ctrl "Cb$k").Add_SelectionChanged({ Refresh-UI }) }
    foreach ($chk in @('ChkArabicMod','ChkEnableMods','ChkOverlay','ChkSkipIntro','ChkAutoHygiene')) {
        (Ctrl $chk).Add_Checked({ Refresh-UI }); (Ctrl $chk).Add_Unchecked({ Refresh-UI })
    }
    (Ctrl 'TxtGameDir').Add_TextChanged({ Refresh-UI })
    (Ctrl 'TxtExtra').Add_TextChanged({ Refresh-UI })

    $makeShortcutHandler = {
        param([bool]$direct)
        $isAr = ($s.UiLanguage -eq 'العربية')
        $r = New-GtaDesktopShortcut -DirectLaunch:$direct -isAr:$isAr
        if ($r.Ok) {
            $msg = if ($isAr) { 'تم إنشاء اختصار اللعبة بأيقونتها الرسمية على سطح المكتب بنجاح.' } else { "Created '$($r.Name)' with the official GTA VI icon on your Desktop." }
            (Ctrl 'TxtSysStatus').Text = $msg
            Show-Msg $msg 'OK' 'Information' $isAr | Out-Null
        } else { Show-Msg $r.Msg 'OK' 'Error' $isAr | Out-Null }
    }
    (Ctrl 'BtnTopShortcut').Add_Click({ & $makeShortcutHandler $false })
    (Ctrl 'BtnShortcutLauncher').Add_Click({ & $makeShortcutHandler $false })
    (Ctrl 'BtnShortcutDirect').Add_Click({ & $makeShortcutHandler $true })

    (Ctrl 'CbModCat').Add_SelectionChanged({ if (-not $script:Suppress -and $script:ModsLoaded) { Refresh-ModsUI } })
    (Ctrl 'TxtModSearch').Add_TextChanged({ if ($script:ModsLoaded) { Refresh-ModsUI } })
    (Ctrl 'LstCatalogMods').Add_SelectionChanged({ Update-SelectedModDetail })
    (Ctrl 'BtnModRefresh').Add_Click({ Refresh-ModsUI; (Ctrl 'TxtModStatus').Text = $(if ($s.UiLanguage -eq 'العربية') { 'تم تحديث قائمة المودات.' } else { 'Refreshed mods list.' }) })
    (Ctrl 'BtnOpenModsDir').Add_Click({ Ensure-ModsDirs; Start-Process $ModsDir })
    (Ctrl 'BtnAddLocalMod').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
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
    })
    (Ctrl 'BtnModToggle').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        $idx = (Ctrl 'LstInstalledMods').SelectedIndex
        if ($idx -lt 0 -or $idx -ge $script:InstalledItems.Count) { return }
        $im = $script:InstalledItems[$idx]
        if ($im.Kind -ne 'plugin') { (Ctrl 'TxtModStatus').Text = if ($isAr) { 'هذه أداة مستقلة تعمل من داخل مجلد الأدوات.' } else { 'Standalone tool located inside mods\tools\.' }; return }
        Ensure-ModsDirs
        Move-Item -LiteralPath $im.Path -Destination (Join-Path $(if ($im.Enabled) { $ModsDisDir } else { $ModsDir }) $im.Name) -Force
        Refresh-ModsUI
        (Ctrl 'TxtModStatus').Text = if ($im.Enabled) { if ($isAr) { 'تم تعطيل المود.' } else { "Disabled $($im.Name)." } } else { if ($isAr) { 'تم تفعيل المود.' } else { "Enabled $($im.Name)." } }
    })
    (Ctrl 'BtnModRemove').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        $idx = (Ctrl 'LstInstalledMods').SelectedIndex
        if ($idx -lt 0 -or $idx -ge $script:InstalledItems.Count) { return }
        $im = $script:InstalledItems[$idx]
        if ((Show-Msg $(if ($isAr) { 'هل تريد حذف هذا المود نهائياً؟' } else { "Remove mod '$($im.Name)'?" }) 'YesNo' 'Question' $isAr) -ne 'Yes') { return }
        Remove-Item -LiteralPath $im.Path -Recurse -Force -ErrorAction SilentlyContinue
        Refresh-ModsUI
        (Ctrl 'TxtModStatus').Text = if ($isAr) { 'تم حذف المود.' } else { "Removed $($im.Name)." }
    })
    (Ctrl 'BtnModInstall').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        $idx = (Ctrl 'LstCatalogMods').SelectedIndex
        if ($idx -lt 0 -or $idx -ge $script:FilteredCatalog.Count) { return }
        $m = $script:FilteredCatalog[$idx]
        if ($m.compat -eq 'builtin' -and $m.id -eq 'dlss5-neural-rendering') {
            $s.Dlss5 = if ($s.Dlss5 -eq 'Off') { 'On (75%)' } else { 'Off' }
            Load-Form; Refresh-UI
            if (-not $SmokeTest -and -not $CaptureOut) { Save-Settings $s }
            (Ctrl 'TxtModStatus').Text = if ($s.Dlss5 -ne 'Off') {
                if ($isAr) { 'تم تفعيل التصيير العصبي (الجيل الخامس) في الإعدادات بنجاح.' } else { 'Enabled DLSS 5 Neural Rendering (75%) in Settings.' }
            } else {
                if ($isAr) { 'تم إيقاف التصيير العصبي (الجيل الخامس) في الإعدادات.' } else { 'Disabled DLSS 5 Neural Rendering in Settings.' }
            }
            return
        }
        (Ctrl 'TxtModStatus').Text = if ($isAr) { 'جارٍ تنزيل وتثبيت المود...' } else { "Downloading and installing $($m.name)..." }
        [System.Windows.Threading.Dispatcher]::CurrentDispatcher.Invoke([Action]{}, [System.Windows.Threading.DispatcherPriority]::Render)
        $res = Download-AndInstallCatalogMod $m $isAr
        if ($res.Ok) { Refresh-ModsUI; (Ctrl 'TxtModStatus').Text = $res.Msg }
        elseif ($res.OpenPage -and $m.release_url) { (Ctrl 'TxtModStatus').Text = $res.Msg; Start-Process $m.release_url }
        else { (Ctrl 'TxtModStatus').Text = $res.Msg }
    })
    (Ctrl 'BtnModOpenUrl').Add_Click({
        $idx = (Ctrl 'LstCatalogMods').SelectedIndex
        if ($idx -lt 0 -or $idx -ge $script:FilteredCatalog.Count) { return }
        $m = $script:FilteredCatalog[$idx]; if ($m.release_url) { Start-Process $m.release_url }
    })
    (Ctrl 'BtnModSyncPw').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        (Ctrl 'TxtModStatus').Text = if ($isAr) { 'جارٍ تحديث قائمة المودات...' } else { 'Syncing live mods catalog...' }
        [System.Windows.Threading.Dispatcher]::CurrentDispatcher.Invoke([Action]{}, [System.Windows.Threading.DispatcherPriority]::Render)
        $res = Sync-PortWatchModsCatalog $script:CatalogMods
        if ($res.Ok) {
            $script:CatalogMods = @($res.Mods); Apply-UiStrings; Refresh-ModsUI
            (Ctrl 'TxtModStatus').Text = if ($isAr) { "تم التحديث بنجاح ($($script:CatalogMods.Count) مود متاح)." } else { "Synced ($($script:CatalogMods.Count) mods, +$($res.Added) new)." }
        } else { (Ctrl 'TxtModStatus').Text = if ($isAr) { 'تعذّر الاتصال لتحديث القائمة.' } else { "Sync failed: $($res.Err)" } }
    })

    (Ctrl 'BtnPlay').Add_Click({ Read-Form; Save-Settings $s; Start-Game $s $hw })
    (Ctrl 'BtnBrowse').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        Add-Type -AssemblyName System.Windows.Forms
        $d = New-Object Windows.Forms.FolderBrowserDialog
        $d.Description = if ($isAr) { 'اختر مجلد ملفات اللعبة' } else { 'Select your GTA VI Xbox Series folder (containing MicrosoftGame.Config)' }
        if ($d.ShowDialog() -eq 'OK') { (Ctrl 'TxtGameDir').Text = $d.SelectedPath; Save-Settings $s }
    })
    (Ctrl 'BtnOpenSaves').Add_Click({ $sp = if ($script:TitleId) { Join-Path $DataDir "$($script:TitleId)\saves" } else { $DataDir }; New-Item -ItemType Directory -Force $sp | Out-Null; Start-Process $sp })
    (Ctrl 'BtnLatestLog').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        $latest = Get-ChildItem -LiteralPath $LogsDir -Filter 'run-*.log' -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if ($latest) { Start-Process notepad.exe $latest.FullName } else { Show-Msg $(if ($isAr) { 'لا توجد سجلات تشغيل بعد.' } else { 'No run logs yet.' }) 'OK' 'Information' $isAr | Out-Null }
    })
    (Ctrl 'BtnLatestBench').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        $latest = Get-ChildItem -LiteralPath $LogsDir -Filter 'benchmark-*.txt' -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if ($latest) { Start-Process notepad.exe $latest.FullName } else { Show-Msg $(if ($isAr) { 'لا توجد تقارير أداء بعد. يمكنك تشغيل اختبار 30 ثانية أثناء اللعب.' } else { 'No benchmarks yet. Press F6 in-game to run a 30s benchmark.' }) 'OK' 'Information' $isAr | Out-Null }
    })
    (Ctrl 'BtnEditBindings').Add_Click({ $bp = Join-Path $Bin 'bindings.ini'; if (Test-Path -LiteralPath $bp) { Start-Process notepad.exe $bp } })
    (Ctrl 'BtnAddDlss').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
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
    })
    (Ctrl 'BtnCleanLogs').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        $h = Invoke-AutoHygiene 6 2; Refresh-Storage $false
        (Ctrl 'TxtSysStatus').Text = if ($isAr) { "تم تنظيف $($h.Removed) ملف قديم وتوفير $($h.FreedMB) ميجابايت." } else { "Cleaned $($h.Removed) old file(s), freed $($h.FreedMB) MB." }
    })
    (Ctrl 'BtnResetCache').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        if (Get-Process vicecore -ErrorAction SilentlyContinue) { Show-Msg $(if ($isAr) { 'أغلق اللعبة أولاً.' } else { 'Close the game first.' }) 'OK' 'Warning' $isAr | Out-Null; return }
        if (Test-Path -LiteralPath $CacheDir) {
            Remove-Item -LiteralPath $CacheDir -Recurse -Force; $script:CachedCacheMB = 0.0; Refresh-Storage $false; Refresh-UI
            (Ctrl 'TxtSysStatus').Text = if ($isAr) { 'تم مسح التخزين المؤقت (ملفات الحفظ لم تُمس).' } else { 'Shader cache cleared (saves untouched).' }
        }
    })
    (Ctrl 'BtnKeys').Add_Click({
        $isAr = ($s.UiLanguage -eq 'العربية')
        $txt = if ($isAr) {
@"
مركز التحكم الموحّد داخل اللعبة (زر واحد لجميع القوائم):
  الزر العاشر العلوي  : فتح مركز التحكم الموحّد (العرض · الرسوميات · المودات · الأدوات)
  الزر الثاني عشر     : فتح تبويب المودات مباشرة (تفعيل وتشغيل فوري)

اختصارات سريعة اختيارية (متوفرة أيضاً داخل تبويب «الأدوات»):
  الزر الثالث العلوي  : عداد الأداء والإطارات
  الزر السادس العلوي  : اختبار الأداء السريع (30 ثانية)
  الزر السابع العلوي  : منظور الشخص الأول
  الزر الثامن العلوي  : توسيط كاميرا السيارة
  الزر التاسع العلوي  : إعادة ضبط الإضاءة والظلال
  الزر الحادي عشر     : قفل وفك قفل مؤشر الماوس
"@
        } else {
@"
UNIFIED IN-GAME HUB (ONE BUTTON FOR EVERYTHING):
  F10      : Open Unified Hub (Display · Graphics · Mods · Tools)
  F12      : Jump Straight to Live Mods Tab (Enable & Run Mods)

Optional Direct Shortcuts (all also inside the F10 -> Tools tab):
  F3       : Toggle FPS & Performance HUD
  F6       : Start / Stop 30s FPS Benchmark
  F7       : Toggle First-Person Camera
  F8       : Toggle Vehicle Camera Auto-Center
  F9       : Visual Frame & Shadow Reset
  F11      : Toggle Mouse Cursor Lock
  [  /  ]  : Adjust Mouse Sensitivity
"@
        }
        Show-Msg $txt 'OK' 'Information' $isAr | Out-Null
    })

    $win.Add_Closing({
        try { $script:SlideTimer.Stop() } catch {}
        if (-not $SmokeTest -and -not $CaptureOut) { try { Read-Form; Save-Settings $s } catch {} }
    })

    # === FAST INITIALIZATION ===
    Populate-LocalizedCombos
    Load-Form
    Switch-HeroSlide $script:HeroSceneIdx $false
    Switch-Tab 'Home'
    Refresh-UI
    Update-RoundedClips

    if ($CaptureOut) {
        $win.Left = -32000; $win.Top = -32000
        $win.Show()
        function Save-Shot([string]$outPath) {
            $win.UpdateLayout()
            Update-RoundedClips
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
        $progBar.Width = 145
        # 1) Arabic Home (Rooftop Full-Bleed Frosted Glass)
        $s.UiLanguage = 'العربية'; Populate-LocalizedCombos; Load-Form; Switch-HeroSlide 0 $false; Switch-Tab 'Home'; Refresh-UI
        Save-Shot "$base-home-ar.png"
        # 2) Arabic Home Slide 2 (Car — proves full-bleed clean framing & zero black edges!)
        Switch-HeroSlide 1 $false; $progBar.Width = 220
        Save-Shot "$base-slide2-ar.png"
        # 3) Arabic Home Slide 4 (Lucia Character Spotlight!)
        Switch-HeroSlide 3 $false; $progBar.Width = 90
        Save-Shot "$base-slide4-lucia-ar.png"
        # 4) Arabic Mods Tab (Frosted Glass over live GTA VI art — 100% pure Arabic!)
        Switch-HeroSlide 0 $false; Switch-Tab 'Mods'; Refresh-ModsUI
        Save-Shot "$base-mods-ar.png"
        # 5) Arabic Settings Tab (Frosted Glass over live GTA VI art — 100% pure Arabic!)
        Switch-Tab 'Settings'
        Save-Shot "$base-settings-ar.png"
        # 6) English Home & Settings (100% pure English!)
        $s.UiLanguage = 'English'; Populate-LocalizedCombos; Load-Form; Switch-HeroSlide 0 $false; Switch-Tab 'Home'; Refresh-UI
        Save-Shot "$base-home-en.png"
        Switch-Tab 'Settings'
        Save-Shot "$base-settings-en.png"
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
            Switch-Tab 'Home'
            $l = Get-Launch $hw $s
            [Console]::WriteLine("WPF_WINDOW_OK: BootMs=$ms | SettingsTabMs=$setMs | Version=$Version | GPU=$($hw.Gpu) ($($hw.VramGB)GB) | Score=$($hw.Score) | FPS=$($l.Game.frame_rate) | AntiLag=$($l.Game.antilag2) | EnvLocks=$($l.Env.Contains('LARP_UPSCALER_SCALE')) | AutoCycle=$($script:AutoCycleOn) | Mods=$($script:CatalogCount)")
            $win.Close()
        })
        [void]$win.ShowDialog()
        exit 0
    }

    $script:SlideTimer.Start()
    [void]$win.ShowDialog()
} catch {
    Show-Msg "Launcher startup error:`n$($_.Exception.Message)`n$($_.ScriptStackTrace)" 'OK' 'Error' $false | Out-Null
    exit 1
}

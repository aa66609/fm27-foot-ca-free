<#
.SYNOPSIS
    Builds FM27 Foot-Free CA (Rust x64 native hook + BepInEx 6 .NET 6 loader),
    verifies PE headers & privacy hygiene, and packages ready-to-install ZIP releases:
      - dist/FM27FootCaFree-v<Version>-full-1of20-win64.zip   (default: mode full  [1/20])
      - dist/FM27FootCaFree-v<Version>-mild-10of20-win64.zip  (default: mode mild [10/20])
      - dist/FM27FootCaFree-v<Version>-all-in-one-win64.zip   (dual-variant bundle for FMScout / single-download mirrors)
      - dist/SHA256SUMS.txt
#>
[CmdletBinding()]
param(
    [string]$Version = "1.1.0",
    [string]$Fm27Dir = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$Version = $Version.Trim().TrimStart('v', 'V')

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$DistDir = Join-Path $RepoRoot "dist"
$CargoTargetDir = if ([string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) {
    Join-Path $RepoRoot "target"
} elseif ([System.IO.Path]::IsPathRooted($env:CARGO_TARGET_DIR)) {
    [System.IO.Path]::GetFullPath($env:CARGO_TARGET_DIR)
} else {
    [System.IO.Path]::GetFullPath((Join-Path $RepoRoot $env:CARGO_TARGET_DIR))
}
$StageRoot = Join-Path $CargoTargetDir "release-stage"

function Invoke-Checked {
    param(
        [Parameter(Mandatory = $true)][string]$Exe,
        [Parameter(Mandatory = $true)][string[]]$Arguments
    )
    Write-Host ">>> $Exe $($Arguments -join ' ')" -ForegroundColor Cyan
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "Command failed with exit code ${LASTEXITCODE}: $Exe $($Arguments -join ' ')"
    }
}

function Assert-PeBinary {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$Label
    )
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Missing expected binary ($Label): $Path"
    }
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 64 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) {
        throw "Invalid PE (MZ) header ($Label): $Path"
    }
}

function Assert-NoPrivatePathLeak {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$Label
    )
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    $latin1 = [System.Text.Encoding]::GetEncoding(28591)
    $asciiText = $latin1.GetString($bytes)
    $needles = @("C:\Users\", "C:/Users/")
    if (-not [string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
        $needles += $env:USERPROFILE
        $needles += $env:USERPROFILE.Replace('\', '/')
    }
    foreach ($needle in ($needles | Select-Object -Unique)) {
        if ($asciiText.IndexOf($needle, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
            throw "Privacy hygiene FAILED ($Label): found path leak '$needle' in $Path"
        }
    }
}

function Find-RoslynCsc {
    $patterns = @(
        "C:\Program Files\Microsoft Visual Studio\*\*\MSBuild\*\Bin\Roslyn\csc.exe",
        "C:\Program Files (x86)\Microsoft Visual Studio\*\*\MSBuild\*\Bin\Roslyn\csc.exe"
    )
    foreach ($pat in $patterns) {
        $found = @(Get-Item -Path $pat -ErrorAction SilentlyContinue | Sort-Object -Property FullName -Descending)
        if ($found.Count -gt 0) { return $found[0].FullName }
    }
    return $null
}

function Find-Fm27BepInExDir {
    param([string]$ExplicitDir)
    $candidates = New-Object System.Collections.Generic.List[string]
    if (-not [string]::IsNullOrWhiteSpace($ExplicitDir)) { $candidates.Add($ExplicitDir) }
    foreach ($k in @(
        "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 4530370",
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 4530370"
    )) {
        if (Test-Path -LiteralPath $k) {
            $loc = (Get-ItemProperty -LiteralPath $k -ErrorAction SilentlyContinue).InstallLocation
            if ($loc) { $candidates.Add([string]$loc) }
        }
    }
    $candidates.Add("D:\SteamLibrary\steamapps\common\Football Manager 27")
    $candidates.Add("C:\Program Files (x86)\Steam\steamapps\common\Football Manager 27")
    $candidates.Add("C:\XboxGames\Football Manager 27\Content")
    $candidates.Add("D:\XboxGames\Football Manager 27\Content")

    foreach ($dir in ($candidates | Select-Object -Unique)) {
        if (-not (Test-Path -LiteralPath $dir -PathType Container)) { continue }
        $refs = @(
            (Join-Path $dir "dotnet\System.Private.CoreLib.dll"),
            (Join-Path $dir "dotnet\System.Runtime.dll"),
            (Join-Path $dir "dotnet\System.Runtime.InteropServices.dll"),
            (Join-Path $dir "dotnet\netstandard.dll"),
            (Join-Path $dir "BepInEx\core\BepInEx.Core.dll"),
            (Join-Path $dir "BepInEx\core\BepInEx.Unity.IL2CPP.dll"),
            (Join-Path $dir "BepInEx\core\BepInEx.Unity.Common.dll")
        )
        $allExist = $true
        foreach ($r in $refs) {
            if (-not (Test-Path -LiteralPath $r -PathType Leaf)) { $allExist = $false; break }
        }
        if ($allExist) { return $dir }
    }
    return $null
}

# 1. Test & build Rust workspace + native hook DLL (remap paths for privacy hygiene)
Push-Location $RepoRoot
try {
    Invoke-Checked -Exe "cargo" -Arguments @("test", "--workspace")
    $env:RUSTFLAGS = "--remap-path-prefix=$RepoRoot=. --remap-path-prefix=$env:USERPROFILE=/user"
    Invoke-Checked -Exe "cargo" -Arguments @("build", "--release", "-p", "fm27-foot-ca-hook")
} finally {
    Remove-Item Env:RUSTFLAGS -ErrorAction SilentlyContinue
    Pop-Location
}

$HookDll = Join-Path $CargoTargetDir "release\fm27_foot_ca_hook.dll"
Assert-PeBinary -Path $HookDll -Label "fm27_foot_ca_hook.dll"
Assert-NoPrivatePathLeak -Path $HookDll -Label "fm27_foot_ca_hook.dll"

# 2. Build BepInEx 6 .NET 6 C# loader (try Roslyn csc.exe against read-only FM27 BepInEx/dotnet refs first for offline determinism, else dotnet build)
$PluginOutDir = Join-Path $RepoRoot "plugin\bin\Release\net6.0"
New-Item -ItemType Directory -Force -Path $PluginOutDir | Out-Null
$PluginDll = Join-Path $PluginOutDir "FM27FootCaFree.dll"
$PluginCs = Join-Path $RepoRoot "plugin\Plugin.cs"

$csc = Find-RoslynCsc
$gameDir = Find-Fm27BepInExDir -ExplicitDir $Fm27Dir
if ($csc -and $gameDir) {
    Write-Host ">>> Building FM27FootCaFree.dll offline via Roslyn csc.exe + FM27 BepInEx 6 refs" -ForegroundColor Green
    $cscArgs = @(
        "/nologo",
        "/target:library",
        "/langversion:latest",
        "/nullable:enable",
        "/unsafe+",
        "/optimize+",
        "/deterministic+",
        "/nostdlib+",
        "/warnaserror+",
        "/pathmap:$RepoRoot=.",
        "/out:$PluginDll",
        "/r:$(Join-Path $gameDir 'dotnet\System.Private.CoreLib.dll')",
        "/r:$(Join-Path $gameDir 'dotnet\System.Runtime.dll')",
        "/r:$(Join-Path $gameDir 'dotnet\System.Runtime.InteropServices.dll')",
        "/r:$(Join-Path $gameDir 'dotnet\netstandard.dll')",
        "/r:$(Join-Path $gameDir 'BepInEx\core\BepInEx.Core.dll')",
        "/r:$(Join-Path $gameDir 'BepInEx\core\BepInEx.Unity.IL2CPP.dll')",
        "/r:$(Join-Path $gameDir 'BepInEx\core\BepInEx.Unity.Common.dll')",
        $PluginCs
    )
    Invoke-Checked -Exe $csc -Arguments $cscArgs
} else {
    $dotnet = Get-Command dotnet -ErrorAction SilentlyContinue
    if (-not $dotnet) {
        throw "Neither Roslyn csc.exe + FM27 BepInEx 6 refs nor dotnet SDK were found."
    }
    Invoke-Checked -Exe "dotnet" -Arguments @(
        "build",
        (Join-Path $RepoRoot "plugin\FM27FootCaFree.Plugin.csproj"),
        "-c", "Release",
        "/p:ContinuousIntegrationBuild=true"
    )
}

Assert-PeBinary -Path $PluginDll -Label "FM27FootCaFree.dll"
Assert-NoPrivatePathLeak -Path $PluginDll -Label "FM27FootCaFree.dll"

# 3. Package BOTH ready-to-unzip variants (Full 1/20 & Mild 10/20) PLUS dual-variant All-in-One bundle
New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
if (Test-Path -LiteralPath $StageRoot) { Remove-Item -Recurse -Force $StageRoot }

$variants = @(
    @{ Name = "full-1of20";  BundleDir = "1_Full_1of20";  Preset = (Join-Path $RepoRoot "presets\foot_ca_free.full.cfg") },
    @{ Name = "mild-10of20"; BundleDir = "2_Mild_10of20"; Preset = (Join-Path $RepoRoot "presets\foot_ca_free.mild.cfg") }
)

$ReadmeEn = Join-Path $RepoRoot "README.md"
$ReadmeZhCn = Join-Path $RepoRoot "docs\README.zh-CN.md"
$LicenseFile = Join-Path $RepoRoot "LICENSE"

function New-PosixZipFromDir {
    param(
        [Parameter(Mandatory = $true)][string]$SourceDir,
        [Parameter(Mandatory = $true)][string]$ZipPath
    )
    if (Test-Path -LiteralPath $ZipPath) { Remove-Item -Force $ZipPath }
    # Build ZIP with explicit forward-slash entry names (PKWARE APPNOTE §4.4.17.1; PowerShell 5.1 CreateFromDirectory emits backslashes).
    $zipArchive = [System.IO.Compression.ZipFile]::Open($ZipPath, [System.IO.Compression.ZipArchiveMode]::Create)
    try {
        $stagePrefix = ((Resolve-Path -LiteralPath $SourceDir).Path.TrimEnd('\', '/') + '\')
        $stageFiles = Get-ChildItem -LiteralPath $SourceDir -Recurse -File | Sort-Object -Property FullName
        foreach ($sf in $stageFiles) {
            $relPosix = $sf.FullName.Substring($stagePrefix.Length).Replace('\', '/')
            [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
                $zipArchive,
                $sf.FullName,
                $relPosix,
                [System.IO.Compression.CompressionLevel]::Optimal
            )
        }
    } finally {
        $zipArchive.Dispose()
    }
}

function Populate-ModDir {
    param(
        [Parameter(Mandatory = $true)][string]$ModDir,
        [Parameter(Mandatory = $true)][string]$PresetPath
    )
    $presetsDir = Join-Path $ModDir "presets"
    New-Item -ItemType Directory -Force -Path $presetsDir | Out-Null

    Copy-Item -LiteralPath $PluginDll -Destination (Join-Path $ModDir "FM27FootCaFree.dll")
    Copy-Item -LiteralPath $HookDll -Destination (Join-Path $ModDir "fm27_foot_ca_hook.dll")
    Copy-Item -LiteralPath $PresetPath -Destination (Join-Path $ModDir "foot_ca_free.cfg")
    Copy-Item -LiteralPath (Join-Path $RepoRoot "presets\foot_ca_free.full.cfg") -Destination (Join-Path $presetsDir "foot_ca_free.full.cfg")
    Copy-Item -LiteralPath (Join-Path $RepoRoot "presets\foot_ca_free.mild.cfg") -Destination (Join-Path $presetsDir "foot_ca_free.mild.cfg")
    Copy-Item -LiteralPath (Join-Path $RepoRoot "presets\foot_ca_free.observe.cfg") -Destination (Join-Path $presetsDir "foot_ca_free.observe.cfg")
    if (Test-Path -LiteralPath $ReadmeEn -PathType Leaf) {
        Copy-Item -LiteralPath $ReadmeEn -Destination (Join-Path $ModDir "README.md")
    }
    if (Test-Path -LiteralPath $ReadmeZhCn -PathType Leaf) {
        Copy-Item -LiteralPath $ReadmeZhCn -Destination (Join-Path $ModDir "README.zh-CN.md")
    }
    if (Test-Path -LiteralPath $LicenseFile -PathType Leaf) {
        Copy-Item -LiteralPath $LicenseFile -Destination (Join-Path $ModDir "LICENSE")
    }
}

$zipPaths = @()
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
foreach ($v in $variants) {
    $vStage = Join-Path $StageRoot $v.Name
    $modDir = Join-Path $vStage "BepInEx\plugins\FM27FootCaFree"
    Populate-ModDir -ModDir $modDir -PresetPath $v.Preset

    $zipPath = Join-Path $DistDir "FM27FootCaFree-v$Version-$($v.Name)-win64.zip"
    New-PosixZipFromDir -SourceDir $vStage -ZipPath $zipPath
    $zipPaths += $zipPath
}

# Build combined All-in-One ZIP containing both variants (1_Full_1of20 + 2_Mild_10of20)
$bundleStage = Join-Path $StageRoot "all-in-one"
New-Item -ItemType Directory -Force -Path $bundleStage | Out-Null
foreach ($v in $variants) {
    $modDir = Join-Path $bundleStage "$($v.BundleDir)\BepInEx\plugins\FM27FootCaFree"
    Populate-ModDir -ModDir $modDir -PresetPath $v.Preset
}
if (Test-Path -LiteralPath $ReadmeEn -PathType Leaf) {
    Copy-Item -LiteralPath $ReadmeEn -Destination (Join-Path $bundleStage "README.md")
}
if (Test-Path -LiteralPath $ReadmeZhCn -PathType Leaf) {
    Copy-Item -LiteralPath $ReadmeZhCn -Destination (Join-Path $bundleStage "README.zh-CN.md")
}
if (Test-Path -LiteralPath $LicenseFile -PathType Leaf) {
    Copy-Item -LiteralPath $LicenseFile -Destination (Join-Path $bundleStage "LICENSE")
}
$bundleZipPath = Join-Path $DistDir "FM27FootCaFree-v$Version-all-in-one-win64.zip"
New-PosixZipFromDir -SourceDir $bundleStage -ZipPath $bundleZipPath
$zipPaths += $bundleZipPath

# 4. Write LF-normalized SHA256SUMS.txt covering all 3 artifacts in dist/ (passes GNU sha256sum -c AND Perl shasum -a 256 -c)
$sumLines = @()
foreach ($f in $zipPaths) {
    $hash = (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLowerInvariant()
    $leaf = Split-Path -Leaf $f
    $sumLines += "$hash  $leaf"
}
$sumsPath = Join-Path $DistDir "SHA256SUMS.txt"
[System.IO.File]::WriteAllText($sumsPath, (($sumLines -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding($false)))

Write-Host "`n=== BUILD COMPLETE ===" -ForegroundColor Green
Get-Content -LiteralPath $sumsPath

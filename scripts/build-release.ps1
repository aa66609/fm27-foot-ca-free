<#
.SYNOPSIS
    Builds FM27 Foot-Free CA (Rust x64 native hook + BepInEx 6 .NET 6 loader),
    enforces SSOT version consistency, verifies PE headers & privacy hygiene,
    and packages ready-to-install ZIP releases:
      - <OutputDir>/FM27FootCaFree-v<Version>-full-1of20-win64.zip   (default: mode full  [1/20])
      - <OutputDir>/FM27FootCaFree-v<Version>-mild-10of20-win64.zip  (default: mode mild [10/20])
      - <OutputDir>/FM27FootCaFree-v<Version>-all-in-one-win64.zip   (dual-variant bundle)
      - <OutputDir>/SHA256SUMS.txt

.PARAMETER Version
    Optional version override (e.g. from a Git tag like "v1.1.0"). When omitted,
    the version is read from the workspace SSOT in root Cargo.toml ([workspace.package]
    with fallback to crates/core/Cargo.toml). When supplied, it MUST match the SSOT version.

.PARAMETER Fm27Dir
    Optional explicit FM27 installation directory (containing dotnet/ and BepInEx/core/).

.PARAMETER GameSearchDirs
    Optional extra candidate FM27 installation directories searched before standard locations.

.PARAMETER BepInExInteropDir
    Optional explicit BepInEx interop directory (e.g. "<FM27>/BepInEx/interop"); its parent
    game root is checked automatically for BepInEx/core and dotnet reference assemblies.

.PARAMETER OutputDir
    Optional output directory for ZIP packages and SHA256SUMS.txt (defaults to "<repo>/dist").

.PARAMETER SkipTests
    Skip running `cargo test --workspace` (useful when tests already ran in a separate step).

.PARAMETER VerifyVersionsOnly
    Run only the SSOT version consistency gate across Cargo.toml, Plugin.cs, .csproj, and
    presets/*.cfg, then exit without building.
#>
[CmdletBinding()]
param(
    [string]$Version = "",
    [string]$Fm27Dir = "",
    [string[]]$GameSearchDirs = @(),
    [string]$BepInExInteropDir = "",
    [string]$OutputDir = "",
    [switch]$SkipTests,
    [switch]$VerifyVersionsOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$DistDir = if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    Join-Path $RepoRoot "dist"
} elseif ([System.IO.Path]::IsPathRooted($OutputDir)) {
    [System.IO.Path]::GetFullPath($OutputDir)
} else {
    [System.IO.Path]::GetFullPath((Join-Path $RepoRoot $OutputDir))
}

$CargoTargetDir = if ([string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) {
    Join-Path $RepoRoot "target"
} elseif ([System.IO.Path]::IsPathRooted($env:CARGO_TARGET_DIR)) {
    [System.IO.Path]::GetFullPath($env:CARGO_TARGET_DIR)
} else {
    [System.IO.Path]::GetFullPath((Join-Path $RepoRoot $env:CARGO_TARGET_DIR))
}
$StageRoot = Join-Path $CargoTargetDir "release-stage"

function Read-TomlSectionKey {
    param(
        [Parameter(Mandatory = $true)][string]$Path,
        [Parameter(Mandatory = $true)][string]$Section,
        [Parameter(Mandatory = $true)][string]$KeyPattern
    )
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        return $null
    }
    $inSection = $false
    foreach ($rawLine in (Get-Content -LiteralPath $Path -Encoding UTF8)) {
        $line = ($rawLine -split '#', 2)[0].Trim()
        if ([string]::IsNullOrWhiteSpace($line)) { continue }
        if ($line -match '^\[([^\]]+)\]$') {
            $inSection = ($Matches[1].Trim() -eq $Section)
            continue
        }
        if ($inSection -and ($line -match $KeyPattern)) {
            return $Matches[1].Trim()
        }
    }
    return $null
}

function Get-SsotVersionInfo {
    $rootCargo = Join-Path $RepoRoot "Cargo.toml"
    $coreCargo = Join-Path $RepoRoot "crates\core\Cargo.toml"

    $wsVer = Read-TomlSectionKey -Path $rootCargo -Section "workspace.package" -KeyPattern '^version\s*=\s*"([^"]+)"$'
    if (-not [string]::IsNullOrWhiteSpace($wsVer)) {
        $ver = $wsVer
        $source = "Cargo.toml [workspace.package]"
        $hasWorkspacePkg = $true
    } else {
        $coreVer = Read-TomlSectionKey -Path $coreCargo -Section "package" -KeyPattern '^version\s*=\s*"([^"]+)"$'
        if ([string]::IsNullOrWhiteSpace($coreVer)) {
            throw "Unable to read SSOT version from Cargo.toml [workspace.package] or crates/core/Cargo.toml [package]."
        }
        $ver = $coreVer
        $source = "crates/core/Cargo.toml [package]"
        $hasWorkspacePkg = $false
    }

    if ($ver -notmatch '^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$') {
        throw "Invalid SSOT SemVer '$ver' read from $source (expected X.Y.Z or X.Y.Z-prerelease)."
    }

    return [PSCustomObject]@{
        Version             = $ver
        Source              = $source
        HasWorkspacePackage = $hasWorkspacePkg
    }
}

function Assert-VersionConsistency {
    param(
        [Parameter(Mandatory = $true)][PSCustomObject]$SsotInfo,
        [string]$RequestedVersion = ""
    )

    $expected = $SsotInfo.Version
    $expectedBase = ($expected -split '-', 2)[0]
    $expected4 = "$expectedBase.0"
    $drifts = New-Object System.Collections.Generic.List[string]

    if (-not [string]::IsNullOrWhiteSpace($RequestedVersion)) {
        $normReq = $RequestedVersion.Trim().TrimStart('v', 'V')
        if ($normReq -ne $expected) {
            $drifts.Add("Requested -Version ('$normReq') != SSOT '$expected' ($($SsotInfo.Source))")
        }
    }

    # 1. Workspace member crates + excluded verification crate Cargo.toml
    foreach ($relCargo in @("crates\core\Cargo.toml", "crates\native-hook\Cargo.toml")) {
        $cargoPath = Join-Path $RepoRoot $relCargo
        $wsInherit = Read-TomlSectionKey -Path $cargoPath -Section "package" -KeyPattern '^version\.workspace\s*=\s*(true|false)$'
        $explicitVer = Read-TomlSectionKey -Path $cargoPath -Section "package" -KeyPattern '^version\s*=\s*"([^"]+)"$'
        if ($wsInherit -eq "true") {
            if (-not $SsotInfo.HasWorkspacePackage) {
                $drifts.Add("${relCargo}: uses version.workspace = true, but root Cargo.toml lacks [workspace.package] version")
            }
        } elseif ($explicitVer -ne $expected) {
            $drifts.Add("${relCargo}: version='$explicitVer', expected '$expected' (or version.workspace = true)")
        }
    }
    $verifCargo = Join-Path $RepoRoot "verification\Cargo.toml"
    if (Test-Path -LiteralPath $verifCargo -PathType Leaf) {
        $verifVer = Read-TomlSectionKey -Path $verifCargo -Section "package" -KeyPattern '^version\s*=\s*"([^"]+)"$'
        if ($verifVer -ne $expected) {
            $drifts.Add("verification/Cargo.toml: version='$verifVer', expected '$expected'")
        }
    }

    # 2. plugin/Plugin.cs (all 4 version attributes/constants)
    $pluginCsPath = Join-Path $RepoRoot "plugin\Plugin.cs"
    if (-not (Test-Path -LiteralPath $pluginCsPath -PathType Leaf)) {
        $drifts.Add("Missing plugin/Plugin.cs")
    } else {
        $pluginCs = [System.IO.File]::ReadAllText($pluginCsPath, [System.Text.Encoding]::UTF8)
        $csChecks = @(
            @{ Label = "AssemblyVersion";              Pattern = '\[assembly:\s*AssemblyVersion\("([^"]+)"\)\]';              Expected = $expected4 },
            @{ Label = "AssemblyFileVersion";          Pattern = '\[assembly:\s*AssemblyFileVersion\("([^"]+)"\)\]';          Expected = $expected4 },
            @{ Label = "AssemblyInformationalVersion"; Pattern = '\[assembly:\s*AssemblyInformationalVersion\("([^"]+)"\)\]'; Expected = $expected  },
            @{ Label = "PluginVersion";                Pattern = 'public\s+const\s+string\s+PluginVersion\s*=\s*"([^"]+)"\s*;'; Expected = $expected  }
        )
        foreach ($chk in $csChecks) {
            if ($pluginCs -match $chk.Pattern) {
                $actual = $Matches[1]
                if ($actual -ne $chk.Expected) {
                    $drifts.Add("plugin/Plugin.cs $($chk.Label)='$actual', expected '$($chk.Expected)'")
                }
            } else {
                $drifts.Add("plugin/Plugin.cs missing $($chk.Label) declaration")
            }
        }
    }

    # 3. plugin/FM27FootCaFree.Plugin.csproj (<Version>)
    $csprojPath = Join-Path $RepoRoot "plugin\FM27FootCaFree.Plugin.csproj"
    if (-not (Test-Path -LiteralPath $csprojPath -PathType Leaf)) {
        $drifts.Add("Missing plugin/FM27FootCaFree.Plugin.csproj")
    } else {
        $csproj = [System.IO.File]::ReadAllText($csprojPath, [System.Text.Encoding]::UTF8)
        if ($csproj -match '<Version>([^<]+)</Version>') {
            $actual = $Matches[1].Trim()
            if ($actual -ne $expected) {
                $drifts.Add("plugin/FM27FootCaFree.Plugin.csproj <Version>='$actual', expected '$expected'")
            }
        } else {
            $drifts.Add("plugin/FM27FootCaFree.Plugin.csproj missing <Version> element")
        }
    }

    # 4. presets/foot_ca_free.{full,mild,observe}.cfg line 1 headers
    foreach ($presetName in @("foot_ca_free.full.cfg", "foot_ca_free.mild.cfg", "foot_ca_free.observe.cfg")) {
        $presetPath = Join-Path $RepoRoot "presets\$presetName"
        if (-not (Test-Path -LiteralPath $presetPath -PathType Leaf)) {
            $drifts.Add("Missing presets/$presetName")
            continue
        }
        $lines = @(Get-Content -LiteralPath $presetPath -Encoding UTF8 -TotalCount 1)
        $firstLine = if ($lines.Count -gt 0) { $lines[0].TrimStart([char]0xFEFF) } else { "" }
        if ($firstLine -match '^#\s*FM27 Foot-Free CA v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\b') {
            $actual = $Matches[1]
            if ($actual -ne $expected) {
                $drifts.Add("presets/$presetName line 1 header has v$actual, expected v$expected")
            }
        } else {
            $drifts.Add("presets/$presetName line 1 missing '# FM27 Foot-Free CA v$expected' header (got: '$firstLine')")
        }
    }

    if ($drifts.Count -gt 0) {
        $summary = ($drifts | ForEach-Object { "  - $_" }) -join "`n"
        throw "SSOT Version Consistency Check FAILED (SSOT v$expected from $($SsotInfo.Source)):`n$summary"
    }

    Write-Host ">>> SSOT Version Consistency Check PASSED: v$expected ($($SsotInfo.Source))" -ForegroundColor Green
}

$SsotInfo = Get-SsotVersionInfo
Assert-VersionConsistency -SsotInfo $SsotInfo -RequestedVersion $Version
$Version = $SsotInfo.Version

if ($VerifyVersionsOnly) {
    exit 0
}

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
    $encodings = @(
        @{ Name = "ASCII/UTF-8"; Text = [System.Text.Encoding]::GetEncoding(28591).GetString($bytes) },
        @{ Name = "UTF-16LE";    Text = [System.Text.Encoding]::Unicode.GetString($bytes) }
    )

    $literalNeedles = New-Object System.Collections.Generic.List[string]
    if (-not [string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
        $literalNeedles.Add($env:USERPROFILE)
        $literalNeedles.Add($env:USERPROFILE.Replace('\', '/'))
    }
    if (-not [string]::IsNullOrWhiteSpace($RepoRoot)) {
        $literalNeedles.Add($RepoRoot)
        $literalNeedles.Add($RepoRoot.Replace('\', '/'))
    }

    $regexPatterns = @(
        '(?i)[A-Za-z]:[\\/]Users[\\/]',
        '(?i)/home/[A-Za-z0-9._-]+/',
        '(?i)/mnt/[a-z]/'
    )

    foreach ($enc in $encodings) {
        foreach ($needle in ($literalNeedles | Select-Object -Unique)) {
            if ($enc.Text.IndexOf($needle, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                throw "Privacy hygiene FAILED ($Label, $($enc.Name)): found path leak '$needle' in $Path"
            }
        }
        foreach ($pat in $regexPatterns) {
            $m = [System.Text.RegularExpressions.Regex]::Match($enc.Text, $pat)
            if ($m.Success) {
                throw "Privacy hygiene FAILED ($Label, $($enc.Name)): found private path pattern '$($m.Value)' in $Path"
            }
        }
    }
}

function Find-RoslynCsc {
    # 1. Prefer official Visual Studio Installer `vswhere.exe` (works on any drive/edition)
    $vswhereCandidates = @()
    if (-not [string]::IsNullOrWhiteSpace(${env:ProgramFiles(x86)})) {
        $vswhereCandidates += (Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe")
    }
    if (-not [string]::IsNullOrWhiteSpace($env:ProgramFiles)) {
        $vswhereCandidates += (Join-Path $env:ProgramFiles "Microsoft Visual Studio\Installer\vswhere.exe")
    }
    foreach ($vswhere in ($vswhereCandidates | Select-Object -Unique)) {
        if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
            $found = @(& $vswhere -latest -products * -requires Microsoft.Component.MSBuild -find "MSBuild\**\Bin\Roslyn\csc.exe" 2>$null |
                Where-Object { -not [string]::IsNullOrWhiteSpace($_) -and (Test-Path -LiteralPath $_ -PathType Leaf) })
            if ($found.Count -gt 0) {
                return [string]$found[0]
            }
        }
    }

    # 2. Fallback to standard Program Files Visual Studio globs (no hardcoded drive letter)
    $patterns = @()
    if (-not [string]::IsNullOrWhiteSpace($env:ProgramFiles)) {
        $patterns += (Join-Path $env:ProgramFiles "Microsoft Visual Studio\*\*\MSBuild\*\Bin\Roslyn\csc.exe")
    }
    if (-not [string]::IsNullOrWhiteSpace(${env:ProgramFiles(x86)})) {
        $patterns += (Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\*\*\MSBuild\*\Bin\Roslyn\csc.exe")
    }
    foreach ($pat in $patterns) {
        $found = @(Get-Item -Path $pat -ErrorAction SilentlyContinue | Sort-Object -Property FullName -Descending)
        if ($found.Count -gt 0) { return $found[0].FullName }
    }
    return $null
}

function Add-CandidateGameDir {
    param(
        [Parameter(Mandatory = $true)][AllowEmptyCollection()][System.Collections.Generic.List[string]]$List,
        [string]$RawPath
    )
    if ([string]::IsNullOrWhiteSpace($RawPath)) { return }
    $trimmed = $RawPath.Trim().TrimEnd('\', '/')
    if ([string]::IsNullOrWhiteSpace($trimmed)) { return }
    $List.Add($trimmed)
    # If caller passed "...\BepInEx" or "...\BepInEx\interop", also probe parent & grandparent as game root
    $p1 = Split-Path -Parent $trimmed
    if (-not [string]::IsNullOrWhiteSpace($p1)) {
        $List.Add($p1)
        $p2 = Split-Path -Parent $p1
        if (-not [string]::IsNullOrWhiteSpace($p2)) {
            $List.Add($p2)
        }
    }
}

function Add-SteamLibraryGameDirs {
    param(
        [Parameter(Mandatory = $true)][AllowEmptyCollection()][System.Collections.Generic.List[string]]$List,
        [string]$SteamRoot
    )
    if ([string]::IsNullOrWhiteSpace($SteamRoot)) { return }
    $List.Add((Join-Path $SteamRoot "steamapps\common\Football Manager 27"))
    $vdfPath = Join-Path $SteamRoot "steamapps\libraryfolders.vdf"
    if (-not (Test-Path -LiteralPath $vdfPath -PathType Leaf)) { return }
    foreach ($line in (Get-Content -LiteralPath $vdfPath -Encoding UTF8 -ErrorAction SilentlyContinue)) {
        if ($line -match '"path"\s+"([^"]+)"') {
            $libRoot = $Matches[1].Replace('\\', '\')
            $List.Add((Join-Path $libRoot "steamapps\common\Football Manager 27"))
        }
    }
}

function Find-Fm27BepInExDir {
    param(
        [string]$ExplicitDir,
        [string]$ExplicitInteropDir,
        [string[]]$ExtraSearchDirs
    )
    $candidates = New-Object System.Collections.Generic.List[string]

    # 1. Explicit CLI parameters (highest priority)
    Add-CandidateGameDir -List $candidates -RawPath $ExplicitDir
    Add-CandidateGameDir -List $candidates -RawPath $ExplicitInteropDir
    if ($null -ne $ExtraSearchDirs) {
        foreach ($d in $ExtraSearchDirs) {
            Add-CandidateGameDir -List $candidates -RawPath $d
        }
    }

    # 2. Environment variable overrides
    Add-CandidateGameDir -List $candidates -RawPath $env:FM27_GAME_DIR
    Add-CandidateGameDir -List $candidates -RawPath $env:FM27_BEPINEX_DIR

    # 3. Windows Registry (Steam App 4530370 install location + Steam libraryfolders.vdf)
    foreach ($k in @(
        "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 4530370",
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 4530370"
    )) {
        if (Test-Path -LiteralPath $k) {
            $prop = Get-ItemProperty -LiteralPath $k -ErrorAction SilentlyContinue
            if ($null -ne $prop -and $prop.PSObject.Properties.Match("InstallLocation").Count -gt 0) {
                Add-CandidateGameDir -List $candidates -RawPath ([string]$prop.InstallLocation)
            }
        }
    }
    foreach ($regInfo in @(
        @{ Path = "HKCU:\Software\Valve\Steam";              Prop = "SteamPath"   },
        @{ Path = "HKLM:\SOFTWARE\WOW6432Node\Valve\Steam";  Prop = "InstallPath" },
        @{ Path = "HKLM:\SOFTWARE\Valve\Steam";              Prop = "InstallPath" }
    )) {
        if (Test-Path -LiteralPath $regInfo.Path) {
            $prop = Get-ItemProperty -LiteralPath $regInfo.Path -ErrorAction SilentlyContinue
            if ($null -ne $prop -and $prop.PSObject.Properties.Match($regInfo.Prop).Count -gt 0) {
                $steamRoot = ([string]$prop.$($regInfo.Prop)).Replace('/', '\')
                Add-SteamLibraryGameDirs -List $candidates -SteamRoot $steamRoot
            }
        }
    }

    # 4. Generic standard Steam & Xbox install roots across ready local fixed drives (no hardcoded personal drive letters)
    if (-not [string]::IsNullOrWhiteSpace(${env:ProgramFiles(x86)})) {
        $candidates.Add((Join-Path ${env:ProgramFiles(x86)} "Steam\steamapps\common\Football Manager 27"))
    }
    if (-not [string]::IsNullOrWhiteSpace($env:ProgramFiles)) {
        $candidates.Add((Join-Path $env:ProgramFiles "Steam\steamapps\common\Football Manager 27"))
    }
    foreach ($drive in @([System.IO.DriveInfo]::GetDrives())) {
        if ($drive.DriveType -eq [System.IO.DriveType]::Fixed -and $drive.IsReady) {
            $root = $drive.RootDirectory.FullName
            $candidates.Add((Join-Path $root "SteamLibrary\steamapps\common\Football Manager 27"))
            $candidates.Add((Join-Path $root "XboxGames\Football Manager 27\Content"))
        }
    }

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

function Split-RustFlags {
    param([string]$Raw)
    $tokens = New-Object System.Collections.Generic.List[string]
    if ([string]::IsNullOrWhiteSpace($Raw)) { return $tokens }
    $cur = New-Object System.Text.StringBuilder
    $quote = [char]0
    $i = 0
    while ($i -lt $Raw.Length) {
        $ch = $Raw[$i]
        if ($quote -ne [char]0) {
            if ($ch -eq '\' -and ($i + 1) -lt $Raw.Length -and $Raw[$i + 1] -eq $quote) {
                [void]$cur.Append($quote)
                $i += 2
                continue
            }
            if ($ch -eq $quote) {
                $quote = [char]0
            } else {
                [void]$cur.Append($ch)
            }
        } else {
            if ($ch -eq '"' -or $ch -eq "'") {
                $quote = $ch
            } elseif ([char]::IsWhiteSpace($ch)) {
                if ($cur.Length -gt 0) {
                    $tokens.Add($cur.ToString())
                    [void]$cur.Clear()
                }
            } else {
                [void]$cur.Append($ch)
            }
        }
        $i++
    }
    if ($cur.Length -gt 0) {
        $tokens.Add($cur.ToString())
    }
    return $tokens
}

# 1. Test & build Rust workspace + native hook DLL (use CARGO_ENCODED_RUSTFLAGS with 0x1F separator so spaces in paths never split)
$unitSep = [string][char]0x1F
$hadPrevEncodedRustflags = Test-Path Env:CARGO_ENCODED_RUSTFLAGS
$prevEncodedRustflags = if ($hadPrevEncodedRustflags) { [string]$env:CARGO_ENCODED_RUSTFLAGS } else { "" }
Push-Location $RepoRoot
try {
    if (-not $SkipTests) {
        Invoke-Checked -Exe "cargo" -Arguments @("test", "--workspace", "--locked")
    }
    $encodedFlags = New-Object System.Collections.Generic.List[string]
    if (-not [string]::IsNullOrWhiteSpace($prevEncodedRustflags)) {
        foreach ($tok in $prevEncodedRustflags.Split([char]0x1F)) {
            if (-not [string]::IsNullOrEmpty($tok)) { $encodedFlags.Add($tok) }
        }
    } elseif (-not [string]::IsNullOrWhiteSpace($env:RUSTFLAGS)) {
        # Cargo ignores RUSTFLAGS while CARGO_ENCODED_RUSTFLAGS is set; preserve quoted tokens containing spaces.
        foreach ($tok in (Split-RustFlags -Raw $env:RUSTFLAGS)) {
            if (-not [string]::IsNullOrEmpty($tok)) { $encodedFlags.Add($tok) }
        }
    }
    $encodedFlags.Add("--remap-path-prefix=$RepoRoot=.")
    if (-not [string]::IsNullOrWhiteSpace($env:USERPROFILE)) {
        $encodedFlags.Add("--remap-path-prefix=$($env:USERPROFILE)=/user")
    }
    $env:CARGO_ENCODED_RUSTFLAGS = ($encodedFlags.ToArray() -join $unitSep)
    Invoke-Checked -Exe "cargo" -Arguments @("build", "--release", "--locked", "-p", "fm27-foot-ca-hook")
} finally {
    if ($hadPrevEncodedRustflags) {
        $env:CARGO_ENCODED_RUSTFLAGS = $prevEncodedRustflags
    } else {
        Remove-Item Env:CARGO_ENCODED_RUSTFLAGS -ErrorAction SilentlyContinue
    }
    Pop-Location
}

$HookDll = Join-Path $CargoTargetDir "release\fm27_foot_ca_hook.dll"
Assert-PeBinary -Path $HookDll -Label "fm27_foot_ca_hook.dll"
Assert-NoPrivatePathLeak -Path $HookDll -Label "fm27_foot_ca_hook.dll"

# 2. Build BepInEx 6 .NET 6 C# loader into CargoTargetDir (respects CARGO_TARGET_DIR & avoids polluting repo tree)
$PluginOutDir = Join-Path $CargoTargetDir "plugin-release\net6.0"
New-Item -ItemType Directory -Force -Path $PluginOutDir | Out-Null
$PluginDll = Join-Path $PluginOutDir "FM27FootCaFree.dll"
$PluginCs = Join-Path $RepoRoot "plugin\Plugin.cs"

$csc = Find-RoslynCsc
$gameDir = Find-Fm27BepInExDir -ExplicitDir $Fm27Dir -ExplicitInteropDir $BepInExInteropDir -ExtraSearchDirs $GameSearchDirs
if ($csc -and $gameDir) {
    Write-Host ">>> Building FM27FootCaFree.dll offline via Roslyn csc.exe + FM27 BepInEx 6 refs ($gameDir)" -ForegroundColor Green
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
    $PluginObjDir = (Join-Path $CargoTargetDir "plugin-obj") + "\"
    Invoke-Checked -Exe "dotnet" -Arguments @(
        "build",
        (Join-Path $RepoRoot "plugin\FM27FootCaFree.Plugin.csproj"),
        "-c", "Release",
        "-o", $PluginOutDir,
        "/p:BaseIntermediateOutputPath=$PluginObjDir",
        "/p:ContinuousIntegrationBuild=true"
    )
}

Assert-PeBinary -Path $PluginDll -Label "FM27FootCaFree.dll"
Assert-NoPrivatePathLeak -Path $PluginDll -Label "FM27FootCaFree.dll"

# 3. Package BOTH ready-to-unzip variants (Full 1/20 & Mild 10/20) PLUS dual-variant All-in-One bundle
New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
Get-ChildItem -LiteralPath $DistDir -Filter "FM27FootCaFree-*.zip" -File -ErrorAction SilentlyContinue | Remove-Item -Force
$staleSums = Join-Path $DistDir "SHA256SUMS.txt"
if (Test-Path -LiteralPath $staleSums -PathType Leaf) { Remove-Item -LiteralPath $staleSums -Force }
if (Test-Path -LiteralPath $StageRoot) { Remove-Item -Recurse -Force $StageRoot }

$variants = @(
    @{ Name = "full-1of20";  BundleDir = "1_Full_1of20";  Preset = (Join-Path $RepoRoot "presets\foot_ca_free.full.cfg") },
    @{ Name = "mild-10of20"; BundleDir = "2_Mild_10of20"; Preset = (Join-Path $RepoRoot "presets\foot_ca_free.mild.cfg") }
)

# Canonical release documentation manifest (all 5 localized READMEs + LICENSE, preserving relative docs/ links)
$RootDocFiles = @("README.md", "LICENSE")
$LocalizedReadmeFiles = @(
    "docs\README.zh-CN.md",
    "docs\README.zh-TW.md",
    "docs\README.ja.md",
    "docs\README.ko.md"
)
foreach ($relDoc in ($RootDocFiles + $LocalizedReadmeFiles)) {
    $fullDoc = Join-Path $RepoRoot $relDoc
    if (-not (Test-Path -LiteralPath $fullDoc -PathType Leaf)) {
        throw "Missing required release documentation file: $relDoc"
    }
}

function Copy-ReleaseDocs {
    param(
        [Parameter(Mandatory = $true)][string]$TargetDir
    )
    foreach ($relRoot in $RootDocFiles) {
        Copy-Item -LiteralPath (Join-Path $RepoRoot $relRoot) -Destination (Join-Path $TargetDir $relRoot)
    }
    $docsDest = Join-Path $TargetDir "docs"
    New-Item -ItemType Directory -Force -Path $docsDest | Out-Null
    foreach ($relLoc in $LocalizedReadmeFiles) {
        $leaf = Split-Path -Leaf $relLoc
        Copy-Item -LiteralPath (Join-Path $RepoRoot $relLoc) -Destination (Join-Path $docsDest $leaf)
    }
}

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
        $stageFiles = @(Get-ChildItem -LiteralPath $SourceDir -Recurse -File | Sort-Object -Property FullName)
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
    Copy-ReleaseDocs -TargetDir $ModDir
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
Copy-ReleaseDocs -TargetDir $bundleStage
$bundleZipPath = Join-Path $DistDir "FM27FootCaFree-v$Version-all-in-one-win64.zip"
New-PosixZipFromDir -SourceDir $bundleStage -ZipPath $bundleZipPath
$zipPaths += $bundleZipPath

# 4. Write LF-normalized SHA256SUMS.txt covering all 3 artifacts in OutputDir (passes GNU sha256sum -c AND Perl shasum -a 256 -c)
$sumLines = @()
foreach ($f in $zipPaths) {
    $hash = (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToLowerInvariant()
    $leaf = Split-Path -Leaf $f
    $sumLines += "$hash  $leaf"
}
$sumsPath = Join-Path $DistDir "SHA256SUMS.txt"
[System.IO.File]::WriteAllText($sumsPath, (($sumLines -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding($false)))

Write-Host "`n=== BUILD COMPLETE (v$Version) ===" -ForegroundColor Green
Get-Content -LiteralPath $sumsPath

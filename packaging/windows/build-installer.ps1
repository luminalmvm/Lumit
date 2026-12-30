# Builds the Windows installer: a release build of the app, then the
# Inno Setup compile of packaging/windows/lumit.iss. Output lands in
# packaging/windows/dist/.
#
# Needs Inno Setup 6 on the PATH (or in its default location):
#   winget install JRSoftware.InnoSetup
#
# -Version overrides the installer's version (the release workflow passes the
# tag); without it the .iss default stands.
param([string]$Version)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\..\.."

# A build never clears its output folder, and the installer takes everything
# in it. A library left beside the exe by a build from before they moved to
# lib\ would be packaged, and Windows loads the one beside the exe first.
Remove-Item "$root\flutter_ui\build\windows\x64\runner\Release\*.dll" -ErrorAction SilentlyContinue

if ($Version -like '*-nightly.*' -and $env:RUNNER_TEMP -and !$env:VULKAN_HEADERS_INCLUDE_DIR) {
    $archive = Join-Path $env:RUNNER_TEMP 'vulkan-headers.zip'
    $folder = Join-Path $env:RUNNER_TEMP 'vulkan-headers'
    $url = 'https://codeload.github.com/KhronosGroup/Vulkan-Headers/zip/refs/tags/v1.4.321'
    Invoke-WebRequest -Uri $url -OutFile $archive -MaximumRetryCount 3 -RetryIntervalSec 5
    $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
    if ($hash -ne 'cace1d5832fc00287c9b10b27577c41033b2c86434e884eef5c8dcea098d5118') {
        throw "Unexpected Vulkan headers archive hash $hash"
    }
    Expand-Archive -LiteralPath $archive -DestinationPath $folder -Force
    $env:VULKAN_HEADERS_INCLUDE_DIR = Join-Path $folder 'Vulkan-Headers-1.4.321\include'
}

# The engine and the programs that go beside it, in one build: left to Flutter,
# Cargo compiles the engine twice.
Push-Location $root
try {
    cargo build --release -p lumit_bridge -p lumit-ofx-broker -p lumit-aplug-broker -p lumit-media-broker -p lumit-cli
    if ($LASTEXITCODE -ne 0) { throw "engine build failed" }
} finally {
    Pop-Location
}
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$root\target" }
$env:LUMIT_PREBUILT_BRIDGE = "$target\release\lumit_bridge.dll" -replace '\\', '/'

Push-Location "$root\flutter_ui"
try {
    flutter build windows --release --dart-define=LUMIT_TELEMETRY=$env:LUMIT_TELEMETRY
    if ($LASTEXITCODE -ne 0) { throw "flutter build failed" }
} finally {
    Pop-Location
}

# The bridge links FFmpeg's *shared* build (scripts/win-dev-env.ps1), so the
# DLLs must ship in lib\ with the bridge. A clean machine has no FFmpeg on its
# PATH.
$release = "$root\flutter_ui\build\windows\x64\runner\Release"
$ffbin = $null
if ($env:FFMPEG_LIBS_DIR) {
    $candidate = Join-Path (Split-Path $env:FFMPEG_LIBS_DIR) 'bin'
    if (Test-Path $candidate) { $ffbin = $candidate }
}
if ($null -eq $ffbin) {
    $av = Get-Command 'avcodec-*.dll' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($null -ne $av) { $ffbin = Split-Path $av.Source }
}
if ($null -eq $ffbin) {
    Write-Error ("FFmpeg shared DLLs not found - set FFMPEG_LIBS_DIR " +
        "(scripts/win-dev-env.ps1) or put avcodec-*.dll on PATH")
    exit 1
}
Get-ChildItem -LiteralPath "$release\lib" -Filter '*.dll' -File | Where-Object {
    $_.Name -match '^(avcodec|avdevice|avfilter|avformat|avutil|swresample|swscale|postproc)-\d+\.dll$'
} | ForEach-Object { Remove-Item -LiteralPath $_.FullName }
Copy-Item "$ffbin\*.dll" "$release\lib" -Force
Write-Host "Bundled FFmpeg DLLs from $ffbin"
& python "$root\scripts\desktop-media.py" verify --bundle $release
if ($LASTEXITCODE -ne 0) { throw "Desktop runtime verification failed" }

# Lumit, its brokers and the bridge need Microsoft's C++ runtime, which a clean
# Windows doesn't have. Microsoft's vc_redist installer needs an administrator,
# and this installer is per user and updates itself silently, so the runtime
# goes beside lumit.exe instead, taken from the Visual Studio that built it.
# Windows Update doesn't service copies kept this way. Each Lumit release takes
# them again from the build machine, so they are as fresh as Lumit is.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = & $vswhere -latest -products '*' `
    -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) {
    Write-Error "Visual Studio's C++ tools not found, so there is no C++ runtime to bundle"
    exit 1
}
$redist = (Get-Content -Raw "$vs\VC\Auxiliary\Build\Microsoft.VCRedistVersion.default.txt").Trim()
$crt = Get-Item "$vs\VC\Redist\MSVC\$redist\x64\Microsoft.VC*.CRT" | Select-Object -First 1
if ($null -eq $crt) {
    Write-Error "No C++ runtime in $vs\VC\Redist\MSVC\$redist"
    exit 1
}
Copy-Item "$crt\*.dll" $release -Exclude 'vccorlib140.dll' -Force
# lumit.iss puts it in lib\ too, so a copy left there by an older build goes.
Remove-Item "$release\lib\*140*.dll" -ErrorAction SilentlyContinue
Write-Host "Bundled the C++ runtime from $crt"

# The vendored ACES bakes are read at runtime from data\colour beside the exe
# (crates/lumit-colour/src/builtin.rs) rather than compiled into the binary,
# so they must travel with the app the same way the FFmpeg DLLs do. The .iss
# packages the Release directory recursively and release.yml's update zip
# copies it wholesale, so this one copy covers both.
New-Item -ItemType Directory -Force "$release\data\colour" | Out-Null
Copy-Item "$root\crates\lumit-colour\vendored\*.artefact" "$release\data\colour" -Force
Write-Host "Bundled the vendored colour artefacts"

# The generator names the Visual Studio found above, which on GitHub's runners
# moved from 2022 to 2026, and that Visual Studio's own CMake knows its name.
# The name comes from CMake's list, as vswhere calls 2026 "18", not "2026".
$vsMajor = (& $vswhere -path $vs -property installationVersion).Split('.')[0]
$cmake = "$vs\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe"
if (-not (Test-Path $cmake)) { $cmake = 'cmake' }
$generator = (& $cmake --help) -join "`n" |
    Select-String -Pattern "Visual Studio $vsMajor \d{4}" |
    ForEach-Object { $_.Matches[0].Value }
if (-not $generator) { throw "CMake has no generator for Visual Studio $vsMajor" }
& $cmake -S "$root\ofx" -B "$root\flutter_ui\build\resolve-ofx" -G $generator -A x64 -DLUMIT_REQUIRE_GPU=ON
if ($LASTEXITCODE) { throw 'Resolve plugin configure failed' }
& $cmake --build "$root\flutter_ui\build\resolve-ofx" --config Release -j4
if ($LASTEXITCODE) { throw 'Resolve plugin build failed' }
$link = "$release\Resolve"
New-Item -ItemType Directory -Force "$link\LumitPreview.ofx.bundle\Contents\Win64" | Out-Null
Copy-Item "$root\ofx\link.lua", "$root\ofx\import.js", "$root\ofx\canvas.png" $link -Force
Copy-Item "$root\flutter_ui\build\resolve-ofx\Release\LumitPreview.ofx" "$link\LumitPreview.ofx.bundle\Contents\Win64" -Force

$iscc = Get-Command iscc -ErrorAction SilentlyContinue
if ($null -ne $iscc) {
    $iscc = $iscc.Source
} else {
    # Machine-wide and per-user (winget default) install locations. The
    # ${env:ProgramFiles(x86)} braces are required — the parens are part of
    # the variable's name.
    $candidates = @(
        (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
        (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
    )
    $iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if ($null -eq $iscc) {
        Write-Error ("Inno Setup not found. Install it with: " +
            "winget install JRSoftware.InnoSetup")
        exit 1
    }
}

$isccArgs = @()
if ($Version) { $isccArgs += "/DMyAppVersion=$Version" }
$isccArgs += "$PSScriptRoot\lumit.iss"
& $iscc @isccArgs
if ($LASTEXITCODE -ne 0) { throw "iscc failed" }
Write-Host "Installer written to $PSScriptRoot\dist"

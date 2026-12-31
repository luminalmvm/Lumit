# Turns the bundle build-installer.ps1 made into the installer, in
# packaging/windows/dist/. Needs Inno Setup 6.
#
# To sign what goes in it, run this twice. -Stage copies the files to sign to
# packaging/windows/signing/unsigned. -Signed takes the signed copies back from
# the folder it names and makes the installer, which is then signed itself.
param([string]$Version, [switch]$Stage, [string]$Signed)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\..\.."
$release = "$root\flutter_ui\build\windows\x64\runner\Release"
$signing = "$PSScriptRoot\signing"
. "$PSScriptRoot\own-files.ps1"

$iscc = Get-Command iscc -ErrorAction SilentlyContinue
if ($null -ne $iscc) {
    $iscc = $iscc.Source
} else {
    # Machine-wide and per-user (winget default) install locations. The
    # ${env:ProgramFiles(x86)} braces are required, as the parens are part
    # of the variable's name.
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
if ($Stage -or $Signed) { $isccArgs += '/DSigned' }
$isccArgs += "$PSScriptRoot\lumit.iss"

if ($Stage) {
    Remove-Item -Recurse -Force $signing -ErrorAction SilentlyContinue
    foreach ($file in $OwnFiles.Keys) {
        $to = Join-Path "$signing\unsigned" $file
        New-Item -ItemType Directory -Force (Split-Path $to) | Out-Null
        Copy-Item -LiteralPath (Join-Path $release $file) $to
    }
    # Inno makes the uninstaller itself. With no signed copy to hand it leaves
    # an unsigned one to be signed and stops, so the failure is expected.
    New-Item -ItemType Directory -Force "$signing\uninstaller", "$signing\unsigned\uninstaller" | Out-Null
    & $iscc @isccArgs
    $uninstaller = @(Get-ChildItem "$signing\uninstaller\uninst-*.e32")
    if ($uninstaller.Count -ne 1) { throw "Inno Setup left $($uninstaller.Count) uninstallers to sign, not 1" }
    Move-Item $uninstaller[0].FullName "$signing\unsigned\uninstaller"
    Write-Host "Ready to sign in $signing\unsigned"
    exit 0
}

if ($Signed) {
    foreach ($file in $OwnFiles.Keys) {
        Copy-Item -LiteralPath (Join-Path $Signed $file) (Join-Path $release $file) -Force
    }
    Copy-Item "$Signed\uninstaller\uninst-*.e32" "$signing\uninstaller" -Force
}

# After signing, so what's checked is what ships.
& python "$root\scripts\desktop-media.py" verify --bundle $release
if ($LASTEXITCODE -ne 0) { throw "Desktop runtime verification failed" }

& $iscc @isccArgs
if ($LASTEXITCODE -ne 0) { throw "iscc failed" }
Write-Host "Installer written to $PSScriptRoot\dist"

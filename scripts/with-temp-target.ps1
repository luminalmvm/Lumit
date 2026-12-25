param([Parameter(Mandatory)][scriptblock]$Command)

$ErrorActionPreference = 'Stop'
$oldTarget = $env:CARGO_TARGET_DIR
$oldUserDirs = $env:LUMIT_USER_DIRS
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
$path = Join-Path $temp "lumit-test-$(New-Guid)"
$scratch = New-Item -ItemType Directory -Path $path
try {
    $env:CARGO_TARGET_DIR = $scratch.FullName
    $env:LUMIT_USER_DIRS = Join-Path $scratch.FullName 'user-dirs'
    & $Command
} finally {
    $env:CARGO_TARGET_DIR = $oldTarget
    $env:LUMIT_USER_DIRS = $oldUserDirs
    $dir = Get-Item -LiteralPath $scratch.FullName -Force
    if ($dir.FullName -ne $path -or $dir.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Unexpected test directory: $path"
    }
    [IO.Directory]::Delete($dir.FullName, $true)
}

[CmdletBinding(DefaultParameterSetName = 'Library')]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^[a-z0-9][a-z0-9_-]*$')]
    [string]$Crate,
    [Parameter(Mandatory, ParameterSetName = 'Integration')]
    [ValidatePattern('^[a-z0-9][a-z0-9_-]*$')]
    [string]$Test,
    [ValidatePattern('^[a-zA-Z0-9_:]+$')]
    [string]$Filter,
    [switch]$Reuse
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
Push-Location $repo
try {
    . "$PSScriptRoot\win-dev-env.ps1"
    $options = @('test', '--locked', '--profile', 'quick', '-p', $Crate)
    if ($Test) { $options += @('--test', $Test) } else { $options += '--lib' }
    if ($Reuse) {
        $options += @('--target-dir', (Join-Path $repo 'target'))
    }
    if ($Filter) { $options += $Filter }
    $runTests = {
        & cargo @options
        if ($LASTEXITCODE -ne 0) { throw "cargo test exited $LASTEXITCODE" }
    }
    if ($Reuse) { & $runTests } else { & "$PSScriptRoot\with-temp-target.ps1" $runTests }
} finally {
    Pop-Location
}

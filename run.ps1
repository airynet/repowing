[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [string]$Repository
)

$ErrorActionPreference = 'Stop'

foreach ($command in @('cargo', 'git')) {
    if (!(Get-Command $command -ErrorAction SilentlyContinue)) {
        throw "$command is required. Install it and reopen PowerShell."
    }
}

$appArgs = @()
if ($Repository) {
    # Resolve relative paths before changing to the Cargo workspace.
    $appArgs = @((Get-Item -LiteralPath $Repository -Force).FullName)
}
Push-Location -LiteralPath $PSScriptRoot
try {
    & cargo run --locked -p repowing-ui --bin repowing-desktop -- @appArgs
    $exitCode = $LASTEXITCODE
}
finally {
    Pop-Location
}
exit $exitCode

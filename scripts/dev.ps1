# Builds and starts every backend service. Ctrl+C stops them all.
#   ./scripts/dev.ps1            build, then run
#   ./scripts/dev.ps1 -NoBuild   run what is already built
param([switch]$NoBuild)
$ErrorActionPreference = 'Stop'
$backend = Join-Path $PSScriptRoot '..\backend' | Resolve-Path
$services = 'projects-service', 'identity-service', 'pricing-service', 'cad-service', 'estimation-service', 'design-service', 'marketing-service', 'works-service', 'planner-service', 'documents-service', 'visits-service', 'trends-service', 'support-service', 'structure-service', 'permit-service', 'visit-builder', 'gateway'
Push-Location $backend
$running = @()
try {
    if (-not $NoBuild) {
        cargo build --workspace --bins
        if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }
    }
    $target = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).target_directory
    foreach ($s in $services) {
        $running += Start-Process -FilePath (Join-Path $target "debug\$s.exe") -WorkingDirectory $backend -NoNewWindow -PassThru
    }
    Write-Host 'Services are starting. Web app address for the API: http://localhost:8080/api/v1. Press Ctrl+C to stop.'
    while ($true) {
        Start-Sleep -Seconds 1
        $dead = $running | Where-Object { $_.HasExited }
        if ($dead) { throw 'A service stopped. See its message above.' }
    }
}
finally {
    $running | Where-Object { -not $_.HasExited } | ForEach-Object { Stop-Process -Id $_.Id -Force -ErrorAction SilentlyContinue }
    Pop-Location
}

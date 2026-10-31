param([switch]$Foreground)
$ErrorActionPreference = 'Stop'
$projectRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$nodePath = (Get-Command node.exe -ErrorAction Stop).Source
$serverPath = Join-Path $projectRoot 'bridge\server.mjs'
$dataPath = Join-Path $projectRoot '.pronesia'
New-Item -ItemType Directory -Path $dataPath -Force | Out-Null
if ($Foreground) {
    Push-Location -LiteralPath $projectRoot
    try { & $nodePath $serverPath } finally { Pop-Location }
    exit
}
try {
    $health = Invoke-RestMethod -Uri 'http://127.0.0.1:38471/health' -TimeoutSec 2
    if ($health.name -eq 'ProNesiaCLI') {
        Write-Host 'ProNesiaCLI bridge is already running.'
        exit
    }
} catch { }
# The supervisor keeps the bridge alive and reloads it when its files change.
$launcher = Join-Path $dataPath 'start-hidden.vbs'
if (Test-Path -LiteralPath $launcher) { Start-Process -FilePath 'wscript.exe' -ArgumentList ('"' + $launcher + '"') }
else { Start-Process -FilePath $nodePath -ArgumentList @('"' + (Join-Path $projectRoot 'bridge\supervisor.mjs') + '"') -WorkingDirectory $projectRoot -WindowStyle Hidden }
$ready = $false
for ($attempt = 0; $attempt -lt 50; $attempt++) {
    try {
        $health = Invoke-RestMethod -Uri 'http://127.0.0.1:38471/health' -TimeoutSec 1
        if ($health.name -eq 'ProNesiaCLI') { $ready = $true; break }
    } catch { }
    Start-Sleep -Milliseconds 200
}
if (-not $ready) { throw ('Bridge did not become ready. See ' + (Join-Path $dataPath 'bridge-error.log')) }
Write-Host 'ProNesiaCLI is running in the background.'
Write-Host ('Token file: ' + (Join-Path $dataPath 'connection-token.txt'))

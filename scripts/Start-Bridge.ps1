param([switch]$Foreground)
$ErrorActionPreference = 'Stop'
$projectRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$serverPath = Join-Path $projectRoot 'bridge\server.mjs'
$dataPath = Join-Path $projectRoot '.pronesia'
New-Item -ItemType Directory -Path $dataPath -Force | Out-Null
if ($Foreground) {
    $nodePath = (Get-Command node.exe -ErrorAction Stop).Source
    Push-Location -LiteralPath $projectRoot
    try { & $nodePath $serverPath } finally { Pop-Location }
    exit
}
. (Join-Path $PSScriptRoot 'Autostart.ps1')
# "pronesia start" passes the Node.js it runs on: remember it for the launcher, and move an older Startup-folder
# autostart over to the current one, so one start repairs autostart after Node.js moved or was updated.
if ($env:PRONESIA_NODE) { Save-ProNesiaNodePath $dataPath $env:PRONESIA_NODE }
if (Test-ProNesiaAutostart $projectRoot) {
    Enable-ProNesiaAutostart $projectRoot
    if (Test-ProNesiaAutostartDisabled) { Write-Host 'Note: ProNesiaCLI is switched off in Task Manager > Startup apps, so it will not start after a reboot until you switch it on there.' }
}
try {
    $health = Invoke-RestMethod -Uri 'http://127.0.0.1:38471/health' -TimeoutSec 2
    if ($health.name -eq 'ProNesiaCLI') {
        Write-Host 'ProNesiaCLI bridge is already running.'
        exit
    }
} catch { }
# The launcher finds Node.js, starts the supervisor (which keeps the bridge alive) and logs to autostart.log.
$launcher = Get-ProNesiaLauncher $projectRoot
if (Test-Path -LiteralPath $launcher) { Start-ProNesiaLauncher $projectRoot }
else {
    $nodePath = (Get-Command node.exe -ErrorAction Stop).Source
    Start-Process -FilePath $nodePath -ArgumentList @('"' + (Join-Path $projectRoot 'bridge\supervisor.mjs') + '"') -WorkingDirectory $projectRoot -WindowStyle Hidden
}
$ready = $false
for ($attempt = 0; $attempt -lt 50; $attempt++) {
    try {
        $health = Invoke-RestMethod -Uri 'http://127.0.0.1:38471/health' -TimeoutSec 1
        if ($health.name -eq 'ProNesiaCLI') { $ready = $true; break }
    } catch { }
    Start-Sleep -Milliseconds 200
}
if (-not $ready) { throw ('Bridge did not become ready. See ' + (Join-Path $dataPath 'autostart.log') + ' and ' + (Join-Path $dataPath 'bridge-error.log')) }
Write-Host 'ProNesiaCLI is running in the background.'
Write-Host ('Token file: ' + (Join-Path $dataPath 'connection-token.txt'))

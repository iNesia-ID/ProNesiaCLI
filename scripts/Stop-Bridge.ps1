$ErrorActionPreference = 'Stop'
$projectRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
function Get-BridgeHealth {
    try { return Invoke-RestMethod -Uri 'http://127.0.0.1:38471/health' -TimeoutSec 2 } catch { return $null }
}
$health = Get-BridgeHealth
if (-not $health -or $health.name -ne 'ProNesiaCLI') { Write-Host 'ProNesiaCLI bridge is not running.'; exit }
# The bridge reports its data folder; its token lets us ask it to shut down cleanly.
$dataFolders = @()
if ($health.data) { $dataFolders += $health.data }
$dataFolders += (Join-Path $projectRoot '.pronesia')
$stopped = $false
foreach ($folder in ($dataFolders | Select-Object -Unique)) {
    $tokenFile = Join-Path $folder 'connection-token.txt'
    if (-not (Test-Path -LiteralPath $tokenFile)) { continue }
    try {
        $token = (Get-Content -LiteralPath $tokenFile -Raw).Trim()
        $response = Invoke-RestMethod -Uri 'http://127.0.0.1:38471/shutdown' -Method Post -Headers @{ Authorization = ('Bearer ' + $token) } -ContentType 'application/json' -Body '{}' -TimeoutSec 3
        if ($response.stopping) { $stopped = $true; break }
    } catch { }
}
if (-not $stopped) { throw ('A ProNesiaCLI bridge is running but could not be stopped. Data folder: ' + $health.data + '. Close it from Task Manager (node.exe) and try again.') }
for ($attempt = 0; $attempt -lt 40; $attempt++) {
    if (-not (Get-BridgeHealth)) { Write-Host 'ProNesiaCLI bridge stopped.'; exit }
    Start-Sleep -Milliseconds 250
}
throw 'The bridge did not stop within 10 seconds.'

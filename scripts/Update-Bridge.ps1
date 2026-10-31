$ErrorActionPreference = 'Stop'
$projectRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$logPath = Join-Path $projectRoot '.pronesia\update.log'
New-Item -ItemType Directory -Path (Split-Path $logPath) -Force | Out-Null
Start-Transcript -LiteralPath $logPath -Force | Out-Null
try {
    Write-Host ('Update started ' + (Get-Date -Format o))
    Start-Sleep -Milliseconds 500
    & (Join-Path $PSScriptRoot 'Stop-Bridge.ps1')
    # Wait (max 10 s) until the old bridge no longer answers.
    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $deadline) {
        $answering = $true
        try { Invoke-RestMethod -Uri 'http://127.0.0.1:38471/health' -TimeoutSec 1 | Out-Null } catch { $answering = $false }
        if (-not $answering) { break }
        Start-Sleep -Milliseconds 300
    }
    Write-Host 'Starting the new bridge...'
    & (Join-Path $PSScriptRoot 'Start-Bridge.ps1')
    Write-Host 'Bridge updated.'
} catch {
    Write-Host ('Update failed: ' + $_.Exception.Message)
    exit 1
} finally {
    Stop-Transcript | Out-Null
}

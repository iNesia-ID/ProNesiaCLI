param([string]$InstallRoot, [switch]$Force)
$ErrorActionPreference = 'Stop'
$projectRoot = if ($InstallRoot) { $InstallRoot } else { (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path }
$dataPath = Join-Path $projectRoot '.pronesia'

function Get-BridgeHealth {
    try { return Invoke-RestMethod -Uri 'http://127.0.0.1:38471/health' -TimeoutSec 2 } catch { return $null }
}

function Stop-BridgeGracefully($Health) {
    $dataFolders = @()
    if ($Health.data) { $dataFolders += $Health.data }
    $dataFolders += $dataPath
    foreach ($folder in ($dataFolders | Select-Object -Unique)) {
        $tokenFile = Join-Path $folder 'connection-token.txt'
        if (-not (Test-Path -LiteralPath $tokenFile)) { continue }
        try {
            $token = (Get-Content -LiteralPath $tokenFile -Raw).Trim()
            $response = Invoke-RestMethod -Uri 'http://127.0.0.1:38471/shutdown' -Method Post -Headers @{ Authorization = ('Bearer ' + $token) } -ContentType 'application/json' -Body '{}' -TimeoutSec 3
            if ($response.stopping) {
                for ($attempt = 0; $attempt -lt 40; $attempt++) {
                    $current = Get-BridgeHealth
                    if ($current.name -ne 'ProNesiaCLI' -or $current.data -ne $Health.data) { return $true }
                    Start-Sleep -Milliseconds 250
                }
                return $false
            }
        } catch { }
    }
    return $false
}

function Get-BridgeProcesses {
    $nodes = @(Get-Process -Name 'node' -ErrorAction SilentlyContinue)
    if (-not $nodes.Count) { return @() }
    try {
        $processes = @(Get-CimInstance Win32_Process -ErrorAction Stop)
    } catch {
        try {
            $processes = @(Get-WmiObject Win32_Process -ErrorAction Stop)
        } catch {
            # With no command line or ancestry, require the owned executable and avoid the CLI's Node.
            foreach ($node in $nodes) {
                $exe = [string]$node.Path
                if ($node.Id -ne $PID -and $exe -ine $env:PRONESIA_NODE -and
                    $exe.StartsWith($portablePrefix, [StringComparison]::OrdinalIgnoreCase)) {
                    [pscustomobject]@{ ProcessId = $node.Id }
                }
            }
            return
        }
    }
    # The packaged CLI (our parent) may itself be running on the portable Node.
    $ancestors = @{}
    $nextId = [uint32]$PID
    while ($nextId -and -not $ancestors.ContainsKey($nextId)) {
        $ancestors[$nextId] = $true
        $ancestor = $processes | Where-Object ProcessId -eq $nextId | Select-Object -First 1
        $nextId = [uint32]$ancestor.ParentProcessId
    }
    $processes | Where-Object {
        if ($_.Name -ne 'node.exe' -or $ancestors.ContainsKey([uint32]$_.ProcessId)) { return $false }
        $command = ([string]$_.CommandLine).Replace('/', '\')
        return ($command -match $supervisorPattern -or $command -match $serverPattern -or
            ([string]$_.ExecutablePath).StartsWith($portablePrefix, [StringComparison]::OrdinalIgnoreCase))
    }
}

$health = Get-BridgeHealth
$ownedHealth = $health.name -eq 'ProNesiaCLI' -and (-not $InstallRoot -or $health.data -eq $dataPath)
$stopped = $ownedHealth -and (Stop-BridgeGracefully $health)
if ($stopped -and -not $Force) { Write-Host 'ProNesiaCLI bridge stopped.'; return }

# PID files may be stale or point at reused PIDs; only act on processes whose metadata matches this install.
$recordedIds = @{}
foreach ($file in @('supervisor.pid', 'bridge.pid')) {
    $idText = Get-Content -LiteralPath (Join-Path $dataPath $file) -Raw -ErrorAction SilentlyContinue
    $processId = [uint32]0
    if ([uint32]::TryParse($idText, [ref]$processId)) { $recordedIds[$processId] = $true }
}
$supervisorPattern = '(?:^|[\s"])' + [regex]::Escape((Join-Path $projectRoot 'bridge\supervisor.mjs')) + '(?:$|[\s"])'
$serverPattern = '(?:^|[\s"])' + [regex]::Escape((Join-Path $projectRoot 'bridge\server.mjs')) + '(?:$|[\s"])'
$portablePrefix = (Join-Path $projectRoot 'node') + '\'
$terminated = $false
for ($attempt = 0; $attempt -lt 4; $attempt++) {
    $targets = @(Get-BridgeProcesses | Sort-Object @{ Expression = { ([string]$_.CommandLine).Replace('/', '\') -match $supervisorPattern }; Descending = $true },
        @{ Expression = { $recordedIds.ContainsKey([uint32]$_.ProcessId) }; Descending = $true })
    if (-not $targets.Count) { break }
    foreach ($target in $targets) {
        try {
            Stop-Process -Id $target.ProcessId -Force
            $terminated = $true
        } catch {
            if (Get-Process -Id $target.ProcessId -ErrorAction SilentlyContinue) { Write-Warning $_.Exception.Message }
        }
    }
    Start-Sleep -Milliseconds 250
}
if (@(Get-BridgeProcesses).Count) { throw 'ProNesiaCLI processes are still running. Close them and try again.' }
if ($ownedHealth -and -not $stopped) {
    $current = Get-BridgeHealth
    if ($current.name -eq 'ProNesiaCLI' -and $current.data -eq $health.data) { throw 'The ProNesiaCLI bridge could not be stopped.' }
}
if ($stopped -or $terminated) { Write-Host 'ProNesiaCLI bridge stopped.' }
else { Write-Host 'ProNesiaCLI bridge is not running.' }

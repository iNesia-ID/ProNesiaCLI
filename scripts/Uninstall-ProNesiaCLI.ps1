param([string]$InstallRoot)
$ErrorActionPreference = 'Stop'
if (-not $InstallRoot) { $InstallRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path }
$installRoot = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($InstallRoot).TrimEnd('\')
$warnings = [System.Collections.Generic.List[string]]::new()

function Invoke-Cleanup([string]$Step, [scriptblock]$Action) {
    try { & $Action } catch {
        $message = $Step + ': ' + $_.Exception.Message
        $warnings.Add($message)
        Write-Warning $message
    }
}

Write-Host ''
Write-Host '  Menghapus ProNesiaCLI' -ForegroundColor White
Write-Host '  ---------------------'

Invoke-Cleanup 'Autostart' {
    . (Join-Path $PSScriptRoot 'Autostart.ps1')
    Disable-ProNesiaAutostart $installRoot
}
Invoke-Cleanup 'ProNesiaBridgeUpdate' {
    $task = Get-ScheduledTask -TaskPath '\' -TaskName 'ProNesiaBridgeUpdate' -ErrorAction SilentlyContinue
    if ($task) {
        if ($task.State -eq 'Running') {
            Invoke-Cleanup 'Menghentikan ProNesiaBridgeUpdate' { $task | Stop-ScheduledTask }
        }
        $task | Unregister-ScheduledTask -Confirm:$false
    }
}
Invoke-Cleanup 'Bridge' { & (Join-Path $PSScriptRoot 'Stop-Bridge.ps1') -InstallRoot $installRoot -Force }
Invoke-Cleanup 'Shortcut Start Menu' {
    $menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'ProNesiaCLI'
    if (Test-Path -LiteralPath $menu) { Remove-Item -LiteralPath $menu -Recurse -Force }
}
Invoke-Cleanup 'Entri Settings > Apps' {
    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\ProNesiaCLI'
    if (Test-Path -LiteralPath $key) { Remove-Item -LiteralPath $key -Recurse -Force }
}

$studioRoots = @($env:LOCALAPPDATA, [Environment]::GetFolderPath('LocalApplicationData')) |
    Where-Object { $_ } | Sort-Object -Unique
foreach ($studioRoot in $studioRoots) {
    Invoke-Cleanup 'Plugin Studio' {
        $plugins = Join-Path $studioRoot 'Roblox\Plugins'
        if (-not (Test-Path -LiteralPath $plugins)) { return }
        $files = @((Join-Path $plugins 'ProNesiaCLI.rbxmx'))
        $files += @(Get-ChildItem -LiteralPath $plugins -Filter 'ProNesiaCLI.rbxmx.tmp-*' -File -Force |
            ForEach-Object { $_.FullName })
        foreach ($file in $files) {
            Invoke-Cleanup $file {
                for ($attempt = 0; $attempt -lt 5 -and (Test-Path -LiteralPath $file); $attempt++) {
                    try { Remove-Item -LiteralPath $file -Force } catch {
                        Start-Sleep -Milliseconds 250
                    }
                }
                if (Test-Path -LiteralPath $file) { throw 'File plugin masih ada. Tutup Roblox Studio lalu jalankan uninstall lagi.' }
            }
        }
    }
}
Invoke-Cleanup 'Status Roblox Studio' {
    if (Get-Process -Name 'RobloxStudioBeta' -ErrorAction SilentlyContinue) {
        Write-Host '  Tutup dan buka kembali Roblox Studio agar plugin yang dihapus tidak lagi tampil.' -ForegroundColor Yellow
    }
}

$data = Join-Path $installRoot '.pronesia'
Invoke-Cleanup 'Data pribadi' {
    if (Test-Path -LiteralPath $data) {
        $answer = Read-Host '  Hapus juga data pribadi (API key, chat, memori project)? Ketik YA untuk menghapus'
        if (([string]$answer).Trim() -eq 'YA') {
            Remove-Item -LiteralPath $data -Recurse -Force
            Write-Host '  OK  Data dihapus' -ForegroundColor Green
        } else { Write-Host ('  Data disimpan di: ' + $data) -ForegroundColor Gray }
    }
}

$standardRoot = Join-Path $env:LOCALAPPDATA 'ProNesiaCLI'
if ($installRoot -ieq $standardRoot) {
    Invoke-Cleanup 'PATH pengguna' {
        $portable = Join-Path $installRoot 'node'
        $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
        if ($userPath) {
            $segments = $userPath -split ';'
            $remaining = @($segments | Where-Object { $_.Trim().Trim('"').TrimEnd('\', '/') -ine $portable })
            if ($remaining.Count -ne $segments.Count) {
                [Environment]::SetEnvironmentVariable('Path', ($remaining -join ';'), 'User')
            }
        }
    }
    Invoke-Cleanup 'Direktori kerja' {
        $prefix = $installRoot + '\'
        $current = (Get-Location).ProviderPath
        if ($current -and ($current -ieq $installRoot -or $current.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase))) {
            Set-Location -LiteralPath $env:TEMP
        }
        $current = [Environment]::CurrentDirectory
        if ($current -ieq $installRoot -or $current.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
            [Environment]::CurrentDirectory = $env:TEMP
        }
    }
    foreach ($item in @('node', 'bridge', 'scripts', 'dist', 'skills', 'bin', 'PACKAGE', 'package.json', 'README.md',
        'Panduan ProNesiaCLI.html', 'RELEASE-NOTES.md', 'THIRD_PARTY_NOTICES.md', 'Uninstall ProNesiaCLI.cmd')) {
        Invoke-Cleanup $item {
            $path = Join-Path $installRoot $item
            if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Recurse -Force }
        }
    }
    Invoke-Cleanup 'Direktori program' {
        if ((Test-Path -LiteralPath $installRoot) -and -not (Test-Path -LiteralPath $data)) {
            Remove-Item -LiteralPath $installRoot -Recurse -Force
        }
    }
}

Write-Host ''
Write-Host '  Jika dipasang lewat npm, jalankan npm uninstall -g pronesia-cli untuk menghapus perintah global.'
if ($warnings.Count) {
    Write-Warning 'Uninstall belum tuntas. Periksa peringatan di atas, lalu jalankan uninstall lagi.'
    exit 1
}
Write-Host '  Selesai.' -ForegroundColor Green

$ErrorActionPreference = 'Stop'
$installRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
Write-Host ''
Write-Host '  Menghapus ProNesiaCLI' -ForegroundColor White
Write-Host '  ---------------------'
try { & (Join-Path $PSScriptRoot 'Stop-Bridge.ps1') | Out-Host } catch { Write-Host ('  ' + $_.Exception.Message) -ForegroundColor Yellow }
$startup = [Environment]::GetFolderPath('Startup')
foreach ($file in @('ProNesiaCLI.vbs', 'ProNesiaCLI.lnk')) {
    $path = Join-Path $startup $file
    if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force; Write-Host '  OK  Autostart dihapus' -ForegroundColor Green }
}
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'ProNesiaCLI'
if (Test-Path -LiteralPath $menu) { Remove-Item -LiteralPath $menu -Recurse -Force; Write-Host '  OK  Shortcut Start Menu dihapus' -ForegroundColor Green }
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\ProNesiaCLI'
if (Test-Path -LiteralPath $key) { Remove-Item -LiteralPath $key -Recurse -Force }
$plugin = Join-Path $env:LOCALAPPDATA 'Roblox\Plugins\ProNesiaCLI.rbxmx'
if (Test-Path -LiteralPath $plugin) { Remove-Item -LiteralPath $plugin -Force; Write-Host '  OK  Plugin Studio dihapus (restart Studio)' -ForegroundColor Green }
$data = Join-Path $installRoot '.pronesia'
if (Test-Path -LiteralPath $data) {
    $answer = Read-Host '  Hapus juga data pribadi (API key, chat, memori project)? Ketik YA untuk menghapus'
    if ($answer -eq 'YA') { Remove-Item -LiteralPath $data -Recurse -Force; Write-Host '  OK  Data dihapus' -ForegroundColor Green }
    else { Write-Host ('  Data disimpan di: ' + $data) -ForegroundColor Gray }
}
if ($installRoot -eq (Join-Path $env:LOCALAPPDATA 'ProNesiaCLI')) {
    foreach ($item in @('bridge', 'scripts', 'dist', 'skills', 'package.json', 'README.md', 'Panduan ProNesiaCLI.html', 'RELEASE-NOTES.md', 'THIRD_PARTY_NOTICES.md', 'Uninstall ProNesiaCLI.cmd')) {
        $path = Join-Path $installRoot $item
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Recurse -Force }
    }
    Write-Host '  OK  File program dihapus' -ForegroundColor Green
}
Write-Host ''
Write-Host '  Selesai.' -ForegroundColor Green
